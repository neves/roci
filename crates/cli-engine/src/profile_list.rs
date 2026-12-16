use serde_json::{json, Map, Value};
use std::{env, fs, path::PathBuf, process::ExitCode};

pub type Values = Map<String, Value>;
pub type Sections = Vec<(String, Values)>;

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

pub fn status(values: &Map<String, Value>, field: &str) -> &'static str {
    let Some(path) = values
        .get(field)
        .and_then(Value::as_str)
        .filter(|path| !path.is_empty())
    else {
        return "not_configured";
    };
    if expand(path).is_file() {
        "present"
    } else {
        "missing"
    }
}

fn config_path(global: &[String]) -> (String, PathBuf) {
    let requested = option(global, "--config-file")
        .or_else(|| env::var("OCI_CLI_CONFIG_FILE").ok())
        .unwrap_or_else(|| "~/.oci/config".into());
    let mut path = expand(&requested);
    if requested == "~/.oci/config" && !path.is_file() {
        if let Ok(alternate) = env::var("OCI_CONFIG_FILE") {
            if !alternate.is_empty() {
                path = expand(&alternate);
                return (path.to_string_lossy().into_owned(), path);
            }
        }
        if let Some(home) = env::var_os("HOME") {
            let fallback = PathBuf::from(home).join(".oraclebmc/config");
            if fallback.is_file() {
                path = fallback;
            }
        }
    }
    (path.to_string_lossy().into_owned(), path)
}

pub fn load_config(global: &[String]) -> Result<(String, Values, Sections), String> {
    let (display_path, path) = config_path(global);
    let text =
        fs::read_to_string(&path).map_err(|_| format!("Config file not found: {display_path}"))?;
    let (defaults, sections) = parse(&text)
        .map_err(|error| format!("Could not read config file {display_path}: {error}"))?;
    Ok((display_path, defaults, sections))
}

pub fn parse(text: &str) -> Result<(Values, Sections), String> {
    let mut defaults = Map::new();
    let mut sections: Vec<(String, Map<String, Value>)> = Vec::new();
    let mut current: Option<String> = None;
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        if let Some(header) = line
            .strip_prefix('[')
            .and_then(|value| value.strip_suffix(']'))
        {
            let name = header.trim().to_owned();
            if name != "DEFAULT" {
                if sections.iter().any(|(existing, _)| existing == &name) {
                    return Err(format!(
                        "DuplicateSectionError: section {name:?} already exists"
                    ));
                }
                sections.push((name.clone(), Map::new()));
            }
            current = Some(name);
            continue;
        }
        let Some(section) = current.as_deref() else {
            return Err(format!("MissingSectionHeaderError: line {}", index + 1));
        };
        let delimiter = line
            .find('=')
            .or_else(|| line.find(':'))
            .ok_or_else(|| format!("ParsingError: line {}", index + 1))?;
        let key = line[..delimiter].trim().to_ascii_lowercase();
        if key.is_empty() {
            return Err(format!("ParsingError: line {}", index + 1));
        }
        let value = Value::String(line[delimiter + 1..].trim().to_owned());
        let target = if section == "DEFAULT" {
            &mut defaults
        } else {
            &mut sections
                .iter_mut()
                .find(|(name, _)| name == section)
                .unwrap()
                .1
        };
        if target.insert(key.clone(), value).is_some() {
            return Err(format!("DuplicateOptionError: option {key:?}"));
        }
    }
    Ok((defaults, sections))
}

pub fn merged(defaults: &Values, own: &Values) -> Values {
    let mut values = defaults.clone();
    values.extend(own.clone());
    values
}

fn profile(name: &str, active: bool, config_path: &str, values: &Values) -> Value {
    let str_value = |key: &str| {
        values
            .get(key)
            .filter(|value| !value.is_null())
            .cloned()
            .unwrap_or(Value::Null)
    };
    let auth = if values
        .get("security_token_file")
        .and_then(Value::as_str)
        .is_some_and(|value| !value.is_empty())
    {
        "security_token"
    } else if values
        .get("delegation_token_file")
        .and_then(Value::as_str)
        .is_some_and(|value| !value.is_empty())
    {
        "instance_obo_user"
    } else if ["key_file", "fingerprint", "user"].iter().any(|key| {
        values
            .get(*key)
            .and_then(Value::as_str)
            .is_some_and(|value| !value.is_empty())
    }) {
        "api_key"
    } else {
        "unknown"
    };
    json!({
        "name": name,
        "active": active,
        "config-file": config_path,
        "auth-type": auth,
        "region": str_value("region"),
        "tenancy": str_value("tenancy"),
        "user": str_value("user"),
        "fingerprint": str_value("fingerprint"),
        "key-file-status": status(values, "key_file"),
        "security-token-file-status": status(values, "security_token_file"),
        "delegation-token-file-status": status(values, "delegation_token_file")
    })
}

