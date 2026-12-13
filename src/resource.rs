use base64::{engine::general_purpose::STANDARD, Engine};
use rsa::pkcs8::{EncodePrivateKey, EncodePublicKey};
use serde_json::Value;
use url::{Position, Url};

use crate::{instance::Identity, Result};
use std::{env, fs, path::Path};
use zeroize::Zeroizing;

fn source(value: String) -> Result<Zeroizing<String>> {
    if Path::new(&value).is_absolute() {
        return fs::read_to_string(value)
            .map(Zeroizing::new)
            .map_err(Into::into);
    }
    Ok(Zeroizing::new(value))
}

fn required(name: &str, reason: &str) -> Result<Zeroizing<String>> {
    env::var(name).map_err(|_|format!("ValueError: {reason} Resource principals authentication can only be used in certain OCI services. Please check that the OCI service you're running this code from supports Resource principals. See https://docs.oracle.com/en-us/iaas/Content/API/Concepts/sdk_authentication_methods.htm#sdk_authentication_methods_resource_principal for more info.").into()).and_then(source)
}

pub fn acquire(agent: &ureq::Agent, federation: Option<String>) -> Result<Identity> {
    match env::var("OCI_RESOURCE_PRINCIPAL_VERSION") {
        Ok(version) if version == "1.1" => return instance_exchange(agent, federation),
        Ok(version) if version == "2.2" => {}
        Ok(version) => {
            return Err(
                format!("OSError: Unsupported OCI_RESOURCE_PRINCIPAL_VERSION: {version}").into(),
            )
        }
        Err(_) => return Err("OSError: OCI_RESOURCE_PRINCIPAL_VERSION is not defined".into()),
    }
    let token = required(
        "OCI_RESOURCE_PRINCIPAL_RPST",
        "session_token was not provided",
    )?;
    let pem = required(
        "OCI_RESOURCE_PRINCIPAL_PRIVATE_PEM",
        "private_key must be provided",
    )?;
    let pass = env::var("OCI_RESOURCE_PRINCIPAL_PRIVATE_PEM_PASSPHRASE")
        .ok()
        .map(source)
        .transpose()?;
    let key=crate::signer::parse(&pem,pass.as_ref().map(|s|s.as_str())).map_err(|_|"InvalidPrivateKey: The provided key is not a private key, or the provided passphrase is incorrect.")?;
    let key_id = crate::auth::token_id(token.trim())?;
    Ok(Identity {
        key_id,
        key,
        region: env::var("OCI_RESOURCE_PRINCIPAL_REGION").unwrap_or_default(),
    })
}

fn signed_json(
    agent: &ureq::Agent,
    identity: &Identity,
    url: &Url,
    body: Option<&str>,
) -> Result<Value> {
    let date = httpdate::fmt_http_date(std::time::SystemTime::now());
    let method = if body.is_some() { "POST" } else { "GET" };
    let (auth, digest) = crate::signer::sign_request(
        &identity.key,
        &identity.key_id,
        crate::signer::Request {
            date: &date,
            method,
            target: &url[Position::BeforePath..],
            host: Some(&url[Position::BeforeHost..Position::AfterPort]),
            content_type: "application/json",
            body,
        },
    )?;
    let request = agent
        .request(method, url.as_str())
        .set("date", &date)
        .set("authorization", &auth);
    let response = match body {
        Some(json) => request
            .set("content-type", "application/json")
            .set("x-content-sha256", &digest.unwrap())
            .send_bytes(json.as_bytes()),
        None => request.call(),
    }?;
    use std::io::Read;
    serde_json::from_reader(response.into_reader().take(1_048_576)).map_err(Into::into)
}

fn exchange(
    agent: &ureq::Agent,
    identity: &Identity,
    rpt: &Url,
    rpst: &Url,
    public: &str,
) -> Result<String> {
    let tokens = signed_json(agent, identity, rpt, None)?;
    let payload = serde_json::json!({
        "resourcePrincipalToken": tokens["resourcePrincipalToken"].as_str().ok_or("missing resource principal token")?,
        "servicePrincipalSessionToken": tokens["servicePrincipalSessionToken"].as_str().ok_or("missing service principal session token")?,
        "sessionPublicKey": public,
    }).to_string();
    let result = signed_json(agent, identity, rpst, Some(&payload))?;
    crate::auth::token_id(
        result["token"]
            .as_str()
            .ok_or("missing resource principal session token")?,
    )
}

