//! Property-test pilot for the engine's retry budget (ticket 90).
//!
//! The pattern for later property tests is deliberate and bounded:
//! a fixed seed and explicit case/shrink limits in code (so `PROPTEST_*`
//! environment variables cannot widen a CI run), strategies biased to
//! the boundaries that matter instead of uniform noise, an expected
//! decision expressed from the remaining budgets rather than copied
//! from the implementation, and failure seeds persisted only to a
//! disposable file under the OS temporary directory — never into the
//! source tree. See "Property tests" in the README for how to replay
//! a minimized counterexample and promote it to a stable unit test.

use std::cell::Cell;
use std::time::Duration;

use proptest::prelude::*;
use proptest::test_runner::{Config, FileFailurePersistence, RngAlgorithm, RngSeed, TestRunner};
use roci_cli_engine::client::can_retry;

/// Fixed seed: every run generates the same cases in the same order.
/// Changing it is a reviewed change to the generated corpus, not a
/// way to make a failure go away.
const SEED: u64 = 90;
/// Bounded CI cost: this many generated cases, at most
/// `MAX_SHRINK_ITERS` shrink steps and `MAX_SHRINK_TIME_MS` of
/// shrinking after a failure.
const CASES: u32 = 256;
const MAX_SHRINK_ITERS: u32 = 1_024;
const MAX_SHRINK_TIME_MS: u32 = 5_000;
/// Elapsed-time cutoff for another attempt, in milliseconds: the
/// sender stops retrying once ten minutes have elapsed.
const CUTOFF_MS: u64 = 600_000;

/// Where proptest records the seed of a failing case so the next run
/// replays that single counterexample first. The path is stable
/// across processes on one machine (so a fresh process replays it)
/// but lives in disposable storage: deleting it resets the pilot to
/// exactly the fixed-seed corpus, and it is never committed.
fn regression_file() -> &'static str {
    let path = std::env::temp_dir().join("roci-property-retry.regressions");
    Box::leak(path.to_string_lossy().into_owned().into_boxed_str())
}

fn config() -> Config {
    // Every field that an environment variable could otherwise move
    // is pinned here; the remaining defaults (result cache) do not
    // affect which cases run.
    Config {
        cases: CASES,
        max_local_rejects: 1_024,
        max_global_rejects: 256,
        max_flat_map_regens: 1_024,
        failure_persistence: Some(Box::new(FileFailurePersistence::Direct(regression_file()))),
        source_file: Some(file!()),
        test_name: Some("retry_budget_boundaries_hold_for_generated_cases"),
        max_shrink_time: MAX_SHRINK_TIME_MS,
        max_shrink_iters: MAX_SHRINK_ITERS,
        max_default_size_range: 100,
        verbose: 0,
        rng_algorithm: RngAlgorithm::ChaCha,
        rng_seed: RngSeed::Fixed(SEED),
        ..Config::default()
    }
}

/// One generated case: `(attempt, limit, elapsed_ms)` with the
/// attempt and elapsed values biased to their boundaries. `limit`
/// favours the two limits callers actually produce (1 for
/// `--no-retry`, 8 by default); the attempt is generated as an
/// offset from the limit so the last retryable attempt
/// (`limit - 1`) and the final attempt (`limit`) are common, and
/// elapsed time favours the millisecond before, at, and after the
/// cutoff. Attempts start at 1, as in the sender loop.
fn retry_case() -> impl Strategy<Value = (i64, i64, u64)> {
    let limit = prop_oneof![3 => Just(1i64), 3 => Just(8i64), 4 => 1i64..=16];
    let offset = prop_oneof![
        4 => Just(-1i64),
        4 => Just(0i64),
        2 => Just(1i64),
        4 => -8i64..=2,
    ];
    let elapsed_ms = prop_oneof![
        2 => Just(0u64),
        4 => Just(CUTOFF_MS - 1),
        4 => Just(CUTOFF_MS),
        2 => Just(CUTOFF_MS + 1),
        4 => 0u64..=1_200_000,
    ];
    (limit, offset, elapsed_ms)
        .prop_map(|(limit, offset, elapsed)| ((limit + offset).max(1), limit, elapsed))
}

/// The expected decision, stated from the budgets a caller has left:
/// another attempt is allowed only while attempts remain and some
/// of the elapsed-time budget is still unused.
fn expected(attempt: i64, limit: i64, elapsed_ms: u64) -> bool {
    let attempts_left = limit - attempt;
    let budget_left_ms = CUTOFF_MS as i64 - elapsed_ms as i64;
    attempts_left > 0 && budget_left_ms > 0
}

#[test]
fn retry_budget_boundaries_hold_for_generated_cases() {
    // Boundary counters prove the fixed-seed corpus actually reaches
    // the edges it claims to cover; the summary line makes two runs
    // comparable case for case.
    let total = Cell::new(0u32);
    let last_retryable = Cell::new(0u32);
    let final_attempt = Cell::new(0u32);
    let before_cutoff = Cell::new(0u32);
    let at_cutoff = Cell::new(0u32);
    let mut runner = TestRunner::new(config());
    runner
        .run(&retry_case(), |(attempt, limit, elapsed_ms)| {
            total.set(total.get() + 1);
            if attempt + 1 == limit && elapsed_ms < CUTOFF_MS {
                last_retryable.set(last_retryable.get() + 1);
            }
            if attempt == limit && elapsed_ms < CUTOFF_MS {
                final_attempt.set(final_attempt.get() + 1);
            }
            if attempt < limit && elapsed_ms == CUTOFF_MS - 1 {
                before_cutoff.set(before_cutoff.get() + 1);
            }
            if attempt < limit && elapsed_ms == CUTOFF_MS {
                at_cutoff.set(at_cutoff.get() + 1);
            }
            prop_assert_eq!(
                can_retry(attempt, limit, Duration::from_millis(elapsed_ms)),
                expected(attempt, limit, elapsed_ms),
                "attempt={} limit={} elapsed_ms={}",
                attempt,
                limit,
                elapsed_ms
            );
            Ok(())
        })
        .expect("retry budget property holds for the fixed-seed corpus");
    eprintln!(
        "property-retry seed={SEED} cases={CASES} total={} last_retryable={} \
         final_attempt={} before_cutoff={} at_cutoff={}",
        total.get(),
        last_retryable.get(),
        final_attempt.get(),
        before_cutoff.get(),
        at_cutoff.get()
    );
    assert!(total.get() >= CASES);
    assert!(last_retryable.get() > 0, "last permitted attempt covered");
    assert!(final_attempt.get() > 0, "final attempt covered");
    assert!(before_cutoff.get() > 0, "millisecond before cutoff covered");
    assert!(at_cutoff.get() > 0, "elapsed cutoff covered");
}

/// The promoted-regression shape: a minimized counterexample becomes
/// a stable table case like these, kept after the defect is fixed
/// and independent of generation, seed, and shrinking.
#[test]
fn retry_budget_boundary_examples_are_stable() {
    let cases = [
        // Last attempt that may still retry, just inside the budget.
        (7, 8, CUTOFF_MS - 1, true),
        // Final permitted attempt: no retry even with time left.
        (8, 8, 0, false),
        // A single-attempt limit never retries.
        (1, 1, 0, false),
        // Attempts remain but the elapsed budget is exactly spent.
        (1, 8, CUTOFF_MS, false),
    ];
    for (attempt, limit, elapsed_ms, want) in cases {
        assert_eq!(
            can_retry(attempt, limit, Duration::from_millis(elapsed_ms)),
            want,
            "attempt={attempt} limit={limit} elapsed_ms={elapsed_ms}"
        );
    }
}
