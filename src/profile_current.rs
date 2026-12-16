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

#[cfg(test)]
mod tests {
    use super::*;

    fn args(path: &std::path::Path) -> Vec<String> {
        vec!["--config-file".into(), path.display().to_string()]
    }

    #[test]
    fn current_profiles_and_errors() {
        let _lock = roci_cli_engine::env_guard::PROFILE_ENV_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config");
        fs::write(
            &config,
            "# comment\n[DEFAULT]\nregion = us-phoenix-1\nkey_file = Cargo.toml\n[Lab]\nuser = user-id\n[Other]\nignored malformed line\nsecurity_token_file = token\n",
        )
        .unwrap();
        assert_eq!(run(&args(&config), None), ExitCode::SUCCESS);
        assert_eq!(run(&args(&config), Some("Lab")), ExitCode::SUCCESS);
        assert_eq!(run(&args(&config), Some("Other")), ExitCode::SUCCESS);
        assert_eq!(run(&args(&config), Some("Missing")), ExitCode::FAILURE);
        assert_eq!(
            run(&args(&dir.path().join("missing")), None),
            ExitCode::FAILURE
        );
    }

    #[test]
    fn current_option_path_and_status_helpers() {
        let _lock = roci_cli_engine::env_guard::PROFILE_ENV_LOCK.lock().unwrap();
        let env = roci_cli_engine::env_guard::ProfileEnvGuard::new(&["HOME"]);
        assert_eq!(
            option(
                &["--x".into(), "first".into(), "--x".into(), "last".into()],
                "--x"
            )
            .as_deref(),
            Some("last")
        );
        assert!(expand("relative").ends_with("relative"));
        assert!(expand("~/relative").ends_with("relative"));
        env.remove("HOME");
        assert_eq!(expand("~/relative"), PathBuf::from("~/relative"));
        assert_eq!(status(None), "not_configured");
        assert_eq!(status(Some("Cargo.toml")), "present");
        assert_eq!(status(Some("missing-file")), "missing");
    }

    #[test]
    fn current_reads_config_profile_and_auth_from_environment() {
        let _lock = roci_cli_engine::env_guard::PROFILE_ENV_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config");
        fs::write(
            &config,
            "[DEFAULT]\nregion=us-phoenix-1\n[Lab]\nsecurity_token_file=token\n",
        )
        .unwrap();
        let env = roci_cli_engine::env_guard::ProfileEnvGuard::new(&[
            "HOME",
            "OCI_CLI_CONFIG_FILE",
            "OCI_CLI_PROFILE",
            "OCI_CLI_AUTH",
        ]);
        env.set("HOME", dir.path());
        env.set("OCI_CLI_CONFIG_FILE", &config);
        env.set("OCI_CLI_PROFILE", "Lab");
        env.remove("OCI_CLI_AUTH");
        assert_eq!(run(&[], None), ExitCode::SUCCESS);
        env.remove("OCI_CLI_CONFIG_FILE");
        assert_eq!(run(&[], None), ExitCode::FAILURE);
    }
}
