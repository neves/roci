use serde_json::{json, Map, Value};
use std::{env, path::PathBuf, process::ExitCode};

fn option(args: &[String], name: &str) -> Option<String> {
    args.windows(2)
        .filter(|pair| pair[0] == name)
        .map(|pair| pair[1].clone())
        .next_back()
}

fn finding(
    severity: &str,
    code: &str,
    message: String,
    field: Option<&str>,
    path: Option<&str>,
) -> Value {
    let mut item = Map::new();
    item.insert("severity".into(), json!(severity));
    item.insert("code".into(), json!(code));
    item.insert("message".into(), json!(message));
    if let Some(field) = field {
        item.insert("field".into(), json!(field));
    }
    if let Some(path) = path {
        item.insert("path".into(), json!(path));
    }
    Value::Object(item)
}

fn str_value(values: &Map<String, Value>, key: &str) -> Option<String> {
    values
        .get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn resolved_file(path: &str) -> String {
    if let Some(relative) = path.strip_prefix("~/") {
        if let Some(home) = env::var_os("HOME") {
            return PathBuf::from(home)
                .join(relative)
                .to_string_lossy()
                .into_owned();
        }
    }
    path.to_owned()
}

fn auth_type(values: Option<&Map<String, Value>>) -> &'static str {
    let Some(values) = values else {
        return "unknown";
    };
    if str_value(values, "security_token_file").is_some() {
        "security_token"
    } else if str_value(values, "delegation_token_file").is_some() {
        "instance_obo_user"
    } else if ["key_file", "fingerprint", "user"]
        .iter()
        .any(|field| str_value(values, field).is_some())
    {
        "api_key"
    } else {
        "unknown"
    }
}

