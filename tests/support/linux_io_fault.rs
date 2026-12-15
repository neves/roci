use std::{path::Path, process::Command};

pub fn compile(directory: &Path) -> std::path::PathBuf {
    let library = directory.join("linux-io-fault.so");
    let output = Command::new("cc")
        .args(["-shared", "-fPIC", "-Wall", "-Wextra", "-Werror"])
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/linux-io-fault.c"
        ))
        .arg("-o")
        .arg(&library)
        .arg("-ldl")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    library
}
