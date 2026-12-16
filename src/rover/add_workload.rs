use crate::operation::{self, Operation};
use crate::output::StdoutError;
use crate::parameters::Values;
use roci_cli_engine::client::{RoverAdvance, RoverEvent};

/// Answer to a click-style confirmation prompt. End of input aborts
/// without the message a declined prompt prints first.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Confirm {
    Yes,
    No,
    Eof,
}

/// State of one `rover node add-workload` callback. The pinned
/// callback reads the node, branches on the workload type, prompts,
/// exports IMAGE workloads through Compute, and finally updates the
/// node with the new workload ahead of the existing ones.
pub(crate) struct AddWorkload {
    args: Values,
    node: Option<Node>,
    workload: Option<serde_json::Value>,
}

struct Node {
    data: serde_json::Value,
    null: bool,
}

const UPDATE_PROMPT: &str = "WARNING: Updates to customer-shipping-address and node-workloads and freeform-tags and defined-tags and system-tags will replace any existing values. Are you sure you want to continue?";

pub(crate) fn start(op: &Operation, args: &Values) -> Option<(AddWorkload, Operation)> {
    op.lookup_rover_node.then(|| {
        (
            AddWorkload {
                args: args.clone(),
                node: None,
                workload: None,
            },
            operation::generated("rover node show").expect("generated Rover node reader"),
        )
    })
}

impl AddWorkload {
    pub(crate) fn advance(
        &mut self,
        event: RoverEvent,
        confirm: &mut dyn FnMut(&str) -> Confirm,
    ) -> crate::Result<RoverAdvance> {
        match event {
            RoverEvent::Node { data, raw } => {
                self.node = Some(Node {
                    data,
                    null: is_null(&raw),
                });
                if self.is_image() {
                    self.validate_image()?;
                    Ok(RoverAdvance::ImageLookup)
                } else {
                    self.bucket(confirm)
                }
            }
            RoverEvent::Image { data, raw } => self.image(&data, &raw, confirm),
            RoverEvent::Export { work_request_id } => {
                let work_request_id =
                    work_request_id.ok_or_else(|| -> Box<dyn std::error::Error> {
                        "KeyError: 'opc-work-request-id'".into()
                    })?;
                self.workload.as_mut().expect("prepared IMAGE workload")["workRequestId"] =
                    work_request_id.into();
                self.confirm_update(confirm)?;
                let body = self.update_body()?;
                Ok(RoverAdvance::Update { body })
            }
        }
    }

    fn is_image(&self) -> bool {
        self.args
            .get("type")
            .is_some_and(|value| value[0].eq_ignore_ascii_case("IMAGE"))
    }

    fn force(&self) -> bool {
        self.args.contains_key("force")
    }

    fn node(&self) -> &Node {
        self.node.as_ref().expect("node read before workload")
    }

    fn validate_image(&self) -> crate::Result<()> {
        let image_id = self.args.get("image_id").map(|value| value[0].as_str());
        if image_id.is_none() || image_id == Some("") {
            return Err(
                "UsageError: Parameter image-id cannot be whitespace or empty string".into(),
            );
        }
        if image_id.is_some_and(|id| id.trim().is_empty()) {
            return Err("UsageError: Image not authorized or not found".into());
        }
        Ok(())
    }

    fn bucket(&mut self, confirm: &mut dyn FnMut(&str) -> Confirm) -> crate::Result<RoverAdvance> {
        let bucket_name = self.args.get("bucket_name").map(|value| value[0].as_str());
        let Some(bucket_name) = bucket_name.filter(|name| !name.trim().is_empty()) else {
            return Err(
                "UsageError: Parameter bucket-name cannot be whitespace or empty string".into(),
            );
        };
        if self.node().null {
            return Err(
                "AttributeError: 'NoneType' object has no attribute 'compartment_id'".into(),
            );
        }
        let compartment_id = self.node().data["compartment-id"].as_str().ok_or_else(|| {
            StdoutError(
                "ValueError: Parameter compartmentId cannot be None, whitespace or empty string"
                    .into(),
            )
        })?;
        self.workload = Some(serde_json::json!({
            "workloadType": "BUCKET",
            "id": bucket_name,
            "name": bucket_name,
            "compartmentId": compartment_id,
            "prefix": self.args.get("prefix").map(|v| v[0].clone()),
            "rangeStart": self.args.get("range_start").map(|v| v[0].clone()),
            "rangeEnd": self.args.get("range_end").map(|v| v[0].clone()),
        }));
        self.confirm_workload(bucket_name, confirm)?;
        self.confirm_update(confirm)?;
        let body = self.update_body()?;
        Ok(RoverAdvance::Update { body })
    }

