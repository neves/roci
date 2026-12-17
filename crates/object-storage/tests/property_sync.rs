//! Property tests for Object Storage sync deletion safety
//! (ticket 93), following the ticket-90 pattern in
//! `crates/cli-engine/tests/property_retry.rs`: fixed seed, every
//! env-movable `Config` field pinned, failure seeds persisted only
//! to a disposable file under the OS temporary directory.
//!
//! Each generated scenario drives the production
//! `SyncDeletionPlan` the way the two sync consumers do — extras
//! collected across listing pages (through the production
//! `ListingCursor`), listing completion recorded only on the
//! terminal page, then `finish` — and compares the outcome with an
//! independent oracle: a separate eligible-deletion set computed
//! from the generated source/destination trees, filters, prefix
//! and injected failures. Planned dry-run deletions and actual
//! mutations are asserted separately, and successful transfers are
//! retained in the harness record to show deletion suppression
//! never assumes they were rolled back. Representative scenarios
//! are replayed through the loopback recorder in
//! `tests/object_bulk_coverage.rs`.

use std::cell::Cell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use proptest::prelude::*;
use proptest::test_runner::{Config, FileFailurePersistence, RngAlgorithm, RngSeed, TestRunner};
use roci_object_storage::transfer::bulk::{
    Filter, ListingCursor, SyncDeletionOutcome, SyncDeletionPlan, SyncExtraKind,
};

/// Fixed seed: every run generates the same cases in the same order.
const SEED: u64 = 93;
const CASES: u32 = 256;
const MAX_SHRINK_ITERS: u32 = 1_024;
const MAX_SHRINK_TIME_MS: u32 = 5_000;

fn regression_file() -> &'static str {
    let path = std::env::temp_dir().join("roci-property-sync.regressions");
    Box::leak(path.to_string_lossy().into_owned().into_boxed_str())
}

fn config() -> Config {
    Config {
        cases: CASES,
        max_local_rejects: 1_024,
        max_global_rejects: 256,
        max_flat_map_regens: 1_024,
        failure_persistence: Some(Box::new(FileFailurePersistence::Direct(regression_file()))),
        source_file: Some(file!()),
        test_name: Some("sync_deletion_matches_the_oracle"),
        max_shrink_time: MAX_SHRINK_TIME_MS,
        max_shrink_iters: MAX_SHRINK_ITERS,
        max_default_size_range: 100,
        verbose: 0,
        rng_algorithm: RngAlgorithm::ChaCha,
        rng_seed: RngSeed::Fixed(SEED),
        ..Config::default()
    }
}

/// Relative source names, including directory markers.
const RELATIVE: &[&str] = &[
    "a.txt",
    "b.bin",
    "secret.txt",
    "keep/c.txt",
    "keep/d.bin",
    "empty/",
    "x.txt",
    "keep/",
];

/// Local destination tree in the post-order the download walk
/// offers entries: children before their directory, symlinks and
/// special files as themselves.
const LOCAL: &[(&str, SyncExtraKind)] = &[
    ("a.txt", SyncExtraKind::File),
    ("b.bin", SyncExtraKind::File),
    ("empty", SyncExtraKind::Directory),
    ("keep/c.txt", SyncExtraKind::File),
    ("keep/d.bin", SyncExtraKind::File),
    ("keep/link", SyncExtraKind::Symlink),
    ("keep", SyncExtraKind::Directory),
    ("link", SyncExtraKind::Symlink),
    ("pipe", SyncExtraKind::Other),
    ("secret.txt", SyncExtraKind::File),
    ("sub/a.txt", SyncExtraKind::File),
    ("sub/b.bin", SyncExtraKind::File),
    ("sub", SyncExtraKind::Directory),
    ("x.txt", SyncExtraKind::File),
];

