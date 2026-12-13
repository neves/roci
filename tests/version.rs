use std::process::Command;

#[test]
fn unsupported_invocations_do_not_report_success() {
    for args in [&[][..], &["os", "--version"], &["--version=bad"]] {
        let output = Command::new(env!("CARGO_BIN_EXE_roci"))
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
        ("--bad", "unsupported option --bad\n"),
        ("--profile", "missing value for --profile\n"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_roci"))
            .args(["iam", "region", "list", flag])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert_eq!(output.stderr, expected.as_bytes());
    }
}
