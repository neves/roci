use crate::Result;
use serde_json::{json, Value};

#[derive(Default)]
pub struct Format {
    pub table: bool,
    pub query: Option<std::result::Result<String, String>>,
    pub raw: bool,
}

pub fn normalize_enum(value: Value, allowed: &[&str]) -> Value {
    if value.as_str().is_some_and(|name| !allowed.contains(&name)) {
        "UNKNOWN_ENUM_VALUE".into()
    } else {
        value
    }
}

pub fn write(
    output: &mut dyn std::io::Write,
    data: Value,
    next: Option<String>,
    format: &Format,
) -> Result<()> {
    write_with_metadata(output, data, next, json!({}), format)
}

pub fn display_headers(response: &ureq::Response) -> Value {
    let headers = [
        "etag",
        "opc-next-page",
        "opc-work-request-id",
        "opc-total-items",
        "opc-next-cursor",
    ];
    Value::Object(
        headers
            .into_iter()
            .filter_map(|name| {
                response
                    .header(name)
                    .map(|value| (name.into(), Value::String(value.into())))
            })
            .collect(),
    )
}

pub fn write_with_metadata(
    output: &mut dyn std::io::Write,
    data: Value,
    next: Option<String>,
    mut envelope: Value,
    format: &Format,
) -> Result<()> {
    if let Some(token) = next {
        eprintln!("WARNING: This operation supports pagination and not all resources were returned.  Re-run using the --all option to auto paginate and list all resources.");
        envelope["opc-next-page"] = token.into();
    }
    if !data.is_null() && !data.as_array().is_some_and(Vec::is_empty) {
        envelope["data"] = data;
    }
    write_envelope(output, envelope, format)
}

pub fn write_envelope(
    output: &mut dyn std::io::Write,
    mut envelope: Value,
    format: &Format,
) -> Result<()> {
    if envelope == json!({}) {
        return Ok(());
    }
    if format.table && format.query.is_none() {
        envelope = envelope["data"].take();
    }
    write_document(output, envelope, format)
}

pub fn write_document(
    output: &mut dyn std::io::Write,
    mut envelope: Value,
    format: &Format,
) -> Result<()> {
    envelope.sort_all_objects();
    if let Some(expression) = &format.query {
        let result = jmespath::compile(expression.as_deref().map_err(String::clone)?)
            .and_then(|expr| expr.search(&envelope))
            .map_err(crate::query::diagnostic)?;
        envelope = serde_json::to_value(result.as_ref()).expect("JMESPath result");
        if envelope.is_null() {
            eprintln!("Query returned empty result, no output to show.");
            return Ok(());
        }
    }
    if format.table {
        return output
            .write_all(crate::table::render(&envelope).as_bytes())
            .map_err(Into::into);
    }
    if let (true, Some(text)) = (format.raw, envelope.as_str()) {
        return writeln!(output, "{text}").map_err(Into::into);
    }
    serde_json::to_writer_pretty(&mut *output, &envelope)?;
    writeln!(output)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn query_strings_and_missing_results() {
        for (expression, expected) in [("data", "demo\n"), ("missing", "")] {
            let mut out = Vec::new();
            let format = Format {
                query: Some(Ok(expression.to_owned())),
                raw: true,
                ..Format::default()
            };
            write(&mut out, json!("demo"), None, &format).unwrap();
            assert_eq!(out, expected.as_bytes());
        }
    }

    #[test]
    fn object_stream_reports_each_write_failure() {
        for (objects, last, mut started) in [
            (json!([{"name": "first"}]), false, false),
            (json!([{"name": "next"}]), false, true),
            (json!([]), true, true),
        ] {
            assert!(
                stream_object_page(&mut &mut [0u8; 0][..], objects, last, &mut started).is_err()
            );
        }
    }

    #[test]
    fn failed_output_is_reported() {
        let missing = Format {
            query: Some(Err("missing query".into())),
            ..Format::default()
        };
        assert_eq!(
            write(&mut Vec::new(), json!("demo"), None, &missing)
                .unwrap_err()
                .to_string(),
            "missing query"
        );
        let bad = Format {
            query: Some(Ok("data[".into())),
            ..Format::default()
        };
        assert!(write(&mut Vec::new(), json!("demo"), None, &bad).is_err());
        let mut empty = Vec::new();
        write(&mut empty, Value::Null, None, &Format::default()).unwrap();
        assert!(empty.is_empty());
        write(
            &mut empty,
            json!([]),
            Some("next".to_owned()),
            &Format::default(),
        )
        .unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&empty).unwrap(),
            json!({"opc-next-page":"next"})
        );
        let sample = || json!([{"key":null,"name":null}]);
        let mut expected = Vec::new();
        write(&mut expected, sample(), None, &Format::default()).unwrap();
        let mut table = Vec::new();
        write(
            &mut table,
            sample(),
            None,
            &Format {
                table: true,
                ..Format::default()
            },
        )
        .unwrap();
        assert!(table.starts_with(b"+"));
        assert_eq!(expected.last(), Some(&b'\n'));
        // Fail both during JSON encoding and on the final newline.
        for capacity in [0, expected.len() - 1] {
            let mut storage = vec![0u8; capacity];
            assert!(write(
                &mut storage.as_mut_slice(),
                sample(),
                None,
                &Format::default()
            )
            .is_err());
        }
    }
}

