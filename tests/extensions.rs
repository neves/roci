//! Ticket 80: Roci extension compatibility qualification.
//!
//! Inventories the local extensions, proves none shadows a pinned
//! upstream route or changes the pinned inventory counts, and runs
//! each extension's success/failure/help cases through the packaged
//! executable with an empty temporary home (offline suite).

use std::{
    collections::HashSet,
    fs,
    path::Path,
    process::{Command, Output},
};
use tempfile::TempDir;

/// Local extensions: name, usage line. No aliases exist; each name
/// is the only spelling, verified by the unknown-command case below.
const EXTENSIONS: [(&str, &str); 5] = [
    ("update", "Usage: roci update [--check]"),
    ("doctor", "Usage: roci doctor"),
    ("completion", "Usage: roci completion <shell>"),
    ("compatibility", "Usage: roci compatibility <command...>"),
    ("search-commands", "Usage: roci search-commands <query...>"),
];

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

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

#[test]
fn extensions_do_not_shadow_pinned_routes_or_change_counts() {
    let inventory = include_str!("../data/commands.txt");
    let leaves: Vec<&str> = inventory.lines().collect();
    assert_eq!(leaves.len(), 9_397, "pinned leaf count changed");
    let first_words: HashSet<&str> = leaves
        .iter()
        .map(|leaf| leaf.split(' ').next().unwrap())
        .collect();
    for (name, _) in EXTENSIONS {
        assert!(
            !first_words.contains(name),
            "extension {name} shadows a pinned upstream service"
        );
        assert!(!leaves.contains(&name), "extension {name} is a pinned leaf");
    }
    // The upstream `search` service is why search is search-commands.
    assert!(first_words.contains("search"));

    // Accepted baseline snapshot still describes the same inventory.
    let snapshot = include_str!("../data/compatibility-snapshot.txt");
    let header = |key: &str| -> usize {
        snapshot
            .lines()
            .find_map(|line| line.strip_prefix(key))
            .unwrap()
            .trim()
            .parse()
            .unwrap()
    };
    assert_eq!(header("pinned-leaves:"), 9_397);
    let classified = header("verified:")
        + header("partial:")
        + header("error-only:")
        + header("untested:")
        + header("missing:");
    assert_eq!(classified, 9_397);
    let codes: String = snapshot
        .lines()
        .skip_while(|line| *line != "classifications:")
        .skip(1)
        .collect();
    assert_eq!(codes.len(), 9_397);
}

#[test]
fn extension_help_and_usage_errors_are_consistent() {
    let home = TempDir::new().unwrap();
    for (name, usage) in EXTENSIONS {
        for args in [vec![name, "--help"], vec!["--help", name]] {
            // `update` is dispatched before global-option scanning,
            // so only `roci update --help` is its help form; the
            // global-first form keeps upstream unknown-command
            // behavior (asserted in the collision test).
            if name == "update" && args[0] == "--help" {
                continue;
            }
            let output = roci(home.path(), &args);
            assert_eq!(output.status.code(), Some(0), "{args:?}");
            assert!(stdout(&output).contains(usage), "{args:?}");
            assert!(output.stderr.is_empty(), "{args:?}");
        }
        let output = roci(home.path(), &[name, "--bogus-flag"]);
        assert_eq!(output.status.code(), Some(2), "{name}");
        assert!(output.stdout.is_empty(), "{name}");
        assert!(stderr(&output).contains(usage), "{name}");
    }
    // No aliases: a near-miss spelling is an upstream unknown
    // command, not an extension.
    let output = roci(home.path(), &["docter"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("No such command 'docter'"));
}

#[test]
fn extension_success_and_failure_cases_with_temporary_home() {
    let home = TempDir::new().unwrap();

    // Doctor: empty home is an error finding (1), JSON structured.
    let output = roci(home.path(), &["doctor", "--json"]);
    assert_eq!(output.status.code(), Some(1));
    let document: serde_json::Value = serde_json::from_str(&stdout(&output)).unwrap();
    assert_eq!(document["status"], "error");
    assert!(document["findings"].is_array());

    // Completion: script on stdout, unsupported shell is usage (2).
    let output = roci(home.path(), &["completion", "bash"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(stdout(&output).contains("_oci_completion"));
    let output = roci(home.path(), &["completion", "zsh"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());

    // Compatibility: recorded status for a pinned leaf.
    let output = roci(home.path(), &["compatibility", "iam", "region", "list"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(stdout(&output).contains("status: verified"));

    // Search: exact path first, no match is 1, empty query is 2.
    let output = roci(home.path(), &["search-commands", "iam", "region", "list"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(stdout(&output).contains("iam region list"));
    let output = roci(home.path(), &["search-commands", "frobnicate-zzz"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let output = roci(home.path(), &["search-commands"]);
    assert_eq!(output.status.code(), Some(2));

    // Nothing was written into the temporary home.
    assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);
}

#[test]
fn global_flags_and_upstream_collisions_keep_established_behavior() {
    let home = TempDir::new().unwrap();

    // Global options before/after an extension word (doctor is the
    // extension that consumes profile/region).
    for args in [
        vec!["--profile", "DEFAULT", "doctor"],
        vec!["doctor", "--profile", "DEFAULT"],
        vec!["--region", "us-ashburn-1", "doctor", "--json"],
    ] {
        let output = roci(home.path(), &args);
        assert_eq!(output.status.code(), Some(1), "{args:?}");
    }

    // Upstream routes are unchanged: group help on stderr exit 2,
    // leaf help on stdout exit 0, root help is the pinned OCI help.
    let output = roci(home.path(), &["search", "--help"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("Usage: oci search"));
    let output = roci(home.path(), &["iam", "region", "list", "--help"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(stdout(&output).contains("Usage: oci iam region list"));
    let output = roci(home.path(), &["--help"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(stdout(&output).contains("Usage: oci [OPTIONS]"));

    // `update` only dispatches as the first argument; after a
    // global flag it is an upstream unknown command.
    let output = roci(home.path(), &["--profile", "DEFAULT", "update", "--help"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("No such command 'update'"));
}

#[cfg(unix)]
#[test]
fn update_check_only_works_through_the_packaged_executable() {
    use std::os::unix::fs::PermissionsExt;

    let home = TempDir::new().unwrap();
    let bin = home.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let gh = bin.join("gh");
    fs::write(&gh, include_bytes!("fixtures/update-gh.sh")).unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
    let search = std::env::join_paths(
        std::iter::once(bin).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let version = env!("CARGO_PKG_VERSION");
    let (prefix, patch) = version.rsplit_once('.').unwrap();
    let newer = format!("{prefix}.{}", patch.parse::<u32>().unwrap() + 1);

    let output = Command::new(env!("CARGO_BIN_EXE_roci"))
        .env("HOME", home.path())
        .env("PATH", search)
        .env("UPDATE_FIXTURE", home.path())
        .env("UPDATE_INSTALLED", env!("CARGO_BIN_EXE_roci"))
        .env("UPDATE_MODE", "ok")
        .env("UPDATE_CURRENT", version)
        .env("UPDATE_NEW", &newer)
        .args(["update", "--check"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(stdout(&output).contains("is available"));
}
