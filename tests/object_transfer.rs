mod support;

use serde_json::json;
use std::process::Command;

fn command(args: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
    command
        .env_clear()
        .envs(std::env::vars().filter(|(name, _)| name == "LLVM_PROFILE_FILE"))
        .args(args.split_whitespace());
    command
}

#[test]
fn put_uploads_binary_with_the_basename_and_renders_oci_headers() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("test.bin");
    let bytes = &[0, 255, 65, 10];
    std::fs::write(&file, bytes).unwrap();
    let mut command = command("os object put -bn demo --force --file");
    command.arg(&file);
    let exchange = serde_json::from_value(json!({
        "namespaces": ["store"],
        "path": "/n/store/b/demo/o/test.bin",
        "method": "PUT",
        "headers": {"content-type": "application/octet-stream"},
        "body_bytes": bytes,
        "unsignedBody": true,
        "reply": null,
        "responseHeaders": {"etag": "test-etag", "opc-content-md5": "test-md5"}
    }))
    .unwrap();
    let output = support::run(&mut command, &exchange).unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stderr, b"Uploading object\n");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap(),
        json!({"etag": "test-etag", "opc-content-md5": "test-md5"})
    );
}
