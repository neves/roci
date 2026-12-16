use crate::operation::{self, Operation};
use crate::output::StdoutError;
use crate::parameters::Values;

pub(crate) fn node_lookup(update: &Operation) -> Option<Operation> {
    update.lookup_rover_node.then(|| {
        operation::generated("rover node show").expect("generated Rover node reader is available")
    })
}

fn validate_image(args: &Values) -> crate::Result<()> {
    if !args
        .get("type")
        .is_some_and(|value| value[0].eq_ignore_ascii_case("IMAGE"))
    {
        return Ok(());
    }
    let image_id = args.get("image_id").map(|value| value[0].as_str());
    if image_id.is_none() || image_id == Some("") {
        return Err("UsageError: Parameter image-id cannot be whitespace or empty string".into());
    }
    if image_id.is_some_and(|id| id.trim().is_empty()) {
        return Err("UsageError: Image not authorized or not found".into());
    }
    Ok(())
}

pub(crate) fn update_body(
    operation: &Operation,
    args: &Values,
    params: &mut Values,
    node: &serde_json::Value,
) -> crate::Result<Vec<u8>> {
    // The pinned callback reads the node first, then branches on the
    // workload type: IMAGE requires a non-empty image ID (a
    // whitespace-only ID is rejected as not authorized, matching the
    // reference lookup failure), and bucket options are ignored.
    // Successful IMAGE export and node updates are not implemented yet,
    // so a non-blank image ID keeps the existing behavior below.
    validate_image(args)?;
    let compartment_id = node["compartment-id"].as_str().ok_or_else(|| {
        StdoutError(
            "ValueError: Parameter compartmentId cannot be None, whitespace or empty string".into(),
        )
    })?;
    let Some(bucket_name) = args.get("bucket_name").map(|value| value[0].as_str()) else {
        return Err(
            "UsageError: Parameter bucket-name cannot be whitespace or empty string".into(),
        );
    };
    if bucket_name.trim().is_empty() {
        return Err(
            "UsageError: Parameter bucket-name cannot be whitespace or empty string".into(),
        );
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

    fn update(args: &[(&str, &str)]) -> crate::Result<Vec<u8>> {
        let operation = operation::generated("rover node add-workload").unwrap();
        let mut values = Values::new();
        for (name, value) in args {
            values.insert(name.to_string(), vec![value.to_string()]);
        }
        let mut params = Values::new();
        params.insert("node_id".into(), vec!["node-1".into()]);
        let node = serde_json::json!({"compartment-id": "example-compartment"});
        update_body(&operation, &values, &mut params, &node)
    }

    #[test]
    fn image_validation_rejects_missing_empty_and_blank_image_ids() {
        // Bucket options do not satisfy or override IMAGE validation.
        for args in [
            &[("type", "IMAGE")][..],
            &[("type", "IMAGE"), ("image_id", "")][..],
            &[("type", "IMAGE"), ("bucket_name", "bkt")][..],
            &[("type", "Image"), ("image_id", ""), ("bucket_name", "")][..],
        ] {
            let error = update(args).unwrap_err();
            assert_eq!(
                error.to_string(),
                "UsageError: Parameter image-id cannot be whitespace or empty string"
            );
        }
        for blank in ["   ", "\t"] {
            let error = update(&[("type", "IMAGE"), ("image_id", blank)]).unwrap_err();
            assert_eq!(
                error.to_string(),
                "UsageError: Image not authorized or not found"
            );
        }
    }

    #[test]
    fn valid_image_keeps_existing_behavior_until_execution_lands() {
        // A non-blank image ID is not rejected; without a bucket the
        // existing bucket-name error still applies.
        let error =
            update(&[("type", "IMAGE"), ("image_id", "ocid1.image.oc1..example")]).unwrap_err();
        assert_eq!(
            error.to_string(),
            "UsageError: Parameter bucket-name cannot be whitespace or empty string"
        );
        // With a bucket the existing BUCKET body is still produced.
        let body = update(&[
            ("type", "IMAGE"),
            ("image_id", "ocid1.image.oc1..example"),
            ("bucket_name", "bkt"),
        ])
        .unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["nodeWorkloads"][0]["workloadType"], "BUCKET");
        assert_eq!(body["nodeWorkloads"][0]["id"], "bkt");
    }

    #[test]
    fn bucket_validation_is_retained() {
        for args in [
            &[("type", "BUCKET")][..],
            &[("type", "BUCKET"), ("bucket_name", "")][..],
            &[("type", "BUCKET"), ("bucket_name", "  ")][..],
            &[][..],
        ] {
            let error = update(args).unwrap_err();
            assert_eq!(
                error.to_string(),
                "UsageError: Parameter bucket-name cannot be whitespace or empty string"
            );
        }
        let body = update(&[("type", "BUCKET"), ("bucket_name", "bkt")]).unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["nodeWorkloads"][0]["id"], "bkt");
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
