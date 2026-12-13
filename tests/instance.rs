use base64::{engine::general_purpose::STANDARD, Engine};
use ring::signature::{UnparsedPublicKey, RSA_PKCS1_2048_8192_SHA256};
use rsa::pkcs1::EncodeRsaPublicKey;
use rsa::pkcs8::{DecodePublicKey, EncodePrivateKey, LineEnding};
use std::process::Command;
use std::time::Duration;
use tiny_http::{Response, Server};

fn cli() -> Command {
    authenticated("instance_principal")
}
fn authenticated(mode: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
    command
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .args(["iam", "region", "list", "--auth", mode, "--no-retry"]);
    command
}

#[test]
fn uses_a_temporary_session_key_and_never_sends_the_instance_key() {
    exchange(false, None, false);
}

#[test]
fn resource_v11_uses_instance_credentials_then_a_new_session() {
    exchange(true, None, false);
}

#[test]
fn resource_v11_rejects_missing_metadata_and_invalid_token_endpoints() {
    for failure in ["id", "url", "instance", "session", "token"] {
        exchange(true, Some(failure), false);
    }
}
#[test]
fn delegated_requests_sign_the_token_and_keep_it_out_of_federation() {
    exchange(false, None, true);
}
fn exchange(resource: bool, failure: Option<&str>, delegated: bool) {
    let server = Server::http("127.0.0.1:0").unwrap();
    let host = server.server_addr().to_string();
    let key = rsa::RsaPrivateKey::new(&mut rand::rngs::OsRng, 2048).unwrap();
    let pem = key.to_pkcs8_pem(LineEnding::LF).unwrap();
    let pair = rcgen::KeyPair::from_pem(&pem).unwrap();
    let mut params = rcgen::CertificateParams::default();
    params
        .distinguished_name
        .push(rcgen::DnType::OrganizationalUnitName, "opc-tenant:example");
    let cert = params.self_signed(&pair).unwrap().pem();
    let token = "eyJhbGciOiJSUzI1NiJ9.eyJleHAiOjQxMDI0NDQ4MDB9.YWJj";
    let base = format!("http://{host}");
    let home = tempfile::tempdir().unwrap();
    let mut cmd = if delegated {
        let config = home.path().join("config");
        let file = home.path().join("token");
        std::fs::write(&file, "  delegation-token\n").unwrap();
        std::fs::write(
            &config,
            format!("[DEFAULT]\ndelegation_token_file={}\n", file.display()),
        )
        .unwrap();
        let mut c = authenticated("instance_obo_user");
        c.arg("--config-file").arg(config);
        c
    } else if resource {
        let mut c = authenticated("resource_principal");
        c.env("OCI_RESOURCE_PRINCIPAL_VERSION", "1.1")
            .env("OCI_RESOURCE_PRINCIPAL_RPT_ENDPOINT", &base)
            .env("OCI_RESOURCE_PRINCIPAL_RPST_ENDPOINT", &base);
        c
    } else {
        cli()
    };
    cmd.args(["--auth-purpose", "service_Principal"])
        .env("OCI_METADATA_BASE_URL", format!("{base}/opc/v2"))
        .args(["--endpoint", &base]);
    let federation = format!("{base}/v1/x509");
    if delegated {
        cmd.env("OCI_CLI_FEDERATION_ENDPOINT", &federation);
    } else {
        cmd.env("OCI_CLI_FEDERATION_ENDPOINT", "invalid")
            .args(["--federation-endpoint", &federation]);
    }
    match failure {
        Some("url") => {
            cmd.env("OCI_RESOURCE_PRINCIPAL_RPT_ENDPOINT", "invalid");
        }
        Some("session") => {
            cmd.env("OCI_RESOURCE_PRINCIPAL_RPST_ENDPOINT", "invalid");
        }
        _ => {}
    }
    let child = std::thread::spawn(move || cmd.output().unwrap());
    let mut session = None;
    'rounds: for round in 0..2 {
        let mut paths = vec![];
        if resource {
            paths.push("/opc/v2/instance/id");
        }
        paths.extend([
            "/opc/v2/instance/region",
            "/opc/v2/identity/cert.pem",
            "/opc/v2/identity/key.pem",
            "/opc/v2/identity/intermediate.pem",
            "/v1/x509",
        ]);
        if resource {
            paths.extend([
                "/20180711/resourcePrincipalToken/instance-test",
                "/v1/resourcePrincipalSessionToken",
            ]);
        }
        paths.push("/20160918/regions");
        for path in paths {
            let mut req = server
                .recv_timeout(Duration::from_secs(15))
                .unwrap()
                .expect("expected request");
            assert_eq!(req.url(), path);
            if matches!(
                (failure, path),
                (Some("id"), "/opc/v2/instance/id")
                    | (Some("instance"), "/opc/v2/instance/region")
                    | (
                        Some("token"),
                        "/20180711/resourcePrincipalToken/instance-test"
                    )
            ) {
                req.respond(Response::empty(403)).unwrap();
                break 'rounds;
            }
            let header = |name: &'static str| {
                req.headers()
                    .iter()
                    .find(|h| h.field.equiv(name))
                    .unwrap()
                    .value
                    .as_str()
                    .to_owned()
            };
            let auth = header("authorization");
            let obo = req
                .headers()
                .iter()
                .find(|h| h.field.equiv("opc-obo-token"))
                .map(|h| h.value.as_str());
            assert_eq!(
                obo,
                (delegated && path == "/20160918/regions").then_some("delegation-token")
            );
            if path.starts_with("/opc/") {
                assert_eq!(auth, "Bearer Oracle");
            }
            let response = match path {
                "/opc/v2/instance/region" => "iad".into(),
                "/opc/v2/identity/key.pem" => pem.to_string(),
                "/v1/x509" => {
                    assert!(auth.contains("example/fed-x509/"));
                    let mut body = String::new();
                    req.as_reader().read_to_string(&mut body).unwrap();
                    assert!(!body.contains("PRIVATE KEY"));
                    let data: serde_json::Value = serde_json::from_str(&body).unwrap();
                    assert_eq!(
                        data["certificate"],
                        roci::federation::certificate(&cert).unwrap()
                    );
                    assert_eq!(
                        data.get("purpose").and_then(|v| v.as_str()),
                        (!resource && !delegated).then_some("SERVICE_PRINCIPAL")
                    );
                    let public = STANDARD
                        .decode(data["publicKey"].as_str().unwrap())
                        .unwrap();
                    session = Some(rsa::RsaPublicKey::from_public_key_der(&public).unwrap());
                    serde_json::json!({"token":token}).to_string()
                }
                "/opc/v2/instance/id" => "instance-test".into(),
                "/20180711/resourcePrincipalToken/instance-test" => {
                    assert!(auth.contains(&format!("ST${token}")));
                    assert_eq!(req.method().as_str(), "GET");
                    r#"{"resourcePrincipalToken":"rpt","servicePrincipalSessionToken":"spst"}"#
                        .into()
                }
                "/v1/resourcePrincipalSessionToken" => {
                    assert!(auth.contains(&format!("ST${token}")));
                    assert_eq!(req.method().as_str(), "POST");
                    let body: serde_json::Value = serde_json::from_reader(req.as_reader()).unwrap();
                    assert_eq!(body["resourcePrincipalToken"], "rpt");
                    assert_eq!(body["servicePrincipalSessionToken"], "spst");
                    let bytes = STANDARD
                        .decode(body["sessionPublicKey"].as_str().unwrap())
                        .unwrap();
                    let key = rsa::RsaPublicKey::from_public_key_der(&bytes).unwrap();
                    assert_ne!(session.as_ref(), Some(&key));
                    session = Some(key);
                    serde_json::json!({"token":token}).to_string()
                }
                "/20160918/regions" => {
                    assert!(auth.contains(&format!("ST${token}")));
                    let signature = STANDARD
                        .decode(
                            auth.split("signature=\"")
                                .nth(1)
                                .unwrap()
                                .trim_end_matches('"'),
                        )
                        .unwrap();
                    let mut message = format!(
                        "date: {}\n(request-target): get {path}\nhost: {host}",
                        header("date")
                    );
                    if delegated {
                        assert!(auth.contains("host opc-obo-token"));
                        message.push_str("\nopc-obo-token: delegation-token");
                    }
                    let public = session.as_ref().unwrap().to_pkcs1_der().unwrap();
                    UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, public.as_bytes())
                        .verify(message.as_bytes(), &signature)
                        .unwrap();
                    "[]".into()
                }
                _ => cert.clone(),
            };
            let status = if round == 0 && path == "/20160918/regions" {
                401
            } else {
                200
            };
            req.respond(Response::from_string(response).with_status_code(status))
                .unwrap();
            if matches!(
                (failure, path),
                (Some("url"), "/opc/v2/instance/id") | (Some("session"), "/v1/x509")
            ) {
                break 'rounds;
            }
        }
    }
    let result = child.join().unwrap();
    assert_eq!(result.status.success(), failure.is_none(), "{result:?}");
}

