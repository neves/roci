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
    if op.body.is_empty() {
        return Ok(None);
    }
    let mut fields = vec![];
    for &(wire, source, kind) in &op.body {
        if kind == "literal" {
            fields.push(format!("\"{wire}\": {}", Value::from(source)));
            continue;
        }
        let Some(items) = args.get(source) else {
            continue;
        };
        let raw = &items[0];
        let value = match kind {
            "str" => Value::String(raw.clone()),
            "bool" => Value::Bool(raw == "true"),
            _ => crate::input::json(&source.replace('_', "-"), raw).map_err(|e| match e {
                Failure::Usage(s) | Failure::Missing(s) => s,
            })?,
        };
        fields.push(format!("\"{wire}\": {}", format_value(&value)));
    }
    let text = format!("{{{}}}", fields.join(", "));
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
