use super::{check, support, versions};
use std::process::Command;

#[test]
fn pkcs8_request_signature_is_verified() {
    let mut case = versions().remove(0);
    case.argv = vec!["iam".into(), "region".into(), "list".into()];
    case.request = Some(
        serde_json::from_str(r#"{"path":"/20160918/regions","reply":[],"pkcs8":true}"#).unwrap(),
    );
    case.stdout.clear();
    check(&case).unwrap();
}

#[test]
fn security_token_signatures_use_the_session_id() {
    let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
    command
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .args(["iam", "region", "list", "--auth", "security_token"]);
    let exchange=serde_json::from_value(serde_json::json!({"path":"/20160918/regions","reply":[],"token":"eyJhbGciOiJSUzI1NiJ9.eyJleHAiOjQxMDI0NDQ4MDB9.YWJj"})).unwrap();
    let result = support::run(&mut command, &exchange).unwrap();
    assert!(result.status.success(), "{result:?}");
    assert!(result.stderr.is_empty());
}

#[test]
fn invalid_key_identifier_is_rejected_before_transport() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("key.pem");
    use rsa::pkcs1::{EncodeRsaPrivateKey, LineEnding};
    std::fs::write(
        &path,
        support::key()
            .to_pkcs1_pem(LineEnding::LF)
            .unwrap()
            .as_bytes(),
    )
    .unwrap();
    let config = home.path().join("config");
    std::fs::write(
        &config,
        format!(
            "[DEFAULT]\nregion=iad\ntenancy=test\nuser=bad\"user\nfingerprint=test\nkey_file={}\n",
            path.display()
        ),
    )
    .unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_roci"))
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .env("OCI_CLI_SUPPRESS_FILE_PERMISSIONS_WARNING", "True")
        .args([
            "iam",
            "region",
            "list",
            "--endpoint",
            "http://127.0.0.1:1",
            "--no-retry",
            "--config-file",
        ])
        .arg(config)
        .output()
        .unwrap();
    assert_eq!(result.stderr, b"invalid signing key identifier\n");
}

#[test]
fn resource_principals_use_inline_or_file_credentials() {
    use rsa::pkcs8::{EncodePrivateKey, LineEnding};
    let home = tempfile::tempdir().unwrap();
    let key = support::key().to_pkcs8_pem(LineEnding::LF).unwrap();
    let token = "eyJhbGciOiJSUzI1NiJ9.eyJleHAiOjQxMDI0NDQ4MDB9.YWJj";
    let pem = home.path().join("key");
    let rpst = home.path().join("rpst");
    std::fs::write(&pem, key.as_bytes()).unwrap();
    std::fs::write(&rpst, token).unwrap();
    for file in [true, false] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
        command
            .env_clear()
            .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
            .env("OCI_RESOURCE_PRINCIPAL_VERSION", "2.2")
            .env("OCI_RESOURCE_PRINCIPAL_REGION", "us-ashburn-1")
            .env(
                "OCI_RESOURCE_PRINCIPAL_RPST",
                if file { rpst.to_str().unwrap() } else { token },
            )
            .env(
                "OCI_RESOURCE_PRINCIPAL_PRIVATE_PEM",
                if file {
                    pem.to_str().unwrap()
                } else {
                    key.as_str()
                },
            )
            .args(["iam", "region", "list", "--auth", "resource_principal"]);
        let exchange = serde_json::from_value(
            serde_json::json!({"path":"/20160918/regions","reply":[],"token":token}),
        )
        .unwrap();
        let result = support::run(&mut command, &exchange).unwrap();
        assert!(result.status.success(), "{result:?}");
        assert!(result.stderr.is_empty());
    }
}

