use rsa::pkcs8::{EncodePrivateKey, LineEnding};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::Path,
    process::Command,
    sync::Arc,
    time::Duration,
};
use ureq::rustls::{pki_types::PrivatePkcs8KeyDer, ServerConfig, ServerConnection, StreamOwned};

fn profile(root: &Path) {
    let key = rsa::RsaPrivateKey::new(&mut rand::rngs::OsRng, 2048).unwrap();
    let pem = key.to_pkcs8_pem(LineEnding::LF).unwrap();
    fs::write(root.join("key"), pem.as_bytes()).unwrap();
    fs::write(
        root.join("config"),
        "[DEFAULT]\nregion=iad\nuser=test\ntenancy=test\nfingerprint=00\nkey_file=~/key\n",
    )
    .unwrap();
}
fn cli(root: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_roci"));
    cmd.env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .current_dir(root)
        .env("HOME", root)
        .env("OCI_CLI_SUPPRESS_FILE_PERMISSIONS_WARNING", "True")
        .args([
            "iam",
            "region",
            "list",
            "--config-file",
            "config",
            "--no-retry",
        ]);
    cmd
}

#[test]
fn cert_bundle_validation_precedes_requests() {
    let home = tempfile::tempdir().unwrap();
    profile(home.path());
    fs::write(home.path().join("invalid"), "no certs").unwrap();
    for (path, expected) in [
        (
            "missing",
            "BadParameter: Cannot find cert_bundle file: missing",
        ),
        ("invalid", "certificate"),
    ] {
        let out = cli(home.path())
            .args(["--endpoint", "http://localhost:1", "--cert-bundle", path])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1));
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(expected),
            "{out:?}"
        );
    }
}

#[test]
fn ca_bundle_priority_and_untrusted_server() {
    let home = tempfile::tempdir().unwrap();
    profile(home.path());
    let cert = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
    fs::write(home.path().join("trusted"), cert.cert.pem()).unwrap();
    let other = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
    fs::write(home.path().join("other"), other.cert.pem()).unwrap();
    #[expect(deprecated, reason = "Match the ring provider used by ureq 2.12")]
    let config = Arc::new(
        ServerConfig::builder_with_provider(Arc::new(
            ureq::rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![cert.cert.der().clone()],
            PrivatePkcs8KeyDer::from(cert.key_pair.serialize_der()).into(),
        )
        .unwrap(),
    );
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    for mode in ["flag", "oci", "requests", "curl", "unknown"] {
        let mut cmd = cli(home.path());
        cmd.args([
            "--endpoint",
            &format!("https://{}", listener.local_addr().unwrap()),
        ])
        .env("CURL_CA_BUNDLE", "other");
        match mode {
            "flag" => {
                cmd.env("OCI_CLI_CERT_BUNDLE", "other")
                    .args(["--cert-bundle", "~/trusted"]);
            }
            "oci" => {
                cmd.env("OCI_CLI_CERT_BUNDLE", "trusted")
                    .env("REQUESTS_CA_BUNDLE", "other");
            }
            "requests" => {
                cmd.env("REQUESTS_CA_BUNDLE", "trusted");
            }
            "curl" => {
                cmd.env("CURL_CA_BUNDLE", "trusted");
            }
            _ => {}
        }
        let child = std::thread::spawn(move || cmd.output().unwrap());
        let start = std::time::Instant::now();
        let socket = loop {
            if let Ok((client, _)) = listener.accept() {
                break client;
            }
            if child.is_finished() {
                panic!("{mode}: {:?}", child.join().unwrap());
            }
            assert!(start.elapsed() < Duration::from_secs(10));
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
        let mut headers = String::new();
        if mode == "unknown" {
            assert!(stream.read_line(&mut headers).is_err());
        } else {
            while !headers.ends_with("\r\n\r\n") {
                assert_ne!(stream.read_line(&mut headers).unwrap(), 0);
            }
            assert!(headers.starts_with("GET /20160918/regions HTTP/1.1"));
            assert!(headers.contains("test/test/00"));
            stream
                .get_mut()
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n[]")
                .unwrap();
            stream.get_mut().flush().unwrap();
        }
        drop(stream);
        let out = child.join().unwrap();
        assert_eq!(out.status.success(), mode != "unknown", "{out:?}");
    }
}
