//! Custom Compute commands, independently buildable and testable.
//! Depends on the CLI engine and OCI core, never on sibling groups.

mod volume_attachment_list;

pub use volume_attachment_list::{
    instance_lookup, register, set_instance_compartment, validate, COMMAND,
};

/// Canonical paths owned by this group.
pub fn owns(canonical: &str) -> bool {
    canonical == COMMAND
}
