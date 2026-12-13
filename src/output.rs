use crate::Result;
use serde_json::{json, Value};

pub fn write(output: &mut dyn std::io::Write, data: Value) -> Result<()> {
    if !data.is_null() {
        serde_json::to_writer_pretty(&mut *output, &json!({"data":data}))?;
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
        write(&mut empty, Value::Null).unwrap();
        assert!(empty.is_empty());
        let sample = || json!([{"key":null,"name":null}]);
        let mut expected = Vec::new();
        write(&mut expected, sample()).unwrap();
        assert_eq!(expected.last(), Some(&b'\n'));
        // Fail both during JSON encoding and on the final newline.
        for capacity in [0, expected.len() - 1] {
            let mut storage = vec![0u8; capacity];
            assert!(write(&mut storage.as_mut_slice(), sample()).is_err());
        }
    }
}
