//! `compute instance list-vnics`: the pinned callback lists VNIC
//! attachments, then reads each ATTACHED VNIC from Virtual Network in
//! attachment order. A 404 read is reported and skipped; any other
//! failure aborts before rendering.

use roci_cli_engine::client::VnicsAdvance;
use roci_cli_engine::operation::{self, Operation};
use roci_cli_engine::parameters::Values;
use std::collections::{HashMap, VecDeque};

pub const COMMAND: &str = "compute instance list-vnics";
pub const VNIC_GET: &str = "network vnic get";

pub fn validate(values: &Values) -> Result<(), &'static str> {
    let all = values
        .get("all_pages")
        .is_some_and(|value| value[0] == "true");
    let limit = values.get("limit").map(|value| value[0].as_str());
    if all && limit.is_some_and(|limit| limit != "0") {
        return Err(
            "UsageError: If you provide the --all option you cannot provide the --limit option",
        );
    }
    if !super::has_value(values, "compartment_id") && !super::has_value(values, "instance_id") {
        return Err("UsageError: --compartment-id or --instance-id must be provided");
    }
    Ok(())
}

pub fn register(operations: &mut HashMap<&'static str, Operation>) {
    let mut operation = operation::generated("compute vnic-attachment list")
        .expect("generated VNIC attachment operation is available");
    operation.query.retain(|(key, _)| *key != "vnicId");
    operation.accept = Some("application/json, application/x-json-stream");
    operations.insert(COMMAND, operation);
    let instance = operation::generated(super::INSTANCE_GET)
        .expect("generated compute instance reader is available");
    operations.insert(super::INSTANCE_GET, instance);
    let vnic = operation::generated(VNIC_GET).expect("generated VNIC reader is available");
    operations.insert(VNIC_GET, vnic);
}

/// Attachment-to-VNIC follow-up state for one invocation.
pub struct ListVnics {
    by_instance: bool,
    pending: VecDeque<serde_json::Value>,
    current: String,
    collected: Vec<serde_json::Value>,
    next: Option<String>,
}

impl ListVnics {
    pub fn start(values: &Values) -> Self {
        Self {
            by_instance: super::has_value(values, "instance_id"),
            pending: VecDeque::new(),
            current: String::new(),
            collected: Vec::new(),
            next: None,
        }
    }

    pub fn attachments(
        &mut self,
        rows: Vec<serde_json::Value>,
        next: Option<String>,
    ) -> Result<VnicsAdvance, String> {
        self.next = next;
        self.pending = rows
            .into_iter()
            .filter(|row| row["lifecycle-state"] == "ATTACHED")
            .map(|row| row["vnic-id"].clone())
            .collect();
        self.advance(None)
    }

    pub fn fetched(&mut self, data: serde_json::Value) -> Result<VnicsAdvance, String> {
        self.collected.push(data);
        self.advance(None)
    }

    pub fn not_found(&mut self) -> Result<VnicsAdvance, String> {
        let message = format!(
            "Either VNIC with ID {} does not exist or you are not authorized to access it.",
            self.current
        );
        self.advance(Some(message))
    }

