//! Property tests for shared CLI parsing invariants (ticket 92).
//!
//! Following the ticket-90 pattern (fixed seed, pinned limits, failure
//! seeds only in a disposable temporary file), generated invocations
//! are resolved through the same pure pipeline `main` uses before any
//! request or file write: global-option scan, global validation,
//! rc-alias command resolution, and leaf parameter parsing. No Python
//! reference is started per generated input; equivalence is limited
//! to spellings and placements established by pinned cases:
//! long/short/rc-alias option names (`-ns`, `-bn`, `-c`, `--cid` in
//! `tests/rc.rs`), `--flag=value` (leaf `--all=foo` and global
//! `--profile=x` cases), global flags before the service or after the
//! leaf, rc command aliases, and rc defaults overridden by explicit
//! input. One generated route (`os bucket get`, with a multiple
//! `--fields`) and one custom route (`compute instance list-vnics`)
//! are exercised. Malformed variants are generated separately and
//! their first error is compared with the ordering pinned by the
//! `invalid-inputs` fixtures.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use proptest::prelude::*;
use proptest::test_runner::{Config, FileFailurePersistence, RngAlgorithm, RngSeed, TestRunner};
use roci_cli_engine::parameters::{Failure, Values};
use roci_cli_engine::{command, global_options, parameters, parser, rc::RcFile};

/// Fixed seed: every run generates the same cases in the same order.
const SEED: u64 = 92;
const CASES: u32 = 256;
const MAX_SHRINK_ITERS: u32 = 1_024;
const MAX_SHRINK_TIME_MS: u32 = 5_000;
/// Generated argument vectors stay small enough to shrink and print.
const MAX_ARGV: usize = 24;

/// Rc fixture shared by every case: command aliases, parameter
/// aliases, and defaults for both routes' primary option, keyed by a
/// group prefix so alias spellings still find them.
const RC_TEXT: &str = "\
[OCI_CLI_COMMAND_ALIASES]
fetch=get
vnics=list-vnics
[OCI_CLI_PARAM_ALIASES]
--bname=--bucket-name
--cid=--compartment-id
[DEFAULT]
os.bucket.bucket-name=rc-bucket
compute.instance.compartment-id=rc-compartment
";

fn regression_file(name: &str) -> &'static str {
    let path = std::env::temp_dir().join(name);
    Box::leak(path.to_string_lossy().into_owned().into_boxed_str())
}

fn config(test_name: &'static str, regressions: &str) -> Config {
    Config {
        cases: CASES,
        max_local_rejects: 1_024,
        max_global_rejects: 256,
        max_flat_map_regens: 1_024,
        failure_persistence: Some(Box::new(FileFailurePersistence::Direct(regression_file(
            regressions,
        )))),
        source_file: Some(file!()),
        test_name: Some(test_name),
        max_shrink_time: MAX_SHRINK_TIME_MS,
        max_shrink_iters: MAX_SHRINK_ITERS,
        max_default_size_range: 100,
        verbose: 0,
        rng_algorithm: RngAlgorithm::ChaCha,
        rng_seed: RngSeed::Fixed(SEED),
        ..Config::default()
    }
}

/// One resolved invocation: canonical path, entered spelling, the
/// extracted global flags, and either effective leaf values or the
/// first failure as `(kind, message)`. `remaining` is what leaf
/// parsing left unconsumed (empty on success).
#[derive(Debug, PartialEq)]
struct Outcome {
    path: String,
    display: String,
    global: Vec<String>,
    result: Result<Values, (&'static str, String)>,
    remaining: Vec<String>,
}

/// The pure prefix of `main`: scan globals, validate them, resolve
/// command aliases, parse leaf parameters. Nothing here can issue a
/// request or write a file; the malformed property also snapshots a
/// scratch directory to keep that observable.
fn run(argv: &[String], rc: &RcFile) -> Outcome {
    let scanned = match parser::scan(argv.iter().cloned()) {
        Ok(scanned) => scanned,
        Err(message) => {
            return Outcome {
                path: String::new(),
                display: String::new(),
                global: Vec::new(),
                result: Err(("scan", message)),
                remaining: Vec::new(),
            }
        }
    };
    let global = scanned.global.clone();
    if let Err(error) = global_options::Options::parse(global.iter().cloned()) {
        return Outcome {
            path: String::new(),
            display: String::new(),
            global,
            result: Err(("global", error.to_string())),
            remaining: scanned.rest,
        };
    }
    let (resolved, mut args) = command::resolve(rc, scanned.rest);
    let result = match resolved.leaf {
        Some(leaf) => parameters::parse(leaf, &resolved.display, rc, args.by_ref(), false, false)
            .map_err(|failure| match failure {
                Failure::Usage(message) => ("usage", message),
                Failure::Missing(message) => ("missing", message),
            }),
        None => Err(("unresolved", resolved.path.clone())),
    };
    Outcome {
        path: resolved.path,
        display: resolved.display,
        global,
        result,
        remaining: args.collect(),
    }
}

fn rc_fixture() -> (tempfile::TempDir, RcFile) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("oci_cli_rc");
    std::fs::write(&path, RC_TEXT).unwrap();
    let mut rc = RcFile::load(Some(path.display().to_string()));
    // An explicit profile keeps `OCI_CLI_PROFILE` in the environment
    // from changing which defaults apply.
    rc.select(Some("DEFAULT".into()));
    (dir, rc)
}

