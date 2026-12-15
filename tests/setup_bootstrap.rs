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
    sync::Mutex,
    time::Duration,
};

static LOGIN_PORT: Mutex<()> = Mutex::new(());

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[path = "support/linux_io_fault.rs"]
mod linux_io_fault;

fn command(home: &std::path::Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
    command
        .env_clear()
        .envs(std::env::vars().filter(|(key, _)| key == "LLVM_PROFILE_FILE"))
        .current_dir(home)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("BROWSER", home.join("missing-browser"));
    command
}

const USER: &str = "ocid1.user.oc1..fixture";
const TENANCY: &str = "ocid1.tenancy.oc1..fixture";
const FINGERPRINT: &str = "00:11:22:33:44:55:66:77:88:99:aa:bb:cc:dd:ee:ff";

#[test]
fn bootstrap_requires_a_home_even_with_an_explicit_config() {
    let home = tempfile::tempdir().unwrap();
    let output = command(home.path())
        .env_remove("HOME")
        .env_remove("USERPROFILE")
        .args([
            "setup",
            "bootstrap",
            "--config-location",
            "custom-config",
            "--profile-name",
            "BOOT",
            "--region",
            "us-phoenix-1",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("Home directory is unavailable"));
    assert!(!home.path().join("custom-config").exists());
    assert!(!home.path().join(".oci").exists());
}

#[test]
fn bootstrap_exchanges_browser_login_for_api_signing_credentials() {
    check_bootstrap_exchanges([
        ("success", "N/A\nN/A\n".to_owned()),
        (
            "replace",
            format!("N/A\nN/A\n{FINGERPRINT}\n{FINGERPRINT}\n"),
        ),
        ("passphrase-aborted", String::new()),
        ("subscriptions-denied", "N/A\nN/A\n".to_owned()),
        ("subscriptions-malformed", "N/A\nN/A\n".to_owned()),
        ("invalid-identity-endpoint", "N/A\nN/A\n".to_owned()),
        ("missing-home-region", "N/A\nN/A\n".to_owned()),
        ("key-directory-blocked", "N/A\nN/A\n".to_owned()),
        ("config-location-blocked", "N/A\nN/A\n".to_owned()),
        ("key-list-denied", "N/A\nN/A\n".to_owned()),
        ("key-list-invalid", "N/A\nN/A\n".to_owned()),
        ("key-list-malformed", "N/A\nN/A\n".to_owned()),
        ("deletion-aborted", "N/A\nN/A\n".to_owned()),
        ("confirmation-aborted", format!("N/A\nN/A\n{FINGERPRINT}\n")),
        (
            "deletion-denied",
            format!("N/A\nN/A\n{FINGERPRINT}\n{FINGERPRINT}\n"),
        ),
        (
            "replacement-denied",
            format!("N/A\nN/A\n{FINGERPRINT}\n{FINGERPRINT}\n"),
        ),
        ("deny", "N/A\nN/A\n".to_owned()),
        ("retry", "N/A\nN/A\n".to_owned()),
        ("conflict", "N/A\nN/A\n".to_owned()),
        ("skip-deletion", "N/A\nN/A\nwrong\nother\n\n".to_owned()),
        (
            "config-changed-before-delete",
            format!("N/A\nN/A\n{FINGERPRINT}\n{FINGERPRINT}\n"),
        ),
        ("config-changed", "N/A\nN/A\n".to_owned()),
    ]);
}

fn check_bootstrap_exchanges(cases: impl IntoIterator<Item = (&'static str, String)>) {
    let _port = LOGIN_PORT.lock().unwrap();
    for (mode, answers) in cases {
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
        let mut command = command(home.path());
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        if mode == "staging-directory-fault" {
            command
                .env("LD_PRELOAD", linux_io_fault::compile(home.path()))
                .env("ROCI_TEST_MKDIR_PATH_PREFIX", keys.join("api-key-"));
        } else if matches!(mode, "public-key-write-fault" | "private-key-write-fault") {
            command
                .env("LD_PRELOAD", linux_io_fault::compile(home.path()))
                .env("ROCI_TEST_WRITE_PATH_PREFIX", keys.join("api-key-"))
                .env(
                    "ROCI_TEST_WRITE_FAILURE_CALL",
                    if mode == "private-key-write-fault" {
                        "2"
                    } else {
                        "1"
                    },
                );
        }
        command.args([
            "setup",
            "bootstrap",
            "--region",
            "us-phoenix-1",
            "--profile-name",
            "BOOT",
            "--config-location",
            "~/.oci/bootstrap",
            "--endpoint",
            if mode == "invalid-identity-endpoint" {
                "file:///not-an-http-endpoint"
            } else {
                &endpoint
            },
        ]);
        match mode {
            "retry" => {
                command.args(["--max-retries", "2"]);
            }
            "conflict" => {}
            _ => {
                command.arg("--no-retry");
            }
        }
        let mut child = command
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
        let limit_reached = matches!(
            mode,
            "replace"
                | "config-changed-before-delete"
                | "skip-deletion"
                | "key-list-denied"
                | "key-list-invalid"
                | "key-list-malformed"
                | "deletion-aborted"
                | "confirmation-aborted"
                | "deletion-denied"
                | "replacement-denied"
        );
        let denied = json!({"code":"NotAuthorized","message":"Fixture denied"});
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
                    _ if limit_reached || matches!(mode, "conflict" | "oversized-conflict") => 409,
                    "retry" => 503,
                    "deny" => 403,
                    _ => 200,
                },
                match mode {
                    _ if limit_reached => retry,
                    "conflict" => json!({"code":"OtherConflict","message":"Fixture conflict"}),
                    "retry" => json!({"code":"ServiceUnavailable","message":"Retry fixture"}),
                    "deny" => json!({"code":"NotAuthorized","message":"Fixture denied"}),
                    _ => json!({}),
                },
            ),
        ];
        if matches!(
            mode,
            "passphrase-aborted"
                | "subscriptions-denied"
                | "subscriptions-malformed"
                | "missing-home-region"
                | "key-directory-blocked"
                | "config-location-blocked"
                | "staging-directory-fault"
                | "public-key-write-fault"
                | "private-key-write-fault"
        ) {
            exchanges.truncate(1);
        }
        if mode == "invalid-identity-endpoint" {
            exchanges.clear();
        }
        if mode == "subscriptions-denied" {
            exchanges[0].2 = 403;
            exchanges[0].3 = denied.clone();
        } else if mode == "missing-home-region" {
            exchanges[0].3 = json!([{"isHomeRegion":false,"regionName":"us-phoenix-1"}]);
        }
        if mode == "retry" {
            exchanges.push(("POST", api_keys.as_str(), 200, json!({})));
        }
        if limit_reached {
            exchanges.push((
                "GET",
                api_keys.as_str(),
                if mode == "key-list-denied" { 403 } else { 200 },
                match mode {
                    "key-list-denied" => denied.clone(),
                    "key-list-invalid" => json!({}),
                    _ => json!([{"fingerprint":FINGERPRINT,"timeCreated":"2026-01-02T03:04:05Z"}]),
                },
            ));
        }
        if matches!(mode, "replace" | "deletion-denied" | "replacement-denied") {
            exchanges.push(if mode == "deletion-denied" {
                ("DELETE", deleted.as_str(), 403, denied.clone())
            } else {
                ("DELETE", deleted.as_str(), 204, Value::Null)
            });
        }
        if matches!(mode, "replace" | "replacement-denied") {
            exchanges.push(if mode == "replacement-denied" {
                ("POST", api_keys.as_str(), 403, denied)
            } else {
                ("POST", api_keys.as_str(), 200, json!({}))
            });
        }

        let mut retry_token = None;
        let mut retry_request_id = None;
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
            if mode == "retry" || mode == "conflict" {
                assert_eq!(header("opc-client-retries"), "true");
            }
            if method == "POST" {
                let token = header("opc-retry-token").to_owned();
                let id = header("opc-request-id").to_owned();
                uuid::Uuid::parse_str(&token).unwrap();
                if mode == "retry" {
                    if let Some(previous) = retry_token.replace(token.clone()) {
                        assert_eq!(token, previous);
                    }
                    if let Some(previous) = retry_request_id.replace(id.clone()) {
                        assert_eq!(id, previous);
                    }
                }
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
            if mode == "key-directory-blocked" {
                fs::create_dir_all(home.path().join(".oci")).unwrap();
                fs::write(home.path().join(".oci/sessions"), b"keep").unwrap();
            } else if mode == "config-location-blocked" {
                fs::create_dir_all(&config).unwrap();
            }
            let body = if mode == "oversized-conflict" && method == "POST" {
                "x".repeat(10 * 1024 * 1024 + 1)
            } else if mode == "subscriptions-malformed"
                || (mode == "key-list-malformed" && target == api_keys && method == "GET")
            {
                "{".to_owned()
            } else {
                reply.to_string()
            };
            request
                .respond(tiny_http::Response::from_string(body).with_status_code(status))
                .unwrap();
        }

        drop(server);
        stdout.read_to_string(&mut text).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(!text.contains(&token));
        let expected_error = match mode {
            "subscriptions-denied"
            | "key-list-denied"
            | "deletion-denied"
            | "replacement-denied" => Some("Fixture denied"),
            "missing-home-region" => Some("No home region"),
            "subscriptions-malformed" | "key-list-malformed" => Some("EOF while parsing"),
            "invalid-identity-endpoint" => Some("expected an HTTPS origin"),
            "key-directory-blocked" => Some("Not a directory"),
            "config-location-blocked" => Some("Is a directory"),
            "key-list-invalid" => Some("Invalid API key listing"),
            "oversized-conflict" => Some("response too big for into_string"),
            "staging-directory-fault" | "public-key-write-fault" | "private-key-write-fault" => {
                Some("Input/output error")
            }
            "deletion-aborted" | "confirmation-aborted" => Some("Abort"),
            _ => None,
        };
        if let Some(message) = expected_error {
            assert_eq!(out.status.code(), Some(1), "{mode}: {out:?}");
            assert!(
                String::from_utf8_lossy(&out.stderr).contains(message),
                "{mode}: {out:?}"
            );
            if mode == "config-location-blocked" {
                assert!(config.is_dir());
                assert_eq!(fs::read_dir(keys).unwrap().count(), 0);
            } else {
                assert!(!config.exists());
                if matches!(
                    mode,
                    "key-list-malformed"
                        | "staging-directory-fault"
                        | "public-key-write-fault"
                        | "private-key-write-fault"
                        | "oversized-conflict"
                ) {
                    assert_eq!(fs::read_dir(keys).unwrap().count(), 0);
                }
            }
            continue;
        }
        if mode == "passphrase-aborted" {
            assert_eq!(out.status.code(), Some(1));
            assert!(String::from_utf8_lossy(&out.stderr).contains("Abort"));
            assert!(!config.exists());
            assert!(!keys.exists());
            continue;
        }
        if mode == "skip-deletion" {
            assert!(out.status.success(), "{text} {out:?}");
            assert!(text.contains("two entered values do not match"));
            assert!(text.contains("Bootstrap process canceled."));
            assert!(!config.exists());
            assert_eq!(fs::read_dir(keys).unwrap().count(), 0);
            continue;
        }
        if matches!(mode, "deny" | "conflict") {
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
        let pem = pem.strip_suffix("OCI_API_KEY").unwrap();
        let persisted = if mode == "encrypted-key" {
            assert!(saved.contains("pass_phrase=fixture-passphrase\n"));
            RsaPrivateKey::from_pkcs8_encrypted_pem(pem, "fixture-passphrase").unwrap()
        } else {
            RsaPrivateKey::from_pkcs8_pem(pem).unwrap()
        };
        assert_eq!(persisted.to_public_key(), public);
        if mode == "replace" {
            assert!(saved.contains("[OTHER]\nregion=us-ashburn-1\n"));
            assert_eq!(fs::read_to_string(old_key).unwrap(), "previous key");
            assert!(text.contains(&format!("Deleted Api key with fingerprint: {FINGERPRINT}")));
        }
    }
}

