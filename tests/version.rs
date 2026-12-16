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
        .args([
            "rover",
            "device",
            "data-sync",
            "task",
            "list",
            "--task-definition-id",
            "task-definition-1",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(3));
    assert_eq!(
        output.stderr,
        b"roci: rover device data-sync task list is not implemented yet\n"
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
fn debug_aliases_accept_leaf_arguments_and_do_not_log_credentials() {
    let root = tempfile::tempdir().unwrap();
    for flag in ["-d", "--debug"] {
        let output=Command::new(env!("CARGO_BIN_EXE_roci"))
        .env_clear().envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .env("HOME",root.path()).env("OCI_CLI_PASSPHRASE","secret-value")
        .args("os bucket list -ns mock --compartment-id example --fields tags --fields=TAGS --all".split_whitespace())
        .arg(flag).output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let err = String::from_utf8(output.stderr).unwrap();
        assert!(err.contains("DEBUG: oci 3.98.0"), "{err}");
        assert!(!err.contains("secret-value"));
    }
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
            .args(["--config-file","missing-config","--debug"])
            .output()
            .unwrap();
        match result.status.code() {
            Some(3) => assert!(result.stderr.ends_with(b"is not implemented yet\n")),
            Some(1) => assert!(String::from_utf8_lossy(&result.stdout).contains("Could not find config file"),"{result:?}"),
            _ => panic!("unexpected dispatch result {result:?}"),
        }
    }
}

#[test]
fn bucket_empty_prompts_before_loading_credentials() {
    let result = Command::new(env!("CARGO_BIN_EXE_roci"))
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .args("os bucket delete -ns store -bn test --empty".split_whitespace())
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8(result.stdout)
        .unwrap()
        .contains("delete the bucket as well as all replication policies"));
    assert_eq!(result.stderr, b"Abort: \n");
}

#[test]
fn release_flags_are_eager_and_do_not_load_an_oci_profile() {
    let home = tempfile::tempdir().unwrap();
    for (flag, code, source) in [
        ("--latest-version", 2, "Pypi"),
        ("--release-info", 0, "Github"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_roci"))
            .env_clear()
            .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
            .env("HOME", home.path())
            .env("REQUESTS_CA_BUNDLE", home.path().join("missing"))
            .arg(flag)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(code), "{output:?}");
        assert!(String::from_utf8(output.stdout)
            .unwrap()
            .starts_with(&format!("Unable to access {source}.")));
    }
}

#[test]
fn blank_wrapper_ids_are_rejected_before_loading_credentials() {
    for (path, flag) in [
        ("data-science ml-app get", "--ml-app-id"),
        ("network nsg get", "--nsg-id"),
    ] {
        for value in ["", "  "] {
            let out = Command::new(env!("CARGO_BIN_EXE_roci"))
                .env_clear()
                .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
                .args(path.split_whitespace())
                .args([flag, value])
                .output()
                .unwrap();
            assert_eq!(out.status.code(), Some(2), "{out:?}");
            assert!(out.stderr.is_empty());
            assert_eq!(String::from_utf8(out.stdout).unwrap(),format!("Usage: oci {path} [OPTIONS]\n\nError: Parameter {flag} cannot be whitespace or empty string\n\nFor OCI CLI commands and parameters suggestion, auto completion and other useful features, try the Interactive mode by typing `oci -i`.\n"));
        }
    }
}