    fn image(
        &mut self,
        data: &serde_json::Value,
        raw: &str,
        confirm: &mut dyn FnMut(&str) -> Confirm,
    ) -> crate::Result<RoverAdvance> {
        if is_null(raw) {
            return Err("UsageError: Image not authorized or not found".into());
        }
        let image_id = self.args["image_id"][0].clone();
        let name = match &data["display-name"] {
            serde_json::Value::String(name) => name.replace(' ', ""),
            other => {
                return Err(format!(
                    "AttributeError: '{}' object has no attribute 'replace'",
                    python_type(other)
                )
                .into())
            }
        };
        let size = image_size(&data["size-in-mbs"])?;
        self.workload = Some(serde_json::json!({
            "workloadType": "IMAGE",
            "id": image_id,
            "name": name,
            "size": size,
            "compartmentId": data["compartment-id"].clone(),
        }));
        if self.node().null {
            return Err(
                "AttributeError: 'NoneType' object has no attribute 'image_export_par'".into(),
            );
        }
        let par = &self.node().data["image-export-par"];
        let Some(par) = par.as_str() else {
            return Err(format!(
                "TypeError: unsupported operand type(s) for +: '{}' and 'str'",
                python_type(par)
            )
            .into());
        };
        let destination = format!("{par}{name}_{image_id}.oci");
        self.confirm_workload(&image_id, confirm)?;
        let export = operation::generated("compute image export to-object-uri")
            .expect("generated Compute image export");
        let mut params = Values::new();
        params.insert("uri".into(), vec![destination]);
        let body = crate::body::serialize(&export, &params)
            .expect("constructed image export JSON is valid")
            .expect("image export operation has a request body")
            .into_bytes();
        Ok(RoverAdvance::Export { body })
    }

    /// Duplicate check, then the workload confirmation prompt, in the
    /// pinned callback's order.
    fn confirm_workload(
        &self,
        workload_id: &str,
        confirm: &mut dyn FnMut(&str) -> Confirm,
    ) -> crate::Result<()> {
        if let Some(existing) = self.node().data["node-workloads"].as_array() {
            if existing
                .iter()
                .any(|workload| workload["id"].as_str() == Some(workload_id))
            {
                return Err(
                    format!("UsageError: Workload with {workload_id} is already attached").into(),
                );
            }
        }
        if self.force() {
            return Ok(());
        }
        let workload = self.workload.as_ref().expect("prepared workload");
        let prompt = format!(
            "\u{1b}[33mWould you like to submit the following workload information ? {}\u{1b}[0m",
            python_json(&serde_json::Value::Array(vec![workload.clone()]))
        );
        match confirm(&prompt) {
            Confirm::Yes => Ok(()),
            Confirm::No => {
                println!("Aborting workload selection for Rover Cluster");
                Err("Abort: ".into())
            }
            Confirm::Eof => Err("Abort: ".into()),
        }
    }

    /// The generated node update prompts again unless `--force` was
    /// given; for IMAGE this happens after the export.
    fn confirm_update(&self, confirm: &mut dyn FnMut(&str) -> Confirm) -> crate::Result<()> {
        if self.force() || confirm(UPDATE_PROMPT) == Confirm::Yes {
            Ok(())
        } else {
            Err("Abort: ".into())
        }
    }

