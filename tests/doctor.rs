//! `roci doctor` (ticket 74): local extension reusing the profile
//! diagnosis checks. Fixtures use temporary homes/configs and
//! synthetic secrets; the suite runs under the offline wrapper, so
//! any external request would fail instead of succeeding silently.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};
use tempfile::TempDir;

const SECRET: &str = "DOCTOR-SYNTHETIC-SECRET-74";

fn doctor(home: &Path, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
    command
        .env("HOME", home)
        .env_remove("OCI_CLI_PROFILE")
        .env_remove("OCI_CLI_CONFIG_FILE")
        .env_remove("OCI_CONFIG_FILE")
        .env_remove("OCI_CLI_REGION")
        .env_remove("OCI_CLI_AUTH")
        .env_remove("OCI_CLI_RC_FILE")
        .arg("doctor")
        .args(args);
    command.output().unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn assert_no_secret(output: &Output) {
    assert!(
        !stdout(output).contains(SECRET),
        "stdout leaked secret: {}",
        stdout(output)
    );
    assert!(
        !String::from_utf8_lossy(&output.stderr).contains(SECRET),
        "stderr leaked secret"
    );
}

/// A config whose DEFAULT is broken and whose Lab profile is valid,
/// with synthetic secrets in credential fields doctor must not show.
fn fixture() -> (TempDir, PathBuf) {
    let dir = TempDir::new().unwrap();
    let key = dir.path().join("key.pem");
    fs::write(&key, format!("-----BEGIN PRIVATE KEY-----\n{SECRET}\n")).unwrap();
    let config = dir.path().join("config");
    fs::write(
        &config,
        format!(
            "[DEFAULT]\nregion=us-phoenix-1\n[Lab]\nregion=us-phoenix-1\nuser=ocid1.user.{SECRET}\ntenancy=ocid1.tenancy.{SECRET}\nfingerprint=aa:{SECRET}\nkey_file={}\npass_phrase={SECRET}\n",
            key.display()
        ),
    )
    .unwrap();
    (dir, config)
}

#[test]
fn valid_profile_override_and_inherited_defaults() {
    let (dir, config) = fixture();
    let config_arg = config.display().to_string();
    // Explicit --profile override selects the valid Lab profile.
    let output = doctor(
        dir.path(),
        &["--config-file", &config_arg, "--profile", "Lab"],
    );
    assert_eq!(output.status.code(), Some(0), "{}", stdout(&output));
    assert!(stdout(&output).starts_with("roci doctor: ok\n"));
    assert!(stdout(&output).contains("profile: Lab\n"));
    assert!(stdout(&output).contains("findings: none\n"));
    assert!(output.stderr.is_empty());
    assert_no_secret(&output);
    // Deterministic: an identical rerun is byte-identical, and the
    // config file is untouched (no writes).
    let before = fs::read(&config).unwrap();
    let rerun = doctor(
        dir.path(),
        &["--profile", "Lab", "--config-file", &config_arg],
    );
    assert_eq!(output.stdout, rerun.stdout);
    assert_eq!(fs::read(&config).unwrap(), before);

    // Inherited: Lab inherits every field from DEFAULT.
    let inherited = dir.path().join("inherited");
    let key = dir.path().join("key.pem");
    fs::write(
        &inherited,
        format!(
            "[DEFAULT]\nregion=us-ashburn-1\nuser=u\ntenancy=t\nfingerprint=f\nkey_file={}\n[Lab]\n",
            key.display()
        ),
    )
    .unwrap();
    let output = doctor(
        dir.path(),
        &[
            "--config-file",
            &inherited.display().to_string(),
            "--profile",
            "Lab",
        ],
    );
    assert_eq!(output.status.code(), Some(0), "{}", stdout(&output));
    assert!(stdout(&output).contains("region: us-ashburn-1\n"));
}

#[test]
fn missing_malformed_and_missing_profile_are_errors() {
    let (dir, config) = fixture();
    let missing = dir.path().join("nope");
    let output = doctor(
        dir.path(),
        &["--config-file", &missing.display().to_string()],
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(stdout(&output).contains("roci doctor: error\n"));
    assert!(stdout(&output).contains("config_not_found"));
    assert!(stdout(&output).contains("action:"));
    assert_no_secret(&output);

    let malformed = dir.path().join("malformed");
    fs::write(&malformed, "not a config line\n").unwrap();
    let output = doctor(
        dir.path(),
        &["--config-file", &malformed.display().to_string()],
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stdout(&output).contains("config_unreadable"),
        "{}",
        stdout(&output)
    );

    let output = doctor(
        dir.path(),
        &[
            "--config-file",
            &config.display().to_string(),
            "--profile",
            "Ghost",
        ],
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(stdout(&output).contains("missing_profile"));
    assert_no_secret(&output);
}

#[test]
fn inaccessible_and_missing_referenced_files() {
    let dir = TempDir::new().unwrap();
    let config = dir.path().join("config");
    fs::write(
        &config,
        format!(
            "[Lab]\nregion=us-phoenix-1\nuser=u\ntenancy=t\nfingerprint=f\nkey_file={}\npass_phrase={SECRET}\n",
            dir.path().join("absent.pem").display()
        ),
    )
    .unwrap();
    let config_arg = config.display().to_string();
    let output = doctor(
        dir.path(),
        &["--config-file", &config_arg, "--profile", "Lab"],
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(stdout(&output).contains("missing_credential_file"));
    assert_no_secret(&output);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let key = dir.path().join("locked.pem");
        fs::write(&key, SECRET).unwrap();
        fs::set_permissions(&key, fs::Permissions::from_mode(0o000)).unwrap();
        fs::write(
            &config,
            format!(
                "[Lab]\nregion=us-phoenix-1\nuser=u\ntenancy=t\nfingerprint=f\nkey_file={}\n",
                key.display()
            ),
        )
        .unwrap();
        let output = doctor(
            dir.path(),
            &["--config-file", &config_arg, "--profile", "Lab"],
        );
        assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
        assert!(
            stdout(&output).contains("credential_file_unreadable"),
            "{}",
            stdout(&output)
        );
        assert_no_secret(&output);
        fs::set_permissions(&key, fs::Permissions::from_mode(0o600)).unwrap();
    }
}

#[test]
fn warning_status_exits_zero_and_usage_errors_exit_two() {
    let dir = TempDir::new().unwrap();
    let key = dir.path().join("key.pem");
    fs::write(&key, "key").unwrap();
    let token = dir.path().join("token");
    fs::write(&token, SECRET).unwrap();
    let config = dir.path().join("config");
    fs::write(
        &config,
        format!(
            "[Lab]\nregion=us-phoenix-1\nuser=u\ntenancy=t\nfingerprint=f\nkey_file={}\nsecurity_token_file={}\n",
            key.display(),
            token.display()
        ),
    )
    .unwrap();
    let config_arg = config.display().to_string();
    let output = doctor(
        dir.path(),
        &[
            "--config-file",
            &config_arg,
            "--profile",
            "Lab",
            "--auth",
            "api_key",
        ],
    );
    assert_eq!(output.status.code(), Some(0), "{}", stdout(&output));
    assert!(stdout(&output).contains("roci doctor: warning\n"));
    assert!(stdout(&output).contains("ambiguous_auth_config"));
    assert_no_secret(&output);

    let help = doctor(dir.path(), &["--help"]);
    assert_eq!(help.status.code(), Some(0));
    assert!(stdout(&help).contains("Usage: roci doctor"));
    assert!(stdout(&help).contains("Exit status: 0"));

    let usage = doctor(dir.path(), &["bogus"]);
    assert_eq!(usage.status.code(), Some(2));
    assert!(usage.stdout.is_empty());
    assert!(String::from_utf8_lossy(&usage.stderr).contains("Usage: roci doctor"));
}

fn finding_identities(document: &serde_json::Value) -> Vec<(String, String)> {
    document["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|finding| {
            (
                finding["severity"].as_str().unwrap().to_owned(),
                finding["code"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[test]
fn json_mode_matches_human_for_healthy_warning_and_failing() {
    let (dir, config) = fixture();
    let config_arg = config.display().to_string();
    // Healthy, warning (ambiguous auth), failing (missing profile):
    // JSON parses, stdout is only the document, and finding
    // identities + exit status match the equivalent human run.
    let cases: Vec<Vec<&str>> = vec![
        vec!["--config-file", &config_arg, "--profile", "Lab"],
        vec!["--config-file", &config_arg, "--profile", "Ghost"],
    ];
    for args in &cases {
        let human = doctor(dir.path(), args);
        let mut json_args = vec!["--json"];
        json_args.extend(args.iter().copied());
        let json = doctor(dir.path(), &json_args);
        assert_eq!(json.status.code(), human.status.code());
        assert!(json.stderr.is_empty());
        assert_no_secret(&json);
        let document: serde_json::Value = serde_json::from_str(&stdout(&json)).unwrap();
        assert_eq!(
            document["status"].as_str().unwrap(),
            stdout(&human)
                .lines()
                .next()
                .unwrap()
                .strip_prefix("roci doctor: ")
                .unwrap()
        );
        for (severity, code) in finding_identities(&document) {
            assert!(
                stdout(&human).contains(&format!("- {severity} {code}:")),
                "{code} missing from human output"
            );
        }
        // Deterministic ordering/content across reruns.
        let rerun = doctor(dir.path(), &json_args);
        assert_eq!(json.stdout, rerun.stdout);
    }
    // Healthy document shape.
    let json = doctor(
        dir.path(),
        &["--json", "--config-file", &config_arg, "--profile", "Lab"],
    );
    let document: serde_json::Value = serde_json::from_str(&stdout(&json)).unwrap();
    assert_eq!(document["status"], "ok");
    assert_eq!(document["profile"], "Lab");
    assert_eq!(document["region"], "us-phoenix-1");
    assert_eq!(document["auth-type"], "api_key");
    assert_eq!(document["findings"].as_array().unwrap().len(), 0);
    // --output json selects the same mode.
    let via_output = doctor(
        dir.path(),
        &[
            "--output",
            "json",
            "--config-file",
            &config_arg,
            "--profile",
            "Lab",
        ],
    );
    assert_eq!(via_output.stdout, json.stdout);
    assert_eq!(via_output.status.code(), Some(0));
    // --output table is a usage error with empty stdout.
    let table = doctor(dir.path(), &["--output", "table"]);
    assert_eq!(table.status.code(), Some(2));
    assert!(table.stdout.is_empty());
}

#[test]
fn json_escaping_and_secret_redaction() {
    let dir = TempDir::new().unwrap();
    // Profile name and referenced path require JSON escaping; the
    // path also embeds a synthetic secret marker that must redact.
    let profile = "La\"b\\c";
    let config = dir.path().join("config");
    fs::write(
        &config,
        format!(
            "[{profile}]\nregion=us-phoenix-1\nuser=u\ntenancy=t\nfingerprint=f\nkey_file=/tmp/pass_phrase={SECRET}/ke\"y\\\\.pem\npass_phrase={SECRET}\n"
        ),
    )
    .unwrap();
    let config_arg = config.display().to_string();
    let output = doctor(
        dir.path(),
        &["--json", "--config-file", &config_arg, "--profile", profile],
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stderr.is_empty());
    assert_no_secret(&output);
    // No progress text: stdout parses as exactly one JSON document.
    let document: serde_json::Value = serde_json::from_str(&stdout(&output)).unwrap();
    assert_eq!(document["profile"], profile);
    assert_eq!(document["status"], "error");
    let finding = &document["findings"][0];
    assert_eq!(finding["code"], "missing_credential_file");
    assert_eq!(finding["severity"], "error");
    assert_eq!(finding["field"], "key_file");
    assert!(finding["path"].as_str().unwrap().contains("[REDACTED]"));
    assert!(finding["path"].as_str().unwrap().contains("y\\\\.pem"));
    assert!(!finding["action"].as_str().unwrap().is_empty());
    assert!(!finding["message"].as_str().unwrap().contains(SECRET));
}

#[test]
fn json_warning_fixture() {
    let dir = TempDir::new().unwrap();
    let key = dir.path().join("key.pem");
    fs::write(&key, "key").unwrap();
    let token = dir.path().join("token");
    fs::write(&token, SECRET).unwrap();
    let config = dir.path().join("config");
    fs::write(
        &config,
        format!(
            "[Lab]\nregion=us-phoenix-1\nuser=u\ntenancy=t\nfingerprint=f\nkey_file={}\nsecurity_token_file={}\n",
            key.display(),
            token.display()
        ),
    )
    .unwrap();
    let config_arg = config.display().to_string();
    let args = [
        "--config-file",
        &config_arg,
        "--profile",
        "Lab",
        "--auth",
        "api_key",
    ];
    let human = doctor(dir.path(), &args);
    let mut json_args = vec!["--json"];
    json_args.extend(args);
    let json = doctor(dir.path(), &json_args);
    assert_eq!(json.status.code(), Some(0));
    assert_eq!(json.status.code(), human.status.code());
    let document: serde_json::Value = serde_json::from_str(&stdout(&json)).unwrap();
    assert_eq!(document["status"], "warning");
    assert_eq!(
        finding_identities(&document),
        vec![("warning".to_owned(), "ambiguous_auth_config".to_owned())]
    );
    assert_no_secret(&json);
}

#[cfg(unix)]
#[test]
fn json_write_failure_is_not_healthy() {
    // A healthy profile with a name far larger than the pipe buffer:
    // closing stdout before the child finishes guarantees a write
    // failure, which must exit 1 with the error on stderr rather
    // than looking like a healthy result.
    let dir = TempDir::new().unwrap();
    let key = dir.path().join("key.pem");
    fs::write(&key, "key").unwrap();
    let profile = "P".repeat(100_000);
    let config = dir.path().join("config");
    fs::write(
        &config,
        format!(
            "[{profile}]\nregion=us-phoenix-1\nuser=u\ntenancy=t\nfingerprint=f\nkey_file={}\n",
            key.display()
        ),
    )
    .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_roci"))
        .env("HOME", dir.path())
        .env_remove("OCI_CLI_PROFILE")
        .env_remove("OCI_CLI_CONFIG_FILE")
        .env_remove("OCI_CLI_REGION")
        .env_remove("OCI_CLI_AUTH")
        .args([
            "doctor",
            "--json",
            "--config-file",
            &config.display().to_string(),
            "--profile",
            &profile,
        ])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("could not write doctor result"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
