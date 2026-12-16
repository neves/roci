use roci_command_data::{generated_record, GENERATED_PATHS, GENERATED_RANGES};
use serde::Deserialize;
use std::collections::HashMap;

type Model = Vec<(&'static str, &'static str, &'static str)>;

#[derive(Deserialize)]
pub struct Operation {
    pub method: &'static str,
    #[serde(default)]
    pub no_payload: bool,
    #[serde(default)]
    pub render_response_headers: bool,
    #[serde(default)]
    pub stdout_errors: bool,
    #[serde(default)]
    pub lookup_db_home: bool,
    #[serde(default)]
    pub lookup_rover_node: bool,
    pub accept: Option<&'static str>,
    #[serde(default)]
    pub database_list: bool,
    #[serde(default)]
    pub pre_request_stdout: Option<&'static str>,
    #[serde(default)]
    pub pre_request_stdout_if_empty: Option<(&'static str, &'static str)>,
    #[serde(default)]
    pub defaults: Vec<(&'static str, &'static str)>,
    #[serde(default)]
    pub json_parameter_names: HashMap<&'static str, &'static str>,
    #[serde(default)]
    pub file_only: bool,
    pub upload: Option<&'static str>,
    pub payload: Option<(&'static str, bool)>,
    #[serde(default)]
    pub empty_object: bool,
    #[serde(default)]
    pub confirmation: Vec<(Vec<&'static str>, &'static str)>,
    #[serde(default)]
    pub fixed: Vec<(&'static str, &'static str)>,
    #[serde(default)]
    pub nonblank: Vec<&'static str>,
    #[serde(default)]
    pub requires: Vec<(&'static str, &'static str)>,
    #[serde(default)]
    pub nullable: Vec<&'static str>,
    pub body: Vec<(&'static str, &'static str, &'static str)>,
    pub service: &'static str,
    pub domain: &'static str,
    pub name: &'static str,
    pub path: &'static str,
    pub model: Model,
    #[serde(default)]
    pub items: Option<Model>,
    #[serde(default)]
    pub enums: HashMap<&'static str, Vec<&'static str>>,
    #[serde(default)]
    pub unavailable_waiter: bool,
    pub delete_poll: Option<Box<Operation>>,
    pub resource_poll: Option<Box<Operation>>,
    pub work_poll: Option<Box<Operation>>,
    pub work_error: Option<&'static str>,
    pub resource_error: Option<&'static str>,
    pub state_field: Option<&'static str>,
    #[serde(default)]
    pub paginate: bool,
    pub discriminator: Option<&'static str>,
    #[serde(default)]
    pub variants: HashMap<&'static str, Model>,
    pub path_params: Vec<(&'static str, &'static str)>,
    pub headers: Vec<(&'static str, &'static str)>,
    #[serde(default)]
    pub repeated: Vec<&'static str>,
    pub query: Vec<(&'static str, &'static str)>,
    pub response: Response,
}

#[derive(Deserialize)]
pub enum Response {
    Model,
    Array,
    Collection,
    Json,
    RecordCollection,
    #[serde(rename = "stream")]
    Stream,
    Download,
    Empty,
    ObjectHead,
    ObjectRestoreStatus,
    NamespaceMetadata,
    Drg,
    Bucket,
    #[serde(rename = "list[BucketSummary]")]
    Buckets,
    #[serde(rename = "list[Region]")]
    Regions,
    #[serde(rename = "str")]
    String,
}

impl Operation {
    pub fn decode(&self, text: String) -> crate::Result<serde_json::Value> {
        match self.response {
            Response::Collection => {
                let body: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
                let mut data = self.project(&body, &self.model)?;
                if let Some(rows) = data["items"].as_array_mut() {
                    for row in rows {
                        *row = self.model_value(row)?;
                    }
                }
                Ok(data)
            }
            Response::RecordCollection => {
                let body: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
                let items = body["items"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|row| self.model_value(row))
                    .collect::<crate::Result<Vec<_>>>();
                items.map(|items| serde_json::json!({"items":items}))
            }
            Response::Stream
            | Response::Download
            | Response::Empty
            | Response::ObjectHead
            | Response::ObjectRestoreStatus => Ok(serde_json::Value::Null),
            Response::Json => Ok(serde_json::from_str(&text).unwrap_or_default()),
            Response::Array | Response::Buckets => {
                let rows: Vec<serde_json::Value> = serde_json::from_str(&text).unwrap_or_default();
                rows.iter().map(|row| self.model_value(row)).collect()
            }
            Response::Model | Response::Drg | Response::NamespaceMetadata | Response::Bucket => {
                self.model_value(&serde_json::from_str(&text).unwrap_or_default())
            }
            Response::Regions => crate::regions::decode(text),
            Response::String => crate::namespace::decode(text),
        }
    }
}

/// Render one Rover workload with the SDK model's fields, filling
/// absent values with null like the pinned CLI.
fn rover_workload(item: &serde_json::Value) -> serde_json::Value {
    let mut object = serde_json::Map::new();
    for (wire, field) in [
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
        object.insert(field.into(), item[wire].clone());
    }
    object.into()
}

pub fn registry() -> HashMap<&'static str, Operation> {
    serde_json::from_str(include_str!("../../../data/operations.json"))
        .expect("validated operation metadata")
}
impl Operation {
    fn model_value(&self, body: &serde_json::Value) -> crate::Result<serde_json::Value> {
        let model = self
            .discriminator
            .and_then(|key| body[key].as_str())
            .and_then(|kind| self.variants.get(kind))
            .or(self.items.as_ref())
            .unwrap_or(&self.model);
        self.project(body, model)
    }
    fn project(&self, body: &serde_json::Value, model: &Model) -> crate::Result<serde_json::Value> {
        use chrono::{DateTime, SecondsFormat};
        let mut object = serde_json::Map::new();
        for &(wire, field, kind) in model {
            let mut value = body[wire].clone();
            if let Some(allowed) = self.enums.get(wire) {
                value = crate::output::normalize_enum(value, allowed);
            }
            if kind == "AbstractFrequencyDetails" && !value.is_null() {
                value = crate::data_integration::frequency_details(&value)?;
            }
            if kind == "list[RoverWorkload]" {
                if let Some(items) = value.as_array() {
                    value = items.iter().map(rover_workload).collect();
                }
            }
            if let ("datetime", Some(s)) = (kind, value.as_str()) {
                let date = DateTime::parse_from_rfc3339(s).map_err(|_| {
                    format!("Exception: Failed to parse `{s}` into a datetime object")
                })?;
                let precision = if date.timestamp_subsec_micros() == 0 {
                    SecondsFormat::Secs
                } else {
                    SecondsFormat::Micros
                };
                value = date.to_rfc3339_opts(precision, false).into();
            }
            object.insert(field.to_owned(), value);
        }
        Ok(object.into())
    }
    pub fn target(&self, args: &crate::parameters::Values) -> String {
        let mut path = self.path.to_owned();
        for &(placeholder, source) in &self.path_params {
            let encoded = encode(&args[source][0]).replace('+', "%20");
            path = path.replace(&format!("{{{placeholder}}}"), &encoded);
        }
        let mut separator = '?';
        for (key, source) in &self.query {
            if let Some(values) = args.get(*source) {
                let mut append = |value: &str| {
                    path.push(separator);
                    separator = '&';
                    path.push_str(key);
                    path.push('=');
                    path.push_str(&encode(value));
                };
                if self.repeated.contains(key) {
                    for value in values {
                        append(value);
                    }
                } else {
                    append(&values.join(","));
                }
            }
        }
        path
    }
}

// Python quote_plus keeps '~' and escapes '*', unlike form_urlencoded.
pub fn encode(value: &str) -> String {
    let encoded: String = url::form_urlencoded::byte_serialize(value.as_bytes()).collect();
    encoded.replace('*', "%2A").replace("%7E", "~")
}

fn generated_path([start, end, ..]: [u32; 4]) -> &'static str {
    &GENERATED_PATHS[start as usize..end as usize]
}

pub fn generated(path: &str) -> Option<Operation> {
    let index = GENERATED_RANGES
        .binary_search_by(|&range| generated_path(range).cmp(path))
        .ok()?;
    Some(serde_json::from_str(generated_record(index)).expect("validated generated operation"))
}

#[test]
fn generated_routes_have_required_path_parameters() {
    for (index, &range) in GENERATED_RANGES.iter().enumerate() {
        let path = generated_path(range);
        assert_eq!(crate::index::lookup(path), Some(path));
        let _: Operation = serde_json::from_str(generated_record(index)).unwrap();
    }
}

/// Error-only callback routes: pinned commands that fail with a recorded
/// message after option parsing and before authentication.
pub fn error_only(path: &str) -> Option<&'static str> {
    include_str!("../../../data/error-only.tsv")
        .lines()
        .map(|line| line.split_once('\t').expect("error-only route and message"))
        .find_map(|(name, error)| (path == name).then_some(error))
}

