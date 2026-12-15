mod support;

use rsa::{
    pkcs1::EncodeRsaPrivateKey,
    pkcs8::{EncodePrivateKey, LineEnding},
};
use serde_json::{json, Value};
use std::{
    fs,
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Command, Output},
    thread,
    time::{Duration, Instant},
};
use tiny_http::{Response, Server};

const REGIONS_PATH: &str = "/20160918/regions";
const BAD_PASSWORD: &str =
    "The provided key is not a private key, or the provided passphrase is incorrect.";
const PASSPHRASE: &str = "ephemeral";

fn cli(home: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
    command
        .env_clear()
        .envs(std::env::vars_os().filter(|(name, _)| name == "LLVM_PROFILE_FILE"))
        .env("HOME", home)
        .env("USERPROFILE", home);
    #[cfg(windows)]
    support::preserve_system_root(&mut command);
    command
}

fn region_exchange(reply: Value) -> support::Exchange {
    serde_json::from_value(json!({ "path": REGIONS_PATH, "reply": reply })).unwrap()
}

fn profile_cli(home: &Path, config: &Path) -> Command {
    let mut command = cli(home);
    command
        .args([
            "iam",
            "region",
            "list",
            "--profile",
            "TEST",
            "--config-file",
        ])
        .arg(config);
    command
}

#[test]
fn named_profile_handles_http_errors_and_refused_connections() {
    let home = support::home(&region_exchange(json!([])));
    let config = named_config(home.path());
    let command = || profile_cli(home.path(), &config);
    // Use the address of a closed listener to exercise connection refusal.
    let refused = TcpListener::bind("127.0.0.1:0").unwrap();
    let refused_url = format!("http://{}", refused.local_addr().unwrap());
    drop(refused);

    for (status, reply) in [
        (302, json!("redirect")),
        (403, json!("denied")),
        (403, json!({"message": "denied"})),
    ] {
        let exchange = serde_json::from_value(json!({
            "path": REGIONS_PATH,
            "status": status,
            "reply": reply,
            "raw": reply.is_string(),
            "responseHeaders": { "Location": format!("{refused_url}/redirect") },
        }))
        .unwrap();
        let output = support::run(&mut command(), &exchange).unwrap();
        let message = if status == 302 {
            "unexpected HTTP status 302"
        } else {
            "ServiceError:"
        };
        assert_failure(&output, message);
    }
    let output = command()
        .args(["--no-retry", "--endpoint", &refused_url])
        .output()
        .unwrap();
    assert_failure(&output, "Connection Failed");
}

fn named_config(home: &Path) -> PathBuf {
    let config = home.join(".oci/config");
    let base = fs::read_to_string(&config).unwrap();
    fs::write(
        &config,
        format!(
            "{base}\n[TEST]\nkey_file={}\n",
            home.join(".oci/key.pem").display()
        ),
    )
    .unwrap();
    config
}

fn assert_failure(output: &Output, message: &str) {
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(message),
        "{output:?}"
    );
}

