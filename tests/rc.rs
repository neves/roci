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
            format!("# test\n\n[OCI_CLI_SETTINGS]\n  default_profile = {name}\n[OCI_CLI_CANNED_QUERIES]\nexample=data\n    | [0]\n"),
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

#[test]
fn scoped_and_global_aliases_preserve_usage_and_real_commands() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("aliases");
    fs::write(
        &path,
        "[OCI_CLI_COMMAND_ALIASES]\nls=list\nrg=iam.region\nget=list\n",
    )
    .unwrap();
    for (input,canonical,warning) in [
        ("iam rg ls","iam region list",""),
        ("os ns get","os ns get","Could not use 'get' as an alias for 'list' as it belongs to an existing command under 'os ns'\n"),
        ("os bucket ls","os bucket list",""),
    ] {
        let run=|args:&str, aliases:bool|{
            let mut cmd=cli(home.path());
            if aliases{cmd.arg("--cli-rc-file").arg(&path);}
            cmd.args(args.split_whitespace()).arg("--help").output().unwrap()
        };
        let actual=run(input,true);
        let base=run(canonical,false);
        assert!(actual.status.success());
        assert_eq!(String::from_utf8(actual.stderr).unwrap(),warning);
        assert_eq!(String::from_utf8(actual.stdout).unwrap(),String::from_utf8(base.stdout).unwrap().replacen(canonical,input,1));
    }
    let other = cli(home.path())
        .arg("--cli-rc-file")
        .arg(path)
        .args(["os", "rg", "ls"])
        .output()
        .unwrap();
    assert_eq!(other.status.code(), Some(2));
}

#[test]
fn leaf_defaults_use_profile_and_most_specific_name() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("aliases");
    fs::write(&path,"[OCI_CLI_PARAM_ALIASES]\n--cid=--compartment-id\n-f=--fields\n[DEFAULT]\nos.namespace=mock\nlimit=bad\nos.bucket.limit=7\n[TEAM]\nos.bucket.list.cid=example\nos.bucket.list.fields=tags\n  tags\n[INVALID]\nns=mock\ncompartment-id=test\nos.bucket.list.limit=wrong\n").unwrap();
    for (args, code) in [
        ("--profile TEAM", 1),
        ("--profile INVALID", 2),
        ("--profile INVALID --limit 4", 1),
        ("--cid example -f tags", 1),
        ("--profile UNKNOWN", 1),
    ] {
        let result = cli(home.path())
            .arg("--cli-rc-file")
            .arg(&path)
            .args(["os", "bucket", "list"])
            .args(args.split_whitespace())
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(code), "{args} {result:?}");
        if args.contains("UNKNOWN") {
            assert!(String::from_utf8_lossy(&result.stderr).contains("Missing option"));
        } else if code == 1 {
            assert!(String::from_utf8_lossy(&result.stdout).contains("Could not find config file"));
        }
        if code == 2 {
            assert!(String::from_utf8(result.stdout)
                .unwrap()
                .contains("'wrong' is not a valid integer"));
        }
    }
}

#[test]
fn incomplete_rc_entries_cannot_set_a_profile() {
    let home = tempfile::tempdir().unwrap();
    let file = home.path().join("incomplete");
    fs::write(&file, "[OCI_CLI_SETTINGS]\ndefault_profile\n").unwrap();
    let result = cli(home.path())
        .arg("--cli-rc-file")
        .arg(file)
        .args(["iam", "region", "list", "--help"])
        .output()
        .unwrap();
    assert!(result.status.success());
}

