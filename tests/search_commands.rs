//! `roci search-commands <query...>` (ticket 78): offline search
//! over embedded pinned command paths and help descriptions.
//! Fixtures use empty temporary homes (no credentials); the suite
//! runs under the offline wrapper, so any external request would
//! fail instead of succeeding silently.

use std::{
    collections::{BTreeMap, HashSet},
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

/// Result paths from the rendered list (two-space indent, path
/// before the description separator).
fn result_paths(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| line.strip_prefix("  "))
        .map(|line| line.split(" — ").next().unwrap().trim().to_owned())
        .collect()
}

#[test]
fn exact_partial_mixed_case_and_description_searches() {
    let home = TempDir::new().unwrap();
    let before = snapshot(home.path());

    // Exact path ranks first.
    let exact = roci(home.path(), &["search-commands", "iam", "region", "list"]);
    assert_eq!(exact.status.code(), Some(0));
    assert!(exact.stderr.is_empty());
    let text = stdout(&exact);
    assert_eq!(result_paths(&text)[0], "iam region list", "{text}");
    assert!(text.contains("Lists all the regions"), "{text}");

    // Mixed case and a single quoted argument agree.
    let mixed = roci(home.path(), &["search-commands", "IAM Region LIST"]);
    assert_eq!(mixed.status.code(), Some(0));
    assert_eq!(result_paths(&stdout(&mixed)), result_paths(&text));

    // Partial prefix: group leaves in canonical order.
    let partial = roci(home.path(), &["search-commands", "iam", "region"]);
    assert_eq!(partial.status.code(), Some(0));
    let paths = result_paths(&stdout(&partial));
    assert_eq!(paths[0], "iam region list");
    assert!(paths.contains(&"iam region list".to_owned()));

    // Description terms find commands whose path lacks them.
    let described = roci(
        home.path(),
        &["search-commands", "regions", "offered", "oracle"],
    );
    assert_eq!(described.status.code(), Some(0), "{described:?}");
    assert!(result_paths(&stdout(&described)).contains(&"iam region list".to_owned()));

    // Substring path terms (not word prefixes) still match.
    let substring = roci(home.path(), &["search-commands", "egion", "ist"]);
    assert_eq!(substring.status.code(), Some(0), "{substring:?}");
    assert!(result_paths(&stdout(&substring)).contains(&"iam region list".to_owned()));

    // Terms split across path and description match too.
    let split = roci(home.path(), &["search-commands", "bucket", "namespace"]);
    assert_eq!(split.status.code(), Some(0), "{split:?}");
    assert!(result_paths(&stdout(&split)).contains(&"os bucket create".to_owned()));

    // No credentials were present and nothing was written: no
    // persistent index.
    assert_eq!(snapshot(home.path()), before);
}

#[test]
fn ambiguous_results_are_bounded_stable_and_real() {
    let home = TempDir::new().unwrap();
    let first = roci(home.path(), &["search-commands", "list"]);
    let second = roci(home.path(), &["search-commands", "list"]);
    assert_eq!(first.status.code(), Some(0));
    assert_eq!(first.stdout, second.stdout, "ordering not stable");
    let text = stdout(&first);
    let paths = result_paths(&text);
    assert_eq!(paths.len(), 20, "{text}");
    assert!(text.contains("Showing first 20 of"), "{text}");
    // Every listed path exists in the pinned inventory.
    let inventory: HashSet<&str> = include_str!("../data/commands.txt").lines().collect();
    for path in &paths {
        assert!(inventory.contains(path.as_str()), "{path}");
    }
    // Canonical-path tie break within the path-term rank: the
    // shown paths are sorted.
    let mut sorted = paths.clone();
    sorted.sort();
    assert_eq!(paths, sorted);
}

#[test]
fn no_match_empty_and_usage_behavior() {
    let home = TempDir::new().unwrap();
    let none = roci(home.path(), &["search-commands", "frobnicate-zzz"]);
    assert_eq!(none.status.code(), Some(1));
    assert!(none.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&none.stderr).contains("no commands match 'frobnicate-zzz'"),
        "{none:?}"
    );
    for args in [
        vec!["search-commands"],
        vec!["search-commands", ""],
        vec!["search-commands", "--bogus"],
    ] {
        let output = roci(home.path(), &args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .contains("Usage: roci search-commands <query...>"),
            "{args:?}"
        );
    }
    for args in [
        vec!["search-commands", "--help"],
        vec!["--help", "search-commands"],
    ] {
        let output = roci(home.path(), &args);
        assert_eq!(output.status.code(), Some(0), "{args:?}");
        assert!(
            stdout(&output).contains("Usage: roci search-commands <query...>"),
            "{args:?}"
        );
    }
    // The pinned upstream `search` service is not shadowed: its
    // group help still resolves as an upstream command.
    let upstream = roci(home.path(), &["search", "--help"]);
    // Established upstream group-help behavior: stderr, exit 2.
    assert_eq!(upstream.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&upstream.stderr).contains("Usage: oci search"),
        "{upstream:?}"
    );
}