#[derive(Clone, Debug)]
struct Scenario {
    download: bool,
    delete: bool,
    dry: bool,
    /// 0 = no prefix, 1 = `pre/`, 2 = `pre` (no slash).
    prefix: u8,
    /// 0 = none, 1 = include `*.txt`, 2 = exclude `*.bin`,
    /// 3 = exclude `secret.txt`, 4 = include `keep/*`.
    filter: u8,
    successes: u8,
    failures: u8,
    /// Listed names per page, as indices into the name pool.
    pages: Vec<Vec<u8>>,
    /// 0 = terminal page, 1 = last page request fails,
    /// 2 = last page repeats the first continuation token
    /// (normalized to terminal for a single page).
    ending: u8,
    present_mask: u16,
    local_mask: u16,
}

fn scenario() -> impl Strategy<Value = Scenario> {
    (
        any::<bool>(),
        prop_oneof![3 => Just(true), 1 => Just(false)],
        any::<bool>(),
        0u8..3,
        0u8..5,
        0u8..=2,
        prop_oneof![2 => Just(0u8), 1 => 1u8..=2],
        prop::collection::vec(prop::collection::vec(0u8..16, 0..=4), 1..=3),
        prop_oneof![3 => Just(0u8), 1 => Just(1u8), 1 => Just(2u8)],
        any::<u16>(),
        any::<u16>(),
    )
        .prop_map(
            |(
                download,
                delete,
                dry,
                prefix,
                filter,
                successes,
                failures,
                pages,
                ending,
                present_mask,
                local_mask,
            )| Scenario {
                download,
                delete,
                dry,
                prefix,
                filter,
                successes,
                failures,
                pages,
                ending,
                present_mask,
                local_mask,
            },
        )
}

fn prefix_of(scenario: &Scenario) -> Option<&'static str> {
    match scenario.prefix {
        1 => Some("pre/"),
        2 => Some("pre"),
        _ => None,
    }
}

fn filter_of(scenario: &Scenario) -> Filter {
    let (include, exclude): (&[&str], &[&str]) = match scenario.filter {
        1 => (&["*.txt"], &[]),
        2 => (&[], &["*.bin"]),
        3 => (&[], &["secret.txt"]),
        4 => (&["keep/*"], &[]),
        _ => (&[], &[]),
    };
    Filter::from_patterns(include, exclude).unwrap()
}

/// The oracle's own matcher for the generated patterns, expressed
/// without the glob machinery the production filter uses.
fn oracle_matches(pattern: u8, name: &str) -> bool {
    match pattern {
        1 => name.ends_with(".txt"),
        2 => name.ends_with(".bin"),
        3 => name == "secret.txt",
        4 => name.starts_with("keep/"),
        _ => false,
    }
}

fn oracle_allows(scenario: &Scenario, name: &str) -> bool {
    if scenario.filter == 0 {
        return true;
    }
    let prefix = prefix_of(scenario);
    let mut candidates = vec![name];
    if let Some(prefix) = prefix.filter(|prefix| prefix.contains('/')) {
        let separator = if prefix.ends_with('/') { "" } else { "/" };
        if let Some(alternate) = name
            .strip_prefix(prefix)
            .and_then(|rest| rest.strip_prefix(separator))
        {
            candidates.push(alternate);
        }
    }
    let matched = candidates
        .iter()
        .any(|candidate| oracle_matches(scenario.filter, candidate));
    if scenario.filter == 1 || scenario.filter == 4 {
        matched
    } else {
        !matched
    }
}

fn oracle_local_allows(scenario: &Scenario, relative: &str, directory: bool) -> bool {
    if scenario.filter == 0 {
        return true;
    }
    let marker = format!("{relative}/");
    let mut candidates = vec![relative.to_owned()];
    if directory {
        candidates.push(marker.clone());
    }
    if let Some(prefix) = prefix_of(scenario).filter(|prefix| prefix.contains('/')) {
        candidates.push(format!("{prefix}{relative}"));
        if directory {
            candidates.push(format!("{prefix}{marker}"));
        }
    }
    let matched = candidates
        .iter()
        .any(|candidate| oracle_matches(scenario.filter, candidate));
    if scenario.filter == 1 || scenario.filter == 4 {
        matched
    } else {
        !matched
    }
}

