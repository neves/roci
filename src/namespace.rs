use crate::Result;
use serde_json::Value;

pub fn decode(text: String) -> Result<Value> {
    if text.is_empty() {
        return Ok(Value::Null);
    }
    Ok(Value::String(
        serde_json::from_str::<String>(&text).unwrap_or(text),
    ))
}

fn listing(versions: bool) -> (&'static str, &'static str) {
    if versions {
        ("list-object-versions", "namespace-name")
    } else {
        ("list", "namespace")
    }
}

pub fn lookup_error(versions: bool) -> crate::output::StdoutError {
    let (command, option) = listing(versions);
    crate::output::StdoutError(format!(
        "Usage: oci os object {command} [OPTIONS]\n\nError: Unable to retrieve namespace internally. Please provide the namespace using the option \"--['{option}']\"."
    ))
}

pub fn missing_namespace(versions: bool) -> crate::output::StdoutError {
    let (command, option) = listing(versions);
    crate::output::StdoutError(format!(
        "Usage: oci os object {command} [OPTIONS]\n\nError: Missing option(s) --{option}."
    ))
}