fn session_url(region: &str, configured: Option<String>) -> Result<Url> {
    let origin = match configured {
        Some(value) => value,
        None => crate::endpoint::origin("auth.{region}.{domain}", region)?,
    };
    crate::endpoint::endpoint(&origin, "/v1/resourcePrincipalSessionToken")
}

fn instance_exchange(agent: &ureq::Agent, federation: Option<String>) -> Result<Identity> {
    let id = match env::var("OCI_RESOURCE_PRINCIPAL_RPT_ID") {
        Ok(id) => id,
        Err(_) => crate::instance::instance_id(agent)?,
    };
    let path = env::var("OCI_RESOURCE_PRINCIPAL_RPT_PATH")
        .unwrap_or_else(|_| "/20180711/resourcePrincipalToken/{id}".into())
        .replace("{id}", id.trim());
    let endpoint = env::var("OCI_RESOURCE_PRINCIPAL_RPT_ENDPOINT")
        .map_err(|_| "ValueError: resource_principal_token_endpoint must be provided")?;
    let rpt = crate::endpoint::endpoint(&endpoint, &path)?;
    let instance = crate::instance::acquire(agent, federation)?;
    let rpst = session_url(
        &instance.region,
        env::var("OCI_RESOURCE_PRINCIPAL_RPST_ENDPOINT").ok(),
    )?;
    crate::instance::session_key(2048).and_then(|session| {
        let public = session
            .to_public_key()
            .to_public_key_der()
            .expect("generated RSA public key");
        let key_id = exchange(
            agent,
            &instance,
            &rpt,
            &rpst,
            &STANDARD.encode(public.as_bytes()),
        )?;
        let der = session.to_pkcs8_der().expect("generated RSA session key");
        let key = ring::signature::RsaKeyPair::from_pkcs8(der.as_bytes())
            .expect("generated 2048-bit key");
        Ok(Identity {
            key_id,
            key,
            region: instance.region,
        })
    })
}

#[test]
fn default_session_endpoint() {
    assert!(session_url("bad region", None).is_err());
    assert!(session_url("iad", Some("invalid".into())).is_err());
    assert_eq!(
        session_url("iad", None).unwrap().as_str(),
        "https://auth.us-ashburn-1.oraclecloud.com/v1/resourcePrincipalSessionToken"
    );
}

#[test]
fn incomplete_exchange_never_yields_credentials() {
    use tiny_http::{Response, Server};
    let der = crate::instance::session_key(2048)
        .unwrap()
        .to_pkcs8_der()
        .unwrap();
    let mut identity = Identity {
        key_id: "invalid\"".into(),
        region: "iad".into(),
        key: ring::signature::RsaKeyPair::from_pkcs8(der.as_bytes()).unwrap(),
    };
    let agent = ureq::agent();
    let server = Server::http("127.0.0.1:0").unwrap();
    let url = Url::parse(&format!("http://{}", server.server_addr())).unwrap();
    assert!(signed_json(&agent, &identity, &url, None).is_err());
    identity.key_id = "valid".into();
    let tokens = r#"{"resourcePrincipalToken":"r","servicePrincipalSessionToken":"s"}"#;
    for (first, second, reason) in [
        ("unavailable", None, "503"),
        ("{}", None, "missing resource principal token"),
        (
            r#"{"resourcePrincipalToken":"r"}"#,
            None,
            "missing service principal session token",
        ),
        (tokens, Some("bad JSON"), "expected value"),
        (
            tokens,
            Some("{}"),
            "missing resource principal session token",
        ),
    ] {
        std::thread::scope(|scope| {
            let run = scope.spawn(|| {
                exchange(&agent, &identity, &url, &url, "test")
                    .unwrap_err()
                    .to_string()
            });
            for body in std::iter::once(first).chain(second) {
                let request = server
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .unwrap()
                    .unwrap();
                let status = if body == "unavailable" { 503 } else { 200 };
                request
                    .respond(Response::from_string(body).with_status_code(status))
                    .unwrap();
            }
            let err = run.join().unwrap();
            assert!(err.contains(reason), "{err}");
        });
    }
}
