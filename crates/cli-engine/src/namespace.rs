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

pub fn lookup_error(command: &str, parameter: &str) -> crate::output::StdoutError {
    let option = parameter.replace('_', "-");
    crate::output::StdoutError(format!(
        "Usage: oci {command} [OPTIONS]\n\nError: Unable to retrieve namespace internally. Please provide the namespace using the option \"--['{option}']\"."
    ))
}

pub fn missing_namespace(command: &str, parameter: &str) -> crate::output::StdoutError {
    let option = parameter.replace('_', "-");
    crate::output::StdoutError(format!(
        "Usage: oci {command} [OPTIONS]\n\nError: Missing option(s) --{option}."
    ))
}
