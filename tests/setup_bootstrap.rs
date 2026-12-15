use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE, URL_SAFE_NO_PAD},
    Engine,
};
use ring::signature::{UnparsedPublicKey, RSA_PKCS1_2048_8192_SHA256};
use rsa::{
    pkcs1::EncodeRsaPublicKey, pkcs8::DecodePrivateKey, BigUint, RsaPrivateKey, RsaPublicKey,
};
use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    process::{Command, Stdio},
    time::Duration,
};

const USER: &str = "ocid1.user.oc1..fixture";
const TENANCY: &str = "ocid1.tenancy.oc1..fixture";
const FINGERPRINT: &str = "00:11:22:33:44:55:66:77:88:99:aa:bb:cc:dd:ee:ff";

#[test]
fn bootstrap_exchanges_browser_login_for_api_signing_credentials() {
    for (mode, answers) in [
        ("success", "N/A\nN/A\n".to_owned()),
        (
            "replace",
            format!("N/A\nN/A\n{FINGERPRINT}\n{FINGERPRINT}\n"),
        ),
        ("passphrase-aborted", String::new()),
        ("deny", "N/A\nN/A\n".to_owned()),
        (
            "config-changed-before-delete",
            format!("N/A\nN/A\n{FINGERPRINT}\n{FINGERPRINT}\n"),
        ),
        ("config-changed", "N/A\nN/A\n".to_owned()),
    ] {
        let home = tempfile::tempdir().unwrap();
        let config = home.path().join(".oci/bootstrap");
        let keys = home.path().join(".oci/sessions/BOOT");
        let old_key = keys.join("oci_api_key.pem");
        let old_config = format!(
            "[BOOT]\nkey_file={}\n[OTHER]\nregion=us-ashburn-1\n",
            old_key.display()
        );
        if matches!(
            mode,
            "replace" | "config-changed" | "config-changed-before-delete"
        ) {
            fs::create_dir_all(&keys).unwrap();
            fs::write(&old_key, "previous key").unwrap();
            fs::write(&config, &old_config).unwrap();
        }
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let endpoint = format!("http://{}", server.server_addr());
        let mut child = Command::new(env!("CARGO_BIN_EXE_roci"))
            .env_clear()
            .envs(std::env::vars().filter(|(key, _)| key == "LLVM_PROFILE_FILE"))
            .current_dir(home.path())
            .env("HOME", home.path())
            .env("BROWSER", home.path().join("missing-browser"))
            .args([
                "setup",
                "bootstrap",
                "--region",
                "us-phoenix-1",
                "--profile-name",
                "BOOT",
                "--config-location",
                "~/.oci/bootstrap",
                "--endpoint",
                &endpoint,
                "--no-retry",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(answers.as_bytes())
            .unwrap();

        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let mut text = String::new();
        let login = loop {
            let mut line = String::new();
            if stdout.read_line(&mut line).unwrap() == 0 {
                panic!("{:?}", child.wait_with_output().unwrap());
            }
            if line.starts_with("https://login.") {
                break url::Url::parse(line.trim()).unwrap();
            }
            text.push_str(&line);
        };
        assert_eq!(login.host_str(), Some("login.us-phoenix-1.oraclecloud.com"));
        let field = |name| login.query_pairs().find(|(key, _)| key == name).unwrap().1;
        let jwk: Value =
            serde_json::from_slice(&URL_SAFE.decode(field("public_key").as_bytes()).unwrap())
                .unwrap();
        let number = |key: &'static str| {
            BigUint::from_bytes_be(&URL_SAFE_NO_PAD.decode(jwk[key].as_str().unwrap()).unwrap())
        };
        let public = RsaPublicKey::new(number("n"), number("e")).unwrap();
        let public_der = public.to_pkcs1_der().unwrap();
        let token = format!(
            "e30.{}.YWJj",
            URL_SAFE_NO_PAD
                .encode(json!({"sub":USER, "tenant":TENANCY, "exp":4102444800_u64}).to_string())
        );
        ureq::post(&format!("http://127.0.0.1:8181/token/{}", field("nonce")))
            .set("Host", "localhost:8181")
            .send_string(&format!("security_token={token}"))
            .unwrap();

        let subscriptions = format!("/20160918/tenancies/{TENANCY}/regionSubscriptions");
        let api_keys = format!("/20160918/users/{USER}/apiKeys");
        let deleted = format!("{api_keys}/{FINGERPRINT}");
        let retry = json!({"code":"ApiKeyLimitExceeded","message":"Fixture limit"});
        let mut exchanges = vec![
            (
                "GET",
                subscriptions.as_str(),
                200,
                json!([
                    {"isHomeRegion":false,"regionName":"us-phoenix-1"},
                    {"isHomeRegion":true,"regionName":"us-ashburn-1"}
                ]),
            ),
            (
                "POST",
                api_keys.as_str(),
                match mode {
                    "replace" | "config-changed-before-delete" => 409,
                    "deny" => 403,
                    _ => 200,
                },
                match mode {
                    "replace" | "config-changed-before-delete" => retry,
                    "deny" => json!({"code":"NotAuthorized","message":"Fixture denied"}),
                    _ => json!({}),
                },
            ),
        ];
        if mode == "passphrase-aborted" {
            exchanges.truncate(1);
        }
        if matches!(mode, "replace" | "config-changed-before-delete") {
            exchanges.push((
                "GET",
                api_keys.as_str(),
                200,
                json!([{"fingerprint":FINGERPRINT,"timeCreated":"2026-01-02T03:04:05Z"}]),
            ));
        }
        if mode == "replace" {
            exchanges.extend([
                ("DELETE", deleted.as_str(), 204, Value::Null),
                ("POST", api_keys.as_str(), 200, json!({})),
            ]);
        }

        for (method, target, status, reply) in exchanges {
            let mut request = server
                .recv_timeout(Duration::from_secs(10))
                .unwrap()
                .expect("IAM request");
            assert_eq!(request.method().as_str(), method);
            assert_eq!(request.url(), target);
            let header = |name: &'static str| {
                request
                    .headers()
                    .iter()
                    .find(|h| h.field.equiv(name))
                    .unwrap()
                    .value
                    .as_str()
            };
            let date = header("date");
            let host = header("host");
            let auth = header("authorization");
            assert!(auth.contains(&format!("keyId=\"ST${token}\"")));
            let signature = STANDARD
                .decode(
                    auth.split("signature=\"")
                        .nth(1)
                        .unwrap()
                        .trim_end_matches('"'),
                )
                .unwrap();
            let mut signing_string = format!(
                "date: {date}\n(request-target): {} {target}\nhost: {host}",
                method.to_ascii_lowercase()
            );
            if method == "POST" {
                uuid::Uuid::parse_str(header("opc-retry-token")).unwrap();
                let hash = header("x-content-sha256").to_owned();
                let mut body = String::new();
                request.as_reader().read_to_string(&mut body).unwrap();
                let sent: Value = serde_json::from_str(&body).unwrap();
                let key =
                    rsa::pkcs8::DecodePublicKey::from_public_key_pem(sent["key"].as_str().unwrap())
                        .unwrap();
                assert_eq!(public, key);
                assert_eq!(
                    hash,
                    STANDARD.encode(ring::digest::digest(&ring::digest::SHA256, body.as_bytes()))
                );
                signing_string.push_str(&format!("\ncontent-length: {}\ncontent-type: application/json\nx-content-sha256: {hash}", body.len()));
            }
            UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, public_der.as_bytes())
                .verify(signing_string.as_bytes(), &signature)
                .unwrap();
            if (mode == "config-changed" && method == "POST")
                || (mode == "config-changed-before-delete" && target == api_keys && method == "GET")
            {
                fs::write(&config, format!("{old_config}# concurrent edit\n")).unwrap();
            }
            request
                .respond(
                    tiny_http::Response::from_string(reply.to_string()).with_status_code(status),
                )
                .unwrap();
        }

        drop(server);
        stdout.read_to_string(&mut text).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(!text.contains(&token));
        if mode == "passphrase-aborted" {
            assert_eq!(out.status.code(), Some(1));
            assert!(String::from_utf8_lossy(&out.stderr).contains("Abort"));
            assert!(!config.exists());
            assert!(!keys.exists());
            continue;
        }
        if mode == "deny" {
            assert_eq!(out.status.code(), Some(1));
            assert!(String::from_utf8_lossy(&out.stderr).contains("ServiceError:"));
            assert!(!config.exists());
            assert_eq!(fs::read_dir(keys).unwrap().count(), 0);
            continue;
        }
        if matches!(mode, "config-changed" | "config-changed-before-delete") {
            assert_eq!(out.status.code(), Some(1));
            assert!(
                String::from_utf8_lossy(&out.stderr).contains("Config file changed during setup")
            );
            assert_eq!(
                fs::read_to_string(config).unwrap(),
                format!("{old_config}# concurrent edit\n")
            );
            assert_eq!(fs::read_to_string(old_key).unwrap(), "previous key");
            if mode == "config-changed-before-delete" {
                assert_eq!(fs::read_dir(keys).unwrap().count(), 1);
                assert!(!text.contains("Deleted Api key"));
                continue;
            }
            let key_dir = fs::read_dir(keys)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .find(|path| path.is_dir())
                .unwrap();
            let new_key = key_dir.join("oci_api_key.pem");
            assert!(new_key.is_file());
            assert!(String::from_utf8_lossy(&out.stderr).contains(new_key.to_str().unwrap()));
            continue;
        }
        assert!(out.status.success(), "{text} {out:?}");
        let saved = fs::read_to_string(config).unwrap();
        assert!(saved.contains(&format!("[BOOT]\nuser={USER}\n")));
        assert!(saved.contains(&format!("tenancy={TENANCY}\nregion=us-phoenix-1\n")));
        assert!(!saved.contains("security_token_file"));
        let private = saved
            .lines()
            .find_map(|line| line.strip_prefix("key_file="))
            .unwrap();
        let private = std::path::Path::new(private);
        assert!(private.starts_with(&keys));
        assert!(!private.with_file_name("token").exists());
        let pem = fs::read_to_string(private).unwrap();
        let persisted =
            RsaPrivateKey::from_pkcs8_pem(pem.strip_suffix("OCI_API_KEY").unwrap()).unwrap();
        assert_eq!(persisted.to_public_key(), public);
        if mode == "replace" {
            assert!(saved.contains("[OTHER]\nregion=us-ashburn-1\n"));
            assert_eq!(fs::read_to_string(old_key).unwrap(), "previous key");
            assert!(text.contains(&format!("Deleted Api key with fingerprint: {FINGERPRINT}")));
        }
    }
}
