use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    process::{Command, Stdio},
};

fn command(
    home: &std::path::Path,
    profile: &str,
    answers: &str,
    stored: bool,
) -> std::process::Child {
    let config = home.join("config");
    let pass = if stored { "pass_phrase=previous\n" } else { "" };
    fs::write(
        &config,
        format!("[{profile}]\nregion=iad\nsecurity_token_file=~/token\n{pass}"),
    )
    .unwrap();
    fs::write(home.join("token"), "e30.eyJleHAiOjF9.YWJj").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_roci"))
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .env("HOME", home)
        .env(
            "BROWSER",
            if stored {
                home.join("no-browser")
            } else {
                std::env::current_exe().unwrap()
            },
        )
        .env("OCI_CLI_SUPPRESS_FILE_PERMISSIONS_WARNING", "True")
        .args([
            "iam",
            "region",
            "list",
            "--profile",
            profile,
            "--auth",
            "security_token",
            "--endpoint",
            "http://localhost:1",
            "--config-file",
        ])
        .arg(config)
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
    child
}

#[test]
fn declining_an_expired_session_exits_without_a_request() {
    let home = tempfile::tempdir().unwrap();
    let result = command(home.path(), "work", "n\n", false)
        .wait_with_output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1));
    assert!(result.stderr.is_empty(), "{result:?}");
    assert!(result.stdout.ends_with(b"profile? [Y/n]: "));
    assert!(!home.path().join(".oci").exists());
    for (name, input, reason) in [
        ("work", "yes\n", "Abort: "),
        ("..", "y\n1\n", "Invalid profile name"),
        ("work", "y\ninvalid\ny\n", "not a valid region"),
    ] {
        let output = command(home.path(), name, input, false)
            .wait_with_output()
            .unwrap();
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(reason),
            "{output:?}"
        );
    }
}

#[test]
fn complete_login_replaces_session_and_stops_before_original_operation() {
    for (pass, answers, success) in [
        (false, "", true),
        (true, "", false),
        (true, "unfinished\n", false),
        (true, "N/A\nN/A\n", true),
        (true, "old\noops\nnew\nnew\n", false),
        (true, "new\nnew\ny\n", true),
    ] {
        let home = tempfile::tempdir().unwrap();
        let mut child = command(
            home.path(),
            "work",
            &format!("y\nus-ashburn-1\n{answers}"),
            pass,
        );
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let mut text = String::new();
        let url = loop {
            let mut line = String::new();
            if stdout.read_line(&mut line).unwrap() == 0 {
                panic!("{:?}", child.wait_with_output().unwrap());
            }
            if line.starts_with("https://login.") {
                break url::Url::parse(line.trim()).unwrap();
            }
            text.push_str(&line);
        };
        assert_eq!(text.contains("newly opened browser"), !pass);
        let nonce = url.query_pairs().find(|(k, _)| k == "nonce").unwrap().1;
        let payload = serde_json::json!({"sub":"user","tenant":"example","exp":4102444800_u64});
        let jwt = format!("e30.{}.YWJj", URL_SAFE_NO_PAD.encode(payload.to_string()));
        ureq::post(&format!("http://127.0.0.1:8181/token/{nonce}"))
            .set("Host", "localhost:8181")
            .send_string(&format!("security_token={jwt}"))
            .unwrap();
        stdout.read_to_string(&mut text).unwrap();
        let result = child.wait_with_output().unwrap();
        assert_eq!(result.status.success(), success, "{text} {result:?}");
        if success {
            assert!(text.contains("You can now re-run your command"));
            let session = home.path().join(".oci/sessions/work");
            assert_eq!(fs::read_to_string(session.join("token")).unwrap(), jwt);
            assert_eq!(
                fs::read_to_string(home.path().join("config"))
                    .unwrap()
                    .contains("pass_phrase=new"),
                answers.ends_with("y\n")
            );
            assert!(!text.contains(&jwt));
        } else {
            assert!(!home.path().join(".oci/sessions/work").exists());
        }
    }
}
