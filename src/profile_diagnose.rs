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

/// One diagnosis finding, shared by `profile diagnose` rendering and
/// the `roci doctor` extension so both report identical checks.
pub struct Finding {
    pub severity: &'static str,
    pub code: &'static str,
    pub message: String,
    pub field: Option<String>,
    pub path: Option<String>,
}

/// The full local diagnosis of one effective profile. Contains no
/// credential values beyond the identifiers `profile diagnose` already
/// prints in `details`; doctor renders only the safe subset.
pub struct Diagnosis {
    pub status: &'static str,
    pub profile: String,
    pub active: bool,
    pub config_file: String,
    pub region: Option<String>,
    pub effective_region: Option<String>,
    pub auth_type: &'static str,
    pub effective_auth_type: String,
    pub findings: Vec<Finding>,
    /// Referenced credential files as (field, resolved path) pairs.
    pub referenced_files: Vec<(String, String)>,
    details: Option<Map<String, Value>>,
}

impl Diagnosis {
    /// Recompute `status` after a caller appends findings (doctor's
    /// readability check), using the same severity precedence.
    pub fn refresh_status(&mut self) {
        self.status = status_for(&self.findings);
    }
}

fn status_for(findings: &[Finding]) -> &'static str {
    if findings.iter().any(|item| item.severity == "error") {
        "error"
    } else if findings.iter().any(|item| item.severity == "warning") {
        "warning"
    } else {
        "ok"
    }
}

/// The effective profile name: explicit flag, then `--profile`, then
/// `OCI_CLI_PROFILE`, then `DEFAULT`.
pub fn effective_profile_name(global: &[String], explicit_profile: Option<&str>) -> String {
    explicit_profile
        .map(str::to_owned)
        .or_else(|| option(global, "--profile"))
        .or_else(|| env::var("OCI_CLI_PROFILE").ok())
        .unwrap_or_else(|| "DEFAULT".into())
}

