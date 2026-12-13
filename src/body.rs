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
    if let Some((source, json)) = op.payload {
        let raw = &args[source][0];
        if !json {
            return Ok(Some(raw.clone()));
        }
        if op.service == "network_firewall" && source.starts_with("bulk_upload_") {
            return parse_named(source, raw).map(|value| Some(encode(&value)));
        }
        return parse(source, raw).map(|value| Some(encode(&value)));
    }
    if op.no_payload {
        return Ok(Some(String::new()));
    }
    if op.body.is_empty() && !op.empty_object {
        return Ok(None);
    }
    let mut body = serde_json::json!({});
    let mut details = None;
    for &(wire, source, kind) in &op.body {
        let value = match kind {
            "literal" => Value::from(source),
            "object" => serde_json::json!({}),
            "inverted" => Value::Bool(!args.get(source).is_some_and(|items| items[0] == "true")),
            _ if op.nullable.contains(&wire) && !args.contains_key(source) => Value::Null,
            _ => {
                let Some(items) = args.get(source) else {
                    continue;
                };
                let raw = &items[0];
                match kind {
                    "member" | "member_or_null" => {
                        // One wrapper input supplies several fields. Read file:// only once.
                        if details.is_none() {
                            details = Some(parse_named(source, raw)?);
                        }
                        let member = &details.as_ref().unwrap()[wire];
                        if member.is_null() && kind == "member" {
                            continue;
                        }
                        member.clone()
                    }
                    "strings" => serde_json::json!(items),
                    "secret" => serde_json::json!({"valueType":"SECRETID","secretId":raw}),
                    "str" => Value::String(raw.clone()),
                    "wallet" if !std::path::Path::new(raw).is_file() => Value::String(raw.clone()),
                    "bool" => Value::Bool(raw == "true"),
                    "file" | "wallet" => Value::String(read_field(kind, raw)?),
                    _ => parse(source, raw)?,
                }
            }
        };
        let mut dest = &mut body;
        for key in wire.split('.') {
            dest = &mut dest[key];
        }
        *dest = value;
    }
    Ok(Some(encode(&body)))
}

fn read_field(kind: &str, raw: &str) -> std::io::Result<String> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    match kind {
        "wallet" => std::fs::read(raw).map(|bytes| STANDARD.encode(bytes)),
        _ if raw == "-" => std::io::read_to_string(std::io::stdin()),
        _ => std::fs::read_to_string(raw),
    }
}

fn parse(name: &str, raw: &str) -> Result<Value> {
    parse_named(&name.replace('_', "-"), raw)
}

fn parse_named(name: &str, raw: &str) -> Result<Value> {
    crate::input::json(name, raw).map_err(|error| match error {
        Failure::Usage(s) | Failure::Missing(s) => s.into(),
    })
}

fn encode(body: &Value) -> String {
    let text = format_value(body);
    let mut wire = String::with_capacity(text.len());
    for unit in text.encode_utf16() {
        if unit < 127 {
            wire.push(unit as u8 as char);
        } else {
            use std::fmt::Write;
            write!(wire, "\\u{unit:04x}").unwrap();
        }
    }
    wire
}
