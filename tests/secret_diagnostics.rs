use rsa::pkcs8::{EncodePrivateKey, LineEnding};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::Path,
    process::Command,
};

const PASSPHRASE_MARKER: &str = "MARKER-PASSPHRASE-63";
const KEY_MARKER: &str = "MARKER-KEYMATERIAL-63";
const TOKEN_MARKER: &str = "MARKER-TOKEN-63";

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

fn write_config(root: &Path, key_contents: &str) {
    fs::write(root.join("key"), key_contents).unwrap();
    fs::write(
        root.join("config"),
        format!(
            "[DEFAULT]\nregion=iad\nuser=test\ntenancy=test\nfingerprint=00\n\
             key_file=~/key\npass_phrase={PASSPHRASE_MARKER}\n"
        ),
    )
    .unwrap();
}

#[test]
fn signing_failure_never_echoes_key_or_passphrase() {
    let home = tempfile::tempdir().unwrap();
    write_config(
        home.path(),
        &format!("-----BEGIN PRIVATE KEY-----\n{KEY_MARKER}\n-----END PRIVATE KEY-----\n"),
    );
    for debug in [false, true] {
        let mut cmd = cli(home.path());
        cmd.args(["--endpoint", "http://127.0.0.1:1"]);
        if debug {
            cmd.arg("--debug");
        }
        let out = cmd.output().unwrap();
        let text = String::from_utf8_lossy(&[out.stdout.clone(), out.stderr.clone()].concat())
            .into_owned();
        assert!(!out.status.success(), "{text}");
        assert!(!text.contains(PASSPHRASE_MARKER), "{text}");
        assert!(!text.contains(KEY_MARKER), "{text}");
        assert!(!text.is_empty(), "diagnostic context retained");
    }
}

#[test]
fn service_error_is_redacted_and_request_stays_signed() {
    let home = tempfile::tempdir().unwrap();
    let key = rsa::RsaPrivateKey::new(&mut rand::rngs::OsRng, 2048).unwrap();
    write_config(
        home.path(),
        key.to_pkcs8_pem(LineEnding::LF).unwrap().as_str(),
    );
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream);
        let mut request = String::new();
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if line == "\r\n" {
                break;
            }
            request.push_str(&line);
        }
        let body = format!(
            "{{\"code\":\"InvalidParameter\",\"message\":\
             \"rejected security_token={TOKEN_MARKER} for user test\"}}"
        );
        let response = format!(
            "HTTP/1.1 400 Bad Request\r\ncontent-type: application/json\r\n\
             content-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        reader.get_mut().write_all(response.as_bytes()).unwrap();
        request
    });
    let out = cli(home.path())
        .args(["--endpoint", &format!("http://127.0.0.1:{port}")])
        .output()
        .unwrap();
    let text =
        String::from_utf8_lossy(&[out.stdout.clone(), out.stderr.clone()].concat()).into_owned();
    assert!(!out.status.success(), "{text}");
    assert!(!text.contains(TOKEN_MARKER), "{text}");
    assert!(text.contains("security_token=[REDACTED]"), "{text}");
    assert!(text.contains("InvalidParameter"), "{text}");
    let request = server.join().unwrap();
    assert!(
        request
            .to_ascii_lowercase()
            .contains("authorization: signature"),
        "signed request retained: {request}"
    );
    // Debug run against a fresh fixture.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port2 = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream);
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                break;
            }
        }
        let body = format!(
            "{{\"code\":\"InvalidParameter\",\"message\":\
             \"rejected security_token={TOKEN_MARKER} for user test\"}}"
        );
        let response = format!(
            "HTTP/1.1 400 Bad Request\r\ncontent-type: application/json\r\n\
             content-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        reader.get_mut().write_all(response.as_bytes()).unwrap();
    });
    let out = cli(home.path())
        .args([
            "--endpoint",
            &format!("http://127.0.0.1:{port2}"),
            "--debug",
        ])
        .output()
        .unwrap();
    let text =
        String::from_utf8_lossy(&[out.stdout.clone(), out.stderr.clone()].concat()).into_owned();
    assert!(!text.contains(TOKEN_MARKER), "{text}");
    assert!(text.contains("DEBUG:"), "{text}");
}
