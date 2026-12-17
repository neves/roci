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
