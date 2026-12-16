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
    /// Expected fixture request log (`METHOD path` per request) for
    /// invalid-input cases. When present, replay runs with temporary
    /// credentials, a loopback endpoint supplied by environment (so the
    /// recorded argv stays exact), an empty stdin, and a snapshot of
    /// the temporary home and working directory that must not change.
    #[serde(default)]
    pub(super) requests: Option<Vec<String>>,
    #[serde(default)]
    pub(super) request_only: bool,
    pub(super) stdout: String,
    pub(super) stdout_bytes: Option<Vec<u8>>,
    pub(super) stderr: String,
    pub(super) exit_code: i32,
}

pub(super) fn check(case: &Case) -> Result<(), String> {
    if case.requests.is_some() {
        return check_fixture(case);
    }
    check_with(case, support::run)
}

type FixtureFiles<'a> = (
    Vec<tempfile::TempDir>,
    std::collections::BTreeMap<&'a str, std::path::PathBuf>,
    Vec<(tempfile::TempDir, &'a String)>,
);

fn build_command(case: &Case) -> (Command, FixtureFiles<'_>) {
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
    (command, (files, file_paths, outputs))
}

fn compare(case: &Case, observed: &Output, fixture: FixtureFiles<'_>) -> Result<(), String> {
    let (_files, file_paths, outputs) = fixture;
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

pub(super) fn check_with(
    case: &Case,
    replay: impl FnOnce(&mut Command, &support::Exchange) -> Result<Output, String>,
) -> Result<(), String> {
    let (mut command, fixture) = build_command(case);
    let observed = match &case.request {
        Some(exchange) => {
            replay(&mut command, exchange).map_err(|e| format!("{}: {e}", case.id))?
        }
        None if case.request_only => return Err("request-only case without exchange".into()),
        None => command.output().expect("execute roci"),
    };
    compare(case, &observed, fixture)
}

fn snapshot(roots: &[(&str, &std::path::Path)]) -> std::collections::BTreeMap<String, Vec<u8>> {
    let mut files = std::collections::BTreeMap::new();
    for (label, root) in roots {
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    stack.push(path);
                } else {
                    let name = path.strip_prefix(root).unwrap().to_string_lossy();
                    files.insert(format!("{label}/{name}"), std::fs::read(&path).unwrap());
                }
            }
        }
    }
    files
}

fn check_fixture(case: &Case) -> Result<(), String> {
    let expected = case.requests.as_ref().unwrap();
    let (mut command, fixture) = build_command(case);
    let exchange: support::Exchange =
        serde_json::from_value(serde_json::json!({"path": "/", "reply": null})).unwrap();
    let home = support::home(&exchange);
    let work = tempfile::tempdir().unwrap();
    std::fs::write(work.path().join("sentinel.txt"), "keep\n").unwrap();
    if case.stdin.is_none() {
        // A prompt would read EOF; its text would break the exact
        // stdout comparison, so prompts cannot pass silently.
        command.stdin(tempfile::tempfile().unwrap());
    }
    #[cfg(windows)]
    support::preserve_system_root(&mut command);
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let host = server.server_addr().to_string();
    command
        .current_dir(work.path())
        .env("HOME", home.path())
        .env("USERPROFILE", home.path())
        .env("OCI_CLI_ENDPOINT", format!("http://{host}"));
    let roots = [("home", home.path()), ("work", work.path())];
    let before = snapshot(&roots);
    let (observed, requests) = std::thread::scope(|scope| {
        let handler = scope.spawn(|| {
            let mut requests = Vec::new();
            while let Ok(mut request) = server.recv() {
                let mut body = Vec::new();
                let _ = request.as_reader().read_to_end(&mut body);
                requests.push(format!("{} {}", request.method(), request.url()));
                let response = tiny_http::Response::from_string(
                    r#"{"code":"NotAuthorizedOrNotFound","message":"fixture"}"#,
                )
                .with_status_code(404)
                .with_header(
                    "opc-request-id: test-request"
                        .parse::<tiny_http::Header>()
                        .unwrap(),
                )
                .with_header(
                    "Content-Type: application/json"
                        .parse::<tiny_http::Header>()
                        .unwrap(),
                );
                let _ = request.respond(response);
            }
            requests
        });
        let observed = command.output().expect("execute roci");
        server.unblock();
        (observed, handler.join().unwrap())
    });
    if &requests != expected {
        return Err(format!(
            "{}: unexpected request log {requests:?}, expected {expected:?}",
            case.id
        ));
    }
    if snapshot(&roots) != before {
        return Err(format!("{}: unexpected file write", case.id));
    }
    compare(case, &observed, fixture)
}
