//! Property tests for multipart upload invariants (ticket 94),
//! following the ticket-90 pattern in
//! `crates/cli-engine/tests/property_retry.rs`: fixed seed, every
//! env-movable `Config` field pinned, failure seeds persisted only
//! to disposable files under the OS temporary directory.
//!
//! Planning is checked against independent `u128` range arithmetic
//! with numeric lengths only — no huge payload is allocated.
//! Assembly scenarios generate prior completed parts, missing,
//! failed and reordered part results, and compare resumed reuse,
//! pending ranges and completion eligibility with an oracle built
//! from the observed successful parts. Representative upload and
//! resume traces are replayed through the loopback recorder in
//! `tests/object_transfer.rs`, which pins signed targets,
//! checksums and final status.

use std::cell::Cell;
use std::collections::BTreeMap;

use proptest::prelude::*;
use proptest::test_runner::{Config, FileFailurePersistence, RngAlgorithm, RngSeed, TestRunner};
use roci_object_storage::transfer::multipart::{
    next_stdin_part, use_multipart_for, MultipartAssembly, MultipartPlan, PartRange,
};

/// Fixed seed: every run generates the same cases in the same order.
const SEED: u64 = 94;
const CASES: u32 = 256;
const MAX_SHRINK_ITERS: u32 = 1_024;
const MAX_SHRINK_TIME_MS: u32 = 5_000;
const MIB: u64 = 1024 * 1024;
const MAX_PARTS: u64 = 10_000;

fn regression_file(name: &str) -> &'static str {
    let path = std::env::temp_dir().join(name);
    Box::leak(path.to_string_lossy().into_owned().into_boxed_str())
}

