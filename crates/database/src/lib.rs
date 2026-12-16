//! Database commands: listing and patch preflight, independently
//! buildable and testable. Depends on the CLI engine and OCI core,
//! never on sibling groups.

pub mod listing;
pub mod patch;

/// Canonical paths owned by this group: database listing and the
/// patch-by-database commands whose preflight resolves the DB Home.
pub fn owns(canonical: &str) -> bool {
    canonical == "db database list"
        || (canonical.starts_with("db patch") && canonical.ends_with(" by-database"))
}
