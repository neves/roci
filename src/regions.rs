use base64::{engine::general_purpose::STANDARD, Engine};
use ring::{
    rand::SystemRandom,
    signature::{RsaKeyPair, RSA_PKCS1_SHA256},
};
use rustls_pki_types::{pem::PemObject, PrivateKeyDer};
use std::{
    collections::HashMap,
    env, fs,
    path::PathBuf,
    time::{Duration, SystemTime},
};
use url::{Position, Url};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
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

fn expand(path: &str) -> Result<PathBuf> {
    if let Some(relative) = path.strip_prefix("~/") {
        return Ok(PathBuf::from(env::var("HOME")?).join(relative));
    }
    Ok(path.into())
}

fn profile<'a>(text: &'a str, name: &str) -> Result<HashMap<&'a str, &'a str>> {
    let mut defaults = HashMap::new();
    let mut selected = HashMap::new();
    let mut section = "";
    let mut found = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with(['#', ';']) || line.is_empty() {
            continue;
        }
        if let Some(header) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = header.trim();
            found |= section == name;
        } else if section == name || section == "DEFAULT" {
            let (key, value) = line.split_once('=').ok_or("invalid config entry")?;
            let values = if section == name {
                &mut selected
            } else {
                &mut defaults
            };
            values.insert(key.trim(), value.trim());
        }
    }
    if !found {
        return Err(format!("profile {name} not found").into());
    }
    defaults.extend(selected);
    Ok(defaults)
}

fn sign(path: PathBuf, message: &str) -> Result<String> {
    let pem = PrivateKeyDer::from_pem_file(path)?;
    let key = match pem {
        PrivateKeyDer::Pkcs1(key) => RsaKeyPair::from_der(key.secret_pkcs1_der()),
        PrivateKeyDer::Pkcs8(key) => RsaKeyPair::from_pkcs8(key.secret_pkcs8_der()),
        _ => return Err("expected an RSA private key".into()),
    }
    .map_err(|_| "invalid RSA private key")?;
    encode_signature(key.public().modulus_len(), &|signature| {
        key.sign(
            &RSA_PKCS1_SHA256,
            &SystemRandom::new(),
            message.as_bytes(),
            signature,
        )
    })
}

fn encode_signature(
    length: usize,
    sign: &dyn Fn(&mut [u8]) -> std::result::Result<(), ring::error::Unspecified>,
) -> Result<String> {
    let mut signature = vec![0; length];
    sign(&mut signature).map_err(|_| "RSA signing failed")?;
    Ok(STANDARD.encode(signature))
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
    let config = opts.config.or_else(|| env::var("OCI_CLI_CONFIG_FILE").ok());
    let name = opts.profile.or_else(|| env::var("OCI_CLI_PROFILE").ok());
    let text = fs::read_to_string(expand(config.as_deref().unwrap_or("~/.oci/config"))?)?;
    let values = profile(&text, name.as_deref().unwrap_or("DEFAULT"))?;
    let field = |key: &str| {
        values
            .get(key)
            .copied()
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
    let message = format!("date: {date}\n(request-target): get {PATH}\nhost: {host}");
    let key_id = format!(
        "{}/{}/{}",
        field("tenancy")?,
        field("user")?,
        field("fingerprint")?
    );
    let signature = sign(expand(field("key_file")?)?, &message)?;
    let auth = format!(
        r#"Signature version="1",keyId="{key_id}",algorithm="rsa-sha256",headers="date (request-target) host",signature="{signature}""#
    );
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
    fn signature_is_base64_encoded() {
        let encoded = encode_signature(3, &|buf| {
            buf.copy_from_slice(b"abc");
            Ok(())
        })
        .unwrap();
        assert_eq!(encoded, "YWJj");
    }

    #[test]
    fn failed_signer_never_returns_a_partial_signature() {
        let error = encode_signature(256, &|buffer| {
            buffer[0] = 1;
            Err(ring::error::Unspecified)
        })
        .unwrap_err();
        assert_eq!(error.to_string(), "RSA signing failed");
    }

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
    fn invalid_profile_and_url_are_rejected() {
        assert!(profile("[DEFAULT]\ninvalid", "DEFAULT").is_err());
        assert!(endpoint("bad url").is_err());
    }

    #[test]
    fn inherits_default_config_and_overrides_values() {
        let text = "# profile\n[DEFAULT]\nuser = first\nregion = us-ashburn-1\n[other]\nuser=second\nkey_file=~/a=b\n";
        let config = profile(text, "other").unwrap();
        assert_eq!(config["region"], "us-ashburn-1");
        assert_eq!(config["user"], "second");
        assert_eq!(config["key_file"], "~/a=b");
        assert!(profile(text, "missing").is_err());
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
