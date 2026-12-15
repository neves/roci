use crate::Result;
use std::time::Duration;

/// TLS trust construction lives in core; OKE calls this with its own
/// selected path and gets no environment fallback.
pub use roci_oci_core::http::tls_config as tls;

/// Choose the CA bundle: a nonempty explicit value wins, then the first
/// nonempty of OCI_CLI_CERT_BUNDLE, REQUESTS_CA_BUNDLE and CURL_CA_BUNDLE.
/// Lookup failures are ignored, whitespace counts as a value, and lookup
/// stops at the first match.
fn select_bundle(
    explicit: Option<String>,
    mut lookup: impl FnMut(&str) -> Option<String>,
) -> Option<String> {
    explicit.filter(|s| !s.is_empty()).or_else(|| {
        [
            "OCI_CLI_CERT_BUNDLE",
            "REQUESTS_CA_BUNDLE",
            "CURL_CA_BUNDLE",
        ]
        .into_iter()
        .filter_map(&mut lookup)
        .find(|s| !s.is_empty())
    })
}

pub fn builder(
    timeouts: (Duration, Duration),
    explicit: Option<String>,
) -> Result<ureq::AgentBuilder> {
    builder_with(timeouts, explicit, |name| std::env::var(name).ok())
}

fn builder_with(
    timeouts: (Duration, Duration),
    explicit: Option<String>,
    lookup: impl FnMut(&str) -> Option<String>,
) -> Result<ureq::AgentBuilder> {
    let bundle = select_bundle(explicit, lookup);
    let Some(path) = bundle else {
        return Ok(roci_oci_core::http::builder(timeouts, None));
    };
    crate::config::expand(&path).and_then(|path| {
        if !path.is_file() {
            return Err(format!(
                "BadParameter: Cannot find cert_bundle file: {}",
                path.display()
            )
            .into());
        }
        tls(&path).map(|config| roci_oci_core::http::builder(timeouts, Some(config)))
    })
}

pub fn proxied(
    timeouts: (Duration, Duration),
    bundle: Option<String>,
    address: &str,
) -> Result<ureq::Agent> {
    // Parse before resolving the bundle, preserving the order pinned
    // in ticket 25; configuration lookup stays in the CLI.
    let proxy = roci_oci_core::http::proxy(address)?;
    builder(timeouts, bundle).map(|service| roci_oci_core::http::proxied(service, proxy))
}

#[cfg(test)]
mod tests {
    use super::{builder_with, proxied, select_bundle};
    use std::{cell::RefCell, time::Duration};

    fn recording<'a>(
        values: &'a [(&'a str, Option<&'a str>)],
        seen: &'a RefCell<Vec<String>>,
    ) -> impl FnMut(&str) -> Option<String> + 'a {
        move |name| {
            seen.borrow_mut().push(name.to_owned());
            values
                .iter()
                .find(|(key, _)| *key == name)
                .and_then(|(_, value)| value.map(str::to_owned))
        }
    }

    #[test]
    fn explicit_bundle_wins_without_environment_lookup() {
        let seen = RefCell::new(Vec::new());
        let chosen = select_bundle(
            Some("flag".into()),
            recording(&[("OCI_CLI_CERT_BUNDLE", Some("oci"))], &seen),
        );
        assert_eq!(chosen.as_deref(), Some("flag"));
        assert!(seen.borrow().is_empty());
    }

    #[test]
    fn environment_priority_and_lazy_lookup() {
        for (values, expected, lookups) in [
            (
                vec![
                    ("OCI_CLI_CERT_BUNDLE", Some("oci")),
                    ("REQUESTS_CA_BUNDLE", Some("requests")),
                    ("CURL_CA_BUNDLE", Some("curl")),
                ],
                Some("oci"),
                1,
            ),
            (
                vec![
                    ("OCI_CLI_CERT_BUNDLE", None),
                    ("REQUESTS_CA_BUNDLE", Some("requests")),
                    ("CURL_CA_BUNDLE", Some("curl")),
                ],
                Some("requests"),
                2,
            ),
            (
                vec![
                    ("OCI_CLI_CERT_BUNDLE", Some("")),
                    ("REQUESTS_CA_BUNDLE", None),
                    ("CURL_CA_BUNDLE", Some("curl")),
                ],
                Some("curl"),
                3,
            ),
            (
                vec![
                    ("OCI_CLI_CERT_BUNDLE", Some("")),
                    ("REQUESTS_CA_BUNDLE", None),
                    ("CURL_CA_BUNDLE", Some("")),
                ],
                None,
                3,
            ),
        ] {
            let seen = RefCell::new(Vec::new());
            // An empty explicit value falls through to the environment.
            let chosen = select_bundle(Some(String::new()), recording(&values, &seen));
            assert_eq!(chosen.as_deref(), expected);
            assert_eq!(seen.borrow().len(), lookups, "no lookup after a match");
        }
    }

    #[test]
    fn whitespace_is_a_value_not_empty() {
        let seen = RefCell::new(Vec::new());
        let chosen = select_bundle(
            None,
            recording(
                &[
                    ("OCI_CLI_CERT_BUNDLE", Some(" ")),
                    ("REQUESTS_CA_BUNDLE", Some("requests")),
                ],
                &seen,
            ),
        );
        assert_eq!(chosen.as_deref(), Some(" "));
        assert_eq!(seen.borrow().len(), 1);
    }

    #[test]
    fn missing_preferred_file_does_not_fall_through() {
        let dir = std::env::temp_dir().join(format!("roci-bundle-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let lower = dir.join("lower");
        std::fs::write(&lower, "not a certificate").unwrap();
        let missing = dir.join("missing-preferred");
        let seen = RefCell::new(Vec::new());
        let values = [("OCI_CLI_CERT_BUNDLE", Some(lower.to_str().unwrap()))];
        let error = builder_with(
            (Duration::from_secs(1), Duration::from_secs(1)),
            Some(missing.to_str().unwrap().to_owned()),
            recording(&values, &seen),
        )
        .err()
        .unwrap();
        assert_eq!(
            error.to_string(),
            format!(
                "BadParameter: Cannot find cert_bundle file: {}",
                missing.display()
            )
        );
        assert!(seen.borrow().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn proxied_parses_proxy_before_resolving_bundle() {
        // Malformed proxy wins over a missing bundle, and the error is
        // sanitized: exactly this string, no address or password.
        let error = proxied(
            (Duration::from_secs(1), Duration::from_secs(1)),
            Some("missing-bundle".into()),
            "invalid://user:secret@localhost:1",
        )
        .err()
        .unwrap();
        assert_eq!(error.to_string(), "Invalid proxy URL");
    }

    #[test]
    fn proxied_valid_proxy_then_bundle_errors() {
        let error = proxied(
            (Duration::from_secs(1), Duration::from_secs(1)),
            Some("missing-bundle".into()),
            "http://user:secret@127.0.0.1:1",
        )
        .err()
        .unwrap();
        assert_eq!(
            error.to_string(),
            "BadParameter: Cannot find cert_bundle file: missing-bundle"
        );
    }
}