#[test]
fn malformed_resource_credentials_stop_before_transport() {
    for (version, token, key, pass, reason) in [
        ("", "", "", "", "is not defined"),
        (
            "unknown",
            "",
            "",
            "",
            "Unsupported OCI_RESOURCE_PRINCIPAL_VERSION",
        ),
        ("2.2", "", "", "", "session_token was not provided"),
        ("2.2", "mock", "", "", "private_key must be provided"),
        ("2.2", "mock", "bad", "pass", "InvalidPrivateKey"),
        ("2.2", "mock", "bad", "/missing/example/roci/mock", ""),
        ("2.2", "mock", "valid", "", "Not enough segments"),
    ] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_roci"));
        cmd.env_clear()
            .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
            .args(["iam", "region", "list", "--auth", "resource_principal"]);
        for (k, v) in [
            ("VERSION", version),
            ("RPST", token),
            ("PRIVATE_PEM", key),
            ("PRIVATE_PEM_PASSPHRASE", pass),
        ] {
            if v == "valid" {
                use rsa::pkcs8::{EncodePrivateKey, LineEnding};
                cmd.env(
                    format!("OCI_RESOURCE_PRINCIPAL_{k}"),
                    support::key()
                        .to_pkcs8_pem(LineEnding::LF)
                        .unwrap()
                        .as_str(),
                );
            } else if !v.is_empty() {
                cmd.env(format!("OCI_RESOURCE_PRINCIPAL_{k}"), v);
            }
        }
        let result = cmd.output().unwrap();
        assert_eq!(result.status.code(), Some(1));
        assert!(
            !result.stderr.is_empty() && String::from_utf8_lossy(&result.stderr).contains(reason),
            "{result:?}"
        );
    }
}

#[test]
fn unauthorized_resource_principal_reloads_files_only_once() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use ring::signature::{UnparsedPublicKey, RSA_PKCS1_2048_8192_SHA256};
    use rsa::pkcs1::EncodeRsaPublicKey;
    use rsa::pkcs8::{EncodePrivateKey, LineEnding};
    use tiny_http::{Response, Server};
    let old = support::key();
    let fresh = rsa::RsaPrivateKey::new(&mut rand::rngs::OsRng, 2048).unwrap();
    let home = tempfile::tempdir().unwrap();
    let pem = home.path().join("key");
    let token = home.path().join("rpst");
    let first = "eyJhbGciOiJSUzI1NiJ9.eyJleHAiOjQxMDI0NDQ4MDB9.YWJj";
    let second = "eyJhbGciOiJSUzI1NiJ9.eyJleHAiOjQxMDI0NDQ4MDB9.ZGVm";
    for status in [200, 401, 0] {
        std::fs::write(&pem, old.to_pkcs8_pem(LineEnding::LF).unwrap().as_bytes()).unwrap();
        std::fs::write(&token, first).unwrap();
        let server = Server::http("127.0.0.1:0").unwrap();
        let host = server.server_addr().to_string();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_roci"));
        cmd.env_clear()
            .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
            .env("OCI_RESOURCE_PRINCIPAL_VERSION", "2.2")
            .env("OCI_RESOURCE_PRINCIPAL_RPST", &token)
            .env("OCI_RESOURCE_PRINCIPAL_PRIVATE_PEM", &pem)
            .args([
                "iam",
                "region",
                "list",
                "--auth",
                "resource_principal",
                "--no-retry",
                "--endpoint",
                &format!("http://{host}"),
            ]);
        let child = std::thread::spawn(move || cmd.output().unwrap());
        for (attempt, (key, id)) in [(old, first), (&fresh, second)].into_iter().enumerate() {
            let req = server
                .recv_timeout(std::time::Duration::from_secs(10))
                .unwrap()
                .unwrap();
            let header = |name: &'static str| {
                req.headers()
                    .iter()
                    .find(|h| h.field.equiv(name))
                    .unwrap()
                    .value
                    .as_str()
            };
            let auth = header("authorization");
            assert!(auth.contains(&format!("keyId=\"ST${id}\"")));
            let signature = STANDARD
                .decode(
                    auth.split("signature=\"")
                        .nth(1)
                        .unwrap()
                        .trim_end_matches('"'),
                )
                .unwrap();
            let message = format!(
                "date: {}\n(request-target): get /20160918/regions\nhost: {host}",
                header("date")
            );
            let public = key.to_public_key().to_pkcs1_der().unwrap();
            UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, public.as_bytes())
                .verify(message.as_bytes(), &signature)
                .unwrap();
            if attempt == 0 {
                std::fs::write(&token, second).unwrap();
                if status == 0 {
                    std::fs::remove_file(&pem).unwrap();
                } else {
                    std::fs::write(&pem, fresh.to_pkcs8_pem(LineEnding::LF).unwrap().as_bytes())
                        .unwrap();
                }
            }
            let code = if attempt == 0 { 401 } else { status };
            req.respond(
                Response::from_string(if code == 200 {
                    "[]"
                } else {
                    r#"{"code":"NotAuthenticated","message":"expired"}"#
                })
                .with_status_code(code),
            )
            .unwrap();
            if status == 0 {
                break;
            }
        }
        assert!(server
            .recv_timeout(std::time::Duration::from_millis(200))
            .unwrap()
            .is_none());
        drop(server);
        let result = child.join().unwrap();
        assert_eq!(result.status.success(), status == 200, "{result:?}");
    }
}

