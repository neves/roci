//! Pure multipart planning and assembly: no I/O, no command
//! values and no crate dependencies beyond `std`, so the sizing
//! arithmetic can be property-tested and bounded-verified in
//! isolation from the transfer client in `super::multipart`.
//! Sizing errors are plain messages; callers convert them
//! into the engine error type with `?`, preserving the text.

use std::collections::BTreeMap;

pub(crate) const MIB: u64 = 1024 * 1024;
pub(crate) const MAX_PARTS: u64 = 10_000;

/// Byte range of one planned multipart part. Part numbers start
/// at 1; ranges are contiguous and cover the payload exactly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartRange {
    pub number: u64,
    pub offset: u64,
    pub length: u64,
}

/// Multipart part planning for one payload.
///
/// The contract every multipart consumer relies on: the part size
/// is a positive number of MiB, raised when needed so the payload
/// needs at most 10,000 parts, and arithmetic overflow is a
/// controlled usage error rather than a wrapped size. Ranges
/// `1..=count` are contiguous, nonoverlapping and cover exactly
/// `length` bytes (a short last part included); a zero-length
/// payload plans zero parts. Inputs are `u64` throughout:
/// `from_mib` rejects an effective MiB request that is zero or
/// whose byte size is not representable in `u64`, and
/// `with_part_size` rejects a zero byte size or a payload that
/// 10,000 parts cannot cover. Property-tested in
/// `crates/object-storage/tests/property_multipart.rs`; the
/// rejection and successful-size postconditions are also
/// bounded-verified for all `u64` inputs by the opt-in Kani
/// harnesses at the end of this file (see
/// `docs/verification.md` for exactly what is proved).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MultipartPlan {
    length: u64,
    part_size: u64,
    count: u64,
}

impl MultipartPlan {
    /// Plan from an explicit `--part-size` MiB value (or the
    /// caller's default), raising it to respect the part limit.
    pub fn from_mib(
        requested_mib: Option<u64>,
        length: u64,
        default_mib: u64,
    ) -> Result<Self, &'static str> {
        let requested = requested_mib.unwrap_or(default_mib);
        // Reject before sizing: a zero request, or one whose
        // byte size cannot be represented, is a usage error
        // regardless of the payload. The raised size below is
        // at most `ceil(u64::MAX / (MAX_PARTS * MIB))`, far
        // below `u64::MAX / MIB`, so its byte size always fits.
        if requested == 0 || requested > u64::MAX / MIB {
            return Err("UsageError: --part-size must be a positive number of MiB");
        }
        let mib = requested.max(length.div_ceil(MAX_PARTS * MIB));
        // Cannot overflow, per the bound above.
        Self::with_part_size(length, mib * MIB)
    }

    /// Plan from a part size already expressed in bytes. A zero
    /// size or a payload needing more than 10,000 parts is a
    /// controlled error, never a wrapped or truncated plan.
    pub fn with_part_size(length: u64, part_size: u64) -> Result<Self, &'static str> {
        if part_size == 0 {
            return Err("UsageError: --part-size must be a positive number of MiB");
        }
        let count = length.div_ceil(part_size);
        if count > MAX_PARTS {
            return Err("Multipart upload exceeds 10000 parts");
        }
        Ok(Self {
            length,
            part_size,
            count,
        })
    }

    pub fn part_size(&self) -> u64 {
        self.part_size
    }

    pub fn count(&self) -> u64 {
        self.count
    }

    /// Range of part `number`, or `None` outside `1..=count`.
    pub fn range(&self, number: u64) -> Option<PartRange> {
        if !(1..=self.count).contains(&number) {
            return None;
        }
        // `offset < length` by construction, so neither the
        // multiplication nor the subtraction can overflow.
        let offset = (number - 1) * self.part_size;
        Some(PartRange {
            number,
            offset,
            length: (self.length - offset).min(self.part_size),
        })
    }

    /// Every planned range, in part-number order.
    pub fn ranges(&self) -> Vec<PartRange> {
        (1..=self.count)
            .map(|number| self.range(number).expect("part in plan"))
            .collect()
    }
}