fn words(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|part| part.to_string()).collect()
}

/// One abstract invocation, rendered canonically and as an equivalent
/// variant. `route` picks generated vs custom; the remaining fields
/// pick spellings, placements, and value shapes (spaces, `=`, empty).
#[derive(Clone, Debug)]
struct Case {
    custom: bool,
    primary: String,
    secondary: String,
    optional: Option<String>,
    fields: Vec<String>,
    limit: i64,
    spelling: u8,
    global_place: u8,
    alias_command: bool,
    /// 0 explicit primary, 1 omitted (rc default), 2 explicit empty.
    rc_mode: u8,
    repeat_primary: bool,
}

fn case_strategy() -> impl Strategy<Value = Case> {
    let value = prop_oneof![
        Just("bucket-1".to_string()),
        Just("my bucket".to_string()),
        Just("a=b".to_string()),
        Just("ocid1.compartment.oc1..example".to_string()),
        "[a-z][a-z0-9-]{0,11}",
    ];
    let namespace = prop_oneof![
        Just("ns-1".to_string()),
        Just("my.ns".to_string()),
        Just("a/b".to_string()),
    ];
    let optional = prop_oneof![
        2 => Just(None),
        2 => Just(Some(String::new())),
        3 => value.clone().prop_map(Some),
    ];
    let fields = prop::collection::vec(
        prop_oneof![
            Just("approximateCount".to_string()),
            Just("approximateSize".to_string()),
            Just("autoTiering".to_string()),
        ],
        0..=3,
    );
    (
        any::<bool>(),
        value,
        namespace,
        optional,
        fields,
        -1i64..=500,
        0u8..5,
        0u8..4,
        any::<bool>(),
        prop_oneof![3 => Just(0u8), 2 => Just(1u8), 2 => Just(2u8)],
        any::<bool>(),
    )
        .prop_map(
            |(
                custom,
                primary,
                secondary,
                optional,
                fields,
                limit,
                spelling,
                global_place,
                alias_command,
                rc_mode,
                repeat_primary,
            )| Case {
                custom,
                primary,
                secondary,
                optional,
                fields,
                limit,
                spelling,
                global_place,
                alias_command,
                rc_mode,
                repeat_primary,
            },
        )
}