#[test]
fn bootstrap_uploads_the_public_half_of_an_encrypted_local_key() {
    check_bootstrap_exchanges([(
        "encrypted-key",
        "fixture-passphrase\nfixture-passphrase\n".to_owned(),
    )]);
}

#[test]
fn bootstrap_leaves_no_staged_credentials_after_an_oversized_conflict_response() {
    check_bootstrap_exchanges([("oversized-conflict", "N/A\nN/A\n".to_owned())]);
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn bootstrap_does_not_upload_an_api_key_if_staging_directory_creation_fails() {
    check_bootstrap_exchanges([("staging-directory-fault", "N/A\nN/A\n".to_owned())]);
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn bootstrap_does_not_upload_when_staging_the_public_key_fails() {
    check_bootstrap_exchanges([("public-key-write-fault", "N/A\nN/A\n".to_owned())]);
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn bootstrap_does_not_upload_when_staging_the_private_key_fails() {
    check_bootstrap_exchanges([("private-key-write-fault", "N/A\nN/A\n".to_owned())]);
}

#[test]
fn bootstrap_validates_inputs_before_accepting_browser_credentials() {
    let _port = LOGIN_PORT.lock().unwrap();
    let home = tempfile::tempdir().unwrap();
    let oci = home.path().join(".oci");
    fs::create_dir(&oci).unwrap();
    let config = oci.join("config");
    fs::write(
        &config,
        "[DEFAULT]\nregion=us-phoenix-1\n[WORK]\nregion=us-ashburn-1\n",
    )
    .unwrap();

    let run = |args: &[&str], answers: &str| {
        let mut child = command(home.path())
            .args(["setup", "bootstrap"])
            .args(args)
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
        child.wait_with_output().unwrap()
    };

    let out = run(&[], "work\nxx-unknown-1\ny\n");
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Profile WORK already exists in config"));
    assert!(stdout.contains("xx-unknown-1 is not a valid region"));
    assert!(stdout.contains("'us-phoenix-1'"));

    fs::write(&config, "[WORK]\nregion=us-ashburn-1\n").unwrap();
    let out = run(&[], "");
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("Abort:"));
    let out = run(&[], "NEW\nxx-unknown-1\ny\n");
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(!String::from_utf8_lossy(&out.stdout).contains("already exists"));

    fs::write(&config, "no section header\n").unwrap();
    let out = run(&["--region", "us-phoenix-1"], "");
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("MissingSectionHeaderError"));

    fs::remove_file(&config).unwrap();
    let out = run(&[], "");
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("Abort:"));

    let port = tiny_http::Server::http("127.0.0.1:8181").unwrap();
    let out = run(&["--region", "us-phoenix-1"], "");
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("port 8181 is already in use"));
    drop(port);

    let out = run(
        &["--region", "us-phoenix-1", "--proxy", "file:///invalid"],
        "",
    );
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("Invalid proxy URL"));
    assert!(!config.exists());

    for (flags, message) in [
        (
            &["--profile-name", "."][..],
            "Profile name cannot be '.' or '..'",
        ),
        (&["--config-location", "."][..], "Is a directory"),
        (&["--connection-timeout", "-1"][..], "timeout"),
        (&["--cert-bundle", "missing.pem"][..], "missing.pem"),
    ] {
        let mut args = vec!["--region", "us-phoenix-1"];
        args.extend_from_slice(flags);
        let out = run(&args, "");
        assert_eq!(
            out.status.code(),
            Some(if flags[0] == "--profile-name" { 2 } else { 1 }),
            "{flags:?}: {out:?}"
        );
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(message),
            "{flags:?}: {out:?}"
        );
        assert!(!config.exists());
    }
}