/// Assembly of one multipart upload's completed parts.
///
/// Prior parts are reused through `resume` (validated against the
/// plan: in range, not duplicated, and the recorded size must
/// match the planned range), newly uploaded parts are added
/// through `record` in whatever order workers finish, and
/// `finish` releases the parts in part-number order only when
/// every planned part is present — a missing or failed required
/// part therefore prevents a completion request. Property-tested
/// in `crates/object-storage/tests/property_multipart.rs`.
pub struct MultipartAssembly<T> {
    plan: MultipartPlan,
    completed: BTreeMap<u64, T>,
}

impl<T> MultipartAssembly<T> {
    pub fn new(plan: MultipartPlan) -> Self {
        Self {
            plan,
            completed: BTreeMap::new(),
        }
    }

    /// Planned ranges not yet completed, in part-number order:
    /// exactly the parts a fresh or resumed upload must send.
    pub fn pending(&self) -> Vec<PartRange> {
        self.plan
            .ranges()
            .into_iter()
            .filter(|range| !self.completed.contains_key(&range.number))
            .collect()
    }

    /// Reuse a part already on the server, validating it against
    /// the plan before it can be committed.
    pub fn resume(
        &mut self,
        number: u64,
        size: Option<u64>,
        part: T,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let Some(range) = self.plan.range(number) else {
            return Err("ValueError: There are more parts on the server than parts to resume, please check the upload ID.".into());
        };
        if self.completed.contains_key(&number) {
            return Err("ValueError: There are more parts on the server than parts to resume, please check the upload ID.".into());
        }
        if let Some(actual) = size.filter(|actual| *actual != range.length) {
            let mib = actual as f64 / MIB as f64;
            return Err(format!("ValueError: Cannot resume upload with different part size. Parts were uploaded with a part size of {mib:?} MiB").into());
        }
        self.completed.insert(number, part);
        Ok(())
    }

    /// Record a newly uploaded part, in worker completion order.
    pub fn record(&mut self, number: u64, part: T) -> Result<(), Box<dyn std::error::Error>> {
        if self.plan.range(number).is_none() || self.completed.contains_key(&number) {
            return Err(format!("Multipart upload returned an unexpected part {number}").into());
        }
        self.completed.insert(number, part);
        Ok(())
    }

    /// Release the completed parts in part-number order for the
    /// commit request, or fail naming the first missing part.
    pub fn finish(self) -> Result<Vec<T>, Box<dyn std::error::Error>> {
        if let Some(missing) = (1..=self.plan.count).find(|n| !self.completed.contains_key(n)) {
            return Err(format!("Multipart upload is missing part {missing}").into());
        }
        Ok(self.completed.into_values().collect())
    }
}

/// Whether a payload uses multipart upload. OCI compares the
/// explicit MiB threshold with the file's byte count, so an
/// explicit `--part-size 1` makes every file longer than one byte
/// multipart; without it the threshold is the part size in bytes.
pub fn use_multipart_for(
    explicit_part_size: bool,
    no_multipart: bool,
    length: u64,
    part_size: u64,
) -> bool {
    let threshold = if explicit_part_size {
        part_size / MIB
    } else {
        part_size
    };
    !no_multipart && length > threshold
}

/// Next sequential part number for a stdin upload of unknown
/// length, refusing to submit beyond the 10,000-part limit.
pub fn next_stdin_part(completed: u64) -> Result<u64, Box<dyn std::error::Error>> {
    if completed >= MAX_PARTS {
        return Err("Multipart stdin upload exceeds 10000 parts".into());
    }
    Ok(completed + 1)
}