/// Listed-name pool: prefixed source names plus names outside the
/// prefix and the dot/empty names a listing can contain.
fn name_pool(scenario: &Scenario) -> Vec<String> {
    let prefix = prefix_of(scenario).unwrap_or_default();
    let mut pool: Vec<String> = RELATIVE
        .iter()
        .map(|relative| format!("{prefix}{relative}"))
        .collect();
    pool.extend(
        [
            "outside.txt",
            "pre/other.txt",
            "preother.txt",
            "",
            ".",
            "..",
        ]
        .iter()
        .map(|name| name.to_string()),
    );
    pool
}

#[derive(Debug, PartialEq)]
enum Outcome {
    Suppressed,
    Planned(Vec<String>),
    Applied(Vec<String>),
}

struct Report {
    outcome: Outcome,
    expected: Outcome,
    eligible: Vec<String>,
    listing_complete: bool,
    effective_failures: usize,
    transferred: usize,
    may_collect: bool,
    filtered_survivor: bool,
    outside_survivor: bool,
    symlink_survivor: bool,
    present_survivor: bool,
    duplicate_extra: bool,
}

/// Pages actually served before the ending takes effect, with the
/// names on each. A failing last page serves nothing; a repeating
/// last page serves its names and then fails to advance.
fn served_pages(scenario: &Scenario) -> (Vec<Vec<String>>, bool) {
    let pool = name_pool(scenario);
    let names = |page: &[u8]| {
        page.iter()
            .map(|index| pool[*index as usize % pool.len()].clone())
            .collect::<Vec<_>>()
    };
    match scenario.ending {
        1 => (
            scenario.pages[..scenario.pages.len() - 1]
                .iter()
                .map(|page| names(page))
                .collect(),
            false,
        ),
        2 if scenario.pages.len() > 1 => (
            scenario.pages.iter().map(|page| names(page)).collect(),
            false,
        ),
        _ => (
            scenario.pages.iter().map(|page| names(page)).collect(),
            true,
        ),
    }
}

