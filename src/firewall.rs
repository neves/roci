use crate::parameters::{Failure, Values};

pub fn prepare(path: &str, args: &mut Values) -> Result<(), Failure> {
    let (entity, source) = match path {
        "network-firewall application create" | "network-firewall application update" => {
            ("application", "application_details")
        }
        "network-firewall decryption-profile create"
        | "network-firewall decryption-profile update" => {
            ("decryption-profile", "decryption_profile_details")
        }
        "network-firewall service create" | "network-firewall service update" => {
            ("service", "service_details")
        }
        _ => return Ok(()),
    };
    let mut details = crate::input::json(source, &args[source][0])?;
    use serde_json::Value;
    let invalid = match &details {
        Value::Object(_) => None,
        Value::Array(_) => Some("list"),
        Value::Null => Some("NoneType"),
        Value::Bool(_) => Some("bool"),
        Value::Number(n) if n.is_f64() => Some("float"),
        Value::Number(_) => Some("int"),
        Value::String(_) => Some("str"),
    };
    if let Some(kind) = invalid {
        return Err(Failure::Missing(format!(
            "AttributeError: '{kind}' object has no attribute 'get'"
        )));
    }
    let supplied = args.get("type").map(|v| v[0].as_str());
    let embedded = details["type"].as_str();
    let declared = match (entity, embedded) {
        ("service", Some("TCP")) => Some("TCP_SERVICE"),
        ("service", Some("UDP")) => Some("UDP_SERVICE"),
        _ => embedded,
    };
    let selected = if path == "network-firewall service create" {
        supplied.or(declared)
    } else {
        supplied
    };
    if declared.is_some() && declared != selected {
        return Err(Failure::Missing(format!(
            "ValueError: type from {entity}-details doesn't match with type provided as parameter"
        )));
    }
    if entity == "service" {
        let kind = selected.unwrap_or("None");
        if !matches!(kind, "TCP_SERVICE" | "UDP_SERVICE") {
            return Err(Failure::Missing(format!(
                "ValueError: Unknown service type: {kind}"
            )));
        }
        args.insert("type".into(), vec![kind.into()]);
        if path.ends_with(" update") && !details["portRanges"].is_null() {
            if embedded.is_none() {
                return Err(Failure::Missing("KeyError: 'type'".into()));
            }
            if !crate::input::confirm("WARNING: Updates to port-ranges will replace any existing values. Are you sure you want to continue?") {
                return Err(Failure::Missing("Abort: ".into()));
            }
        }
    } else if selected == Some("SSL_INBOUND_INSPECTION") {
        for field in [
            "isExpiredCertificateBlocked",
            "isUntrustedIssuerBlocked",
            "isRevocationStatusTimeoutBlocked",
            "isUnknownRevocationStatusBlocked",
            "areCertificateExtensionsRestricted",
            "isAutoIncludeAltName",
        ] {
            details[field].take();
        }
    }
    args.insert(source.into(), vec![details.to_string()]);
    Ok(())
}