/// Resolve a canonical leaf to its operation map and lookup key. The
/// custom registry is loaded, the generated record for the leaf is
/// inserted when present, then the caller registers custom overrides
/// (which win over generated records) before the transfer alias is
/// looked up. Unrelated generated operations are never decoded.
pub fn resolve(
    leaf: &'static str,
    alias: &str,
    register_custom: impl FnOnce(&mut HashMap<&'static str, Operation>),
) -> Option<(HashMap<&'static str, Operation>, String)> {
    let mut operations = registry();
    if let Some(op) = generated(leaf) {
        operations.insert(leaf, op);
    }
    register_custom(&mut operations);
    operations
        .contains_key(alias)
        .then(|| (operations, alias.to_owned()))
}

#[cfg(test)]
mod resolve_tests {
    use super::*;

    #[test]
    fn generated_custom_transfer_and_unknown_resolution() {
        // Generated list resolves through the same lookup the CLI uses.
        let (operations, key) = resolve("iam region list", "iam region list", |_| {}).unwrap();
        let op = &operations[key.as_str()];
        assert_eq!(op.method, "GET");
        assert!(op.path.contains("regions"), "{}", op.path);
        // Custom registration wins over the generated record.
        let (operations, key) = resolve("iam region list", "iam region list", |operations| {
            operations.get_mut("iam region list").unwrap().name = "custom_list";
        })
        .unwrap();
        assert_eq!(operations[key.as_str()].name, "custom_list");
        // Transfer alias resolves to the namespace operation.
        let (operations, key) = resolve("os object put", "os ns get", |_| {}).unwrap();
        assert_eq!(operations[key.as_str()].name, "get_namespace");
        // Unknown / unimplemented leaves do not resolve.
        assert!(resolve("bogus command here", "bogus command here", |_| {}).is_none());
        assert!(error_only("iam region list").is_none());
    }
}
