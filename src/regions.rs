use std::time::{Duration, SystemTime};
use url::{Position, Url};

use crate::{config::expand, Result};
const PATH: &str = "/20160918/regions";

#[derive(Default)]
pub struct Options {
    config: Option<String>,
    profile: Option<String>,
    endpoint: Option<String>,
}

impl Options {
    pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Self> {
        let mut opts = Self::default();
        while let Some(flag) = args.next() {
            let slot = match flag.as_str() {
                "--profile" => &mut opts.profile,
                "--config-file" => &mut opts.config,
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

fn endpoint(origin: &str) -> Result<Url> {
    let mut url = Url::parse(origin)?;
    if !(url.scheme() == "https"
        || (url.scheme() == "http"
            && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))))
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("expected an HTTPS origin or loopback HTTP origin".into());
    }
    url.set_path(PATH);
    Ok(url)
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
            let region = field("region")?;
            if !region
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            {
                return Err("invalid region".into());
            }
            format!("https://identity.{region}.oraclecloud.com")
        }
    };
    let url = endpoint(&origin)?;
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
    let response = agent
        .get(url.as_str())
        .set("date", &date)
        .set("authorization", &auth)
        .set("accept", "application/json")
        .set("content-type", "application/json")
        .set("opc-client-retries", "true")
        .call()?;
    if response.status() != 200 {
        return Err(format!("unexpected HTTP status {}", response.status()).into());
    }
    let regions: Vec<Region> = serde_json::from_reader(response.into_reader())?;
    write_regions(&mut std::io::stdout().lock(), regions)
}

fn write_regions(output: &mut dyn std::io::Write, regions: Vec<Region>) -> Result<()> {
    if !regions.is_empty() {
        serde_json::to_writer_pretty(&mut *output, &RegionList { data: regions })?;
        writeln!(output)?;
    }
    Ok(())
}

#[derive(serde::Deserialize, serde::Serialize)]
struct Region {
    key: Option<String>,
    name: Option<String>,
}

#[derive(serde::Serialize)]
struct RegionList {
    data: Vec<Region>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_output_is_reported() {
        let mut empty = Vec::new();
        write_regions(&mut empty, vec![]).unwrap();
        assert!(empty.is_empty());
        let sample = || {
            vec![Region {
                key: None,
                name: None,
            }]
        };
        let mut expected = Vec::new();
        write_regions(&mut expected, sample()).unwrap();
        assert_eq!(expected.last(), Some(&b'\n'));
        // Fail both during JSON encoding and on the final newline.
        for capacity in [0, expected.len() - 1] {
            let mut storage = vec![0u8; capacity];
            assert!(write_regions(&mut storage.as_mut_slice(), sample()).is_err());
        }
    }

    #[test]
    fn invalid_url_is_rejected() {
        assert!(endpoint("bad url").is_err());
    }

    #[test]
    fn endpoint_must_be_an_origin_and_requires_tls_outside_loopback() {
        assert_eq!(endpoint("https://example.org/").unwrap().path(), PATH);
        for origin in [
            "http://example.org",
            "https://user@example.org",
            "https://example.org/?x",
            "https://example.org/path",
        ] {
            assert!(endpoint(origin).is_err());
        }
    }
}
