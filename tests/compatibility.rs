//! `roci compatibility <command...>` (ticket 77): offline inspection
//! of the embedded compatibility snapshot. Examples below were
//! checked against the source parity report the snapshot was
//! generated from. Fixtures use temporary homes; the suite runs
//! under the offline wrapper, so any external request would fail
//! instead of succeeding silently.

use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    process::{Command, Output},
};
use tempfile::TempDir;

fn roci(home: &Path, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
    command
        .env("HOME", home)
        .current_dir(home)
        .env_remove("OCI_CLI_PROFILE")
        .env_remove("OCI_CLI_CONFIG_FILE")
        .env_remove("OCI_CONFIG_FILE")
        .env_remove("OCI_CLI_RC_FILE")
        .env_remove("_OCI_COMPLETE")
        .args(args);
    command.output().unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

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
            if path.is_dir() {
                out.insert(relative, b"<dir>".to_vec());
                walk(&path, home, out);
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
    fs::write(
        home.path().join("aliases"),
        "[OCI_CLI_COMMAND_ALIASES]\nls=list\nrg=iam.region\n",
    )
    .unwrap();
    home
}

#[test]
fn each_recorded_category_is_reported_with_snapshot_identity() {
    let home = fixture_home();
    let before = snapshot(home.path());
    // (command, expected status) from the reviewed source report:
    // verified, error-only and missing leaves of the pinned
    // inventory. Partial/untested have no leaf in the current
    // snapshot and are covered by the unit tests and the generator
    // fixture instead.
    for (command, status) in [
        ("iam region list", "verified"),
        ("cloud-bridge discovery asset-source create", "error-only"),
        ("apm-traces scheduled-query delete", "missing"),
    ] {
        let mut args = vec!["compatibility"];
        args.extend(command.split(' '));
        let first = roci(home.path(), &args);
        let second = roci(home.path(), &args);
        assert_eq!(first.status.code(), Some(0), "{command}");
        assert!(first.stderr.is_empty(), "{command}");
        assert_eq!(first.stdout, second.stdout, "{command} not deterministic");
        let text = stdout(&first);
        assert!(text.contains(&format!("command: {command}\n")), "{text}");
        assert!(text.contains(&format!("status: {status}\n")), "{text}");
        assert!(
            text.contains("reference: Oracle OCI CLI 3.98.0 (SDK 2.194.0, Python 3.12)"),
            "{text}"
        );
        assert!(text.contains("snapshot: tested revision "), "{text}");
        assert!(text.contains("9397 pinned leaves"), "{text}");
        assert!(
            text.contains("does not imply every option or live-service"),
            "{text}"
        );
    }
    let missing = stdout(&roci(
        home.path(),
        &["compatibility", "apm-traces", "scheduled-query", "delete"],
    ));
    assert!(
        missing.contains("unsupported or unverified in this snapshot"),
        "{missing}"
    );
    assert_eq!(snapshot(home.path()), before, "query wrote files");
}

#[test]
fn aliases_resolve_to_the_canonical_command() {
    let home = fixture_home();
    let rc = home.path().join("aliases");
    let rc_arg = rc.display().to_string();
    for args in [
        vec![
            "--cli-rc-file",
            &rc_arg,
            "compatibility",
            "iam",
            "region",
            "ls",
        ],
        vec!["--cli-rc-file", &rc_arg, "compatibility", "iam", "rg", "ls"],
    ] {
        let output = roci(home.path(), &args);
        assert_eq!(output.status.code(), Some(0), "{args:?}");
        let text = stdout(&output);
        assert!(text.contains("command: iam region list\n"), "{text}");
        assert!(text.contains("entered: "), "{text}");
        assert!(text.contains("status: verified\n"), "{text}");
    }
}

#[test]
fn unknown_group_and_extra_words_are_distinct_from_missing() {
    let home = fixture_home();
    let before = snapshot(home.path());
    for (args, detail) in [
        (
            vec!["compatibility", "frobnicate", "thing", "list"],
            "outside the pinned inventory",
        ),
        (
            vec!["compatibility", "iam", "region", "frobnicate"],
            "outside the pinned inventory",
        ),
        (
            vec!["compatibility", "iam", "region"],
            "a command group in the pinned inventory, not a leaf",
        ),
        (
            vec!["compatibility", "iam", "region", "list", "extra"],
            "not an exact leaf command path",
        ),
    ] {
        let output = roci(home.path(), &args);
        assert_eq!(output.status.code(), Some(0), "{args:?}");
        let text = stdout(&output);
        assert!(text.contains("status: unknown\n"), "{text}");
        assert!(text.contains(detail), "{text}");
        assert!(!text.contains("status: missing"), "{text}");
    }
    assert_eq!(snapshot(home.path()), before, "query wrote files");
}

#[test]
fn usage_errors_and_help() {
    let home = fixture_home();
    let before = snapshot(home.path());
    for args in [
        vec!["compatibility"],
        vec!["compatibility", "--json"],
        vec!["compatibility", "iam", "--bogus"],
    ] {
        let output = roci(home.path(), &args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .contains("Usage: roci compatibility <command...>"),
            "{args:?}"
        );
    }
    let help = roci(home.path(), &["compatibility", "--help"]);
    assert_eq!(help.status.code(), Some(0));
    let text = stdout(&help);
    assert!(
        text.contains("Usage: roci compatibility <command...>"),
        "{text}"
    );
    assert!(
        text.contains("unknown (outside the pinned inventory)"),
        "{text}"
    );
    assert!(help.stderr.is_empty());
    assert_eq!(snapshot(home.path()), before, "query wrote files");
}
