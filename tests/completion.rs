//! `roci completion <shell>` (ticket 76): local extension printing
//! the supported shell's completion definition to stdout. Fixtures
//! use temporary homes; the suite runs under the offline wrapper,
//! so any external request would fail instead of succeeding
//! silently.

use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};
use tempfile::TempDir;

fn roci(home: &Path, args: &[&str]) -> Output {
    roci_stdin(home, args, "")
}

fn roci_stdin(home: &Path, args: &[&str], stdin: &str) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
    command
        .env("HOME", home)
        .env_remove("OCI_CLI_PROFILE")
        .env_remove("OCI_CLI_CONFIG_FILE")
        .env_remove("OCI_CONFIG_FILE")
        .env_remove("OCI_CLI_RC_FILE")
        .env_remove("_OCI_COMPLETE")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

/// Recursive snapshot of a home directory: relative path -> bytes
/// (directories marked), so any write is visible.
fn snapshot(home: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(dir: &Path, home: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let relative = path
                .strip_prefix(home)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            if path.is_dir() && !path.is_symlink() {
                out.insert(relative, b"<dir>".to_vec());
                walk(&path, home, out);
            } else if path.is_symlink() {
                out.insert(
                    relative,
                    format!("<link:{}>", fs::read_link(&path).unwrap().display()).into_bytes(),
                );
            } else {
                out.insert(relative, fs::read(&path).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(home, home, &mut out);
    out
}

fn fixture_home() -> TempDir {
    let home = TempDir::new().unwrap();
    fs::write(home.path().join(".bashrc"), "# keep me\n").unwrap();
    fs::create_dir_all(home.path().join(".oci")).unwrap();
    fs::write(home.path().join(".oci/config"), "[DEFAULT]\n").unwrap();
    home
}

#[test]
fn supported_shells_are_deterministic_and_write_nothing() {
    let home = fixture_home();
    let before = snapshot(home.path());
    for shell in ["bash", "powershell"] {
        let first = roci(home.path(), &["completion", shell]);
        let second = roci(home.path(), &["completion", shell]);
        assert_eq!(first.status.code(), Some(0), "{shell}");
        assert!(first.stderr.is_empty(), "{shell}: {:?}", first.stderr);
        assert_eq!(first.stdout, second.stdout, "{shell} not deterministic");
        let script = String::from_utf8(first.stdout).unwrap();
        assert!(script.contains("roci"), "{shell}");
        // Only the script: no status or warning text.
        assert!(!script.contains("Success"), "{shell}");
        assert!(!script.contains("Restart"), "{shell}");
        assert_eq!(snapshot(home.path()), before, "{shell} wrote files");
    }
    let bash = roci(home.path(), &["completion", "bash"]);
    assert!(String::from_utf8(bash.stdout)
        .unwrap()
        .contains("complete -F _oci_completion -o default oci roci"));
    let powershell = roci(home.path(), &["completion", "powershell"]);
    assert!(String::from_utf8(powershell.stdout)
        .unwrap()
        .contains("Register-ArgumentCompleter -Native -CommandName oci,roci"));
    assert_eq!(snapshot(home.path()), before);
}

#[test]
fn generated_bash_passes_syntax_check_and_matches_installer() {
    let home = fixture_home();
    let generated = roci(home.path(), &["completion", "bash"]);
    assert_eq!(generated.status.code(), Some(0));
    // Syntax check where the interpreter is available (bash is the
    // shell this script targets; absence is reported, not hidden).
    match Command::new("bash")
        .arg("-n")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(mut child) => {
            child
                .stdin
                .take()
                .unwrap()
                .write_all(&generated.stdout)
                .unwrap();
            let checked = child.wait_with_output().unwrap();
            assert!(
                checked.status.success(),
                "bash -n rejected generated script: {}",
                String::from_utf8_lossy(&checked.stderr)
            );
        }
        Err(error) => eprintln!("bash unavailable for syntax check: {error}"),
    }
    // Existing installer behavior is unchanged: it still installs
    // byte-identically the script generation prints.
    let installed_home = fixture_home();
    let install = roci_stdin(installed_home.path(), &["setup", "autocomplete"], "\n\n");
    assert_eq!(
        install.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&install.stdout)
    );
    let installed = fs::read(installed_home.path().join(".oci/bin/oci_autocomplete.sh")).unwrap();
    assert_eq!(installed, generated.stdout);
    assert!(String::from_utf8_lossy(&install.stdout).contains("Success!"));
}

#[test]
fn unsupported_and_malformed_requests_are_usage_errors_without_writes() {
    let home = fixture_home();
    let before = snapshot(home.path());
    for args in [
        vec!["completion", "zsh"],
        vec!["completion", "fish"],
        vec!["completion", "BASH"],
        vec!["completion"],
        vec!["completion", "bash", "extra"],
    ] {
        let output = roci(home.path(), &args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?} polluted stdout");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(
            stderr.contains("Usage: roci completion <shell>"),
            "{stderr}"
        );
        assert_eq!(snapshot(home.path()), before, "{args:?} wrote files");
    }
    let unsupported = roci(home.path(), &["completion", "zsh"]);
    let stderr = String::from_utf8(unsupported.stderr).unwrap();
    assert!(
        stderr.contains("unsupported shell 'zsh' (supported: bash, powershell)"),
        "{stderr}"
    );
    assert_eq!(snapshot(home.path()), before);
}

#[test]
fn help_documents_supported_shells_and_unsupported_error() {
    let home = fixture_home();
    let before = snapshot(home.path());
    for args in [vec!["completion", "--help"], vec!["--help", "completion"]] {
        let output = roci(home.path(), &args);
        assert_eq!(output.status.code(), Some(0), "{args:?}");
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(
            stdout.contains("Usage: roci completion <shell>"),
            "{stdout}"
        );
        assert!(stdout.contains("Supported shells: bash,"), "{stdout}");
        assert!(stdout.contains("unsupported shell"), "{stdout}");
        assert!(output.stderr.is_empty(), "{args:?}");
    }
    assert_eq!(snapshot(home.path()), before);
}

#[cfg(unix)]
#[test]
fn write_failure_is_an_error_not_a_truncated_script() {
    // /dev/full fails every write, so the error path in the real
    // binary is exercised deterministically (the script is smaller
    // than a pipe buffer, so a closed pipe would race).
    let home = fixture_home();
    let full = fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_roci"))
        .env("HOME", home.path())
        .env_remove("_OCI_COMPLETE")
        .args(["completion", "bash"])
        .stdout(Stdio::from(full))
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("could not write completion script"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
