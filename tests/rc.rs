use std::{fs, process::Command};

fn cli(home: &std::path::Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_roci"));
    cmd.env_clear()
        .env("HOME", home)
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"));
    cmd
}

#[test]
fn profile_and_file_precedence() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join(".oci");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("config"), "[DEFAULT]\n").unwrap();
    for name in ["cli-defaults", "environment", "oci_cli_rc", "explicit"] {
        fs::write(
            dir.join(name),
            format!("# test\n\n[OCI_CLI_SETTINGS]\ndefault_profile = {name}\n[OCI_CLI_CANNED_QUERIES]\nexample=data\n    | [0]\n"),
        )
        .unwrap();
    }
    for expected in [
        "environment",
        "oci_cli_rc",
        "explicit",
        "env-profile",
        "cli-profile",
        "cli-defaults",
    ] {
        let mut cmd = cli(home.path());
        if expected == "cli-defaults" {
            fs::remove_file(dir.join("oci_cli_rc")).unwrap();
        }
        cmd.args(["iam", "region", "list"]);
        if expected != "cli-defaults" {
            cmd.env("OCI_CLI_RC_FILE", dir.join("environment"));
        }
        if matches!(expected, "cli-defaults" | "environment") {
            cmd.arg("--cli-rc-file").arg(dir.join("missing"));
        }
        if matches!(expected, "explicit" | "env-profile" | "cli-profile") {
            cmd.args(["--cli-rc-file", "~/.oci/explicit"]);
        }
        if expected.ends_with("profile") {
            cmd.env("OCI_CLI_PROFILE", "env-profile");
        }
        if expected == "cli-profile" {
            cmd.args(["--profile", "cli-profile"]);
        }
        let result = cmd.output().unwrap();
        let err = String::from_utf8(result.stderr).unwrap();
        assert!(
            err.contains(&format!("Profile '{expected}' not found")),
            "{err}"
        );
    }
}