impl Case {
    fn canonical_path(&self) -> &'static str {
        if self.custom {
            "compute instance list-vnics"
        } else {
            "os bucket get"
        }
    }

    /// The effective primary value the model expects, independent of
    /// spelling: explicit input wins, omission falls back to the rc
    /// default, and an explicit empty string is a value, not omission.
    fn expected_primary(&self) -> String {
        match self.rc_mode {
            1 if self.custom => "rc-compartment".into(),
            1 => "rc-bucket".into(),
            2 => String::new(),
            _ => self.primary.clone(),
        }
    }

    fn primary_key(&self) -> &'static str {
        if self.custom {
            "compartment_id"
        } else {
            "bucket_name"
        }
    }

    /// Leaf options in canonical spelling.
    fn canonical_options(&self) -> Vec<String> {
        let mut options = Vec::new();
        if !self.custom {
            options.extend(words(&["--namespace-name", &self.secondary]));
        }
        if self.repeat_primary && self.rc_mode != 1 {
            // A repeated single-value option keeps the last value.
            let flag = if self.custom {
                "--compartment-id"
            } else {
                "--bucket-name"
            };
            options.extend(words(&[flag, "earlier value"]));
        }
        if self.rc_mode != 1 {
            let flag = if self.custom {
                "--compartment-id"
            } else {
                "--bucket-name"
            };
            options.extend(words(&[flag, &self.expected_primary()]));
        }
        if self.custom {
            options.extend(words(&["--instance-id", &self.secondary]));
            options.extend(words(&["--limit", &self.limit.to_string()]));
            if let Some(page) = &self.optional {
                options.extend(words(&["--page", page]));
            }
        } else {
            if let Some(if_match) = &self.optional {
                options.extend(words(&["--if-match", if_match]));
            }
            for field in &self.fields {
                options.extend(words(&["--fields", field]));
            }
        }
        options
    }

    /// The same options with the generated equivalent spellings.
    fn variant_options(&self) -> Vec<String> {
        let mut options = Vec::new();
        if !self.custom {
            // -ns / --namespace / --namespace-name[=] all name the
            // namespace parameter in the embedded metadata.
            match self.spelling % 4 {
                0 => options.extend(words(&["--namespace-name", &self.secondary])),
                1 => options.extend(words(&["--namespace", &self.secondary])),
                2 => options.extend(words(&["-ns", &self.secondary])),
                _ => options.push(format!("--namespace-name={}", self.secondary)),
            }
        }
        if self.repeat_primary && self.rc_mode != 1 {
            let flag = if self.custom {
                "--compartment-id"
            } else {
                "--bucket-name"
            };
            options.extend(words(&[flag, "earlier value"]));
        }
        if self.rc_mode != 1 {
            let value = self.expected_primary();
            if self.custom {
                match self.spelling {
                    0 => options.extend(words(&["--compartment-id", &value])),
                    1 => options.extend(words(&["-c", &value])),
                    2 => options.push(format!("--compartment-id={value}")),
                    3 => options.extend(words(&["--cid", &value])),
                    _ => options.push(format!("--cid={value}")),
                }
            } else {
                match self.spelling {
                    0 => options.extend(words(&["--bucket-name", &value])),
                    1 => options.extend(words(&["--name", &value])),
                    2 => options.extend(words(&["-bn", &value])),
                    3 => options.push(format!("--bucket-name={value}")),
                    _ => options.extend(words(&["--bname", &value])),
                }
            }
        }
        if self.custom {
            options.extend(words(&["--instance-id", &self.secondary]));
            options.extend(words(&["--limit", &self.limit.to_string()]));
            if let Some(page) = &self.optional {
                options.extend(words(&["--page", page]));
            }
        } else {
            if let Some(if_match) = &self.optional {
                options.extend(words(&["--if-match", if_match]));
            }
            for field in &self.fields {
                options.extend(words(&["--fields", field]));
            }
        }
        options
    }

    fn render(&self, variant: bool) -> Vec<String> {
        let command: Vec<String> = if variant && self.alias_command {
            if self.custom {
                words(&["compute", "instance", "vnics"])
            } else {
                words(&["os", "bucket", "fetch"])
            }
        } else {
            words(&self.canonical_path().split(' ').collect::<Vec<_>>())
        };
        let options = if variant {
            self.variant_options()
        } else {
            self.canonical_options()
        };
        // Supported global placements: before the service, right
        // after the leaf, or after the leaf options.
        let global = words(&["--output", "table"]);
        let mut argv = Vec::new();
        if self.global_place == 1 {
            argv.extend(global.iter().cloned());
        }
        argv.extend(command);
        if self.global_place == 2 {
            argv.extend(global.iter().cloned());
        }
        argv.extend(options);
        if self.global_place == 3 {
            argv.extend(global);
        }
        argv
    }
}

