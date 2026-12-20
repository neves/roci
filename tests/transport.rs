use rsa::pkcs8::{EncodePrivateKey, LineEnding};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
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

fn tls_server(cert: &rcgen::CertifiedKey) -> Arc<ServerConfig> {
    #[expect(deprecated, reason = "Match the ring provider used by ureq 2.12")]
    Arc::new(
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
    )
}

#[test]
fn ca_bundle_priority_and_untrusted_server() {
    let home = tempfile::tempdir().unwrap();
    profile(home.path());
    let cert = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
    fs::write(home.path().join("trusted"), cert.cert.pem()).unwrap();
    let other = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
    fs::write(home.path().join("other"), other.cert.pem()).unwrap();
    let config = tls_server(&cert);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    for mode in [
        "flag", "oci", "requests", "curl", "unknown", "proxy", "proxy-rc",
    ] {
        let mut cmd = cli(home.path());
        let endpoint = if mode.starts_with("proxy") {
            "https://127.0.0.1:1".into()
        } else {
            format!("https://{}", listener.local_addr().unwrap())
        };
        cmd.args(["--endpoint", &endpoint, "-d"])
            .env("CURL_CA_BUNDLE", "other");
        match mode {
            "proxy" | "proxy-rc" => {
                let proxy = format!("http://user:pass@{}/", listener.local_addr().unwrap());
                let setting = if mode == "proxy" {
                    "http://127.0.0.1:1"
                } else {
                    &proxy
                };
                fs::write(
                    home.path().join("rc"),
                    format!("[OCI_CLI_SETTINGS]\nproxy={setting}\n"),
                )
                .unwrap();
                cmd.args(["--cli-rc-file", "rc", "--cert-bundle", "trusted"]);
                if mode == "proxy" {
                    cmd.args(["--proxy", &proxy]);
                }
            }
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
        if mode.starts_with("proxy") {
            let mut handshake = BufReader::new(&socket);
            let mut text = String::new();
            while !text.ends_with("\r\n\r\n") {
                assert_ne!(handshake.read_line(&mut text).unwrap(), 0);
            }
            assert!(text.starts_with("CONNECT 127.0.0.1:1 HTTP/1.1"));
            assert!(text
                .to_lowercase()
                .contains("proxy-authorization: basic dxnlcjpwyxnz"));
            assert!(!text.contains("test/test/00"));
            handshake
                .get_mut()
                .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                .unwrap();
        }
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
            let target = if mode.starts_with("proxy") {
                "https://127.0.0.1:1"
            } else {
                ""
            };
            assert_eq!(
                headers.lines().next().unwrap(),
                format!("GET {target}/20160918/regions HTTP/1.1")
            );
            assert!(headers.contains("test/test/00"));
            assert!(!headers.to_ascii_lowercase().contains("proxy-authorization"));
            stream
                .get_mut()
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n[]")
                .unwrap();
            stream.get_mut().flush().unwrap();
        }
        drop(stream);
        let out = child.join().unwrap();
        assert_eq!(out.status.success(), mode != "unknown", "{out:?}");
        let debug = String::from_utf8_lossy(&out.stderr);
        assert!(debug.contains("GET https://127.0.0.1:"), "{debug}");
        assert!(!debug.contains("test/test/00") && !debug.contains("user:pass"));
        if mode != "unknown" {
            assert!(debug.contains("HTTP 200"));
        }
    }
}

#[test]
fn bad_proxy_does_not_leak_its_password() {
    let home = tempfile::tempdir().unwrap();
    profile(home.path());
    let result = cli(home.path())
        .args([
            "--endpoint",
            "http://127.0.0.1:1",
            "--proxy",
            "invalid://test:private@localhost:1",
        ])
        .output()
        .unwrap();
    assert!(!result.status.success());
    let text = String::from_utf8_lossy(&result.stderr);
    assert!(text.contains("Invalid proxy"), "{text}");
    assert!(!text.contains("private"));
}

