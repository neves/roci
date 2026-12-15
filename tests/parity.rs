mod support;
use std::process::{Command, Output};

#[test]
fn required_version_cases_are_present() {
    let cases = versions();
    assert_eq!(
        cases.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
        ["version", "version-short", "version-before-help"]
    );
}

#[test]
fn wrong_version_is_rejected() {
    let mut case = versions().remove(0);
    case.stdout = "0.0.0\n".into();
    assert_eq!(check(&case).unwrap_err(), "version: stdout mismatch");
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Case {
    stdin: Option<String>,
    #[serde(default)]
    files: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    env: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    outputs: std::collections::BTreeMap<String, String>,
    id: String,
    argv: Vec<String>,
    request: Option<support::Exchange>,
    #[serde(default)]
    request_only: bool,
    stdout: String,
    stdout_bytes: Option<Vec<u8>>,
    stderr: String,
    exit_code: i32,
}

fn versions() -> Vec<Case> {
    serde_json::from_str(include_str!("cases/version.json")).unwrap()
}

fn check(case: &Case) -> Result<(), String> {
    check_with(case, support::run)
}

fn check_with(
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
fn changed_golden_cannot_reuse_a_prior_pass() {
    let mut case = versions().remove(0);
    check(&case).unwrap();
    case.stderr = "changed".into();
    assert_eq!(check(&case).unwrap_err(), "version: stderr mismatch");
    case.exit_code = 1;
    assert_eq!(check(&case).unwrap_err(), "version: exit code mismatch");
}

#[test]
fn fuzz_regressions() {
    let cases: Vec<Case> = serde_json::from_str(include_str!("fuzz-regressions.json")).unwrap();
    assert!(!cases.is_empty());
    for case in &cases {
        check(case).unwrap_or_else(|err| panic!("{err}"));
    }
}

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

#[test]
fn manifest_status() {
    use std::{collections::BTreeSet, fs, path::Path};
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cases");
    let entries: Vec<Entry> =
        serde_json::from_slice(&fs::read(dir.join("manifest.json")).unwrap()).unwrap();
    let mut files: BTreeSet<_> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            p.extension().is_some_and(|s| s == "json") && p.file_name().unwrap() != "manifest.json"
        })
        .collect();
    let mut keys = BTreeSet::new();
    let mut ids = BTreeSet::new();
    let mut suites = Vec::new();
    for entry in entries {
        assert!(
            keys.insert(entry.key.clone()),
            "duplicate key {}",
            entry.key
        );
        let cases = if let Some(file) = entry.cases {
            let path = dir.join(&file);
            assert!(files.remove(&path), "missing or duplicate suite {file}");
            let cases: Vec<Case> = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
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
    for line in include_str!("generated.tsv").lines() {
        let (name, record) = line.split_once('\t').unwrap();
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
    let inventory = include_str!("../data/commands.txt");
    let unregistered = inventory
        .lines()
        .filter(|path| !keys.contains(*path))
        .count();
    println!(
        "{} pinned leaves, {unregistered} without a manifest entry",
        inventory.lines().count()
    );
    let operations: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(include_str!("../data/operations.json")).unwrap();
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
    for line in include_str!("../data/inventory.tsv").lines().skip(1) {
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
            include_str!("../data/generated.tsv")
                .lines()
                .map(|line| line.split_once('\t').unwrap().0),
        )
        .chain(include_str!("../data/local-commands.txt").lines())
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
    let generated: Vec<_> = include_str!("../data/inventory.tsv")
        .lines()
        .skip(1)
        .filter_map(|row| {
            let (path, rest) = row.split_once('\t').unwrap();
            rest.starts_with("generated\t").then_some(path)
        })
        .collect();
    assert_eq!(generated.len(), 8209);
    assert!(
        include_str!("../data/gaps.tsv").is_empty(),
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
fn full_response_requires_trailing_newline() {
    let mut cases: Vec<Case> =
        serde_json::from_str(include_str!("cases/iam-region-list.json")).unwrap();
    let case = cases
        .iter_mut()
        .find(|case| case.id == "iam-region-list-one")
        .unwrap();
    assert_eq!(case.stdout.pop(), Some('\n'));
    assert_eq!(
        check(case).unwrap_err(),
        "iam-region-list-one: stdout mismatch"
    );
}

#[test]
fn pkcs8_request_signature_is_verified() {
    let mut case = versions().remove(0);
    case.argv = vec!["iam".into(), "region".into(), "list".into()];
    case.request = Some(
        serde_json::from_str(r#"{"path":"/20160918/regions","reply":[],"pkcs8":true}"#).unwrap(),
    );
    case.stdout.clear();
    check(&case).unwrap();
}

#[test]
fn repeated_page_tokens_terminate_without_duplicate_output() {
    let case: Case = serde_json::from_value(serde_json::json!({
        "id":"cycle",
        "argv":["os","bucket","list","--namespace","store","--compartment-id","example","--all"],
        "request":{"path":"/n/store/b?compartmentId=example","reply":[],"next":"same",
        "pages":[{"path":"/n/store/b?compartmentId=example&page=same","reply":[],"next":"same"}]},
        "stdout":"","stderr":"repeated pagination token\n","exitCode":1
    }))
    .unwrap();
    check(&case).unwrap();
}

#[test]
fn query_runtime_errors_do_not_print_unfiltered_data() {
    let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
    command
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .args(["os", "ns", "get", "--query", "sort(data)"]);
    let exchange = serde_json::from_value(serde_json::json!({"path":"/n","reply":"demo"})).unwrap();
    let output = support::run(&mut command, &exchange).unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8(output.stderr).unwrap().contains("sort"));
}

#[test]
fn waiter_without_id_cannot_repeat_a_create() {
    let case: Case=serde_json::from_value(serde_json::json!({
        "id":"missing-id",
        "argv":["network","drg","create","--compartment-id","example","--wait-for-state","AVAILABLE"],
        "request":{"method":"POST","body":"{\"compartmentId\": \"example\"}","path":"/20160918/drgs","reply":{}},
        "stdout":"","stderr":"missing resource ID for waiter\n","exitCode":1
    })).unwrap();
    check(&case).unwrap();
}

#[test]
fn security_token_signatures_use_the_session_id() {
    let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
    command
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .args(["iam", "region", "list", "--auth", "security_token"]);
    let exchange=serde_json::from_value(serde_json::json!({"path":"/20160918/regions","reply":[],"token":"eyJhbGciOiJSUzI1NiJ9.eyJleHAiOjQxMDI0NDQ4MDB9.YWJj"})).unwrap();
    let result = support::run(&mut command, &exchange).unwrap();
    assert!(result.status.success(), "{result:?}");
    assert!(result.stderr.is_empty());
}

#[test]
fn invalid_key_identifier_is_rejected_before_transport() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("key.pem");
    use rsa::pkcs1::{EncodeRsaPrivateKey, LineEnding};
    std::fs::write(
        &path,
        support::key()
            .to_pkcs1_pem(LineEnding::LF)
            .unwrap()
            .as_bytes(),
    )
    .unwrap();
    let config = home.path().join("config");
    std::fs::write(
        &config,
        format!(
            "[DEFAULT]\nregion=iad\ntenancy=test\nuser=bad\"user\nfingerprint=test\nkey_file={}\n",
            path.display()
        ),
    )
    .unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_roci"))
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .env("OCI_CLI_SUPPRESS_FILE_PERMISSIONS_WARNING", "True")
        .args([
            "iam",
            "region",
            "list",
            "--endpoint",
            "http://127.0.0.1:1",
            "--no-retry",
            "--config-file",
        ])
        .arg(config)
        .output()
        .unwrap();
    assert_eq!(result.stderr, b"invalid signing key identifier\n");
}

#[test]
fn resource_principals_use_inline_or_file_credentials() {
    use rsa::pkcs8::{EncodePrivateKey, LineEnding};
    let home = tempfile::tempdir().unwrap();
    let key = support::key().to_pkcs8_pem(LineEnding::LF).unwrap();
    let token = "eyJhbGciOiJSUzI1NiJ9.eyJleHAiOjQxMDI0NDQ4MDB9.YWJj";
    let pem = home.path().join("key");
    let rpst = home.path().join("rpst");
    std::fs::write(&pem, key.as_bytes()).unwrap();
    std::fs::write(&rpst, token).unwrap();
    for file in [true, false] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
        command
            .env_clear()
            .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
            .env("OCI_RESOURCE_PRINCIPAL_VERSION", "2.2")
            .env("OCI_RESOURCE_PRINCIPAL_REGION", "us-ashburn-1")
            .env(
                "OCI_RESOURCE_PRINCIPAL_RPST",
                if file { rpst.to_str().unwrap() } else { token },
            )
            .env(
                "OCI_RESOURCE_PRINCIPAL_PRIVATE_PEM",
                if file {
                    pem.to_str().unwrap()
                } else {
                    key.as_str()
                },
            )
            .args(["iam", "region", "list", "--auth", "resource_principal"]);
        let exchange = serde_json::from_value(
            serde_json::json!({"path":"/20160918/regions","reply":[],"token":token}),
        )
        .unwrap();
        let result = support::run(&mut command, &exchange).unwrap();
        assert!(result.status.success(), "{result:?}");
        assert!(result.stderr.is_empty());
    }
}

#[test]
fn malformed_resource_credentials_stop_before_transport() {
    for (version, token, key, pass, reason) in [
        ("", "", "", "", "is not defined"),
        (
            "unknown",
            "",
            "",
            "",
            "Unsupported OCI_RESOURCE_PRINCIPAL_VERSION",
        ),
        ("2.2", "", "", "", "session_token was not provided"),
        ("2.2", "mock", "", "", "private_key must be provided"),
        ("2.2", "mock", "bad", "pass", "InvalidPrivateKey"),
        ("2.2", "mock", "bad", "/missing/example/roci/mock", ""),
        ("2.2", "mock", "valid", "", "Not enough segments"),
    ] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_roci"));
        cmd.env_clear()
            .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
            .args(["iam", "region", "list", "--auth", "resource_principal"]);
        for (k, v) in [
            ("VERSION", version),
            ("RPST", token),
            ("PRIVATE_PEM", key),
            ("PRIVATE_PEM_PASSPHRASE", pass),
        ] {
            if v == "valid" {
                use rsa::pkcs8::{EncodePrivateKey, LineEnding};
                cmd.env(
                    format!("OCI_RESOURCE_PRINCIPAL_{k}"),
                    support::key()
                        .to_pkcs8_pem(LineEnding::LF)
                        .unwrap()
                        .as_str(),
                );
            } else if !v.is_empty() {
                cmd.env(format!("OCI_RESOURCE_PRINCIPAL_{k}"), v);
            }
        }
        let result = cmd.output().unwrap();
        assert_eq!(result.status.code(), Some(1));
        assert!(
            !result.stderr.is_empty() && String::from_utf8_lossy(&result.stderr).contains(reason),
            "{result:?}"
        );
    }
}

#[test]
fn absent_collection_items_stay_null_and_empty_arrays_stay_empty() {
    for reply in [
        serde_json::json!({}),
        serde_json::json!({"items":null}),
        serde_json::json!({"items":[]}),
    ] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
        command.env_clear().envs(std::env::vars().filter(|(k,_)| k=="LLVM_PROFILE_FILE"))
            .args("access-governance-cp governance-instance-collection list-governance-instances --compartment-id example0".split_whitespace());
        let exchange = serde_json::from_value(serde_json::json!({
            "path":"/20220518/governanceInstances?compartmentId=example0","reply":reply
        }))
        .unwrap();
        let output = support::run(&mut command, &exchange).unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(output.stderr.is_empty());
        let items = if reply["items"].is_null() {
            "null"
        } else {
            "[]"
        };
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            format!("{{\n  \"data\": {{\n    \"items\": {items}\n  }}\n}}\n")
        );
    }
}

fn generated_case(name: &str) -> Case {
    let record = include_str!("generated.tsv")
        .lines()
        .find_map(|line| {
            let (key, record) = line.split_once('\t')?;
            (key == name).then_some(record)
        })
        .unwrap();
    serde_json::from_str(record).unwrap()
}

#[test]
fn collection_errors_reject_invalid_dates_in_metadata_and_rows() {
    for (name, reply) in [
        (
            "goldengate trail-file-summary list-trail-files",
            serde_json::json!({"timeLastFetched":"oops","items":[]}),
        ),
        (
            "access-governance-cp governance-instance-collection list-governance-instances",
            serde_json::json!({"items":[{"timeCreated":"oops"}]}),
        ),
    ] {
        let mut case = generated_case(name);
        case.request.as_mut().unwrap().reply = reply;
        case.stdout.clear();
        case.stderr = "Exception: Failed to parse `oops` into a datetime object\n".into();
        case.exit_code = 1;
        check(&case).unwrap();
    }
}

#[test]
fn recognized_awr_results_keep_their_type() {
    let mut case =
        generated_case("database-management managed-database summarize-awr-db-wait-event-buckets");
    case.request.as_mut().unwrap().reply["awrResultType"] = "AWRDB_SET".into();
    case.stdout = case.stdout.replace("UNKNOWN_ENUM_VALUE", "AWRDB_SET");
    check(&case).unwrap();
}

#[test]
fn head_without_etag_has_no_output() {
    let mut case = generated_case("apm-config data-file head");
    case.request.as_mut().unwrap().etag = None;
    case.stdout.clear();
    check(&case).unwrap();
}

#[test]
fn generated_deletions_require_confirmation_before_configuration() {
    let mut case = generated_case("network cpe delete");
    assert_eq!(case.argv.pop().as_deref(), Some("--force"));
    case.stdout = "Are you sure you want to delete this resource? [y/N]: ".into();
    case.stdin = Some("y\n".into());
    check(&case).unwrap();
    case.request = None;
    case.exit_code = 1;
    case.stderr = "Abort: \n".into();
    for input in ["n\n", "\n", ""] {
        case.stdin = Some(input.into());
        check(&case).unwrap();
    }
}

#[test]
fn deletion_waits_for_state_without_repeating_the_delete() {
    let mut case = generated_case("network vcn delete");
    case.argv
        .extend(["--wait-interval-seconds".into(), "0".into()]);
    let request = case.request.as_mut().unwrap();
    request.pages[0].status = Some(200);
    request.pages[0].reply = serde_json::json!({"lifecycleState":"PROVISIONING"});
    let mut first = request.pages[0].clone();
    first.reply = serde_json::json!({"lifecycleState":"TERMINATING"});
    request.pages.insert(0, first);
    check(&case).unwrap();
    case.request.as_mut().unwrap().pages.truncate(1);
    case.argv.extend(["--max-wait-seconds".into(), "0".into()]);
    case.stderr.push_str("Failed to wait until the resource entered the specified state. Please retrieve the resource to find its current state\n");
    case.exit_code = 2;
    check(&case).unwrap();
}

#[test]
fn deletion_poll_only_accepts_not_found_as_success() {
    let mut case = generated_case("network vcn delete");
    let request = case.request.as_mut().unwrap();
    request.pages[0].status = Some(403);
    request.pages[0].reply = serde_json::json!({"code":"Forbidden","message":"denied"});
    let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
    command
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .args(case.argv);
    let output = support::run(&mut command, request).unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8(output.stderr)
        .unwrap()
        .contains("Forbidden"));
}

#[test]
fn a_missing_work_id_does_not_trigger_another_delete() {
    let mut case = generated_case("adm knowledge-base delete");
    let request = case.request.as_mut().unwrap();
    request.work = None;
    request.pages.clear();
    case.stdout="Encountered error while waiting for work request to enter the specified state. Outputting last known resource state\n".into();
    case.stderr.clear();
    check(&case).unwrap();
}

#[test]
fn work_request_timeout_uses_the_original_result() {
    let mut case = generated_case("adm knowledge-base delete");
    case.request.as_mut().unwrap().pages[0].reply["status"] = "IN_PROGRESS".into();
    case.argv.extend(["--max-wait-seconds".into(), "0".into()]);
    case.stderr.push_str("Failed to wait until the work request entered the specified state. Outputting last known resource state\n");
    case.exit_code = 2;
    case.stdout.clear();
    check(&case).unwrap();
}

#[test]
fn work_request_errors_show_the_poll_failure_and_stop() {
    let mut case = generated_case("adm knowledge-base delete");
    let request = case.request.as_mut().unwrap();
    request.pages[0].status = Some(403);
    request.pages[0].reply = serde_json::json!({"code":"Forbidden","message":"denied"});
    let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
    command
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .args(case.argv);
    let output = support::run(&mut command, request).unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("Encountered error while waiting for work request"));
    assert!(stderr.contains("Forbidden"));
}

#[test]
fn lookup_wait_preserves_the_reference_argument_error_without_a_poll() {
    let mut case = generated_case("log-analytics lookup delete");
    case.argv
        .extend(["--wait-for-state".into(), "ACCEPTED".into()]);
    case.request.as_mut().unwrap().work = Some("example".into());
    case.stderr="Action completed. Waiting until the work request has entered state: ('ACCEPTED',)\nEncountered error while waiting for work request to enter the specified state. Outputting last known resource state\nTypeError: LogAnalyticsClient.get_config_work_request() missing 1 required positional argument: 'work_request_id'\n".into();
    case.exit_code = 1;
    check(&case).unwrap();
}

#[test]
fn replacing_fields_needs_confirmation_before_credentials_are_loaded() {
    let mut case = generated_case(
        "access-governance-cp governance-instance update-governance-instance-configuration",
    );
    assert_eq!(case.argv.pop().as_deref(), Some("--force"));
    check(&case).unwrap();
    case.argv.extend(["--sender-info".into(), "{}".into()]);
    case.stdin = Some("n\n".into());
    case.request = None;
    case.exit_code = 1;
    case.stdout="WARNING: Updates to sender-info will replace any existing values. Are you sure you want to continue? [y/N]: ".into();
    case.stderr = "Abort: \n".into();
    check(&case).unwrap();
}

#[test]
fn composite_wait_keeps_the_initial_result_on_reference_argument_errors() {
    let mut case = generated_case("budgets budget alert-rule create");
    case.argv
        .extend(["--wait-for-state".into(), "ACTIVE".into()]);
    case.stderr = "Action completed. Waiting until the resource has entered state: ('ACTIVE',)\nEncountered error while waiting for resource to enter the specified state. Outputting last known resource state\nTypeError: BudgetClient.get_alert_rule() missing 1 required positional argument: 'alert_rule_id'\n".into();
    case.exit_code = 1;
    check(&case).unwrap();
}