    fn update_body(&self) -> crate::Result<Vec<u8>> {
        let mut workloads = vec![self.workload.clone().expect("prepared workload")];
        if let Some(existing) = self.node().data["node-workloads"].as_array() {
            for existing in existing {
                let mut model = serde_json::Map::new();
                // Decoded workloads carry kebab-case field names;
                // the update body and its type errors use wire names.
                for (field, decoded) in [
                    ("name", "name"),
                    ("compartmentId", "compartment-id"),
                    ("id", "id"),
                    ("size", "size"),
                    ("objectCount", "object-count"),
                    ("prefix", "prefix"),
                    ("rangeStart", "range-start"),
                    ("rangeEnd", "range-end"),
                    ("workloadType", "workload-type"),
                    ("workRequestId", "work-request-id"),
                ] {
                    if let Some(value) = existing.get(decoded).filter(|value| !value.is_null()) {
                        // Existing workloads serialize through the SDK
                        // model, which rejects non-string field values.
                        if !value.is_string() {
                            return Err(format!(
                                "TypeError: Field nodeWorkloads[*].{field} with value {} was expected to be of type str but was of type {}",
                                python_repr(value),
                                python_type(value)
                            )
                            .into());
                        }
                        model.insert(field.into(), value.clone());
                    }
                }
                workloads.push(model.into());
            }
        }
        let operation = operation::generated("rover node add-workload")
            .expect("generated Rover workload update");
        let mut params = Values::new();
        params.insert(
            "node_workloads".into(),
            vec![serde_json::Value::Array(workloads).to_string()],
        );
        Ok(serialize_workloads(&operation, &params))
    }
}

fn is_null(raw: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(raw).is_ok_and(|value| value.is_null())
}

/// The SDK deserializes `sizeInMBs` as an integer: numeric strings
/// and floats convert, anything else fails the image lookup.
fn image_size(value: &serde_json::Value) -> crate::Result<serde_json::Value> {
    let size = match value {
        serde_json::Value::Null => return Ok(serde_json::Value::Null),
        serde_json::Value::Bool(flag) => i64::from(*flag),
        serde_json::Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|float| float as i64))
            .expect("JSON number converts to an integer size"),
        serde_json::Value::String(text) => match text.trim().parse::<i64>() {
            Ok(size) => size,
            Err(_) => return Err("UsageError: Image not authorized or not found".into()),
        },
        _ => return Err("UsageError: Image not authorized or not found".into()),
    };
    Ok(size.into())
}

fn python_type(value: &serde_json::Value) -> &'static str {
    match value {
        serde_json::Value::Null => "NoneType",
        serde_json::Value::Bool(_) => "bool",
        serde_json::Value::Number(number) if number.is_f64() => "float",
        serde_json::Value::Number(_) => "int",
        serde_json::Value::String(_) => "str",
        serde_json::Value::Array(_) => "list",
        serde_json::Value::Object(_) => "dict",
    }
}

fn python_repr(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Bool(true) => "True".into(),
        serde_json::Value::Bool(false) => "False".into(),
        serde_json::Value::Array(items) => format!(
            "[{}]",
            items.iter().map(python_repr).collect::<Vec<_>>().join(", ")
        ),
        serde_json::Value::Object(map) => format!(
            "{{{}}}",
            map.iter()
                .map(|(key, value)| format!(
                    "'{}': {}",
                    key.replace('\'', "\\'"),
                    python_repr(value)
                ))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        serde_json::Value::String(text) => format!("'{}'", text.replace('\'', "\\'")),
        other => other.to_string(),
    }
}

