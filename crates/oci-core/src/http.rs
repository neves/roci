//! Reusable HTTP client construction: TLS trust from selected
//! certificates. Environment lookup, path expansion and missing-file
//! diagnostics stay with the caller.

use crate::Result;
use rustls_pki_types::{pem::PemObject, CertificateDer};
use std::{path::Path, sync::Arc, time::Duration};
use ureq::rustls::{ClientConfig, RootCertStore};

/// Build a TLS client configuration trusting only the certificates in
/// the PEM bundle at `path`. PEM iteration errors propagate, and a
/// bundle with no usable roots is rejected.
pub fn tls_config(path: &Path) -> Result<Arc<ClientConfig>> {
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

/// HTTP client defaults: no automatic redirects, separate connect and
/// read timeouts, and the chosen TLS configuration when present. The
/// builder is returned so callers can still customize it (for example
/// proxy attachment) before building.
pub fn builder(
    timeouts: (Duration, Duration),
    tls: Option<Arc<ClientConfig>>,
) -> ureq::AgentBuilder {
    let builder = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout_connect(timeouts.0)
        .timeout_read(timeouts.1);
    match tls {
        Some(config) => builder.tls_config(config),
        None => builder,
    }
}

/// Parse a proxy address with ureq semantics. Failure is sanitized to
/// "Invalid proxy URL" so credentials in the address never leak.
/// Parsing is separate from attachment so callers keep their existing
/// validation order (proxy before bundle resolution in the helper).
pub fn proxy(address: &str) -> Result<ureq::Proxy> {
    ureq::Proxy::new(address).map_err(|_| "Invalid proxy URL".into())
}

/// Attach a parsed proxy to a configured builder and build the agent.
/// No ambient proxy discovery is added.
pub fn proxied(builder: ureq::AgentBuilder, proxy: ureq::Proxy) -> ureq::Agent {
    builder.proxy(proxy).build()
}

#[cfg(test)]
mod tests {
    use super::tls_config;
    use std::path::PathBuf;
    use std::time::Duration;

    fn failure(path: &std::path::Path) -> Box<dyn std::error::Error> {
        tls_config(path).err().unwrap()
    }

    fn bundle(name: &str, contents: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("roci-core-tls-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, contents).unwrap();
        path
    }

    #[test]
    fn usable_root_builds_a_configuration() {
        let cert = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
        let path = bundle("trusted.pem", &cert.cert.pem());
        assert!(tls_config(&path).is_ok());
    }

    #[test]
    fn empty_bundle_has_no_usable_roots() {
        let path = bundle("empty.pem", "");
        let error = failure(&path);
        assert_eq!(error.to_string(), "invalid CA certificate bundle");
    }

    #[test]
    fn invalid_pem_is_a_parse_error_not_zero_roots() {
        let path = bundle(
            "invalid.pem",
            "-----BEGIN CERTIFICATE-----\nnot base64!!\n-----END CERTIFICATE-----\n",
        );
        let error = failure(&path);
        assert_ne!(error.to_string(), "invalid CA certificate bundle");
    }

    #[test]
    fn missing_file_is_an_io_error() {
        let path = bundle("present.pem", "").with_file_name("absent.pem");
        let error = failure(&path);
        // The PEM iterator wraps the underlying I/O error.
        assert!(error.to_string().contains("No such file"), "{error}");
        assert_ne!(error.to_string(), "invalid CA certificate bundle");
    }

    #[test]
    fn redirects_are_not_followed() {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let address = server.server_addr().to_string();
        let (sender, receiver) = std::sync::mpsc::channel();
        let handle = std::thread::spawn(move || {
            // Serve the redirect, then report whether anything else
            // (the redirect target) was ever requested.
            while let Ok(Some(request)) = server.recv_timeout(Duration::from_millis(500)) {
                let _ = sender.send(request.url().to_owned());
                let response = tiny_http::Response::empty(302).with_header(
                    tiny_http::Header::from_bytes(&b"Location"[..], &b"/target"[..]).unwrap(),
                );
                let _ = request.respond(response);
            }
        });
        let agent = super::builder((Duration::from_secs(2), Duration::from_secs(2)), None).build();
        let response = agent
            .get(&format!("http://{address}/redirect"))
            .call()
            .unwrap();
        assert_eq!(response.status(), 302);
        handle.join().unwrap();
        let requested: Vec<String> = receiver.try_iter().collect();
        assert_eq!(requested, ["/redirect"]);
    }

    #[test]
    fn proxy_parse_failure_is_sanitized() {
        let error = super::proxy("invalid://user:secret@localhost:1")
            .err()
            .unwrap();
        assert_eq!(error.to_string(), "Invalid proxy URL");
    }

    #[test]
    fn valid_proxy_parses_and_attaches() {
        let proxy = super::proxy("http://user:secret@127.0.0.1:1").unwrap();
        let _agent = super::proxied(
            super::builder((Duration::from_secs(1), Duration::from_secs(1)), None),
            proxy,
        );
    }
}