#[test]
fn launch_embeds_the_contents_of_the_ipxe_file() {
    let mut case =
        generated_case("compute instance launch-instance-host-group-placement-constraint-details");
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("boot.ipxe");
    std::fs::write(&path, "#!ipxe\n").unwrap();
    case.argv
        .extend(["--ipxe-script-file".into(), path.to_str().unwrap().into()]);
    let body = &mut case.request.as_mut().unwrap().body;
    body.pop();
    body.push_str(r#", "ipxeScript": "#);
    body.push_str("\"#!ipxe\\n\"}");
    check(&case).unwrap();
    std::fs::remove_file(&path).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_roci"))
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .args(case.argv)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(!output.stderr.is_empty());
}

#[test]
fn unauthorized_resource_principal_reloads_files_only_once() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use ring::signature::{UnparsedPublicKey, RSA_PKCS1_2048_8192_SHA256};
    use rsa::pkcs1::EncodeRsaPublicKey;
    use rsa::pkcs8::{EncodePrivateKey, LineEnding};
    use tiny_http::{Response, Server};
    let old = support::key();
    let fresh = rsa::RsaPrivateKey::new(&mut rand::rngs::OsRng, 2048).unwrap();
    let home = tempfile::tempdir().unwrap();
    let pem = home.path().join("key");
    let token = home.path().join("rpst");
    let first = "eyJhbGciOiJSUzI1NiJ9.eyJleHAiOjQxMDI0NDQ4MDB9.YWJj";
    let second = "eyJhbGciOiJSUzI1NiJ9.eyJleHAiOjQxMDI0NDQ4MDB9.ZGVm";
    for status in [200, 401, 0] {
        std::fs::write(&pem, old.to_pkcs8_pem(LineEnding::LF).unwrap().as_bytes()).unwrap();
        std::fs::write(&token, first).unwrap();
        let server = Server::http("127.0.0.1:0").unwrap();
        let host = server.server_addr().to_string();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_roci"));
        cmd.env_clear()
            .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
            .env("OCI_RESOURCE_PRINCIPAL_VERSION", "2.2")
            .env("OCI_RESOURCE_PRINCIPAL_RPST", &token)
            .env("OCI_RESOURCE_PRINCIPAL_PRIVATE_PEM", &pem)
            .args([
                "iam",
                "region",
                "list",
                "--auth",
                "resource_principal",
                "--no-retry",
                "--endpoint",
                &format!("http://{host}"),
            ]);
        let child = std::thread::spawn(move || cmd.output().unwrap());
        for (attempt, (key, id)) in [(old, first), (&fresh, second)].into_iter().enumerate() {
            let req = server
                .recv_timeout(std::time::Duration::from_secs(10))
                .unwrap()
                .unwrap();
            let header = |name: &'static str| {
                req.headers()
                    .iter()
                    .find(|h| h.field.equiv(name))
                    .unwrap()
                    .value
                    .as_str()
            };
            let auth = header("authorization");
            assert!(auth.contains(&format!("keyId=\"ST${id}\"")));
            let signature = STANDARD
                .decode(
                    auth.split("signature=\"")
                        .nth(1)
                        .unwrap()
                        .trim_end_matches('"'),
                )
                .unwrap();
            let message = format!(
                "date: {}\n(request-target): get /20160918/regions\nhost: {host}",
                header("date")
            );
            let public = key.to_public_key().to_pkcs1_der().unwrap();
            UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, public.as_bytes())
                .verify(message.as_bytes(), &signature)
                .unwrap();
            if attempt == 0 {
                std::fs::write(&token, second).unwrap();
                if status == 0 {
                    std::fs::remove_file(&pem).unwrap();
                } else {
                    std::fs::write(&pem, fresh.to_pkcs8_pem(LineEnding::LF).unwrap().as_bytes())
                        .unwrap();
                }
            }
            let code = if attempt == 0 { 401 } else { status };
            req.respond(
                Response::from_string(if code == 200 {
                    "[]"
                } else {
                    r#"{"code":"NotAuthenticated","message":"expired"}"#
                })
                .with_status_code(code),
            )
            .unwrap();
            if status == 0 {
                break;
            }
        }
        assert!(server
            .recv_timeout(std::time::Duration::from_millis(200))
            .unwrap()
            .is_none());
        drop(server);
        let result = child.join().unwrap();
        assert_eq!(result.status.success(), status == 200, "{result:?}");
    }
}

#[test]
fn resource_key_pairs_sign_token_exchange_with_versioned_ids_and_paths() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use rsa::pkcs8::{EncodePrivateKey, EncodePublicKey, LineEnding};
    use tiny_http::{Response, Server};
    let key = support::key();
    let pem = key.to_pkcs8_pem(LineEnding::LF).unwrap();
    let public = STANDARD.encode(key.to_public_key().to_public_key_der().unwrap().as_bytes());
    let token = "eyJhbGciOiJSUzI1NiJ9.eyJleHAiOjQxMDI0NDQ4MDB9.YWJj";
    for (version, path, expected) in [
        ("2.1", "/unused", "/20180711/resourcePrincipalTokenV2/child"),
        (
            "2.1.1",
            "/unused",
            "/20180711/resourcePrincipalTokenV2/child",
        ),
        ("2.1.2", "", "/20180711/resourcePrincipalTokenV212/child"),
        ("2.1.2", "/path/{}", "/path/child"),
        ("2.1.2", "/custom", "/custom/child"),
        ("2.1.2", "/custom/", "/custom/child"),
    ] {
        let server = Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.server_addr());
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_roci"));
        cmd.env_clear()
            .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
            .env("OCI_RESOURCE_PRINCIPAL_VERSION", version)
            .env("OCI_RESOURCE_PRINCIPAL_RPT_ENDPOINT", &base)
            .env("OCI_RESOURCE_PRINCIPAL_RPST_ENDPOINT", &base)
            .env("OCI_RESOURCE_PRINCIPAL_PRIVATE_PEM", pem.as_str())
            .env("OCI_RESOURCE_PRINCIPAL_RESOURCE_ID", "child")
            .env("OCI_RESOURCE_PRINCIPAL_TENANCY_ID", "tenant")
            .env("OCI_RESOURCE_PRINCIPAL_SECURITY_CONTEXT", "context")
            .env("OCI_RESOURCE_PRINCIPAL_RPT_PATH", path)
            .args([
                "iam",
                "region",
                "list",
                "--auth",
                "resource_principal",
                "--endpoint",
                &base,
            ]);
        let child = std::thread::spawn(move || cmd.output().unwrap());
        let id = if version == "2.1" {
            "resource/v2.1/child".to_owned()
        } else {
            format!("resource/v{version}/tenant/child")
        };
        for (index, target) in [
            expected,
            "/v1/resourcePrincipalSessionToken",
            "/20160918/regions",
        ]
        .into_iter()
        .enumerate()
        {
            let mut req = server
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
                .unwrap();
            assert_eq!(req.url(), target);
            let header = |name: &'static str| {
                req.headers()
                    .iter()
                    .find(|h| h.field.equiv(name))
                    .map(|h| h.value.as_str())
            };
            let expected_id = if index == 2 {
                format!("ST${token}")
            } else {
                id.clone()
            };
            assert!(header("authorization")
                .unwrap()
                .contains(&format!("keyId=\"{expected_id}\"")));
            assert_eq!(
                header("security-context"),
                (version == "2.1.2" && index == 0).then_some("context")
            );
            let response = match index {
                0 => {
                    serde_json::json!({"resourcePrincipalToken":"rpt","servicePrincipalSessionToken":"spst"})
                }
                1 => {
                    let body: serde_json::Value = serde_json::from_reader(req.as_reader()).unwrap();
                    assert_eq!(body["sessionPublicKey"], public);
                    serde_json::json!({"token":token})
                }
                _ => serde_json::json!([]),
            };
            req.respond(Response::from_string(response.to_string()))
                .unwrap();
        }
        let output = child.join().unwrap();
        assert!(output.status.success(), "{output:?}");
    }
}

#[test]
fn resource_key_pair_requires_credentials_before_sending_requests() {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_roci"));
    cmd.env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .env("OCI_RESOURCE_PRINCIPAL_VERSION", "2.1.1")
        .args([
            "iam",
            "region",
            "list",
            "--auth",
            "resource_principal",
            "--endpoint",
            "http://localhost:1",
        ]);
    for (name, value, message) in [
        (
            "RPT_ENDPOINT",
            "http://localhost:1",
            "resource_principal_token_endpoint must be provided",
        ),
        (
            "RPST_ENDPOINT",
            "http://localhost:1",
            "resource_principal_session_token_endpoint must be provided",
        ),
        ("RESOURCE_ID", "child", "resource_id should be provided"),
        ("PRIVATE_PEM", "bad key", "private_key should be provided"),
        ("TENANCY_ID", "tenant", "tenancy_id should be provided"),
    ] {
        let result = cmd.output().unwrap();
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(message),
            "{result:?}"
        );
        cmd.env(format!("OCI_RESOURCE_PRINCIPAL_{name}"), value);
    }
}

#[test]
fn resource_key_pair_rejects_broken_sources_and_endpoints() {
    use rsa::pkcs8::{EncodePrivateKey, LineEnding};
    let pem = support::key().to_pkcs8_pem(LineEnding::LF).unwrap();
    let missing = tempfile::tempdir().unwrap();
    let path = missing.path().join("missing.pem");
    let base = "http://127.0.0.1:1";
    for (key, rpt, rpst, message) in [
        (path.to_str().unwrap(), base, base, "missing"),
        ("not a key", base, base, "InvalidPrivateKey"),
        (
            pem.as_str(),
            "http://invalid.example",
            base,
            "expected an HTTPS",
        ),
        (
            pem.as_str(),
            base,
            "http://invalid.example",
            "expected an HTTPS",
        ),
        (pem.as_str(), base, base, "127.0.0.1"),
    ] {
        let result = Command::new(env!("CARGO_BIN_EXE_roci"))
            .env_clear()
            .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
            .env("OCI_RESOURCE_PRINCIPAL_VERSION", "2.1")
            .env("OCI_RESOURCE_PRINCIPAL_RPT_ENDPOINT", rpt)
            .env("OCI_RESOURCE_PRINCIPAL_RPST_ENDPOINT", rpst)
            .env("OCI_RESOURCE_PRINCIPAL_PRIVATE_PEM", key)
            .env("OCI_RESOURCE_PRINCIPAL_RESOURCE_ID", "child")
            .args([
                "iam",
                "region",
                "list",
                "--auth",
                "resource_principal",
                "--endpoint",
                base,
            ])
            .output()
            .unwrap();
        assert!(!result.status.success());
        if message != "missing" {
            assert!(
                String::from_utf8_lossy(&result.stderr).contains(message),
                "{result:?}"
            );
        }
    }
}

#[test]
fn nested_resource_session_uses_leaf_then_parent_credentials() {
    use rsa::pkcs8::{EncodePrivateKey, LineEnding};
    use tiny_http::{Header, Response, Server};
    let pem = support::key().to_pkcs8_pem(LineEnding::LF).unwrap();
    let leaf = "eyJhbGciOiJSUzI1NiJ9.eyJleHAiOjQxMDI0NDQ4MDB9.YWJj";
    let parent = "eyJhbGciOiJSUzI1NiJ9.eyJleHAiOjQxMDI0NDQ4MDB9.ZGVm";
    let root = "eyJhbGciOiJSUzI1NiJ9.eyJleHAiOjQxMDI0NDQ4MDB9.Z2hp";
    for next in [None, Some("/parent"), Some("/root")] {
        let server = Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.server_addr());
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_roci"));
        cmd.env_clear()
            .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
            .env("OCI_RESOURCE_PRINCIPAL_VERSION", "3.0")
            .env("OCI_RESOURCE_PRINCIPAL_VERSION_FOR_LEAF_RESOURCE", "2.2")
            .env("OCI_RESOURCE_PRINCIPAL_RPST_FOR_LEAF_RESOURCE", leaf)
            .env(
                "OCI_RESOURCE_PRINCIPAL_PRIVATE_PEM_FOR_LEAF_RESOURCE",
                pem.as_str(),
            )
            .env(
                "OCI_RESOURCE_PRINCIPAL_RPT_URL_FOR_PARENT_RESOURCE",
                format!("{base}/parent"),
            )
            .env(
                "OCI_RESOURCE_PRINCIPAL_RPST_ENDPOINT_FOR_PARENT_RESOURCE",
                &base,
            )
            .args([
                "iam",
                "region",
                "list",
                "--auth",
                "resource_principal",
                "--endpoint",
                &base,
            ]);
        let child = std::thread::spawn(move || cmd.output().unwrap());
        let post = "/v1/resourcePrincipalSessionToken";
        let mut steps = vec![("/parent", leaf), (post, leaf)];
        match next {
            Some("/root") => steps.extend([
                ("/parent", leaf),
                (post, leaf),
                ("/root", parent),
                (post, parent),
                ("/20160918/regions", root),
            ]),
            Some(_) => {}
            None => steps.push(("/20160918/regions", parent)),
        }
        for (target, id) in steps {
            let req = server
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
                .unwrap();
            assert_eq!(req.url(), target);
            let auth = req
                .headers()
                .iter()
                .find(|h| h.field.equiv("authorization"))
                .unwrap()
                .value
                .as_str();
            assert!(auth.contains(&format!("ST${id}")));
            let mut response = Response::from_string(if target == post {
                serde_json::json!({"token":if id==leaf{parent}else{root}}).to_string()
            } else if target == "/20160918/regions" {
                "[]".to_owned()
            } else {
                r#"{"resourcePrincipalToken":"rpt","servicePrincipalSessionToken":"spst"}"#
                    .to_owned()
            });
            if target == "/parent" {
                if let Some(path) = next {
                    response.add_header(
                        Header::from_bytes("opc-parent-rpt-url", format!("{base}{path}")).unwrap(),
                    );
                }
            }
            req.respond(response).unwrap();
        }
        let output = child.join().unwrap();
        if next == Some("/parent") {
            assert!(
                String::from_utf8_lossy(&output.stderr).contains("detected a cycle"),
                "{output:?}"
            );
        } else {
            assert!(output.status.success(), "{output:?}");
        }
    }
}

#[test]
fn unsupported_nested_versions_match_reference_signer_errors() {
    use rsa::pkcs8::{EncodePrivateKey, LineEnding};
    let pem = support::key().to_pkcs8_pem(LineEnding::LF).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_roci"))
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .env("OCI_RESOURCE_PRINCIPAL_VERSION", "3.0")
        .env("OCI_RESOURCE_PRINCIPAL_VERSION_FOR_LEAF_RESOURCE", "2.1")
        .args([
            "iam",
            "region",
            "list",
            "--auth",
            "resource_principal",
            "--endpoint",
            "http://localhost:1",
        ])
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&result.stderr)
        .contains("resource_principal_token_endpoint must be provided"));
    for (version,expected) in [
        ("unknown","Unsupported OCI_RESOURCE_PRINCIPAL_VERSION_FOR_LEAF_RESOURCE: unknown"),
        ("2.1","InvalidResourcePrincipalArguments: Resource Id or Tenancy Id or OCI_RESOURCE_PRINCIPAL_VERSION is missing"),
        ("2.2","resource_principal_session_token_endpoint must be provided"),
    ]{
        let output=Command::new(env!("CARGO_BIN_EXE_roci"))
            .env_clear().envs(std::env::vars().filter(|(k,_)|k=="LLVM_PROFILE_FILE"))
            .env("OCI_RESOURCE_PRINCIPAL_VERSION","3.0")
            .env("OCI_RESOURCE_PRINCIPAL_VERSION_FOR_LEAF_RESOURCE",version)
            .env("OCI_RESOURCE_PRINCIPAL_RPT_ENDPOINT_FOR_LEAF_RESOURCE","http://localhost:1")
            .env("OCI_RESOURCE_PRINCIPAL_RPST_ENDPOINT_FOR_LEAF_RESOURCE","http://localhost:1")
            .env("OCI_RESOURCE_PRINCIPAL_RESOURCE_ID_FOR_LEAF_RESOURCE","child")
            .env("OCI_RESOURCE_PRINCIPAL_TENANCY_ID_FOR_LEAF_RESOURCE","tenant")
            .env("OCI_RESOURCE_PRINCIPAL_RPST_FOR_LEAF_RESOURCE","eyJhbGciOiJSUzI1NiJ9.eyJleHAiOjQxMDI0NDQ4MDB9.YWJj")
            .env("OCI_RESOURCE_PRINCIPAL_PRIVATE_PEM_FOR_LEAF_RESOURCE",pem.as_str())
            .args(["iam","region","list","--auth","resource_principal","--endpoint","http://localhost:1"])
            .output().unwrap();
        assert!(String::from_utf8_lossy(&output.stderr).contains(expected),"{output:?}");
    }
}

#[test]
fn nested_exchange_rejects_missing_or_untrusted_parent_urls() {
    use rsa::pkcs8::{EncodePrivateKey, LineEnding};
    let pem = support::key().to_pkcs8_pem(LineEnding::LF).unwrap();
    let base = "http://127.0.0.1:1";
    for (session, parent, reason) in [
        ("http://invalid.example", None, "expected an HTTPS"),
        (base, None, "resource_principal_rpt_url should be present"),
        (base, Some("invalid"), "relative URL"),
        (base, Some("http://invalid.example"), "expected an HTTPS"),
        (base, Some(base), "127.0.0.1"),
    ] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_roci"));
        cmd.env_clear()
            .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
            .env("OCI_RESOURCE_PRINCIPAL_VERSION", "3.0")
            .env("OCI_RESOURCE_PRINCIPAL_VERSION_FOR_LEAF_RESOURCE", "2.2")
            .env(
                "OCI_RESOURCE_PRINCIPAL_RPST_FOR_LEAF_RESOURCE",
                "eyJhbGciOiJSUzI1NiJ9.eyJleHAiOjQxMDI0NDQ4MDB9.YWJj",
            )
            .env(
                "OCI_RESOURCE_PRINCIPAL_PRIVATE_PEM_FOR_LEAF_RESOURCE",
                pem.as_str(),
            )
            .env(
                "OCI_RESOURCE_PRINCIPAL_RPST_ENDPOINT_FOR_PARENT_RESOURCE",
                session,
            )
            .args([
                "iam",
                "region",
                "list",
                "--auth",
                "resource_principal",
                "--endpoint",
                base,
            ]);
        if let Some(url) = parent {
            cmd.env("OCI_RESOURCE_PRINCIPAL_RPT_URL_FOR_PARENT_RESOURCE", url);
        }
        let result = cmd.output().unwrap();
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(reason),
            "{result:?}"
        );
    }
    let result = Command::new(env!("CARGO_BIN_EXE_roci"))
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .env("OCI_RESOURCE_PRINCIPAL_VERSION", "3.0")
        .env("OCI_RESOURCE_PRINCIPAL_VERSION_FOR_LEAF_RESOURCE", "1.1")
        .env("OCI_RESOURCE_PRINCIPAL_RPT_ID_FOR_LEAF_RESOURCE", "child")
        .args([
            "iam",
            "region",
            "list",
            "--auth",
            "resource_principal",
            "--endpoint",
            base,
        ])
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&result.stderr)
            .contains("resource_principal_token_endpoint must be provided"),
        "{result:?}"
    );
}

#[test]
fn nested_exchange_stops_when_a_parent_refresh_fails() {
    use rsa::pkcs8::{EncodePrivateKey, LineEnding};
    use tiny_http::{Header, Response, Server};
    let pem = support::key().to_pkcs8_pem(LineEnding::LF).unwrap();
    let token = "eyJhbGciOiJSUzI1NiJ9.eyJleHAiOjQxMDI0NDQ4MDB9.YWJj";
    let home = tempfile::tempdir().unwrap();
    let key = home.path().join("leaf.pem");
    for failure in [2, 3, 5] {
        std::fs::write(&key, pem.as_bytes()).unwrap();
        let server = Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.server_addr());
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_roci"));
        cmd.env_clear()
            .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
            .env("OCI_RESOURCE_PRINCIPAL_VERSION", "3.0")
            .env("OCI_RESOURCE_PRINCIPAL_VERSION_FOR_LEAF_RESOURCE", "2.2")
            .env("OCI_RESOURCE_PRINCIPAL_RPST_FOR_LEAF_RESOURCE", token)
            .env("OCI_RESOURCE_PRINCIPAL_PRIVATE_PEM_FOR_LEAF_RESOURCE", &key)
            .env(
                "OCI_RESOURCE_PRINCIPAL_RPT_URL_FOR_PARENT_RESOURCE",
                format!("{base}/parent"),
            )
            .env(
                "OCI_RESOURCE_PRINCIPAL_RPST_ENDPOINT_FOR_PARENT_RESOURCE",
                &base,
            )
            .args([
                "iam",
                "region",
                "list",
                "--auth",
                "resource_principal",
                "--endpoint",
                &base,
            ]);
        let child = std::thread::spawn(move || cmd.output().unwrap());
        for index in 1..=failure {
            let req = server
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
                .unwrap();
            if index == failure && failure != 2 {
                req.respond(Response::empty(403)).unwrap();
            } else if index % 2 == 1 {
                let response = Response::from_string(
                    r#"{"resourcePrincipalToken":"rpt","servicePrincipalSessionToken":"spst"}"#,
                )
                .with_header(
                    Header::from_bytes("opc-parent-rpt-url", format!("{base}/root")).unwrap(),
                );
                req.respond(response).unwrap();
            } else {
                if failure == 2 {
                    std::fs::remove_file(&key).unwrap();
                }
                req.respond(Response::from_string(
                    serde_json::json!({"token":token}).to_string(),
                ))
                .unwrap();
            }
        }
        drop(server);
        let result = child.join().unwrap();
        assert!(!result.status.success());
        assert!(result.stdout.is_empty());
    }
}