#[test]
fn named_profile_loads_encrypted_keys_and_rejects_invalid_keys_before_transport() {
    let home = support::home(&region_exchange(json!([])));
    let key_path = home.path().join(".oci/key.pem");
    let config = named_config(home.path());
    let base = fs::read_to_string(&config).unwrap();
    let run = |pem: &str, configured: &str, override_pass: Option<&str>, expect_request: bool| {
        fs::write(&key_path, format!("{pem}\nOCI_API_KEY\n")).unwrap();
        fs::write(&config, format!("{base}pass_phrase={configured}\n")).unwrap();
        let exchange = serde_json::from_value(json!({
            "path": REGIONS_PATH,
            "reply": [],
            "expectedRequests": usize::from(expect_request),
        }))
        .unwrap();
        let mut command = profile_cli(home.path(), &config);
        if let Some(pass) = override_pass {
            command.env("OCI_CLI_PASSPHRASE", pass);
        }
        support::run(&mut command, &exchange).unwrap()
    };

    let pkcs8 = support::key().to_pkcs8_der().unwrap();
    let legacy = encrypted_pkcs1();
    let plain_pkcs8 = support::key().to_pkcs8_pem(LineEnding::LF).unwrap();
    for pem in [
        plain_pkcs8.as_str(),
        support::key()
            .to_pkcs1_pem(LineEnding::LF)
            .unwrap()
            .as_str(),
    ] {
        assert_success(run(pem, PASSPHRASE, None, true), "");
    }
    let pkcs8_pem = encrypted_pkcs8(pkcs8.as_bytes());
    for pem in [&pkcs8_pem, &legacy] {
        for (configured, override_pass) in [(PASSPHRASE, None), ("wrong", Some(PASSPHRASE))] {
            assert_success(run(pem, configured, override_pass, true), "");
        }
        assert_failure(&run(pem, "wrong", None, false), BAD_PASSWORD);
    }

    let ec = rcgen::KeyPair::generate().unwrap();
    for malformed in [
        legacy.replace("AES-256-CBC", "UNKNOWN"),
        legacy.replace("AES-256-CBC,0", "AES-256-CBC,Z"),
        legacy.replacen("\n\n", "\n\n!", 1),
        "-----BEGIN ENCRYPTED PRIVATE KEY-----".to_owned(),
        "-----BEGIN ENCRYPTED PRIVATE KEY-----\nMAA=\n-----END ENCRYPTED PRIVATE KEY-----"
            .to_owned(),
        encrypted_pkcs8(&ec.serialize_der()),
    ] {
        assert_failure(&run(&malformed, PASSPHRASE, None, false), BAD_PASSWORD);
    }
    for (pem, message) in [
        ("invalid key", "no items found"),
        (
            "-----BEGIN EC PRIVATE KEY-----\nAQID\n-----END EC PRIVATE KEY-----",
            "expected an RSA private key",
        ),
        (
            "-----BEGIN RSA PRIVATE KEY-----\nAQID\n-----END RSA PRIVATE KEY-----",
            "invalid RSA private key",
        ),
    ] {
        assert_failure(&run(pem, PASSPHRASE, None, false), message);
    }
    fs::remove_file(&key_path).unwrap();
    let exchange = serde_json::from_value(json!({
        "path": REGIONS_PATH,
        "reply": [],
        "expectedRequests": 0,
    }))
    .unwrap();
    let output = support::run(&mut profile_cli(home.path(), &config), &exchange).unwrap();
    assert_failure(&output, "os error 2");
}

fn encrypted_pkcs8(der: &[u8]) -> String {
    let info = pkcs8::PrivateKeyInfo::try_from(der).unwrap();
    let params =
        pkcs8::pkcs5::pbes2::Parameters::pbkdf2_sha256_aes256cbc(2048, b"test salt", &[0; 16])
            .unwrap();
    info.encrypt_with_params(params, PASSPHRASE)
        .unwrap()
        .to_pem("ENCRYPTED PRIVATE KEY", LineEnding::LF)
        .unwrap()
        .to_string()
}

fn encrypted_pkcs1() -> String {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use cbc::cipher::{block_padding::Pkcs7, BlockEncryptMut, KeyIvInit};
    use md5::{Digest, Md5};

    // OpenSSL's traditional PEM KDF, with a fixed IV for this test fixture.
    let iv = [0u8; 16];
    let mut key = [0; 32];
    let mut previous = Vec::new();
    for block in key.chunks_mut(16) {
        let digest = Md5::new()
            .chain_update(&previous)
            .chain_update(PASSPHRASE)
            .chain_update(&iv[..8])
            .finalize();
        block.copy_from_slice(&digest);
        previous = digest.to_vec();
    }
    let der = support::key().to_pkcs1_der().unwrap();
    let mut buffer = der.as_bytes().to_vec();
    let len = buffer.len();
    buffer.resize(len + 16, 0);
    let encrypted = cbc::Encryptor::<aes::Aes256>::new((&key).into(), (&iv).into())
        .encrypt_padded_mut::<Pkcs7>(&mut buffer, len)
        .unwrap();
    format!(
        "-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\nDEK-Info: AES-256-CBC,00000000000000000000000000000000\n\n{}\n-----END RSA PRIVATE KEY-----\n",
        STANDARD.encode(encrypted)
    )
}

