//! Standalone Kani entry point for the multipart plan contract.
//!
//! Includes the production source file verbatim — no copy of the
//! calculation lives here — so `kani-driver` verifies the actual
//! `MultipartPlan` code and its `#[cfg(kani)]` harnesses without
//! compiling the object-storage crate or any of its I/O
//! dependencies. See `docs/verification.md` for setup and the
//! recorded results; `scripts/kani-multipart.sh` runs this.

#[allow(dead_code)]
#[path = "../../crates/object-storage/src/transfer/plan.rs"]
mod plan;

#[allow(dead_code)]
fn main() {}