#[test]
fn resource_key_pairs_sign_token_exchange_with_versioned_ids_and_paths() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use rsa::pkcs8::{EncodePrivateKey, EncodePublicKey, LineEnding};
    use tiny_http::{Response, Server};
    let key = support::key();
    let pem = key.to_pkcs8_pem(LineEnding::LF).unwrap();
    let public = STANDARD.encode(key.to_public_key().to_public_key_der().unwrap().as_bytes());
    let token = "eyJhbGciOiJSUzI1NiJ9.eyJleHAiOjQxMDI0NDQ4MDB9.YWJj";
    for (version, path, expected) in [
        ("2.1", "/unused", "/20180711/resourcePrincipalTokenV2/child"),
        (
            "2.1.1",
            "/unused",
            "/20180711/resourcePrincipalTokenV2/child",
        ),
        ("2.1.2", "", "/20180711/resourcePrincipalTokenV212/child"),
        ("2.1.2", "/path/{}", "/path/child"),
        ("2.1.2", "/custom", "/custom/child"),
        ("2.1.2", "/custom/", "/custom/child"),
    ] {
        let server = Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.server_addr());
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_roci"));
        cmd.env_clear()
            .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
            .env("OCI_RESOURCE_PRINCIPAL_VERSION", version)
            .env("OCI_RESOURCE_PRINCIPAL_RPT_ENDPOINT", &base)
            .env("OCI_RESOURCE_PRINCIPAL_RPST_ENDPOINT", &base)
            .env("OCI_RESOURCE_PRINCIPAL_PRIVATE_PEM", pem.as_str())
            .env("OCI_RESOURCE_PRINCIPAL_RESOURCE_ID", "child")
            .env("OCI_RESOURCE_PRINCIPAL_TENANCY_ID", "tenant")
            .env("OCI_RESOURCE_PRINCIPAL_SECURITY_CONTEXT", "context")
            .env("OCI_RESOURCE_PRINCIPAL_RPT_PATH", path)
            .args([
                "iam",
                "region",
                "list",
                "--auth",
                "resource_principal",
                "--endpoint",
                &base,
            ]);
        let child = std::thread::spawn(move || cmd.output().unwrap());
        let id = if version == "2.1" {
            "resource/v2.1/child".to_owned()
        } else {
            format!("resource/v{version}/tenant/child")
        };
        for (index, target) in [
            expected,
            "/v1/resourcePrincipalSessionToken",
            "/20160918/regions",
        ]
        .into_iter()
        .enumerate()
        {
            let mut req = server
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
                .unwrap();
            assert_eq!(req.url(), target);
            let header = |name: &'static str| {
                req.headers()
                    .iter()
                    .find(|h| h.field.equiv(name))
                    .map(|h| h.value.as_str())
            };
            let expected_id = if index == 2 {
                format!("ST${token}")
            } else {
                id.clone()
            };
            assert!(header("authorization")
                .unwrap()
                .contains(&format!("keyId=\"{expected_id}\"")));
            assert_eq!(
                header("security-context"),
                (version == "2.1.2" && index == 0).then_some("context")
            );
            let response = match index {
                0 => {
                    serde_json::json!({"resourcePrincipalToken":"rpt","servicePrincipalSessionToken":"spst"})
                }
                1 => {
                    let body: serde_json::Value = serde_json::from_reader(req.as_reader()).unwrap();
                    assert_eq!(body["sessionPublicKey"], public);
                    serde_json::json!({"token":token})
                }
                _ => serde_json::json!([]),
            };
            req.respond(Response::from_string(response.to_string()))
                .unwrap();
        }
        let output = child.join().unwrap();
        assert!(output.status.success(), "{output:?}");
    }
}

