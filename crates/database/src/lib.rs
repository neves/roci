//! Database commands: listing and patch preflight, independently
//! buildable and testable. Depends on the CLI engine and OCI core,
//! never on sibling groups.

pub mod listing;
pub mod patch;

/// Canonical command paths owned by this group: database listing and
/// the patch-by-database commands whose preflight resolves the DB
/// Home. The executable registers one handler for each; the
/// executable's ownership test cross-checks this list against every
/// pinned leaf the `owns` predicate claims.
pub const COMMANDS: [&str; 5] = [
    "db database list",
    "db patch get by-database",
    "db patch list by-database",
    "db patch-history get by-database",
    "db patch-history list by-database",
];

/// Whether this group owns the canonical command path.
pub fn owns(canonical: &str) -> bool {
    canonical == "db database list"
        || (canonical.starts_with("db patch") && canonical.ends_with(" by-database"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_owns_only_its_declared_commands() {
        for path in COMMANDS {
            assert!(owns(path), "{path}");
        }
        for path in ["db database get", "db patch get", "iam region list"] {
            assert!(!owns(path), "{path}");
        }
    }
}
