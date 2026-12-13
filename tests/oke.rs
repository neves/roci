use base64::{engine::general_purpose::STANDARD, Engine};
use ring::signature::{UnparsedPublicKey, RSA_PKCS1_2048_8192_SHA256};
use rsa::{pkcs1::EncodeRsaPublicKey, pkcs8::DecodePublicKey};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    process::Command,
    sync::Arc,
    time::Duration,
};
use tiny_http::{Response, Server};
use ureq::rustls::{pki_types::PrivatePkcs8KeyDer, ServerConfig, ServerConnection, StreamOwned};
const TOKEN: &str = "eyJhbGciOiJSUzI1NiJ9.eyJleHAiOjQxMDI0NDQ4MDB9.YWJj";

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
            "oke_workload_identity",
            "--no-retry",
        ]);
    command
}

#[test]
fn workload_identity_requires_a_cluster_host() {
    let result = cli().output().unwrap();
    assert!(
        String::from_utf8_lossy(&result.stderr)
            .contains("Kubernetes service host was not provided"),
        "{result:?}"
    );
}

#[test]
fn workload_identity_validates_ca_and_service_tokens_before_exchange() {
    let home = tempfile::tempdir().unwrap();
    let ca = home.path().join("ca.crt");
    let empty = home.path().join("empty.crt");
    let token = home.path().join("pod");
    let expired = "eyJhbGciOiJSUzI1NiJ9.eyJleHAiOjF9.YWJj";
    std::fs::write(&token, expired).unwrap();
    std::fs::write(&empty, "").unwrap();
    let cert = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
    std::fs::write(&ca, cert.cert.pem()).unwrap();
    for (host, path, string, reason) in [
        ("invalid/path", &ca, Some(TOKEN), "invalid Kubernetes"),
        ("127.0.0.1", &empty, Some(TOKEN), "certificate"),
        (
            "127.0.0.1",
            &ca,
            Some(expired),
            "supplied service account token has expired",
        ),
        ("127.0.0.1", &ca, None, "Service account token at"),
        (
            "127.0.0.1",
            &ca,
            Some("e30.e30.YWJj"),
            "does not have an 'exp' field",
        ),
        ("127.0.0.1", &ca, Some("malformed"), "DecodeError"),
    ] {
        let mut command = cli();
        command
            .env("KUBERNETES_SERVICE_HOST", host)
            .env("OCI_KUBERNETES_SERVICE_ACCOUNT_CERT_PATH", path)
            .env("OCI_KUBERNETES_SERVICE_ACCOUNT_TOKEN_PATH", &token);
        if let Some(value) = string {
            command.env("OCI_KUBERNETES_SERVICE_ACCOUNT_TOKEN_STRING", value);
        }
        let result = command.output().unwrap();
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(reason),
            "{result:?}"
        );
    }
}