#[test]
fn resource_key_pair_requires_credentials_before_sending_requests() {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_roci"));
    cmd.env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .env("OCI_RESOURCE_PRINCIPAL_VERSION", "2.1.1")
        .args([
            "iam",
            "region",
            "list",
            "--auth",
            "resource_principal",
            "--endpoint",
            "http://localhost:1",
        ]);
    for (name, value, message) in [
        (
            "RPT_ENDPOINT",
            "http://localhost:1",
            "resource_principal_token_endpoint must be provided",
        ),
        (
            "RPST_ENDPOINT",
            "http://localhost:1",
            "resource_principal_session_token_endpoint must be provided",
        ),
        ("RESOURCE_ID", "child", "resource_id should be provided"),
        ("PRIVATE_PEM", "bad key", "private_key should be provided"),
        ("TENANCY_ID", "tenant", "tenancy_id should be provided"),
    ] {
        let result = cmd.output().unwrap();
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(message),
            "{result:?}"
        );
        cmd.env(format!("OCI_RESOURCE_PRINCIPAL_{name}"), value);
    }
}

#[test]
fn resource_key_pair_rejects_broken_sources_and_endpoints() {
    use rsa::pkcs8::{EncodePrivateKey, LineEnding};
    let pem = support::key().to_pkcs8_pem(LineEnding::LF).unwrap();
    let missing = tempfile::tempdir().unwrap();
    let path = missing.path().join("missing.pem");
    let base = "http://127.0.0.1:1";
    for (key, rpt, rpst, message) in [
        (path.to_str().unwrap(), base, base, "missing"),
        ("not a key", base, base, "InvalidPrivateKey"),
        (
            pem.as_str(),
            "http://invalid.example",
            base,
            "expected an HTTPS",
        ),
        (
            pem.as_str(),
            base,
            "http://invalid.example",
            "expected an HTTPS",
        ),
        (pem.as_str(), base, base, "127.0.0.1"),
    ] {
        let result = Command::new(env!("CARGO_BIN_EXE_roci"))
            .env_clear()
            .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
            .env("OCI_RESOURCE_PRINCIPAL_VERSION", "2.1")
            .env("OCI_RESOURCE_PRINCIPAL_RPT_ENDPOINT", rpt)
            .env("OCI_RESOURCE_PRINCIPAL_RPST_ENDPOINT", rpst)
            .env("OCI_RESOURCE_PRINCIPAL_PRIVATE_PEM", key)
            .env("OCI_RESOURCE_PRINCIPAL_RESOURCE_ID", "child")
            .args([
                "iam",
                "region",
                "list",
                "--auth",
                "resource_principal",
                "--endpoint",
                base,
            ])
            .output()
            .unwrap();
        assert!(!result.status.success());
        if message != "missing" {
            assert!(
                String::from_utf8_lossy(&result.stderr).contains(message),
                "{result:?}"
            );
        }
    }
}

