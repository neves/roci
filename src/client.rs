use serde_json::Value;
use std::time::{Duration, SystemTime};
use url::Position;

use crate::{config::expand, Result};
pub struct Operation {
    pub service: &'static str,
    pub domain: &'static str,
    pub name: &'static str,
    pub path: &'static str,
    pub decode: fn(String) -> Result<Value>,
}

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

pub fn execute(op: &Operation, opts: Options) -> Result<()> {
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
            crate::endpoint::origin(op.domain, region)?
        }
    };
    let url = crate::endpoint::endpoint(&origin, op.path)?;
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
        op.path,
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
        .map_err(|err| crate::service_error::format_error(err, op.service, op.name, &request_id))?;
    if response.status() != 200 {
        return Err(format!("unexpected HTTP status {}", response.status()).into());
    }
    let data = read_body(response.into_reader()).and_then(op.decode)?;
    crate::output::write(&mut std::io::stdout().lock(), data)
}

fn read_body(mut input: impl std::io::Read) -> Result<String> {
    let mut text = String::new();
    input.read_to_string(&mut text)?;
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_reads_are_propagated() {
        assert!(read_body(&b"\xff"[..]).is_err());
        assert_eq!(read_body(&b"hello"[..]).unwrap(), "hello");
    }
}