fn config(test_name: &'static str, regressions: &'static str) -> Config {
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

/// Independent range oracle in `u128`, so overflow in the
/// production `u64` arithmetic cannot be mirrored here.
fn oracle_ranges(length: u64, part_size: u64) -> Vec<PartRange> {
    let (length, part_size) = (u128::from(length), u128::from(part_size));
    let count = length.div_ceil(part_size);
    (1..=count)
        .map(|number| {
            let offset = (number - 1) * part_size;
            PartRange {
                number: number as u64,
                offset: offset as u64,
                length: (length - offset).min(part_size) as u64,
            }
        })
        .collect()
}

/// Expected plan from MiB inputs, or `None` for a controlled error.
fn oracle_from_mib(
    requested: Option<u64>,
    length: u64,
    default_mib: u64,
) -> Option<(u64, Vec<PartRange>)> {
    let requested = u128::from(requested.unwrap_or(default_mib));
    let raised = u128::from(length).div_ceil(u128::from(MAX_PARTS * MIB));
    let bytes = requested.max(raised) * u128::from(MIB);
    if requested == 0 || bytes == 0 || bytes > u128::from(u64::MAX) {
        return None;
    }
    let part_size = bytes as u64;
    Some((part_size, oracle_ranges(length, part_size)))
}

/// Expected plan from a byte part size, or `None` for a
/// controlled error (zero size, or over the 10,000-part limit).
fn oracle_with_part_size(length: u64, part_size: u64) -> Option<Vec<PartRange>> {
    if part_size == 0 || u128::from(length).div_ceil(u128::from(part_size)) > u128::from(MAX_PARTS)
    {
        return None;
    }
    Some(oracle_ranges(length, part_size))
}

fn boundary_length() -> impl Strategy<Value = u64> {
    prop_oneof![
        3 => prop::sample::select(vec![
            0,
            1,
            2,
            MIB - 1,
            MIB,
            MIB + 1,
            2 * MIB,
            2 * MIB + 1,
            MAX_PARTS,
            MAX_PARTS + 1,
            MAX_PARTS * MIB - 1,
            MAX_PARTS * MIB,
            MAX_PARTS * MIB + 1,
            u64::MAX - 1,
            u64::MAX,
        ]),
        2 => 0u64..=3 * MIB,
        1 => any::<u64>(),
    ]
}

fn boundary_mib() -> impl Strategy<Value = u64> {
    prop_oneof![
        3 => prop::sample::select(vec![
            0,
            1,
            2,
            10,
            128,
            u64::MAX / MIB,
            u64::MAX / MIB + 1,
            u64::MAX,
        ]),
        1 => 0u64..=256,
        1 => any::<u64>(),
    ]
}

#[derive(Clone, Debug)]
struct PlanScenario {
    length: u64,
    requested: Option<u64>,
    default_mib: u64,
    byte_part_size: u64,
    explicit: bool,
    no_multipart: bool,
    stdin_completed: u64,
}

fn plan_scenario() -> impl Strategy<Value = PlanScenario> {
    (
        boundary_length(),
        prop::option::of(boundary_mib()),
        boundary_mib(),
        prop_oneof![
            3 => prop::sample::select(vec![0, 1, 2, 3, MIB, 2 * MIB, u64::MAX]),
            1 => 0u64..=4096,
            1 => any::<u64>(),
        ],
        any::<bool>(),
        prop_oneof![3 => Just(false), 1 => Just(true)],
        prop_oneof![
            3 => prop::sample::select(vec![0, 1, MAX_PARTS - 1, MAX_PARTS, MAX_PARTS + 1, u64::MAX]),
            1 => 0u64..=2 * MAX_PARTS,
        ],
    )
        .prop_map(
            |(
                length,
                requested,
                default_mib,
                byte_part_size,
                explicit,
                no_multipart,
                stdin_completed,
            )| PlanScenario {
                length,
                requested,
                default_mib,
                byte_part_size,
                explicit,
                no_multipart,
                stdin_completed,
            },
        )
}

#[test]
fn multipart_planning_matches_the_oracle() {
    let total = Cell::new(0u32);
    let zero = Cell::new(0u32);
    let exact = Cell::new(0u32);
    let short_last = Cell::new(0u32);
    let at_limit = Cell::new(0u32);
    let over_limit = Cell::new(0u32);
    let overflow = Cell::new(0u32);
    let invalid = Cell::new(0u32);
    let raised = Cell::new(0u32);
    let quirk = Cell::new(0u32);
    let stdin_limit = Cell::new(0u32);
    let bump = |cell: &Cell<u32>| cell.set(cell.get() + 1);
    let mut runner = TestRunner::new(config(
        "multipart_planning_matches_the_oracle",
        "roci-property-multipart-plan.regressions",
    ));
    runner
        .run(&plan_scenario(), |scenario| {
            total.set(total.get() + 1);
            let mut at_limit_case = false;
            let mut invalid_case = false;
            let PlanScenario {
                length,
                requested,
                default_mib,
                byte_part_size,
                explicit,
                no_multipart,
                stdin_completed,
            } = scenario;

            // MiB planning: size raised for the part limit,
            // overflow and zero are controlled errors, ranges
            // cover the payload exactly within the limit.
            match (
                MultipartPlan::from_mib(requested, length, default_mib),
                oracle_from_mib(requested, length, default_mib),
            ) {
                (Ok(plan), Some((part_size, ranges))) => {
                    prop_assert_eq!(plan.part_size(), part_size);
                    prop_assert_eq!(plan.count(), ranges.len() as u64);
                    prop_assert!(plan.count() <= MAX_PARTS);
                    prop_assert_eq!(plan.ranges(), ranges.clone());
                    for range in &ranges {
                        prop_assert_eq!(plan.range(range.number), Some(*range));
                    }
                    prop_assert_eq!(plan.range(0), None);
                    prop_assert_eq!(plan.range(plan.count() + 1), None);
                    if length == 0 {
                        bump(&zero);
                    }
                    if length > 0 && length % part_size == 0 {
                        bump(&exact);
                    }
                    if ranges.last().is_some_and(|last| last.length < part_size) {
                        bump(&short_last);
                    }
                    if plan.count() == MAX_PARTS {
                        at_limit_case = true;
                    }
                    let asked = requested.unwrap_or(default_mib);
                    if part_size / MIB > asked {
                        bump(&raised);
                    }
                }
                (Err(error), None) => {
                    prop_assert!(
                        error.to_string().contains("positive number of MiB"),
                        "{error}"
                    );
                    let asked = requested.unwrap_or(default_mib);
                    if asked > u64::MAX / MIB {
                        bump(&overflow);
                    } else {
                        invalid_case = true;
                    }
                }
                (plan, expected) => {
                    prop_assert!(
                        false,
                        "plan={plan:?} expected={expected:?} scenario={scenario:?}"
                    );
                }
            }

            // Byte-size planning: the 10,000-part limit and a zero
            // size are controlled errors, never truncated plans.
            match (
                MultipartPlan::with_part_size(length, byte_part_size),
                oracle_with_part_size(length, byte_part_size),
            ) {
                (Ok(plan), Some(ranges)) => {
                    prop_assert_eq!(plan.part_size(), byte_part_size);
                    prop_assert_eq!(plan.ranges(), ranges);
                    if plan.count() == MAX_PARTS {
                        at_limit_case = true;
                    }
                }
                (Err(error), None) => {
                    if byte_part_size == 0 {
                        prop_assert!(error.to_string().contains("positive"), "{error}");
                        invalid_case = true;
                    } else {
                        prop_assert!(error.to_string().contains("10000 parts"), "{error}");
                        bump(&over_limit);
                    }
                }
                (plan, expected) => {
                    prop_assert!(
                        false,
                        "plan={plan:?} expected={expected:?} scenario={scenario:?}"
                    );
                }
            }

            // The explicit-threshold quirk stays compatible: an
            // explicit MiB value is compared with the byte count.
            let threshold = if explicit {
                u128::from(byte_part_size) / u128::from(MIB)
            } else {
                u128::from(byte_part_size)
            };
            prop_assert_eq!(
                use_multipart_for(explicit, no_multipart, length, byte_part_size),
                !no_multipart && u128::from(length) > threshold
            );
            if explicit
                && !no_multipart
                && length > byte_part_size / MIB
                && length <= byte_part_size
            {
                bump(&quirk);
            }

            if at_limit_case {
                bump(&at_limit);
            }
            if invalid_case {
                bump(&invalid);
            }

            // Stdin part numbers stop at the service limit.
            match next_stdin_part(stdin_completed) {
                Ok(number) => prop_assert_eq!(number, stdin_completed + 1),
                Err(error) => {
                    prop_assert!(stdin_completed >= MAX_PARTS);
                    prop_assert!(error.to_string().contains("10000 parts"), "{error}");
                    bump(&stdin_limit);
                }
            }
            Ok(())
        })
        .expect("multipart planning property holds for the fixed-seed corpus");
    eprintln!(
        "property-multipart-plan seed={SEED} cases={CASES} total={} zero={} exact={} \
         short_last={} at_limit={} over_limit={} overflow={} invalid={} raised={} \
         quirk={} stdin_limit={}",
        total.get(),
        zero.get(),
        exact.get(),
        short_last.get(),
        at_limit.get(),
        over_limit.get(),
        overflow.get(),
        invalid.get(),
        raised.get(),
        quirk.get(),
        stdin_limit.get()
    );
    assert!(total.get() >= CASES);
    for (count, label) in [
        (zero.get(), "zero-length payload"),
        (exact.get(), "exact multiple"),
        (short_last.get(), "short last part"),
        (at_limit.get(), "10,000-part limit"),
        (over_limit.get(), "over-limit rejection"),
        (overflow.get(), "overflow rejection"),
        (invalid.get(), "invalid size rejection"),
        (raised.get(), "part size raised for the limit"),
        (quirk.get(), "explicit threshold quirk zone"),
        (stdin_limit.get(), "stdin part limit"),
    ] {
        assert!(count > 0, "{label} covered");
    }
}

#[derive(Clone, Debug)]
struct PriorPart {
    number: u64,
    /// 0 = no recorded size, 1 = planned size, 2 = wrong size.
    size_mode: u8,
}

#[derive(Clone, Debug)]
struct AssemblyScenario {
    length: u64,
    part_size: u64,
    prior: Vec<PriorPart>,
    /// Per pending part: 0 = success, 1 = failed, 2 = missing.
    outcomes: Vec<u8>,
    /// Worker completion order keys, per pending part.
    order_keys: Vec<u16>,
    /// 0 = none, 1 = duplicate record, 2 = record past the plan,
    /// 3 = record part zero.
    extra_record: u8,
}

fn assembly_scenario() -> impl Strategy<Value = AssemblyScenario> {
    (
        prop_oneof![1 => Just(0u64), 1 => Just(1u64), 6 => 0u64..=48],
        prop_oneof![2 => prop::sample::select(vec![1u64, 2, 3, 4]), 1 => 1u64..=12],
        prop::collection::vec(
            (
                prop_oneof![4 => 0u64..=6, 1 => 0u64..=50],
                prop_oneof![2 => Just(1u8), 1 => Just(0u8), 1 => Just(2u8)],
            )
                .prop_map(|(number, size_mode)| PriorPart { number, size_mode }),
            0..=8,
        ),
        prop::collection::vec(
            prop_oneof![3 => Just(0u8), 1 => Just(1u8), 1 => Just(2u8)],
            64,
        ),
        prop::collection::vec(any::<u16>(), 64),
        0u8..4,
    )
        .prop_map(
            |(length, part_size, prior, outcomes, order_keys, extra_record)| AssemblyScenario {
                length,
                part_size,
                prior,
                outcomes,
                order_keys,
                extra_record,
            },
        )
}

#[test]
fn multipart_assembly_matches_the_oracle() {
    let total = Cell::new(0u32);
    let resumed = Cell::new(0u32);
    let resumed_all = Cell::new(0u32);
    let duplicate_prior = Cell::new(0u32);
    let out_of_range_prior = Cell::new(0u32);
    let wrong_size = Cell::new(0u32);
    let reordered = Cell::new(0u32);
    let failed_blocks = Cell::new(0u32);
    let missing_blocks = Cell::new(0u32);
    let complete = Cell::new(0u32);
    let extra_rejected = Cell::new(0u32);
    let bump = |cell: &Cell<u32>| cell.set(cell.get() + 1);
    let mut runner = TestRunner::new(config(
        "multipart_assembly_matches_the_oracle",
        "roci-property-multipart-assembly.regressions",
    ));
    runner
        .run(&assembly_scenario(), |scenario| {
            total.set(total.get() + 1);
            let plan = MultipartPlan::with_part_size(scenario.length, scenario.part_size)
                .expect("generated plan is within the limit");
            let ranges = oracle_ranges(scenario.length, scenario.part_size);
            let mut assembly = MultipartAssembly::new(plan);

            let mut duplicate_case = false;
            let mut out_of_range_case = false;
            let mut wrong_size_case = false;
            // Resumed reuse: the oracle accepts a prior part only
            // in range, once, with a matching recorded size.
            let mut accepted: BTreeMap<u64, String> = BTreeMap::new();
            for prior in &scenario.prior {
                let range = ranges.iter().find(|range| range.number == prior.number);
                let size = match (prior.size_mode, range) {
                    (0, _) => None,
                    (1, Some(range)) => Some(range.length),
                    (1, None) => Some(scenario.part_size),
                    (_, Some(range)) => Some(range.length + 1),
                    (_, None) => Some(1),
                };
                let etag = format!("prior-{}", prior.number);
                let result = assembly.resume(prior.number, size, etag.clone());
                let eligible = range.is_some()
                    && !accepted.contains_key(&prior.number)
                    && size.is_none_or(|size| size == range.expect("range").length);
                if eligible {
                    prop_assert!(result.is_ok(), "scenario={scenario:?}");
                    accepted.insert(prior.number, etag);
                } else {
                    let error = result.expect_err("ineligible prior part is rejected");
                    if range.is_none() {
                        prop_assert!(error.to_string().contains("more parts"), "{error}");
                        out_of_range_case = true;
                    } else if accepted.contains_key(&prior.number) {
                        prop_assert!(error.to_string().contains("more parts"), "{error}");
                        duplicate_case = true;
                    } else {
                        prop_assert!(error.to_string().contains("different part size"), "{error}");
                        wrong_size_case = true;
                    }
                }
            }
            if duplicate_case {
                bump(&duplicate_prior);
            }
            if out_of_range_case {
                bump(&out_of_range_prior);
            }
            if wrong_size_case {
                bump(&wrong_size);
            }
            if !accepted.is_empty() {
                bump(&resumed);
            }

            // Pending is exactly the complement of the reused set.
            let pending: Vec<PartRange> = ranges
                .iter()
                .filter(|range| !accepted.contains_key(&range.number))
                .copied()
                .collect();
            prop_assert_eq!(assembly.pending(), pending.clone());
            if pending.is_empty() && plan.count() > 0 {
                bump(&resumed_all);
            }

            // New parts complete in generated worker order; failed
            // and missing parts are never recorded.
            let mut order: Vec<usize> = (0..pending.len()).collect();
            order.sort_by_key(|index| scenario.order_keys[*index]);
            let mut recorded: Vec<u64> = Vec::new();
            for index in order {
                if scenario.outcomes[index] == 0 {
                    let number = pending[index].number;
                    assembly
                        .record(number, format!("new-{number}"))
                        .expect("pending part records");
                    accepted.insert(number, format!("new-{number}"));
                    recorded.push(number);
                }
            }
            if recorded.len() > 1 && !recorded.windows(2).all(|pair| pair[0] < pair[1]) {
                bump(&reordered);
            }

            // Unexpected records are rejected without corrupting
            // the assembly.
            let extra = match scenario.extra_record {
                1 => recorded.first().copied(),
                2 => Some(plan.count() + 1),
                3 => Some(0),
                _ => None,
            };
            if let Some(number) = extra {
                let error = assembly
                    .record(number, "extra".to_owned())
                    .expect_err("unexpected part is rejected");
                prop_assert!(error.to_string().contains("unexpected part"), "{error}");
                bump(&extra_rejected);
            }

            // Completion eligibility from observed successes only:
            // a missing or failed required part releases nothing,
            // otherwise the commit list is in part-number order.
            let first_missing = (1..=plan.count()).find(|number| !accepted.contains_key(number));
            match (assembly.finish(), first_missing) {
                (Ok(parts), None) => {
                    let expected: Vec<String> = (1..=plan.count())
                        .map(|number| accepted[&number].clone())
                        .collect();
                    prop_assert_eq!(parts, expected);
                    bump(&complete);
                }
                (Err(error), Some(missing)) => {
                    prop_assert_eq!(
                        error.to_string(),
                        format!("Multipart upload is missing part {missing}")
                    );
                    let pending_index = pending
                        .iter()
                        .position(|range| range.number == missing)
                        .expect("missing part was pending");
                    if scenario.outcomes[pending_index] == 1 {
                        bump(&failed_blocks);
                    } else {
                        bump(&missing_blocks);
                    }
                }
                (finished, missing) => {
                    prop_assert!(
                        false,
                        "finished={finished:?} missing={missing:?} scenario={scenario:?}"
                    );
                }
            }
            Ok(())
        })
        .expect("multipart assembly property holds for the fixed-seed corpus");
    eprintln!(
        "property-multipart-assembly seed={SEED} cases={CASES} total={} resumed={} \
         resumed_all={} duplicate_prior={} out_of_range_prior={} wrong_size={} \
         reordered={} failed_blocks={} missing_blocks={} complete={} extra_rejected={}",
        total.get(),
        resumed.get(),
        resumed_all.get(),
        duplicate_prior.get(),
        out_of_range_prior.get(),
        wrong_size.get(),
        reordered.get(),
        failed_blocks.get(),
        missing_blocks.get(),
        complete.get(),
        extra_rejected.get()
    );
    assert!(total.get() >= CASES);
    for (count, label) in [
        (resumed.get(), "resumed part reuse"),
        (resumed_all.get(), "all parts resumed"),
        (duplicate_prior.get(), "duplicate prior rejection"),
        (out_of_range_prior.get(), "out-of-range prior rejection"),
        (wrong_size.get(), "wrong-size prior rejection"),
        (reordered.get(), "reordered worker completion"),
        (failed_blocks.get(), "failed part blocks completion"),
        (missing_blocks.get(), "missing part blocks completion"),
        (complete.get(), "ordered completion"),
        (extra_rejected.get(), "unexpected record rejection"),
    ] {
        assert!(count > 0, "{label} covered");
    }
}

/// Promoted stable examples: boundary shapes and the recorded
/// resume example, independent of generation, seed and shrinking.
#[test]
fn multipart_examples_are_stable() {
    // Zero, exact multiple and short last part.
    let plan = MultipartPlan::from_mib(Some(1), 0, 128).unwrap();
    assert_eq!(plan.count(), 0);
    assert_eq!(plan.ranges(), []);
    let plan = MultipartPlan::from_mib(Some(1), 2 * MIB, 128).unwrap();
    assert_eq!(
        plan.ranges(),
        [
            PartRange {
                number: 1,
                offset: 0,
                length: MIB
            },
            PartRange {
                number: 2,
                offset: MIB,
                length: MIB
            },
        ]
    );
    let plan = MultipartPlan::from_mib(Some(1), 2 * MIB + 1, 128).unwrap();
    assert_eq!(plan.range(3).unwrap().length, 1);

    // The 10,000-part limit: exact fit, one over with a byte size,
    // and a MiB size raised to stay within it.
    let plan = MultipartPlan::with_part_size(MAX_PARTS, 1).unwrap();
    assert_eq!(plan.count(), MAX_PARTS);
    assert_eq!(plan.range(MAX_PARTS).unwrap().offset, MAX_PARTS - 1);
    assert!(MultipartPlan::with_part_size(MAX_PARTS + 1, 1)
        .unwrap_err()
        .to_string()
        .contains("10000 parts"));
    let plan = MultipartPlan::from_mib(Some(1), MAX_PARTS * MIB + 1, 128).unwrap();
    assert_eq!(plan.part_size(), 2 * MIB);
    assert_eq!(plan.count(), 5_001);

    // Invalid sizes and overflow are controlled errors.
    for requested in [Some(0), Some(u64::MAX), Some(u64::MAX / MIB + 1), None] {
        let default = if requested.is_none() { 0 } else { 128 };
        assert!(MultipartPlan::from_mib(requested, MIB, default)
            .unwrap_err()
            .to_string()
            .contains("positive number of MiB"));
    }
    assert!(MultipartPlan::with_part_size(MIB, 0).is_err());

    // The explicit-threshold quirk: `--part-size 1` makes a
    // two-byte file multipart, the default threshold does not.
    assert!(use_multipart_for(true, false, 2, MIB));
    assert!(!use_multipart_for(true, false, 1, MIB));
    assert!(!use_multipart_for(false, false, MIB, MIB));
    assert!(use_multipart_for(false, false, MIB + 1, MIB));
    assert!(!use_multipart_for(true, true, 2, MIB));

    // Stdin numbering stops at the limit.
    assert_eq!(next_stdin_part(MAX_PARTS - 1).unwrap(), MAX_PARTS);
    assert!(next_stdin_part(MAX_PARTS).is_err());

    // Recorded resume example (mirrors
    // `resume_put_reads_all_part_pages_and_uploads_only_missing_parts`
    // in `tests/object_transfer.rs`): part 1 is reused, only the
    // short part 2 is pending, and the commit metadata is ordered.
    let plan = MultipartPlan::from_mib(Some(1), MIB + 2, 128).unwrap();
    let mut assembly = MultipartAssembly::new(plan);
    assembly.resume(1, Some(MIB), "existing").unwrap();
    assert_eq!(
        assembly.pending(),
        [PartRange {
            number: 2,
            offset: MIB,
            length: 2
        }]
    );
    assembly.record(2, "added").unwrap();
    let commit: Vec<(u64, &str)> = assembly
        .finish()
        .unwrap()
        .into_iter()
        .enumerate()
        .map(|(index, etag)| (index as u64 + 1, etag))
        .collect();
    assert_eq!(commit, [(1, "existing"), (2, "added")]);

    // Minimized counterexample from the intentional-defect demo:
    // a one-byte payload whose only part failed must not finish.
    let assembly = MultipartAssembly::<&str>::new(MultipartPlan::with_part_size(1, 1).unwrap());
    assert_eq!(
        assembly.finish().unwrap_err().to_string(),
        "Multipart upload is missing part 1"
    );

    // A missing or failed required part prevents completion;
    // reordered successes still commit in part-number order.
    let plan = MultipartPlan::with_part_size(3, 1).unwrap();
    let mut assembly = MultipartAssembly::new(plan);
    assembly.record(3, "three").unwrap();
    assembly.record(1, "one").unwrap();
    assert_eq!(
        assembly.finish().unwrap_err().to_string(),
        "Multipart upload is missing part 2"
    );
    let mut assembly = MultipartAssembly::new(plan);
    for (number, etag) in [(3, "three"), (1, "one"), (2, "two")] {
        assembly.record(number, etag).unwrap();
    }
    assert_eq!(assembly.finish().unwrap(), ["one", "two", "three"]);

    // Resume validation messages stay exact.
    let mut assembly = MultipartAssembly::new(plan);
    assembly.resume(1, Some(1), "one").unwrap();
    for (number, size, message) in [
        (1, Some(1), "more parts on the server"),
        (4, None, "more parts on the server"),
        (2, Some(2), "different part size"),
    ] {
        assert!(assembly
            .resume(number, size, "x")
            .unwrap_err()
            .to_string()
            .contains(message));
    }
}

/// Kani counterexample from the ticket-96 defect experiment
/// (`docs/verification.md`): with the part bound weakened to
/// `count > MAX_PARTS + 1` in a disposable copy, Kani refuted
/// `plan.count <= MAX_PARTS` with `length = 10_001`,
/// `part_size = 1`. The original calculation rejects that
/// exact input, and raising the MiB size keeps the analogous
/// payload within the bound.
#[test]
fn kani_counterexample_is_rejected_by_the_original_plan() {
    assert_eq!(
        MultipartPlan::with_part_size(10_001, 1)
            .unwrap_err()
            .to_string(),
        "Multipart upload exceeds 10000 parts"
    );
    let plan = MultipartPlan::from_mib(Some(1), MAX_PARTS * MIB + 1, 128).unwrap();
    assert_eq!(plan.part_size(), 2 * MIB);
    assert!(plan.count() <= MAX_PARTS);
}
