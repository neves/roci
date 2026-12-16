use crate::Result;
use url::Url;
pub fn origin(template: &str, region: &str) -> Result<String> {
    Ok(roci_oci_core::regions::origin(template, region)?)
}

pub use roci_oci_core::routing::Routing;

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
    Ok(roci_oci_core::url::endpoint(origin, path)?)
}

pub use roci_oci_core::url::set_target;

#[cfg(test)]
mod tests {
    use super::*;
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
}
