use base64::{engine::general_purpose::STANDARD, Engine};
use ring::signature::{UnparsedPublicKey, RSA_PKCS1_2048_8192_SHA256};
use rsa::pkcs1::EncodeRsaPublicKey;
use rsa::pkcs8::{DecodePublicKey, EncodePrivateKey, LineEnding};
use std::process::Command;
use std::time::Duration;
use tiny_http::{Response, Server};

fn cli() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
    command
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .args([
            "iam",
            "region",
            "list",
            "--auth",
            "instance_principal",
            "--no-retry",
        ]);
    command
}

#[test]
fn uses_a_temporary_session_key_and_never_sends_the_instance_key() {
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
    let mut cmd = cli();
    cmd.env("OCI_METADATA_BASE_URL", format!("{base}/opc/v2"))
        .args([
            "--endpoint",
            &base,
            "--federation-endpoint",
            &format!("{base}/v1/x509"),
        ]);
    let child = std::thread::spawn(move || cmd.output().unwrap());
    let mut session = None;
    for round in 0..2 {
        for path in [
            "/opc/v2/instance/region",
            "/opc/v2/identity/cert.pem",
            "/opc/v2/identity/key.pem",
            "/opc/v2/identity/intermediate.pem",
            "/v1/x509",
            "/20160918/regions",
        ] {
            let mut req = server
                .recv_timeout(Duration::from_secs(15))
                .unwrap()
                .expect("expected request");
            assert_eq!(req.url(), path);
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
                    let public = STANDARD
                        .decode(data["publicKey"].as_str().unwrap())
                        .unwrap();
                    session = Some(rsa::RsaPublicKey::from_public_key_der(&public).unwrap());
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
                    let message = format!(
                        "date: {}\n(request-target): get {path}\nhost: {host}",
                        header("date")
                    );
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
        }
    }
    let result = child.join().unwrap();
    assert!(result.status.success(), "{result:?}");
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