fn run(scenario: &Scenario) -> Report {
    let prefix = prefix_of(scenario);
    let filter = filter_of(scenario);
    let (pages, listing_complete) = served_pages(scenario);
    let listed: Vec<String> = pages.iter().flatten().cloned().collect();

    // Selected source entries (upload) and protected destinations
    // (download), each derived independently of the planner.
    let present: HashSet<String> = RELATIVE
        .iter()
        .enumerate()
        .filter(|(index, _)| scenario.present_mask & (1 << index) != 0)
        .map(|(_, relative)| format!("{}{relative}", prefix.unwrap_or_default()))
        .filter(|name| oracle_allows(scenario, name))
        .collect();
    let mut destinations: Vec<String> = Vec::new();
    let mut listing_failures = 0usize;
    if scenario.download {
        for name in &listed {
            let Some(relative) = name.strip_prefix(prefix.unwrap_or_default()) else {
                continue;
            };
            let relative = relative.strip_prefix('/').unwrap_or(relative);
            if relative.is_empty() || !oracle_allows(scenario, name) {
                continue;
            }
            let destination = relative.trim_end_matches('/');
            if destination.is_empty()
                || destination
                    .split('/')
                    .any(|part| part.is_empty() || part == "." || part == "..")
            {
                // An unrepresentable destination is a transfer failure.
                listing_failures += 1;
            } else if destinations.iter().any(|seen| seen == destination) {
                // Two objects mapping to one local path also fail.
                listing_failures += 1;
            } else {
                destinations.push(destination.to_owned());
            }
        }
    }
    let effective_failures = scenario.failures as usize + listing_failures;

    // The independent eligible-deletion oracle.
    let mut eligible: Vec<String> = Vec::new();
    let mut filtered_survivor = false;
    let mut symlink_survivor = false;
    if scenario.download {
        let protected: HashSet<String> = destinations
            .iter()
            .flat_map(|destination| {
                let mut ancestors = vec![destination.clone(), String::new()];
                let mut rest = destination.as_str();
                while let Some((parent, _)) = rest.rsplit_once('/') {
                    ancestors.push(parent.to_owned());
                    rest = parent;
                }
                ancestors
            })
            .collect();
        let present_local: Vec<(&str, SyncExtraKind)> = LOCAL
            .iter()
            .enumerate()
            .filter(|(index, (path, _))| {
                scenario.local_mask & (1 << index) != 0
                    && LOCAL.iter().enumerate().all(|(other, (ancestor, kind))| {
                        // A node exists only under a present directory.
                        *kind != SyncExtraKind::Directory
                            || !path.starts_with(&format!("{ancestor}/"))
                            || scenario.local_mask & (1 << other) != 0
                    })
            })
            .map(|(_, node)| *node)
            .collect();
        fn oracle_eligible(
            scenario: &Scenario,
            present_local: &[(&str, SyncExtraKind)],
            protected: &HashSet<String>,
            path: &str,
            kind: SyncExtraKind,
        ) -> bool {
            let directory = kind == SyncExtraKind::Directory;
            matches!(kind, SyncExtraKind::File | SyncExtraKind::Directory)
                && !protected.contains(path)
                && oracle_local_allows(scenario, path, directory)
                && (!directory
                    || present_local.iter().all(|(child, child_kind)| {
                        child.rsplit_once('/').map(|(parent, _)| parent) != Some(path)
                            || oracle_eligible(
                                scenario,
                                present_local,
                                protected,
                                child,
                                *child_kind,
                            )
                    }))
        }
        for (path, kind) in &present_local {
            if *kind == SyncExtraKind::Symlink {
                symlink_survivor = true;
            }
            if scenario.filter != 0
                && !oracle_local_allows(scenario, path, *kind == SyncExtraKind::Directory)
            {
                filtered_survivor = true;
            }
            if oracle_eligible(scenario, &present_local, &protected, path, *kind) {
                eligible.push(if *kind == SyncExtraKind::Directory {
                    format!("{path}/")
                } else {
                    path.to_string()
                });
            }
        }
    } else {
        for name in &listed {
            if scenario.filter != 0 && !oracle_allows(scenario, name) {
                filtered_survivor = true;
            }
            if name.starts_with(prefix.unwrap_or_default())
                && !matches!(name.as_str(), "" | "." | "..")
                && oracle_allows(scenario, name)
                && !present.contains(name)
                && !eligible.contains(name)
            {
                eligible.push(name.clone());
            }
        }
    }

    // Drive the production planner and cursor as the consumers do.
    // Extras are considered even when a prerequisite already failed,
    // to prove `finish` itself suppresses them; `may_collect` is
    // asserted separately and the loopback cases prove consumers
    // do not even list in that state.
    let mut cursor = ListingCursor::new();
    // Successful copies land before any late failure and stay.
    let transferred = scenario.successes as usize;
    let (outcome, may_collect) = if scenario.download {
        let mut plan = SyncDeletionPlan::new(scenario.delete, scenario.dry, effective_failures);
        let may_collect = plan.may_collect_extras();
        for index in 0..scenario.pages.len() {
            if scenario.ending == 1 && index + 1 == scenario.pages.len() {
                // The last page request is refused; the plan never
                // records a complete listing.
                break;
            }
            let next = if index + 1 < scenario.pages.len() {
                Some(format!("tok-{}", index + 1))
            } else if scenario.ending == 2 && scenario.pages.len() > 1 {
                Some("tok-1".to_owned())
            } else {
                None
            };
            match cursor.advance(next) {
                Ok(true) => {}
                Ok(false) => plan.complete_listing(),
                Err(_) => {}
            }
        }
        let protected: HashSet<PathBuf> = destinations
            .iter()
            .flat_map(|destination| {
                Path::new(destination)
                    .ancestors()
                    .map(Path::to_path_buf)
                    .collect::<Vec<_>>()
            })
            .collect();
        for (index, (path, kind)) in LOCAL.iter().enumerate() {
            let ancestors_present = LOCAL.iter().enumerate().all(|(other, (ancestor, kind))| {
                *kind != SyncExtraKind::Directory
                    || !path.starts_with(&format!("{ancestor}/"))
                    || scenario.local_mask & (1 << other) != 0
            });
            if scenario.local_mask & (1 << index) == 0 || !ancestors_present {
                continue;
            }
            plan.consider_local_extra(
                Path::new(path),
                *kind,
                &filter,
                prefix,
                &protected,
                (PathBuf::from(path), *kind == SyncExtraKind::Directory),
            )
            .unwrap();
        }
        let outcome = match plan.finish() {
            SyncDeletionOutcome::Suppressed => Outcome::Suppressed,
            SyncDeletionOutcome::Planned(items) => Outcome::Planned(display_items(&items)),
            SyncDeletionOutcome::Applied(items) => Outcome::Applied(display_items(&items)),
        };
        (outcome, may_collect)
    } else {
        let mut plan = SyncDeletionPlan::new(scenario.delete, scenario.dry, effective_failures);
        let may_collect = plan.may_collect_extras();
        for (index, page) in pages.iter().enumerate() {
            for name in page {
                plan.consider_remote_extra(name, prefix, &filter, &present);
            }
            let next = if index + 1 < scenario.pages.len() {
                Some(format!("tok-{}", index + 1))
            } else if scenario.ending == 2 && scenario.pages.len() > 1 {
                Some("tok-1".to_owned())
            } else {
                None
            };
            match cursor.advance(next) {
                Ok(true) => {}
                Ok(false) => plan.complete_listing(),
                Err(_) => {}
            }
        }
        let outcome = match plan.finish() {
            SyncDeletionOutcome::Suppressed => Outcome::Suppressed,
            SyncDeletionOutcome::Planned(names) => Outcome::Planned(names),
            SyncDeletionOutcome::Applied(names) => Outcome::Applied(names),
        };
        (outcome, may_collect)
    };

    let expected = if !scenario.delete || effective_failures > 0 || !listing_complete {
        Outcome::Suppressed
    } else if scenario.dry {
        Outcome::Planned(eligible.clone())
    } else {
        Outcome::Applied(eligible.clone())
    };
    let duplicate_extra = eligible
        .iter()
        .any(|name| listed.iter().filter(|listed| *listed == name).count() > 1);
    Report {
        outcome,
        expected,
        eligible,
        listing_complete,
        effective_failures,
        transferred,
        may_collect,
        filtered_survivor,
        outside_survivor: prefix
            .is_some_and(|prefix| listed.iter().any(|name| !name.starts_with(prefix))),
        symlink_survivor,
        present_survivor: listed.iter().any(|name| present.contains(name)),
        duplicate_extra,
    }
}

