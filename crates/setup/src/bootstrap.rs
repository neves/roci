use super::{Config, ConfigUpdate, SigningKey, DEFAULT_KEY};
use crate::Result;
use roci_cli_engine::{
    client, endpoint, global_options::Options, output::StdoutError, parameters::Values,
    profile_list, rc::RcFile, request_id, service_error, signer, transport,
};
use rsa::pkcs8::EncodePrivateKey;
use serde_json::{json, Value};
use std::{
    path::Path,
    time::{Instant, SystemTime},
};
use url::{Position, Url};
use zeroize::Zeroizing;

const IDENTITY: &str = "identity.{region}.oci.{domain}";
const CONTENT_TYPE: &str = "application/json";

/// Browser-session credentials handed to bootstrap by the executable's
/// login provider (the Session group owns login; setup never imports it).
pub struct BootstrapSession {
    pub region: String,
    pub key: rsa::RsaPrivateKey,
    pub tenant: String,
    pub user: String,
    pub token: Zeroizing<String>,
}

/// Why starting browser login failed, preserving bootstrap's reporting:
/// invalid region and other start failures are stdout diagnostics,
/// completion failures propagate as-is.
pub enum LoginFailure {
    InvalidRegion,
    Stdout(String),
    Other(Box<dyn std::error::Error>),
}

/// A started browser login, completed after bootstrap has built its
/// transport (preserving the original validation order).
pub trait PendingLogin {
    fn finish(self: Box<Self>) -> Result<BootstrapSession>;
}

/// Injected by the executable; implemented over the Session group.
pub trait LoginProvider {
    fn start(&self, region: &str) -> std::result::Result<Box<dyn PendingLogin>, LoginFailure>;
}

#[derive(Debug)]
struct KeyLimit;

impl std::fmt::Display for KeyLimit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("API key limit exceeded")
    }
}

impl std::error::Error for KeyLimit {}

struct Identity {
    base: Url,
    agent: ureq::Agent,
    key: ring::signature::RsaKeyPair,
    key_id: Zeroizing<String>,
    attempts: i64,
}

impl Identity {
    fn for_session(
        session: &BootstrapSession,
        explicit: Option<&str>,
        agent: ureq::Agent,
        attempts: i64,
    ) -> Result<Self> {
        let base = identity_base(explicit, &session.region)?;
        session_signer(&session.key).map(|key| Self {
            base,
            agent,
            key,
            key_id: Zeroizing::new(format!("ST${}", session.token.as_str())),
            attempts,
        })
    }

    fn request(
        &self,
        method: &str,
        segments: &[&str],
        operation: &str,
        body: Option<&[u8]>,
    ) -> Result<ureq::Response> {
        let mut url = self.base.clone();
        url.path_segments_mut()
            .expect("validated origin")
            .pop_if_empty()
            .extend(segments);
        let host = &url[Position::BeforeHost..Position::AfterPort];
        let retry_token = body.map(|_| uuid::Uuid::new_v4().to_string());
        let request_id = request_id::fresh();
        let start = Instant::now();
        let mut attempt = 0;
        loop {
            attempt += 1;
            let date = httpdate::fmt_http_date(SystemTime::now());
            let (authorization, digest) = signer::sign_request(
                &self.key,
                &self.key_id,
                signer::Request {
                    date: &date,
                    host: Some(host),
                    delegated: None,
                    target: &url[Position::BeforePath..],
                    method,
                    content_type: CONTENT_TYPE,
                    body,
                },
            )?;
            let mut request = self
                .agent
                .request(method, url.as_str())
                .set("date", &date)
                .set("authorization", &authorization)
                .set("opc-request-id", &request_id)
                .set("accept", CONTENT_TYPE)
                .set("content-type", CONTENT_TYPE);
            if self.attempts > 1 {
                request = request.set("opc-client-retries", "true");
            }
            let response = if let (Some(body), Some(digest), Some(retry_token)) =
                (body, digest, &retry_token)
            {
                request
                    .set("x-content-sha256", &digest)
                    .set("opc-retry-token", retry_token)
                    .send_bytes(body)
            } else {
                request.call()
            };
            let (transient, error) = match response {
                Ok(response) if response.status() < 300 => return Ok(response),
                Ok(response) | Err(ureq::Error::Status(409, response)) => {
                    let status = response.status();
                    let id = response
                        .header("opc-request-id")
                        .unwrap_or(&request_id)
                        .to_owned();
                    let endpoint = response.get_url().to_owned();
                    let raw = response.into_string()?;
                    if status == 409
                        && operation == "upload_api_key"
                        && serde_json::from_str::<Value>(&raw)
                            .is_ok_and(|error| error["code"] == "ApiKeyLimitExceeded")
                    {
                        return Err(KeyLimit.into());
                    }
                    service_error::format_status(
                        status, method, "identity", operation, &id, &endpoint, raw,
                    )
                }
                Err(error) => {
                    service_error::format_error(error, method, "identity", operation, &request_id)
                }
            };
            if !transient
                || method == "DELETE"
                || !client::can_retry(attempt, self.attempts, start.elapsed())
            {
                return Err(error);
            }
            std::thread::sleep(client::backoff(attempt, rand::random()));
        }
    }
}