#[test]
fn nested_resource_credentials_require_a_leaf_version() {
    let output = Command::new(env!("CARGO_BIN_EXE_roci"))
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .env("OCI_RESOURCE_PRINCIPAL_VERSION", "3.0")
        .args([
            "iam",
            "region",
            "list",
            "--auth",
            "resource_principal",
            "--endpoint",
            "http://localhost:1",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr).trim(),
        "OSError: Unsupported OCI_RESOURCE_PRINCIPAL_VERSION_FOR_LEAF_RESOURCE: None"
    );
}

#[test]
fn repeated_choice_options_are_sent_as_an_array_in_input_order() {
    let case = generated_case("devops protected-branch create-or-update");
    let body: serde_json::Value =
        serde_json::from_str(&case.request.as_ref().unwrap().body).unwrap();
    assert_eq!(
        body["protectionLevels"],
        serde_json::json!(["READ_ONLY", "PULL_REQUEST_MERGE_ONLY"])
    );
    check(&case).unwrap();
}

#[test]
fn environment_credentials_override_profiles_or_replace_them_entirely() {
    use rsa::pkcs8::{EncodePrivateKey, LineEnding};
    let key = support::key().to_pkcs8_pem(LineEnding::LF).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let partial = dir.path().join("partial");
    std::fs::write(&partial,"[DEFAULT]\nregion=iad\nuser=wrong\ntenancy=test-tenancy\nfingerprint=test-fingerprint\nkey_file=~/.oci/key.pem\n").unwrap();
    let exchange =
        serde_json::from_value(serde_json::json!({"path":"/20160918/regions","reply":[]})).unwrap();
    for mode in ["inline", "file", "partial"] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_roci"));
        cmd.env_clear()
            .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
            .args(["iam", "region", "list", "--debug", "--config-file"])
            .env("OCI_CLI_USER", "test-user")
            .env("OCI_CLI_SUPPRESS_FILE_PERMISSIONS_WARNING", "True");
        if mode == "partial" {
            cmd.arg(&partial);
        } else {
            cmd.arg(dir.path().join("absent"))
                .env("OCI_CLI_TENANCY", "test-tenancy")
                .env("OCI_CLI_FINGERPRINT", "test-fingerprint");
            if mode == "inline" {
                cmd.env("OCI_CLI_KEY_CONTENT", key.as_str())
                    .env("OCI_CLI_KEY_FILE", "invalid")
                    .args(["--region", "iad"]);
            } else {
                cmd.env("OCI_CLI_KEY_FILE", "~/.oci/key.pem")
                    .env("OCI_CLI_REGION", "iad");
            }
        }
        let output = support::run(&mut cmd, &exchange).unwrap();
        assert!(output.status.success(), "{mode}: {output:?}");
        assert!(!String::from_utf8_lossy(&output.stderr).contains("PRIVATE KEY"));
    }
}

#[test]
fn malformed_inline_key_stops_before_sending_a_request() {
    let output = Command::new(env!("CARGO_BIN_EXE_roci"))
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .args([
            "iam",
            "region",
            "list",
            "--region",
            "iad",
            "--endpoint",
            "http://127.0.0.1:1",
            "--no-retry",
        ])
        .env("OCI_CLI_TENANCY", "test-tenancy")
        .env("OCI_CLI_USER", "test-user")
        .env("OCI_CLI_FINGERPRINT", "test-fingerprint")
        .env("OCI_CLI_KEY_CONTENT", "private-test-value")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(
        !error.contains("private-test-value")
            && !error.contains("environment variable")
            && !error.contains("127.0.0.1"),
        "{error}"
    );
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

#[test]
fn custom_queue_matches_all_unregistered_leaves() {
    use std::collections::{BTreeMap, BTreeSet};
    let operations: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(include_str!("../data/operations.json")).unwrap();
    let mut done: BTreeSet<_> = operations.keys().map(String::as_str).collect();
    done.extend(
        include_str!("../data/generated.tsv")
            .lines()
            .map(|line| line.split_once('\t').unwrap().0),
    );
    for command in error_only_routes() {
        done.insert(command);
    }
    let mut pending = BTreeSet::new();
    for row in include_str!("../data/inventory.tsv").lines().skip(1) {
        let (name, metadata) = row.split_once('\t').unwrap();
        if !done.contains(name) {
            assert!(
                metadata.starts_with("custom\t"),
                "unregistered generated command {name}"
            );
            pending.insert(name);
        }
    }
    let mut groups = BTreeMap::new();
    let mut previous = usize::MAX;
    for line in include_str!("../data/custom.tsv").lines().skip(1) {
        let fields: Vec<_> = line.split('\t').collect();
        let count = fields[0].parse::<usize>().unwrap();
        assert!(count <= previous);
        previous = count;
        assert!(
            pending.remove(fields[2]),
            "unexpected or duplicate queue entry {}",
            fields[2]
        );
        let delegates: Vec<[String; 6]> = serde_json::from_str(fields[3]).unwrap();
        assert_eq!(fields[1].starts_with("delegate:"), delegates.len() == 1);
        let counts = groups.entry(fields[1]).or_insert((count, 0));
        assert_eq!(counts.0, count);
        counts.1 += 1;
    }
    assert!(pending.is_empty(), "{} missing entries", pending.len());
    assert!(groups.values().all(|(expected, actual)| expected == actual));
}

#[test]
fn delegated_operations_bind_the_public_options() {
    let delegates: std::collections::BTreeSet<_> =
        include_str!("../data/custom-routes.txt").lines().collect();
    let registry: std::collections::BTreeSet<_> = include_str!("../data/generated.tsv")
        .lines()
        .map(|line| line.split_once('\t').unwrap().0)
        .collect();
    let custom: std::collections::BTreeSet<_> = include_str!("../data/inventory.tsv")
        .lines()
        .filter_map(|line| {
            let (name, metadata) = line.split_once('\t').unwrap();
            (metadata.starts_with("custom\t") && registry.contains(name)).then_some(name)
        })
        .collect();
    assert_eq!(custom, delegates);
    assert!(delegates.contains("audit config update"));
    assert!(delegates.contains("dbtools connection create-postgresql"));
    assert!(delegates.contains("artifacts repository list"));
    let name = "apm-synthetics dedicated-vantage-point create-with-oracle-rm-stack";
    assert!(delegates.contains(name));
    let (_, record) = include_str!("../data/generated.tsv")
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .find(|(key, _)| *key == name)
        .unwrap();
    let op: serde_json::Value = serde_json::from_str(record).unwrap();
    let fields = op["body"].as_array().unwrap();
    assert!(fields.contains(&serde_json::json!(["region", "dvp_region", "str"])));
    assert!(fields.contains(&serde_json::json!([
        "dvpStackDetails.dvpStackType",
        "ORACLE_RM_STACK",
        "literal"
    ])));
}

#[test]
fn wrapper_flags_override_the_inverted_defaults() {
    let name = "devops deploy-stage update-oke-helm-chart-stage";
    let mut case: Case = include_str!("generated.tsv")
        .lines()
        .filter_map(|s| s.split_once('\t'))
        .find_map(|(key, data)| (key == name).then(|| serde_json::from_str(data).unwrap()))
        .expect("missing chart wrapper");
    case.argv.extend(
        "--no-hooks true --render-subchart-notes true --wait-helm true"
            .split_whitespace()
            .map(str::to_owned),
    );
    let req = case.request.as_mut().unwrap();
    req.body = r#"{"displayName": "example1", "areHooksEnabled": false, "shouldSkipRenderSubchartNotes": false, "shouldNotWait": false, "deployStageType": "OKE_HELM_CHART_DEPLOYMENT"}"#.into();
    check(&case).unwrap();
}

#[test]
fn bulk_upload_file_is_parsed_before_dispatch() {
    let home = tempfile::tempdir().unwrap();
    let input = home.path().join("input.json");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_roci"));
    cmd.env_clear().envs(std::env::vars().filter(|(k,_)|k=="LLVM_PROFILE_FILE"))
        .args("network-firewall address-list bulk-upload --network-firewall-policy-id example0 --bulk-upload-address-lists-details".split_whitespace())
        .arg(format!("file://{}",input.display()));
    std::fs::write(&input, "not json").unwrap();
    let out = cmd.output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr)
        .starts_with("Parameter 'bulk_upload_address_lists_details' must be in JSON format."));
    std::fs::write(&input, r#"{"items":[{"name":"example","addresses":[]}]}"#).unwrap();
    let exchange=serde_json::from_value(serde_json::json!({
        "path":"/20230501/networkFirewallPolicies/example0/addressLists/actions/bulkUpload",
        "method":"POST","body":r#"{"items": [{"name": "example", "addresses": []}]}"#,"reply":"example"
    })).unwrap();
    let out = support::run(&mut cmd, &exchange).unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(out.stdout.is_empty() && out.stderr.is_empty());
}

#[test]
fn missing_certificate_prevents_upload() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("absent");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_roci"));
    cmd.env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .env("HOME", home.path())
        .args([
            "api-gateway",
            "certificate",
            "create",
            "--compartment-id",
            "test",
            "--private-key-file",
        ])
        .arg(&path)
        .arg("--certificate-file")
        .arg(&path);
    let out = cmd.output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(out.stdout.is_empty() && !out.stderr.is_empty());
}

#[test]
fn cluster_and_node_pool_nested_options() {
    for (key, extra, body) in [
        (
            "ce cluster create",
            r#"--endpoint-subnet-id subnet --endpoint-nsg-ids ["group"] --dashboard-enabled true --pods-cidr 10.0.0.0/16"#,
            r#"{"name": "example0", "compartmentId": "example1", "vcnId": "example2", "kubernetesVersion": "example3", "endpointConfig": {"subnetId": "subnet", "nsgIds": ["group"]}, "options": {"addOns": {"isKubernetesDashboardEnabled": true}, "kubernetesNetworkConfig": {"podsCidr": "10.0.0.0/16"}}}"#,
        ),
        (
            "ce node-pool update",
            r#"--size 3 --nsg-ids ["group"]"#,
            r#"{"nodeConfigDetails": {"size": 3, "nsgIds": ["group"]}}"#,
        ),
    ] {
        let mut case = generated_case(key);
        case.argv
            .extend(extra.split_whitespace().map(str::to_owned));
        case.request.as_mut().unwrap().body = body.to_owned();
        check(&case).unwrap();
    }
    let mut case = generated_case("ce node-pool update");
    case.argv.extend(["--max-pods-per-node".into(), "3".into()]);
    case.request = None;
    case.stdout.clear();
    case.exit_code = 1;
    case.stderr =
        "UsageError: Cannot specify --max-pods-per-node without --pod-subnet-ids\n".into();
    check(&case).unwrap();
}

#[test]
fn firewall_rule_projection() {
    let mut case = generated_case("network-firewall nat-rule update");
    let index = case
        .argv
        .iter()
        .position(|a| a == "--nat-rule-details")
        .unwrap()
        + 1;
    case.argv[index] =
        r#"{"condition":{},"action":"INSPECT","position":null,"description":"ignored"}"#.into();
    case.request.as_mut().unwrap().body =
        r#"{"condition": {}, "action": "INSPECT", "type": "NATV4"}"#.into();
    check(&case).unwrap();
    case.argv[index] = "bad".into();
    case.request = None;
    case.stdout.clear();
    case.exit_code = 1;
    case.stderr = "Parameter 'nat_rule_details' must be in JSON format.\nFor help with formatting JSON input see our documentation here: https://docs.cloud.oracle.com/iaas/Content/API/SDKDocs/cliusing.htm#ManagingCLIInputandOutput\n".into();
    check(&case).unwrap();
}

#[test]
fn api_key_upload_sources() {
    let mut case = generated_case("iam user api-key upload");
    let key = case.files.remove("fixture-key_file").unwrap();
    let flag = case.argv.iter().position(|a| a == "--key-file").unwrap();
    case.argv.truncate(flag + 1);
    case.argv.push("-".into());
    case.stdin = Some(key.clone());
    check(&case).unwrap();
    case.stdin = None;
    case.argv.truncate(flag);
    case.argv.extend(["--key".into(), key]);
    check(&case).unwrap();

    case.request = None;
    case.stdout.clear();
    case.exit_code = 1;
    case.argv.extend(["--key-file".into(), "-".into()]);
    case.stderr = "Usage: oci iam user api-key upload [OPTIONS]\n\nError: Cannot specify both --key and --key-file.\n".into();
    check(&case).unwrap();
    case.argv.truncate(flag);
    case.stderr = "Usage: oci iam user api-key upload [OPTIONS]\n\nError: Must specify either --key or --key-file.\n".into();
    check(&case).unwrap();
}

