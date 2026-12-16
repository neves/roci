use roci_cli_engine::operation::{self, Operation};
use roci_cli_engine::parameters::Values;
use std::collections::HashMap;

pub const COMMAND: &str = "compute volume-attachment list";

pub fn validate(values: &Values) -> Result<(), &'static str> {
    if !super::has_value(values, "compartment_id") && !super::has_value(values, "instance_id") {
        return Err("UsageError: Either --compartment-id or --instance-id has to be provided");
    }
    Ok(())
}

pub fn register(operations: &mut HashMap<&'static str, Operation>) {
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
    let instance = operation::generated(super::INSTANCE_GET)
        .expect("generated compute instance reader is available");
    operations.insert(super::INSTANCE_GET, instance);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_attachment_list_registers_its_generated_operations() {
        let mut operations = operation::registry();
        register(&mut operations);
        let list = operations.get(COMMAND).unwrap();
        assert_eq!(list.method, "GET");
        assert_eq!(list.path, "/20160918/volumeAttachments");
        assert_eq!(
            list.accept,
            Some("application/json, application/x-json-stream")
        );
        assert_eq!(
            validate(&Values::new()),
            Err("UsageError: Either --compartment-id or --instance-id has to be provided")
        );
        let scoped: Values = [("instance_id".into(), vec!["instance-1".into()])]
            .into_iter()
            .collect();
        assert_eq!(validate(&scoped), Ok(()));
    }
}