struct RegionBenchmark {
    home: tempfile::TempDir,
    server: Server,
    exchange: support::Exchange,
    reply: String,
    expected: String,
}

impl RegionBenchmark {
    fn new() -> Self {
        let regions = (0..45)
            .map(|i| json!({"key": format!("R{i}"), "name": format!("region-{i}-1")}))
            .collect::<Vec<_>>();
        let exchange = region_exchange(json!(regions));
        Self {
            home: support::home(&exchange),
            server: Server::http("127.0.0.1:0").unwrap(),
            exchange,
            reply: serde_json::to_string(&regions).unwrap(),
            expected: serde_json::to_string_pretty(&json!({"data": regions})).unwrap() + "\n",
        }
    }

    fn signed_region_list(&self) -> (Duration, Duration) {
        let host = self.server.server_addr().to_string();
        let content_type: tiny_http::Header = "Content-Type: application/json".parse().unwrap();
        let mut command = cli(self.home.path());
        command.args([
            "iam",
            "region",
            "list",
            "--endpoint",
            &format!("http://{host}"),
        ]);
        thread::scope(|scope| {
            let handler = scope.spawn(|| {
                let mut requests = Vec::new();
                while let Ok(request) = self.server.recv() {
                    let received = Instant::now();
                    let result = support::verify(
                        &request,
                        REGIONS_PATH,
                        &host,
                        false,
                        &self.exchange,
                        false,
                        None,
                    );
                    request
                        .respond(
                            Response::from_data(self.reply.as_bytes())
                                .with_header(content_type.clone()),
                        )
                        .unwrap();
                    requests.push((received, result));
                }
                requests
            });
            let start = Instant::now();
            let output = command.output();
            let end = Instant::now();
            self.server.unblock();
            let requests = handler.join().unwrap();
            assert_success(output.unwrap(), &self.expected);
            let [(received, verification)] = requests.as_slice() else {
                panic!("expected one request, got {}", requests.len());
            };
            assert!(verification.is_ok(), "{verification:?}");
            assert!(start <= *received && *received <= end);
            (*received - start, end - start)
        })
    }

    fn version(&self) -> Duration {
        let mut command = cli(self.home.path());
        command.arg("--version");
        let start = Instant::now();
        let output = command.output().unwrap();
        let elapsed = start.elapsed();
        assert_success(output, concat!(env!("CARGO_PKG_VERSION"), "\n"));
        elapsed
    }
}

fn assert_success(output: Output, expected: &str) {
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
    assert_eq!(output.stdout, expected.as_bytes());
}

#[test]
fn startup_smoke() {
    let bench = RegionBenchmark::new();
    for _ in 0..2 {
        bench.signed_region_list();
    }
    bench.version();
}

#[test]
#[ignore = "run explicitly to measure release CLI startup"]
fn startup_benchmark() {
    let bench = RegionBenchmark::new();
    let mut request = Vec::new();
    let mut exit = Vec::new();
    for _ in 0..101 {
        let (request_time, exit_time) = bench.signed_region_list();
        request.push(request_time);
        exit.push(exit_time);
    }
    let version = (0..101).map(|_| bench.version()).collect();
    let bytes = fs::metadata(env!("CARGO_BIN_EXE_roci")).unwrap().len();
    println!("executable bytes | workload | first (ms) | median (ms) | p95 (ms)");
    for (label, samples) in [
        ("iam region list, first request", request),
        ("iam region list, process exit", exit),
        ("--version, process exit", version),
    ] {
        let first = samples[0];
        let mut warm = samples[1..].to_vec();
        warm.sort_unstable();
        let ms = |duration: Duration| duration.as_secs_f64() * 1000.0;
        let median = (ms(warm[49]) + ms(warm[50])) / 2.0;
        println!(
            "{bytes} | {label} | {:.3} | {median:.3} | {:.3}",
            ms(first),
            ms(warm[94])
        );
    }
}
