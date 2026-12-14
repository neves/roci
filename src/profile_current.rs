use serde_json::{json, Map, Value};
use std::{env, fs, path::PathBuf, process::ExitCode};

fn option(args: &[String], name: &str) -> Option<String> {
    args.windows(2)
        .filter(|pair| pair[0] == name)
        .map(|pair| pair[1].clone())
        .next_back()
}

fn expand(path: &str) -> PathBuf {
    if let Some(relative) = path.strip_prefix("~/") {
        if let Some(home) = env::var_os("HOME") {
            return PathBuf::from(home).join(relative);
        }
    }
    PathBuf::from(path)
}

fn status(value: Option<&str>) -> &'static str {
    let Some(path) = value else {
        return "not_configured";
    };
    if expand(path).exists() {
        "present"
    } else {
        "missing"
    }
}

pub fn run(global: &[String], explicit_profile: Option<&str>) -> ExitCode {
    let config = option(global, "--config-file")
        .or_else(|| env::var("OCI_CLI_CONFIG_FILE").ok())
        .unwrap_or_else(|| "~/.oci/config".into());
    let resolved = expand(&config);
    let profile = explicit_profile
        .map(str::to_owned)
        .or_else(|| option(global, "--profile"))
        .or_else(|| env::var("OCI_CLI_PROFILE").ok())
        .unwrap_or_else(|| "DEFAULT".into());
    let text = match fs::read_to_string(&resolved) {
        Ok(text) => text,
        Err(_) => {
            eprintln!(
                "ClickException: Config file not found: {}",
                resolved.display()
            );
            return ExitCode::FAILURE;
        }
    };
    let mut section = "";
    let mut found = false;
    let mut defaults = Map::new();
    let mut selected = Map::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = name.trim();
            found |= section == profile;
        } else if section == "DEFAULT" || section == profile {
            if let Some((key, value)) = line.split_once('=') {
                (if section == "DEFAULT" {
                    &mut defaults
                } else {
                    &mut selected
                })
                .insert(
                    key.trim().to_owned(),
                    Value::String(value.trim().to_owned()),
                );
            }
        }
    }
    if !found {
        eprintln!(
            "ClickException: Profile {profile} not found in config file {}",
            resolved.display()
        );
        return ExitCode::FAILURE;
    }
    defaults.extend(selected);
    let get = |key: &str| defaults.get(key).and_then(Value::as_str).map(str::to_owned);
    let security_token = get("security_token_file");
    let auth = option(global, "--auth")
        .or_else(|| env::var("OCI_CLI_AUTH").ok())
        .unwrap_or_else(|| {
            if security_token.is_some() {
                "security_token"
            } else {
                "api_key"
            }
            .into()
        });
    let mut data = Map::new();
    data.insert("active".into(), json!(true));
    data.insert("auth-type".into(), json!(auth));
    data.insert("config-file".into(), json!(resolved.to_string_lossy()));
    data.insert(
        "delegation-token-file-status".into(),
        json!(status(get("delegation_token_file").as_deref())),
    );
    data.insert(
        "fingerprint".into(),
        defaults.get("fingerprint").cloned().unwrap_or(Value::Null),
    );
    data.insert(
        "key-file-status".into(),
        json!(status(get("key_file").as_deref())),
    );
    data.insert("name".into(), json!(profile));
    data.insert(
        "region".into(),
        defaults.get("region").cloned().unwrap_or(Value::Null),
    );
    data.insert(
        "security-token-file-status".into(),
        json!(status(security_token.as_deref())),
    );
    data.insert(
        "tenancy".into(),
        defaults.get("tenancy").cloned().unwrap_or(Value::Null),
    );
    data.insert(
        "user".into(),
        defaults.get("user").cloned().unwrap_or(Value::Null),
    );
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({"data": data})).unwrap()
    );
    ExitCode::SUCCESS
}
