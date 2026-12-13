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