#[test]
fn equivalent_spellings_and_placements_agree() {
    let (_dir, rc) = rc_fixture();
    let total = Cell::new(0u32);
    let generated = Cell::new(0u32);
    let custom = Cell::new(0u32);
    let aliased = Cell::new(0u32);
    let rc_default = Cell::new(0u32);
    let explicit_empty = Cell::new(0u32);
    let repeated_fields = Cell::new(0u32);
    let mut runner = TestRunner::new(config(
        "equivalent_spellings_and_placements_agree",
        "roci-property-parser.regressions",
    ));
    runner
        .run(&case_strategy(), |case| {
            total.set(total.get() + 1);
            if case.custom {
                custom.set(custom.get() + 1);
            } else {
                generated.set(generated.get() + 1);
            }
            if case.alias_command {
                aliased.set(aliased.get() + 1);
            }
            if case.rc_mode == 1 {
                rc_default.set(rc_default.get() + 1);
            }
            if case.rc_mode == 2 || case.optional.as_deref() == Some("") {
                explicit_empty.set(explicit_empty.get() + 1);
            }
            if !case.custom && case.fields.len() > 1 {
                repeated_fields.set(repeated_fields.get() + 1);
            }
            let canonical_argv = case.render(false);
            let variant_argv = case.render(true);
            prop_assert!(canonical_argv.len() <= MAX_ARGV, "{:?}", canonical_argv);
            prop_assert!(variant_argv.len() <= MAX_ARGV, "{:?}", variant_argv);
            let canonical = run(&canonical_argv, &rc);
            let variant = run(&variant_argv, &rc);
            // Canonical path, extracted globals, effective values and
            // leftover arguments agree; only the entered spelling in
            // `display` may differ, and it must be the alias spelling.
            prop_assert_eq!(&variant.path, case.canonical_path(), "{:?}", variant_argv);
            prop_assert_eq!(&variant.path, &canonical.path);
            prop_assert_eq!(&variant.global, &canonical.global);
            prop_assert_eq!(&variant.result, &canonical.result, "{:?}", variant_argv);
            prop_assert!(variant.remaining.is_empty(), "{:?}", variant.remaining);
            if case.alias_command {
                prop_assert_ne!(&variant.display, &canonical.display);
            } else {
                prop_assert_eq!(&variant.display, &canonical.display);
            }
            let values = variant.result.as_ref().expect("generated case parses");
            prop_assert_eq!(
                values.get(case.primary_key()),
                Some(&vec![case.expected_primary()]),
                "{:?}",
                variant_argv
            );
            // Omission and an explicit empty argument stay distinct.
            let optional_key = if case.custom { "page" } else { "if_match" };
            let expected_optional = case.optional.as_ref().map(|value| vec![value.clone()]);
            prop_assert_eq!(
                values.get(optional_key),
                expected_optional.as_ref(),
                "{:?}",
                variant_argv
            );
            if !case.custom {
                // Repeated values keep their generated order.
                if case.fields.is_empty() {
                    prop_assert!(!values.contains_key("fields"));
                } else {
                    prop_assert_eq!(values.get("fields"), Some(&case.fields));
                }
            }
            Ok(())
        })
        .expect("parser equivalence property holds for the fixed-seed corpus");
    eprintln!(
        "property-parser seed={SEED} cases={CASES} total={} generated={} custom={} \
         aliased={} rc_default={} explicit_empty={} repeated_fields={}",
        total.get(),
        generated.get(),
        custom.get(),
        aliased.get(),
        rc_default.get(),
        explicit_empty.get(),
        repeated_fields.get()
    );
    assert!(total.get() >= CASES);
    for (name, count) in [
        ("generated route", generated.get()),
        ("custom route", custom.get()),
        ("command alias", aliased.get()),
        ("rc default", rc_default.get()),
        ("explicit empty", explicit_empty.get()),
        ("repeated fields", repeated_fields.get()),
    ] {
        assert!(count > 0, "{name} covered");
    }
}

