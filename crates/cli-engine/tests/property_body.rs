mod support;

use proptest::prelude::*;
use roci_cli_engine::body::encode;
use serde_json::{json, Value};

fn text() -> impl Strategy<Value = String> {
    prop_oneof![
        Just(String::new()),
        Just("🚀\u{7f}\n\"\\\0".into()),
        prop::collection::vec(any::<char>(), 0..16).prop_map(|v| v.into_iter().collect()),
    ]
}

fn document() -> impl Strategy<Value = Value> {
    prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(Value::from),
        text().prop_map(Value::String),
    ]
    .prop_recursive(4, 48, 4, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..5).prop_map(Value::Array),
            prop::collection::vec((text(), inner), 0..5)
                .prop_map(|entries| Value::Object(entries.into_iter().collect())),
        ]
    })
}

#[test]
fn ascii_body_preserves_json_values_and_field_order() {
    support::runner("body", 102)
        .run(&document(), |value| {
            let body = encode(&value);
            prop_assert!(body.is_ascii());
            let decoded: Value = serde_json::from_str(&body).unwrap();
            // Object equality alone ignores insertion order.
            prop_assert_eq!(decoded.to_string(), value.to_string());
            prop_assert_eq!(decoded, value);
            Ok(())
        })
        .unwrap();
}

#[test]
fn python_312_json_dumps_wire_format() {
    let value = json!({"z🚀": ["é","\u{7f}","\0\x08\t\n\x0c\r\"\\",true,null,-12],"a":{}});
    assert_eq!(
        encode(&value),
        r#"{"z\ud83d\ude80": ["\u00e9", "\u007f", "\u0000\b\t\n\f\r\"\\", true, null, -12], "a": {}}"#
    );
}