#[test]
fn failed_metadata_or_federation_never_falls_back_to_config() {
    let key = rsa::RsaPrivateKey::new(&mut rand::rngs::OsRng, 2048).unwrap();
    let pem = key.to_pkcs8_pem(LineEnding::LF).unwrap();
    let pair = rcgen::KeyPair::from_pem(&pem).unwrap();
    let mut params = rcgen::CertificateParams::default();
    params
        .distinguished_name
        .push(rcgen::DnType::OrganizationalUnitName, "opc-tenant:example");
    let cert = params.clone().self_signed(&pair).unwrap().pem();
    params.distinguished_name.push(
        rcgen::DnType::OrganizationalUnitName,
        "opc-tenant:bad\"tenant",
    );
    let bad_id = params.self_signed(&pair).unwrap().pem();
    for scenario in [
        "region",
        "bad-region",
        "bad-url",
        "cert",
        "pem",
        "der",
        "key",
        "bad-key",
        "chain",
        "bad-chain",
        "bad-id",
        "fed",
        "json",
        "token",
        "expired",
        "origin",
        "service-region",
    ] {
        let server = Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.server_addr());
        let mut command = cli();
        command.env("OCI_METADATA_BASE_URL", &base);
        if !matches!(scenario, "bad-region" | "cert") {
            command
                .arg("--federation-endpoint")
                .arg(if scenario == "bad-url" {
                    "bad".to_owned()
                } else {
                    format!("{base}/x509")
                });
        }
        if scenario == "service-region" {
            command.args(["--region", "invalid/region"]);
        } else {
            command.args(["--endpoint", "invalid-url"]);
        }
        std::thread::scope(|scope| {
            let handler = scope.spawn(|| {
                while let Ok(req) = server.recv() {
                    let (name, data) = match req.url() {
                        "/instance/region" => (
                            "region",
                            if scenario == "bad-region" {
                                "invalid/region"
                            } else {
                                "IAD"
                            },
                        ),
                        "/identity/cert.pem" => (
                            "cert",
                            match scenario {
                                "pem" => "invalid",
                                "der" => {
                                    "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----"
                                }
                                "bad-id" => bad_id.as_str(),
                                _ => cert.as_str(),
                            },
                        ),
                        "/identity/key.pem" => (
                            "key",
                            if scenario == "bad-key" {
                                "invalid"
                            } else {
                                pem.as_str()
                            },
                        ),
                        "/identity/intermediate.pem" => (
                            "chain",
                            if scenario == "bad-chain" {
                                "invalid"
                            } else {
                                cert.as_str()
                            },
                        ),
                        "/x509" => (
                            "fed",
                            match scenario {
                                "json" => "!",
                                "token" => "{}",
                                "expired" => r#"{"token":"abc.eyJleHAiOjF9.abc"}"#,
                                _ => r#"{"token":"abc.eyJleHAiOjQxMDI0NDQ4MDB9.abc"}"#,
                            },
                        ),
                        _ => panic!("unexpected request"),
                    };
                    let status = if name == scenario { 404 } else { 200 };
                    let _ = req.respond(Response::from_string(data).with_status_code(status));
                }
            });
            let result = command.output().unwrap();
            server.unblock();
            handler.join().unwrap();
            assert_eq!(result.status.code(), Some(1), "{scenario}: {result:?}");
            let err = String::from_utf8(result.stderr).unwrap();
            assert!(
                !err.is_empty() && !err.contains("PRIVATE KEY"),
                "{scenario}"
            );
        });
    }
}

