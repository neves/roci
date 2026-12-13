mod support;
use serde_json::json;
use std::process::Command;
const BYTES: &[u8] = &[0, 255, 65, 98, 10];

#[test]
fn stdout_is_binary_and_range_is_sent_only_on_get() {
    for range in [true, false] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
        command
            .env_clear()
            .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
            .args("os object get -ns store -bn demo --name a/b --file -".split_whitespace());
        let mut headers = json!({});
        if range {
            command.args(["--range", "bytes=0-4"]);
            headers["range"] = "bytes=0-4".into();
        }
        let exchange = serde_json::from_value(
            json!({"path":"/n/store/b/demo/o/a%2Fb","headers":headers,"binary":BYTES,"reply":null}),
        )
        .unwrap();
        let output = support::run(&mut command, &exchange).unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, BYTES);
        assert!(output.stderr.is_empty());
    }
}

#[test]
fn unsupported_destinations_do_not_write_to_stdout() {
    let output = Command::new(env!("CARGO_BIN_EXE_roci"))
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .args("os object get -ns store -bn demo --name a/b --file example.bin --encryption-key-file mock".split_whitespace())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(3));
    assert!(output.stdout.is_empty());
}

#[test]
fn head_failure_does_not_start_a_get() {
    let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
    command
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .args("os object get -ns store -bn demo --name a/b --file -".split_whitespace());
    let exchange = serde_json::from_value(
        json!({"path":"/n/store/b/demo/o/a%2Fb","method":"HEAD","status":404,"reply":{}}),
    )
    .unwrap();
    let output = support::run(&mut command, &exchange).unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("head_object"));
}

#[test]
fn download_replaces_existing_file_without_prompting() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("example.bin");
    for exists in [false, true] {
        if exists {
            std::fs::write(&file, b"previous content").unwrap();
        }
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_roci"));
        cmd.env_clear()
            .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
            .args("os object get -ns store -bn demo --name a/b --file".split_whitespace())
            .arg(&file);
        let exchange = serde_json::from_value(
            json!({"path":"/n/store/b/demo/o/a%2Fb","binary":BYTES,"reply":null}),
        )
        .unwrap();
        let result = support::run(&mut cmd, &exchange).unwrap();
        assert!(result.status.success(), "{result:?}");
        assert!(result.stdout.is_empty());
        assert_eq!(result.stderr, b"Downloading object\n");
        assert_eq!(std::fs::read(&file).unwrap(), BYTES);
    }
}

#[test]
fn direct_download_writes_the_bytes_from_a_single_get() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("reply");
    let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
    command
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .args("api-gateway api content get --api-id demo --file".split_whitespace())
        .arg(&file);
    let exchange = serde_json::from_value(json!({"path":"/20190501/apis/demo/content",
        "binary":BYTES,"preflight":false,"reply":null}))
    .unwrap();
    let output = support::run(&mut command, &exchange).unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty());
    assert!(output.stderr.is_empty());
    assert_eq!(std::fs::read(file).unwrap(), BYTES);
}
