//! Service-host routing decisions.

use crate::regions::origin;

/// Dual-stack template for a client, or `None` when the client declares no
/// dual-stack template and must retain its base hostname. Only the SDK
/// clients below declare one; other clients can share the same IPv4
/// hostname, notably iaas and generativeai, so capability is never
/// inferred from host prefixes.
fn dual_stack_template(service: &str, template: &str) -> Option<String> {
    Some(match service {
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
        _ => return None,
    })
}

/// Dual-stack and realm-specific endpoint selection flags.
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
    ) -> Result<String, String> {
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
        match dual_stack_template(service, template) {
            Some(dual) => origin(&dual, region),
            None => Ok(base),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Routing;

    #[test]
    fn each_template_family_and_unsupported_clients() {
        let routing = Routing {
            dual: true,
            realm: false,
        };
        for (client, template, expected) in [
            (
                "compute",
                "iaas.{region}.{domain}",
                "https://iaas.us-ashburn-1.ds.oci.oraclecloud.com",
            ),
            (
                "object_storage",
                "objectstorage.{region}.{domain}",
                "https://objectstorage.us-ashburn-1.ds.oci.oraclecloud.com",
            ),
            (
                "events",
                "events.{region}.oci.{domain}",
                "https://events.us-ashburn-1.ds.oci.oraclecloud.com",
            ),
            (
                "java_download",
                "javamanagementservice-download.{region}.oci.{domain}",
                "https://download.javamanagement.us-ashburn-1.ds.oci.oraclecloud.com",
            ),
            // Unsupported clients retain the base host even when a
            // supported client shares the hostname.
            (
                "work_request",
                "iaas.{region}.{domain}",
                "https://iaas.us-ashburn-1.oraclecloud.com",
            ),
            (
                "identity",
                "identity.{region}.{domain}",
                "https://identity.us-ashburn-1.oraclecloud.com",
            ),
        ] {
            assert_eq!(
                routing.service(client, template, "iad", None).unwrap(),
                expected,
                "{client}"
            );
        }
        assert_eq!(
            routing.service("compute", "iaas.{region}.{domain}", "bad region", None),
            Err("invalid region".into())
        );
    }

    #[test]
    fn realm_routing_namespaces_flags_and_domains() {
        let os = "objectstorage.{region}.{domain}";
        let realm = Routing {
            dual: false,
            realm: true,
        };
        let both = Routing {
            dual: true,
            realm: true,
        };
        // Missing and empty namespaces behave the same.
        for namespace in [None, Some("")] {
            assert_eq!(
                realm
                    .service("object_storage", os, "iad", namespace)
                    .unwrap(),
                "https://objectstorage.us-ashburn-1.oci.customer-oci.com"
            );
        }
        assert_eq!(
            both.service("object_storage", os, "phx", Some("a-b_1"))
                .unwrap(),
            "https://a-b_1.objectstorage.us-phoenix-1.ds.oci.customer-oci.com"
        );
        assert_eq!(
            realm.service("object_storage", os, "iad", Some("bad/path")),
            Err("invalid namespace for realm-specific endpoint".into())
        );
        assert_eq!(
            realm.service("object_storage", os, "bad region", None),
            Err("invalid region".into())
        );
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
        // Noncommercial domains and unrelated clients keep the base host.
        assert_eq!(
            realm
                .service("object_storage", os, "ahu", Some("demo"))
                .unwrap(),
            "https://objectstorage.me-abudhabi-3.oraclecloud26.com"
        );
        assert_eq!(
            realm
                .service("compute", "iaas.{region}.{domain}", "iad", None)
                .unwrap(),
            "https://iaas.us-ashburn-1.oraclecloud.com"
        );
        // Disabled dual stack retains the original hostname.
        assert_eq!(
            Routing::default()
                .service("compute", "iaas.{region}.{domain}", "iad", None)
                .unwrap(),
            "https://iaas.us-ashburn-1.oraclecloud.com"
        );
    }
}