#[test]
fn deployment_credentials_and_maintenance() {
    for (action, flags, expected) in [
        ("create", "--deployment-name D --credential-store IAM --identity-domain-id id --ogg-version version --maintenance-window-day MONDAY --maintenance-window-start-hour 5", r#"{"displayName": "example0", "compartmentId": "example1", "subnetId": "example2", "oggData": {"deploymentName": "D", "credentialStore": "IAM", "identityDomainId": "id", "oggVersion": "version"}, "maintenanceWindow": {"day": "MONDAY", "startHour": "5"}}"#),
        ("update", "--credential-store GOLDENGATE --admin-username me --admin-password test", r#"{"displayName": "example1", "oggData": {"adminUsername": "me", "adminPassword": "test"}}"#),
        ("update", "--credential-store IAM --identity-domain-id id",r#"{"displayName": "example1", "oggData": {"identityDomainId": "id"}}"#),
        ("update", "",r#"{"displayName": "example1", "oggData": {}}"#),
        ("create", "", "Usage: oci goldengate deployment create [OPTIONS]\n\nError: Missing option(s) --deployment-name.\n"),
        ("create", "--deployment-name D","UsageError: --admin-username is required if using GOLDENGATE credential store.\n"),
        ("create", "--deployment-name D --admin-username me","UsageError: Either --password-secret-id or --admin-password is required if using GOLDENGATE credential store.\n"),
        ("update","--credential-store IAM","UsageError: --identity-domain-id is required if using IAM credential store.\n"),
        ("update","--admin-password test","UsageError: --credential-store is required if changing admin username, password secret ID, admin password or identity domain ID.\n"),
    ] {
        let mut case = generated_case(&format!("goldengate deployment {action}"));
        case.files.clear();
        let end = case.argv.iter().position(|a| a == "--certificate-file").unwrap();
        case.argv.truncate(end);
        case.argv.extend(flags.split_whitespace().map(str::to_owned));
        if action == "update" { case.argv.push("--force".into()); }
        if expected.starts_with('{') {
            case.request.as_mut().unwrap().body = expected.into();
        } else {
            case.request = None;
            case.exit_code = 1;
            case.stdout.clear();
            case.stderr = expected.into();
        }
        check(&case).unwrap();
    }
}

#[test]
fn migration_wallet_and_ssh_key() {
    let mut case = generated_case("database-migration connection create-oracle-connection");
    case.files.clear();
    let end = case.argv.iter().position(|a| a == "--sshkey-file").unwrap();
    case.argv.truncate(end);
    case.argv.extend([
        "--wallet".into(),
        "wallet.bin".into(),
        "--ssh-key".into(),
        "inline".into(),
    ]);
    case.files
        .insert("wallet.bin".into(), "example wallet\n".into());
    case.request.as_mut().unwrap().body = r#"{"displayName": "example0", "compartmentId": "example1", "vaultId": "example2", "keyId": "example3", "username": "example4", "password": "example5", "technologyType": "ORACLE_DATABASE", "wallet": "ZXhhbXBsZSB3YWxsZXQK", "sshKey": "inline", "connectionType": "ORACLE"}"#.into();
    check(&case).unwrap();
    case.argv.truncate(end + 1);
    case.argv.push("d2FsbGV0".into());
    case.files.clear();
    case.request.as_mut().unwrap().body = r#"{"displayName": "example0", "compartmentId": "example1", "vaultId": "example2", "keyId": "example3", "username": "example4", "password": "example5", "technologyType": "ORACLE_DATABASE", "wallet": "d2FsbGV0", "connectionType": "ORACLE"}"#.into();
    check(&case).unwrap();
    case.argv.extend([
        "--sshkey-file".into(),
        "-".into(),
        "--ssh-key".into(),
        "inline".into(),
    ]);
    case.request = None;
    case.exit_code = 1;
    case.stdout.clear();
    case.stderr = "Usage: oci database-migration connection create-oracle-connection \n           [OPTIONS]\n\nError: Cannot specify both --sshkey-file and --ssh-key.\n".into();
    check(&case).unwrap();
}

#[test]
fn firewall_type_dispatch() {
    for (entity, first, second) in [
        ("application", "ICMP", "ICMP_V6"),
        ("service", "TCP_SERVICE", "UDP_SERVICE"),
        (
            "decryption-profile",
            "SSL_FORWARD_PROXY",
            "SSL_INBOUND_INSPECTION",
        ),
    ] {
        for action in ["create", "update"] {
            let mut case = generated_case(&format!("network-firewall {entity} {action}"));
            let details = case
                .argv
                .iter()
                .position(|s| s.ends_with("-details"))
                .unwrap()
                + 1;
            let index = case.argv.iter().position(|s| s == "--type").unwrap() + 1;
            case.argv[index] = second.into();
            case.argv[details] = case.argv[details].replace(first, second);
            let req = case.request.as_mut().unwrap();
            if entity != "application" || action != "create" {
                req.body = req
                    .body
                    .replace(first, second)
                    .replace(r#""isExpiredCertificateBlocked": false, "#, "");
            }
            check(&case).unwrap();
            case.argv[index] = first.into();
            case.request = None;
            case.exit_code = 1;
            case.stdout.clear();
            case.stderr = format!("ValueError: type from {entity}-details doesn't match with type provided as parameter\n");
            check(&case).unwrap();
        }
    }
}

#[test]
fn firewall_service_replacement() {
    let mut case = generated_case("network-firewall service update");
    let d = case
        .argv
        .iter()
        .position(|s| s == "--service-details")
        .unwrap()
        + 1;
    case.argv[d] = r#"{"type":"TCP","portRanges":[{"minimumPort":1,"maximumPort":2}]}"#.into();
    let prompt = "WARNING: Updates to port-ranges will replace any existing values. Are you sure you want to continue? [y/N]: ";
    case.stdin = Some("y\n".into());
    case.stdout.insert_str(0, prompt);
    case.request.as_mut().unwrap().body =
        r#"{"portRanges": [{"minimumPort": 1, "maximumPort": 2}], "type": "TCP_SERVICE"}"#.into();
    check(&case).unwrap();
    case.stdin = Some("n\n".into());
    case.request = None;
    case.stdout = prompt.into();
    case.stderr = "Abort: \n".into();
    case.exit_code = 1;
    check(&case).unwrap();
    case.argv[d] = r#"{"portRanges":[]}"#.into();
    case.stdout.clear();
    case.stderr = "KeyError: 'type'\n".into();
    check(&case).unwrap();
}

#[test]
fn firewall_service_type_from_details() {
    let mut case = generated_case("network-firewall service create");
    let t = case.argv.iter().position(|s| s == "--type").unwrap();
    case.argv.drain(t..t + 2);
    let d = case
        .argv
        .iter()
        .position(|s| s == "--service-details")
        .unwrap()
        + 1;
    case.argv[d] = case.argv[d].replace("TCP_SERVICE", "UDP");
    let req = case.request.as_mut().unwrap();
    req.body = req.body.replace("TCP_SERVICE", "UDP_SERVICE");
    check(&case).unwrap();
    case.request = None;
    case.stdout.clear();
    case.exit_code = 1;
    case.argv[d] = "{}".into();
    case.stderr = "ValueError: Unknown service type: None\n".into();
    check(&case).unwrap();
    case.argv[d] = "bad".into();
    case.stderr = "Parameter 'service_details' must be in JSON format.\nFor help with formatting JSON input see our documentation here: https://docs.cloud.oracle.com/iaas/Content/API/SDKDocs/cliusing.htm#ManagingCLIInputandOutput\n".into();
    check(&case).unwrap();
    for (value, kind) in [
        ("[]", "list"),
        ("null", "NoneType"),
        ("true", "bool"),
        ("1.5", "float"),
        ("1", "int"),
        (r#""s""#, "str"),
    ] {
        case.argv[d] = value.into();
        case.stderr = format!("AttributeError: '{kind}' object has no attribute 'get'\n");
        check(&case).unwrap();
    }
}

#[test]
fn rover_resource_ids_and_cancellation() {
    for group in ["node", "standalone-cluster", "station-cluster"] {
        let mut case = generated_case(&format!("rover {group} show"));
        let flag = if group == "node" {
            "--node-id"
        } else {
            "--cluster-id"
        };
        *case.argv.last_mut().unwrap() = "  ".into();
        case.request = None;
        case.exit_code = 1;
        case.stdout.clear();
        case.stderr =
            format!("UsageError: Parameter {flag} cannot be whitespace or empty string\n");
        check(&case).unwrap();

        let mut case = generated_case(&format!("rover {group} delete"));
        assert_eq!(case.argv.pop().as_deref(), Some("--force"));
        case.request = None;
        case.exit_code = 1;
        case.stdin = Some("n\n".into());
        case.stdout = "Are you sure you want to delete this resource? [y/N]: ".into();
        case.stderr = "Abort: \n".into();
        check(&case).unwrap();
    }
}

#[test]
fn rover_node_key_response() {
    let mut case = generated_case("rover node get-encryption-key");
    case.request.as_mut().unwrap().reply = serde_json::json!({"encryptionKey":"synthetic"});
    case.stdout = "{\n  \"data\": {\n    \"encryption-key\": \"synthetic\"\n  }\n}\n".into();
    check(&case).unwrap();
}

#[test]
fn rover_certificate_export() {
    let mut case = generated_case("rover node get-certificate");
    let request = case.request.as_mut().unwrap();
    request.reply = serde_json::json!({"certificate":"test\ncertificate\n"});
    case.outputs.insert(
        "certificate.pem".into(),
        "certificatetest\ncertificate\n".into(),
    );
    check(&case).unwrap();
    case.outputs.clear();
    *case.argv.last_mut().unwrap() = " ".into();
    case.request = None;
    case.exit_code = 1;
    case.stderr =
        "UsageError: Parameter --output-file-path cannot be whitespace or empty string\n".into();
    check(&case).unwrap();
}

#[test]
fn rover_export_rejects_directory() {
    let mut case = generated_case("rover station-cluster get-certificate");
    let dest = tempfile::tempdir().unwrap();
    case.argv.pop();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_roci"));
    cmd.env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .args(case.argv)
        .arg(dest.path());
    let out = support::run(&mut cmd, &case.request.unwrap()).unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty() && !out.stderr.is_empty());
    assert!(dest.path().is_dir());
}

#[test]
fn log_analytics_binary_uploads() {
    use std::io::{Seek, Write};
    let bytes = [0, 255, 1, 10];
    for key in [
        "log-analytics content-import import-custom-content",
        "log-analytics lookup append-data",
        "log-analytics lookup register-lookup",
        "log-analytics lookup update-data",
    ] {
        let mut case = generated_case(key);
        let mut request = case.request.take().unwrap();
        request.body_bytes = Some(bytes.to_vec());
        assert_eq!(case.argv.pop().as_deref(), Some("fixture-file"));
        let mut input = tempfile::NamedTempFile::new().unwrap();
        input.write_all(&bytes).unwrap();
        for stdin in [true, false] {
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_roci"));
            cmd.env_clear()
                .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
                .args(&case.argv);
            if stdin {
                input.rewind().unwrap();
                cmd.arg("-").stdin(input.reopen().unwrap());
            } else {
                cmd.arg(input.path());
            }
            let out = support::run(&mut cmd, &request).unwrap();
            assert!(out.status.success(), "{out:?}");
            assert_eq!(out.stdout, case.stdout.as_bytes());
            assert!(out.stderr.is_empty());
        }
    }
}

#[test]
fn log_analytics_missing_input() {
    let dir = tempfile::tempdir().unwrap();
    let mut case = generated_case("log-analytics lookup append-data");
    case.argv.pop();
    let out = Command::new(env!("CARGO_BIN_EXE_roci"))
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .env("HOME", dir.path())
        .args(case.argv)
        .arg(dir.path().join("missing"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(out.stdout.is_empty() && !out.stderr.is_empty());
}

#[test]
fn binary_file_upload_content_type() {
    for key in [
        "data-science job create-job-artifact",
        "data-science model create-model-artifact",
        "data-science pipeline create-step-artifact",
        "artifacts generic artifact upload-by-path",
        "data-science ml-app-implementation upload-package",
        "log-analytics entity upload-discovery-data",
        "log-analytics upload upload-log-events-file",
        "log-analytics upload upload-log-file",
    ] {
        let mut case = generated_case(key);
        let mut request = case.request.take().unwrap();
        let bytes = [0, 255, 2, 0, 128];
        request.body_bytes = Some(bytes.to_vec());
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), bytes).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
        command
            .env_clear()
            .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"));
        for arg in &case.argv {
            if case.files.contains_key(arg) {
                command.arg(file.path());
            } else {
                command.arg(arg);
            }
        }
        let out = support::run(&mut command, &request).unwrap();
        assert!(out.status.success(), "{out:?}");
        assert_eq!(out.stdout, case.stdout.as_bytes());
        assert!(out.stderr.is_empty());
    }
}

#[test]
fn artifact_dash_is_a_filename() {
    let dir = tempfile::tempdir().unwrap();
    let mut case = generated_case("artifacts generic artifact upload-by-path");
    *case.argv.last_mut().unwrap() = "-".into();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_roci"));
    cmd.current_dir(dir.path())
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .args(case.argv);
    let req = case.request.unwrap();
    std::fs::write(dir.path().join("-"), &req.body).unwrap();
    let out = support::run(&mut cmd, &req).unwrap();
    assert!(out.status.success(), "{out:?}");
}

#[test]
fn sandbox_write_text_or_local_file() {
    let mut case = generated_case("generative-ai-sandbox sandbox-file write");
    case.files.clear();
    let end = case.argv.iter().position(|s| s == "--local-file").unwrap();
    case.argv.truncate(end);
    for value in ["hello λ", "", "-"] {
        case.argv.extend(["--file".into(), value.into()]);
        case.request.as_mut().unwrap().body = value.into();
        check(&case).unwrap();
        case.argv.truncate(end);
    }
    case.request = None;
    case.exit_code = 1;
    case.stdout.clear();
    case.stderr = "UsageError: Specify exactly one of --file or --local-file\n".into();
    check(&case).unwrap();
    case.argv.extend([
        "--file".into(),
        "a".into(),
        "--local-file".into(),
        "-".into(),
    ]);
    check(&case).unwrap();
}

#[test]
fn upload_names_and_standard_input() {
    let mut case = generated_case("opsi awr-hub-objects put");
    let content = case.files.remove("fixture-file").unwrap();
    *case.argv.last_mut().unwrap() = "-".into();
    case.stdin = Some(content);
    case.argv.extend(["--name".into(), "fixture-file".into()]);
    check(&case).unwrap();
    case.argv.pop();
    case.argv.pop();
    case.request = None;
    case.exit_code = 1;
    case.stdout.clear();
    case.stderr =
        "UsageError: Option \"--name\" must be provided when reading object from stdin\n".into();
    check(&case).unwrap();
}

#[test]
fn support_attachment_from_stdin() {
    let mut case = generated_case("support incident put-attachment");
    case.stdin = case.files.remove("fixture-file");
    *case.argv.last_mut().unwrap() = "-".into();
    case.request.as_mut().unwrap().path = "/20181231/v2/incidents/example0/attachment?attachmentName=%3Cstdin%3E&compartmentId=example1&isRestrictedFlag=true".into();
    check(&case).unwrap();
}

#[test]
fn apm_literal_file_body() {
    let mut case = generated_case("apm-config data-file put");
    let text = "literal/path/λ.txt";
    *case.argv.last_mut().unwrap() = text.into();
    case.request.as_mut().unwrap().body = text.into();
    check(&case).unwrap();
}

#[test]
fn terraform_state_file_errors() {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join("empty"), []).unwrap();
    for (raw, msg) in [
        ("~/missing", "tf state file does not exist"),
        ("${STATE_DIR}", "tf state must be a file."),
        (
            "$STATE_DIR/empty",
            "Internal error: Unable to generate encoded tf state",
        ),
        ("~/${UNKNOWN}/$MISSING", "tf state file does not exist"),
    ] {
        let mut case = generated_case("resource-manager job create-import-tf-state-job");
        *case.argv.last_mut().unwrap() = raw.into();
        let out = Command::new(env!("CARGO_BIN_EXE_roci"))
            .env_clear()
            .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
            .env("HOME", home.path())
            .env("STATE_DIR", home.path())
            .args(case.argv)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert!(out.stdout.is_empty());
        assert_eq!(
            String::from_utf8(out.stderr).unwrap(),
            format!("{msg}\nAbort: \n")
        );
    }
}

#[test]
fn terraform_state_without_home() {
    let mut case = generated_case("resource-manager job create-import-tf-state-job");
    case.files.clear();
    *case.argv.last_mut().unwrap() = "~/absent\u{0024}UNSET".into();
    case.request = None;
    case.exit_code = 1;
    case.stdout.clear();
    case.stderr = "tf state file does not exist\nAbort: \n".into();
    check(&case).unwrap();
}

#[test]
fn vault_secret_generation() {
    let mut case = generated_case("vault secret create-base64");
    let start = case
        .argv
        .iter()
        .position(|arg| arg == "--secret-content-content")
        .unwrap();
    case.argv.truncate(start);
    case.argv.extend(
        [
            "--enable-auto-generation",
            "true",
            "--secret-generation-context",
            r#"{"generationType":"BYTES"}"#,
        ]
        .map(str::to_owned),
    );
    case.request.as_mut().unwrap().body=r#"{"secretContent": {"contentType": "BASE64"}, "compartmentId": "example0", "keyId": "example1", "secretName": "example2", "vaultId": "example3", "secretGenerationContext": {"generationType": "BYTES"}, "enableAutoGeneration": true}"#.into();
    check(&case).unwrap();
    case.request = None;
    case.exit_code = 1;
    case.stdout.clear();
    for (flags,error) in [
        ("","Must specify either --secret-content-content or set --enable-auto-generation to true."),
        ("--enable-auto-generation true","Must specify --secret-generation-context with --enable-auto-generation set to true."),
        ("--enable-auto-generation true --secret-content-content YQ==","Cannot specify both --secret-content-content and set --enable-auto-generation to true at the same time"),
    ] {
        case.argv.truncate(start);
        case.argv.extend(flags.split_whitespace().map(str::to_owned));
        case.stderr=format!("UsageError: {error}\n");
        check(&case).unwrap();
    }
}

#[test]
fn iam_tag_state_and_group_parameters() {
    for action in ["retire", "reactivate"] {
        let mut case = generated_case(&format!("iam tag {action}"));
        let i = case.argv.iter().position(|a| a == "--tag-name").unwrap() + 1;
        case.argv[i] = " ".into();
        case.request = None;
        case.exit_code = 1;
        case.stdout.clear();
        case.stderr =
            "UsageError: Parameter --tag-name cannot be whitespace or empty string\n".into();
        check(&case).unwrap();
    }
    let mut case = generated_case("iam group add-user");
    let i = case.argv.iter().position(|a| a == "--group-id").unwrap();
    case.argv.drain(i..i + 2);
    case.request = None;
    case.exit_code = 1;
    case.stdout.clear();
    case.stderr =
        "Usage: oci iam group add-user [OPTIONS]\n\nError: Missing option(s) --group-id.\n".into();
    check(&case).unwrap();
}

#[test]
fn sdk_callback_requests() {
    for key in ["bv backup copy", "bv boot-volume-backup copy"] {
        let mut case = generated_case(key);
        let region = case
            .argv
            .iter()
            .position(|arg| arg == "--destination-region")
            .unwrap()
            + 1;
        case.argv[region] = "us-phoenix-1".into();
        case.argv.extend([
            "--display-name".into(),
            "test".into(),
            "--kms-key-id".into(),
            "example-key".into(),
        ]);
        case.argv
            .extend(["--opc-request-id".into(), "callback-case".into()]);
        let request = case.request.as_mut().unwrap();
        request.request_id = Some("callback-case".into());
        request.body = r#"{"destinationRegion": "us-phoenix-1", "displayName": "test", "kmsKeyId": "example-key"}"#.into();
        check(&case).unwrap();
    }

    let mut case = generated_case("generative-ai-data enrichment-jobs cancel");
    case.argv
        .extend(["--opc-request-id".into(), "callback-case".into()]);
    let request = case.request.as_mut().unwrap();
    request.request_id = Some("callback-case".into());
    request.reply = serde_json::json!({});
    check(&case).unwrap();

    let mut case = generated_case("db system patch");
    case.argv
        .extend(["--is-older-version-acknowledged".into(), "false".into()]);
    case.request.as_mut().unwrap().body =
        r#"{"version": {"patchId": "example2", "isOlderVersionAcknowledged": false, "action": "APPLY"}}"#.into();
    check(&case).unwrap();

    let mut case = generated_case("iam tag-namespace update");
    case.argv.extend([
        "--description".into(),
        "test".into(),
        "--freeform-tags".into(),
        r#"{"a":"b"}"#.into(),
        "--defined-tags".into(),
        r#"{"ns":{"a":"b"}}"#.into(),
    ]);
    case.request.as_mut().unwrap().body =
        r#"{"description": "test", "freeformTags": {"a": "b"}, "definedTags": {"ns": {"a": "b"}}}"#
            .into();
    check(&case).unwrap();
}

#[test]
fn sdk_callback_blank_identifiers_are_usage_errors() {
    for (key, flag) in [
        ("bv backup copy", "--volume-backup-id"),
        ("bv boot-volume-backup copy", "--boot-volume-backup-id"),
        (
            "generative-ai-data enrichment-jobs cancel",
            "--semantic-store-id",
        ),
        ("generative-ai-data enrichment-jobs cancel", "--job-id"),
        ("iam tag-namespace update", "--tag-namespace-id"),
    ] {
        let mut case = generated_case(key);
        let index = case.argv.iter().position(|arg| arg == flag).unwrap() + 1;
        case.argv[index] = " ".into();
        case.request = None;
        case.exit_code = 1;
        case.stdout =
            format!("UsageError: Parameter {flag} cannot be whitespace or empty string\n");
        case.stderr.clear();
        check(&case).unwrap();
    }
}

#[test]
fn backup_copy_rejects_an_invalid_destination_before_transport() {
    let mut case = generated_case("bv backup copy");
    let index = case
        .argv
        .iter()
        .position(|arg| arg == "--destination-region")
        .unwrap()
        + 1;
    case.argv[index] = "invalid/domain".into();
    case.request = None;
    case.exit_code = 1;
    case.stdout.clear();
    case.stderr = "invalid region\n".into();
    check(&case).unwrap();
}

fn error_only_routes() -> impl Iterator<Item = &'static str> {
    include_str!("../data/error-only.tsv")
        .lines()
        .map(|line| line.split_once('\t').unwrap().0)
}

#[test]
fn cloud_bridge_callback_failures() {
    for input in [
        include_str!("cases/cloud-bridge-discovery-asset-source-create.json"),
        include_str!("cases/cloud-bridge-discovery-asset-source-update.json"),
    ] {
        let cases: Vec<Case> = serde_json::from_str(input).unwrap();
        for case in cases {
            check(&case).unwrap();
        }
    }
}

#[test]
fn data_guard_nested_details() {
    for (variant,flags,fields) in [
        ("from-existing-vm-cluster","--hsm-password synthetic",r#", "sourceEncryptionKeyLocationDetails": {"hsmPassword": "synthetic", "providerType": "EXTERNAL"}}"#),
        ("with-new-db-system","--is-health-monitoring-enabled true --is-diagnostics-events-enabled false --fault-domains []",r#", "faultDomains": [], "dataCollectionOptions": {"isDiagnosticsEventsEnabled": false, "isHealthMonitoringEnabled": true}}"#),
    ]{
        let mut case=generated_case(&format!("db data-guard-association create {variant}"));
        case.argv.extend(flags.split_whitespace().map(str::to_owned));
        let body=&mut case.request.as_mut().unwrap().body;
        assert_eq!(body.pop(),Some('}'));
        body.push_str(fields);
        check(&case).unwrap();
    }
    let mut case = generated_case("db data-guard-association create with-new-db-system");
    case.argv.extend(["--fault-domains".into(), "bad".into()]);
    case.request = None;
    case.exit_code = 1;
    case.stdout.clear();
    case.stderr="Parameter 'fault_domains' must be in JSON format.\nFor help with formatting JSON input see our documentation here: https://docs.cloud.oracle.com/iaas/Content/API/SDKDocs/cliusing.htm#ManagingCLIInputandOutput\n".into();
    check(&case).unwrap();
}

#[test]
fn prediction_input() {
    let mut case = generated_case("model-deployment inference-result predict");
    case.argv
        .extend(["--opc-request-id".into(), "prediction-case".into()]);
    case.request.as_mut().unwrap().request_id = Some("prediction-case".into());
    check(&case).unwrap();

    let input = case
        .argv
        .iter()
        .position(|arg| arg == "--request-body")
        .unwrap()
        + 1;
    for (value, body) in [
        ("   ", ""),
        ("null", ""),
        (r#""hello""#, "hello"),
        ("false", "false"),
    ] {
        case.argv[input] = value.into();
        case.request.as_mut().unwrap().body = body.into();
        check(&case).unwrap();
    }

    let id = case
        .argv
        .iter()
        .position(|arg| arg == "--model-deployment-id")
        .unwrap()
        + 1;
    case.argv[input] = "bad".into();
    case.request = None;
    case.exit_code = 1;
    case.stdout.clear();
    case.stderr = "Parameter 'request_body' must be in JSON format.\nFor help with formatting JSON input see our documentation here: https://docs.cloud.oracle.com/iaas/Content/API/SDKDocs/cliusing.htm#ManagingCLIInputandOutput\n".into();
    check(&case).unwrap();
    case.argv[id] = " ".into();
    case.argv[input] = "{}".into();
    case.stdout =
        "UsageError: Parameter --model-deployment-id cannot be whitespace or empty string\n".into();
    case.stderr.clear();
    check(&case).unwrap();
}

#[test]
fn streamed_prediction_writes_a_file_and_reports_progress() {
    let mut case = generated_case("model-deployment inference-result predict-with-response-stream");
    let file = case.argv.iter().position(|arg| arg == "--file").unwrap() + 1;
    case.argv[file] = "stream.out".into();
    case.stdout_bytes = None;
    for (body, stdout) in [("sample\n", "Downloading file\n"), ("", "")] {
        case.request.as_mut().unwrap().binary = Some(body.as_bytes().to_vec());
        case.outputs.insert("stream.out".into(), body.into());
        case.stdout = stdout.into();
        check(&case).unwrap();
    }
}

#[test]
fn compute_image_transfer_requests() {
    let mut case = generated_case("compute image export to-object");
    case.argv.extend([
        "--export-format".into(),
        "QCOW2".into(),
        "--if-match".into(),
        "test-etag".into(),
    ]);
    let request = case.request.as_mut().unwrap();
    request.body = r#"{"destinationType": "objectStorageTuple", "namespaceName": "example1", "bucketName": "example2", "objectName": "example3", "exportFormat": "QCOW2"}"#.into();
    request
        .headers
        .insert("if-match".into(), "test-etag".into());
    check(&case).unwrap();

    let mut case = generated_case("compute image import from-object-uri");
    case.argv.extend([
        "--display-name".into(),
        "new".into(),
        "--operating-system".into(),
        "demo".into(),
        "--freeform-tags".into(),
        r#"{"key":"value"}"#.into(),
    ]);
    case.request.as_mut().unwrap().body = r#"{"compartmentId": "example0", "imageSourceDetails": {"sourceType": "objectStorageUri", "sourceUri": "example1", "operatingSystem": "demo"}, "displayName": "new", "freeformTags": {"key": "value"}}"#.into();
    check(&case).unwrap();
}

#[test]
fn compute_image_transfer_input_errors() {
    let mut case = generated_case("compute image export to-object-uri");
    let uri = case.argv.iter().position(|arg| arg == "--uri").unwrap();
    case.argv.drain(uri..uri + 2);
    case.request = None;
    case.exit_code = 1;
    case.stdout = "Usage: oci compute image export to-object-uri [OPTIONS]\n\nError: Missing option(s) --uri.\n".into();
    check(&case).unwrap();

    let mut case = generated_case("compute image export to-object");
    case.argv.truncate(4);
    case.request = None;
    case.exit_code = 1;
    case.stdout = "Usage: oci compute image export to-object [OPTIONS]\n\nError: Missing option(s) --image-id, --namespace, --bucket-name, --name.\n".into();
    check(&case).unwrap();

    let mut case = generated_case("compute image import from-object");
    case.argv.extend(["--defined-tags".into(), "bad".into()]);
    case.request = None;
    case.exit_code = 1;
    case.stdout = "Parameter 'defined_tags' must be in JSON format.\nFor help with formatting JSON input see our documentation here: https://docs.cloud.oracle.com/iaas/Content/API/SDKDocs/cliusing.htm#ManagingCLIInputandOutput\n".into();
    check(&case).unwrap();
}

#[test]
fn function_creation_binds_container_and_concurrency_settings() {
    let mut case = generated_case("fn function create container-function");
    case.argv.extend([
        "--image-digest".into(),
        "sha256:example".into(),
        "--provisioned-concurrency".into(),
        r#"{"strategy":"CONSTANT","count":2}"#.into(),
    ]);
    case.request.as_mut().unwrap().body = r#"{"displayName": "example0", "applicationId": "example1", "sourceDetails": {"sourceType": "CONTAINER_IMAGE", "image": "example3", "imageDigest": "sha256:example"}, "memoryInMBs": 12, "provisionedConcurrencyConfig": {"strategy": "CONSTANT", "count": 2}}"#.into();
    check(&case).unwrap();
}

#[test]
fn function_creation_reads_and_validates_archive_files() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("fixture.JAR"), b"binary sample\n").unwrap();
    std::fs::write(dir.path().join("test.txt"), b"sample\n").unwrap();
    std::fs::create_dir(dir.path().join("folder.zip")).unwrap();
    let mut case = generated_case(
        "fn function create archive-function direct-archive fn-update-runtime-config",
    );
    let archive = case
        .argv
        .iter()
        .position(|arg| arg == "--archive-file")
        .unwrap()
        + 1;
    let command = |filename: &str| {
        let mut args = case.argv.clone();
        args[archive] = filename.into();
        let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
        command
            .env_clear()
            .envs(std::env::vars().filter(|(key, _)| key == "LLVM_PROFILE_FILE"))
            .env("ROCI_CAPTURE_ARCHIVE_ROOT", dir.path())
            .current_dir(dir.path())
            .args(args);
        command
    };
    let request = case.request.as_mut().unwrap();
    request.body = r#"{"displayName": "example0", "applicationId": "example1", "sourceDetails": {"sourceType": "ARCHIVE", "archiveSourceDetails": {"archiveSourceType": "DIRECT_ARCHIVE", "archiveFile": "YmluYXJ5IHNhbXBsZQo="}, "runtimeConfig": {"runtimeConfigType": "FUNCTION_UPDATE", "functionsRuntimeName": "example4"}}, "memoryInMBs": 12}"#.into();
    let mut cli = command("FILE://${ROCI_CAPTURE_ARCHIVE_ROOT}/fixture.JAR");
    let output = support::run(&mut cli, request).unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, case.stdout.as_bytes());
    assert!(output.stderr.is_empty());

    for (filename, message) in [
        (
            "missing.zip",
            "UsageError: Archive file 'missing.zip' does not exist.\n",
        ),
        (
            "test.txt",
            "UsageError: Archive file 'test.txt' must be a .zip or .jar file.\n",
        ),
        #[cfg(unix)]
        (
            "folder.zip",
            "IsADirectoryError: [Errno 21] Is a directory: 'folder.zip'\n",
        ),
    ] {
        let output = command(filename).output().unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(output.stdout, message.as_bytes());
        assert!(output.stderr.is_empty());
    }
}

#[test]
fn function_update_binds_archives_runtimes_and_images() {
    let key = "fn function update archive-function";
    for (flags, body) in [
        (
            "--bucket-name bucket --namespace ns --object-name obj --object-version-id v --runtime-config MANUAL --functions-runtime-version-id runtime --handler main",
            r#"{"sourceDetails": {"sourceType": "ARCHIVE", "archiveSourceDetails": {"archiveSourceType": "OBJECT_STORAGE_ARCHIVE", "bucketName": "bucket", "namespace": "ns", "objectName": "obj", "objectVersionId": "v"}, "runtimeConfig": {"runtimeConfigType": "MANUAL", "functionsRuntimeVersionId": "runtime"}, "handler": "main"}}"#,
        ),
        (
            "--runtime-config MANUAL --functions-runtime-version-id runtime --functions-runtime-name go",
            r#"{"sourceDetails": {"sourceType": "ARCHIVE", "runtimeConfig": {"runtimeConfigType": "MANUAL", "functionsRuntimeVersionId": "runtime", "functionsRuntimeName": "go"}}}"#,
        ),
        (
            "--runtime-config FUNCTION_UPDATE --functions-runtime-name go --functions-runtime-version-id ignored",
            r#"{"sourceDetails": {"sourceType": "ARCHIVE", "runtimeConfig": {"runtimeConfigType": "FUNCTION_UPDATE", "functionsRuntimeName": "go"}}}"#,
        ),
    ] {
        let mut case = generated_case(key);
        case.argv.extend(flags.split_whitespace().map(str::to_owned));
        case.request.as_mut().unwrap().body = body.into();
        check(&case).unwrap();
    }
    let mut case = generated_case(key);
    case.argv.extend([
        "--archive-file".into(),
        "fixture.zip".into(),
        "--handler".into(),
        "entry".into(),
    ]);
    case.files.insert("fixture.zip".into(), "sample\n".into());
    case.request.as_mut().unwrap().body = r#"{"sourceDetails": {"sourceType": "ARCHIVE", "archiveSourceDetails": {"archiveSourceType": "DIRECT_ARCHIVE", "archiveFile": "c2FtcGxlCg=="}, "handler": "entry"}}"#.into();
    check(&case).unwrap();

    let mut case = generated_case("fn function update container-function");
    case.argv.extend([
        "--image".into(),
        "repo:tag".into(),
        "--image-digest".into(),
        "sha256:example".into(),
    ]);
    case.request.as_mut().unwrap().body =
        r#"{"sourceDetails": {"sourceType": "CONTAINER_IMAGE", "image": "repo:tag", "imageDigest": "sha256:example"}}"#.into();
    check(&case).unwrap();

    let mut case = generated_case("fn function update pbf-function");
    case.argv.retain(|arg| arg != "--force");
    case.argv.extend(["--memory-in-mbs".into(), "64".into()]);
    case.request.as_mut().unwrap().body = r#"{"memoryInMBs": 64}"#.into();
    check(&case).unwrap();
}

#[test]
fn function_update_validates_archive_options_before_transport() {
    for (flags, error) in [
        ("--archive-file missing.zip", "Archive file 'missing.zip' does not exist."),
        ("--archive-file missing.zip --bucket-name bucket", "Cannot specify --archive-file with Object Storage archive options: --bucket-name, --namespace, --object-name, --object-version-id."),
        ("--object-version-id v", "Must specify --bucket-name, --namespace and --object-name together when using Object Storage archive options."),
        ("--functions-runtime-name go", "Must specify --runtime-config when using --functions-runtime-name or --functions-runtime-version-id."),
        ("--runtime-config FUNCTION_UPDATE", "Must specify --functions-runtime-name when --runtime-config is FUNCTION_UPDATE."),
        ("--runtime-config MANUAL", "Must specify --functions-runtime-version-id when --runtime-config is MANUAL."),
    ] {
        let mut case = generated_case("fn function update archive-function");
        case.argv.extend(flags.split_whitespace().map(str::to_owned));
        case.request = None;
        case.exit_code = 1;
        case.stdout = format!("UsageError: {error}\n");
        check(&case).unwrap();
    }
}

#[test]
fn function_update_confirms_source_replacement() {
    for variant in ["archive-function", "container-function"] {
        let mut case = generated_case(&format!("fn function update {variant}"));
        case.argv.retain(|arg| arg != "--force");
        case.stdin = Some("n\n".into());
        case.request = None;
        case.exit_code = 1;
        case.stdout = "WARNING: Updates to config and provisioned-concurrency-config and failure-destination and success-destination and trace-config and source-details and freeform-tags and defined-tags will replace any existing values. Are you sure you want to continue? [y/N]: ".into();
        case.stderr = "Abort: \n".into();
        check(&case).unwrap();
    }
}

#[test]
fn function_mutations_invalidate_only_the_matching_cached_endpoint() {
    use rsa::pkcs1::{EncodeRsaPrivateKey, LineEnding};
    use std::{fs, time::Duration};

    let home = tempfile::tempdir().unwrap();
    let oci = home.path().join(".oci");
    fs::create_dir(&oci).unwrap();
    fs::write(
        oci.join("key"),
        support::key()
            .to_pkcs1_pem(LineEnding::LF)
            .unwrap()
            .as_bytes(),
    )
    .unwrap();
    let config = oci.join("config");
    fs::write(
        &config,
        "[DEFAULT]\ntenancy=test-tenancy\nuser=test-user\nfingerprint=test-fingerprint\nregion=us-ashburn-1\nkey_file=~/.oci/key\n[ALT]\nregion=us-phoenix-1\n",
    )
    .unwrap();
    let cache = oci.join("functions-invoke-endpoint-cache.json");
    enum CacheState {
        Entries { version: u8, matching_key: bool },
        Malformed,
        MissingEntries,
    }
    use CacheState::{Entries, Malformed, MissingEntries};
    for (method, status, state) in [
        (
            "PUT",
            204,
            Entries {
                version: 1,
                matching_key: true,
            },
        ),
        (
            "DELETE",
            204,
            Entries {
                version: 1,
                matching_key: true,
            },
        ),
        (
            "PUT",
            403,
            Entries {
                version: 1,
                matching_key: true,
            },
        ),
        (
            "PUT",
            204,
            Entries {
                version: 2,
                matching_key: true,
            },
        ),
        (
            "PUT",
            204,
            Entries {
                version: 1,
                matching_key: false,
            },
        ),
        ("PUT", 204, Malformed),
        ("PUT", 204, MissingEntries),
    ] {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let endpoint = format!("http://{}", server.server_addr());
        let (profile, region, dual) = if method == "DELETE" {
            ("ALT", "IAD", "True")
        } else {
            ("DEFAULT", "us-ashburn-1", "")
        };
        let key = |id: &str| {
            let config = serde_json::to_string(config.to_str().unwrap()).unwrap();
            let input = format!(
                r#"{{"auth": "api_key", "config_file": {config}, "enable_dual_stack": "{dual}", "endpoint": "{endpoint}", "function_id": "{id}", "profile": "{profile}", "region": "{region}"}}"#
            );
            ring::digest::digest(&ring::digest::SHA256, input.as_bytes())
                .as_ref()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        };
        let current = key("example0");
        let other = key("other");
        let original = match state {
            Entries {
                version,
                matching_key,
            } => {
                let mut entries =
                    serde_json::json!({other.as_str(): {"endpoint": "https://other.invalid"}});
                if matching_key {
                    entries[&current] = serde_json::json!({"endpoint": "https://example.invalid"});
                }
                serde_json::json!({"version": version, "entries": entries}).to_string()
            }
            Malformed => "malformed cache".into(),
            MissingEntries => r#"{"version":1}"#.into(),
        };
        fs::write(&cache, &original).unwrap();

        let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
        command
            .env_clear()
            .envs(std::env::vars().filter(|(key, _)| key == "LLVM_PROFILE_FILE"))
            .env("HOME", home.path())
            .env("USERPROFILE", home.path())
            .env("OCI_CLI_SUPPRESS_FILE_PERMISSIONS_WARNING", "True")
            .current_dir(home.path());
        if method == "DELETE" {
            command.args([
                "fn",
                "function",
                "delete",
                "--force",
                "--profile",
                "ALT",
                "--region",
                "IAD",
                "--enable-dual-stack",
                "--config-file",
                "./.oci/../.oci/config",
            ]);
        } else {
            command.args([
                "fn",
                "function",
                "update",
                "pbf-function",
                "--memory-in-mbs",
                "64",
            ]);
        }
        command.args([
            "--function-id",
            "example0",
            "--endpoint",
            &endpoint,
            "--no-retry",
        ]);
        let output = std::thread::scope(|thread| {
            let worker = thread.spawn(|| {
                let Some(mut request) = server.recv_timeout(Duration::from_secs(5)).unwrap() else {
                    return false;
                };
                assert!(request.method().as_str() == method);
                assert_eq!(request.url(), "/20260325/functions/example0");
                std::io::copy(request.as_reader(), &mut std::io::sink()).unwrap();
                let response = tiny_http::Response::from_string(if status == 204 {
                    ""
                } else {
                    r#"{"code":"Forbidden","message":"denied"}"#
                });
                request.respond(response.with_status_code(status)).unwrap();
                true
            });
            let output = command.output().unwrap();
            server.unblock();
            assert!(worker.join().unwrap(), "{output:?}");
            output
        });
        assert_eq!(output.status.success(), status == 204, "{output:?}");
        let actual = fs::read_to_string(&cache).unwrap();
        if status == 204
            && matches!(
                state,
                Entries {
                    version: 1,
                    matching_key: true
                }
            )
        {
            let mut expected: serde_json::Value = serde_json::from_str(&original).unwrap();
            expected["entries"]
                .as_object_mut()
                .unwrap()
                .remove(&current);
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&actual).unwrap(),
                expected
            );
        } else {
            assert_eq!(actual, original);
        }
    }
}

#[test]
fn object_version_listing_preserves_prefixes_and_continuation() {
    let key = "os object list-object-versions";
    let path = "/n/example0/b/example1/objectversions";
    let fields =
        "name%2Csize%2Cetag%2Cmd5%2CtimeCreated%2CtimeModified%2CstorageTier%2CarchivalState";
    let warning = "WARNING: This operation supports pagination and not all resources were returned.  Re-run using the --all option to auto paginate and list all resources.\n";
    let mut case = generated_case(key);
    check(&case).unwrap();
    let base: serde_json::Value = serde_json::from_str(&case.stdout).unwrap();
    let mut first = base["data"][0].clone();
    first["version-id"] = "v1".into();
    let mut second = first.clone();
    second["name"] = "second".into();
    second["version-id"] = "v2".into();

    for flags in ["--all --page-size 1", "--limit 2 --page-size 1"] {
        let mut case = generated_case(key);
        case.argv
            .extend(flags.split_whitespace().map(str::to_owned));
        case.argv.extend([
            "--opc-request-id".into(),
            "list-case".into(),
            "--prefix".into(),
            "a/".into(),
        ]);
        case.request = Some(
            serde_json::from_value(serde_json::json!({
                "path": format!("{path}?prefix=a%2F&limit=1&fields={fields}"),
                "headers": {"opc-client-request-id": "list-case"},
                "reply": {"items":[{"name":"example","versionId":"v1"}],"prefixes":["p/","q/"]},
                "next": "page-2",
                "pages": [{
                    "path": format!("{path}?prefix=a%2F&limit=1&fields={fields}&page=page-2"),
                    "reply": {"items":[{"name":"second","versionId":"v2"}],"prefixes":["q/","r/"]},
                }],
            }))
            .unwrap(),
        );
        let expected = serde_json::json!({"data":[first, second],"prefixes":["p/","q/","r/"]});
        case.stdout = format!("{}\n", serde_json::to_string_pretty(&expected).unwrap());
        check(&case).unwrap();
    }

    case.argv.extend([
        "--limit".into(),
        "1".into(),
        "--page".into(),
        "initial".into(),
        "--fields".into(),
        "name".into(),
    ]);
    case.request = Some(
        serde_json::from_value(serde_json::json!({
            "path": format!("{path}?limit=1&fields=name&page=initial"),
            "reply": {"items":[{"name":"example","versionId":"v1"}],"prefixes":["p/"]},
            "next": "page-2",
        }))
        .unwrap(),
    );
    case.stderr = warning.into();
    let expected = serde_json::json!({"data":[first],"opc-next-page":"page-2","prefixes":["p/"]});
    case.stdout = format!("{}\n", serde_json::to_string_pretty(&expected).unwrap());
    check(&case).unwrap();

    for (flags, limit, next) in [
        ("--limit 0", 0, Some("page-2")),
        ("--all --limit 0", 100, None),
    ] {
        let mut case = generated_case(key);
        case.argv
            .extend(flags.split_whitespace().map(str::to_owned));
        case.request = Some(
            serde_json::from_value(serde_json::json!({
                "path": format!("{path}?limit={limit}&fields={fields}"),
                "reply": {"items":[],"prefixes":null},
                "next": next,
            }))
            .unwrap(),
        );
        let mut expected = serde_json::json!({"prefixes":[]});
        if let Some(next) = next {
            expected["opc-next-page"] = next.into();
            case.stderr = warning.into();
        }
        expected.sort_all_objects();
        case.stdout = format!("{}\n", serde_json::to_string_pretty(&expected).unwrap());
        check(&case).unwrap();
    }
}

#[test]
fn object_version_listing_rejects_conflicting_or_blank_options() {
    for (extra, message) in [
        (
            vec!["--all", "--limit", "1"],
            "If you provide the --all option you cannot provide the --limit option",
        ),
        (
            vec!["--namespace-name", " "],
            "Parameter --namespace-name cannot be whitespace or empty string",
        ),
        (
            vec!["--bucket-name", " "],
            "Parameter --bucket-name cannot be whitespace or empty string",
        ),
    ] {
        let mut case = generated_case("os object list-object-versions");
        case.argv.extend(extra.into_iter().map(str::to_owned));
        case.request = None;
        case.exit_code = 1;
        case.stdout = format!("UsageError: {message}\n");
        check(&case).unwrap();
    }
}

#[test]
fn object_listing_replays_body_cursors_and_streams_pages() {
    let cases: Vec<Case> = serde_json::from_str(include_str!("object-listing.json")).unwrap();
    assert_eq!(cases.len(), 17);
    for case in cases {
        check(&case).unwrap();
    }
}

#[test]
fn object_listing_reports_a_failed_stream_write() {
    let cases: Vec<Case> = serde_json::from_str(include_str!("object-listing.json")).unwrap();
    let case = cases
        .iter()
        .find(|case| case.id == "os-object-list-stream-single")
        .unwrap();
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
    command
        .env_clear()
        .envs(std::env::vars().filter(|(key, _)| key == "LLVM_PROFILE_FILE"))
        .stdout(std::process::Stdio::from(writer))
        .args(&case.argv);
    let output = support::run(&mut command, case.request.as_ref().unwrap()).unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(!output.stderr.is_empty());
}

#[test]
fn object_storage_resolves_namespaces_before_reads_writes_and_transfers() {
    for fixture in [
        include_str!("cases/os-bucket-get.json"),
        include_str!("cases/os-bucket-create.json"),
        include_str!("cases/os-object-get.json"),
    ] {
        let mut case = serde_json::from_str::<Vec<Case>>(fixture)
            .unwrap()
            .remove(0);
        let namespace = case.argv.iter().position(|arg| arg == "-ns").unwrap();
        case.argv.drain(namespace..namespace + 2);
        case.request.as_mut().unwrap().namespaces = vec!["store".into()];
        check(&case).unwrap();
    }
}

#[test]
fn object_storage_namespace_lookup_reports_denial_before_the_operation() {
    let case: Case = serde_json::from_value(serde_json::json!({
        "id": "namespace-lookup-denied-before-object-transfer",
        "argv": ["os", "object", "get", "--bucket-name", "demo", "--name", "thing", "--file", "-", "--no-retry"],
        "request": {"path": "/n", "reply": {"code": "Forbidden", "message": "denied"}, "status": 403},
        "stdout": "Usage: oci os object get [OPTIONS]\n\nError: Unable to retrieve namespace internally. Please provide the namespace using the option \"--['namespace']\".\n",
        "stderr": "",
        "exitCode": 1,
    })).unwrap();
    check(&case).unwrap();
}

#[test]
fn object_head_renders_metadata_and_signs_conditional_requests() {
    let case: Case = serde_json::from_value(serde_json::json!({
        "id": "object-head-metadata",
        "argv": ["os", "object", "head", "--namespace-name", "store", "--bucket-name", "bucket", "--name", "obj",
                 "--version-id", "v1", "--if-match", "example", "--if-none-match", "other",
                 "--encryption-key-file", "key.txt", "--opc-request-id", "caller-id",
                 "--query", r#"{etag:etag, modified:"last-modified", label:"opc-meta-label", example:"x-example"}"#],
        "files": {"key.txt": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=\n"},
        "request": {"method": "HEAD", "path": "/n/store/b/bucket/o/obj?versionId=v1", "reply": null, "etag": "\"fake\"",
          "headers": {"if-match": "example", "if-none-match": "other", "opc-client-request-id": "caller-id",
            "opc-sse-customer-algorithm": "AES256", "opc-sse-customer-key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
            "opc-sse-customer-key-sha256": "Zmh6rfhivXdsj8GLjp+OIAiXFIVu4jOzkCpZHQ1fKSU="},
          "responseHeaders": {"OPC-META-Label": "value", "Last-Modified": "Sun, 06 Nov 1994 08:49:37 GMT", "X-Example": "value"}},
        "stdout": "{\n  \"etag\": \"\\\"fake\\\"\",\n  \"example\": \"value\",\n  \"label\": \"value\",\n  \"modified\": \"Sun, 06 Nov 1994 08:49:37 GMT\"\n}\n",
        "stderr": "",
        "exitCode": 0,
    })).unwrap();
    check(&case).unwrap();
}

#[test]
fn object_head_reports_not_modified_as_a_service_error() {
    let exchange: support::Exchange = serde_json::from_value(serde_json::json!({
        "method": "HEAD", "path": "/n/store/b/bucket/o/obj", "reply": null, "status": 304,
        "headers": {"if-none-match": "etag"},
    }))
    .unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
    command
        .env_clear()
        .envs(std::env::vars().filter(|(key, _)| key == "LLVM_PROFILE_FILE"))
        .args([
            "os",
            "object",
            "head",
            "--namespace-name",
            "store",
            "--bucket-name",
            "bucket",
            "--name",
            "obj",
            "--if-none-match",
            "etag",
            "--no-retry",
        ]);
    let output = support::run(&mut command, &exchange).unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let json: serde_json::Value =
        serde_json::from_str(stdout.strip_prefix("ServiceError:\n").unwrap()).unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stderr.is_empty());
    assert_eq!(json["operation_name"], "head_object");
    assert_eq!(json["status"], 304);
    assert_eq!(json["message"], "The service returned error code 304");
}

#[test]
fn object_restore_status_reports_the_archive_state() {
    let archival = chrono::DateTime::<chrono::Utc>::from(std::time::SystemTime::now())
        + chrono::Duration::seconds(45);
    for (headers, stdout, stderr, code) in [
        (serde_json::json!({}), "", "Available, this object is available for download.\n", 0),
        (serde_json::json!({"archival-state": "ARCHIVED"}), "", "Archived, this object is not available for download. Use 'oci os object restore -ns store -bn bucket --name obj' command to start restoring the object.\n", 0),
        (serde_json::json!({"archival-state": "restoring"}), "", "Restoring, this object is being restored and will be available for download in about 1 hour from the time you issued the restore command.\n", 0),
        (serde_json::json!({"archival-state": "RESTORED", "time-of-archival": "an unsupported date"}), "", "Restored. The object will be re-archived at an unsupported date.\n", 0),
        (serde_json::json!({"archival-state": "RESTORED", "time-of-archival": archival.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()}),
         "", "Restored. You have less than 1 minute to download the restored object before it is once again archived.\n", 0),
        (serde_json::json!({"archival-state": "RESTORED"}), "KeyError: 'time-of-archival'\n", "", 1),
        (serde_json::json!({"archival-state": "OTHER"}), "", "Unknown\n", 0),
    ] {
        let case: Case = serde_json::from_value(serde_json::json!({
            "id": "object-restore-status",
            "argv": ["os", "object", "restore-status", "--namespace-name", "store", "--bucket-name", "bucket", "--name", "obj"],
            "request": {"method": "HEAD", "path": "/n/store/b/bucket/o/obj", "reply": null, "responseHeaders": headers},
            "stdout": stdout, "stderr": stderr, "exitCode": code,
        })).unwrap();
        check(&case).unwrap();
    }
}

#[test]
fn object_restore_sends_version_and_hours_and_reports_availability() {
    for status in [200, 201, 202, 204] {
        let mut case: Case = serde_json::from_value(serde_json::json!({
            "id": format!("object-restore-http-{status}"),
            "argv": ["os", "object", "restore", "-ns", "store", "-bn", "bucket", "--name", "obj"],
            "request": {"method": "POST", "path": "/n/store/b/bucket/actions/restoreObjects", "reply": null,
                "status": status, "body": r#"{"objectName": "obj"}"#},
            "stdout": "",
            "stderr": "",
            "exitCode": 0,
        })).unwrap();
        if status == 200 {
            case.argv.drain(3..5);
            case.argv.extend([
                "--hours".into(),
                "24".into(),
                "--version-id".into(),
                "version".into(),
                "--opc-request-id".into(),
                "restore-case".into(),
            ]);
            let request = case.request.as_mut().unwrap();
            request.namespaces = vec!["store".into()];
            request.body = r#"{"objectName": "obj", "hours": 24, "versionId": "version"}"#.into();
            request
                .headers
                .insert("opc-client-request-id".into(), "restore-case".into());
            case.stderr = "This object will be available for download in about 1 hour. Use 'oci os object restore-status -ns store -bn bucket --name obj' command to check the status.\n".into();
        }
        check(&case).unwrap();
    }
}

#[test]
fn object_restore_reports_a_rejected_request() {
    let exchange: support::Exchange = serde_json::from_value(serde_json::json!({
        "method":"POST", "path":"/n/store/b/bucket/actions/restoreObjects", "status":400,
        "body": r#"{"objectName": "obj", "hours": -1}"#,
        "reply":{"code":"InvalidParameter","message":"invalid hours"},
    }))
    .unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
    command
        .env_clear()
        .envs(std::env::vars().filter(|(key, _)| key == "LLVM_PROFILE_FILE"))
        .args([
            "os",
            "object",
            "restore",
            "-ns",
            "store",
            "-bn",
            "bucket",
            "--name",
            "obj",
            "--hours",
            "-1",
            "--no-retry",
        ]);
    let output = support::run(&mut command, &exchange).unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stderr.is_empty());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let json: serde_json::Value =
        serde_json::from_str(stdout.strip_prefix("ServiceError:\n").unwrap()).unwrap();
    assert_eq!(json["operation_name"], "restore_objects");
    assert_eq!(json["code"], "InvalidParameter");
}

#[test]
fn object_reencrypt_binds_source_and_destination_key_files() {
    let case: Case = serde_json::from_value(serde_json::json!({
        "id": "object-reencrypt-customer-keys",
        "argv": ["os","object","reencrypt","--namespace-name","store","--bucket-name","bucket","--object-name","obj",
                 "--kms-key-id","key","--encryption-key-file","destination.key","--source-encryption-key-file","source.key",
                 "--version-id","v1","--opc-request-id","caller-id"],
        "files": {"destination.key":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=\n",
                  "source.key":"AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=\n"},
        "request": {"method":"POST","path":"/n/store/b/bucket/actions/reencrypt/obj?versionId=v1","reply":null,
                    "status":204,"headers":{"opc-client-request-id":"caller-id"},
                    "etag":"result-etag","responseHeaders":{"opc-work-request-id":"work-id"},
                    "body":r#"{"kmsKeyId": "key", "sseCustomerKey": {"algorithm": "AES256", "key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=", "keySha256": "Zmh6rfhivXdsj8GLjp+OIAiXFIVu4jOzkCpZHQ1fKSU="}, "sourceSseCustomerKey": {"algorithm": "AES256", "key": "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=", "keySha256": "cs1uhCLEB/ttCYaQ8RMLfe1+wvf14dML2dUh8BU2N5M="}}"#},
        "stdout":"{\n  \"etag\": \"result-etag\",\n  \"opc-work-request-id\": \"work-id\"\n}\n",
        "stderr":"",
        "exitCode":0,
    })).unwrap();
    check(&case).unwrap();

    let mut case: Case = serde_json::from_value(serde_json::json!({
        "id":"object-reencrypt-stdin",
        "argv":["os","object","reencrypt","--namespace-name","store","--bucket-name","bucket","--object-name","obj",
                "--encryption-key-file","-"],
        "stdin":"Zm?9v\n",
        "request":{"method":"POST","path":"/n/store/b/bucket/actions/reencrypt/obj","reply":null,
                   "body":r#"{"sseCustomerKey": {"algorithm": "AES256", "key": "Zm?9v", "keySha256": "LCa0a2j/xo/5m0U8HTBBNBNCLXBkg7+g+YpeiGJm564="}}"#},
        "stdout":"",
        "stderr":"",
        "exitCode":0,
    })).unwrap();
    check(&case).unwrap();
    case.stdin = Some("Zg==\n".into());
    case.request.as_mut().unwrap().body = r#"{"sseCustomerKey": {"algorithm": "AES256", "key": "Zg==", "keySha256": "JS8QyDYQ68oaBZwLroJV66L5W+TR17z6idckioLZ8RE="}}"#.into();
    check(&case).unwrap();
}

#[test]
fn object_reencrypt_rejects_invalid_key_data_before_transport() {
    for (file, stdout) in [
        ("a===", "Error: Invalid base64-encoded string: number of data characters (1) cannot be 1 more than a multiple of 4\n"),
        ("ab", "Error: Incorrect padding\n"),
        ("é", "ValueError: string argument should contain only ASCII characters\n"),
    ] {
        let case: Case = serde_json::from_value(serde_json::json!({
            "id":"object-reencrypt-invalid-key",
            "argv":["os","object","reencrypt","--namespace-name","store","--bucket-name","bucket","--object-name","obj",
                    "--source-encryption-key-file","bad.key"],
            "files":{"bad.key":file},
            "stdout":stdout,
            "stderr":"",
            "exitCode":1,
        })).unwrap();
        check(&case).unwrap();
    }
}

#[test]
fn object_copy_resolves_each_namespace_and_defaults_destination_fields() {
    for (source_args, namespaces, region) in [
        (vec![], vec!["source", "destination"], "us-ashburn-1"),
        (
            vec!["--namespace-name", "source", "--region", "IAD"],
            vec!["destination"],
            "IAD",
        ),
        (
            vec![
                "--namespace-name",
                "source",
                "--destination-region",
                "us-phoenix-1",
            ],
            vec!["destination"],
            "us-phoenix-1",
        ),
    ] {
        let mut case: Case = serde_json::from_value(serde_json::json!({
            "id":"object-copy-defaults",
            "argv":["os","object","copy","--bucket-name","bucket","--source-object-name","obj","--destination-bucket","other"],
            "request":{"method":"POST","status":202,"path":"/n/source/b/bucket/actions/copyObject",
                       "reply":null,"etag":"copy-etag","namespaces":namespaces,
                       "body":format!(r#"{{"sourceObjectName": "obj", "destinationRegion": "{region}", "destinationNamespace": "destination", "destinationBucket": "other", "destinationObjectName": "obj"}}"#)},
            "stdout":"{\n  \"etag\": \"copy-etag\"\n}\n",
            "stderr":"",
            "exitCode":0,
        })).unwrap();
        case.argv.extend(source_args.into_iter().map(str::to_owned));
        check(&case).unwrap();
    }

    let case: Case = serde_json::from_value(serde_json::json!({
        "id":"object-copy-default-without-config-context",
        "argv":["os","object","copy","--namespace-name","store","--bucket-name","bucket","--source-object-name","obj",
                "--destination-bucket","other","--destination-namespace","target"],
        "stdout":"KeyError: 'config'\n",
        "stderr":"",
        "exitCode":1,
    })).unwrap();
    check(&case).unwrap();
}

#[test]
fn object_copy_signs_explicit_destination_and_both_encryption_headers() {
    let case: Case = serde_json::from_value(serde_json::json!({
        "id":"object-copy-encryption",
        "argv":["os","object","copy","--namespace-name","store","--bucket-name","bucket","--source-object-name","obj",
                "--destination-bucket","other","--destination-namespace","target","--destination-region","us-phoenix-1",
                "--destination-object-name","result","--source-version-id","v1","--source-object-if-match-e-tag","source-etag",
                "--destination-object-if-none-match-e-tag","*","--destination-object-metadata",r#"{"team":"support"}"#,
                "--destination-object-storage-tier","Standard","--encryption-key-file","destination.key",
                "--source-encryption-key-file","source.key","--opc-sse-kms-key-id","kms-example","--opc-request-id","copy-case"],
        "files":{"destination.key":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=\n",
                 "source.key":"AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=\n"},
        "request":{"method":"POST","status":202,"path":"/n/store/b/bucket/actions/copyObject","reply":null,
                   "headers":{"opc-client-request-id":"copy-case","opc-sse-kms-key-id":"kms-example",
                    "opc-sse-customer-algorithm":"AES256","opc-sse-customer-key":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
                    "opc-sse-customer-key-sha256":"Zmh6rfhivXdsj8GLjp+OIAiXFIVu4jOzkCpZHQ1fKSU=",
                    "opc-source-sse-customer-algorithm":"AES256","opc-source-sse-customer-key":"AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=",
                    "opc-source-sse-customer-key-sha256":"cs1uhCLEB/ttCYaQ8RMLfe1+wvf14dML2dUh8BU2N5M="},
                   "body":r#"{"sourceObjectName": "obj", "destinationRegion": "us-phoenix-1", "destinationNamespace": "target", "destinationBucket": "other", "destinationObjectName": "result", "sourceObjectIfMatchETag": "source-etag", "sourceVersionId": "v1", "destinationObjectIfNoneMatchETag": "*", "destinationObjectMetadata": {"team": "support"}, "destinationObjectStorageTier": "Standard"}"#},
        "stdout":"",
        "stderr":"",
        "exitCode":0,
    })).unwrap();
    check(&case).unwrap();
}

#[test]
fn object_copy_polls_the_work_request_when_requested() {
    let mut case: Case = serde_json::from_value(serde_json::json!({
        "id":"object-copy-wait",
        "argv":["os","object","copy","--namespace-name","store","--bucket-name","bucket","--source-object-name","obj",
                "--destination-bucket","other","--destination-namespace","target","--destination-region","us-phoenix-1",
                "--wait-for-state","COMPLETED"],
        "request":{"method":"POST","status":202,"path":"/n/store/b/bucket/actions/copyObject","reply":null,"work":"work-id",
                   "body":r#"{"sourceObjectName": "obj", "destinationRegion": "us-phoenix-1", "destinationNamespace": "target", "destinationBucket": "other", "destinationObjectName": "obj"}"#,
                   "pages":[{"path":"/workRequests/work-id","status":200,"reply":{"id":"work-id","status":"COMPLETED"}}]},
        "stdout":"{\n  \"data\": {\n    \"compartment-id\": null,\n    \"id\": \"work-id\",\n    \"operation-type\": null,\n    \"percent-complete\": null,\n    \"resources\": null,\n    \"status\": \"COMPLETED\",\n    \"time-accepted\": null,\n    \"time-finished\": null,\n    \"time-started\": null\n  }\n}\n",
        "stderr":"Action completed. Waiting until the work request has entered state: ('COMPLETED',)\n",
        "exitCode":0,
    })).unwrap();
    check(&case).unwrap();

    case.argv.extend([
        "--max-wait-seconds".into(),
        "0".into(),
        "--wait-interval-seconds".into(),
        "0".into(),
    ]);
    let request = case.request.as_mut().unwrap();
    request.etag = Some("copy-etag".into());
    request.pages[0].reply["status"] = "IN_PROGRESS".into();
    case.stdout =
        "{\n  \"etag\": \"copy-etag\",\n  \"opc-work-request-id\": \"work-id\"\n}\n".into();
    case.stderr.push_str("Failed to wait until the work request entered the specified state. Outputting last known resource state\n");
    case.exit_code = 2;
    check(&case).unwrap();

    let request = case.request.as_mut().unwrap();
    request.work = None;
    case.exit_code = 0;
    request.pages.clear();
    case.stdout = "Encountered error while waiting for work request to enter the specified state. Outputting last known resource state\n{\n  \"etag\": \"copy-etag\"\n}\n".into();
    case.stderr.clear();
    check(&case).unwrap();
}

#[test]
fn object_copy_rejects_invalid_metadata_or_encryption_before_copying() {
    for (args, key, stdout) in [
        (
            vec!["--destination-object-metadata", "bad"],
            None,
            "Parameter 'destination_object_metadata' must be in JSON format.\nFor help with formatting JSON input see our documentation here: https://docs.cloud.oracle.com/iaas/Content/API/SDKDocs/cliusing.htm#ManagingCLIInputandOutput\n",
        ),
        (vec!["--encryption-key-file", "bad.key"], Some("ab"), "Error: Incorrect padding\n"),
        (vec!["--source-encryption-key-file", "bad.key"], Some("ab"), "Error: Incorrect padding\n"),
    ] {
        for destination in [Some("target"), None] {
            let mut argv = vec![
                "os", "object", "copy", "--namespace-name", "store", "--bucket-name", "bucket",
                "--source-object-name", "obj", "--destination-bucket", "other",
                "--destination-region", "us-phoenix-1",
            ];
            if let Some(namespace) = destination {
                argv.extend(["--destination-namespace", namespace]);
            }
            argv.extend(args.iter().copied());
            let mut case: Case = serde_json::from_value(serde_json::json!({
                "id": "object-copy-invalid-input",
                "argv": argv,
                "request": destination.is_none().then(|| serde_json::json!({"path": "/n", "reply": "destination"})),
                "stdout": stdout,
                "stderr": "",
                "exitCode": 1,
            }))
            .unwrap();
            if let Some(key) = key {
                case.files.insert("bad.key".into(), key.into());
            }
            check(&case).unwrap();
        }
    }

    let case: Case = serde_json::from_value(serde_json::json!({
        "id":"object-copy-region-missing-in-config",
        "argv":["os","object","copy","--namespace-name","store","--bucket-name","bucket","--source-object-name","obj",
                "--destination-bucket","other"],
        "request":{"path":"/n","reply":"destination","omitRegion":true},
        "stdout":"KeyError: 'region'\n",
        "stderr":"",
        "exitCode":1,
    })).unwrap();
    check(&case).unwrap();
}

#[test]
fn object_copy_reports_destination_namespace_denial_as_a_service_error() {
    let exchange: support::Exchange = serde_json::from_value(serde_json::json!({
        "path":"/n","status":403,"reply":{"code":"Forbidden","message":"denied"},
    }))
    .unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
    command
        .env_clear()
        .envs(std::env::vars().filter(|(key, _)| key == "LLVM_PROFILE_FILE"))
        .args([
            "os",
            "object",
            "copy",
            "--namespace-name",
            "store",
            "--bucket-name",
            "bucket",
            "--source-object-name",
            "obj",
            "--destination-bucket",
            "other",
            "--no-retry",
        ]);
    let output = support::run(&mut command, &exchange).unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stderr.is_empty());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let json: serde_json::Value =
        serde_json::from_str(stdout.strip_prefix("ServiceError:\n").unwrap()).unwrap();
    assert_eq!(json["operation_name"], "get_namespace");
    assert_eq!(json["code"], "Forbidden");
}

#[test]
fn database_backup_list_replays_scope_and_expiry_filters() {
    for (flags, path) in [
        (
            vec![
                "--compartment-id", "test-compartment",
                "--time-expiry-start", "2020-01-01",
                "--time-expiry-end", "2021-01-01",
                "--db-version", "19c",
            ],
            "/20160918/backups?compartmentId=test-compartment&version=19c&timeExpiryScheduledGreaterThanOrEqualTo=2020-01-01T00%3A00%3A00.000000Z&timeExpiryScheduledLessThan=2021-01-01T00%3A00%3A00.000000Z",
        ),
        (
            vec!["--database-id", "test-db"],
            "/20160918/backups?databaseId=test-db",
        ),
        (
            vec!["--database-id", "test-db", "--compartment-id", ""],
            "/20160918/backups?databaseId=test-db&compartmentId=",
        ),
    ] {
        let mut argv = vec!["db", "backup", "list", "--query", "data[0].id", "--raw-output"];
        argv.extend(flags);
        let case: Case = serde_json::from_value(serde_json::json!({
            "id": "database-backup-list-filters",
            "argv": argv,
            "request": { "path": path, "reply": [{"id": "backup-id"}] },
            "stdout": "backup-id\n",
            "stderr": "",
            "exitCode": 0,
        }))
        .unwrap();
        check(&case).unwrap();
    }
}

#[test]
fn database_backup_list_requires_exactly_one_scope() {
    for (flags, message) in [
        (vec![], "--compartment-id or --database-id must be provided"),
        (
            vec!["--compartment-id", "c", "--database-id", "d"],
            "You can only specify one of either --compartment-id or --database-id option",
        ),
    ] {
        let mut argv = vec!["db", "backup", "list"];
        argv.extend(flags);
        let case: Case = serde_json::from_value(serde_json::json!({
            "id": "database-backup-list-invalid-scope",
            "argv": argv,
            "stdout": format!("UsageError: {message}\n"),
            "stderr": "",
            "exitCode": 1,
        }))
        .unwrap();
        check(&case).unwrap();
    }
}

#[test]
fn log_analytics_group_get_uses_the_public_id_and_namespace() {
    let case: Case = serde_json::from_value(serde_json::json!({
        "id": "log-analytics-group-get-escaped-path",
        "argv": ["log-analytics","log-group","get","--namespace-name","x y","--log-group-id","grp",
                 "--query","data.id","--raw-output"],
        "request": {"path": "/20200601/namespaces/x%20y/logAnalyticsLogGroups/grp",
                    "reply": {"id":"grp","displayName":"example"}},
        "stdout": "grp\n",
        "stderr": "",
        "exitCode": 0,
    }))
    .unwrap();
    check(&case).unwrap();
}

#[test]
fn log_analytics_group_get_reports_missing_or_blank_options() {
    for (flags, stdout) in [
        (
            vec!["--log-group-id", "grp"],
            "Usage: oci log-analytics log-group get [OPTIONS]\n\nError: Missing option(s) --namespace-name.\n",
        ),
        (
            vec!["--namespace-name", "", "--log-group-id", "grp"],
            "UsageError: Parameter --namespace-name cannot be whitespace or empty string\n",
        ),
        (
            vec!["--namespace-name", "store", "--log-group-id", " "],
            "UsageError: Parameter --log-analytics-log-group-id cannot be whitespace or empty string\n",
        ),
    ] {
        let mut argv = vec!["log-analytics","log-group","get"];
        argv.extend(flags);
        let case: Case = serde_json::from_value(serde_json::json!({
            "id": "log-analytics-group-get-invalid-option",
            "argv": argv,
            "stdout": stdout,
            "stderr": "",
            "exitCode": 1,
        }))
        .unwrap();
        check(&case).unwrap();
    }
}

#[test]
fn log_analytics_group_get_requires_an_id_before_transport() {
    use rsa::pkcs1::{EncodeRsaPrivateKey, LineEnding};
    use std::fs;

    let home = tempfile::tempdir().unwrap();
    let key = home.path().join("key.pem");
    let config = home.path().join("config");
    fs::write(
        &key,
        support::key()
            .to_pkcs1_pem(LineEnding::LF)
            .unwrap()
            .as_bytes(),
    )
    .unwrap();
    fs::write(
        &config,
        format!("[DEFAULT]\nuser=test-user\ntenancy=test-tenancy\nfingerprint=test-fingerprint\nregion=us-ashburn-1\nkey_file={}\n", key.display()),
    )
    .unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
    command
        .env_clear()
        .envs(std::env::vars().filter(|(key, _)| key == "LLVM_PROFILE_FILE"))
        .env("HOME", home.path())
        .env("USERPROFILE", home.path())
        .env("OCI_CLI_SUPPRESS_FILE_PERMISSIONS_WARNING", "True")
        .args([
            "log-analytics",
            "log-group",
            "get",
            "--namespace-name",
            "store",
            "--endpoint",
            "http://127.0.0.1:1",
            "--no-retry",
            "--config-file",
        ])
        .arg(config);
    let output = command.output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stdout, b"ValueError: Parameter logAnalyticsLogGroupId cannot be None, whitespace or empty string\n");
    assert!(output.stderr.is_empty());
}

#[test]
fn log_analytics_group_get_reports_service_errors_on_stdout() {
    let exchange: support::Exchange = serde_json::from_value(serde_json::json!({
        "path": "/20200601/namespaces/store/logAnalyticsLogGroups/grp",
        "status": 404,
        "reply": {"code": "NotFound", "message": "missing group"},
    }))
    .unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
    command
        .env_clear()
        .envs(std::env::vars().filter(|(key, _)| key == "LLVM_PROFILE_FILE"))
        .args([
            "log-analytics",
            "log-group",
            "get",
            "--namespace-name",
            "store",
            "--log-group-id",
            "grp",
            "--no-retry",
        ]);
    let output = support::run(&mut command, &exchange).unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stderr.is_empty());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let data: serde_json::Value =
        serde_json::from_str(stdout.strip_prefix("ServiceError:\n").unwrap()).unwrap();
    assert_eq!(data["operation_name"], "get_log_analytics_log_group");
    assert_eq!(data["code"], "NotFound");
    assert_eq!(data["message"], "missing group");
}

#[test]
fn log_analytics_group_change_compartment_signs_the_resolved_path_and_body() {
    let case: Case = serde_json::from_value(serde_json::json!({
        "id": "log-analytics-group-change-compartment",
        "argv": ["log-analytics","log-group","change-compartment","--namespace-name","store",
                 "--log-group-id","grp","--compartment-id","c","--if-match","tag"],
        "request": {"method":"POST",
                    "path": "/20200601/namespaces/store/logAnalyticsLogGroups/grp/actions/changeCompartment",
                    "body": "{\"compartmentId\": \"c\"}", "headers":{"if-match":"tag"}, "reply":null},
        "stdout": "",
        "stderr": "",
        "exitCode": 0,
    }))
    .unwrap();
    check(&case).unwrap();
}

#[test]
fn log_analytics_group_change_compartment_reports_missing_options() {
    let case: Case = serde_json::from_value(serde_json::json!({
        "id": "log-analytics-group-change-compartment-missing-options",
        "argv": ["log-analytics","log-group","change-compartment"],
        "stdout": "Usage: oci log-analytics log-group change-compartment [OPTIONS]\n\nError: Missing option(s) --namespace-name, --compartment-id.\n",
        "stderr": "",
        "exitCode": 1,
    }))
    .unwrap();
    check(&case).unwrap();
}

#[test]
fn log_analytics_group_mutations_sign_forced_requests() {
    for (verb, args, request, stdout) in [
        (
            "update",
            vec![
                "--description",
                "g",
                "--display-name",
                "example",
                "--freeform-tags",
                r#"{"team":"example"}"#,
                "--query",
                "data.id",
                "--raw-output",
            ],
            serde_json::json!({
                "method": "PUT",
                "path": "/20200601/namespaces/store/logAnalyticsLogGroups/grp",
                "body": r#"{"displayName": "example", "description": "g", "freeformTags": {"team": "example"}}"#,
                "reply": {"id":"grp"},
            }),
            "grp\n",
        ),
        (
            "delete",
            vec!["--if-match", "tag"],
            serde_json::json!({
                "method": "DELETE",
                "path": "/20200601/namespaces/store/logAnalyticsLogGroups/grp",
                "status": 204,
                "headers": {"if-match":"tag"},
                "reply": null,
            }),
            "",
        ),
    ] {
        let mut argv = vec![
            "log-analytics",
            "log-group",
            verb,
            "--namespace-name",
            "store",
            "--log-group-id",
            "grp",
            "--force",
        ];
        argv.extend(args);
        let case: Case = serde_json::from_value(serde_json::json!({
            "id": "log-analytics-group-mutation",
            "argv": argv,
            "request": request,
            "stdout": stdout,
            "stderr": "",
            "exitCode": 0,
        }))
        .unwrap();
        check(&case).unwrap();
    }
}

#[test]
fn log_analytics_group_mutations_respect_confirmation_order() {
    for (flags, input, stdout, stderr) in [
        (
            vec!["delete", "--log-group-id", " "],
            Some("n\n"),
            "Are you sure you want to delete this resource? [y/N]: ",
            "Abort: \n",
        ),
        (
            vec!["delete", "--log-group-id", " ", "--force"],
            None,
            "UsageError: Parameter --log-analytics-log-group-id cannot be whitespace or empty string\n",
            "",
        ),
        (
            vec!["update", "--log-group-id", "grp", "--freeform-tags", "bad"],
            Some("n\n"),
            "WARNING: Updates to freeform-tags and defined-tags will replace any existing values. Are you sure you want to continue? [y/N]: ",
            "Abort: \n",
        ),
        (
            vec!["update", "--log-group-id", "grp", "--freeform-tags", ""],
            None,
            "Parameter 'freeform_tags' must be in JSON format.\nFor help with formatting JSON input see our documentation here: https://docs.cloud.oracle.com/iaas/Content/API/SDKDocs/cliusing.htm#ManagingCLIInputandOutput\n",
            "",
        ),
    ] {
        let mut argv=vec!["log-analytics", "log-group"];
        argv.extend(flags);
        argv.extend(["--namespace-name", "store"]);
        let case: Case = serde_json::from_value(serde_json::json!({
            "id": "log-analytics-group-mutation-confirmation",
            "argv": argv,
            "stdin": input,
            "stdout": stdout,
            "stderr": stderr,
            "exitCode": 1,
        }))
        .unwrap();
        check(&case).unwrap();
    }
}

#[test]
fn data_flow_replays_plain_text_and_json_options() {
    for (command, flags, method, path, body) in [
        (
            vec![
                "application",
                "update",
                "--application-id",
                "app",
                "--force",
            ],
            vec![
                "--arguments",
                r#"one "two words"tag 'single value'"#,
                "--parameters",
                r#"z='last value' a="first=value" "#,
                "--configuration",
                r#"z=old a="two words" z=new"#,
            ],
            "PUT",
            "/20200129/applications/app",
            r#"{"arguments": ["one", "two words", "tag", "single value"], "configuration": {"a": "two words", "z": "new"}, "parameters": [{"name": "z", "value": "last value"}, {"name": "a", "value": "first=value"}]}"#,
        ),
        (
            vec![
                "run",
                "create",
                "--compartment-id",
                "comp",
                "--application-id",
                "app",
                "--display-name",
                "sample",
            ],
            vec![
                "--arguments",
                r#"["keep","two words"]"#,
                "--parameters",
                r#"[{"name":"one","value":"v"}]"#,
                "--configuration",
                r#"{"b":"2","a":"1"}"#,
            ],
            "POST",
            "/20200129/runs",
            r#"{"compartmentId": "comp", "applicationId": "app", "arguments": ["keep", "two words"], "configuration": {"b": "2", "a": "1"}, "displayName": "sample", "parameters": [{"name": "one", "value": "v"}]}"#,
        ),
        (
            vec![
                "run",
                "create",
                "--compartment-id",
                "comp",
                "--application-id",
                "app",
                "--display-name",
                "sample",
            ],
            vec!["--arguments", "first 'unclosed\nsecond\tpart"],
            "POST",
            "/20200129/runs",
            r#"{"compartmentId": "comp", "applicationId": "app", "arguments": ["first", "unclosed\nsecond\tpart"], "displayName": "sample"}"#,
        ),
    ] {
        let mut argv = vec!["data-flow"];
        argv.extend(command);
        argv.extend(flags);
        argv.extend(["--query", "data.id", "--raw-output"]);
        let case: Case = serde_json::from_value(serde_json::json!({
            "id":"data-flow-option-formats",
            "argv": argv,
            "request": {"method":method, "path":path, "body":body, "reply":{"id":"sample-id"}},
            "stdout": "sample-id\n",
            "stderr": "",
            "exitCode": 0,
        }))
        .unwrap();
        check(&case).unwrap();
    }
}

#[test]
fn data_flow_rejects_malformed_assignments_and_empty_json() {
    for (command, flag, value, stdout) in [
        (
            vec!["run","submit","--compartment-id","comp","--execute","job"],
            "--configuration",
            "a=one b",
            "Exception: Incorrect 'configuration' value, cannot proceed. Configuration should be either in a plain text format of 'param_name_1=value_1 param_name_2=value_2 ...' or a json format of '{ \"param_name_1\": \"value_1\", \"param_name_2\": \"value_2\", }, ...'\n",
        ),
        (
            vec!["application","update","--application-id","app","--force"],
            "--parameters",
            "one two three",
            "Exception: Incorrect 'parameters' value, cannot proceed. Parameters should be either in a plain text format of 'param_name_1=value_1 param_name_2=value_2 ...' or a json format of '[ { \"name\": \"param_name_1\", \"value\": \"value_1\"}, { \"name\": \"param_name_2\", \"value\": \"value_2\"}, ...]'\n",
        ),
        (
            vec!["application","update","--application-id","app","--force"],
            "--configuration",
            "",
            "Parameter 'configuration' must be in JSON format.\nFor help with formatting JSON input see our documentation here: https://docs.cloud.oracle.com/iaas/Content/API/SDKDocs/cliusing.htm#ManagingCLIInputandOutput\n",
        ),
    ] {
        let mut argv=vec!["data-flow"];
        argv.extend(command);
        argv.extend([flag,value]);
        let case: Case = serde_json::from_value(serde_json::json!({
            "id":"data-flow-invalid-option",
            "argv": argv,
            "stdout": stdout,
            "stderr": "",
            "exitCode": 1,
        }))
        .unwrap();
        check(&case).unwrap();
    }
}

#[test]
fn os_management_updates_bind_json_arrays_and_render_work_request_ids() {
    for (args, path, body, stderr) in [
        (
            vec![
                "dynamic-set",
                "update-packages",
                "--dynamic-set-id",
                "set",
                "--update-types",
                r#"["security","BUGFIX"]"#,
            ],
            "/20220901/dynamicSets/set/actions/updatePackages",
            r#"{"updateTypes": ["security", "BUGFIX"]}"#,
            "",
        ),
        (
            vec![
                "managed-instance-group",
                "install-windows-updates",
                "--group-id",
                "grp",
                "--windows-update-types",
                r#"["SECURITY"]"#,
            ],
            "/20220901/managedInstanceGroups/grp/actions/installWindowsUpdates",
            r#"{"windowsUpdateTypes": ["SECURITY"]}"#,
            "",
        ),
        (
            vec![
                "dynamic-set",
                "update-packages",
                "--dynamic-set-id",
                "set",
                "--wait-for-state",
                "SUCCEEDED",
            ],
            "/20220901/dynamicSets/set/actions/updatePackages",
            "{}",
            "Unable to wait for the work request to enter the specified state\n",
        ),
    ] {
        let mut argv = vec!["os-management-hub"];
        argv.extend(args);
        let case: Case = serde_json::from_value(serde_json::json!({
            "id":"os-management-update-work-request",
            "argv":argv,
            "request": {"path":path, "method":"POST", "status":202, "work":"work-id",
                        "body":body, "reply":null},
            "stdout": "{\n  \"opc-work-request-id\": \"work-id\"\n}\n",
            "stderr": stderr,
            "exitCode": 0,
        }))
        .unwrap();
        check(&case).unwrap();
    }
}

#[test]
fn os_management_updates_reject_invalid_update_types_before_transport() {
    let case: Case = serde_json::from_value(serde_json::json!({
        "id":"os-management-invalid-update-types",
        "argv":["os-management-hub","managed-instance-group","update-all-packages","--group-id","grp",
                "--update-types","bad"],
        "stdout": "Parameter 'update_types' must be in JSON format.\nFor help with formatting JSON input see our documentation here: https://docs.cloud.oracle.com/iaas/Content/API/SDKDocs/cliusing.htm#ManagingCLIInputandOutput\n",
        "stderr": "",
        "exitCode": 1,
    }))
    .unwrap();
    check(&case).unwrap();
}

#[test]
fn os_management_analytics_binds_repeated_filters_and_projects_metrics() {
    let case: Case = serde_json::from_value(serde_json::json!({
        "id":"os-management-analytics-filters",
        "argv":["os-management-hub","managed-instance","summarize-analytics",
                "--metric-names","total_instance_count","--metric-names","NORMAL_INSTANCE_COUNT",
                "--group-id","g","--lifecycle-env-id","env","--stage-id","stage",
                "--location-ne","EC2","--location-ne","GCP","--is-managed-by-alx","false"],
        "request":{
            "path":"/20220901/managedInstanceAnalytics?metricNames=TOTAL_INSTANCE_COUNT&metricNames=NORMAL_INSTANCE_COUNT&managedInstanceGroupId=g&lifecycleEnvironmentId=env&lifecycleStageId=stage&locationNotEqualTo=EC2&locationNotEqualTo=GCP&isManagedByAutonomousLinux=false",
            "reply":{"items":[{"name":"TOTAL_INSTANCE_COUNT","count":3},{"name":"FUTURE_METRIC","count":7},{"name":null}]},
            "next":"next",
        },
        "stdout":"{\n  \"data\": {\n    \"items\": [\n      {\n        \"count\": 3,\n        \"dimensions\": null,\n        \"name\": \"TOTAL_INSTANCE_COUNT\"\n      },\n      {\n        \"count\": 7,\n        \"dimensions\": null,\n        \"name\": \"UNKNOWN_ENUM_VALUE\"\n      },\n      {\n        \"count\": null,\n        \"dimensions\": null,\n        \"name\": null\n      }\n    ]\n  },\n  \"opc-next-page\": \"next\"\n}\n",
        "stderr":"",
        "exitCode":0,
    }))
    .unwrap();
    check(&case).unwrap();
}

#[test]
fn os_management_analytics_requires_a_metric_name() {
    let case: Case = serde_json::from_value(serde_json::json!({
        "id":"os-management-analytics-missing-metrics",
        "argv":["os-management-hub","managed-instance","summarize-analytics"],
        "stdout":"Usage: oci os-management-hub managed-instance summarize-analytics \n           [OPTIONS]\n\nError: Missing option(s) --metric-names.\n",
        "stderr":"",
        "exitCode":1,
    }))
    .unwrap();
    check(&case).unwrap();
}

#[test]
fn data_integration_weekly_schedules_send_nested_days_and_aliases() {
    for (args, method, path, body, headers) in [
        (
            vec![
                "create-weekly-frequency",
                "--workspace-id",
                "ws",
                "--application-key",
                "app",
                "--name",
                "schedule",
                "--identifier",
                "SCHEDULE",
                "--frequency",
                "weekly",
                "--days",
                r#"["MONDAY","WEDNESDAY"]"#,
                "--frequency-details-time",
                r#"{"hour":8,"minute":15}"#,
                "--is-daylight-adj-enabled",
                "false",
            ],
            "POST",
            "/20200430/workspaces/ws/applications/app/schedules",
            r#"{"frequencyDetails": {"frequency": "WEEKLY", "time": {"hour": 8, "minute": 15}, "days": ["MONDAY", "WEDNESDAY"], "modelType": "WEEKLY"}, "name": "schedule", "identifier": "SCHEDULE", "isDaylightAdjustmentEnabled": false}"#,
            serde_json::json!({}),
        ),
        (
            vec![
                "update-weekly-frequency",
                "--workspace-id",
                "ws",
                "--application-key",
                "app",
                "--schedule-key",
                "sched",
                "--key",
                "key",
                "--object-version",
                "3",
                "--force",
                "--if-match",
                "tag",
                "--days",
                r#"["FRIDAY"]"#,
            ],
            "PUT",
            "/20200430/workspaces/ws/applications/app/schedules/sched",
            r#"{"frequencyDetails": {"days": ["FRIDAY"], "modelType": "WEEKLY"}, "key": "key", "objectVersion": 3}"#,
            serde_json::json!({"if-match":"tag"}),
        ),
    ] {
        let mut argv = vec!["data-integration", "schedule"];
        argv.extend(args);
        argv.extend(["--query", "data.key", "--raw-output"]);
        let case: Case = serde_json::from_value(serde_json::json!({
            "id":"data-integration-weekly-schedule-request",
            "argv":argv,
            "request":{"method":method,"path":path,"body":body,"headers":headers,"reply":{"key":"sample-key"}},
            "stdout":"sample-key\n",
            "stderr":"",
            "exitCode":0,
        }))
        .unwrap();
        check(&case).unwrap();
    }
}

#[test]
fn data_integration_weekly_schedules_report_the_reference_days_field() {
    let case: Case = serde_json::from_value(serde_json::json!({
        "id":"data-integration-weekly-schedule-invalid-days",
        "argv":["data-integration","schedule","create-weekly-frequency","--workspace-id","ws",
                "--application-key","app","--name","schedule","--identifier","SCHEDULE","--days","bad"],
        "stdout":"Parameter 'frequency_details_days' must be in JSON format.\nFor help with formatting JSON input see our documentation here: https://docs.cloud.oracle.com/iaas/Content/API/SDKDocs/cliusing.htm#ManagingCLIInputandOutput\n",
        "stderr":"",
        "exitCode":1,
    }))
    .unwrap();
    check(&case).unwrap();
}

#[test]
fn data_integration_schedule_projects_frequency_variants() {
    use serde_json::json;

    for (wire, expected) in [
        (
            json!({"modelType":"WEEKLY","frequency":"FUTURE_FREQ","days":["MONDAY","FUTURE_DAY"],"time":{"hour":3}}),
            json!({"days":["MONDAY","UNKNOWN_ENUM_VALUE"],"frequency":"UNKNOWN_ENUM_VALUE","model-type":"WEEKLY",
                   "time":{"hour":3,"minute":null,"second":null}}),
        ),
        (
            json!({"modelType":"WEEKLY"}),
            json!({"days":null,"frequency":null,"model-type":"WEEKLY","time":null}),
        ),
        (
            json!({"modelType":"HOURLY","frequency":"HOURLY","interval":2}),
            json!({"frequency":"HOURLY","interval":2,"model-type":"HOURLY","time":null}),
        ),
        (
            json!({"modelType":"DAILY","frequency":"DAILY","interval":2,"time":{"hour":7,"second":4}}),
            json!({"frequency":"DAILY","interval":2,"model-type":"DAILY","time":{"hour":7,"minute":null,"second":4}}),
        ),
        (
            json!({"modelType":"MONTHLY","frequency":"MONTHLY","interval":3,"days":[5,17]}),
            json!({"days":[5,17],"frequency":"MONTHLY","interval":3,"model-type":"MONTHLY","time":null}),
        ),
        (
            json!({"modelType":"MONTHLY_RULE","frequency":"MONTHLY","interval":1,
                   "dayOfWeek":"SUNDAY","weekOfMonth":"FUTURE_WEEK","time":{}}),
            json!({"day-of-week":"SUNDAY","frequency":"MONTHLY","interval":1,"model-type":"MONTHLY_RULE",
                   "time":{"hour":null,"minute":null,"second":null},"week-of-month":"UNKNOWN_ENUM_VALUE"}),
        ),
        (
            json!({"modelType":"CUSTOM","frequency":"CUSTOM","customExpression":"0 0 3 * * ?"}),
            json!({"custom-expression":"0 0 3 * * ?","frequency":"CUSTOM","model-type":"CUSTOM"}),
        ),
        (
            json!({"modelType":"FUTURE_TYPE","frequency":"DAILY","time":{"hour":16}}),
            json!({"frequency":"DAILY","model-type":"UNKNOWN_ENUM_VALUE"}),
        ),
        (
            json!({"modelType":null,"frequency":"CUSTOM"}),
            json!({"frequency":"CUSTOM","model-type":null}),
        ),
    ] {
        let case: Case = serde_json::from_value(json!({
            "id":"data-integration-frequency-projection",
            "argv":["data-integration","schedule","get","--workspace-id","ws","--application-key","app",
                    "--schedule-key","sched","--query",r#"data."frequency-details""#],
            "request":{"path":"/20200430/workspaces/ws/applications/app/schedules/sched",
                       "reply":{"frequencyDetails":wire}},
            "stdout":format!("{}\n",serde_json::to_string_pretty(&expected).unwrap()),
            "stderr":"",
            "exitCode":0,
        }))
        .unwrap();
        check(&case).unwrap();
    }
}

#[test]
fn data_integration_schedule_requires_the_frequency_discriminator() {
    let case: Case = serde_json::from_value(serde_json::json!({
        "id":"data-integration-frequency-discriminator",
        "argv":["data-integration","schedule","get","--workspace-id","ws","--application-key","app","--schedule-key","sched"],
        "request":{"path":"/20200430/workspaces/ws/applications/app/schedules/sched",
                   "reply":{"frequencyDetails":{"frequency":"DAILY"}}},
        "stdout":"KeyError: 'modelType'\n",
        "stderr":"",
        "exitCode":1,
    }))
    .unwrap();
    check(&case).unwrap();
}

#[test]
fn database_patch_commands_resolve_the_db_home_before_the_signed_request() {
    for (args, path, reply, stdout) in [
        (
            vec![
                "patch",
                "get",
                "by-database",
                "--patch-id",
                "patch",
                "--query",
                "data.id",
                "--raw-output",
            ],
            "/20160918/dbHomes/home/patches/patch",
            serde_json::json!({"id":"patch"}),
            "patch\n",
        ),
        (
            vec![
                "patch-history",
                "list",
                "by-database",
                "--query",
                "data[0].id",
                "--raw-output",
            ],
            "/20160918/dbHomes/home/patchHistoryEntries",
            serde_json::json!([{"id":"history"}]),
            "history\n",
        ),
    ] {
        let mut argv = vec!["db"];
        argv.extend(args);
        argv.extend(["--database-id", "database"]);
        let case: Case = serde_json::from_value(serde_json::json!({
            "id":"database-patch-db-home-lookup",
            "argv":argv,
            "request":{"path":"/20160918/databases/database","reply":{"dbHomeId":"home"},
                       "pages":[{"path":path,"status":200,"reply":reply}]},
            "stdout":stdout,
            "stderr":"",
            "exitCode":0,
        }))
        .unwrap();
        check(&case).unwrap();
    }
}

#[test]
fn database_patch_commands_reject_missing_or_blank_db_homes() {
    for (home, stdout) in [
        (
            serde_json::Value::Null,
            "ValueError: Parameter dbHomeId cannot be None, whitespace or empty string\n",
        ),
        (
            serde_json::json!("  "),
            "UsageError: Parameter --db-home-id cannot be whitespace or empty string\n",
        ),
    ] {
        let case: Case = serde_json::from_value(serde_json::json!({
            "id":"database-patch-missing-db-home",
            "argv":["db","patch","list","by-database","--database-id","database"],
            "request":{"path":"/20160918/databases/database","reply":{"dbHomeId":home}},
            "stdout":stdout,
            "stderr":"",
            "exitCode":1,
        }))
        .unwrap();
        check(&case).unwrap();
    }
}

#[test]
fn database_patch_commands_follow_reference_validation_order() {
    for (args, request, stdout) in [
        (
            vec!["patch","get","by-database","--database-id","db","--patch-id"," "],
            Some(serde_json::json!({"path":"/20160918/databases/db","reply":{"dbHomeId":"home"}})),
            "UsageError: Parameter --patch-id cannot be whitespace or empty string\n",
        ),
        (
            vec!["patch","list","by-database","--database-id"," "],
            Some(serde_json::json!({"path":"/unused","reply":null,"expectedRequests":0})),
            "ValueError: Parameter databaseId cannot be None, whitespace or empty string\n",
        ),
        (
            vec!["patch","list","by-database"],
            None,
            "Usage: oci db patch list by-database [OPTIONS]\n\nError: Missing option(s) --database-id.\n",
        ),
    ] {
        let mut argv=vec!["db"];
        argv.extend(args);
        let case: Case = serde_json::from_value(serde_json::json!({
            "id":"database-patch-validation-order",
            "argv":argv,
            "request":request,
            "stdout":stdout,
            "stderr":"",
            "exitCode":1,
        }))
        .unwrap();
        check(&case).unwrap();
    }
}

#[test]
fn database_list_resolves_homes_before_listing_databases() {
    let case: Case = serde_json::from_value(serde_json::json!({
        "id":"database-list-resolves-db-home",
        "argv":["db","database","list","--compartment-id","compartment",
                "--query","data[0].id","--raw-output"],
        "request":{"path":"/20160918/dbHomes?compartmentId=compartment",
                   "reply":[{"id":"home"}],
                   "pages":[{"path":"/20160918/databases?compartmentId=compartment&dbHomeId=home",
                             "status":200,"reply":[{"id":"database"}]}]},
        "stdout":"database\n",
        "stderr":"",
        "exitCode":0,
    }))
    .unwrap();
    check(&case).unwrap();
}

#[test]
fn database_list_maps_display_name_and_applies_limit_across_homes() {
    let case: Case = serde_json::from_value(serde_json::json!({
        "id":"database-list-filter-and-limit",
        "argv":["db","database","list","--compartment-id","compartment",
                "--display-name","app","--limit","1","--query","data[0].id","--raw-output"],
        "request":{"path":"/20160918/dbHomes?compartmentId=compartment",
                   "reply":[{"id":"home-a"},{"id":"home-b"}],
                   "pages":[{"path":"/20160918/databases?compartmentId=compartment&dbHomeId=home-a&dbName=app",
                             "status":200,"reply":[{"id":"database-a"}]}]},
        "stdout":"database-a\n",
        "stderr":"",
        "exitCode":0,
    })).unwrap();
    check(&case).unwrap();
}

#[test]
fn database_list_returns_empty_for_compartments_without_homes() {
    let case: Case = serde_json::from_value(serde_json::json!({
        "id":"database-list-empty-homes",
        "argv":["db","database","list","--compartment-id","compartment",
                "--query","length(data)","--raw-output"],
        "request":{"path":"/20160918/dbHomes?compartmentId=compartment","reply":[]},
        "stdout":"",
        "stderr":"",
        "exitCode":0,
    }))
    .unwrap();
    check(&case).unwrap();
}

#[test]
fn database_list_follows_home_pages_before_rendering() {
    let case: Case = serde_json::from_value(serde_json::json!({
        "id":"database-list-all-pages",
        "argv":["db","database","list","--compartment-id","compartment",
                "--query","length(data)","--raw-output"],
        "request":{
            "path":"/20160918/dbHomes?compartmentId=compartment",
            "reply":[{"id":"home-a"}],"next":"home-next",
            "pages":[
                {"path":"/20160918/dbHomes?compartmentId=compartment&page=home-next","status":200,
                 "reply":[{"id":"home-b"}]},
                {"path":"/20160918/databases?compartmentId=compartment&dbHomeId=home-a","status":200,
                 "reply":[{"id":"database-a"}]},
                {"path":"/20160918/databases?compartmentId=compartment&dbHomeId=home-b","status":200,
                 "reply":[{"id":"database-c"}]}
            ]
        },
        "stdout":"2\n","stderr":"","exitCode":0
    })).unwrap();
    check(&case).unwrap();
}

#[test]
fn rover_node_request_approval_uses_fixed_update_state() {
    let row = include_str!("generated.tsv")
        .lines()
        .find(|line| line.starts_with("rover node request-approval\t"))
        .unwrap();
    let case: Case = serde_json::from_str(row.split_once('\t').unwrap().1).unwrap();
    check(&case).unwrap();
}

#[test]
fn rover_node_update_maps_fields_and_default_lifecycle_details() {
    let row = include_str!("generated.tsv")
        .lines()
        .find(|line| line.starts_with("rover node update\t"))
        .unwrap();
    let record: serde_json::Value = serde_json::from_str(row.split_once('\t').unwrap().1).unwrap();
    let case: Case = serde_json::from_value(record.clone()).unwrap();
    check(&case).unwrap();

    let mut override_record = record;
    override_record["argv"]
        .as_array_mut()
        .unwrap()
        .extend(["--lifecycle-state-details".into(), "SUBMITTED".into()]);
    let body = override_record["request"]["body"].as_str().unwrap();
    override_record["request"]["body"] = body.replace("PENDING_SUBMISSION", "SUBMITTED").into();
    let stdout = override_record["stdout"].as_str().unwrap();
    override_record["stdout"] = stdout
        .strip_prefix(
            "WARNING:Rover node will be updated with lifecycle state details PENDING_SUBMISSION\n",
        )
        .unwrap()
        .into();
    let override_case: Case = serde_json::from_value(override_record).unwrap();
    check(&override_case).unwrap();
}

#[test]
fn rover_node_add_workload_reads_then_updates_with_bucket_details() {
    let row = include_str!("generated.tsv")
        .lines()
        .find(|line| line.starts_with("rover node add-workload\t"))
        .unwrap();
    let record: serde_json::Value = serde_json::from_str(row.split_once('\t').unwrap().1).unwrap();
    assert_eq!(
        record["request"]["reply"]["compartmentId"],
        "example-compartment"
    );
    assert_eq!(
        record["request"]["reply"]["nodeWorkloads"][0]["id"],
        "prior-bucket"
    );
    assert_eq!(record["request"]["pages"][0]["method"], "PUT");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(
            record["request"]["pages"][0]["body"].as_str().unwrap()
        )
        .unwrap(),
        serde_json::json!({"nodeWorkloads":[
            {"workloadType":"BUCKET","id":"example-bucket","name":"example-bucket","compartmentId":"example-compartment","prefix":"sample-","rangeStart":"a","rangeEnd":"z"},
            {"workloadType":"BUCKET","id":"prior-bucket","name":"prior-bucket","compartmentId":"prior-compartment"}
        ]})
    );
    let mut missing_bucket = record.clone();
    let argv = missing_bucket["argv"].as_array_mut().unwrap();
    let bucket = argv
        .iter()
        .position(|value| value == "--bucket-name")
        .unwrap();
    argv.drain(bucket..=bucket + 1);
    missing_bucket["request"]["pages"] = serde_json::json!([]);
    missing_bucket["stdout"] =
        "UsageError: Parameter bucket-name cannot be whitespace or empty string\n".into();
    missing_bucket["exitCode"] = 1.into();
    let missing_bucket: Case = serde_json::from_value(missing_bucket).unwrap();
    check(&missing_bucket).unwrap();

    let mut blank_bucket = record.clone();
    let argv = blank_bucket["argv"].as_array_mut().unwrap();
    let bucket = argv
        .iter()
        .position(|value| value == "--bucket-name")
        .unwrap();
    argv[bucket + 1] = "".into();
    blank_bucket["request"]["pages"] = serde_json::json!([]);
    blank_bucket["stdout"] =
        "UsageError: Parameter bucket-name cannot be whitespace or empty string\n".into();
    blank_bucket["exitCode"] = 1.into();
    let blank_bucket: Case = serde_json::from_value(blank_bucket).unwrap();
    check(&blank_bucket).unwrap();

    let mut missing_compartment = record.clone();
    missing_compartment["request"]["reply"]
        .as_object_mut()
        .unwrap()
        .remove("compartmentId");
    missing_compartment["request"]["pages"] = serde_json::json!([]);
    missing_compartment["stdout"] =
        "ValueError: Parameter compartmentId cannot be None, whitespace or empty string\n".into();
    missing_compartment["exitCode"] = 1.into();
    let missing_compartment: Case = serde_json::from_value(missing_compartment).unwrap();
    check(&missing_compartment).unwrap();

    let mut no_existing_workloads = record.clone();
    no_existing_workloads["request"]["reply"]
        .as_object_mut()
        .unwrap()
        .remove("nodeWorkloads");
    no_existing_workloads["request"]["pages"][0]["body"] =
        r#"{"nodeWorkloads": [{"workloadType": "BUCKET", "id": "example-bucket", "name": "example-bucket", "compartmentId": "example-compartment", "prefix": "sample-", "rangeStart": "a", "rangeEnd": "z"}]}"#.into();
    let no_existing_workloads: Case = serde_json::from_value(no_existing_workloads).unwrap();
    check(&no_existing_workloads).unwrap();

    let case: Case = serde_json::from_value(record).unwrap();
    check(&case).unwrap();
}

#[test]
fn rover_node_set_secrets_prompts_and_sends_both_values() {
    let row = include_str!("generated.tsv")
        .lines()
        .find(|line| line.starts_with("rover node set-secrets\t"))
        .unwrap();
    let encoded = row.split_once('\t').unwrap().1;
    let case: Case = serde_json::from_str(encoded).unwrap();
    check(&case).unwrap();

    let prefix = "Enter super_user_password (minimum 8 characters): \nRepeat for confirmation: \nEnter unlock_passphrase (minimum 8 characters): \nRepeat for confirmation: \n";
    for (flag, prompt, input, body) in [
        (
            "--super-user-password",
            "Enter super_user_password (minimum 8 characters): \nRepeat for confirmation: \n",
            "parity-secret-one\nparity-secret-one\n",
            "{\"superUserPassword\": \"parity-secret-one\"}",
        ),
        (
            "--unlock-passphrase",
            "Enter unlock_passphrase (minimum 8 characters): \nRepeat for confirmation: \n",
            "parity-secret-two\nparity-secret-two\n",
            "{\"unlockPassphrase\": \"parity-secret-two\"}",
        ),
    ] {
        let mut selected: Case = serde_json::from_str(encoded).unwrap();
        selected.argv.push(flag.into());
        selected.stdin = Some(input.into());
        selected.stdout = format!("{prompt}{}", selected.stdout.strip_prefix(prefix).unwrap());
        selected.request.as_mut().unwrap().body = body.into();
        check(&selected).unwrap();
    }

    let mut mismatch: Case = serde_json::from_str(encoded).unwrap();
    mismatch.stdin = Some(
        "first-entry\nsecond-entry\nparity-secret-one\nparity-secret-one\nparity-secret-two\nparity-secret-two\n".into(),
    );
    mismatch.stdout = mismatch.stdout.replacen(
        "Enter unlock_passphrase (minimum 8 characters): ",
        "Error: The two entered values do not match.\nEnter super_user_password (minimum 8 characters): \nRepeat for confirmation: \nEnter unlock_passphrase (minimum 8 characters): ",
        1,
    );
    check(&mismatch).unwrap();

    let mut empty: Case = serde_json::from_str(encoded).unwrap();
    empty.stdin = Some("\n\n".into());
    empty.request = None;
    empty.stdout = "Enter super_user_password (minimum 8 characters): \nRepeat for confirmation: \nUsageError: Super user password cannot be whitespace or empty string\n".into();
    empty.exit_code = 1;
    check(&empty).unwrap();

    let mut eof: Case = serde_json::from_str(encoded).unwrap();
    eof.stdin = Some(String::new());
    eof.request = None;
    eof.stdout = "Enter super_user_password (minimum 8 characters): \nEOFError: \n".into();
    eof.exit_code = 1;
    check(&eof).unwrap();

    let mut repeat_eof: Case = serde_json::from_str(encoded).unwrap();
    repeat_eof.stdin = Some("parity-secret-one\n".into());
    repeat_eof.request = None;
    repeat_eof.stdout = "Enter super_user_password (minimum 8 characters): \nRepeat for confirmation: \nEOFError: \n".into();
    repeat_eof.exit_code = 1;
    check(&repeat_eof).unwrap();
}

#[test]
fn database_list_filters_lifecycle_state_across_all_homes_under_limit() {
    let case: Case = serde_json::from_value(serde_json::json!({
        "id":"database-list-lifecycle-state-limit",
        "argv":["db","database","list","--compartment-id","compartment",
                "--lifecycle-state","AVAILABLE","--limit","2",
                "--query","length(data)","--raw-output"],
        "request":{
            "path":"/20160918/dbHomes?compartmentId=compartment",
            "reply":[{"id":"home-a"},{"id":"home-b"}],
            "pages":[
                {"path":"/20160918/databases?compartmentId=compartment&dbHomeId=home-a&lifecycleState=AVAILABLE",
                 "status":200,"reply":[{"id":"database-a"}]},
                {"path":"/20160918/databases?compartmentId=compartment&dbHomeId=home-b&lifecycleState=AVAILABLE",
                 "status":200,"reply":[{"id":"database-b"}]}
            ]
        },
        "stdout":"2\n","stderr":"","exitCode":0
    })).unwrap();
    check(&case).unwrap();
}