/// Run the local profile checks. Reads only the config file and stats
/// referenced files: no network, no authentication, no writes.
pub fn diagnose(global: &[String], explicit_profile: Option<&str>) -> Result<Diagnosis, String> {
    let (path, defaults, sections) = roci_cli_engine::profile_list::load_config(global)?;
    let name = effective_profile_name(global, explicit_profile);
    let own = sections
        .iter()
        .find(|(section, _)| section == &name)
        .map(|(_, v)| v);
    let values = if name == "DEFAULT" {
        (!defaults.is_empty()).then(|| defaults.clone())
    } else {
        own.map(|own| roci_cli_engine::profile_list::merged(&defaults, own))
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
    let mut referenced_files = Vec::new();

    let configured = option(global, "--config-file")
        .or_else(|| env::var("OCI_CLI_CONFIG_FILE").ok())
        .unwrap_or_else(|| "~/.oci/config".into());
    if configured == "~/.oci/config" && path.ends_with(".oraclebmc/config") {
        findings.push(Finding {
            severity: "info",
            code: "config_path_fallback_used",
            message: format!(
                "Using fallback config path {path} because the default config path was not used."
            ),
            field: None,
            path: Some(path.to_owned()),
        });
    }

    if let Some(values_ref) = values.as_ref() {
        if profile_auth == "unknown" {
            findings.push(Finding {
                severity: "error",
                code: "unknown_auth_type",
                message: format!("{label} does not have enough local fields to infer auth type."),
                field: None,
                path: None,
            });
        }
        let required: &[&str] = match effective_auth.as_str() {
            "api_key" => &["user", "tenancy", "fingerprint", "key_file"],
            "security_token" => &["key_file", "security_token_file"],
            "instance_obo_user" => &["delegation_token_file"],
            _ => &[],
        };
        for field in required {
            if str_value(values_ref, field).is_none() {
                findings.push(Finding {
            severity: "error",
            code: "missing_required_field",
            message: format!("{label} is missing required field '{field}' for auth type '{effective_auth}'."),
            field: Some((*field).to_owned()),
            path: None,
        });
            }
        }
        if effective_region.as_deref().is_none_or(str::is_empty) {
            findings.push(Finding {
                severity: "error",
                code: "region_missing",
                message: format!("{label} has no region and OCI_CLI_REGION is not set."),
                field: Some("region".to_owned()),
                path: None,
            });
        }
        for field in ["key_file", "security_token_file", "delegation_token_file"] {
            let Some(file) = str_value(values_ref, field) else {
                continue;
            };
            let resolved = resolved_file(&file);
            referenced_files.push((field.to_owned(), resolved.clone()));
            if !PathBuf::from(&resolved).is_file() {
                findings.push(Finding {
                    severity: "error",
                    code: "missing_credential_file",
                    message: format!("{label} references {field} that does not exist: {resolved}."),
                    field: Some(field.to_owned()),
                    path: Some(resolved.to_owned()),
                });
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
            findings.push(Finding {
                severity: "warning",
                code: "ambiguous_auth_config",
                message: format!("{label} has multiple token auth fields configured: {names}."),
                field: Some(tokens.join(",")),
                path: None,
            });
        }
        if !tokens.is_empty() && !api_key.is_empty() {
            let mut fields = tokens.clone();
            fields.extend(api_key);
            let names = fields.join(", ");
            findings.push(Finding {
                severity: "warning",
                code: "ambiguous_auth_config",
                message: format!(
                    "{label} mixes token auth fields with API-key-only fields: {names}."
                ),
                field: Some(fields.join(",")),
                path: None,
            });
        }
        if explicit_region.is_none()
            && env_region.is_some()
            && region.is_some()
            && env_region != region
        {
            let value = env_region.as_deref().unwrap();
            findings.push(Finding {
                severity: "info",
                code: "region_overridden_by_env",
                message: format!(
                    "OCI_CLI_REGION overrides profile region '{}' with '{value}'.",
                    region.as_deref().unwrap()
                ),
                field: Some("region".to_owned()),
                path: None,
            });
        }
        if explicit_auth.is_none()
            && env_auth.is_some()
            && profile_auth != "unknown"
            && env_auth.as_deref() != Some(profile_auth)
        {
            let value = env_auth.as_deref().unwrap();
            findings.push(Finding {
            severity: "warning",
            code: "auth_overridden_by_env",
            message: format!("OCI_CLI_AUTH overrides inferred profile auth type '{profile_auth}' with '{value}'."),
            field: Some("auth".to_owned()),
            path: None,
        });
        }
    } else {
        findings.push(Finding {
            severity: "error",
            code: "missing_profile",
            message: format!("{label} does not exist in config file {path}."),
            field: None,
            path: None,
        });
    }
    let details = values.as_ref().map(|values| {
        let mut details = Map::new();
        details.insert(
            "tenancy".into(),
            values.get("tenancy").cloned().unwrap_or(Value::Null),
        );
        details.insert(
            "user".into(),
            values.get("user").cloned().unwrap_or(Value::Null),
        );
        details.insert(
            "fingerprint".into(),
            values.get("fingerprint").cloned().unwrap_or(Value::Null),
        );
        details.insert(
            "key-file-status".into(),
            json!(roci_cli_engine::profile_list::status(values, "key_file")),
        );
        details.insert(
            "security-token-file-status".into(),
            json!(roci_cli_engine::profile_list::status(
                values,
                "security_token_file"
            )),
        );
        details.insert(
            "delegation-token-file-status".into(),
            json!(roci_cli_engine::profile_list::status(
                values,
                "delegation_token_file"
            )),
        );
        details
    });
    Ok(Diagnosis {
        status: status_for(&findings),
        profile: name,
        active: values.is_some(),
        config_file: path,
        region,
        effective_region,
        auth_type: profile_auth,
        effective_auth_type: effective_auth,
        findings,
        referenced_files,
        details,
    })
}

pub fn run(global: &[String], explicit_profile: Option<&str>) -> ExitCode {
    let diagnosis = match diagnose(global, explicit_profile) {
        Ok(diagnosis) => diagnosis,
        Err(error) => {
            eprintln!("ClickException: {error}");
            return ExitCode::FAILURE;
        }
    };
    let findings: Vec<Value> = diagnosis
        .findings
        .iter()
        .map(|item| {
            finding(
                item.severity,
                item.code,
                item.message.clone(),
                item.field.as_deref(),
                item.path.as_deref(),
            )
        })
        .collect();
    let mut document = json!({
        "status": diagnosis.status,
        "profile": diagnosis.profile,
        "active": diagnosis.active,
        "config-file": diagnosis.config_file,
        "region": diagnosis.region,
        "effective-region": diagnosis.effective_region,
        "auth-type": diagnosis.auth_type,
        "effective-auth-type": diagnosis.effective_auth_type,
        "findings": findings
    });
    if let Some(details) = diagnosis.details {
        document
            .as_object_mut()
            .expect("profile diagnosis is an object")
            .extend(details);
    }
    let mut output = Vec::new();
    crate::output::write_envelope(&mut output, document, &crate::output::Format::default())
        .expect("serialize profile diagnosis");
    print!("{}", String::from_utf8_lossy(&output));
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_config(config: &str, profile: Option<&str>, extra: &[&str]) -> ExitCode {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config");
        std::fs::write(&path, config).unwrap();
        let mut args = vec!["--config-file".into(), path.display().to_string()];
        args.extend(extra.iter().map(|arg| (*arg).into()));
        run(&args, profile)
    }

    #[test]
    fn diagnose_auth_findings_and_config_errors() {
        let _lock = roci_cli_engine::env_guard::PROFILE_ENV_LOCK.lock().unwrap();
        assert_eq!(run_config("[Lab]\nregion=us-phoenix-1\nuser=u\ntenancy=t\nfingerprint=f\nkey_file=Cargo.toml\n", Some("Lab"), &[]), ExitCode::SUCCESS);
        assert_eq!(
            run_config(
                "[Lab]\nregion=us-phoenix-1\nsecurity_token_file=missing\n",
                Some("Lab"),
                &[]
            ),
            ExitCode::SUCCESS
        );
        assert_eq!(
            run_config(
                "[Lab]\nregion=us-phoenix-1\ndelegation_token_file=missing\n",
                Some("Lab"),
                &["--auth", "instance_obo_user"]
            ),
            ExitCode::SUCCESS
        );
        assert_eq!(run_config("[Lab]\n", Some("Lab"), &[]), ExitCode::SUCCESS);
        assert_eq!(
            run_config(
                "[Lab]\nregion=us-phoenix-1\n",
                Some("Lab"),
                &["--auth", "custom"]
            ),
            ExitCode::SUCCESS
        );
        assert_eq!(run_config("[Lab]\nregion=us-phoenix-1\nsecurity_token_file=token\ndelegation_token_file=delegation\nuser=u\nfingerprint=f\n", Some("Lab"), &[]), ExitCode::SUCCESS);
        assert_eq!(run_config("[Lab]\nregion=us-phoenix-1\nuser=u\ntenancy=t\nfingerprint=f\nkey_file=Cargo.toml\n", Some("Missing"), &[]), ExitCode::SUCCESS);
        assert_eq!(
            run_config(
                "[Lab]\nregion=us-phoenix-1\n",
                Some("Lab"),
                &["--region", "us-ashburn-1", "--auth", "security_token"]
            ),
            ExitCode::SUCCESS
        );
        assert_eq!(
            run_config(
                "[Lab]\nregion=us-phoenix-1\n",
                Some("Lab"),
                &["--config-file", "missing"]
            ),
            ExitCode::FAILURE
        );
    }

    #[test]
    fn diagnose_helper_branches() {
        let _lock = roci_cli_engine::env_guard::PROFILE_ENV_LOCK.lock().unwrap();
        let env = roci_cli_engine::env_guard::ProfileEnvGuard::new(&["HOME"]);
        let basic = finding("info", "code", "message".into(), None, None);
        assert!(basic.get("field").is_none());
        let detailed = finding("error", "code", "message".into(), Some("key"), Some("path"));
        assert_eq!(detailed["path"], "path");
        assert!(str_value(&Map::new(), "missing").is_none());
        let mut values = Map::new();
        values.insert("empty".into(), json!(""));
        assert!(str_value(&values, "empty").is_none());
        values.insert("value".into(), json!("present"));
        assert_eq!(str_value(&values, "value").as_deref(), Some("present"));
        assert_eq!(resolved_file("relative"), "relative");
        assert!(resolved_file("~/relative").ends_with("relative"));
        env.remove("HOME");
        assert_eq!(resolved_file("~/relative"), "~/relative");
        assert_eq!(auth_type(None), "unknown");
        assert_eq!(auth_type(Some(&Map::new())), "unknown");
        values.insert("security_token_file".into(), json!("token"));
        assert_eq!(auth_type(Some(&values)), "security_token");
        values.remove("security_token_file");
        values.insert("delegation_token_file".into(), json!("token"));
        assert_eq!(auth_type(Some(&values)), "instance_obo_user");
        values.remove("delegation_token_file");
        values.insert("user".into(), json!("u"));
        assert_eq!(auth_type(Some(&values)), "api_key");
    }

    #[test]
    fn diagnose_environment_fallbacks_and_overrides() {
        let _lock = roci_cli_engine::env_guard::PROFILE_ENV_LOCK.lock().unwrap();
        let home = tempfile::tempdir().unwrap();
        let fallback = home.path().join(".oraclebmc/config");
        std::fs::create_dir_all(fallback.parent().unwrap()).unwrap();
        std::fs::write(
            &fallback,
            "[Lab]\nregion=us-phoenix-1\nuser=u\ntenancy=t\nfingerprint=f\nkey_file=Cargo.toml\n",
        )
        .unwrap();
        let env = roci_cli_engine::env_guard::ProfileEnvGuard::new(&[
            "HOME",
            "OCI_CLI_CONFIG_FILE",
            "OCI_CONFIG_FILE",
            "OCI_CLI_PROFILE",
            "OCI_CLI_REGION",
            "OCI_CLI_AUTH",
        ]);
        env.set("HOME", home.path());
        env.remove("OCI_CLI_CONFIG_FILE");
        env.remove("OCI_CONFIG_FILE");
        env.set("OCI_CLI_PROFILE", "Lab");
        env.set("OCI_CLI_REGION", "us-ashburn-1");
        env.set("OCI_CLI_AUTH", "custom");
        assert_eq!(run(&[], None), ExitCode::SUCCESS);
        env.set("OCI_CLI_AUTH", "api_key");
        env.set("OCI_CLI_REGION", "us-phoenix-1");
        assert_eq!(run(&[], None), ExitCode::SUCCESS);
    }

    #[test]
    fn diagnose_defaults_to_default_profile() {
        let _lock = roci_cli_engine::env_guard::PROFILE_ENV_LOCK.lock().unwrap();
        let env = roci_cli_engine::env_guard::ProfileEnvGuard::new(&["OCI_CLI_PROFILE"]);
        env.remove("OCI_CLI_PROFILE");
        assert_eq!(
            run_config(
                "[DEFAULT]\nregion=us-phoenix-1\nuser=u\ntenancy=t\nfingerprint=f\nkey_file=Cargo.toml\n",
                None,
                &[]
            ),
            ExitCode::SUCCESS
        );
    }
}
