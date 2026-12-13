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
    connect: i64,
    read: i64,
    pub no_retry: bool,
    pub max_retries: i64,
}

impl Options {
    pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Self> {
        let mut opts = Self::default();
        while let Some(flag) = args.next() {
            if flag == "--no-retry" {
                opts.no_retry = true;
                continue;
            }
            if matches!(
                flag.as_str(),
                "--connection-timeout" | "--read-timeout" | "--max-retries"
            ) {
                let value = args.next().unwrap_or_default();
                let seconds=value.parse::<i64>().map_err(|_|format!("Usage: oci [OPTIONS] [COMMAND] [ARGS]...\n\nError: Invalid value for '{flag}': '{value}' is not a valid integer."))?;
                match flag.as_str() {
                    "--max-retries" => opts.max_retries = seconds,
                    "--connection-timeout" => opts.connect = seconds,
                    _ => opts.read = seconds,
                }
                continue;
            }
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
    if opts.max_retries < 0 {
        return Err(
            "ValueError: The max number of attempts must be >= 1, with 1 indicating no retries"
                .into(),
        );
    }
    let timeouts = durations(opts.connect, opts.read)?;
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
        .timeout_connect(timeouts.0)
        .timeout_read(timeouts.1)
        .build();
    let request_id = uuid::Uuid::new_v4()
        .simple()
        .to_string()
        .to_ascii_uppercase();
    let mut request = agent
        .get(url.as_str())
        .set("date", &date)
        .set("opc-request-id", &request_id)
        .set("authorization", &auth)
        .set("accept", "application/json")
        .set("content-type", "application/json");
    if !opts.no_retry {
        request = request.set("opc-client-retries", "true");
    }
    let response = request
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

fn durations(connect: i64, read: i64) -> Result<(Duration, Duration)> {
    if connect < 0 || read < 0 {
        let display = |v: i64, default: &str| {
            if v == 0 {
                default.to_owned()
            } else {
                v.to_string()
            }
        };
        return Err(format!("ValueError: Invalid timeout ({}, {}). Pass a (connect, read) timeout tuple, or a single float to set both timeouts to the same value",display(connect,"10.0"),display(read,"60.0")).into());
    }
    let seconds = |v: i64, default| Duration::from_secs(if v == 0 { default } else { v as u64 });
    Ok((seconds(connect, 10), seconds(read, 60)))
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
