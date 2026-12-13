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
        if op.service == "model_deployment" {
            if raw.trim().is_empty() {
                return Ok(Some(String::new()));
            }
            let value = parse_named(source, raw)?;
            return Ok(Some(match value {
                Value::Null => String::new(),
                Value::String(text) => text,
                other => encode(&other),
            }));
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
                    "external_key" => {
                        serde_json::json!({"hsmPassword":raw,"providerType":"EXTERNAL"})
                    }
                    "customer_key" => crate::download::CustomerKey::load_compatible(raw)?.details(),
                    "secret" => serde_json::json!({"valueType":"SECRETID","secretId":raw}),
                    "str" => Value::String(raw.clone()),
                    "wallet" if !std::path::Path::new(raw).is_file() => Value::String(raw.clone()),
                    "bool" => Value::Bool(raw == "true"),
                    "file" | "wallet" | "tf_state" => Value::String(read_field(kind, raw)?),
                    "json"
                        if op.stdout_errors
                            || matches!(
                                op.name,
                                "copy_object" | "update_log_analytics_log_group"
                            )
                            || (op.service == "data_flow"
                                && matches!(
                                    op.name,
                                    "create_application" | "update_application" | "create_run"
                                )) =>
                    {
                        let name = op
                            .json_parameter_names
                            .get(source)
                            .copied()
                            .unwrap_or(source);
                        parse_named(name, raw)
                            .map_err(|error| crate::output::StdoutError(error.to_string()))?
                    }
                    "json" if op.name == "create_data_guard_association" => {
                        parse_named(source, raw)?
                    }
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

pub fn expand_file_path(raw: &str) -> std::path::PathBuf {
    let mut parts = raw.split('$');
    let mut path = parts.next().unwrap().to_owned();
    for part in parts {
        let end = part
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .unwrap_or(part.len());
        let (name, rest) = part
            .strip_prefix('{')
            .and_then(|s| s.split_once('}'))
            .unwrap_or_else(|| part.split_at(end));
        if let Ok(value) = std::env::var(name) {
            path.push_str(&value);
            path.push_str(rest);
        } else {
            path.push('$');
            path.push_str(part);
        }
    }
    crate::config::expand(&path).unwrap_or_else(|_| path.into())
}

pub fn encode_function_archive(raw: &str) -> std::result::Result<String, String> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use std::io::ErrorKind;

    let path = if raw
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("file://"))
    {
        &raw[7..]
    } else {
        raw
    };
    let path = expand_file_path(path);
    if !path.exists() {
        return Err(format!("UsageError: Archive file '{raw}' does not exist."));
    }
    let filename = path.to_string_lossy().to_ascii_lowercase();
    if !filename.ends_with(".zip") && !filename.ends_with(".jar") {
        return Err(format!(
            "UsageError: Archive file '{raw}' must be a .zip or .jar file."
        ));
    }
    std::fs::read(&path)
        .map(|bytes| STANDARD.encode(bytes))
        .map_err(|error| {
            let fallback = error.to_string();
            let (name, errno, reason) = [
                (
                    ErrorKind::NotFound,
                    ("FileNotFoundError", 2, "No such file or directory"),
                ),
                (
                    ErrorKind::PermissionDenied,
                    ("PermissionError", 13, "Permission denied"),
                ),
                (
                    ErrorKind::IsADirectory,
                    ("IsADirectoryError", 21, "Is a directory"),
                ),
            ]
            .into_iter()
            .find_map(|(kind, detail)| (error.kind() == kind).then_some(detail))
            .unwrap_or((
                "OSError",
                error.raw_os_error().unwrap_or_default(),
                &fallback,
            ));
            format!("{name}: [Errno {errno}] {reason}: '{}'", path.display())
        })
}

fn read_field(kind: &str, raw: &str) -> std::io::Result<String> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    match kind {
        "tf_state" => {
            let path = expand_file_path(raw);
            let abort = |msg| std::io::Error::other(format!("{msg}\nAbort: "));
            if !path.exists() {
                return Err(abort("tf state file does not exist"));
            }
            if !path.is_file() {
                return Err(abort("tf state must be a file."));
            }
            std::fs::read(path).and_then(|bytes| {
                if bytes.is_empty() {
                    Err(abort("Internal error: Unable to generate encoded tf state"))
                } else {
                    Ok(STANDARD.encode(bytes))
                }
            })
        }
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

pub fn encode(body: &Value) -> String {
    escape_json(&format_value(body))
}

pub fn escape_json(text: &str) -> String {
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
