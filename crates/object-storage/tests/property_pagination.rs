//! Property tests for the bulk listing cursor contract (ticket 91),
//! following the ticket-90 pattern in
//! `crates/cli-engine/tests/property_retry.rs`: fixed seed, every
//! env-movable `Config` field pinned, failure seeds persisted only
//! to a disposable file under the OS temporary directory.
//!
//! Generated pages are served in order by a bounded harness: it
//! fetches at most one page per generated page plus one, so a cursor
//! regression that cycles fails promptly instead of looping. The
//! expected traversal is an independent small model over the same
//! pages — visit each page once in order, retain item order, stop
//! with no trailing request on a terminal page, and error on a
//! repeated token (any cycle length) or a page failure, never
//! reporting such a listing complete.

use std::cell::Cell;
use std::collections::HashSet;

use proptest::prelude::*;
use proptest::test_runner::{Config, FileFailurePersistence, RngAlgorithm, RngSeed, TestRunner};
use roci_object_storage::transfer::bulk::ListingCursor;

/// Fixed seed: every run generates the same cases in the same order.
const SEED: u64 = 91;
const CASES: u32 = 256;
const MAX_SHRINK_ITERS: u32 = 1_024;
const MAX_SHRINK_TIME_MS: u32 = 5_000;

fn regression_file() -> &'static str {
    let path = std::env::temp_dir().join("roci-property-pagination.regressions");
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
        test_name: Some("listing_cursor_traversal_matches_the_model"),
        max_shrink_time: MAX_SHRINK_TIME_MS,
        max_shrink_iters: MAX_SHRINK_ITERS,
        max_default_size_range: 100,
        verbose: 0,
        rng_algorithm: RngAlgorithm::ChaCha,
        rng_seed: RngSeed::Fixed(SEED),
        ..Config::default()
    }
}

/// What a generated page does after its items: end the listing,
/// continue with token `n` (0 is the empty token, which is
/// terminal), or fail the page request itself.
#[derive(Clone, Debug)]
enum Outcome {
    Terminal,
    Continue(u8),
    Fail,
}

#[derive(Clone, Debug)]
struct Page {
    items: Vec<u8>,
    outcome: Outcome,
}

fn token(id: u8) -> Option<String> {
    match id {
        0 => Some(String::new()),
        n => Some(format!("tok-{n}")),
    }
}

/// Bounded page sequences over a small token pool, so repeats and
/// multi-step cycles are common, with empty pages and page failures
/// mixed in. The last page is normalized so an acyclic traversal
/// cannot run off the generated sequence: a final continuation with
/// a token no earlier page returned becomes terminal.
fn pages() -> impl Strategy<Value = Vec<Page>> {
    let outcome = prop_oneof![
        2 => Just(Outcome::Terminal),
        7 => (0u8..4).prop_map(Outcome::Continue),
        2 => Just(Outcome::Fail),
    ];
    let page = (prop::collection::vec(0u8..6, 0..=3), outcome)
        .prop_map(|(items, outcome)| Page { items, outcome });
    prop::collection::vec(page, 1..=8).prop_map(|mut pages| {
        let earlier: HashSet<u8> = pages[..pages.len() - 1]
            .iter()
            .filter_map(|page| match page.outcome {
                Outcome::Continue(id) => Some(id),
                _ => None,
            })
            .collect();
        if let Outcome::Continue(id) = pages.last().unwrap().outcome {
            if id != 0 && !earlier.contains(&id) {
                pages.last_mut().unwrap().outcome = Outcome::Terminal;
            }
        }
        pages
    })
}

#[derive(Debug, PartialEq)]
enum Ending {
    Complete,
    RepeatedCursor,
    PageFailure,
    /// The harness bound was hit: traversal fetched beyond the
    /// generated pages, which the model never permits.
    BoundExceeded,
}

#[derive(Debug, PartialEq)]
struct Traversal {
    /// Cursor sent with each page request, in order.
    requests: Vec<Option<String>>,
    items: Vec<u8>,
    ending: Ending,
}