fn decode(response: ureq::Response) -> Result<Value> {
    Ok(serde_json::from_str(&response.into_string()?)?)
}

fn replace_key(client: &Identity, key_path: &[&str], config: &Config) -> Result<bool> {
    let keys = decode(client.request("GET", key_path, "list_api_keys", None)?)?;
    let keys = keys.as_array().ok_or("Invalid API key listing")?;
    println!("ApiKey limit has been reached for this user account.");
    println!("The following API keys are currently enabled for this account:");
    for (index, key) in keys.iter().enumerate() {
        let fingerprint = key["fingerprint"].as_str().unwrap_or("None");
        let timestamp = key["timeCreated"]
            .as_str()
            .unwrap_or("None")
            .replace('T', " ")
            .replace('Z', "+00:00");
        eprintln!(
            "\tKey [{}]: Fingerprint: {fingerprint}, Time Created: {timestamp}",
            index + 1
        );
    }
    let question = "Enter the fingerprint of the API key to delete to make space for the new key (leave empty to skip deletion and exit command): ";
    let fingerprint = loop {
        let value = super::line(question).ok_or("Abort: ")?;
        if value.is_empty() {
            println!("Bootstrap process canceled.");
            return Ok(false);
        }
        let confirmation = super::prompt("Repeat for confirmation", None).map_err(|_| "Abort: ")?;
        if value == confirmation {
            break value;
        }
        println!("Error: The two entered values do not match.");
    };
    config.ensure_current()?;
    let mut path = key_path.to_vec();
    path.push(&fingerprint);
    client.request("DELETE", &path, "delete_api_key", None)?;
    println!("Deleted Api key with fingerprint: {fingerprint}");
    Ok(true)
}

fn bootstrap_profile(home: &Path, values: &Values) -> Result<Config> {
    let default = home.join("config");
    let path = match super::option(values, "config_location").filter(|value| !value.is_empty()) {
        Some(location) => super::absolute(&super::expand_at_home(location, home))?,
        None => default.clone(),
    };
    let existing = super::read_config(&path)?;
    if let Some(text) = &existing {
        profile_list::parse(text)?;
    }
    let profile = match super::option(values, "profile_name").filter(|value| !value.is_empty()) {
        Some(profile) => profile.to_owned(),
        None if default.is_file() => {
            let source = super::read_config(&default)?.unwrap_or_default();
            let (defaults, sections) = profile_list::parse(&source)?;
            let mut names: Vec<_> = sections
                .iter()
                .map(|(name, _)| name.to_ascii_uppercase())
                .collect();
            if !defaults.is_empty() {
                names.push("DEFAULT".into());
            }
            let profile = super::prompt(
                "Enter the name of the profile you would like to create",
                None,
            )
            .map_err(|_| "Abort: ")?;
            let uppercase = profile.to_ascii_uppercase();
            if names.contains(&uppercase) {
                println!("Profile {uppercase} already exists in config. Cannot specify a profile that conflicts with any existing profile(s): {}", names.join(", "));
            }
            profile
        }
        None => "DEFAULT".into(),
    };
    super::validate_profile(&profile)?;
    Ok(Config {
        path,
        profile,
        existing,
        update: ConfigUpdate::ReplaceProfile,
    })
}

pub(super) fn retain_other_config(source: &str, profile: &str, result: &mut String) {
    const CREDENTIALS: &[&str] = &[
        "user",
        "fingerprint",
        "key_file",
        "key_content",
        "tenancy",
        "region",
        "pass_phrase",
        "security_token_file",
        "delegation_token_file",
    ];
    let mut skip_section = false;
    let mut in_default = false;
    for line in source.lines() {
        let trimmed = line.trim();
        if let Some(section) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            skip_section = profile != "DEFAULT" && section.trim() == profile;
            in_default = profile == "DEFAULT" && section.trim() == "DEFAULT";
        }
        let skip_entry = in_default
            && trimmed.split_once(['=', ':']).is_some_and(|(key, _)| {
                CREDENTIALS.contains(&key.trim().to_ascii_lowercase().as_str())
            });
        if !skip_section && !skip_entry {
            result.push_str(line);
            result.push('\n');
        }
    }
}

