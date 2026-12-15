use crate::operation::{self, Operation};
use crate::output::StdoutError;
use crate::parameters::Values;

pub(crate) fn node_lookup(update: &Operation) -> Option<Operation> {
    update.lookup_rover_node.then(|| {
        operation::generated("rover node show").expect("generated Rover node reader is available")
    })
}

pub(crate) fn update_body(
    operation: &Operation,
    args: &Values,
    params: &mut Values,
    node: &serde_json::Value,
) -> crate::Result<Vec<u8>> {
    let compartment_id = node["compartment-id"].as_str().ok_or_else(|| {
        StdoutError(
            "ValueError: Parameter compartmentId cannot be None, whitespace or empty string".into(),
        )
    })?;
    let Some(bucket_name) = args.get("bucket_name").map(|value| value[0].as_str()) else {
        return Err(StdoutError(
            "UsageError: Parameter bucket-name cannot be whitespace or empty string".into(),
        )
        .into());
    };
    if bucket_name.trim().is_empty() {
        return Err(StdoutError(
            "UsageError: Parameter bucket-name cannot be whitespace or empty string".into(),
        )
        .into());
    }
    let mut workload = serde_json::json!({
        "workloadType": "BUCKET",
        "id": bucket_name,
        "name": bucket_name,
        "compartmentId": compartment_id,
        "prefix": args.get("prefix").map(|v| v[0].clone()),
        "rangeStart": args.get("range_start").map(|v| v[0].clone()),
        "rangeEnd": args.get("range_end").map(|v| v[0].clone()),
    });
    let mut workloads = vec![workload.take()];
    if let Some(existing) = node["node-workloads"].as_array() {
        for existing in existing {
            let mut model = serde_json::Map::new();
            for field in [
                "name",
                "compartmentId",
                "id",
                "size",
                "objectCount",
                "prefix",
                "rangeStart",
                "rangeEnd",
                "workloadType",
                "workRequestId",
            ] {
                if let Some(value) = existing.get(field).filter(|value| !value.is_null()) {
                    model.insert(field.into(), value.clone());
                }
            }
            workloads.push(model.into());
        }
    }
    params.insert(
        "node_workloads".into(),
        vec![serde_json::Value::Array(workloads).to_string()],
    );
    params.remove("type");
    Ok(serialize_workloads(operation, params))
}

fn serialize_workloads(operation: &Operation, params: &Values) -> Vec<u8> {
    crate::body::serialize(operation, params)
        .expect("constructed Rover workload JSON is valid")
        .expect("Rover workload operation has a request body")
        .into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_add_workload_reads_the_existing_node() {
        let add_workload = operation::generated("rover node add-workload").unwrap();
        assert_eq!(node_lookup(&add_workload).unwrap().name, "get_rover_node");

        let update = operation::generated("rover node update").unwrap();
        assert!(node_lookup(&update).is_none());
    }

    #[test]
    fn rover_workloads_serialize_into_the_generated_request_body() {
        let operation = operation::generated("rover node add-workload").unwrap();
        let mut params = Values::new();
        params.insert("node_id".into(), vec!["node-1".into()]);
        params.insert(
            "node_workloads".into(),
            vec![r#"[{"workloadType":"BUCKET","id":"bucket-1"}]"#.into()],
        );
        let body = serialize_workloads(&operation, &params);
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["nodeWorkloads"][0]["id"], "bucket-1");
    }
}
