//! Custom Compute commands, independently buildable and testable.
//! Depends on the CLI engine and OCI core, never on sibling groups.

mod list_vnics;
mod volume_attachment_list;

use roci_cli_engine::operation::Operation;
use roci_cli_engine::parameters::Values;
use std::collections::HashMap;

pub use list_vnics::ListVnics;

const INSTANCE_GET: &str = "compute instance get";

/// Canonical command paths owned by this group. The executable
/// registers one handler for each; every other leaf keeps its
/// existing owner.
pub const COMMANDS: [&str; 2] = [volume_attachment_list::COMMAND, list_vnics::COMMAND];

/// Whether this group owns the canonical command path.
pub fn owns(canonical: &str) -> bool {
    COMMANDS.contains(&canonical)
}

/// Register the group's custom operations for the resolved leaf.
pub fn register(leaf: Option<&str>, operations: &mut HashMap<&'static str, Operation>) {
    match leaf {
        Some(volume_attachment_list::COMMAND) => volume_attachment_list::register(operations),
        Some(list_vnics::COMMAND) => list_vnics::register(operations),
        _ => {}
    }
}

/// Command-specific validation, before authentication.
pub fn validate(command: &str, values: &Values) -> Result<(), &'static str> {
    match command {
        volume_attachment_list::COMMAND => volume_attachment_list::validate(values),
        list_vnics::COMMAND => list_vnics::validate(values),
        _ => Ok(()),
    }
}

fn has_value(values: &Values, name: &str) -> bool {
    values.get(name).is_some_and(|value| !value[0].is_empty())
}

/// Both custom lists resolve the compartment from the instance when
/// only `--instance-id` is provided.
pub fn instance_lookup<'a>(
    command: &str,
    values: &Values,
    reads: &'a HashMap<&str, Operation>,
) -> Option<&'a Operation> {
    (owns(command) && !has_value(values, "compartment_id")).then(|| &reads[INSTANCE_GET])
}

pub fn set_instance_compartment(params: &mut Values, data: &serde_json::Value) {
    match data["compartment-id"].as_str() {
        Some(compartment_id) => {
            params.insert("compartment_id".into(), vec![compartment_id.to_owned()]);
        }
        None => {
            params.remove("compartment_id");
        }
    }
}

/// Start the VNIC follow-up state for `compute instance list-vnics`.
pub fn vnics_start(command: &str, values: &Values) -> Option<ListVnics> {
    (command == list_vnics::COMMAND).then(|| ListVnics::start(values))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_owns_and_registers_only_its_custom_lists() {
        assert!(owns(volume_attachment_list::COMMAND));
        assert!(owns(list_vnics::COMMAND));
        assert!(!owns("compute instance get"));

        let mut operations = roci_cli_engine::operation::registry();
        register(None, &mut operations);
        register(Some("compute instance get"), &mut operations);
        assert!(!operations.contains_key(volume_attachment_list::COMMAND));
        assert!(!operations.contains_key(list_vnics::COMMAND));
        assert!(!operations.contains_key(INSTANCE_GET));

        register(Some(list_vnics::COMMAND), &mut operations);
        assert!(operations.contains_key(list_vnics::COMMAND));
        assert!(operations.contains_key(INSTANCE_GET));

        let empty = Values::new();
        assert!(instance_lookup(list_vnics::COMMAND, &empty, &operations).is_some());
        assert!(instance_lookup(volume_attachment_list::COMMAND, &empty, &operations).is_some());
        assert!(instance_lookup("compute instance get", &empty, &operations).is_none());
        let scoped: Values = [("compartment_id".into(), vec!["compartment-1".into()])]
            .into_iter()
            .collect();
        assert!(instance_lookup(list_vnics::COMMAND, &scoped, &operations).is_none());

        assert_eq!(validate("compute instance get", &empty), Ok(()));
        assert!(vnics_start(list_vnics::COMMAND, &empty).is_some());
        assert!(vnics_start(volume_attachment_list::COMMAND, &empty).is_none());
    }

    #[test]
    fn instance_compartment_replaces_or_clears_the_parameter() {
        let mut params: Values = [("compartment_id".into(), vec![String::new()])]
            .into_iter()
            .collect();
        set_instance_compartment(
            &mut params,
            &serde_json::json!({"compartment-id": "compartment-1"}),
        );
        assert_eq!(params["compartment_id"], ["compartment-1"]);
        set_instance_compartment(&mut params, &serde_json::json!({"compartment-id": null}));
        assert!(!params.contains_key("compartment_id"));
    }
}