#[test]
fn nested_resource_session_uses_leaf_then_parent_credentials() {
    use rsa::pkcs8::{EncodePrivateKey, LineEnding};
    use tiny_http::{Header, Response, Server};
    let pem = support::key().to_pkcs8_pem(LineEnding::LF).unwrap();
    let leaf = "eyJhbGciOiJSUzI1NiJ9.eyJleHAiOjQxMDI0NDQ4MDB9.YWJj";
    let parent = "eyJhbGciOiJSUzI1NiJ9.eyJleHAiOjQxMDI0NDQ4MDB9.ZGVm";
    let root = "eyJhbGciOiJSUzI1NiJ9.eyJleHAiOjQxMDI0NDQ4MDB9.Z2hp";
    for next in [None, Some("/parent"), Some("/root")] {
        let server = Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.server_addr());
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_roci"));
        cmd.env_clear()
            .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
            .env("OCI_RESOURCE_PRINCIPAL_VERSION", "3.0")
            .env("OCI_RESOURCE_PRINCIPAL_VERSION_FOR_LEAF_RESOURCE", "2.2")
            .env("OCI_RESOURCE_PRINCIPAL_RPST_FOR_LEAF_RESOURCE", leaf)
            .env(
                "OCI_RESOURCE_PRINCIPAL_PRIVATE_PEM_FOR_LEAF_RESOURCE",
                pem.as_str(),
            )
            .env(
                "OCI_RESOURCE_PRINCIPAL_RPT_URL_FOR_PARENT_RESOURCE",
                format!("{base}/parent"),
            )
            .env(
                "OCI_RESOURCE_PRINCIPAL_RPST_ENDPOINT_FOR_PARENT_RESOURCE",
                &base,
            )
            .args([
                "iam",
                "region",
                "list",
                "--auth",
                "resource_principal",
                "--endpoint",
                &base,
            ]);
        let child = std::thread::spawn(move || cmd.output().unwrap());
        let post = "/v1/resourcePrincipalSessionToken";
        let mut steps = vec![("/parent", leaf), (post, leaf)];
        match next {
            Some("/root") => steps.extend([
                ("/parent", leaf),
                (post, leaf),
                ("/root", parent),
                (post, parent),
                ("/20160918/regions", root),
            ]),
            Some(_) => {}
            None => steps.push(("/20160918/regions", parent)),
        }
        for (target, id) in steps {
            let req = server
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
                .unwrap();
            assert_eq!(req.url(), target);
            let auth = req
                .headers()
                .iter()
                .find(|h| h.field.equiv("authorization"))
                .unwrap()
                .value
                .as_str();
            assert!(auth.contains(&format!("ST${id}")));
            let mut response = Response::from_string(if target == post {
                serde_json::json!({"token":if id==leaf{parent}else{root}}).to_string()
            } else if target == "/20160918/regions" {
                "[]".to_owned()
            } else {
                r#"{"resourcePrincipalToken":"rpt","servicePrincipalSessionToken":"spst"}"#
                    .to_owned()
            });
            if target == "/parent" {
                if let Some(path) = next {
                    response.add_header(
                        Header::from_bytes("opc-parent-rpt-url", format!("{base}{path}")).unwrap(),
                    );
                }
            }
            req.respond(response).unwrap();
        }
        let output = child.join().unwrap();
        if next == Some("/parent") {
            assert!(
                String::from_utf8_lossy(&output.stderr).contains("detected a cycle"),
                "{output:?}"
            );
        } else {
            assert!(output.status.success(), "{output:?}");
        }
    }
}

#[test]
fn unsupported_nested_versions_match_reference_signer_errors() {
    use rsa::pkcs8::{EncodePrivateKey, LineEnding};
    let pem = support::key().to_pkcs8_pem(LineEnding::LF).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_roci"))
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .env("OCI_RESOURCE_PRINCIPAL_VERSION", "3.0")
        .env("OCI_RESOURCE_PRINCIPAL_VERSION_FOR_LEAF_RESOURCE", "2.1")
        .args([
            "iam",
            "region",
            "list",
            "--auth",
            "resource_principal",
            "--endpoint",
            "http://localhost:1",
        ])
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&result.stderr)
        .contains("resource_principal_token_endpoint must be provided"));
    for (version,expected) in [
        ("unknown","Unsupported OCI_RESOURCE_PRINCIPAL_VERSION_FOR_LEAF_RESOURCE: unknown"),
        ("2.1","InvalidResourcePrincipalArguments: Resource Id or Tenancy Id or OCI_RESOURCE_PRINCIPAL_VERSION is missing"),
        ("2.2","resource_principal_session_token_endpoint must be provided"),
    ]{
        let output=Command::new(env!("CARGO_BIN_EXE_roci"))
            .env_clear().envs(std::env::vars().filter(|(k,_)|k=="LLVM_PROFILE_FILE"))
            .env("OCI_RESOURCE_PRINCIPAL_VERSION","3.0")
            .env("OCI_RESOURCE_PRINCIPAL_VERSION_FOR_LEAF_RESOURCE",version)
            .env("OCI_RESOURCE_PRINCIPAL_RPT_ENDPOINT_FOR_LEAF_RESOURCE","http://localhost:1")
            .env("OCI_RESOURCE_PRINCIPAL_RPST_ENDPOINT_FOR_LEAF_RESOURCE","http://localhost:1")
            .env("OCI_RESOURCE_PRINCIPAL_RESOURCE_ID_FOR_LEAF_RESOURCE","child")
            .env("OCI_RESOURCE_PRINCIPAL_TENANCY_ID_FOR_LEAF_RESOURCE","tenant")
            .env("OCI_RESOURCE_PRINCIPAL_RPST_FOR_LEAF_RESOURCE","eyJhbGciOiJSUzI1NiJ9.eyJleHAiOjQxMDI0NDQ4MDB9.YWJj")
            .env("OCI_RESOURCE_PRINCIPAL_PRIVATE_PEM_FOR_LEAF_RESOURCE",pem.as_str())
            .args(["iam","region","list","--auth","resource_principal","--endpoint","http://localhost:1"])
            .output().unwrap();
        assert!(String::from_utf8_lossy(&output.stderr).contains(expected),"{output:?}");
    }
}