/// Malformed variants and the first error the reference fixtures pin
/// for each shape. `kind` selects the shape; `flip` swaps the order
/// of the two simultaneous errors where both orders are meaningful.
fn malformed(kind: u8, flip: bool, custom: bool) -> (Vec<String>, &'static str, &'static str) {
    let leaf: &[&str] = if custom {
        &["compute", "instance", "list-vnics"]
    } else {
        &["os", "bucket", "get"]
    };
    let valid: &[&str] = if custom {
        &["--compartment-id", "compartment-1"]
    } else {
        &["--namespace-name", "ns-1", "--bucket-name", "bucket-1"]
    };
    let argv = |tail: &[&str]| {
        let mut argv = words(leaf);
        argv.extend(words(tail));
        argv
    };
    match kind {
        // Missing value at the end of the leaf options.
        0 => {
            let flag = if custom {
                "--instance-id"
            } else {
                "--bucket-name"
            };
            let mut tail = words(valid);
            if !custom {
                tail.truncate(2);
            }
            tail.push(flag.into());
            (
                argv(&tail.iter().map(String::as_str).collect::<Vec<_>>()),
                "usage",
                "requires an argument",
            )
        }
        // The next token is a global flag: scan extracts it (with its
        // value) first, so the leaf option is left without a value.
        1 => {
            let flag = if custom {
                "--instance-id"
            } else {
                "--bucket-name"
            };
            let mut tail = words(valid);
            if !custom {
                tail.truncate(2);
            }
            tail.extend(words(&[flag, "--output", "table"]));
            (
                argv(&tail.iter().map(String::as_str).collect::<Vec<_>>()),
                "usage",
                "requires an argument",
            )
        }
        // Unknown option alongside otherwise valid input.
        2 => {
            let mut tail = words(valid);
            tail.push(if flip {
                "--bogus-option=x".into()
            } else {
                "--bogus-option".into()
            });
            (
                argv(&tail.iter().map(String::as_str).collect::<Vec<_>>()),
                "usage",
                "No such option '--bogus-option'",
            )
        }
        // Two errors: unknown option and missing required options.
        // The unknown option is reported first, as pinned by
        // `two-unknown-and-missing-required`.
        3 => (
            argv(&["--bogus-option"]),
            "usage",
            "No such option '--bogus-option'",
        ),
        // Two errors: unexpected positional and unknown option, in
        // either order. Positionals are deferred, so the unknown
        // option wins (`two-extra-and-unknown-option`).
        4 => {
            let tail: &[&str] = if flip {
                &["--bogus-option", "extra"]
            } else {
                &["extra", "--bogus-option"]
            };
            let mut full = words(valid);
            full.extend(words(tail));
            (
                argv(&full.iter().map(String::as_str).collect::<Vec<_>>()),
                "usage",
                "No such option '--bogus-option'",
            )
        }
        // Two errors: invalid value and unexpected positional.
        // Conversion runs before the deferred positional check
        // (`two-extra-and-invalid-int`).
        5 => {
            let invalid: &[&str] = if custom {
                &["--limit", "bad"]
            } else {
                &["--fields", "invalid"]
            };
            let mut full = words(valid);
            if flip {
                full.extend(words(&["extra"]));
                full.extend(words(invalid));
            } else {
                full.extend(words(invalid));
                full.extend(words(&["extra"]));
            }
            (
                argv(&full.iter().map(String::as_str).collect::<Vec<_>>()),
                "usage",
                "Invalid value for",
            )
        }
        // Two errors: invalid value and unknown option, either
        // order. The unknown option fails during the scan of leaf
        // options, before value conversion.
        6 => {
            let invalid: &[&str] = if custom {
                &["--limit", "bad"]
            } else {
                &["--fields", "invalid"]
            };
            let mut full = words(valid);
            if flip {
                full.extend(words(&["--bogus-option"]));
                full.extend(words(invalid));
            } else {
                full.extend(words(invalid));
                full.extend(words(&["--bogus-option"]));
            }
            (
                argv(&full.iter().map(String::as_str).collect::<Vec<_>>()),
                "usage",
                "No such option '--bogus-option'",
            )
        }
        // Two errors: invalid global value and unknown leaf option.
        // Globals validate before leaf parsing
        // (`two-enum-and-unknown`).
        7 => {
            let mut full = words(&["--output", "bogus"]);
            full.extend(words(leaf));
            full.extend(words(valid));
            full.push("--bogus-option".into());
            (full, "global", "Invalid value for '--output'")
        }
        // A flag given a value (`gen-flag-with-value` pins this on
        // `iam user list`; `os bucket get` has no `--all`).
        _ if custom => (
            argv(&["--all=foo"]),
            "usage",
            "Option '--all' does not take a value",
        ),
        _ => (
            words(&[
                "iam",
                "user",
                "list",
                "--compartment-id",
                "example",
                "--all=foo",
            ]),
            "usage",
            "Option '--all' does not take a value",
        ),
    }
}

