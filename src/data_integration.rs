use crate::output::{normalize_enum, StdoutError};
use serde_json::{json, Value};

const FREQUENCIES: &[&str] = &["HOURLY", "DAILY", "WEEKLY", "MONTHLY", "CUSTOM"];
const MODEL_TYPES: &[&str] = &[
    "HOURLY",
    "DAILY",
    "WEEKLY",
    "MONTHLY",
    "MONTHLY_RULE",
    "CUSTOM",
];
const WEEKDAYS: &[&str] = &[
    "MONDAY",
    "TUESDAY",
    "WEDNESDAY",
    "THURSDAY",
    "FRIDAY",
    "SATURDAY",
    "SUNDAY",
];
const WEEKS: &[&str] = &["FIRST", "SECOND", "THIRD", "FOURTH", "FIFTH", "LAST"];

pub fn frequency_details(details: &Value) -> crate::Result<Value> {
    let model_type = details
        .get("modelType")
        .ok_or_else(|| StdoutError("KeyError: 'modelType'".into()))?;
    let mut result = json!({
        "frequency": normalize_enum(details["frequency"].clone(), FREQUENCIES),
        "model-type": normalize_enum(model_type.clone(), MODEL_TYPES),
    });

    match model_type.as_str() {
        Some("HOURLY" | "DAILY") => {
            result["interval"] = details["interval"].clone();
        }
        Some("WEEKLY") => {
            result["days"] = details["days"]
                .as_array()
                .map(|days| {
                    Value::Array(
                        days.iter()
                            .cloned()
                            .map(|day| normalize_enum(day, WEEKDAYS))
                            .collect(),
                    )
                })
                .unwrap_or(Value::Null);
        }
        Some("MONTHLY") => {
            result["interval"] = details["interval"].clone();
            result["days"] = details["days"].clone();
        }
        Some("MONTHLY_RULE") => {
            result["interval"] = details["interval"].clone();
            result["day-of-week"] = normalize_enum(details["dayOfWeek"].clone(), WEEKDAYS);
            result["week-of-month"] = normalize_enum(details["weekOfMonth"].clone(), WEEKS);
        }
        Some("CUSTOM") => {
            result["custom-expression"] = details["customExpression"].clone();
            return Ok(result);
        }
        _ => return Ok(result),
    }

    let time = &details["time"];
    result["time"] = if time.is_null() {
        Value::Null
    } else {
        json!({"hour": time["hour"], "minute": time["minute"], "second": time["second"]})
    };
    Ok(result)
}
