use super::support;
use std::process::{Command, Output};

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Case {
    pub(super) stdin: Option<String>,
    #[serde(default)]
    pub(super) files: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub(super) env: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub(super) outputs: std::collections::BTreeMap<String, String>,
    pub(super) id: String,
    pub(super) argv: Vec<String>,
    pub(super) request: Option<support::Exchange>,
    #[serde(default)]
    pub(super) request_only: bool,
    pub(super) stdout: String,
    pub(super) stdout_bytes: Option<Vec<u8>>,
    pub(super) stderr: String,
    pub(super) exit_code: i32,
}

pub(super) fn check(case: &Case) -> Result<(), String> {
    check_with(case, support::run)
}

pub(super) fn check_with(
    case: &Case,
    replay: impl FnOnce(&mut Command, &support::Exchange) -> Result<Output, String>,
) -> Result<(), String> {
    let executable =
        std::env::var_os("ROCI_TEST_BIN").unwrap_or_else(|| env!("CARGO_BIN_EXE_roci").into());
    let mut command = Command::new(executable);
    command.env_clear();
    let mut files = Vec::new();
    let mut file_paths = std::collections::BTreeMap::new();
    let mut outputs = Vec::new();
    for arg in &case.argv {
        if let Some(content) = case.files.get(arg) {
            let dir = tempfile::tempdir().unwrap();
            let name = std::path::Path::new(arg).file_name().unwrap();
            let file = dir.path().join(name);
            std::fs::write(&file, content).unwrap();
            command.arg(&file);
            file_paths.insert(arg.as_str(), file);
            files.push(dir);
        } else if let Some(expected) = case.outputs.get(arg) {
            let dir = tempfile::tempdir().unwrap();
            command.arg(dir.path().join("output"));
            outputs.push((dir, expected));
        } else {
            command.arg(arg);
        }
    }
    for (name, value) in &case.env {
        command.env(name, value);
    }
    assert_eq!(
        files.len(),
        case.files.len(),
        "unbound fixture in {}",
        case.id
    );
    if let Some(input) = &case.stdin {
        use std::io::{Seek, Write};
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(input.as_bytes()).unwrap();
        file.rewind().unwrap();
        command.stdin(file);
    }
    if let Some(profile) = std::env::var_os("LLVM_PROFILE_FILE") {
        command.env("LLVM_PROFILE_FILE", profile);
    }
    let observed = match &case.request {
        Some(exchange) => {
            replay(&mut command, exchange).map_err(|e| format!("{}: {e}", case.id))?
        }
        None if case.request_only => return Err("request-only case without exchange".into()),
        None => command.output().expect("execute roci"),
    };
    assert_eq!(
        outputs.len(),
        case.outputs.len(),
        "unbound output in {}",
        case.id
    );
    for (dir, expected) in outputs {
        let actual = std::fs::read(dir.path().join("output"))
            .map_err(|e| format!("{}: output file: {e}", case.id))?;
        if actual != expected.as_bytes() {
            return Err(format!("{}: output file mismatch", case.id));
        }
    }
    for (field, matches) in [
        ("exit code", observed.status.code() == Some(case.exit_code)),
        (
            "stdout",
            case.request_only || {
                let mut expected = case
                    .stdout
                    .replace("{roci_version}", env!("CARGO_PKG_VERSION"));
                for (name, path) in &file_paths {
                    expected =
                        expected.replace(&format!("{{file:{name}}}"), &path.to_string_lossy());
                }
                observed.stdout == case.stdout_bytes.as_deref().unwrap_or(expected.as_bytes())
            },
        ),
        ("stderr", observed.stderr == case.stderr.as_bytes()),
    ] {
        if !matches {
            return Err(format!("{}: {field} mismatch", case.id));
        }
    }
    Ok(())
}
