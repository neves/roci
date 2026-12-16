use super::{
    replay::{check, check_with, Case},
    support,
};

#[derive(serde::Deserialize, Copy, Clone, PartialEq, Debug)]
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

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Kind::Engine => "engine",
            Kind::Leaf => "leaf",
            Kind::ErrorOnly => "error-only",
        }
    }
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

#[derive(PartialEq, Copy, Clone, Debug)]
enum Outcome {
    Full,
    RequestOnly,
    Failed,
}

impl Outcome {
    fn as_str(self) -> &'static str {
        match self {
            Outcome::Full => "full",
            Outcome::RequestOnly => "request-only",
            Outcome::Failed => "failed",
        }
    }
}

/// One replayed case. `failure` is a fixed classification, never the raw
/// diagnostic, so no credentials or signed headers enter the artifact.
#[derive(Clone, Debug)]
struct CaseOutcome {
    id: String,
    outcome: Outcome,
    failure: Option<&'static str>,
}

fn classify_failure(message: &str) -> &'static str {
    let detail = message.rsplit(": ").next().unwrap_or(message);
    match detail {
        "exit code mismatch" => "exit-code",
        "stdout mismatch" => "stdout",
        "stderr mismatch" => "stderr",
        "output file mismatch" => "output-file",
        _ if detail.contains("signature") || detail.contains("digest") => "signature",
        _ if detail.starts_with("incorrect ")
            || detail.starts_with("unexpected ")
            || detail == "duplicate field"
            || detail == "invalid date" =>
        {
            "request"
        }
        _ => "other",
    }
}

#[derive(Clone, Debug)]
struct EntryReport {
    key: String,
    kind: Kind,
    classification: &'static str,
    cases: Vec<CaseOutcome>,
}

fn classify(kind: Kind, cases: &[CaseOutcome]) -> &'static str {
    if cases.iter().any(|c| c.outcome == Outcome::Failed) {
        "failed"
    } else if cases.is_empty() {
        "untested"
    } else if !cases.iter().any(|c| c.outcome == Outcome::Full) {
        "request-only"
    } else {
        match kind {
            Kind::Engine => "engine",
            Kind::Leaf => "verified",
            Kind::ErrorOnly => "error-only",
        }
    }
}

const REPORT_SCHEMA_VERSION: u64 = 1;

