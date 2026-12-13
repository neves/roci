//! Exchange a Kubernetes service account token for a pod-bound OCI session.
use crate::{instance::Identity, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use rsa::pkcs8::{EncodePrivateKey, EncodePublicKey};
use rustls_pki_types::{pem::PemObject, CertificateDer};
use std::{env, io::Read, sync::Arc, time::Duration};
use ureq::rustls::{ClientConfig, RootCertStore};
use zeroize::Zeroizing;

fn service_token() -> Result<Zeroizing<String>> {
    let (token, expired) = match env::var("OCI_KUBERNETES_SERVICE_ACCOUNT_TOKEN_STRING") {
        Ok(token) => (
            token,
            "The supplied service account token has expired.".to_owned(),
        ),
        Err(_) => {
            let path = env::var("OCI_KUBERNETES_SERVICE_ACCOUNT_TOKEN_PATH").ok();
            let path = path
                .as_deref()
                .unwrap_or("/var/run/secrets/kubernetes.io/serviceaccount/token");
            let value = crate::config::expand(path)
                .and_then(|file| std::fs::read_to_string(file).map_err(Into::into))?;
            (
                value,
                format!("Service account token at {path} has expired"),
            )
        }
    };
    let token = Zeroizing::new(token);
    let claims = crate::auth::claims(token.trim())?;
    let exp = claims["exp"]
        .as_i64()
        .ok_or("RuntimeError: Service account token does not have an 'exp' field.")?;
    let now: chrono::DateTime<chrono::Utc> = std::time::SystemTime::now().into();
    if now.timestamp() >= exp {
        return Err(format!("RuntimeError: {expired}").into());
    }
    Ok(token)
}

fn cluster_agent() -> Result<ureq::Agent> {
    let path = env::var("OCI_KUBERNETES_SERVICE_ACCOUNT_CERT_PATH").ok();
    let path = path
        .as_deref()
        .unwrap_or("/var/run/secrets/kubernetes.io/serviceaccount/ca.crt");
    let mut roots = RootCertStore::empty();
    let certificates =
        CertificateDer::pem_file_iter(path)?.collect::<std::result::Result<Vec<_>, _>>()?;
    if roots.add_parsable_certificates(certificates).0 == 0 {
        return Err("invalid Kubernetes CA certificate".into());
    }
    #[expect(
        deprecated,
        reason = "Use the same ring provider as the locked ureq 2.12 transport"
    )]
    let tls = ClientConfig::builder_with_provider(Arc::new(
        ureq::rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .expect("ring supports default TLS versions")
    .with_root_certificates(roots)
    .with_no_client_auth();
    Ok(ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(Duration::from_secs(30))
        .tls_config(Arc::new(tls))
        .build())
}

fn decode(response: ureq::Response) -> Result<String> {
    let mut body = Vec::new();
    response
        .into_reader()
        .take(1_048_576)
        .read_to_end(&mut body)
        .map_err(Box::<dyn std::error::Error>::from)
        .and_then(|_| {
            let data = STANDARD.decode(body)?;
            let json: serde_json::Value = serde_json::from_slice(&data)?;
            let token = json["token"]
                .as_str()
                .ok_or("Could not find token in the decoded response from auth service")?;
            crate::auth::token_id(
                token
                    .strip_prefix("ST$")
                    .ok_or("invalid workload identity token")?,
            )
        })
}

pub fn acquire() -> Result<Identity> {
    let host = env::var("KUBERNETES_SERVICE_HOST")
        .map_err(|_| "ValueError: Kubernetes service host was not provided.")?;
    if host.is_empty()
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
    {
        return Err("invalid Kubernetes service host".into());
    }
    let endpoint = format!("https://{host}:12250/resourcePrincipalSessionTokens");
    let agent = cluster_agent()?;
    let token = service_token()?;
    crate::instance::session_key(2048).and_then(|session| {
        let public = session
            .to_public_key()
            .to_public_key_der()
            .expect("generated RSA public key");
        let body = serde_json::json!({"podKey":STANDARD.encode(public.as_bytes())}).to_string();
        let response = agent
            .post(&endpoint)
            .set("authorization", &format!("Bearer {}", token.trim()))
            .set("content-type", "application/json")
            .set("opc-request-id", &uuid::Uuid::new_v4().to_string())
            .send_bytes(body.as_bytes())?;
        let key_id = decode(response)?;
        let der = session.to_pkcs8_der().expect("generated RSA session key");
        let key = ring::signature::RsaKeyPair::from_pkcs8(der.as_bytes())
            .expect("generated RSA session key");
        Ok(Identity {
            key_id,
            key,
            region: env::var("OCI_RESOURCE_PRINCIPAL_REGION").unwrap_or_default(),
        })
    })
}
