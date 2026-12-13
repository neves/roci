use crate::Result;
use rustls_pki_types::{pem::PemObject, CertificateDer};
use std::{path::Path, sync::Arc, time::Duration};
use ureq::rustls::{ClientConfig, RootCertStore};

pub fn tls(path: &Path) -> Result<Arc<ClientConfig>> {
    let mut roots = RootCertStore::empty();
    let certificates =
        CertificateDer::pem_file_iter(path)?.collect::<std::result::Result<Vec<_>, _>>()?;
    if roots.add_parsable_certificates(certificates).0 == 0 {
        return Err("invalid CA certificate bundle".into());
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
    Ok(Arc::new(tls))
}

pub fn builder(
    timeouts: (Duration, Duration),
    explicit: Option<String>,
) -> Result<ureq::AgentBuilder> {
    let builder = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout_connect(timeouts.0)
        .timeout_read(timeouts.1);
    let bundle = explicit.filter(|s| !s.is_empty()).or_else(|| {
        [
            "OCI_CLI_CERT_BUNDLE",
            "REQUESTS_CA_BUNDLE",
            "CURL_CA_BUNDLE",
        ]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|s| !s.is_empty())
    });
    let Some(path) = bundle else {
        return Ok(builder);
    };
    crate::config::expand(&path).and_then(|path| {
        if !path.is_file() {
            return Err(format!(
                "BadParameter: Cannot find cert_bundle file: {}",
                path.display()
            )
            .into());
        }
        tls(&path).map(|config| builder.tls_config(config))
    })
}

pub fn proxied(
    timeouts: (Duration, Duration),
    bundle: Option<String>,
    address: &str,
) -> Result<ureq::Agent> {
    let proxy = ureq::Proxy::new(address).map_err(|_| "Invalid proxy URL")?;
    builder(timeouts, bundle).map(|service| service.proxy(proxy).build())
}
