use std::process::Command;

#[test]
fn unsupported_invocations_do_not_report_success() {
    for args in [&["bogus", "--help"][..], &["--version=bad"]] {
        let output = Command::new(env!("CARGO_BIN_EXE_roci"))
            .env_remove("HOME")
            .env_remove("OCI_CLI_RC_FILE")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty());
        assert!(!output.stderr.is_empty());
    }
}

#[test]
fn region_option_errors() {
    for (flag, expected) in [
        (
            "--profile",
            "Error: Option '--profile' requires an argument.\n",
        ),
        (
            "--region",
            "Error: Option '--region' requires an argument.\n",
        ),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_roci"))
            .env_remove("HOME")
            .env_remove("OCI_CLI_RC_FILE")
            .args(["iam", "region", "list", flag])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert_eq!(output.stderr, expected.as_bytes());
    }
}

#[test]
fn known_unimplemented_commands_fail_without_config() {
    let output = Command::new(env!("CARGO_BIN_EXE_roci"))
        .env_remove("HOME")
        .env_remove("OCI_CLI_RC_FILE")
        .env_remove("HOME")
        .args(["compute", "instance", "list", "--compartment-id=test"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(3));
    assert_eq!(
        output.stderr,
        b"roci: compute instance list is not implemented yet\n"
    );
}

#[test]
fn root_help_aliases_and_no_arguments() {
    let cases: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("cases/help.json")).unwrap();
    let expected = cases.iter().find(|c| c["id"] == "help-root").unwrap()["stdout"]
        .as_str()
        .unwrap();
    for args in [&[][..], &["-h"], &["-?"]] {
        let result = Command::new(env!("CARGO_BIN_EXE_roci"))
            .env_remove("HOME")
            .env_remove("OCI_CLI_RC_FILE")
            .args(args)
            .output()
            .unwrap();
        assert!(result.status.success());
        assert_eq!(result.stdout, expected.as_bytes());
        assert!(result.stderr.is_empty());
    }
}

#[test]
fn accepted_leaf_arguments_reach_dispatch() {
    let output = Command::new(env!("CARGO_BIN_EXE_roci"))
        .env_remove("HOME")
        .env_remove("OCI_CLI_RC_FILE")
        .args(
            "os bucket list -ns mock --compartment-id example --fields tags --fields=TAGS --all --debug"
                .split_whitespace(),
        )
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(output.stderr, b"unsupported option --debug\n");
}

#[test]
fn unavailable_global_options_are_reported() {
    let output = Command::new(env!("CARGO_BIN_EXE_roci"))
        .env_remove("HOME")
        .env_remove("OCI_CLI_RC_FILE")
        .args(["iam", "region", "list", "--debug"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(output.stderr, b"unsupported option --debug\n");
}

#[test]
fn valid_scalar_options_pass_conversion() {
    for invocation in [
        "dns zone list --compartment-id example --time-created-greater-than-or-equal-to 2017-09-15T12:35-0800",
        "ce cluster get --cluster-id example --should-include-oidc-config-file Off",
        "ocvs byol list --compartment-id example --available-units-greater-than-or-equal-to 1.5",
        "compute instance list --compartment-id example --limit 03",
    ] {
        let result = Command::new(env!("CARGO_BIN_EXE_roci"))
            .env_clear().envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
            .args(invocation.split_whitespace())
            .arg("--debug")
            .output()
            .unwrap();
        match result.status.code() {
            Some(3) => assert!(result.stderr.ends_with(b"is not implemented yet\n")),
            Some(2) => assert_eq!(result.stderr, b"unsupported option --debug\n"),
            _ => panic!("unexpected dispatch result {result:?}"),
        }
    }
}

#[test]
fn bulk_delete_does_not_fall_through_to_single_delete() {
    let result = Command::new(env!("CARGO_BIN_EXE_roci"))
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .args("os bucket delete -ns store -bn test --empty --force".split_whitespace())
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(3));
    assert!(String::from_utf8(result.stderr)
        .unwrap()
        .contains("bulk bucket deletion"));
}