/// Python `json.dumps(value, indent=2, sort_keys=True,
/// ensure_ascii=False)`, as used by the workload prompt.
fn python_json(value: &serde_json::Value) -> String {
    fn write(value: &serde_json::Value, indent: usize, out: &mut String) {
        match value {
            serde_json::Value::Array(items) if !items.is_empty() => {
                out.push_str("[\n");
                for (index, item) in items.iter().enumerate() {
                    out.push_str(&" ".repeat(indent + 2));
                    write(item, indent + 2, out);
                    if index + 1 < items.len() {
                        out.push(',');
                    }
                    out.push('\n');
                }
                out.push_str(&" ".repeat(indent));
                out.push(']');
            }
            serde_json::Value::Object(map) if !map.is_empty() => {
                let mut entries: Vec<_> = map.iter().collect();
                entries.sort_by(|a, b| a.0.cmp(b.0));
                out.push_str("{\n");
                for (index, (key, item)) in entries.iter().enumerate() {
                    out.push_str(&" ".repeat(indent + 2));
                    out.push_str(&python_string(key));
                    out.push_str(": ");
                    write(item, indent + 2, out);
                    if index + 1 < entries.len() {
                        out.push(',');
                    }
                    out.push('\n');
                }
                out.push_str(&" ".repeat(indent));
                out.push('}');
            }
            serde_json::Value::String(text) => out.push_str(&python_string(text)),
            other => out.push_str(&other.to_string()),
        }
    }
    let mut out = String::new();
    write(value, 0, &mut out);
    out
}