pub fn run(global: &[String], explicit_profile: Option<&str>) -> ExitCode {
    let (path, defaults, sections) = match crate::profile_list::load_config(global) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("ClickException: {error}");
            return ExitCode::FAILURE;
        }
    };
    let name = explicit_profile
        .map(str::to_owned)
        .or_else(|| option(global, "--profile"))
        .or_else(|| env::var("OCI_CLI_PROFILE").ok())
        .unwrap_or_else(|| "DEFAULT".into());
    let own = sections
        .iter()
        .find(|(section, _)| section == &name)
        .map(|(_, v)| v);
    let values = if name == "DEFAULT" {
        (!defaults.is_empty()).then(|| defaults.clone())
    } else {
        own.map(|own| crate::profile_list::merged(&defaults, own))
    };
    let label = format!("Profile '{name}'");
    let region = values.as_ref().and_then(|v| str_value(v, "region"));
    let profile_auth = auth_type(values.as_ref());
    let explicit_region = option(global, "--region");
    let env_region = env::var("OCI_CLI_REGION").ok();
    let effective_region = explicit_region
        .clone()
        .or(env_region.clone())
        .or(region.clone());
    let explicit_auth = option(global, "--auth");
    let env_auth = env::var("OCI_CLI_AUTH").ok();
    let effective_auth = explicit_auth
        .clone()
        .or(env_auth.clone())
        .unwrap_or_else(|| "api_key".into());
    let mut findings = Vec::new();

    let configured = option(global, "--config-file")
        .or_else(|| env::var("OCI_CLI_CONFIG_FILE").ok())
        .unwrap_or_else(|| "~/.oci/config".into());
    if configured == "~/.oci/config" && path.ends_with(".oraclebmc/config") {
        findings.push(finding(
            "info",
            "config_path_fallback_used",
            format!(
                "Using fallback config path {path} because the default config path was not used."
            ),
            None,
            Some(&path),
        ));
    }

    if let Some(values_ref) = values.as_ref() {
        if profile_auth == "unknown" {
            findings.push(finding(
                "error",
                "unknown_auth_type",
                format!("{label} does not have enough local fields to infer auth type."),
                None,
                None,
            ));
        }
        let required: &[&str] = match effective_auth.as_str() {
            "api_key" => &["user", "tenancy", "fingerprint", "key_file"],
            "security_token" => &["key_file", "security_token_file"],
            "instance_obo_user" => &["delegation_token_file"],
            _ => &[],
        };
        for field in required {
            if str_value(values_ref, field).is_none() {
                findings.push(finding(
                    "error",
                    "missing_required_field",
                    format!("{label} is missing required field '{field}' for auth type '{effective_auth}'."),
                    Some(field),
                    None,
                ));
            }
        }
        if effective_region.as_deref().is_none_or(str::is_empty) {
            findings.push(finding(
                "error",
                "region_missing",
                format!("{label} has no region and OCI_CLI_REGION is not set."),
                Some("region"),
                None,
            ));
        }
        for field in ["key_file", "security_token_file", "delegation_token_file"] {
            let Some(file) = str_value(values_ref, field) else {
                continue;
            };
            let resolved = resolved_file(&file);
            if !PathBuf::from(&resolved).is_file() {
                findings.push(finding(
                    "error",
                    "missing_credential_file",
                    format!("{label} references {field} that does not exist: {resolved}."),
                    Some(field),
                    Some(&resolved),
                ));
            }
        }
        let tokens: Vec<_> = ["security_token_file", "delegation_token_file"]
            .into_iter()
            .filter(|field| str_value(values_ref, field).is_some())
            .collect();
        let api_key: Vec<_> = ["user", "fingerprint"]
            .into_iter()
            .filter(|field| str_value(values_ref, field).is_some())
            .collect();
        if tokens.len() > 1 {
            let names = tokens.join(", ");
            findings.push(finding(
                "warning",
                "ambiguous_auth_config",
                format!("{label} has multiple token auth fields configured: {names}."),
                Some(&tokens.join(",")),
                None,
            ));
        }
        if !tokens.is_empty() && !api_key.is_empty() {
            let mut fields = tokens.clone();
            fields.extend(api_key);
            let names = fields.join(", ");
            findings.push(finding(
                "warning",
                "ambiguous_auth_config",
                format!("{label} mixes token auth fields with API-key-only fields: {names}."),
                Some(&fields.join(",")),
                None,
            ));
        }
        if explicit_region.is_none()
            && env_region.is_some()
            && region.is_some()
            && env_region != region
        {
            let value = env_region.as_deref().unwrap();
            findings.push(finding(
                "info",
                "region_overridden_by_env",
                format!(
                    "OCI_CLI_REGION overrides profile region '{}' with '{value}'.",
                    region.as_deref().unwrap()
                ),
                Some("region"),
                None,
            ));
        }
        if explicit_auth.is_none()
            && env_auth.is_some()
            && profile_auth != "unknown"
            && env_auth.as_deref() != Some(profile_auth)
        {
            let value = env_auth.as_deref().unwrap();
            findings.push(finding(
                "warning",
                "auth_overridden_by_env",
                format!("OCI_CLI_AUTH overrides inferred profile auth type '{profile_auth}' with '{value}'."),
                Some("auth"),
                None,
            ));
        }
    } else {
        findings.push(finding(
            "error",
            "missing_profile",
            format!("{label} does not exist in config file {path}."),
            None,
            None,
        ));
    }
    let status = if findings.iter().any(|item| item["severity"] == "error") {
        "error"
    } else if findings.iter().any(|item| item["severity"] == "warning") {
        "warning"
    } else {
        "ok"
    };
    let details = values.as_ref().map(|values| json!({
        "tenancy": values.get("tenancy").cloned().unwrap_or(Value::Null),
        "user": values.get("user").cloned().unwrap_or(Value::Null),
        "fingerprint": values.get("fingerprint").cloned().unwrap_or(Value::Null),
        "key-file-status": crate::profile_list::status(values, "key_file"),
        "security-token-file-status": crate::profile_list::status(values, "security_token_file"),
        "delegation-token-file-status": crate::profile_list::status(values, "delegation_token_file")
    }));
    let mut document = json!({
        "status": status,
        "profile": name,
        "active": values.is_some(),
        "config-file": path,
        "region": region,
        "effective-region": effective_region,
        "auth-type": profile_auth,
        "effective-auth-type": effective_auth,
        "findings": findings
    });
    if let (Some(details), Some(object)) = (details, document.as_object_mut()) {
        if let Some(details) = details.as_object() {
            object.extend(details.clone());
        }
    }
    let mut output = Vec::new();
    match crate::output::write_envelope(&mut output, document, &crate::output::Format::default()) {
        Ok(()) => {
            print!("{}", String::from_utf8_lossy(&output));
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("{error}");
            ExitCode::FAILURE
        }
    }
}