fn display_items(items: &[(PathBuf, bool)]) -> Vec<String> {
    items
        .iter()
        .map(|(path, directory)| {
            let mut display = path.to_string_lossy().replace('\\', "/");
            if *directory {
                display.push('/');
            }
            display
        })
        .collect()
}

#[test]
fn sync_deletion_matches_the_oracle() {
    let total = Cell::new(0u32);
    let upload = Cell::new(0u32);
    let download = Cell::new(0u32);
    let delete_off = Cell::new(0u32);
    let dry_planned = Cell::new(0u32);
    let applied = Cell::new(0u32);
    let suppressed_failure = Cell::new(0u32);
    let suppressed_listing = Cell::new(0u32);
    let mixed = Cell::new(0u32);
    let filtered = Cell::new(0u32);
    let outside = Cell::new(0u32);
    let symlink = Cell::new(0u32);
    let present = Cell::new(0u32);
    let duplicate = Cell::new(0u32);
    let bump = |cell: &Cell<u32>| cell.set(cell.get() + 1);
    let mut runner = TestRunner::new(config());
    runner
        .run(&scenario(), |scenario| {
            total.set(total.get() + 1);
            let report = run(&scenario);
            prop_assert_eq!(
                &report.outcome,
                &report.expected,
                "scenario={:?} eligible={:?}",
                scenario,
                report.eligible
            );
            // Planned and actual deletions stay separate: only an
            // applied outcome mutates, and a dry run never does.
            let mutations: &[String] = match &report.outcome {
                Outcome::Applied(names) => names,
                _ => &[],
            };
            if scenario.dry || !scenario.delete {
                prop_assert!(mutations.is_empty(), "scenario={:?}", scenario);
            }
            if report.effective_failures > 0 || !report.listing_complete {
                prop_assert!(mutations.is_empty(), "scenario={:?}", scenario);
            }
            // Suppression never rolls back successful copies.
            prop_assert_eq!(report.transferred, scenario.successes as usize);
            prop_assert_eq!(
                report.may_collect,
                scenario.delete && report.effective_failures == 0,
                "scenario={:?}",
                scenario
            );
            if scenario.download {
                bump(&download);
            } else {
                bump(&upload);
            }
            if !scenario.delete {
                bump(&delete_off);
            }
            match &report.outcome {
                Outcome::Planned(names) if !names.is_empty() => bump(&dry_planned),
                Outcome::Applied(names) if !names.is_empty() => bump(&applied),
                _ => {}
            }
            if scenario.delete && report.effective_failures > 0 {
                bump(&suppressed_failure);
            }
            if scenario.delete && !report.listing_complete {
                bump(&suppressed_listing);
            }
            if scenario.successes > 0 && report.effective_failures > 0 {
                bump(&mixed);
            }
            if report.filtered_survivor
                && matches!(report.outcome, Outcome::Planned(_) | Outcome::Applied(_))
            {
                bump(&filtered);
            }
            if report.outside_survivor
                && matches!(report.outcome, Outcome::Planned(_) | Outcome::Applied(_))
            {
                bump(&outside);
            }
            if report.symlink_survivor
                && matches!(report.outcome, Outcome::Planned(_) | Outcome::Applied(_))
            {
                bump(&symlink);
            }
            if report.present_survivor
                && matches!(report.outcome, Outcome::Planned(_) | Outcome::Applied(_))
            {
                bump(&present);
            }
            if report.duplicate_extra {
                bump(&duplicate);
            }
            Ok(())
        })
        .expect("sync safety property holds for the fixed-seed corpus");
    eprintln!(
        "property-sync seed={SEED} cases={CASES} total={} upload={} download={} \
         delete_off={} dry_planned={} applied={} suppressed_failure={} \
         suppressed_listing={} mixed={} filtered={} outside={} symlink={} \
         present={} duplicate={}",
        total.get(),
        upload.get(),
        download.get(),
        delete_off.get(),
        dry_planned.get(),
        applied.get(),
        suppressed_failure.get(),
        suppressed_listing.get(),
        mixed.get(),
        filtered.get(),
        outside.get(),
        symlink.get(),
        present.get(),
        duplicate.get()
    );
    assert!(total.get() >= CASES);
    for (count, label) in [
        (upload.get(), "upload direction"),
        (download.get(), "download direction"),
        (delete_off.get(), "deletion disabled"),
        (dry_planned.get(), "dry-run planned deletions"),
        (applied.get(), "applied deletions"),
        (suppressed_failure.get(), "failed transfers suppress"),
        (suppressed_listing.get(), "incomplete listings suppress"),
        (mixed.get(), "mixed successful and failed transfers"),
        (filtered.get(), "filtered paths survive"),
        (outside.get(), "outside-prefix paths survive"),
        (symlink.get(), "local symlinks survive"),
        (present.get(), "selected source entries survive"),
        (duplicate.get(), "duplicate extras collected once"),
    ] {
        assert!(count > 0, "{label} covered");
    }
}