/// Opt-in bounded verification (ticket 96, `docs/verification.md`).
///
/// Compiled only under Kani (`--cfg kani`), so routine builds,
/// tests, clippy and coverage never see this module and Kani is
/// not a production or CI dependency. Every harness feeds fully
/// symbolic `u64` inputs — the whole documented domain, no
/// `kani::assume` narrowing — to the production calculation
/// above and asserts its contract, with `kani::cover!` proving
/// the valid, raised, at-limit and each rejected shape is
/// reachable. Harnesses are split by assertion group because
/// the SAT solver times out on the combined circuit; the
/// exact-ceiling identity of `count`, minimality of the raised
/// size and valid-input completeness are property-tested
/// rather than proved (see `docs/verification.md`). This is
/// not a whole-program proof: assembly, I/O and callers are
/// out of scope.
#[cfg(kani)]
mod kani_proofs {
    use super::*;

    /// A rejected MiB request — zero, or too large to represent
    /// in bytes — is always a controlled error, for every
    /// payload length and default.
    #[kani::proof]
    fn from_mib_rejection() {
        let requested: Option<u64> = kani::any();
        let length: u64 = kani::any();
        let default_mib: u64 = kani::any();
        let effective = requested.unwrap_or(default_mib);
        let result = MultipartPlan::from_mib(requested, length, default_mib);
        kani::cover!(result.is_err() && effective == 0);
        kani::cover!(result.is_err() && effective > u64::MAX / MIB);
        assert!(effective > 0 && effective <= u64::MAX / MIB || result.is_err());
    }

    /// A successful MiB plan is a positive whole number of MiB,
    /// at least the effective request, and its count respects
    /// the 10,000-part bound. Raised, at-limit and zero-length
    /// plans are reachable.
    #[kani::proof]
    fn from_mib_success() {
        let requested: Option<u64> = kani::any();
        let length: u64 = kani::any();
        let default_mib: u64 = kani::any();
        let effective = requested.unwrap_or(default_mib);
        let result = MultipartPlan::from_mib(requested, length, default_mib);
        kani::cover!(result.is_ok());
        kani::cover!(matches!(result, Ok(plan) if plan.part_size / MIB > effective));
        kani::cover!(matches!(result, Ok(plan) if plan.count == MAX_PARTS));
        kani::cover!(matches!(result, Ok(plan) if length == 0 && plan.count == 0));
        if let Ok(plan) = result {
            assert!(plan.part_size > 0);
            assert_eq!(plan.part_size % MIB, 0);
            assert!(plan.part_size / MIB >= effective);
            assert!(plan.count <= MAX_PARTS);
            assert_eq!(plan.length, length);
        }
    }

    /// A zero byte size is always a controlled error, an
    /// over-limit payload is reachable as a controlled error,
    /// and a successful plan keeps the size verbatim with its
    /// count respecting the bound.
    #[kani::proof]
    fn with_part_size_contract() {
        let length: u64 = kani::any();
        let part_size: u64 = kani::any();
        let result = MultipartPlan::with_part_size(length, part_size);

        kani::cover!(result.is_ok());
        kani::cover!(result.is_err() && part_size == 0);
        kani::cover!(
            result.is_err()
                && part_size > 0
                && u128::from(length) > u128::from(MAX_PARTS) * u128::from(part_size)
        );
        kani::cover!(matches!(result, Ok(plan) if plan.count == MAX_PARTS));
        kani::cover!(matches!(result, Ok(plan) if length == 0 && plan.count == 0));

        assert!(part_size > 0 || result.is_err());
        if let Ok(plan) = result {
            assert_eq!(plan.part_size, part_size);
            assert!(plan.count <= MAX_PARTS);
            assert_eq!(plan.length, length);
        }
    }

    /// Stdin part numbers are issued sequentially up to and
    /// including 10,000, then refused.
    #[kani::proof]
    fn next_stdin_part_contract() {
        let completed: u64 = kani::any();
        let result = next_stdin_part(completed);
        kani::cover!(matches!(result, Ok(MAX_PARTS)));
        kani::cover!(result.is_err());
        assert_eq!(result.is_ok(), completed < MAX_PARTS);
        if let Ok(number) = result {
            assert_eq!(number, completed + 1);
        }
    }
}