#[test]
fn workload_identity_binds_a_pod_key_and_verifies_the_cluster_ca() {
    let home = tempfile::tempdir().unwrap();
    let ca = home.path().join("ca.crt");
    let token = home.path().join("service-account");
    std::fs::write(&token, format!("{TOKEN}\n")).unwrap();
    let cert = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
    std::fs::write(&ca, cert.cert.pem()).unwrap();
    #[expect(deprecated, reason = "Match the ring provider used by the OKE client")]
    let config = Arc::new(
        ServerConfig::builder_with_provider(Arc::new(
            ureq::rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .expect("ring supports default TLS versions")
        .with_no_client_auth()
        .with_single_cert(
            vec![cert.cert.der().clone()],
            PrivatePkcs8KeyDer::from(cert.key_pair.serialize_der()).into(),
        )
        .unwrap(),
    );
    let listener = TcpListener::bind("127.0.0.1:12250").unwrap();
    listener.set_nonblocking(true).unwrap();
    for mode in [
        "untrusted",
        "inline",
        "file",
        "denied",
        "bad-base64",
        "bad-json",
        "missing-token",
        "bad-token",
    ] {
        let service = Server::http("127.0.0.1:0").unwrap();
        let host = service.server_addr().to_string();
        let mut command = cli();
        command
            .env("KUBERNETES_SERVICE_HOST", "127.0.0.1")
            .env("OCI_KUBERNETES_SERVICE_ACCOUNT_CERT_PATH", &ca)
            .env("OCI_KUBERNETES_SERVICE_ACCOUNT_TOKEN_PATH", &token)
            .args(["--endpoint", &format!("http://{host}")]);
        if mode == "untrusted" {
            let unknown = home.path().join("unknown.pem");
            std::fs::write(
                &unknown,
                rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()])
                    .unwrap()
                    .cert
                    .pem(),
            )
            .unwrap();
            command.env("OCI_KUBERNETES_SERVICE_ACCOUNT_CERT_PATH", unknown);
        }
        if mode != "file" {
            command.env("OCI_KUBERNETES_SERVICE_ACCOUNT_TOKEN_STRING", TOKEN);
        }
        let child = std::thread::spawn(move || command.output().unwrap());
        let start = std::time::Instant::now();
        let socket = loop {
            if let Ok((s, _)) = listener.accept() {
                break s;
            }
            if child.is_finished() {
                panic!("{:?}", child.join().unwrap());
            }
            assert!(start.elapsed() < Duration::from_secs(15));
            std::thread::sleep(Duration::from_millis(10));
        };
        socket.set_nonblocking(false).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut stream = BufReader::new(StreamOwned::new(
            ServerConnection::new(config.clone()).unwrap(),
            socket,
        ));
        if mode == "untrusted" {
            assert!(stream.read_line(&mut String::new()).is_err());
            let result = child.join().unwrap();
            assert!(!result.status.success());
            assert!(!String::from_utf8_lossy(&result.stderr).contains(TOKEN));
            continue;
        }
        let mut headers = String::new();
        while !headers.ends_with("\r\n\r\n") {
            assert_ne!(stream.read_line(&mut headers).unwrap(), 0);
        }
        assert!(headers.starts_with("POST /resourcePrincipalSessionTokens HTTP/1.1"));
        let header = |name: &str| {
            headers
                .lines()
                .filter_map(|l| l.split_once(": "))
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .unwrap()
                .1
        };
        assert_eq!(header("authorization"), format!("Bearer {TOKEN}"));
        assert!(!header("opc-request-id").is_empty());
        let mut body = vec![0; header("content-length").parse().unwrap()];
        stream.read_exact(&mut body).unwrap();
        let data: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let public = rsa::RsaPublicKey::from_public_key_der(
            &STANDARD.decode(data["podKey"].as_str().unwrap()).unwrap(),
        )
        .unwrap();
        let status = if mode == "denied" {
            "403 Forbidden"
        } else {
            "200 OK"
        };
        let response = match mode {
            "bad-base64" => "!".into(),
            "bad-json" => STANDARD.encode("invalid"),
            "missing-token" => STANDARD.encode("{}"),
            "bad-token" => STANDARD.encode(r#"{"token":"invalid"}"#),
            _ => STANDARD.encode(serde_json::json!({"token":format!("ST${TOKEN}")}).to_string()),
        };
        write!(
            stream.get_mut(),
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
            response.len()
        )
        .unwrap();
        stream.get_mut().flush().unwrap();
        drop(stream);
        let ok = matches!(mode, "inline" | "file");
        if ok {
            let req = service
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .unwrap();
            let field = |name: &'static str| {
                req.headers()
                    .iter()
                    .find(|h| h.field.equiv(name))
                    .unwrap()
                    .value
                    .as_str()
            };
            let auth = field("authorization");
            assert!(auth.contains(&format!("ST${TOKEN}")));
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
                field("date")
            );
            UnparsedPublicKey::new(
                &RSA_PKCS1_2048_8192_SHA256,
                public.to_pkcs1_der().unwrap().as_bytes(),
            )
            .verify(message.as_bytes(), &signature)
            .unwrap();
            req.respond(Response::from_string("[]")).unwrap();
        }
        drop(service);
        let result = child.join().unwrap();
        assert_eq!(result.status.success(), ok, "{mode}: {result:?}");
    }
}

#[test]
fn missing_ca_invalid_pem_and_missing_token_are_reported() {
    let home = tempfile::tempdir().unwrap();
    let ca = home.path().join("ca");
    let cert = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
    for contents in [
        None,
        Some("-----BEGIN CERTIFICATE-----\nbad!\n-----END CERTIFICATE-----\n".into()),
        Some(cert.cert.pem()),
    ] {
        if let Some(value) = contents {
            std::fs::write(&ca, value).unwrap();
        }
        let result = cli()
            .env("KUBERNETES_SERVICE_HOST", "127.0.0.1")
            .env("OCI_KUBERNETES_SERVICE_ACCOUNT_CERT_PATH", &ca)
            .env(
                "OCI_KUBERNETES_SERVICE_ACCOUNT_TOKEN_PATH",
                home.path().join("missing"),
            )
            .output()
            .unwrap();
        assert!(!result.status.success());
        assert!(!result.stderr.is_empty());
    }
}
