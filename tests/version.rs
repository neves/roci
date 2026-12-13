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