#[test]
fn nested_exchange_rejects_missing_or_untrusted_parent_urls() {
    use rsa::pkcs8::{EncodePrivateKey, LineEnding};
    let pem = support::key().to_pkcs8_pem(LineEnding::LF).unwrap();
    let base = "http://127.0.0.1:1";
    for (session, parent, reason) in [
        ("http://invalid.example", None, "expected an HTTPS"),
        (base, None, "resource_principal_rpt_url should be present"),
        (base, Some("invalid"), "relative URL"),
        (base, Some("http://invalid.example"), "expected an HTTPS"),
        (base, Some(base), "127.0.0.1"),
    ] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_roci"));
        cmd.env_clear()
            .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
            .env("OCI_RESOURCE_PRINCIPAL_VERSION", "3.0")
            .env("OCI_RESOURCE_PRINCIPAL_VERSION_FOR_LEAF_RESOURCE", "2.2")
            .env(
                "OCI_RESOURCE_PRINCIPAL_RPST_FOR_LEAF_RESOURCE",
                "eyJhbGciOiJSUzI1NiJ9.eyJleHAiOjQxMDI0NDQ4MDB9.YWJj",
            )
            .env(
                "OCI_RESOURCE_PRINCIPAL_PRIVATE_PEM_FOR_LEAF_RESOURCE",
                pem.as_str(),
            )
            .env(
                "OCI_RESOURCE_PRINCIPAL_RPST_ENDPOINT_FOR_PARENT_RESOURCE",
                session,
            )
            .args([
                "iam",
                "region",
                "list",
                "--auth",
                "resource_principal",
                "--endpoint",
                base,
            ]);
        if let Some(url) = parent {
            cmd.env("OCI_RESOURCE_PRINCIPAL_RPT_URL_FOR_PARENT_RESOURCE", url);
        }
        let result = cmd.output().unwrap();
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(reason),
            "{result:?}"
        );
    }
    let result = Command::new(env!("CARGO_BIN_EXE_roci"))
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .env("OCI_RESOURCE_PRINCIPAL_VERSION", "3.0")
        .env("OCI_RESOURCE_PRINCIPAL_VERSION_FOR_LEAF_RESOURCE", "1.1")
        .env("OCI_RESOURCE_PRINCIPAL_RPT_ID_FOR_LEAF_RESOURCE", "child")
        .args([
            "iam",
            "region",
            "list",
            "--auth",
            "resource_principal",
            "--endpoint",
            base,
        ])
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&result.stderr)
            .contains("resource_principal_token_endpoint must be provided"),
        "{result:?}"
    );
}

#[test]
fn nested_exchange_stops_when_a_parent_refresh_fails() {
    use rsa::pkcs8::{EncodePrivateKey, LineEnding};
    use tiny_http::{Header, Response, Server};
    let pem = support::key().to_pkcs8_pem(LineEnding::LF).unwrap();
    let token = "eyJhbGciOiJSUzI1NiJ9.eyJleHAiOjQxMDI0NDQ4MDB9.YWJj";
    let home = tempfile::tempdir().unwrap();
    let key = home.path().join("leaf.pem");
    for failure in [2, 3, 5] {
        std::fs::write(&key, pem.as_bytes()).unwrap();
        let server = Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.server_addr());
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_roci"));
        cmd.env_clear()
            .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
            .env("OCI_RESOURCE_PRINCIPAL_VERSION", "3.0")
            .env("OCI_RESOURCE_PRINCIPAL_VERSION_FOR_LEAF_RESOURCE", "2.2")
            .env("OCI_RESOURCE_PRINCIPAL_RPST_FOR_LEAF_RESOURCE", token)
            .env("OCI_RESOURCE_PRINCIPAL_PRIVATE_PEM_FOR_LEAF_RESOURCE", &key)
            .env(
                "OCI_RESOURCE_PRINCIPAL_RPT_URL_FOR_PARENT_RESOURCE",
                format!("{base}/parent"),
            )
            .env(
                "OCI_RESOURCE_PRINCIPAL_RPST_ENDPOINT_FOR_PARENT_RESOURCE",
                &base,
            )
            .args([
                "iam",
                "region",
                "list",
                "--auth",
                "resource_principal",
                "--endpoint",
                &base,
            ]);
        let child = std::thread::spawn(move || cmd.output().unwrap());
        for index in 1..=failure {
            let req = server
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
                .unwrap();
            if index == failure && failure != 2 {
                req.respond(Response::empty(403)).unwrap();
            } else if index % 2 == 1 {
                let response = Response::from_string(
                    r#"{"resourcePrincipalToken":"rpt","servicePrincipalSessionToken":"spst"}"#,
                )
                .with_header(
                    Header::from_bytes("opc-parent-rpt-url", format!("{base}/root")).unwrap(),
                );
                req.respond(response).unwrap();
            } else {
                if failure == 2 {
                    std::fs::remove_file(&key).unwrap();
                }
                req.respond(Response::from_string(
                    serde_json::json!({"token":token}).to_string(),
                ))
                .unwrap();
            }
        }
        drop(server);
        let result = child.join().unwrap();
        assert!(!result.status.success());
        assert!(result.stdout.is_empty());
    }
}

