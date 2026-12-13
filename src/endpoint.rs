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

#[derive(Default, Clone, Copy)]
pub struct Routing {
    pub dual: bool,
    pub realm: bool,
}

impl Routing {
    pub fn service(
        self,
        service: &str,
        template: &str,
        region: &str,
        namespace: Option<&str>,
    ) -> Result<String> {
        let base = origin(template, region)?;
        if self.realm && base.ends_with(".oraclecloud.com") && service == "object_storage" {
            let prefix = namespace.unwrap_or_default();
            if !prefix
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            {
                return Err("invalid namespace for realm-specific endpoint".into());
            }
            let dot = if prefix.is_empty() { "" } else { "." };
            let host = base
                .trim_start_matches("https://")
                .trim_end_matches("oraclecloud.com");
            let label = if self.dual { "ds." } else { "" };
            return Ok(format!(
                "https://{prefix}{dot}{host}{label}oci.customer-oci.com"
            ));
        }
        if self.realm && service == "model_deployment" && base.ends_with(".oraclecloud.com") {
            return Ok(base.replace("oraclecloud.com", "customer-oci.com"));
        }
        if !self.dual {
            return Ok(base);
        }
        // Only these SDK clients declare a dual-stack template. Other clients
        // can share the same IPv4 hostname, notably iaas and generativeai.
        let dual = match service {
            "compute" | "blockstorage" | "virtual_network" | "compute_management"
            | "object_storage" => template.replace("{region}.", "{region}.ds.oci."),
            "java_download" => "download.javamanagement.{region}.ds.oci.{domain}".into(),
            "compute_instance_agent"
            | "plugin"
            | "pluginconfig"
            | "events"
            | "file_storage"
            | "generative_ai"
            | "generative_ai_inference"
            | "java_management_service"
            | "jms_utils"
            | "log_search"
            | "logging"
            | "logging_management"
            | "management_agent" => template.replace("{region}.", "{region}.ds."),
            _ => return Ok(base),
        };
        origin(&dual, region)
    }
}

pub fn for_poll(
    current: Url,
    template: &str,
    region: Option<&str>,
    routing: Routing,
    client: &str,
) -> Url {
    let Some(region) = region else {
        // Explicit endpoints also receive the work-request calls.
        return current;
    };
    let service = routing
        .service(client, template, region, None)
        .expect("region validated for the original request");
    endpoint(&service, "/").expect("embedded work-request origin")
}

pub fn for_namespace(
    current: Url,
    template: &str,
    region: Option<&str>,
    routing: Routing,
    namespace: &str,
) -> Url {
    region
        .and_then(|region| {
            routing
                .service("object_storage", template, region, Some(namespace))
                .ok()
        })
        .and_then(|service| endpoint(&service, "/").ok())
        .unwrap_or(current)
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
    fn service_endpoints_use_the_sdk_client_template() {
        let dual = Routing {
            dual: true,
            realm: false,
        };
        for (client, template, expected) in [
            (
                "events",
                "events.{region}.oci.{domain}",
                "events.us-ashburn-1.ds.oci.oraclecloud.com",
            ),
            (
                "java_download",
                "javamanagementservice-download.{region}.oci.{domain}",
                "download.javamanagement.us-ashburn-1.ds.oci.oraclecloud.com",
            ),
            (
                "work_request",
                "iaas.{region}.{domain}",
                "iaas.us-ashburn-1.oraclecloud.com",
            ),
        ] {
            assert_eq!(
                dual.service(client, template, "iad", None).unwrap(),
                format!("https://{expected}")
            );
        }
        let realm = Routing {
            dual: false,
            realm: true,
        };
        let os = "objectstorage.{region}.{domain}";
        let both = Routing {
            dual: true,
            realm: true,
        };
        assert_eq!(
            both.service("object_storage", os, "phx", Some("a-b_1"))
                .unwrap(),
            "https://a-b_1.objectstorage.us-phoenix-1.ds.oci.customer-oci.com"
        );
        assert_eq!(
            dual.service("object_storage", os, "phx", None).unwrap(),
            "https://objectstorage.us-phoenix-1.ds.oci.oraclecloud.com"
        );
        assert_eq!(
            realm.service("object_storage", os, "iad", None).unwrap(),
            "https://objectstorage.us-ashburn-1.oci.customer-oci.com"
        );
        assert!(realm
            .service("object_storage", os, "iad", Some("bad/path"))
            .is_err());
        assert!(realm
            .service("object_storage", os, "bad region", None)
            .is_err());
        assert_eq!(
            realm
                .service(
                    "model_deployment",
                    "modeldeployment.{region}.oci.{domain}",
                    "iad",
                    None
                )
                .unwrap(),
            "https://modeldeployment.us-ashburn-1.oci.customer-oci.com"
        );
    }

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
            for_poll(
                base,
                template,
                Some("iad"),
                Routing::default(),
                "work_request"
            )
            .host_str(),
            Some("iaas.us-ashburn-1.oraclecloud.com")
        );
        let explicit = Url::parse("http://127.0.0.1:9999/").unwrap();
        assert_eq!(
            for_poll(
                explicit.clone(),
                template,
                None,
                Routing::default(),
                "work_request"
            ),
            explicit
        );
    }

    #[test]
    fn discovered_namespace_uses_the_realm_specific_host() {
        let current =
            Url::parse("https://objectstorage.us-ashburn-1.oci.customer-oci.com/").unwrap();
        let routing = Routing {
            realm: true,
            dual: false,
        };
        let template = "objectstorage.{region}.{domain}";
        let url = for_namespace(current.clone(), template, Some("iad"), routing, "demo");
        assert_eq!(
            url.host_str(),
            Some("demo.objectstorage.us-ashburn-1.oci.customer-oci.com")
        );
        assert_eq!(
            for_namespace(current.clone(), template, None, routing, "demo"),
            current
        );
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