#[test]
fn resource_v11_requires_an_endpoint_even_with_explicit_path() {
    let result = authenticated("resource_principal")
        .env("OCI_RESOURCE_PRINCIPAL_VERSION", "1.1")
        .env("OCI_RESOURCE_PRINCIPAL_RPT_ID", "test")
        .env("OCI_RESOURCE_PRINCIPAL_RPT_PATH", "/custom/{id}")
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&result.stderr)
            .contains("resource_principal_token_endpoint must be provided"),
        "{result:?}"
    );
}

#[test]
fn delegation_errors_precede_metadata_access() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join("config");
    for (value, reason) in [
        (
            "",
            "Please specify the location of the delegation_token_file",
        ),
        (
            "delegation_token_file=~/missing",
            "delegation_token_file not found at",
        ),
        ("delegation_token_file=~/", "ERROR"),
        ("delegation_token_file=~/token", "invalid delegation token"),
    ] {
        std::fs::write(home.path().join("token"), "bad\nheader").unwrap();
        std::fs::write(&config, format!("[DEFAULT]\n{value}\n")).unwrap();
        let result = authenticated("instance_obo_user")
            .env("HOME", home.path())
            .arg("--config-file")
            .arg(&config)
            .output()
            .unwrap();
        assert!(!result.status.success());
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(reason),
            "{result:?}"
        );
    }
}
