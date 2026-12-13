use crate::Result;
use serde_json::{json, Value};

pub fn write(output: &mut dyn std::io::Write, data: Value, next: Option<String>) -> Result<()> {
    let mut envelope = json!({});
    if let Some(token) = next {
        eprintln!("WARNING: This operation supports pagination and not all resources were returned.  Re-run using the --all option to auto paginate and list all resources.");
        envelope["opc-next-page"] = token.into();
    }
    if !data.is_null() && !data.as_array().is_some_and(Vec::is_empty) {
        envelope["data"] = data;
    }
    if envelope != json!({}) {
        serde_json::to_writer_pretty(&mut *output, &envelope)?;
        writeln!(output)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_output_is_reported() {
        let mut empty = Vec::new();
        write(&mut empty, Value::Null, None).unwrap();
        assert!(empty.is_empty());
        write(&mut empty, json!([]), Some("next".to_owned())).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&empty).unwrap(),
            json!({"opc-next-page":"next"})
        );
        let sample = || json!([{"key":null,"name":null}]);
        let mut expected = Vec::new();
        write(&mut expected, sample(), None).unwrap();
        assert_eq!(expected.last(), Some(&b'\n'));
        // Fail both during JSON encoding and on the final newline.
        for capacity in [0, expected.len() - 1] {
            let mut storage = vec![0u8; capacity];
            assert!(write(&mut storage.as_mut_slice(), sample(), None).is_err());
        }
    }
}
