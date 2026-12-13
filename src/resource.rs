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
        Ok(version) if version == "3.0" => return nested(agent, federation),
        Ok(version) if version == "1.1" => return instance_exchange(agent, federation, ""),
        Ok(version) if matches!(version.as_str(), "2.1" | "2.1.1" | "2.1.2") => {
            return key_exchange(agent, &version, "")
        }
        Ok(version) if version == "2.2" => {}
        Ok(version) => {
            return Err(
                format!("OSError: Unsupported OCI_RESOURCE_PRINCIPAL_VERSION: {version}").into(),
            )
        }
        Err(_) => return Err("OSError: OCI_RESOURCE_PRINCIPAL_VERSION is not defined".into()),
    }
    ephemeral("")
}

fn ephemeral(suffix: &str) -> Result<Identity> {
    let token = required(
        &format!("OCI_RESOURCE_PRINCIPAL_RPST{suffix}"),
        "session_token was not provided",
    )?;
    let pem = required(
        &format!("OCI_RESOURCE_PRINCIPAL_PRIVATE_PEM{suffix}"),
        "private_key must be provided",
    )?;
    let key = private_key(&pem, suffix)?;
    let key_id = crate::auth::token_id(token.trim())?;
    Ok(Identity {
        key_id,
        key,
        region: env::var(format!("OCI_RESOURCE_PRINCIPAL_REGION{suffix}")).unwrap_or_default(),
    })
}

fn signed_json(
    agent: &ureq::Agent,
    identity: &Identity,
    url: &Url,
    body: Option<&str>,
    context: Option<&str>,
) -> Result<(Value, Option<String>)> {
    let date = httpdate::fmt_http_date(std::time::SystemTime::now());
    let method = if body.is_some() { "POST" } else { "GET" };
    let (auth, digest) = crate::signer::sign_request(
        &identity.key,
        &identity.key_id,
        crate::signer::Request {
            date: &date,
            method,
            target: &url[Position::BeforePath..],
            delegated: None,
            host: Some(&url[Position::BeforeHost..Position::AfterPort]),
            content_type: "application/json",
            body: body.map(str::as_bytes),
        },
    )?;
    let request = agent
        .request(method, url.as_str())
        .set("date", &date)
        .set("authorization", &auth);
    let request = match context {
        Some(value) => request.set("security-context", value),
        None => request,
    };
    let response = match body {
        Some(json) => request
            .set("content-type", "application/json")
            .set("x-content-sha256", &digest.unwrap())
            .send_bytes(json.as_bytes()),
        None => request.call(),
    }?;
    use std::io::Read;
    let next = response.header("opc-parent-rpt-url").map(str::to_owned);
    serde_json::from_reader(response.into_reader().take(1_048_576))
        .map(|data| (data, next))
        .map_err(Into::into)
}

fn exchange(
    agent: &ureq::Agent,
    identity: &Identity,
    rpt: &Url,
    rpst: &Url,
    public: &str,
    context: Option<&str>,
) -> Result<(String, Option<String>)> {
    let (tokens, next) = signed_json(agent, identity, rpt, None, context)?;
    let payload = serde_json::json!({
        "resourcePrincipalToken": tokens["resourcePrincipalToken"].as_str().ok_or("missing resource principal token")?,
        "servicePrincipalSessionToken": tokens["servicePrincipalSessionToken"].as_str().ok_or("missing service principal session token")?,
        "sessionPublicKey": public,
    }).to_string();
    let (result, _) = signed_json(agent, identity, rpst, Some(&payload), None)?;
    crate::auth::token_id(
        result["token"]
            .as_str()
            .ok_or("missing resource principal session token")?,
    )
    .map(|id| (id, next))
}

fn session_url(region: &str, configured: Option<String>) -> Result<Url> {
    let origin = match configured {
        Some(value) => value,
        None => crate::endpoint::origin("auth.{region}.{domain}", region)?,
    };
    crate::endpoint::endpoint(&origin, "/v1/resourcePrincipalSessionToken")
}

