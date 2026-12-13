use crate::{signer, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use ring::signature::RsaKeyPair;
use roci::federation::{certificate, identity};
use rsa::pkcs8::{EncodePrivateKey, EncodePublicKey};
use std::io::Read;
use std::time::SystemTime;
use url::{Position, Url};

pub struct Identity {
    pub region: String,
    pub key_id: String,
    pub key: RsaKeyPair,
}

fn metadata(agent: &ureq::Agent, base: &str, path: &str) -> Result<String> {
    agent
        .get(&format!("{base}/{path}"))
        .set("Authorization", "Bearer Oracle")
        .call()
        .map_err(Into::into)
        .and_then(|response| response.into_string().map_err(Into::into))
}

fn destination(region: &str, explicit: Option<String>) -> Result<Url> {
    let url = match explicit {
        Some(endpoint) => Url::parse(&endpoint)?,
        None => Url::parse(&format!(
            "{}/v1/x509",
            crate::endpoint::origin("auth.{region}.{domain}", region)?
        ))
        .expect("validated region"),
    };
    crate::endpoint::endpoint(&url[..Position::BeforePath], "/").map(|_| url)
}

pub fn acquire(
    agent: &ureq::Agent,
    endpoint: Option<String>,
    purpose: Option<&str>,
) -> Result<Identity> {
    let base = metadata_base(std::env::var("OCI_METADATA_BASE_URL").ok());
    let base = base.trim_end_matches('/');
    let region = metadata(agent, base, "instance/region")?.trim().to_owned();
    let url = destination(&region, endpoint)?;
    let cert = certificate(&metadata(agent, base, "identity/cert.pem")?)?;
    let id = identity(&cert)?;
    let pem = zeroize::Zeroizing::new(metadata(agent, base, "identity/key.pem")?);
    let key = signer::parse(&pem, None)?;
    let chain = certificate(&metadata(agent, base, "identity/intermediate.pem")?)?;
    session_key(2048).and_then(|session| {
    let public = session
        .to_public_key()
        .to_public_key_der()
        .expect("generated RSA public key");
    let mut payload=serde_json::json!({"certificate":cert,"publicKey":STANDARD.encode(public.as_bytes()),"intermediateCertificates":[chain]});
    if let Some(value) = purpose { payload["purpose"]=value.to_uppercase().into(); }
    let body=payload.to_string();
    let date = httpdate::fmt_http_date(SystemTime::now());
    let (auth, hash) = signer::sign_request(
        &key,
        &id,
        signer::Request {
            date: &date,
            method: "POST",
            target: &url[Position::BeforePath..],
            host: None,delegated:None,
            content_type:"application/json", body: Some(body.as_bytes()),
        },
    )?;
    let response = agent
        .post(url.as_str())
        .set("date", &date)
        .set("authorization", &auth)
        .set("content-type", "application/json")
        .set("x-content-sha256", &hash.unwrap())
        .send_bytes(body.as_bytes())?;
    let data: serde_json::Value = serde_json::from_reader(response.into_reader().take(1_048_576))?;
    let token = data["token"].as_str().ok_or("missing federation token")?;
    let key_id = crate::auth::token_id(token)?;
    let der = session.to_pkcs8_der().expect("generated RSA session key");
    let key = RsaKeyPair::from_pkcs8(der.as_bytes()).expect("generated 2048-bit key");
    Ok(Identity {
        region,
        key_id,
        key,
    })
    })
}

fn metadata_base(configured: Option<String>) -> String {
    configured.unwrap_or_else(|| "http://169.254.169.254/opc/v2".into())
}

pub fn instance_id(agent: &ureq::Agent) -> Result<String> {
    let base = metadata_base(std::env::var("OCI_METADATA_BASE_URL").ok());
    metadata(agent, base.trim_end_matches('/'), "instance/id")
}

pub fn session_key(bits: usize) -> Result<rsa::RsaPrivateKey> {
    roci::session::session_key(bits).map_err(Into::into)
}

#[test]
fn default_metadata_location_and_invalid_key_size() {
    assert_eq!(metadata_base(None), "http://169.254.169.254/opc/v2");
    assert!(session_key(4).is_err());
}