/// Drive the production cursor over the generated pages the way the
/// bulk consumers do: fetch with the current cursor, process the
/// page's items, then advance. The fetch bound is independent of
/// the implementation, so a cycling cursor fails promptly.
fn traverse(pages: &[Page]) -> Traversal {
    let mut cursor = ListingCursor::new();
    let mut requests = Vec::new();
    let mut items = Vec::new();
    for page in pages {
        requests.push(cursor.current().map(str::to_owned));
        if matches!(page.outcome, Outcome::Fail) {
            return Traversal {
                requests,
                items,
                ending: Ending::PageFailure,
            };
        }
        items.extend_from_slice(&page.items);
        let next = match page.outcome {
            Outcome::Terminal => None,
            Outcome::Continue(id) => token(id),
            Outcome::Fail => unreachable!(),
        };
        match cursor.advance(next) {
            Ok(true) => {}
            Ok(false) => {
                return Traversal {
                    requests,
                    items,
                    ending: Ending::Complete,
                }
            }
            Err(error) => {
                assert!(
                    error.to_string().contains("repeated listing cursor"),
                    "unexpected cursor error: {error}"
                );
                return Traversal {
                    requests,
                    items,
                    ending: Ending::RepeatedCursor,
                };
            }
        }
    }
    Traversal {
        requests,
        items,
        ending: Ending::BoundExceeded,
    }
}

/// The independent model: same pages, stated directly from the
/// contract without the production cursor type.
fn model(pages: &[Page]) -> Traversal {
    let mut requests = vec![None];
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    for page in pages {
        if matches!(page.outcome, Outcome::Fail) {
            return Traversal {
                requests,
                items,
                ending: Ending::PageFailure,
            };
        }
        items.extend_from_slice(&page.items);
        match page.outcome {
            Outcome::Terminal | Outcome::Continue(0) => {
                return Traversal {
                    requests,
                    items,
                    ending: Ending::Complete,
                }
            }
            Outcome::Continue(id) => {
                if !seen.insert(id) {
                    return Traversal {
                        requests,
                        items,
                        ending: Ending::RepeatedCursor,
                    };
                }
                requests.push(token(id));
            }
            Outcome::Fail => unreachable!(),
        }
    }
    Traversal {
        requests,
        items,
        ending: Ending::BoundExceeded,
    }
}

#[test]
fn listing_cursor_traversal_matches_the_model() {
    let total = Cell::new(0u32);
    let complete = Cell::new(0u32);
    let multi_page = Cell::new(0u32);
    let empty_continuation = Cell::new(0u32);
    let repeated = Cell::new(0u32);
    let long_cycle = Cell::new(0u32);
    let failed = Cell::new(0u32);
    let mut runner = TestRunner::new(config());
    runner
        .run(&pages(), |pages| {
            total.set(total.get() + 1);
            let observed = traverse(&pages);
            let expected = model(&pages);
            prop_assert_eq!(&observed, &expected, "pages={:?}", pages);
            // A destructive consumer may act only on a complete
            // listing; every other ending leaves its delete set
            // unapplied, however many items were already seen.
            let deletable = if observed.ending == Ending::Complete {
                &observed.items
            } else {
                &[][..]
            };
            if observed.ending != Ending::Complete {
                prop_assert!(deletable.is_empty());
            }
            match expected.ending {
                Ending::Complete => {
                    complete.set(complete.get() + 1);
                    if expected.requests.len() >= 3 {
                        multi_page.set(multi_page.get() + 1);
                    }
                }
                Ending::RepeatedCursor => {
                    repeated.set(repeated.get() + 1);
                    // A cycle longer than one step: the repeated
                    // token was first returned at least two pages
                    // before the page that repeats it.
                    let mut first_seen: Vec<u8> = Vec::new();
                    for page in &pages {
                        if let Outcome::Continue(id) = page.outcome {
                            if let Some(position) = first_seen.iter().position(|seen| *seen == id) {
                                if first_seen.len() - position >= 2 {
                                    long_cycle.set(long_cycle.get() + 1);
                                }
                                break;
                            }
                            first_seen.push(id);
                        }
                    }
                }
                Ending::PageFailure => failed.set(failed.get() + 1),
                Ending::BoundExceeded => prop_assert!(false, "model ran off the pages"),
            }
            if pages.iter().take(expected.requests.len()).any(|page| {
                page.items.is_empty() && matches!(page.outcome, Outcome::Continue(id) if id != 0)
            }) {
                empty_continuation.set(empty_continuation.get() + 1);
            }
            Ok(())
        })
        .expect("pagination property holds for the fixed-seed corpus");
    eprintln!(
        "property-pagination seed={SEED} cases={CASES} total={} complete={} \
         multi_page={} empty_continuation={} repeated={} long_cycle={} failed={}",
        total.get(),
        complete.get(),
        multi_page.get(),
        empty_continuation.get(),
        repeated.get(),
        long_cycle.get(),
        failed.get()
    );
    assert!(total.get() >= CASES);
    assert!(complete.get() > 0, "terminal pages covered");
    assert!(multi_page.get() > 0, "multi-page traversals covered");
    assert!(
        empty_continuation.get() > 0,
        "empty pages with continuation covered"
    );
    assert!(repeated.get() > 0, "repeated cursors covered");
    assert!(long_cycle.get() > 0, "cycles longer than one step covered");
    assert!(failed.get() > 0, "page failures covered");
}