fn instance_exchange(
    agent: &ureq::Agent,
    federation: Option<String>,
    suffix: &str,
) -> Result<Identity> {
    let id = match env::var(format!("OCI_RESOURCE_PRINCIPAL_RPT_ID{suffix}")) {
        Ok(id) => id,
        Err(_) => crate::instance::instance_id(agent)?,
    };
    let path = env::var(format!("OCI_RESOURCE_PRINCIPAL_RPT_PATH{suffix}"))
        .unwrap_or_else(|_| "/20180711/resourcePrincipalToken/{id}".into())
        .replace("{id}", id.trim());
    let endpoint = env::var(format!("OCI_RESOURCE_PRINCIPAL_RPT_ENDPOINT{suffix}"))
        .map_err(|_| "ValueError: resource_principal_token_endpoint must be provided")?;
    let rpt = crate::endpoint::endpoint(&endpoint, &path)?;
    let instance = crate::instance::acquire(agent, federation, None)?;
    let rpst = session_url(
        &instance.region,
        env::var(format!("OCI_RESOURCE_PRINCIPAL_RPST_ENDPOINT{suffix}")).ok(),
    )?;
    crate::instance::session_key(2048).and_then(|session| {
        let public = session
            .to_public_key()
            .to_public_key_der()
            .expect("generated RSA public key");
        let (key_id, _) = exchange(
            agent,
            &instance,
            &rpt,
            &rpst,
            &STANDARD.encode(public.as_bytes()),
            None,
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

fn private_key(pem: &str, suffix: &str) -> Result<ring::signature::RsaKeyPair> {
    let pass = env::var(format!(
        "OCI_RESOURCE_PRINCIPAL_PRIVATE_PEM_PASSPHRASE{suffix}"
    ))
    .ok()
    .map(source)
    .transpose()?;
    crate::signer::parse(pem,pass.as_ref().map(|s|s.as_str())).map_err(|_|"InvalidPrivateKey: The provided key is not a private key, or the provided passphrase is incorrect.".into())
}

fn key_exchange(agent: &ureq::Agent, version: &str, suffix: &str) -> Result<Identity> {
    let endpoint = env::var(format!("OCI_RESOURCE_PRINCIPAL_RPT_ENDPOINT{suffix}"))
        .map_err(|_| "ValueError: resource_principal_token_endpoint must be provided")?;
    let session_endpoint = env::var(format!("OCI_RESOURCE_PRINCIPAL_RPST_ENDPOINT{suffix}"))
        .map_err(|_| "ValueError: resource_principal_session_token_endpoint must be provided")?;
    let id = env::var(format!("OCI_RESOURCE_PRINCIPAL_RESOURCE_ID{suffix}"))
        .map_err(|_| "ValueError: resource_id should be provided")?;
    let pem = source(
        env::var(format!("OCI_RESOURCE_PRINCIPAL_PRIVATE_PEM{suffix}"))
            .map_err(|_| "ValueError: private_key should be provided")?,
    )?;
    if version == "3.0" {
        return private_key(&pem,suffix).and_then(|_|Err("InvalidResourcePrincipalArguments: Resource Id or Tenancy Id or OCI_RESOURCE_PRINCIPAL_VERSION is missing".into()));
    }
    let key_id = if version == "2.1" {
        format!("resource/v2.1/{id}")
    } else {
        let tenant = env::var("OCI_RESOURCE_PRINCIPAL_TENANCY_ID")
            .map_err(|_| "ValueError: tenancy_id should be provided")?;
        format!("resource/v{version}/{tenant}/{id}")
    };
    let (path, context) = if version == "2.1.2" {
        let template = env::var("OCI_RESOURCE_PRINCIPAL_RPT_PATH").unwrap_or_default();
        let path = if template.is_empty() {
            format!("/20180711/resourcePrincipalTokenV212/{id}")
        } else if template.ends_with("{}") {
            template.replace("{}", &id)
        } else {
            format!("{}/{id}", template.trim_end_matches('/'))
        };
        (
            path,
            env::var("OCI_RESOURCE_PRINCIPAL_SECURITY_CONTEXT").ok(),
        )
    } else {
        (format!("/20180711/resourcePrincipalTokenV2/{id}"), None)
    };
    let key = private_key(&pem, "")?;
    let mut identity = Identity {
        key_id,
        key,
        region: env::var("OCI_RESOURCE_PRINCIPAL_REGION").unwrap_or_default(),
    };
    let rpt = crate::endpoint::endpoint(&endpoint, &path)?;
    let rpst = session_url(&identity.region, Some(session_endpoint))?;
    (identity.key_id, _) = exchange(
        agent,
        &identity,
        &rpt,
        &rpst,
        &public_key(&identity.key),
        context.as_deref(),
    )?;
    Ok(identity)
}

fn public_key(key: &ring::signature::RsaKeyPair) -> String {
    use ring::signature::KeyPair;
    use rsa::pkcs1::DecodeRsaPublicKey;
    let public = rsa::RsaPublicKey::from_pkcs1_der(key.public_key().as_ref())
        .expect("RSA public key")
        .to_public_key_der()
        .expect("RSA public key info");
    STANDARD.encode(public.as_bytes())
}
fn parent(
    agent: &ureq::Agent,
    identity: &mut Identity,
    rpt: &str,
    rpst: &Url,
) -> Result<Option<String>> {
    let url = Url::parse(rpt)?;
    crate::endpoint::endpoint(&url[..Position::BeforePath], "/")?;
    let (token, next) = exchange(
        agent,
        identity,
        &url,
        rpst,
        &public_key(&identity.key),
        None,
    )?;
    identity.key_id = token;
    Ok(next)
}

fn nested(agent: &ureq::Agent, federation: Option<String>) -> Result<Identity> {
    let mut identity = leaf(agent, federation.clone())?;
    let origin = env::var("OCI_RESOURCE_PRINCIPAL_RPST_ENDPOINT_FOR_PARENT_RESOURCE")
        .map_err(|_| "ValueError: resource_principal_session_token_endpoint must be provided")?;
    let rpst = session_url(&identity.region, Some(origin))?;
    let rpt = env::var("OCI_RESOURCE_PRINCIPAL_RPT_URL_FOR_PARENT_RESOURCE")
        .map_err(|_| "ValueError: resource_principal_rpt_url should be present!")?;
    if let Some(next) = parent(agent, &mut identity, &rpt, &rpst)? {
        if next == rpt {
            return Err("AttributeError: The nested resource principals went over the max allowed recursion 10, or detected a cycle!".into());
        }
        // The pinned SDK refreshes the first parent when it constructs the second.
        identity = leaf(agent, federation)?;
        parent(agent, &mut identity, &rpt, &rpst)?;
        parent(agent, &mut identity, &next, &rpst)?;
    }
    Ok(identity)
}

fn leaf(agent: &ureq::Agent, federation: Option<String>) -> Result<Identity> {
    let version = env::var("OCI_RESOURCE_PRINCIPAL_VERSION_FOR_LEAF_RESOURCE")
        .unwrap_or_else(|_| "None".into());
    match version.as_str() {
        "2.2" => ephemeral("_FOR_LEAF_RESOURCE"),
        "1.1" => instance_exchange(agent, federation, "_FOR_LEAF_RESOURCE"),
        // SDK 2.194.0 passes the outer version to the leaf key-pair signer.
        "2.1" | "2.1.1" | "2.1.2" => key_exchange(agent, "3.0", "_FOR_LEAF_RESOURCE"),
        _ => Err(format!(
            "OSError: Unsupported OCI_RESOURCE_PRINCIPAL_VERSION_FOR_LEAF_RESOURCE: {version}"
        )
        .into()),
    }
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
    assert!(signed_json(&agent, &identity, &url, None, None).is_err());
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
                exchange(&agent, &identity, &url, &url, "test", Some("scope"))
                    .unwrap_err()
                    .to_string()
            });
            for body in std::iter::once(first).chain(second) {
                let request = server
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .unwrap()
                    .unwrap();
                let context = request
                    .headers()
                    .iter()
                    .find(|h| h.field.equiv("security-context"));
                assert_eq!(context.is_some(), request.method().as_str() == "GET");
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