#[test]
fn proxy_observes_selected_service_hosts_without_external_dns() {
    let home = tempfile::tempdir().unwrap();
    profile(home.path());
    fs::write(
        home.path().join("rc"),
        "[DEFAULT]\nenable-dual-stack=true\nrealm-specific-endpoint=true\n",
    )
    .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    for (args, env, host) in [
        (
            "os ns get --realm-specific-endpoint --enable-dual-stack",
            false,
            "objectstorage.us-ashburn-1.ds.oci.customer-oci.com",
        ),
        (
            "os bucket get --namespace space --bucket-name bucket",
            true,
            "space.objectstorage.us-ashburn-1.ds.oci.customer-oci.com",
        ),
        (
            "os ns get --cli-rc-file rc",
            false,
            "objectstorage.us-ashburn-1.ds.oci.customer-oci.com",
        ),
        (
            "os ns get --region us-gov-ashburn-1",
            true,
            "objectstorage.us-gov-ashburn-1.ds.oci.oraclegovcloud.com",
        ),
        (
            "network drg get --drg-id example --enable-dual-stack",
            false,
            "iaas.us-ashburn-1.ds.oci.oraclecloud.com",
        ),
        (
            "iam region list",
            true,
            "identity.us-ashburn-1.oci.oraclecloud.com",
        ),
        (
            "os ns get --endpoint https://override.invalid",
            true,
            "override.invalid",
        ),
    ] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_roci"));
        cmd.env_clear()
            .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
            .current_dir(home.path())
            .env("HOME", home.path())
            .env(
                "OCI_REALM_SPECIFIC_SERVICE_ENDPOINT_TEMPLATE_ENABLED",
                env.to_string(),
            )
            .env("OCI_DUAL_STACK_ENDPOINT_ENABLED", env.to_string())
            .args(args.split_whitespace())
            .args([
                "--config-file",
                "config",
                "--no-retry",
                "--proxy",
                &format!("http://{}", listener.local_addr().unwrap()),
            ]);
        let child = std::thread::spawn(move || cmd.output().unwrap());
        let start = std::time::Instant::now();
        let mut socket = loop {
            if let Ok((socket, _)) = listener.accept() {
                break socket;
            }
            if child.is_finished() {
                panic!("{args} {:?}", child.join().unwrap())
            }
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(10));
        };
        socket.set_nonblocking(false).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut line = String::new();
        BufReader::new(&socket).read_line(&mut line).unwrap();
        socket.write_all(b"HTTP/1.1 403 Denied\r\n\r\n").unwrap();
        drop(socket);
        assert!(!child.join().unwrap().status.success());
        assert_eq!(
            line.trim(),
            format!("CONNECT {host}:443 HTTP/1.1"),
            "{args}"
        );
    }
}

