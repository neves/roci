use serde_json::{json, Value};
use std::time::{Duration, SystemTime};
use url::Position;

use crate::{config::expand, Result};
const PATH: &str = "/20160918/regions";

#[derive(Default)]
pub struct Options {
    config: Option<String>,
    profile: Option<String>,
    endpoint: Option<String>,
    region: Option<String>,
}

impl Options {
    pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Self> {
        let mut opts = Self::default();
        while let Some(flag) = args.next() {
            let slot = match flag.as_str() {
                "--profile" => &mut opts.profile,
                "--config-file" => &mut opts.config,
                "--region" => &mut opts.region,
                "--endpoint" => &mut opts.endpoint,
                _ => return Err(format!("unsupported option {flag}").into()),
            };
            *slot = Some(
                args.next()
                    .ok_or_else(|| format!("missing value for {flag}"))?,
            );
        }
        Ok(opts)
    }
}

pub fn list(opts: Options) -> Result<()> {
    let values = crate::config::load(opts.config, opts.profile)?;
    let field = |key: &str| {
        values
            .get(key)
            .map(String::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("missing config value {key}"))
    };
    let origin = match opts.endpoint {
        Some(origin) => origin,
        None => {
            let region = opts.region.or_else(|| std::env::var("OCI_CLI_REGION").ok());
            let region = match region.as_deref() {
                Some(r) => r,
                None => field("region")?,
            };
            crate::endpoint::origin("identity", region)?
        }
    };
    let url = crate::endpoint::endpoint(&origin, PATH)?;
    let host = &url[Position::BeforeHost..Position::AfterPort];
    let date = httpdate::fmt_http_date(SystemTime::now());
    let key_id = format!(
        "{}/{}/{}",
        field("tenancy")?,
        field("user")?,
        field("fingerprint")?
    );
    let pass = std::env::var("OCI_CLI_PASSPHRASE").ok();
    let auth = crate::signer::sign_get(
        expand(field("key_file")?)?,
        pass.as_deref()
            .or_else(|| values.get("pass_phrase").map(String::as_str)),
        &key_id,
        &date,
        host,
        PATH,
    )?;
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(Duration::from_secs(30))
        .build();
    let request_id = uuid::Uuid::new_v4()
        .simple()
        .to_string()
        .to_ascii_uppercase();
    let response = agent
        .get(url.as_str())
        .set("date", &date)
        .set("opc-request-id", &request_id)
        .set("authorization", &auth)
        .set("accept", "application/json")
        .set("content-type", "application/json")
        .set("opc-client-retries", "true")
        .call()
        .map_err(|err| {
            crate::service_error::format_error(err, "identity", "list_regions", &request_id)
        })?;
    if response.status() != 200 {
        return Err(format!("unexpected HTTP status {}", response.status()).into());
    }
    let regions = read_body(response.into_reader()).and_then(decode)?;
    write_regions(&mut std::io::stdout().lock(), regions)
}

// The SDK falls back to the response text on malformed JSON. Its list
// deserializer then visits each character as a separate region object.
fn read_body(mut input: impl std::io::Read) -> Result<Value> {
    let mut text = String::new();
    input.read_to_string(&mut text)?;
    Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
}

fn decode(body: Value) -> Result<Vec<Value>> {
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
        .collect()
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

fn write_regions(output: &mut dyn std::io::Write, regions: Vec<Value>) -> Result<()> {
    if !regions.is_empty() {
        serde_json::to_writer_pretty(&mut *output, &json!({"data":regions}))?;
        writeln!(output)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_body_distinguishes_io_errors_and_invalid_json() {
        assert!(read_body(&b"\xff"[..]).is_err());
        assert_eq!(read_body(&b"{"[..]).unwrap(), json!("{"));
    }

    #[test]
    fn failed_output_is_reported() {
        let mut empty = Vec::new();
        write_regions(&mut empty, vec![]).unwrap();
        assert!(empty.is_empty());
        let sample = || vec![json!({"key":null,"name":null})];
        let mut expected = Vec::new();
        write_regions(&mut expected, sample()).unwrap();
        assert_eq!(expected.last(), Some(&b'\n'));
        // Fail both during JSON encoding and on the final newline.
        for capacity in [0, expected.len() - 1] {
            let mut storage = vec![0u8; capacity];
            assert!(write_regions(&mut storage.as_mut_slice(), sample()).is_err());
        }
    }
}
