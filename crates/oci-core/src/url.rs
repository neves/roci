//! Request-target mutation shared by the HTTP client and signer.

use url::Url;

/// Set path and query from a target string, splitting only on the first
/// question mark. The path is set before the query; an absent query
/// clears any previous one, while a trailing question mark keeps an
/// empty query. No decoding or re-encoding beyond the URL parser's own.
pub fn set_target(url: &mut Url, path: &str) {
    let mut parts = path.splitn(2, '?');
    url.set_path(parts.next().unwrap());
    url.set_query(parts.next());
}

/// Why an explicit service origin was rejected. Parser failures stay
/// distinct from the custom invalid-origin diagnostic.
#[derive(Debug)]
pub enum OriginError {
    Parse(url::ParseError),
    Invalid,
}

impl std::fmt::Display for OriginError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OriginError::Parse(error) => error.fmt(f),
            OriginError::Invalid => f.write_str("expected an HTTPS origin or loopback HTTP origin"),
        }
    }
}

impl std::error::Error for OriginError {}

/// Validate an explicit service origin and set its initial target.
/// HTTPS is always accepted; HTTP only for localhost, IPv4 loopback and
/// bracketed IPv6 loopback. Root path only, no query, fragment or
/// credentials.
pub fn endpoint(origin: &str, path: &str) -> Result<Url, OriginError> {
    let mut url = Url::parse(origin).map_err(OriginError::Parse)?;
    if !(url.scheme() == "https"
        || (url.scheme() == "http"
            && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))))
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(OriginError::Invalid);
    }
    set_target(&mut url, path);
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::{endpoint, set_target, OriginError};
    use url::Url;

    fn target(base: &str, path: &str) -> Url {
        let mut url = Url::parse(base).unwrap();
        set_target(&mut url, path);
        url
    }

    #[test]
    fn preserves_target_bytes() {
        let base = "https://example.org/";
        // Escaped slashes and spaces.
        assert_eq!(
            target(base, "/a%2Fb/c d").as_str(),
            "https://example.org/a%2Fb/c%20d"
        );
        // Repeated keys, literal plus, second question mark in the query.
        assert_eq!(
            target(base, "/p?x=1&x=2&q=a+b?y").as_str(),
            "https://example.org/p?x=1&x=2&q=a+b?y"
        );
        // Trailing question mark keeps an empty query.
        let url = target(base, "/p?");
        assert_eq!(url.query(), Some(""));
        assert_eq!(url.as_str(), "https://example.org/p?");
        // Absent query clears a stale one.
        let url = target("https://example.org/old?stale=1", "/p");
        assert_eq!(url.query(), None);
        assert_eq!(url.as_str(), "https://example.org/p");
    }

    #[test]
    fn endpoint_accepts_https_and_loopback_with_ports() {
        assert_eq!(
            endpoint("https://example.org:8443/", "/abc")
                .unwrap()
                .as_str(),
            "https://example.org:8443/abc"
        );
        for origin in [
            "http://localhost:9999",
            "http://127.0.0.1:9999",
            "http://[::1]:9999",
        ] {
            assert!(endpoint(origin, "/").is_ok(), "{origin}");
        }
    }

    #[test]
    fn endpoint_rejects_non_origins_and_external_http() {
        for origin in [
            "http://example.org",
            "https://user@example.org",
            "https://user:pass@example.org",
            "https://example.org/?x",
            "https://example.org/#frag",
            "https://example.org/path",
            "ftp://example.org",
        ] {
            assert!(
                matches!(endpoint(origin, "/"), Err(OriginError::Invalid)),
                "{origin}"
            );
        }
        assert_eq!(
            endpoint("http://example.org", "/").unwrap_err().to_string(),
            "expected an HTTPS origin or loopback HTTP origin"
        );
        // Malformed URLs keep the parser failure, distinct from Invalid.
        assert!(matches!(
            endpoint("bad url", "/"),
            Err(OriginError::Parse(_))
        ));
    }
}