#[test]
fn backup_copy_polls_the_destination_region() {
    let home = tempfile::tempdir().unwrap();
    profile(home.path());
    let source = "iaas.us-ashburn-1.oraclecloud.com";
    let destination = "iaas.us-phoenix-1.oraclecloud.com";
    let cert = rcgen::generate_simple_self_signed(vec![source.into(), destination.into()]).unwrap();
    fs::write(home.path().join("trusted"), cert.cert.pem()).unwrap();
    let config = tls_server(&cert);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let child = std::thread::spawn({
        let home = home.path().to_owned();
        let proxy = format!("http://{}", listener.local_addr().unwrap());
        move || {
            Command::new(env!("CARGO_BIN_EXE_roci"))
                .env_clear()
                .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
                .env("HOME", &home)
                .current_dir(home)
                .args([
                    "bv",
                    "backup",
                    "copy",
                    "--volume-backup-id",
                    "original",
                    "--destination-region",
                    "us-phoenix-1",
                    "--wait-for-state",
                    "AVAILABLE",
                    "--opc-request-id",
                    "caller-id",
                    "--no-retry",
                    "--config-file",
                    "config",
                    "--cert-bundle",
                    "trusted",
                    "--proxy",
                    &proxy,
                ])
                .output()
                .unwrap()
        }
    });
    for (host, target, body) in [
        (
            source,
            "POST /20160918/volumeBackups/original/actions/copy",
            r#"{"id":"copied"}"#,
        ),
        (
            destination,
            "GET /20160918/volumeBackups/copied",
            r#"{"id":"copied","lifecycleState":"AVAILABLE"}"#,
        ),
    ] {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let (socket, _) = loop {
            if let Ok(connection) = listener.accept() {
                break connection;
            }
            if child.is_finished() {
                let out = child.join().unwrap();
                panic!(
                    "client exited before CONNECT {host}: {} {}",
                    out.status,
                    String::from_utf8_lossy(&out.stderr)
                );
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timeout waiting for CONNECT {host}"
            );
            std::thread::sleep(Duration::from_millis(10));
        };
        socket.set_nonblocking(false).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut handshake = BufReader::new(socket);
        let mut header = String::new();
        while !header.ends_with("\r\n\r\n") {
            assert_ne!(handshake.read_line(&mut header).unwrap(), 0);
        }
        assert_eq!(
            header.lines().next().unwrap(),
            format!("CONNECT {host}:443 HTTP/1.1")
        );
        handshake
            .get_mut()
            .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
            .unwrap();
        let mut stream = BufReader::new(StreamOwned::new(
            ServerConnection::new(config.clone()).unwrap(),
            handshake.into_inner(),
        ));
        let mut headers = String::new();
        while !headers.ends_with("\r\n\r\n") {
            assert_ne!(stream.read_line(&mut headers).unwrap(), 0);
        }
        let (verb, path) = target.split_once(' ').unwrap();
        assert_eq!(
            headers.lines().next().unwrap(),
            format!("{verb} https://{host}{path} HTTP/1.1")
        );
        assert_eq!(
            headers
                .to_ascii_lowercase()
                .contains("opc-request-id: caller-id"),
            host == source
        );
        // Closing with unread POST data can reset the TCP connection before
        // the client sees the response and starts polling the destination.
        if host == source {
            let length = headers
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().unwrap())
                })
                .expect("copy request must include Content-Length");
            let mut payload = vec![0; length];
            stream.read_exact(&mut payload).unwrap();
            assert_eq!(payload, br#"{"destinationRegion": "us-phoenix-1"}"#);
        }
        write!(stream.get_mut(), "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        stream.get_mut().flush().unwrap();
    }
    let output = child.join().unwrap();
    assert!(output.status.success(), "{output:?}");
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["data"]["lifecycle-state"], "AVAILABLE");
}

#[test]
fn service_cli_validates_bundle_before_proxy() {
    // Client execution builds the direct agent (bundle) before the
    // proxied service agent, so bundle errors win over proxy errors here,
    // unlike the proxied helper itself.
    let home = tempfile::tempdir().unwrap();
    profile(home.path());
    fs::write(home.path().join("invalid"), "no certs").unwrap();
    for (proxy, bundle, expected) in [
        (
            "invalid://test:private@localhost:1",
            "missing",
            "BadParameter: Cannot find cert_bundle file: missing",
        ),
        ("http://test:private@127.0.0.1:1", "invalid", "certificate"),
        (
            "http://test:private@127.0.0.1:1",
            "missing",
            "BadParameter: Cannot find cert_bundle file: missing",
        ),
    ] {
        let out = cli(home.path())
            .args([
                "--endpoint",
                "http://127.0.0.1:1",
                "--proxy",
                proxy,
                "--cert-bundle",
                bundle,
            ])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stderr.contains(expected), "{stderr}");
        assert!(!stderr.contains("private") && !stdout.contains("private"));
        assert!(!stderr.contains("Invalid proxy"), "{stderr}");
    }
}
