use super::{
    replay::{check, check_with, Case},
    support,
};

#[derive(serde::Deserialize, Copy, Clone)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Engine,
    Leaf,
    #[serde(rename = "error-only")]
    ErrorOnly,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    key: String,
    kind: Kind,
    cases: Option<String>,
}

fn case_directory() -> &'static std::path::Path {
    std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cases"))
}

fn manifest() -> Vec<Entry> {
    serde_json::from_str(include_str!("../cases/manifest.json")).unwrap()
}

fn case_suite(file: &str) -> Vec<Case> {
    let text = std::fs::read(case_directory().join(file)).unwrap();
    serde_json::from_slice(&text).unwrap()
}

fn generated_records() -> impl Iterator<Item = (&'static str, &'static str)> {
    include_str!("../generated.tsv")
        .lines()
        .map(|line| line.split_once('\t').unwrap())
}

pub(super) fn generated_case(name: &str) -> Case {
    let (_, record) = generated_records().find(|(key, _)| *key == name).unwrap();
    serde_json::from_str(record).unwrap()
}

pub(super) fn error_only_routes() -> impl Iterator<Item = &'static str> {
    include_str!("../../data/error-only.tsv")
        .lines()
        .map(|line| line.split_once('\t').unwrap().0)
}

pub(super) fn replay_command() {
    let key = std::env::var("ROCI_PARITY_COMMAND")
        .expect("set ROCI_PARITY_COMMAND to an exact command path or manifest key");
    let cases = manifest()
        .into_iter()
        .find(|entry| entry.key == key)
        .and_then(|entry| entry.cases)
        .map(|file| case_suite(&file))
        .or_else(|| {
            generated_records()
                .find(|(name, _)| *name == key)
                .map(|(_, record)| vec![serde_json::from_str(record).unwrap()])
        })
        .unwrap_or_default();
    assert!(!cases.is_empty(), "no recorded parity cases for {key:?}");
    for case in &cases {
        check(case).unwrap_or_else(|err| panic!("{err}"));
        println!("PASS {}", case.id);
    }
}

#[derive(PartialEq)]
enum Outcome {
    Full,
    RequestOnly,
    Failed,
}

#[derive(Default, Debug)]
struct Report {
    engines: Vec<String>,
    verified: Vec<String>,
    request_only: Vec<String>,
    error_only: Vec<String>,
    untested: Vec<String>,
    remaining: usize,
}

impl Report {
    fn missing_required<'a>(
        &self,
        generated: impl IntoIterator<Item = &'a str>,
        engines: impl IntoIterator<Item = &'a str>,
    ) -> Vec<&'a str> {
        let verified: std::collections::BTreeSet<_> =
            self.verified.iter().map(String::as_str).collect();
        generated
            .into_iter()
            .filter(|name| !verified.contains(name))
            .chain(
                engines
                    .into_iter()
                    .filter(|name| !self.engines.iter().any(|key| key == name)),
            )
            .collect()
    }
    fn record(&mut self, key: &str, kind: Kind, outcomes: &[Outcome]) {
        let failures = outcomes.iter().filter(|o| **o == Outcome::Failed).count();
        self.remaining += failures;
        if failures > 0 {
            return;
        }
        let bucket = if outcomes.is_empty() {
            &mut self.untested
        } else if !outcomes.contains(&Outcome::Full) {
            &mut self.request_only
        } else {
            match kind {
                Kind::Engine => &mut self.engines,
                Kind::Leaf => &mut self.verified,
                Kind::ErrorOnly => &mut self.error_only,
            }
        };
        bucket.push(key.into());
    }
}