#[test]
fn nested_resource_credentials_require_a_leaf_version() {
    let output = Command::new(env!("CARGO_BIN_EXE_roci"))
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .env("OCI_RESOURCE_PRINCIPAL_VERSION", "3.0")
        .args([
            "iam",
            "region",
            "list",
            "--auth",
            "resource_principal",
            "--endpoint",
            "http://localhost:1",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr).trim(),
        "OSError: Unsupported OCI_RESOURCE_PRINCIPAL_VERSION_FOR_LEAF_RESOURCE: None"
    );
}

#[test]
fn environment_credentials_override_profiles_or_replace_them_entirely() {
    use rsa::pkcs8::{EncodePrivateKey, LineEnding};
    let key = support::key().to_pkcs8_pem(LineEnding::LF).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let partial = dir.path().join("partial");
    std::fs::write(&partial,"[DEFAULT]\nregion=iad\nuser=wrong\ntenancy=test-tenancy\nfingerprint=test-fingerprint\nkey_file=~/.oci/key.pem\n").unwrap();
    let exchange =
        serde_json::from_value(serde_json::json!({"path":"/20160918/regions","reply":[]})).unwrap();
    for mode in ["inline", "file", "partial"] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_roci"));
        cmd.env_clear()
            .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
            .args(["iam", "region", "list", "--debug", "--config-file"])
            .env("OCI_CLI_USER", "test-user")
            .env("OCI_CLI_SUPPRESS_FILE_PERMISSIONS_WARNING", "True");
        if mode == "partial" {
            cmd.arg(&partial);
        } else {
            cmd.arg(dir.path().join("absent"))
                .env("OCI_CLI_TENANCY", "test-tenancy")
                .env("OCI_CLI_FINGERPRINT", "test-fingerprint");
            if mode == "inline" {
                cmd.env("OCI_CLI_KEY_CONTENT", key.as_str())
                    .env("OCI_CLI_KEY_FILE", "invalid")
                    .args(["--region", "iad"]);
            } else {
                cmd.env("OCI_CLI_KEY_FILE", "~/.oci/key.pem")
                    .env("OCI_CLI_REGION", "iad");
            }
        }
        let output = support::run(&mut cmd, &exchange).unwrap();
        assert!(output.status.success(), "{mode}: {output:?}");
        assert!(!String::from_utf8_lossy(&output.stderr).contains("PRIVATE KEY"));
    }
}

#[test]
fn malformed_inline_key_stops_before_sending_a_request() {
    let output = Command::new(env!("CARGO_BIN_EXE_roci"))
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .args([
            "iam",
            "region",
            "list",
            "--region",
            "iad",
            "--endpoint",
            "http://127.0.0.1:1",
            "--no-retry",
        ])
        .env("OCI_CLI_TENANCY", "test-tenancy")
        .env("OCI_CLI_USER", "test-user")
        .env("OCI_CLI_FINGERPRINT", "test-fingerprint")
        .env("OCI_CLI_KEY_CONTENT", "private-test-value")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(
        !error.contains("private-test-value")
            && !error.contains("environment variable")
            && !error.contains("127.0.0.1"),
        "{error}"
    );
}