pub fn run(global: &[String], explicit_profile: Option<&str>) -> ExitCode {
    let (display_path, defaults, sections) = match load_config(global) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("ClickException: {error}");
            return ExitCode::FAILURE;
        }
    };
    let active = explicit_profile
        .map(str::to_owned)
        .or_else(|| option(global, "--profile"))
        .or_else(|| env::var("OCI_CLI_PROFILE").ok())
        .unwrap_or_else(|| "DEFAULT".into());
    let mut rows = Vec::new();
    if !defaults.is_empty() {
        rows.push(profile(
            "DEFAULT",
            active == "DEFAULT",
            &display_path,
            &defaults,
        ));
    }
    for (name, own) in sections {
        rows.push(profile(
            &name,
            active == name,
            &display_path,
            &merged(&defaults, &own),
        ));
    }
    let query = option(global, "--query").map(Ok);
    let format = crate::output::Format {
        table: option(global, "--output").as_deref() == Some("table"),
        query,
        raw: global.contains(&"--raw-output".to_owned()),
    };
    let mut output = Vec::new();
    match crate::output::write(&mut output, json!(rows), None, &format) {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn args(path: &std::path::Path) -> Vec<String> {
        vec!["--config-file".into(), path.display().to_string()]
    }

    #[test]
    fn list_profiles_auth_status_and_output_modes() {
        let _lock = crate::env_guard::PROFILE_ENV_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config");
        fs::write(
            &config,
            "# comment\n[DEFAULT]\nregion = us-phoenix-1\nuser = user-id\nfingerprint = aa:bb\nkey_file = Cargo.toml\n[Token]\nsecurity_token_file = token\n[Delegated]\ndelegation_token_file = token\n[Empty]\nunknown = value\n",
        )
        .unwrap();
        assert_eq!(run(&args(&config), Some("Token")), ExitCode::SUCCESS);
        assert_eq!(run(&args(&config), Some("Delegated")), ExitCode::SUCCESS);
        assert_eq!(run(&args(&config), Some("Empty")), ExitCode::SUCCESS);
        let mut table = args(&config);
        table.push("--output".into());
        table.push("table".into());
        assert_eq!(run(&table, None), ExitCode::SUCCESS);
        let mut query = args(&config);
        query.extend(["--query".into(), "[].name".into(), "--raw-output".into()]);
        assert_eq!(run(&query, None), ExitCode::SUCCESS);
        let mut invalid_query = args(&config);
        invalid_query.extend(["--query".into(), "not valid [".into()]);
        assert_eq!(run(&invalid_query, None), ExitCode::FAILURE);
        let malformed = dir.path().join("malformed");
        fs::write(&malformed, "not a config line\n").unwrap();
        assert_eq!(run(&args(&malformed), None), ExitCode::FAILURE);
        let section_only = dir.path().join("section-only");
        fs::write(&section_only, "[Empty]\ncustom=value\n").unwrap();
        assert_eq!(run(&args(&section_only), None), ExitCode::SUCCESS);
        assert_eq!(
            run(&args(&dir.path().join("missing")), None),
            ExitCode::FAILURE
        );
    }

    #[test]
    fn parser_and_path_helpers_cover_valid_and_invalid_configs() {
        let _lock = crate::env_guard::PROFILE_ENV_LOCK.lock().unwrap();
        assert_eq!(
            option(&["--x".into(), "a".into(), "--x".into(), "b".into()], "--x").as_deref(),
            Some("b")
        );
        assert!(expand("relative").ends_with("relative"));
        assert!(expand("~/relative").ends_with("relative"));
        let mut values = Map::new();
        assert_eq!(status(&values, "file"), "not_configured");
        values.insert("file".into(), Value::String(String::new()));
        assert_eq!(status(&values, "file"), "not_configured");
        values.insert("file".into(), Value::String("Cargo.toml".into()));
        assert_eq!(status(&values, "file"), "present");
        values.insert("file".into(), Value::String("missing-file".into()));
        assert_eq!(status(&values, "file"), "missing");
        assert!(parse("[DEFAULT]\nkey=value\n[Lab]\nkey: value\n").is_ok());
        assert!(parse("key=value\n").is_err());
        assert!(parse("[Lab]\na\n").is_err());
        assert!(parse("[Lab]\n=bad\n").is_err());
        assert!(parse("[Lab]\na=1\na=2\n").is_err());
        assert!(parse("[Lab]\na=1\n[Lab]\n").is_err());
        let defaults = parse("[DEFAULT]\na=1\n").unwrap().0;
        let own = parse("[Lab]\nb=2\n").unwrap().1.remove(0).1;
        assert_eq!(merged(&defaults, &own).len(), 2);
    }

    #[test]
    fn config_path_supports_environment_and_legacy_fallbacks() {
        let _lock = crate::env_guard::PROFILE_ENV_LOCK.lock().unwrap();
        let home = tempfile::tempdir().unwrap();
        let alternate = home.path().join("alternate-config");
        fs::write(&alternate, "[Lab]\nregion=us-phoenix-1\n").unwrap();
        let fallback = home.path().join(".oraclebmc/config");
        fs::create_dir_all(fallback.parent().unwrap()).unwrap();
        fs::write(&fallback, "[Lab]\nregion=us-phoenix-1\n").unwrap();
        let env = crate::env_guard::ProfileEnvGuard::new(&[
            "HOME",
            "OCI_CLI_CONFIG_FILE",
            "OCI_CONFIG_FILE",
        ]);
        env.set("HOME", home.path());
        env.set("OCI_CLI_CONFIG_FILE", &alternate);
        env.remove("OCI_CONFIG_FILE");
        assert_eq!(config_path(&[]).1, alternate);
        env.remove("OCI_CLI_CONFIG_FILE");
        env.set("OCI_CONFIG_FILE", home.path().join("alternate-config"));
        assert_eq!(config_path(&[]).1, home.path().join("alternate-config"));
        env.set("OCI_CONFIG_FILE", "");
        assert_eq!(config_path(&[]).1, fallback);
        env.remove("OCI_CONFIG_FILE");
        assert_eq!(config_path(&[]).1, fallback);
        assert!(config_path(&["--config-file".into(), "~/explicit".into()])
            .1
            .ends_with("explicit"));
        let empty_home = tempfile::tempdir().unwrap();
        env.set("HOME", empty_home.path());
        assert_eq!(config_path(&[]).1, empty_home.path().join(".oci/config"));
        env.remove("HOME");
        assert_eq!(config_path(&[]).1, PathBuf::from("~/.oci/config"));
        assert!(expand("~/relative").ends_with("relative"));
    }
}