    fn advance(&mut self, message: Option<String>) -> Result<VnicsAdvance, String> {
        let Some(value) = self.pending.pop_front() else {
            let message = if self.collected.is_empty() {
                let empty = if self.by_instance {
                    "No VNICs found for this instance. Please check that the instance is in RUNNING state."
                } else {
                    "No VNICs found under this compartment. Please check that the compartment has instances in RUNNING state."
                };
                Some(match message {
                    Some(message) => format!("{message}\n{empty}"),
                    None => empty.to_owned(),
                })
            } else {
                message
            };
            return Ok(VnicsAdvance::Done {
                message,
                data: std::mem::take(&mut self.collected).into(),
                next: self.next.take(),
            });
        };
        self.current = match &value {
            serde_json::Value::String(id) if !id.trim().is_empty() => id.clone(),
            serde_json::Value::Number(id) => id.to_string(),
            _ => {
                let error =
                    "ValueError: Parameter vnicId cannot be None, whitespace or empty string";
                return Err(match message {
                    Some(message) => format!("{message}\n{error}"),
                    None => error.into(),
                });
            }
        };
        Ok(VnicsAdvance::Fetch {
            message,
            vnic_id: self.current.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(pairs: &[(&str, &str)]) -> Values {
        pairs
            .iter()
            .map(|(name, value)| ((*name).into(), vec![(*value).into()]))
            .collect()
    }

    #[test]
    fn validation_orders_all_limit_before_missing_scope() {
        assert_eq!(
            validate(&values(&[("all_pages", "true"), ("limit", "5")])),
            Err(
                "UsageError: If you provide the --all option you cannot provide the --limit option"
            )
        );
        assert_eq!(
            validate(&values(&[])),
            Err("UsageError: --compartment-id or --instance-id must be provided")
        );
        assert_eq!(
            validate(&values(&[
                ("all_pages", "true"),
                ("limit", "0"),
                ("compartment_id", "compartment-1"),
            ])),
            Ok(())
        );
        assert_eq!(validate(&values(&[("instance_id", "instance-1")])), Ok(()));
    }

    #[test]
    fn registration_reuses_generated_operations_without_vnic_filter() {
        let mut operations = operation::registry();
        register(&mut operations);
        let list = &operations[COMMAND];
        assert_eq!(list.method, "GET");
        assert_eq!(list.path, "/20160918/vnicAttachments");
        assert_eq!(list.name, "list_vnic_attachments");
        assert_eq!(
            list.accept,
            Some("application/json, application/x-json-stream")
        );
        assert!(list.paginate);
        assert_eq!(
            list.query,
            [
                ("availabilityDomain", "availability_domain"),
                ("compartmentId", "compartment_id"),
                ("instanceId", "instance_id"),
                ("limit", "limit"),
                ("page", "page"),
            ]
        );
        assert_eq!(operations[crate::INSTANCE_GET].name, "get_instance");
        assert_eq!(operations[VNIC_GET].name, "get_vnic");
        assert_eq!(operations[VNIC_GET].service, "virtual_network");
    }

    #[test]
    fn attachments_fetch_attached_vnics_in_order_and_skip_404() {
        let mut state = ListVnics::start(&values(&[("instance_id", "instance-1")]));
        let step = state
            .attachments(
                vec![
                    serde_json::json!({"lifecycle-state": "ATTACHING", "vnic-id": "vnic-x"}),
                    serde_json::json!({"lifecycle-state": "ATTACHED", "vnic-id": "vnic-1"}),
                    serde_json::json!({"lifecycle-state": "ATTACHED", "vnic-id": 2}),
                ],
                Some("page-2".into()),
            )
            .unwrap();
        assert!(matches!(
            step,
            VnicsAdvance::Fetch { message: None, vnic_id } if vnic_id == "vnic-1"
        ));
        let step = state.not_found().unwrap();
        assert!(matches!(
            step,
            VnicsAdvance::Fetch { message: Some(message), vnic_id }
                if message == "Either VNIC with ID vnic-1 does not exist or you are not authorized to access it."
                    && vnic_id == "2"
        ));
        let step = state.fetched(serde_json::json!({"id": "2"})).unwrap();
        assert!(matches!(
            step,
            VnicsAdvance::Done { message: None, data, next }
                if data == serde_json::json!([{"id": "2"}]) && next.as_deref() == Some("page-2")
        ));
    }

    #[test]
    fn empty_results_report_scope_and_invalid_ids_fail_in_sequence() {
        let mut state = ListVnics::start(&values(&[("compartment_id", "compartment-1")]));
        let step = state.attachments(Vec::new(), None).unwrap();
        assert!(matches!(
            step,
            VnicsAdvance::Done { message: Some(message), data, next: None }
                if message.starts_with("No VNICs found under this compartment.")
                    && data == serde_json::json!([])
        ));

        let mut state = ListVnics::start(&values(&[("instance_id", "instance-1")]));
        let step = state
            .attachments(
                vec![serde_json::json!({"lifecycle-state": "ATTACHED", "vnic-id": "vnic-1"})],
                None,
            )
            .unwrap();
        assert!(matches!(step, VnicsAdvance::Fetch { .. }));
        let step = state.not_found().unwrap();
        assert!(matches!(
            step,
            VnicsAdvance::Done { message: Some(message), .. }
                if message == "Either VNIC with ID vnic-1 does not exist or you are not authorized to access it.\nNo VNICs found for this instance. Please check that the instance is in RUNNING state."
        ));

        let mut state = ListVnics::start(&values(&[("compartment_id", "compartment-1")]));
        state
            .attachments(
                vec![
                    serde_json::json!({"lifecycle-state": "ATTACHED", "vnic-id": "vnic-1"}),
                    serde_json::json!({"lifecycle-state": "ATTACHED", "vnic-id": null}),
                ],
                None,
            )
            .unwrap();
        assert_eq!(
            state.not_found().unwrap_err(),
            "Either VNIC with ID vnic-1 does not exist or you are not authorized to access it.\nValueError: Parameter vnicId cannot be None, whitespace or empty string"
        );

        for id in [
            serde_json::Value::Null,
            serde_json::json!(""),
            serde_json::json!("  "),
        ] {
            let mut state = ListVnics::start(&values(&[("compartment_id", "compartment-1")]));
            let error = state
                .attachments(
                    vec![serde_json::json!({"lifecycle-state": "ATTACHED", "vnic-id": id})],
                    None,
                )
                .unwrap_err();
            assert_eq!(
                error,
                "ValueError: Parameter vnicId cannot be None, whitespace or empty string"
            );
        }
    }
}
