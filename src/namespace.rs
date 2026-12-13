use crate::{client::Operation, Result};
use serde_json::Value;

pub const GET: Operation = Operation {
    service: "object_storage",
    domain: "objectstorage",
    name: "get_namespace",
    path: "/n",
    decode,
};
fn decode(text: String) -> Result<Value> {
    if text.is_empty() {
        return Ok(Value::Null);
    }
    Ok(Value::String(
        serde_json::from_str::<String>(&text).unwrap_or(text),
    ))
}
