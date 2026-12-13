use crate::{client::Operation, Result};
use serde_json::{json, Value};

pub const LIST: Operation = Operation {
    service: "identity",
    domain: "identity",
    name: "list_regions",
    path: "/20160918/regions",
    decode,
};

// The SDK falls back to the response text on malformed JSON. Its list
// deserializer then visits each character as a separate region object.
fn decode(text: String) -> Result<Value> {
    let body = serde_json::from_str(&text).unwrap_or(Value::String(text));
    let rows = match body {
        Value::Null => vec![],
        Value::Array(rows) => rows,
        Value::String(text) => vec![Value::Object(Default::default()); text.chars().count()],
        Value::Object(object) => object
            .into_iter()
            .map(|(key, _)| Value::String(key))
            .collect(),
        other => {
            return Err(format!(
                "TypeError: '{}' object is not iterable",
                scalar_type(&other)
            )
            .into())
        }
    };
    if rows.is_empty() {
        return Ok(Value::Null);
    }
    rows.into_iter()
        .map(|row| match row {
            Value::Null => Ok(Value::Null),
            Value::Object(_) => Ok(json!({"key":row["key"],"name":row["name"]})),
            Value::String(s) if s.contains("key") || s.contains("name") => {
                Err("TypeError: string indices must be integers, not 'str'".into())
            }
            Value::String(_) | Value::Array(_) => Ok(json!({"key":null,"name":null})),
            other => Err(format!(
                "TypeError: argument of type '{}' is not iterable",
                scalar_type(&other)
            )
            .into()),
        })
        .collect::<Result<Vec<_>>>()
        .map(Value::Array)
}

fn scalar_type(value: &Value) -> &'static str {
    if value.is_boolean() {
        "bool"
    } else if value.is_f64() {
        "float"
    } else {
        "int"
    }
}
