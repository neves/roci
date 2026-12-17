use std::{fs, process::Command};

fn cli(home: &std::path::Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_roci"));
    cmd.env_clear()
        .env("HOME", home)
        .envs(std::env::vars().filter(|(key, _)| key == "LLVM_PROFILE_FILE"));
    cmd
}

/// Promoted minimized example from the parser property tests
/// (`crates/cli-engine/tests/property_parser.rs`, ticket 92): an
/// unexpected positional plus an unknown option reports the unknown
/// option first — the same externally visible behavior pinned by the
/// `two-extra-and-unknown-option` parity fixture — and a missing
/// option value on the custom route fails the same way. Both fail
/// during parsing, before configuration, any request, or any file
/// write under the home directory.
#[test]
fn malformed_invocations_fail_before_side_effects() {
    let home = tempfile::tempdir().unwrap();
    let cases: &[(&[&str], &str)] = &[
        (
            &["iam", "region", "list", "extra", "--bogus-option"],
            "Usage: oci iam region list [OPTIONS]\n\nError: No such option '--bogus-option'.\n\nFor OCI CLI commands and parameters suggestion, auto completion and other useful features, try the Interactive mode by typing `oci -i`.\n",
        ),
        (
            &["compute", "instance", "list-vnics", "--instance-id"],
            "Error: Option '--instance-id' requires an argument.\n\nFor OCI CLI commands and parameters suggestion, auto completion and other useful features, try the Interactive mode by typing `oci -i`.\n",
        ),
    ];
    for (args, expected_stdout) in cases {
        let result = cli(home.path()).args(*args).output().unwrap();
        assert_eq!(result.status.code(), Some(2), "{args:?}");
        assert_eq!(String::from_utf8(result.stdout).unwrap(), *expected_stdout);
        assert_eq!(String::from_utf8(result.stderr).unwrap(), "");
        // Nothing was written under the disposable home.
        assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);
    }
}
