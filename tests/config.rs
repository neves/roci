use std::{fs, process::Command};

#[test]
fn config_errors_stop_before_network_access() {
    let dir = std::env::temp_dir().join(format!("roci-config-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("config");
    let run = |config: Option<&str>, endpoint: Option<&str>, expected: &str| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_roci"));
        cmd.args(["iam", "region", "list"])
            .env_remove("HOME")
            .env_remove("OCI_CLI_PROFILE")
            .env_remove("OCI_CLI_CONFIG_FILE");
        if let Some(text) = config {
            fs::write(&path, text).unwrap();
            cmd.arg("--config-file").arg(&path);
        }
        if let Some(url) = endpoint {
            cmd.arg("--endpoint").arg(url);
        }
        let output = cmd.output().unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        let err = String::from_utf8(output.stderr).unwrap();
        assert!(err.contains(expected), "{err}");
    };
    let missing = Command::new(env!("CARGO_BIN_EXE_roci"))
        .args(["iam", "region", "list", "--config-file"])
        .arg(&path)
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(1));
    assert!(!missing.stderr.is_empty());
    run(None, None, "environment variable");
    run(Some("[other]"), None, "profile DEFAULT not found");
    run(Some("[DEFAULT]"), None, "missing config value region");
    run(
        Some("[DEFAULT]"),
        Some("http://example.org"),
        "expected an HTTPS origin",
    );
    let mut text = String::from("[DEFAULT]\nregion=us-ashburn-1\ntenancy=test\n");
    for field in ["user", "fingerprint", "key_file"] {
        run(Some(&text), None, &format!("missing config value {field}"));
        text.push_str(&format!("{field}=~/test\n"));
    }
    run(Some(&text), None, "environment variable");
    fs::remove_dir_all(dir).unwrap();
}
