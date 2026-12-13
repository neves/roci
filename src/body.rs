use crate::{
    operation::Operation,
    parameters::{Failure, Values},
    Result,
};
use serde_json::Value;

fn format_value(value: &Value) -> String {
    match value {
        Value::Array(items) => format!(
            "[{}]",
            items
                .iter()
                .map(format_value)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::Object(map) => format!(
            "{{{}}}",
            map.iter()
                .map(|(k, v)| format!("{}: {}", serde_json::to_string(k).unwrap(), format_value(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        _ => value.to_string(),
    }
}

pub fn serialize(op: &Operation, args: &Values) -> Result<Option<String>> {
    if op.no_payload {
        return Ok(Some(String::new()));
    }
    if op.body.is_empty() && !op.empty_object {
        return Ok(None);
    }
    let mut body = serde_json::json!({});
    for &(wire, source, kind) in &op.body {
        let value = match kind {
            "literal" => Value::from(source),
            "object" => serde_json::json!({}),
            _ => {
                let Some(items) = args.get(source) else {
                    continue;
                };
                let raw = &items[0];
                match kind {
                    "strings" => serde_json::json!(items),
                    "str" => Value::String(raw.clone()),
                    "bool" => Value::Bool(raw == "true"),
                    _ => {
                        crate::input::json(&source.replace('_', "-"), raw).map_err(|e| match e {
                            Failure::Usage(s) | Failure::Missing(s) => s,
                        })?
                    }
                }
            }
        };
        let mut dest = &mut body;
        for key in wire.split('.') {
            dest = &mut dest[key];
        }
        *dest = value;
    }
    let text = format_value(&body);
    let mut wire = String::with_capacity(text.len());
    for unit in text.encode_utf16() {
        if unit < 127 {
            wire.push(unit as u8 as char);
        } else {
            use std::fmt::Write;
            write!(wire, "\\u{unit:04x}").unwrap();
        }
    }
    Ok(Some(wire))
}