#[test]
fn malformed_invocations_report_the_first_error_deterministically() {
    let (_dir, rc) = rc_fixture();
    let scratch = tempfile::tempdir().unwrap();
    let snapshot = |dir: &std::path::Path| {
        let mut names: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        names
    };
    let before = snapshot(scratch.path());
    let counts = RefCell::new([0u32; 9]);
    let mut runner = TestRunner::new(config(
        "malformed_invocations_report_the_first_error_deterministically",
        "roci-property-parser-malformed.regressions",
    ));
    runner
        .run(
            &(0u8..9, any::<bool>(), any::<bool>()),
            |(kind, flip, custom)| {
                counts.borrow_mut()[kind as usize] += 1;
                let (argv, want_kind, want_text) = malformed(kind, flip, custom);
                prop_assert!(argv.len() <= MAX_ARGV, "{:?}", argv);
                let first = run(&argv, &rc);
                let second = run(&argv, &rc);
                // Deterministic diagnostics: the same malformed input
                // resolves to byte-identical path, globals, failure and
                // leftovers, and never to effective values a request
                // could be built from.
                prop_assert_eq!(&first, &second, "{:?}", argv);
                let (got_kind, message) = first
                    .result
                    .as_ref()
                    .expect_err("malformed case must not parse");
                prop_assert_eq!(*got_kind, want_kind, "{:?}: {}", argv, message);
                prop_assert!(message.contains(want_text), "{:?}: {}", argv, message);
                Ok(())
            },
        )
        .expect("malformed parser property holds for the fixed-seed corpus");
    // No premature file write in the scratch directory; the harness
    // has no transport, so no request can be issued either — the
    // externally visible no-request evidence is the pinned
    // `invalid-inputs` replay and the binary-level stable example.
    assert_eq!(snapshot(scratch.path()), before);
    let counts = counts.borrow();
    eprintln!("property-parser-malformed seed={SEED} cases={CASES} counts={counts:?}");
    assert!(counts.iter().all(|count| *count > 0), "{counts:?}");
}

/// Promoted stable examples: the minimized shapes behind the
/// properties, independent of generation and seed. The first is the
/// externally visible example also asserted at binary level in
/// `tests/parser.rs` and pinned in the `invalid-inputs` parity
/// fixtures (`two-extra-and-unknown-option`).
#[test]
fn parser_boundary_examples_are_stable() {
    let (_dir, rc) = rc_fixture();
    // Extra positional plus unknown option: unknown wins.
    let outcome = run(
        &words(&["iam", "region", "list", "extra", "--bogus-option"]),
        &rc,
    );
    let (kind, message) = outcome.result.expect_err("unknown option fails");
    assert_eq!(kind, "usage");
    assert_eq!(
        message,
        "Usage: oci iam region list [OPTIONS]\n\nError: No such option '--bogus-option'."
    );
    // The minimized shape from the intentional-defect demo (unknown
    // options deferred like positionals): unknown with otherwise
    // valid input still reports the unknown option, not an extra
    // argument.
    let outcome = run(
        &words(&[
            "os",
            "bucket",
            "get",
            "--namespace-name",
            "ns-1",
            "--bucket-name",
            "bucket-1",
            "--bogus-option",
        ]),
        &rc,
    );
    let (kind, message) = outcome.result.expect_err("unknown option fails");
    assert_eq!(kind, "usage");
    assert!(
        message.contains("No such option '--bogus-option'."),
        "{message}"
    );
    // Rc default used when omitted, overridden by explicit empty.
    let omitted = run(&words(&["os", "bucket", "get", "-ns", "ns-1"]), &rc);
    assert_eq!(
        omitted.result.unwrap()["bucket_name"],
        ["rc-bucket".to_string()]
    );
    let empty = run(
        &words(&["os", "bucket", "get", "-ns", "ns-1", "--name", ""]),
        &rc,
    );
    assert_eq!(empty.result.unwrap()["bucket_name"], [String::new()]);
    // Repeated fields keep order; command alias keeps canonical path.
    let aliased = run(
        &words(&[
            "os",
            "bucket",
            "fetch",
            "--namespace",
            "ns-1",
            "--bname",
            "my bucket",
            "--fields",
            "approximateSize",
            "--fields",
            "approximateCount",
        ]),
        &rc,
    );
    assert_eq!(aliased.path, "os bucket get");
    assert_eq!(aliased.display, "os bucket fetch");
    let values: BTreeMap<_, _> = aliased.result.unwrap();
    assert_eq!(
        values["fields"],
        [
            "approximateSize".to_string(),
            "approximateCount".to_string()
        ]
    );
}
