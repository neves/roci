use crate::Result;
use serde_json::{json, Value};

#[derive(Default)]
pub struct Format {
    pub table: bool,
    pub query: Option<std::result::Result<String, String>>,
    pub raw: bool,
}

pub fn write(
    output: &mut dyn std::io::Write,
    data: Value,
    next: Option<String>,
    format: &Format,
) -> Result<()> {
    write_with_metadata(output, data, next, json!({}), format)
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
    if envelope != json!({}) {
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
        } else if format.table {
            envelope = envelope["data"].take();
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
    }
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