fn report_json(
    status: &str,
    revision: Option<&str>,
    inventory: &[&str],
    entries: &[EntryReport],
) -> serde_json::Value {
    let mut all: Vec<EntryReport> = entries.to_vec();
    let present: std::collections::BTreeSet<_> = entries.iter().map(|e| e.key.as_str()).collect();
    for path in inventory {
        if !present.contains(path) {
            all.push(EntryReport {
                key: (*path).into(),
                kind: Kind::Leaf,
                classification: "missing",
                cases: Vec::new(),
            });
        }
    }
    all.sort_by(|a, b| a.key.cmp(&b.key));
    // Leaf totals exclude engine entries (a failed engine feature is
    // visible in entries and cases_failed, not in leaf counts).
    let count = |class: &str| {
        all.iter()
            .filter(|e| e.classification == class && e.kind != Kind::Engine)
            .count()
    };
    let cases: Vec<_> = all.iter().flat_map(|e| &e.cases).collect();
    let cases_failed = cases
        .iter()
        .filter(|c| c.outcome == Outcome::Failed)
        .count();
    serde_json::json!({
        "schema_version": REPORT_SCHEMA_VERSION,
        "status": status,
        "reference": {"oci_cli": "3.98.0", "sdk": "2.194.0", "python": "3.12"},
        "tested_revision": revision,
        "totals": {
            "pinned_leaves": inventory.len(),
            "verified": count("verified"),
            "request_only": count("request-only"),
            "error_only": count("error-only"),
            "untested": count("untested"),
            "missing": count("missing"),
            "failed": count("failed"),
            "engine_features": all.iter().filter(|e| e.classification == "engine").count(),
            "cases": cases.len(),
            "cases_passed": cases.len() - cases_failed,
            "cases_failed": cases_failed,
        },
        "entries": all.iter().map(|e| serde_json::json!({
            "key": e.key,
            "kind": e.kind.as_str(),
            "classification": e.classification,
            "cases": e.cases.iter().map(|c| serde_json::json!({
                "id": c.id,
                "outcome": c.outcome.as_str(),
                "failure": c.failure,
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

fn write_report(path: &std::path::Path, report: &serde_json::Value) -> Result<(), String> {
    let mut text = serde_json::to_string_pretty(report).unwrap();
    text.push('\n');
    std::fs::write(path, text)
        .map_err(|e| format!("cannot write parity report {}: {e}", path.display()))
}

/// Opt-in destination (`ROCI_PARITY_REPORT`). An incomplete report is
/// written before replay so a stale success can never be mistaken for
/// the current run, then replaced by the final report.
fn report_destination() -> Option<std::path::PathBuf> {
    std::env::var_os("ROCI_PARITY_REPORT").map(std::path::PathBuf::from)
}

#[derive(Default, Debug)]
struct Report {
    engines: Vec<String>,
    verified: Vec<String>,
    request_only: Vec<String>,
    error_only: Vec<String>,
    untested: Vec<String>,
    remaining: usize,
    entries: Vec<EntryReport>,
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
    fn record(&mut self, key: &str, kind: Kind, cases: Vec<CaseOutcome>) {
        let failures = cases
            .iter()
            .filter(|c| c.outcome == Outcome::Failed)
            .count();
        self.remaining += failures;
        let classification = classify(kind, &cases);
        match classification {
            "verified" => self.verified.push(key.into()),
            "request-only" => self.request_only.push(key.into()),
            "error-only" => self.error_only.push(key.into()),
            "engine" => self.engines.push(key.into()),
            "untested" => self.untested.push(key.into()),
            _ => {}
        }
        self.entries.push(EntryReport {
            key: key.into(),
            kind,
            classification,
            cases,
        });
    }
}

pub(super) fn status() {
    use std::{collections::BTreeSet, fs};
    let report_path = report_destination();
    if let Some(path) = &report_path {
        let placeholder = report_json(
            "incomplete",
            std::env::var("ROCI_TESTED_REVISION").ok().as_deref(),
            &[],
            &[],
        );
        write_report(path, &placeholder).unwrap_or_else(|e| panic!("{e}"));
    }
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
                            (*name, case.id.clone(), result)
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
                        CaseOutcome {
                            id: case.id.clone(),
                            outcome: if case.request_only {
                                Outcome::RequestOnly
                            } else {
                                Outcome::Full
                            },
                            failure: None,
                        }
                    }
                    Err(err) => {
                        eprintln!("FAIL {err}");
                        CaseOutcome {
                            id: case.id.clone(),
                            outcome: Outcome::Failed,
                            failure: Some(classify_failure(&err)),
                        }
                    }
                })
                .collect::<Vec<_>>();
            report.record(&key, kind, outcomes);
        }
        for handle in handles {
            for (name, id, result) in handle.join().unwrap() {
                match result {
                    Ok(()) => report.record(
                        name,
                        Kind::Leaf,
                        vec![CaseOutcome {
                            id,
                            outcome: Outcome::Full,
                            failure: None,
                        }],
                    ),
                    Err(err) => {
                        eprintln!("FAIL {err}");
                        report.record(
                            name,
                            Kind::Leaf,
                            vec![CaseOutcome {
                                id,
                                outcome: Outcome::Failed,
                                failure: Some(classify_failure(&err)),
                            }],
                        );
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
    if let Some(path) = &report_path {
        let status = if report.remaining == 0 {
            "passed"
        } else {
            "failed"
        };
        let inventory_paths: Vec<_> = inventory.lines().collect();
        let json = report_json(
            status,
            std::env::var("ROCI_TESTED_REVISION").ok().as_deref(),
            &inventory_paths,
            &report.entries,
        );
        write_report(path, &json).unwrap_or_else(|e| panic!("{e}"));
    }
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
            "invalid-inputs",
        ],
    );
    assert!(missing.is_empty(), "missing full parity for {missing:?}");
    assert_eq!(report.remaining, 0);
}

#[test]
fn report_distinguishes_partial_and_untested_leaves() {
    let mut report = Report::default();
    report.record("empty", Kind::Leaf, vec![]);
    report.record("request", Kind::Leaf, vec![case("r", Outcome::RequestOnly)]);
    report.record(
        "complete",
        Kind::Leaf,
        vec![case("c1", Outcome::RequestOnly), case("c2", Outcome::Full)],
    );
    report.record(
        "broken",
        Kind::Leaf,
        vec![case("b1", Outcome::Full), case("b2", Outcome::Failed)],
    );
    report.record("feature", Kind::Engine, vec![case("f", Outcome::Full)]);
    assert_eq!(report.untested, ["empty"]);
    assert_eq!(report.request_only, ["request"]);
    assert_eq!(report.verified, ["complete"]);
    assert_eq!(report.engines, ["feature"]);
    assert_eq!(report.remaining, 1);
}

#[test]
fn generated_and_engine_status_excludes_partial_results() {
    let mut report = Report::default();
    report.record("a", Kind::Leaf, vec![case("a1", Outcome::Full)]);
    report.record("b", Kind::Leaf, vec![case("b1", Outcome::RequestOnly)]);
    report.record("c", Kind::Leaf, vec![]);
    report.record("d", Kind::Leaf, vec![case("d1", Outcome::Failed)]);
    report.record("version", Kind::Engine, vec![case("v", Outcome::Full)]);
    let missing = report.missing_required(["a", "b", "c", "d", "e"], ["version", "help"]);
    assert_eq!(missing, ["b", "c", "d", "e", "help"]);
}

fn case(id: &str, outcome: Outcome) -> CaseOutcome {
    CaseOutcome {
        id: id.into(),
        outcome,
        failure: (outcome == Outcome::Failed).then_some("stdout"),
    }
}

#[test]
fn report_json_distinguishes_every_classification() {
    let entries = vec![
        EntryReport {
            key: "svc multi case".into(),
            kind: Kind::Leaf,
            classification: classify(
                Kind::Leaf,
                &[case("m1", Outcome::RequestOnly), case("m2", Outcome::Full)],
            ),
            cases: vec![case("m1", Outcome::RequestOnly), case("m2", Outcome::Full)],
        },
        EntryReport {
            key: "svc request only".into(),
            kind: Kind::Leaf,
            classification: "request-only",
            cases: vec![case("r1", Outcome::RequestOnly)],
        },
        EntryReport {
            key: "svc error only".into(),
            kind: Kind::ErrorOnly,
            classification: classify(Kind::ErrorOnly, &[case("e1", Outcome::Full)]),
            cases: vec![case("e1", Outcome::Full)],
        },
        EntryReport {
            key: "svc broken".into(),
            kind: Kind::Leaf,
            classification: "failed",
            cases: vec![case("f1", Outcome::Failed)],
        },
        EntryReport {
            key: "svc untested".into(),
            kind: Kind::Leaf,
            classification: "untested",
            cases: vec![],
        },
        EntryReport {
            key: "--help".into(),
            kind: Kind::Engine,
            classification: "engine",
            cases: vec![case("h1", Outcome::Full)],
        },
    ];
    let inventory = [
        "svc multi case",
        "svc request only",
        "svc error only",
        "svc broken",
        "svc untested",
        "svc absent",
    ];
    let json = report_json("failed", Some("abc123"), &inventory, &entries);
    assert_eq!(json["schema_version"], 1);
    assert_eq!(json["status"], "failed");
    assert_eq!(json["tested_revision"], "abc123");
    assert_eq!(json["reference"]["oci_cli"], "3.98.0");
    let totals = &json["totals"];
    assert_eq!(totals["pinned_leaves"], 6);
    assert_eq!(totals["verified"], 1);
    assert_eq!(totals["request_only"], 1);
    assert_eq!(totals["error_only"], 1);
    assert_eq!(totals["untested"], 1);
    assert_eq!(totals["missing"], 1);
    assert_eq!(totals["failed"], 1);
    assert_eq!(totals["engine_features"], 1);
    assert_eq!(totals["cases"], 6);
    assert_eq!(totals["cases_passed"], 5);
    assert_eq!(totals["cases_failed"], 1);
    let absent = json["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["key"] == "svc absent")
        .unwrap();
    assert_eq!(absent["classification"], "missing");
    assert_eq!(absent["cases"].as_array().unwrap().len(), 0);
}

#[test]
fn failure_classification_never_carries_raw_diagnostics() {
    assert_eq!(classify_failure("x: stdout mismatch"), "stdout");
    assert_eq!(classify_failure("x: exit code mismatch"), "exit-code");
    assert_eq!(
        classify_failure("x: signature verification failed"),
        "signature"
    );
    assert_eq!(classify_failure("x: incorrect authorization"), "request");
    assert_eq!(classify_failure("x: secret-token-value exploded"), "other");
}

#[test]
fn report_write_replaces_stale_and_rejects_unwritable() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("report.json");
    std::fs::write(&path, "{malformed stale success").unwrap();
    let incomplete = report_json("incomplete", None, &[], &[]);
    write_report(&path, &incomplete).unwrap();
    let parsed: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(parsed["status"], "incomplete");
    assert_eq!(parsed["tested_revision"], serde_json::Value::Null);
    let bad = dir.path().join("no-such-dir/report.json");
    let err = write_report(&bad, &incomplete).unwrap_err();
    assert!(err.contains("cannot write parity report"), "{err}");
}