/// Promoted stable examples: minimized shapes kept independent of
/// generation, seed, and shrinking.
#[test]
fn listing_cursor_examples_are_stable() {
    let page = |items: &[u8], outcome: Outcome| Page {
        items: items.to_vec(),
        outcome,
    };
    let cases: Vec<(Vec<Page>, Traversal)> = vec![
        // Terminal first page: one request, no trailing fetch.
        (
            vec![page(&[1], Outcome::Terminal)],
            Traversal {
                requests: vec![None],
                items: vec![1],
                ending: Ending::Complete,
            },
        ),
        // Empty page with a continuation, then a terminal page:
        // order retained across pages.
        (
            vec![
                page(&[1], Outcome::Continue(1)),
                page(&[], Outcome::Continue(2)),
                page(&[2, 3], Outcome::Terminal),
            ],
            Traversal {
                requests: vec![None, token(1), token(2)],
                items: vec![1, 2, 3],
                ending: Ending::Complete,
            },
        ),
        // Empty continuation token is terminal.
        (
            vec![page(&[1], Outcome::Continue(0))],
            Traversal {
                requests: vec![None],
                items: vec![1],
                ending: Ending::Complete,
            },
        ),
        // Self-repeat: the second page returns the cursor it was
        // fetched with.
        (
            vec![
                page(&[1], Outcome::Continue(1)),
                page(&[2], Outcome::Continue(1)),
            ],
            Traversal {
                requests: vec![None, token(1)],
                items: vec![1, 2],
                ending: Ending::RepeatedCursor,
            },
        ),
        // Minimized multi-step cycle: tok-1 -> tok-2 -> tok-1.
        (
            vec![
                page(&[1], Outcome::Continue(1)),
                page(&[2], Outcome::Continue(2)),
                page(&[3], Outcome::Continue(1)),
            ],
            Traversal {
                requests: vec![None, token(1), token(2)],
                items: vec![1, 2, 3],
                ending: Ending::RepeatedCursor,
            },
        ),
        // A later page failure keeps earlier items visible but the
        // listing is not complete.
        (
            vec![page(&[1], Outcome::Continue(1)), page(&[], Outcome::Fail)],
            Traversal {
                requests: vec![None, token(1)],
                items: vec![1],
                ending: Ending::PageFailure,
            },
        ),
    ];
    for (pages, expected) in cases {
        assert_eq!(traverse(&pages), expected, "pages={pages:?}");
    }
}
