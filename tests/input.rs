use std::{fs, process::Command};
fn cli() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_roci"));
    cmd.env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .args(["os", "ns", "get", "--from-json"]);
    cmd
}

#[test]
fn json_files_are_validated_before_authentication() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("input.json");
    for (text, expected) in [
        ("{", "Parameter 'from-json' must be in JSON format."),
        ("[1]", "We expect a JSON object"),
        ("{}", "environment variable"),
    ] {
        fs::write(&path, text).unwrap();
        let result = cli()
            .arg(format!("FILE://{}", path.display()))
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(1));
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(expected),
            "{result:?}"
        );
    }
    let result = cli().arg("file://~/input.json").output().unwrap();
    assert!(String::from_utf8_lossy(&result.stderr).contains("environment variable"));
}

#[cfg(unix)]
#[test]
fn stdin_file_accepts_piped_input() {
    use std::{io::Write, process::Stdio};
    let mut child = cli()
        .arg("file:///dev/stdin")
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"[42]").unwrap();
    let result = child.wait_with_output().unwrap();
    assert_eq!(
        result.stderr,
        b"We expect a JSON object to be provided to --from-json\n"
    );
}
