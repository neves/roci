use std::process::Command;

#[test]
fn reference_version() {
    for args in [&["--version"][..], &["-v"], &["--version", "--help"]] {
        let output = Command::new(env!("CARGO_BIN_EXE_roci"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(0), "{args:?}");
        assert_eq!(output.stdout, b"3.98.0\n");
        assert!(output.stderr.is_empty());
    }
}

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