#[test]
fn bootstrap_rejects_an_invalid_default_profile_before_using_a_custom_config() {
    let _port = LOGIN_PORT.lock().unwrap();
    let home = tempfile::tempdir().unwrap();
    fs::create_dir(home.path().join(".oci")).unwrap();
    for (data, error) in [
        (&b"missing header"[..], "MissingSectionHeaderError"),
        (&b"\xff"[..], "valid UTF-8"),
    ] {
        fs::write(home.path().join(".oci/config"), data).unwrap();
        let output = command(home.path())
            .args([
                "setup",
                "bootstrap",
                "--config-location",
                "custom-config",
                "--region",
                "us-phoenix-1",
            ])
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(error),
            "{output:?}"
        );
        assert!(!home.path().join("custom-config").exists());
    }
}

#[test]
fn bootstrap_validates_proxy_before_bundle_without_leaking_password() {
    // Bootstrap goes straight to the proxied helper, so a malformed proxy
    // wins over a missing bundle here (the opposite of service execution).
    let _port = LOGIN_PORT.lock().unwrap();
    let home = tempfile::tempdir().unwrap();
    fs::create_dir(home.path().join(".oci")).unwrap();
    for (proxy, bundle, expected) in [
        (
            "invalid://test:private@localhost:1",
            "missing.pem",
            "Invalid proxy URL",
        ),
        (
            "http://test:private@127.0.0.1:1",
            "missing.pem",
            "missing.pem",
        ),
    ] {
        let out = command(home.path())
            .args([
                "setup",
                "bootstrap",
                "--region",
                "us-phoenix-1",
                "--proxy",
                proxy,
                "--cert-bundle",
                bundle,
            ])
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stderr.contains(expected), "{stderr}");
        assert!(!stderr.contains("private") && !stdout.contains("private"));
        assert!(!home.path().join(".oci/config").exists());
    }
}