pub(super) fn status() {
    use std::{collections::BTreeSet, fs};
    let dir = case_directory();
    let mut files: BTreeSet<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            p.extension().is_some_and(|s| s == "json") && p.file_name().unwrap() != "manifest.json"
        })
        .collect();
    let mut keys = BTreeSet::new();
    let mut ids = BTreeSet::new();
    let mut suites = Vec::new();
    for entry in manifest() {
        assert!(
            keys.insert(entry.key.clone()),
            "duplicate key {}",
            entry.key
        );
        let cases = if let Some(file) = entry.cases {
            let path = dir.join(&file);
            assert!(files.remove(&path), "missing or duplicate suite {file}");
            let cases = case_suite(&file);
            assert!(!cases.is_empty(), "empty suite {file}");
            for case in &cases {
                assert!(ids.insert(case.id.clone()), "duplicate case {}", case.id);
                if matches!(entry.kind, Kind::ErrorOnly) {
                    assert!(case.exit_code != 0 && case.request.is_none() && !case.request_only);
                }
            }
            cases
        } else {
            Vec::new()
        };
        suites.push((entry.key, entry.kind, cases));
    }
    let mut generated = Vec::new();
    for (name, record) in generated_records() {
        let case: Case = serde_json::from_str(record).unwrap();
        assert!(
            keys.insert(name.into()) && ids.insert(case.id.clone()),
            "duplicate {name}"
        );

        assert!(case.request.is_some() && !case.request_only);
        assert!(case.argv.join(" ").starts_with(name));
        generated.push((name, case));
    }
    assert!(files.is_empty(), "unregistered suites {files:?}");
    assert!(!ids.is_empty(), "no cases registered");
    let mut report = Report::default();
    std::thread::scope(|scope| {
        let workers = std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(4);
        let chunks = generated.chunks(generated.len().div_ceil(workers).max(1));
        let handles: Vec<_> = chunks
            .map(|chunk| {
                scope.spawn(|| {
                    // tiny_http starts a connection pool for each server and its
                    // worker threads can linger after the server is dropped.
                    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
                    chunk
                        .iter()
                        .map(|(name, case)| {
                            let result = check_with(case, |command, exchange| {
                                support::run_with_server(&server, command, exchange)
                            });
                            (*name, result)
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        for (key, kind, cases) in suites {
            let outcomes = cases
                .iter()
                .map(|case| match check(case) {
                    Ok(()) => {
                        println!("PASS {}", case.id);
                        if case.request_only {
                            Outcome::RequestOnly
                        } else {
                            Outcome::Full
                        }
                    }
                    Err(err) => {
                        eprintln!("FAIL {err}");
                        Outcome::Failed
                    }
                })
                .collect::<Vec<_>>();
            report.record(&key, kind, &outcomes);
        }
        for handle in handles {
            for (name, result) in handle.join().unwrap() {
                match result {
                    Ok(()) => report.record(name, Kind::Leaf, &[Outcome::Full]),
                    Err(err) => {
                        eprintln!("FAIL {err}");
                        report.record(name, Kind::Leaf, &[Outcome::Failed]);
                    }
                }
            }
        }
    });
    println!(
        "{} of {} cases passed, {} remaining",
        ids.len() - report.remaining,
        ids.len(),
        report.remaining
    );
    println!(
        "{} verified leaves, {} request-only, {} error-only, {} engine features, {} untested",
        report.verified.len(),
        report.request_only.len(),
        report.error_only.len(),
        report.engines.len(),
        report.untested.len()
    );
    let inventory = include_str!("../../data/commands.txt");
    let unregistered = inventory
        .lines()
        .filter(|path| !keys.contains(*path))
        .count();
    println!(
        "{} pinned leaves, {unregistered} without a manifest entry",
        inventory.lines().count()
    );
    let operations: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(include_str!("../../data/operations.json")).unwrap();
    let mut covered = BTreeSet::new();
    covered.extend(report.verified.iter().map(String::as_str));
    covered.extend(report.request_only.iter().map(String::as_str));
    covered.extend(report.error_only.iter().map(String::as_str));
    let error_only: BTreeSet<_> = error_only_routes().collect();
    assert_eq!(
        error_only,
        report.error_only.iter().map(String::as_str).collect()
    );
    for key in &error_only {
        println!("ERROR-ONLY {key}");
    }
    let mut gaps = std::collections::BTreeMap::new();
    for line in include_str!("../../data/inventory.tsv").lines().skip(1) {
        let fields: Vec<_> = line.split('\t').collect();
        let name = fields[0];
        if !covered.contains(name) {
            let reason = if fields[8] == "direct" {
                fields[6]
            } else {
                fields[8]
            };
            *gaps.entry(reason).or_insert(0usize) += 1;
            if std::env::var_os("ROCI_LIST_GAPS").is_some() {
                println!("GAP {reason} {name}");
            }
        }
    }
    println!("Remaining by operation or cause {gaps:?}");
    assert_eq!(
        gaps.values().sum::<usize>() + covered.len(),
        inventory.lines().count()
    );
    let enabled: BTreeSet<_> = operations
        .keys()
        .map(String::as_str)
        .chain(
            include_str!("../../data/generated.tsv")
                .lines()
                .map(|line| line.split_once('\t').unwrap().0),
        )
        .chain(include_str!("../../data/local-commands.txt").lines())
        .chain(error_only)
        .collect();
    let mismatch: Vec<_> = enabled.symmetric_difference(&covered).collect();
    assert!(
        mismatch.is_empty(),
        "registry and passing cases differ for {mismatch:?}"
    );
    for key in &report.untested {
        println!("UNTESTED {key}");
    }
    let generated: Vec<_> = include_str!("../../data/inventory.tsv")
        .lines()
        .skip(1)
        .filter_map(|row| {
            let (path, rest) = row.split_once('\t').unwrap();
            rest.starts_with("generated\t").then_some(path)
        })
        .collect();
    assert_eq!(generated.len(), 8209);
    assert!(
        include_str!("../../data/gaps.tsv").is_empty(),
        "unresolved generator gaps"
    );
    let missing = report.missing_required(
        generated,
        [
            "--version",
            "--connection-timeout",
            "--no-retry",
            "--help",
            "root-options",
            "leaf-options",
        ],
    );
    assert!(missing.is_empty(), "missing full parity for {missing:?}");
    assert_eq!(report.remaining, 0);
}

#[test]
fn report_distinguishes_partial_and_untested_leaves() {
    let mut report = Report::default();
    report.record("empty", Kind::Leaf, &[]);
    report.record("request", Kind::Leaf, &[Outcome::RequestOnly]);
    report.record(
        "complete",
        Kind::Leaf,
        &[Outcome::RequestOnly, Outcome::Full],
    );
    report.record("broken", Kind::Leaf, &[Outcome::Full, Outcome::Failed]);
    report.record("feature", Kind::Engine, &[Outcome::Full]);
    assert_eq!(report.untested, ["empty"]);
    assert_eq!(report.request_only, ["request"]);
    assert_eq!(report.verified, ["complete"]);
    assert_eq!(report.engines, ["feature"]);
    assert_eq!(report.remaining, 1);
}

#[test]
fn generated_and_engine_status_excludes_partial_results() {
    let mut report = Report::default();
    report.record("a", Kind::Leaf, &[Outcome::Full]);
    report.record("b", Kind::Leaf, &[Outcome::RequestOnly]);
    report.record("c", Kind::Leaf, &[]);
    report.record("d", Kind::Leaf, &[Outcome::Failed]);
    report.record("version", Kind::Engine, &[Outcome::Full]);
    let missing = report.missing_required(["a", "b", "c", "d", "e"], ["version", "help"]);
    assert_eq!(missing, ["b", "c", "d", "e", "help"]);
}
