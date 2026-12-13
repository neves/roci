use crate::Result;
use url::Url;
const REGIONS: &str = include_str!("../data/regions.txt");

pub fn origin(template: &str, region: &str) -> Result<String> {
    let region = region.to_ascii_lowercase();
    if region.is_empty()
        || !region
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err("invalid region".into());
    }
    let expand = |name: &str, domain: &str| {
        format!(
            "https://{}",
            template
                .replace("{region}", name)
                .replace("{domain}", domain)
        )
    };
    for line in REGIONS.lines() {
        let (alias, rest) = line.split_once(' ').unwrap();
        let (name, domain) = rest.split_once(' ').unwrap();
        if region == alias || region == name {
            return Ok(expand(name, domain));
        }
    }
    Ok(expand(&region, "oraclecloud.com"))
}

pub fn for_poll(current: Url, template: &str, region: Option<&str>) -> Url {
    let Some(region) = region else {
        // Explicit endpoints also receive the work-request calls.
        return current;
    };
    let service = origin(template, region).expect("region validated for the original request");
    endpoint(&service, "/").expect("embedded work-request origin")
}

pub fn endpoint(origin: &str, path: &str) -> Result<Url> {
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
    set_target(&mut url, path);
    Ok(url)
}

pub fn set_target(url: &mut Url, path: &str) {
    let mut parts = path.splitn(2, '?');
    url.set_path(parts.next().unwrap());
    url.set_query(parts.next());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_regions_without_network_access() {
        for (region, host) in [
            ("IAD", "identity.us-ashburn-1.oraclecloud.com"),
            (
                "us-gov-ashburn-1",
                "identity.us-gov-ashburn-1.oraclegovcloud.com",
            ),
            (
                "uk-gov-london-1",
                "identity.uk-gov-london-1.oraclegovcloud.uk",
            ),
            ("zz-new-1", "identity.zz-new-1.oraclecloud.com"),
        ] {
            assert_eq!(
                origin("identity.{region}.{domain}", region).unwrap(),
                format!("https://{host}")
            );
        }
        assert!(origin("identity.{region}.{domain}", "").is_err());
        assert!(origin("identity.{region}.{domain}", "bad/path").is_err());
    }

    #[test]
    fn sdk_endpoint_templates_preserve_service_and_realm_labels() {
        assert_eq!(
            origin("identity.{region}.oci.{domain}", "iad").unwrap(),
            "https://identity.us-ashburn-1.oci.oraclecloud.com"
        );
        assert_eq!(
            origin("example.{region}.ocp.{domain}", "uk-gov-london-1").unwrap(),
            "https://example.uk-gov-london-1.ocp.oraclegovcloud.uk"
        );
        assert_eq!(
            origin("csaap-e.oracle.com", "phx").unwrap(),
            "https://csaap-e.oracle.com"
        );
    }

    #[test]
    fn polling_can_switch_services_but_preserves_an_explicit_endpoint() {
        let template = "iaas.{region}.{domain}";
        let base = Url::parse("https://database.us-ashburn-1.oraclecloud.com/").unwrap();
        assert_eq!(
            for_poll(base, template, Some("iad")).host_str(),
            Some("iaas.us-ashburn-1.oraclecloud.com")
        );
        let explicit = Url::parse("http://127.0.0.1:9999/").unwrap();
        assert_eq!(for_poll(explicit.clone(), template, None), explicit);
    }

    #[test]
    fn alias_and_region_resolve_to_the_same_host() {
        assert_eq!(REGIONS.lines().count(), 85);
        for line in REGIONS.lines() {
            let cols: Vec<_> = line.split_whitespace().collect();
            assert_eq!(
                origin("identity.{region}.{domain}", cols[0]).unwrap(),
                origin("identity.{region}.{domain}", cols[1]).unwrap()
            );
        }
    }
    #[test]
    fn invalid_url_is_rejected() {
        assert!(endpoint("bad url", "/").is_err());
    }

    #[test]
    fn endpoint_must_be_an_origin_and_requires_tls_outside_loopback() {
        assert_eq!(
            endpoint("https://example.org/", "/abc").unwrap().path(),
            "/abc"
        );
        for origin in [
            "http://example.org",
            "https://user@example.org",
            "https://example.org/?x",
            "https://example.org/path",
        ] {
            assert!(endpoint(origin, "/").is_err());
        }
    }
}