fn identity_base(explicit: Option<&str>, region: &str) -> Result<Url> {
    let origin = match explicit {
        Some(origin) => origin.to_owned(),
        None => endpoint::origin(IDENTITY, region)?,
    };
    endpoint::endpoint(&origin, "/")
}

fn home_identity_base(explicit: Option<&str>, subscriptions: &Value) -> Result<Url> {
    subscriptions
        .as_array()
        .and_then(|regions| regions.iter().find(|region| region["isHomeRegion"] == true))
        .and_then(|home| home["regionName"].as_str())
        .ok_or_else(|| "No home region in the tenancy's region subscriptions".into())
        .and_then(|region| identity_base(explicit, region))
}

fn session_signer(key: &rsa::RsaPrivateKey) -> Result<ring::signature::RsaKeyPair> {
    ring::signature::RsaKeyPair::from_pkcs8(key.to_pkcs8_der()?.as_bytes())
        .map_err(|_| "Could not load browser session key".into())
}

pub fn run(
    values: &Values,
    global: Vec<String>,
    rc: &RcFile,
    display: &str,
    login_provider: &dyn LoginProvider,
) -> Result<()> {
    let mut opts = Options::parse(global.into_iter())?;
    opts.apply_defaults(rc, display);
    let home = super::absolute(&super::oci_home()?)?;
    let config = bootstrap_profile(&home, values)?;
    let region = match opts.region.as_deref().filter(|value| !value.is_empty()) {
        Some(region) => region.to_owned(),
        None => roci_cli_engine::input::prompt_region(&mut super::line, super::external_region)?,
    };
    let login = match login_provider.start(&region) {
        Ok(login) => login,
        Err(LoginFailure::InvalidRegion) => {
            let valid = roci_oci_core::regions::canonical_names()
                .map(|name| format!("'{name}'"))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(StdoutError(format!(
                "Error: {region} is not a valid region. Valid regions are \n[{valid}]"
            ))
            .into());
        }
        Err(LoginFailure::Stdout(error)) => return Err(StdoutError(error).into()),
        Err(LoginFailure::Other(error)) => return Err(error),
    };
    let explicit = opts.endpoint.as_deref();
    let timeouts = client::durations(opts.connect, opts.read)?;
    let agent = match opts.proxy.as_deref() {
        Some(proxy) => transport::proxied(timeouts, opts.cert_bundle, proxy)?,
        None => transport::builder(timeouts, opts.cert_bundle)?
            .try_proxy_from_env(explicit.is_none())
            .build(),
    };
    let attempts = if opts.no_retry {
        1
    } else if opts.max_retries == 0 {
        8
    } else {
        opts.max_retries
    };
    let (session, mut client) = login.finish().and_then(|session| {
        Identity::for_session(&session, explicit, agent, attempts).map(|client| (session, client))
    })?;
    let subscriptions = decode(client.request(
        "GET",
        &[
            "20160918",
            "tenancies",
            &session.tenant,
            "regionSubscriptions",
        ],
        "list_region_subscriptions",
        None,
    )?)?;
    client.base = home_identity_base(explicit, &subscriptions)?;
    let (material, pass, pem) =
        super::public_key_material(&session.key.to_public_key()).and_then(|material| {
            let pass = super::passphrase().map_err(|_| "Abort: ")?;
            super::private_pem(&session.key, pass.as_deref().map(String::as_str))
                .map(|pem| (material, pass, pem))
        })?;
    // Keep each key pair separate so a failed config write leaves old profiles usable.
    let profile_dir = home.join("sessions").join(&config.profile);
    super::create_directory(&profile_dir)?;
    let dir = tempfile::Builder::new()
        .prefix("api-key-")
        .tempdir_in(profile_dir)?;
    let public = dir.path().join(format!("{DEFAULT_KEY}_public.pem"));
    let private = dir.path().join(format!("{DEFAULT_KEY}.pem"));
    super::private_file(&public, material.pem.as_bytes(), false)?;
    super::private_file(&private, pem.as_bytes(), false)?;
    let key = SigningKey {
        path: private,
        fingerprint: material.fingerprint,
        pass,
    };
    let staged_config =
        config.stage(&session.user, &session.tenant, &session.region, &key, true)?;

    let body = json!({"key": material.pem}).to_string();
    let path = ["20160918", "users", &session.user, "apiKeys"];
    let upload = || client.request("POST", &path, "upload_api_key", Some(body.as_bytes()));
    match upload() {
        Err(error) if error.is::<KeyLimit>() => {
            if !replace_key(&client, &path, &config)? {
                return Ok(());
            }
            upload()?;
        }
        result => {
            result?;
        }
    }
    let fingerprint = &key.fingerprint;
    println!("Uploaded new API key with fingerprint: {fingerprint}");
    let _ = dir.keep();
    config.publish(staged_config).map_err(|error| {
        format!(
            "{error}. The registered private key is saved at {}",
            key.path.display()
        )
    })?;
    println!("Config written to: {}\n\n    Try out your newly registered credentials with the following example command:\n\n    oci iam region list --config-file {} --profile {}\n", config.path.display(), config.path.display(), config.profile);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacing_a_named_profile_preserves_other_sections_in_order() {
        let source = "# header\n[DEFAULT]\nregion = us-phoenix-1\n[REPLACE]\nuser = old\n[OTHER]\nuser = keep\n";
        let mut retained = String::new();
        retain_other_config(source, "REPLACE", &mut retained);
        assert_eq!(
            retained,
            "# header\n[DEFAULT]\nregion = us-phoenix-1\n[OTHER]\nuser = keep\n"
        );
    }

    #[test]
    fn home_region_endpoint_resolution_validates_service_regions_and_honors_overrides() {
        let subscriptions = json!([
            {"isHomeRegion": false, "regionName": "us-ashburn-1"},
            {"isHomeRegion": true, "regionName": "invalid.region"}
        ]);
        assert_eq!(
            home_identity_base(None, &subscriptions)
                .unwrap_err()
                .to_string(),
            "invalid region"
        );
        assert_eq!(
            home_identity_base(Some("http://127.0.0.1:1234"), &subscriptions)
                .unwrap()
                .as_str(),
            "http://127.0.0.1:1234/"
        );
    }

    #[test]
    fn identity_rejects_an_unsupported_browser_session_key() {
        let session = BootstrapSession {
            region: "us-ashburn-1".into(),
            key: roci_oci_core::session::session_key(1024).unwrap(),
            tenant: "fixture-tenant".into(),
            user: "fixture-user".into(),
            token: Zeroizing::new("fixture-token".into()),
        };
        let error = Identity::for_session(&session, None, ureq::Agent::new(), 1)
            .err()
            .unwrap();
        assert_eq!(error.to_string(), "Could not load browser session key");
    }

    #[test]
    fn browser_signer_rejects_an_unencodable_session_key() {
        let key = super::super::key_persistence::multiprime_key();
        let error = session_signer(&key).err().unwrap();
        assert!(error.downcast_ref::<pkcs8::Error>().is_some(), "{error}");
    }

    #[test]
    fn implicit_identity_endpoint_follows_the_tenancy_region() {
        let url = identity_base(None, "us-ashburn-1").unwrap();
        assert_eq!(
            url.as_str(),
            "https://identity.us-ashburn-1.oci.oraclecloud.com/"
        );
        assert!(identity_base(None, "invalid.region").is_err());
        let url = identity_base(Some("http://127.0.0.1:1234"), "us-ashburn-1").unwrap();
        assert_eq!(url.as_str(), "http://127.0.0.1:1234/");
    }

    #[test]
    fn unsupported_session_key_is_rejected_by_the_signer() {
        let key = roci_oci_core::session::session_key(1024).unwrap();
        assert_eq!(
            session_signer(&key).err().unwrap().to_string(),
            "Could not load browser session key"
        );
    }

    #[test]
    fn decode_rejects_an_oversized_identity_reply() {
        let response = ureq::Response::new(200, "OK", &" ".repeat(10 * 1024 * 1024 + 1)).unwrap();
        let error = decode(response).unwrap_err();
        assert!(error.downcast_ref::<std::io::Error>().is_some(), "{error}");
    }

    #[test]
    fn replacing_default_config_preserves_settings_and_other_profiles() {
        let source = "# header\n[ DEFAULT ]\n User : old-user\nregion = old-region\ncustom_setting = keep\n[WORK]\nuser = work-user\n";
        let mut retained = String::new();
        retain_other_config(source, "DEFAULT", &mut retained);
        assert_eq!(
            retained,
            "# header\n[ DEFAULT ]\ncustom_setting = keep\n[WORK]\nuser = work-user\n"
        );
    }

    #[test]
    fn identity_checks_signing_failure_without_sending_a_request() {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let base = Url::parse(&format!("http://{}", server.server_addr())).unwrap();
        let client = Identity {
            base,
            agent: ureq::AgentBuilder::new().build(),
            key: session_signer(&roci_oci_core::session::session_key(2048).unwrap()).unwrap(),
            key_id: Zeroizing::new("bad\rkey".into()),
            attempts: 1,
        };
        let error = client
            .request("GET", &["keys"], "list_api_keys", None)
            .unwrap_err();
        assert_eq!(error.to_string(), "invalid signing key identifier");
        assert!(server.try_recv().unwrap().is_none());
    }

    #[test]
    fn identity_distinguishes_conflicts_and_retries_only_when_allowed() {
        use std::time::Duration;
        use tiny_http::{Response, Server};

        let server = Server::http("127.0.0.1:0").unwrap();
        let origin = format!("http://{}", server.server_addr());
        let mut client = Identity {
            base: identity_base(Some(&origin), "us-phoenix-1").unwrap(),
            agent: ureq::AgentBuilder::new()
                .timeout_read(Duration::from_secs(4))
                .build(),
            key: session_signer(&roci_oci_core::session::session_key(2048).unwrap()).unwrap(),
            key_id: Zeroizing::new("ST$fixture".into()),
            attempts: 2,
        };
        std::thread::scope(|scope| {
            let requests = scope.spawn(|| {
                for (method, response) in [
                    (
                        "POST",
                        Response::from_data(br#"{"code":"ApiKeyLimitExceeded"}"#.to_vec())
                            .with_status_code(409),
                    ),
                    (
                        "POST",
                        Response::from_data(br#"{"code":"ApiKeyLimitExceeded"}"#.to_vec())
                            .with_status_code(200),
                    ),
                    (
                        "POST",
                        Response::from_data(vec![b' '; 10 * 1024 * 1024 + 1]).with_status_code(409),
                    ),
                    (
                        "POST",
                        Response::from_data(
                            br#"{"code":"OtherConflict","message":"Fixture conflict"}"#.to_vec(),
                        )
                        .with_status_code(409),
                    ),
                    (
                        "GET",
                        Response::from_data(b"not JSON".to_vec()).with_status_code(200),
                    ),
                    (
                        "GET",
                        Response::from_data(br#"{"code":"Unavailable"}"#.to_vec())
                            .with_status_code(503),
                    ),
                    ("GET", Response::from_data(b"[]".to_vec())),
                    (
                        "DELETE",
                        Response::from_data(br#"{"code":"Unavailable"}"#.to_vec())
                            .with_status_code(503),
                    ),
                    ("GET", Response::from_data(b"[]".to_vec())),
                ] {
                    let request = server
                        .recv_timeout(Duration::from_secs(4))
                        .unwrap()
                        .unwrap();
                    assert_eq!(request.method().as_str(), method);
                    request.respond(response).unwrap();
                }
            });
            let upload = || client.request("POST", &["keys"], "upload_api_key", Some(b"{}"));
            let error = upload().unwrap_err();
            assert!(error.is::<KeyLimit>());
            assert_eq!(error.to_string(), "API key limit exceeded");
            assert!(upload().is_ok());
            let error = upload().unwrap_err();
            assert!(error.downcast_ref::<std::io::Error>().is_some());
            let error = upload().unwrap_err();
            assert!(!error.is::<KeyLimit>());
            assert!(error.to_string().contains("Fixture conflict"));
            let response = client
                .request("GET", &["keys"], "list_api_keys", None)
                .unwrap();
            assert!(decode(response).unwrap_err().is::<serde_json::Error>());
            assert!(client
                .request("GET", &["keys"], "list_api_keys", None)
                .is_ok());
            let error = client
                .request("DELETE", &["keys", "fixture"], "delete_api_key", None)
                .unwrap_err();
            assert!(error.to_string().contains("TransientServiceError"));
            client.attempts = 1;
            assert!(client
                .request("GET", &["keys"], "list_api_keys", None)
                .is_ok());
            requests.join().unwrap();
            assert!(server.try_recv().unwrap().is_none());
        });
    }
}
