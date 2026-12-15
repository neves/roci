use std::{fs, process::Command};

#[test]
fn config_errors_stop_before_network_access() {
    let dir = std::env::temp_dir().join(format!("roci-config-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("config");
    let run = |config: Option<&str>, endpoint: Option<&str>, expected: &str| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_roci"));
        cmd.env_remove("OCI_CLI_RC_FILE");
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
        .env_remove("OCI_CLI_RC_FILE")
        .args(["iam", "region", "list", "--config-file"])
        .arg(&path)
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(1));
    assert!(!missing.stderr.is_empty());
    run(None, None, "environment variable");
    run(Some("[other]"), None, "Profile 'DEFAULT' not found");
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

#[test]
fn explicit_profile_and_config_override_environment_and_defaults() {
    let home = tempfile::tempdir().unwrap();
    fs::create_dir(home.path().join(".oci")).unwrap();
    fs::write(
        home.path().join(".oci/config"),
        "[DEFAULT]\nregion=bad/default\n",
    )
    .unwrap();
    let file = home.path().join("other");
    fs::write(
        &file,
        "[selected]\nregion=us-ashburn-1\n[DEFAULT]\nregion=bad/env\n",
    )
    .unwrap();
    let run = |args: &[&str], env_profile: &str, env_config: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_roci"))
            .env_remove("OCI_CLI_RC_FILE")
            .args(["iam", "region", "list"])
            .args(args)
            .env("HOME", home.path())
            .env("OCI_CLI_CONFIG_FILE", env_config)
            .env("OCI_CLI_PROFILE", env_profile)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        String::from_utf8(output.stderr).unwrap()
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    }
    let explicit = Command::new(env!("CARGO_BIN_EXE_roci"))
        .env_remove("OCI_CLI_RC_FILE")
        .args(["iam", "region", "list", "--region", "IAD"])
        .env("HOME", home.path())
        .env("OCI_CLI_REGION", "invalid/")
        .env_remove("OCI_CLI_PROFILE")
        .env_remove("OCI_CLI_CONFIG_FILE")
        .output()
        .unwrap();
    assert!(String::from_utf8(explicit.stderr)
        .unwrap()
        .ends_with("missing config value tenancy\n"));
    let file = file.to_str().unwrap();
    assert!(run(&["--config-file", "~/.oci/config"], "selected", file)
        .contains("missing config value tenancy"));
    assert!(run(&[], "selected", file).contains("missing config value tenancy"));
    assert!(run(
        &["--config-file", file, "--profile", "selected"],
        "wrong",
        "absent"
    )
    .contains("missing config value tenancy"));
    assert_eq!(run(&[],"missing",file),format!("ERROR: Profile 'missing' not found in config file {file} For more info about config file and how to get required information, see https://docs.oracle.com/en-us/iaas/Content/API/Concepts/sdkconfig.htm\n"));
}

#[test]
fn config_path_fallbacks() {
    let home = tempfile::tempdir().unwrap();
    let run = |env: Option<&str>| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_roci"));
        cmd.env_remove("OCI_CLI_RC_FILE");
        cmd.args(["iam", "region", "list"])
            .env("HOME", home.path())
            .env_remove("OCI_CLI_CONFIG_FILE")
            .env_remove("OCI_CLI_PROFILE")
            .env_remove("OCI_CONFIG_FILE");
        if let Some(value) = env {
            cmd.env("OCI_CONFIG_FILE", value);
        }
        let out = cmd.output().unwrap();
        assert_eq!(out.status.code(), Some(1));
        (
            String::from_utf8(out.stdout).unwrap(),
            String::from_utf8(out.stderr).unwrap(),
        )
    };
    let path = home.path().join(".oci/config");
    let missing=(format!("ERROR: Could not find config file at {}\nDo you want to create a new config file? [Y/n]: ",path.display()),"Abort: \n".to_owned());
    assert_eq!(run(None), missing);
    fs::create_dir(home.path().join(".oraclebmc")).unwrap();
    fs::write(home.path().join(".oraclebmc/config"), "[DEFAULT]\n").unwrap();
    assert!(run(None).1.ends_with("missing config value region\n"));
    assert_eq!(run(Some("~/missing")), missing);
    assert_eq!(
        run(Some(home.path().join("absent").to_str().unwrap())),
        missing
    );
    let directory = run(Some(home.path().to_str().unwrap()));
    assert!(directory.0.is_empty() && !directory.1.is_empty());
    fs::write(home.path().join("env"), "[DEFAULT]\nregion=us-ashburn-1\n").unwrap();
    assert!(run(Some("~/env"))
        .1
        .ends_with("missing config value tenancy\n"));
    fs::create_dir(home.path().join(".oci")).unwrap();
    fs::write(path, "[DEFAULT]\nregion=bad/region\n").unwrap();
    assert!(run(Some("~/env")).1.ends_with("invalid region\n"));
}
#[test]
fn platform_permission_warnings() {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join(".oci");
    fs::create_dir(&dir).unwrap();
    let config = dir.join("config");
    let key = dir.join("key.pem");
    fs::write(&config,"[DEFAULT]\nregion=us-ashburn-1\nuser=user\ntenancy=tenancy\nfingerprint=test\nkey_file=~/.oci/key.pem\n").unwrap();
    fs::write(&key, "invalid").unwrap();
    #[cfg(windows)]
    for file in [&config, &key] {
        // Use the well-known Everyone SID so this also works on localized runners.
        let grant = Command::new("icacls")
            .arg(file)
            .args(["/grant", "*S-1-1-0:(R)"])
            .output()
            .unwrap();
        assert!(grant.status.success(), "{grant:?}");
    }
    #[cfg(unix)]
    let warning = |path: &std::path::Path| {
        format!("WARNING: Permissions on {0} are too open. \nTo fix this please try executing the following command: \noci setup repair-file-permissions --file {0} \nAlternatively to hide this warning, you may set the environment variable, OCI_CLI_SUPPRESS_FILE_PERMISSIONS_WARNING: \nexport OCI_CLI_SUPPRESS_FILE_PERMISSIONS_WARNING=True\n\n",path.display())
    };
    let run = |suppress: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_roci"))
            .env_clear()
            .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
            .args(["iam", "region", "list", "--endpoint", "http://127.0.0.1:9"])
            .env("HOME", home.path())
            .env("USERPROFILE", home.path())
            .env("OCI_CLI_SUPPRESS_FILE_PERMISSIONS_WARNING", suppress)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.ends_with("no items found\n"), "{stderr}");
        stderr
    };
    #[cfg(unix)]
    for (mode, suppress, warn) in [
        (0o400, "False", false),
        (0o644, "false", true),
        (0o700, "", true),
        (0o777, "True", false),
    ] {
        for file in [&config, &key] {
            fs::set_permissions(file, fs::Permissions::from_mode(mode)).unwrap();
        }
        let stderr = run(suppress);
        if warn {
            assert!(
                stderr.starts_with(&(warning(&config) + &warning(&key))),
                "{stderr}"
            );
        } else {
            assert!(!stderr.contains("WARNING:"));
        }
    }
    #[cfg(not(unix))]
    assert!(!run("False").contains("WARNING:"));
}