/// Promoted stable examples: minimized shapes kept independent of
/// generation, seed, and shrinking.
#[test]
fn sync_deletion_examples_are_stable() {
    // A failed transfer suppresses deletion of an otherwise
    // eligible extra; the same plan without the failure applies,
    // and as a dry run only plans.
    for (delete, dry, failures, complete, expected) in [
        (true, false, 1, true, Outcome::Suppressed),
        (true, false, 0, false, Outcome::Suppressed),
        (false, false, 0, true, Outcome::Suppressed),
        (
            true,
            true,
            0,
            true,
            Outcome::Planned(vec!["extra.txt".to_owned()]),
        ),
        (
            true,
            false,
            0,
            true,
            Outcome::Applied(vec!["extra.txt".to_owned()]),
        ),
    ] {
        let filter = Filter::from_patterns(&[], &[]).unwrap();
        let mut plan = SyncDeletionPlan::new(delete, dry, failures);
        assert_eq!(plan.may_collect_extras(), delete && failures == 0);
        assert!(plan.consider_remote_extra("extra.txt", None, &filter, &HashSet::new()));
        if complete {
            plan.complete_listing();
        }
        let outcome = match plan.finish() {
            SyncDeletionOutcome::Suppressed => Outcome::Suppressed,
            SyncDeletionOutcome::Planned(names) => Outcome::Planned(names),
            SyncDeletionOutcome::Applied(names) => Outcome::Applied(names),
        };
        assert_eq!(outcome, expected);
    }

    // Upload eligibility is exact: prefix, filter, selected source
    // entries, dot names and duplicates all survive.
    let filter = Filter::from_patterns(&["*.txt"], &[]).unwrap();
    let present = HashSet::from(["pre/a.txt".to_owned()]);
    let mut plan = SyncDeletionPlan::new(true, false, 0);
    for name in [
        "pre/a.txt",
        "pre/extra.txt",
        "pre/extra.bin",
        "outside.txt",
        "",
        ".",
        "pre/extra.txt",
    ] {
        plan.consider_remote_extra(name, Some("pre/"), &filter, &present);
    }
    plan.complete_listing();
    assert_eq!(
        plan.finish(),
        SyncDeletionOutcome::Applied(vec!["pre/extra.txt".to_owned()])
    );

    // Download eligibility is exact: a protected destination, a
    // filtered file and a symlink survive and block their
    // directory, while an emptied directory is removed after its
    // planned contents.
    let filter = Filter::from_patterns(&[], &["*.bin"]).unwrap();
    let protected: HashSet<PathBuf> = ["keep/c.txt", "keep", ""]
        .iter()
        .map(PathBuf::from)
        .collect();
    let mut plan = SyncDeletionPlan::new(true, false, 0);
    for (path, kind) in [
        ("a.txt", SyncExtraKind::File),
        ("b.bin", SyncExtraKind::File),
        ("keep/c.txt", SyncExtraKind::File),
        ("keep/link", SyncExtraKind::Symlink),
        ("keep", SyncExtraKind::Directory),
        ("sub/a.txt", SyncExtraKind::File),
        ("sub", SyncExtraKind::Directory),
        ("link", SyncExtraKind::Symlink),
        ("pipe", SyncExtraKind::Other),
    ] {
        plan.consider_local_extra(
            Path::new(path),
            kind,
            &filter,
            Some("pre/"),
            &protected,
            (PathBuf::from(path), kind == SyncExtraKind::Directory),
        )
        .unwrap();
    }
    plan.complete_listing();
    match plan.finish() {
        SyncDeletionOutcome::Applied(items) => {
            assert_eq!(display_items(&items), ["a.txt", "sub/a.txt", "sub/"]);
        }
        other => panic!("expected applied deletions, got {other:?}"),
    }

    // Include and exclude together are rejected, as on the CLI.
    let error = match Filter::from_patterns(&["*.txt"], &["*.bin"]) {
        Ok(_) => panic!("include and exclude together must fail"),
        Err(error) => error,
    };
    assert!(error.to_string().contains("cannot both be provided"));
}
