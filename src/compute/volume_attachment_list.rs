use crate::operation::{self, Operation};
use crate::parameters::Values;
use std::collections::HashMap;

const COMMAND: &str = "compute volume-attachment list";
const INSTANCE_GET: &str = "compute instance get";

pub(crate) fn validate(command: &str, values: &Values) -> Result<(), &'static str> {
    if command == COMMAND
        && !has_value(values, "compartment_id")
        && !has_value(values, "instance_id")
    {
        return Err("UsageError: Either --compartment-id or --instance-id has to be provided");
    }
    Ok(())
}

fn has_value(values: &Values, name: &str) -> bool {
    values.get(name).is_some_and(|value| !value[0].is_empty())
}

pub(crate) fn register(leaf: Option<&str>, operations: &mut HashMap<&'static str, Operation>) {
    if leaf != Some(COMMAND) {
        return;
    }
    let mut operation = operation::generated("compute volume-attachment attach")
        .expect("generated volume attachment operation is available");
    operation.method = "GET";
    operation.body.clear();
    operation.name = "list_volume_attachments";
    operation.path = "/20160918/volumeAttachments";
    operation.path_params.clear();
    operation.response = operation::Response::Array;
    operation.query = vec![
        ("availabilityDomain", "availability_domain"),
        ("compartmentId", "compartment_id"),
        ("limit", "limit"),
        ("page", "page"),
        ("instanceId", "instance_id"),
        ("volumeId", "volume_id"),
    ];
    operation.headers.clear();
    operation.accept = Some("application/json, application/x-json-stream");
    operation.paginate = true;
    operations.insert(COMMAND, operation);
    let instance =
        operation::generated(INSTANCE_GET).expect("generated compute instance reader is available");
    operations.insert(INSTANCE_GET, instance);
}

pub(crate) fn instance_lookup<'a>(
    command: &str,
    values: &Values,
    reads: &'a HashMap<&str, Operation>,
) -> Option<&'a Operation> {
    (command == COMMAND && !has_value(values, "compartment_id")).then(|| &reads[INSTANCE_GET])
}

pub(crate) fn set_instance_compartment(params: &mut Values, data: &serde_json::Value) {
    if let Some(compartment_id) = data["compartment-id"].as_str() {
        params.insert("compartment_id".into(), vec![compartment_id.to_owned()]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_attachment_list_registers_its_generated_operations() {
        let mut operations = operation::registry();
        register(Some(COMMAND), &mut operations);
        let list = operations.get(COMMAND).unwrap();
        assert_eq!(list.method, "GET");
        assert_eq!(list.path, "/20160918/volumeAttachments");
        assert_eq!(
            list.accept,
            Some("application/json, application/x-json-stream")
        );
        let params = Values::new();
        assert_eq!(
            instance_lookup(COMMAND, &params, &operations).unwrap().name,
            operations[INSTANCE_GET].name
        );
        let mut unrelated = operation::registry();
        register(None, &mut unrelated);
        assert!(!unrelated.contains_key(COMMAND));
        assert!(!unrelated.contains_key(INSTANCE_GET));
    }

    #[test]
    fn instance_lookup_carries_compartment_into_list_request() {
        let mut params = Values::new();
        set_instance_compartment(
            &mut params,
            &serde_json::json!({"compartment-id": "compartment-1"}),
        );
        assert_eq!(params["compartment_id"], ["compartment-1"]);
        set_instance_compartment(&mut params, &serde_json::json!({}));
        assert_eq!(params["compartment_id"], ["compartment-1"]);
    }
}