fn python_string(text: &str) -> String {
    let mut out = String::from("\"");
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            ch if (ch as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", ch as u32)),
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

/// Click confirmation on stdin/stdout: `message [y/N]: `, invalid
/// input reprompts, end of input aborts.
pub(crate) fn confirm(message: &str) -> Confirm {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    confirm_with(message, &mut stdin.lock(), &mut stdout.lock())
}

fn confirm_with(
    message: &str,
    input: &mut impl std::io::BufRead,
    output: &mut impl std::io::Write,
) -> Confirm {
    loop {
        let _ = write!(output, "{message} [y/N]: ");
        let _ = output.flush();
        let mut line = String::new();
        if input.read_line(&mut line).unwrap_or_default() == 0 {
            return Confirm::Eof;
        }
        match line.trim().to_ascii_lowercase().as_str() {
            "y" | "yes" => return Confirm::Yes,
            "n" | "no" | "" => return Confirm::No,
            _ => {
                let _ = writeln!(output, "Error: invalid input");
            }
        }
    }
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
    use std::collections::VecDeque;

    fn make_state(args: &[(&str, &str)]) -> AddWorkload {
        let operation = operation::generated("rover node add-workload").unwrap();
        let mut values = Values::new();
        for (name, value) in args {
            values.insert(name.to_string(), vec![value.to_string()]);
        }
        start(&operation, &values).unwrap().0
    }

    fn node_event(data: serde_json::Value) -> RoverEvent {
        RoverEvent::Node {
            raw: data.to_string(),
            data,
        }
    }

    fn image_event(data: serde_json::Value) -> RoverEvent {
        RoverEvent::Image {
            raw: data.to_string(),
            data,
        }
    }

    fn node(workloads: serde_json::Value) -> serde_json::Value {
        serde_json::json!({
            "compartment-id": "example-compartment",
            "image-export-par": "https://example.invalid/par/",
            "node-workloads": workloads,
        })
    }

    fn image() -> serde_json::Value {
        serde_json::json!({
            "display-name": "My Image 01",
            "size-in-mbs": 12345,
            "compartment-id": "image-compartment",
        })
    }

    fn scripted(
        answers: Vec<Confirm>,
    ) -> (
        impl FnMut(&str) -> Confirm,
        std::rc::Rc<std::cell::RefCell<Vec<String>>>,
    ) {
        let answers = std::rc::Rc::new(std::cell::RefCell::new(VecDeque::from(answers)));
        let prompts = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let seen = prompts.clone();
        (
            move |message: &str| {
                seen.borrow_mut().push(message.to_owned());
                answers.borrow_mut().pop_front().unwrap_or(Confirm::Eof)
            },
            prompts,
        )
    }

    fn update_body(advance: RoverAdvance) -> serde_json::Value {
        let mut body = Vec::new();
        if let RoverAdvance::Update { body: update } = advance {
            body = update;
        }
        serde_json::from_slice(&body).unwrap()
    }

    fn export_body(advance: RoverAdvance) -> Vec<u8> {
        let mut body = Vec::new();
        if let RoverAdvance::Export { body: export } = advance {
            body = export;
        }
        body
    }

    #[test]
    #[should_panic]
    fn update_body_rejects_other_advances() {
        update_body(RoverAdvance::ImageLookup);
    }

    #[test]
    fn export_body_is_empty_for_other_advances() {
        assert!(export_body(RoverAdvance::ImageLookup).is_empty());
    }

    #[test]
    fn only_add_workload_starts_the_callback() {
        let add_workload = operation::generated("rover node add-workload").unwrap();
        let (_, lookup) = start(&add_workload, &Values::new()).unwrap();
        assert_eq!(lookup.name, "get_rover_node");
        let update = operation::generated("rover node update").unwrap();
        assert!(start(&update, &Values::new()).is_none());
    }

    #[test]
    fn image_validation_rejects_missing_empty_and_blank_image_ids() {
        for args in [
            &[("type", "IMAGE")][..],
            &[("type", "IMAGE"), ("image_id", "")][..],
            &[("type", "IMAGE"), ("bucket_name", "bkt")][..],
        ] {
            let mut state = make_state(args);
            let (mut confirm, _) = scripted(vec![]);
            let error = state
                .advance(node_event(node(serde_json::json!([]))), &mut confirm)
                .map(|_| ())
                .unwrap_err();
            assert_eq!(
                error.to_string(),
                "UsageError: Parameter image-id cannot be whitespace or empty string"
            );
        }
        let mut state = make_state(&[("type", "IMAGE"), ("image_id", "   ")]);
        let (mut confirm, _) = scripted(vec![]);
        let error = state
            .advance(node_event(node(serde_json::json!([]))), &mut confirm)
            .map(|_| ())
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "UsageError: Image not authorized or not found"
        );
    }

    #[test]
    fn image_flow_exports_then_updates_with_existing_workloads() {
        let mut state = make_state(&[
            ("type", "IMAGE"),
            ("image_id", "ocid1.image.oc1.iad.exampleimage"),
            ("force", "true"),
        ]);
        let (mut confirm, prompts) = scripted(vec![]);
        let advance = state
            .advance(
                node_event(node(serde_json::json!([
                    {"workload-type": "BUCKET", "id": "prior-bucket", "name": "prior-bucket",
                     "compartment-id": "prior-compartment"},
                    {"id": "only-id"},
                ]))),
                &mut confirm,
            )
            .unwrap();
        assert!(matches!(advance, RoverAdvance::ImageLookup));
        let advance = state.advance(image_event(image()), &mut confirm).unwrap();
        assert_eq!(
            String::from_utf8(export_body(advance)).unwrap(),
            "{\"destinationType\": \"objectStorageUri\", \"destinationUri\": \"https://example.invalid/par/MyImage01_ocid1.image.oc1.iad.exampleimage.oci\"}"
        );
        let advance = state
            .advance(
                RoverEvent::Export {
                    work_request_id: Some("wr-export-1".into()),
                },
                &mut confirm,
            )
            .unwrap();
        assert_eq!(
            update_body(advance),
            serde_json::json!({"nodeWorkloads": [
                {"workloadType": "IMAGE", "id": "ocid1.image.oc1.iad.exampleimage",
                 "name": "MyImage01", "size": 12345, "compartmentId": "image-compartment",
                 "workRequestId": "wr-export-1"},
                {"name": "prior-bucket", "compartmentId": "prior-compartment",
                 "id": "prior-bucket", "workloadType": "BUCKET"},
                {"id": "only-id"},
            ]})
        );
        assert!(prompts.borrow().is_empty());
    }

    #[test]
    fn image_prompts_gate_export_and_update_separately() {
        let args = [
            ("type", "IMAGE"),
            ("image_id", "ocid1.image.oc1.iad.exampleimage"),
        ];
        // Declining the workload prompt stops before export.
        let mut declined = make_state(&args);
        let (mut confirm, prompts) = scripted(vec![Confirm::No]);
        declined
            .advance(node_event(node(serde_json::json!([]))), &mut confirm)
            .unwrap();
        let error = declined
            .advance(image_event(image()), &mut confirm)
            .map(|_| ())
            .unwrap_err();
        assert_eq!(error.to_string(), "Abort: ");
        assert!(prompts.borrow()[0].starts_with(
            "\u{1b}[33mWould you like to submit the following workload information ? [\n  {\n    \"compartmentId\": \"image-compartment\","
        ));
        // End of input aborts the same way.
        let mut eof = make_state(&args);
        let (mut confirm, _) = scripted(vec![Confirm::Eof]);
        eof.advance(node_event(node(serde_json::json!([]))), &mut confirm)
            .unwrap();
        assert_eq!(
            eof.advance(image_event(image()), &mut confirm)
                .map(|_| ())
                .unwrap_err()
                .to_string(),
            "Abort: "
        );
        // Accepting the workload prompt but declining the update
        // prompt stops after export, before the node update.
        let mut declined_update = make_state(&args);
        let (mut confirm, prompts) = scripted(vec![Confirm::Yes, Confirm::No]);
        declined_update
            .advance(node_event(node(serde_json::json!([]))), &mut confirm)
            .unwrap();
        declined_update
            .advance(image_event(image()), &mut confirm)
            .unwrap();
        let error = declined_update
            .advance(
                RoverEvent::Export {
                    work_request_id: Some("wr-1".into()),
                },
                &mut confirm,
            )
            .map(|_| ())
            .unwrap_err();
        assert_eq!(error.to_string(), "Abort: ");
        assert_eq!(prompts.borrow()[1], UPDATE_PROMPT);
    }

    #[test]
    fn image_lookup_and_prepare_failures_match_the_reference() {
        let args = [
            ("type", "IMAGE"),
            ("image_id", "ocid1.image.oc1.iad.exampleimage"),
            ("force", "true"),
        ];
        let run = |node_data: serde_json::Value, image_data: serde_json::Value, raw: &str| {
            let mut state = make_state(&args);
            let (mut confirm, _) = scripted(vec![]);
            state.advance(node_event(node_data), &mut confirm).unwrap();
            state
                .advance(
                    RoverEvent::Image {
                        data: image_data,
                        raw: raw.to_owned(),
                    },
                    &mut confirm,
                )
                .map(|_| ())
                .unwrap_err()
                .to_string()
        };
        let empty = node(serde_json::json!([]));
        assert_eq!(
            run(empty.clone(), image(), "null"),
            "UsageError: Image not authorized or not found"
        );
        let mut no_name = image();
        no_name["display-name"] = serde_json::Value::Null;
        assert_eq!(
            run(empty.clone(), no_name, "{}"),
            "AttributeError: 'NoneType' object has no attribute 'replace'"
        );
        let mut numeric_name = image();
        numeric_name["display-name"] = serde_json::json!(123);
        assert_eq!(
            run(empty.clone(), numeric_name, "{}"),
            "AttributeError: 'int' object has no attribute 'replace'"
        );
        let mut no_par = empty.clone();
        no_par["image-export-par"] = serde_json::Value::Null;
        assert_eq!(
            run(no_par, image(), "{}"),
            "TypeError: unsupported operand type(s) for +: 'NoneType' and 'str'"
        );
        assert_eq!(
            run(
                node(serde_json::json!([{"id": "ocid1.image.oc1.iad.exampleimage"}])),
                image(),
                "{}"
            ),
            "UsageError: Workload with ocid1.image.oc1.iad.exampleimage is already attached"
        );
        // A null node is only touched after the image is prepared.
        let mut null_node = make_state(&args);
        let (mut confirm, _) = scripted(vec![]);
        null_node
            .advance(
                RoverEvent::Node {
                    data: serde_json::json!({}),
                    raw: "null".into(),
                },
                &mut confirm,
            )
            .unwrap();
        assert_eq!(
            null_node
                .advance(image_event(image()), &mut confirm)
                .map(|_| ())
                .unwrap_err()
                .to_string(),
            "AttributeError: 'NoneType' object has no attribute 'image_export_par'"
        );
    }

    #[test]
    fn image_size_converts_like_the_sdk() {
        assert_eq!(
            image_size(&serde_json::Value::Null).unwrap(),
            serde_json::Value::Null
        );
        assert_eq!(
            image_size(&serde_json::json!(true)).unwrap(),
            serde_json::json!(1)
        );
        assert_eq!(
            image_size(&serde_json::json!(12.9)).unwrap(),
            serde_json::json!(12)
        );
        assert_eq!(
            image_size(&serde_json::json!("12345")).unwrap(),
            serde_json::json!(12345)
        );
        for bad in [serde_json::json!("abc"), serde_json::json!([])] {
            assert_eq!(
                image_size(&bad).map(|_| ()).unwrap_err().to_string(),
                "UsageError: Image not authorized or not found"
            );
        }
    }

    #[test]
    fn export_without_work_request_id_fails_before_update() {
        let mut state = make_state(&[
            ("type", "IMAGE"),
            ("image_id", "ocid1.image.oc1.iad.exampleimage"),
            ("force", "true"),
        ]);
        let (mut confirm, _) = scripted(vec![]);
        state
            .advance(node_event(node(serde_json::json!([]))), &mut confirm)
            .unwrap();
        state.advance(image_event(image()), &mut confirm).unwrap();
        let error = state
            .advance(
                RoverEvent::Export {
                    work_request_id: None,
                },
                &mut confirm,
            )
            .map(|_| ())
            .unwrap_err();
        assert_eq!(error.to_string(), "KeyError: 'opc-work-request-id'");
    }

    #[test]
    fn bucket_flow_prompts_duplicates_and_validation() {
        let mut state = make_state(&[("type", "BUCKET"), ("bucket_name", "bkt")]);
        let (mut confirm, prompts) = scripted(vec![Confirm::Yes, Confirm::Yes]);
        let advance = state
            .advance(node_event(node(serde_json::json!([]))), &mut confirm)
            .unwrap();
        assert_eq!(
            update_body(advance)["nodeWorkloads"][0],
            serde_json::json!({"workloadType": "BUCKET", "id": "bkt", "name": "bkt",
                "compartmentId": "example-compartment", "prefix": null,
                "rangeStart": null, "rangeEnd": null})
        );
        assert_eq!(prompts.borrow().len(), 2);

        // Declining the update prompt stops before the node update.
        let mut declined = make_state(&[("type", "BUCKET"), ("bucket_name", "bkt")]);
        let (mut confirm, _) = scripted(vec![Confirm::Yes, Confirm::No]);
        assert_eq!(
            declined
                .advance(node_event(node(serde_json::json!([]))), &mut confirm)
                .map(|_| ())
                .unwrap_err()
                .to_string(),
            "Abort: "
        );
        assert!(prompts.borrow()[0].contains("\"prefix\": null"));

        let mut duplicate = make_state(&[
            ("type", "BUCKET"),
            ("bucket_name", "bkt"),
            ("force", "true"),
        ]);
        let (mut confirm, _) = scripted(vec![]);
        assert_eq!(
            duplicate
                .advance(
                    node_event(node(serde_json::json!([{"id": "bkt"}]))),
                    &mut confirm
                )
                .map(|_| ())
                .unwrap_err()
                .to_string(),
            "UsageError: Workload with bkt is already attached"
        );

        for args in [
            &[("type", "BUCKET")][..],
            &[("type", "BUCKET"), ("bucket_name", "")][..],
            &[("type", "BUCKET"), ("bucket_name", "  ")][..],
        ] {
            let mut state = make_state(args);
            let (mut confirm, _) = scripted(vec![]);
            assert_eq!(
                state
                    .advance(node_event(node(serde_json::json!([]))), &mut confirm)
                    .map(|_| ())
                    .unwrap_err()
                    .to_string(),
                "UsageError: Parameter bucket-name cannot be whitespace or empty string"
            );
        }

        let mut null_node = make_state(&[
            ("type", "BUCKET"),
            ("bucket_name", "bkt"),
            ("force", "true"),
        ]);
        let (mut confirm, _) = scripted(vec![]);
        assert_eq!(
            null_node
                .advance(
                    RoverEvent::Node {
                        data: serde_json::json!({}),
                        raw: "null".into(),
                    },
                    &mut confirm,
                )
                .map(|_| ())
                .unwrap_err()
                .to_string(),
            "AttributeError: 'NoneType' object has no attribute 'compartment_id'"
        );

        let mut no_compartment = make_state(&[
            ("type", "BUCKET"),
            ("bucket_name", "bkt"),
            ("force", "true"),
        ]);
        let (mut confirm, _) = scripted(vec![]);
        let error = no_compartment
            .advance(
                node_event(serde_json::json!({"node-workloads": []})),
                &mut confirm,
            )
            .map(|_| ())
            .unwrap_err();
        assert!(error.is::<StdoutError>());
        assert_eq!(
            error.to_string(),
            "ValueError: Parameter compartmentId cannot be None, whitespace or empty string"
        );
    }

    #[test]
    fn existing_workload_field_types_are_checked_at_update() {
        let mut state = make_state(&[
            ("type", "BUCKET"),
            ("bucket_name", "bkt"),
            ("force", "true"),
        ]);
        let (mut confirm, _) = scripted(vec![]);
        let error = state
            .advance(
                node_event(node(serde_json::json!([{"id": "b1", "size": 999}]))),
                &mut confirm,
            )
            .map(|_| ())
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "TypeError: Field nodeWorkloads[*].size with value 999 was expected to be of type str but was of type int"
        );
    }

    #[test]
    fn python_formatting_helpers() {
        assert_eq!(
            python_json(&serde_json::json!([{"b": "x\ny", "a": [1, true, null], "c": {}}])),
            "[\n  {\n    \"a\": [\n      1,\n      true,\n      null\n    ],\n    \"b\": \"x\\ny\",\n    \"c\": {}\n  }\n]"
        );
        assert_eq!(
            python_string("a\"b\\c\n\r\t\u{8}\u{c}\u{1}é"),
            "\"a\\\"b\\\\c\\n\\r\\t\\b\\f\\u0001é\""
        );
        assert_eq!(
            python_repr(&serde_json::json!([true, false, "x", {"k": 1.5}])),
            "[True, False, 'x', {'k': 1.5}]"
        );
        assert_eq!(python_type(&serde_json::json!(1.5)), "float");
        assert_eq!(python_type(&serde_json::json!("s")), "str");
        assert_eq!(python_type(&serde_json::json!([])), "list");
        assert_eq!(python_type(&serde_json::json!({})), "dict");
        assert_eq!(python_type(&serde_json::json!(false)), "bool");
    }

    #[test]
    fn confirm_with_matches_click() {
        let mut output = Vec::new();
        let mut input = std::io::Cursor::new(b"maybe\ny\n".to_vec());
        assert!(confirm_with("Go?", &mut input, &mut output) == Confirm::Yes);
        assert_eq!(
            String::from_utf8(output).unwrap(),
            "Go? [y/N]: Error: invalid input\nGo? [y/N]: "
        );
        for (text, expected) in [
            ("yes\n", Confirm::Yes),
            ("Y\n", Confirm::Yes),
            ("n\n", Confirm::No),
            ("no\n", Confirm::No),
            ("\n", Confirm::No),
            ("", Confirm::Eof),
        ] {
            let mut output = Vec::new();
            let mut input = std::io::Cursor::new(text.as_bytes().to_vec());
            assert!(confirm_with("Go?", &mut input, &mut output) == expected);
        }
    }

    #[test]
    fn rover_workloads_serialize_into_the_generated_request_body() {
        let operation = operation::generated("rover node add-workload").unwrap();
        let mut params = Values::new();
        params.insert(
            "node_workloads".into(),
            vec![r#"[{"workloadType":"BUCKET","id":"bucket-1"}]"#.into()],
        );
        let body = serialize_workloads(&operation, &params);
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["nodeWorkloads"][0]["id"], "bucket-1");
    }
}