#[derive(Debug)]
pub struct StdoutError(pub String);

impl std::fmt::Display for StdoutError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for StdoutError {}

pub fn stream_object_page(
    output: &mut dyn std::io::Write,
    objects: Value,
    last: bool,
    started: &mut bool,
) -> Result<()> {
    let mut frame = String::new();
    if objects.as_array().is_some_and(|rows| !rows.is_empty()) {
        let mut page = json!({"data": objects});
        page.sort_all_objects();
        let page = serde_json::to_string_pretty(&page).expect("serialize object page");
        // The reference leaves the final object open until the next page arrives.
        let fragment = page
            .strip_prefix("{\n  \"data\": [\n")
            .and_then(|page| page.strip_suffix("}\n  ]\n}"))
            .expect("pretty-printed nonempty object page");
        let prefix = if *started {
            "    },\n"
        } else {
            *started = true;
            "{\n  \"data\": [\n "
        };
        frame = format!("{prefix}{fragment}\n");
    }
    if last && *started {
        frame.push_str("    }\n  ],\n");
    }
    output
        .write_all(frame.as_bytes())
        .and_then(|()| output.flush())
        .map_err(Into::into)
}

pub fn finish_object_stream(output: &mut dyn std::io::Write, prefixes: &[Value]) -> Result<()> {
    let repr = prefixes
        .iter()
        .filter_map(Value::as_str)
        .map(python_string_literal)
        .collect::<Vec<_>>()
        .join(", ");
    writeln!(output, "  \"prefixes\": [{repr}]\n}}").map_err(Into::into)
}

fn python_string_literal(value: &str) -> String {
    use std::fmt::Write as _;
    let quote = if value.contains('\'') && !value.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut output = String::from(quote);
    for character in value.chars() {
        match character {
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            character if character == quote || character == '\\' => {
                output.push('\\');
                output.push(character);
            }
            character if character.is_control() => {
                write!(output, "\\x{:02x}", character as u32).expect("write to string");
            }
            character => output.push(character),
        }
    }
    output.push(quote);
    output
}

#[derive(Debug)]
pub struct SilentError;

impl std::fmt::Display for SilentError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("command failed")
    }
}

impl std::error::Error for SilentError {}

#[test]
fn silent_error_has_a_fallback_message() {
    let error: Box<dyn std::error::Error> = SilentError.into();
    assert_eq!(error.to_string(), "command failed");
}
