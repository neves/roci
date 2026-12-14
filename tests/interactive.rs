use std::{
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn interactive_entry_accepts_one_command_or_cancels() {
    let home = tempfile::tempdir().unwrap();
    for (prefix, line, code, expected) in [
        ("-i", "--version\n", 0, env!("CARGO_PKG_VERSION")),
        (
            "--cli-auto-prompt iam",
            "region 'list' --help\n",
            0,
            "oci iam region list",
        ),
        ("", "-v\n", 0, env!("CARGO_PKG_VERSION")),
        ("os ns -i", "get -h\n", 0, "oci os ns get"),
        ("-i", "", 0, ""),
        ("iam region list -i", "\u{3}\n", 0, ""),
        (
            "-i",
            "--profile team\n",
            0,
            "--profile param should be provided before entering into interactive mode",
        ),
        ("-i", "'unfinished\n", 2, ""),
        ("-i", "--region\n", 2, ""),
        ("-i", "; touch side-effect\n", 2, ""),
    ] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_roci"));
        cmd.env_clear()
            .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
            .current_dir(home.path())
            .env("HOME", home.path())
            .args(prefix.split_whitespace())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if prefix.is_empty() {
            cmd.env("OCI_CLI_AUTO_PROMPT", "true");
        }
        let mut child = cmd.spawn().unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(line.as_bytes())
            .unwrap();
        let result = child.wait_with_output().unwrap();
        assert_eq!(
            result.status.code(),
            Some(code),
            "{prefix} {line}: {result:?}"
        );
        assert!(
            String::from_utf8_lossy(&result.stderr).contains("oci> "),
            "{result:?}"
        );
        if expected.is_empty() {
            assert!(result.stdout.is_empty(), "{result:?}");
        } else {
            assert!(
                String::from_utf8_lossy(&result.stdout).contains(expected),
                "{prefix} {line}"
            );
        }
        assert!(!home.path().join("side-effect").exists());
    }
}