#[test]
fn explicit_location_overrides_environment_then_rc() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join(".oci");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("config"), "[DEFAULT]\n").unwrap();
    fs::write(
        dir.join("oci_cli_rc"),
        "[DEFAULT]\nregion=bad/region\nos.endpoint=http://invalid.example\niam.no_retry=true\n",
    )
    .unwrap();
    for (command, key, flag, expected) in [
        (
            "iam region list",
            "OCI_CLI_REGION",
            "--region",
            "invalid region",
        ),
        (
            "os ns get",
            "OCI_CLI_ENDPOINT",
            "--endpoint",
            "expected an HTTPS origin",
        ),
    ] {
        let good = if flag == "--region" {
            "IAD"
        } else {
            "https://example.invalid"
        };
        for mode in 0..3 {
            let mut cmd = cli(home.path());
            cmd.args(command.split_whitespace());
            if mode == 1 {
                cmd.env(key, good);
            }
            if mode == 2 {
                cmd.env(key, "bad/value").args([flag, good]);
            }
            let result = cmd.output().unwrap();
            let err = String::from_utf8(result.stderr).unwrap();
            assert!(
                err.contains(if mode == 0 {
                    expected
                } else {
                    "missing config value tenancy"
                }),
                "{err}"
            );
        }
    }
    let result = cli(home.path())
        .args(["iam", "region", "list", "--max-retries", "3"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
    assert!(String::from_utf8(result.stdout)
        .unwrap()
        .contains("not applicable"));
}

#[test]
fn auth_flag_overrides_environment_and_profile_defaults() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("auth");
    fs::write(&path, "[DEFAULT]\nauth=pkcs11\n").unwrap();
    let invalid = home.path().join("unknown");
    fs::write(&invalid, "[DEFAULT]\nauth=unknown\n").unwrap();
    let result = cli(home.path())
        .arg("--cli-rc-file")
        .arg(&invalid)
        .args(["iam", "region", "list"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(3));
    for (env, flag, code, expected) in [
        (None, None, 1, "Could not find config file"),
        (
            Some("instance_obo_user"),
            None,
            1,
            "Could not find config file",
        ),
        (Some("invalid"), None, 2, "Invalid value for OCI_CLI_AUTH"),
        (
            Some("invalid"),
            Some("api_key"),
            1,
            "Could not find config file",
        ),
    ] {
        let mut cmd = cli(home.path());
        cmd.arg("--cli-rc-file")
            .arg(&path)
            .args(["iam", "region", "list"]);
        if let Some(value) = env {
            cmd.env("OCI_CLI_AUTH", value);
        }
        if let Some(value) = flag {
            cmd.args(["--auth", value]);
        }
        let output = cmd.output().unwrap();
        assert_eq!(output.status.code(), Some(code));
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(text.contains(expected), "{text}");
    }
}

#[test]
fn missing_and_expired_tokens_do_not_send_requests() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("config");
    for (file, text, expected) in [
        (false, None, "must be specified"),
        (true, None, "does not exist"),
        (true, Some("bad"), "DecodeError: Not enough segments"),
        (
            true,
            Some("abc.eyJleHAiOjQxMDI0NDQ4MDB9.bad!"),
            "Invalid token encoding",
        ),
        (true, Some("abc.!.abc"), "Invalid payload padding"),
        (true, Some("abc.YQ.abc"), "Invalid payload string"),
        (true, Some("abc.e30.abc"), "KeyError: 'exp'"),
        (true, Some("abc.eyJleHAiOjF9.abc"), "Abort: "),
    ] {
        let config = if file {
            "security_token_file=~/token"
        } else {
            ""
        };
        fs::write(&path, format!("[DEFAULT]\nregion=IAD\n{config}\n")).unwrap();
        if let Some(value) = text {
            fs::write(home.path().join("token"), value).unwrap();
        }
        let result = cli(home.path())
            .env("OCI_CLI_SUPPRESS_FILE_PERMISSIONS_WARNING", "True")
            .env("OCI_CLI_AUTH", "security_token")
            .args(["iam", "region", "list", "--config-file"])
            .arg(&path)
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(1));
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(expected),
            "{result:?}"
        );
        if expected == "Abort: " {
            assert!(result.stdout.ends_with(b"profile? [Y/n]: "));
        }
    }
}

#[test]
fn all_global_aliases_validate_arity_before_dispatch() {
    let home = tempfile::tempdir().unwrap();
    let mut aliases = std::collections::BTreeSet::new();
    for line in include_str!("../data/global-options.txt").lines() {
        let (flag, kind) = line.split_once(' ').unwrap();
        assert!(aliases.insert(flag));
        let (arg, message) = match kind {
            "flag" => (format!("{flag}=bad"), "does not take a value."),
            "value" => (flag.to_owned(), "requires an argument."),
            unknown => panic!("unknown option type {unknown}"),
        };
        let result = cli(home.path())
            .args(["iam", "region", "list", &arg])
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(2), "{flag}");
        assert_eq!(
            String::from_utf8(result.stderr).unwrap(),
            format!("Error: Option '{flag}' {message}\n")
        );
    }
    assert_eq!(aliases.len(), 37);
}

#[test]
fn defaults_select_templates_and_diagnostics_without_credentials() {
    let home = tempfile::tempdir().unwrap();
    let rc = home.path().join("rc");
    let run = |setting: &str, extra: &[&str]| {
        fs::write(&rc, format!("[DEFAULT]\n{setting}\n")).unwrap();
        cli(home.path())
            .args([
                "os",
                "bucket",
                "create",
                "--namespace",
                "store",
                "--name",
                "bucket",
                "--compartment-id",
                "test",
                "--defaults-file",
            ])
            .arg(&rc)
            .args(extra)
            .output()
            .unwrap()
    };
    for (setting, flag) in [
        (
            "generate-full-command-json-input=true",
            "--generate-full-command-json-input",
        ),
        (
            "generate-param-json-input=freeform-tags",
            "--generate-param-json-input=freeform-tags",
        ),
    ] {
        let expected = run("", &[flag]);
        assert!(
            expected.status.success() && !expected.stdout.is_empty(),
            "{expected:?}"
        );
        let result = run(setting, &[]);
        assert_eq!(result.stdout, expected.stdout, "{setting}");
        assert!(result.status.success());
    }
    let result = run("debug=true\ncert-bundle=missing", &[]);
    let err = String::from_utf8_lossy(&result.stderr);
    assert!(
        err.contains("DEBUG: oci") && err.contains("Cannot find cert_bundle file"),
        "{result:?}"
    );
}
