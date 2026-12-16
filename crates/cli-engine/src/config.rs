use crate::Result;
use std::{collections::HashMap, env, fs, path::PathBuf};
pub fn expand(path: &str) -> Result<PathBuf> {
    if let Some(relative) = path.strip_prefix("~/") {
        return Ok(PathBuf::from(env::var("HOME")?).join(relative));
    }
    Ok(path.into())
}

fn profile(text: &str, name: &str, path: &std::path::Path) -> Result<HashMap<String, String>> {
    let mut defaults = HashMap::new();
    let mut selected = HashMap::new();
    let mut section = "";
    let mut found = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with(['#', ';']) || line.is_empty() {
            continue;
        }
        if let Some(header) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = header.trim();
            found |= section == name;
        } else if section == name || section == "DEFAULT" {
            let (key, value) = line.split_once('=').ok_or("invalid config entry")?;
            let values = if section == name {
                &mut selected
            } else {
                &mut defaults
            };
            values.insert(key.trim().to_owned(), value.trim().to_owned());
        }
    }
    if !found {
        return Err(format!("ERROR: Profile '{name}' not found in config file {} For more info about config file and how to get required information, see https://docs.oracle.com/en-us/iaas/Content/API/Concepts/sdkconfig.htm",path.display()).into());
    }
    defaults.extend(selected);
    Ok(defaults)
}

pub fn load(
    config: Option<String>,
    profile: Option<String>,
    has_region: bool,
    pkcs11: bool,
) -> Result<(PathBuf, HashMap<String, String>)> {
    let mut overrides = HashMap::new();
    for (key, name) in [
        ("user", "OCI_CLI_USER"),
        ("tenancy", "OCI_CLI_TENANCY"),
        ("fingerprint", "OCI_CLI_FINGERPRINT"),
        ("key_file", "OCI_CLI_KEY_FILE"),
        ("key_content", "OCI_CLI_KEY_CONTENT"),
        ("pass_phrase", "OCI_CLI_PASSPHRASE"),
        ("delegation_token_file", "OCI_CLI_DELEGATION_TOKEN_FILE"),
        ("security_token_file", "OCI_CLI_SECURITY_TOKEN_FILE"),
    ] {
        if let Ok(value) = env::var(name) {
            overrides.insert(key.to_owned(), value);
        }
    }
    // The CLI skips profile loading when the environment alone is sufficient.
    let complete = has_region
        && overrides.contains_key("user")
        && overrides.contains_key("tenancy")
        && (pkcs11
            || (overrides.contains_key("fingerprint")
                && (overrides.contains_key("key_file") || overrides.contains_key("key_content"))));
    if complete {
        let path = config
            .or_else(|| env::var("OCI_CLI_CONFIG_FILE").ok())
            .unwrap_or_else(|| "~/.oci/config".into());
        return Ok((expand(&path).unwrap_or_else(|_| path.into()), overrides));
    }
    let (path, mut values) = load_file(config, profile)?;
    values.extend(overrides);
    Ok((path, values))
}

fn load_file(
    config: Option<String>,
    profile_name: Option<String>,
) -> Result<(PathBuf, HashMap<String, String>)> {
    const DEFAULT_PATH: &str = "~/.oci/config";
    let config = config
        .filter(|p| p != DEFAULT_PATH)
        .or_else(|| env::var("OCI_CLI_CONFIG_FILE").ok());
    let name = profile_name;
    let path = expand(config.as_deref().unwrap_or(DEFAULT_PATH))?;
    let mut selected = path.clone();
    if config.is_none() && !path.is_file() {
        let home = path.ancestors().nth(2).unwrap_or(&path);
        if let Some(alternate) = env::var("OCI_CONFIG_FILE").ok().filter(|s| !s.is_empty()) {
            selected = match alternate.strip_prefix("~/") {
                Some(relative) => home.join(relative),
                None => alternate.into(),
            };
        } else {
            let legacy = home.join(".oraclebmc/config");
            if legacy.is_file() {
                selected = legacy;
            }
        }
    }
    warn_permissions(&selected);
    let text = match fs::read_to_string(&selected) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            print!("ERROR: Could not find config file at {}\nDo you want to create a new config file? [Y/n]: ",path.display());
            return Err("Abort: ".into());
        }
        Err(error) => return Err(error.into()),
    };
    profile(&text, name.as_deref().unwrap_or("DEFAULT"), &path).map(|values| (selected, values))
}

pub fn warn_permissions(path: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if env::var("OCI_CLI_SUPPRESS_FILE_PERMISSIONS_WARNING").as_deref() == Ok("True") {
            return;
        }
        if let Ok(meta) = fs::symlink_metadata(path) {
            if meta.permissions().mode() & 0o177 != 0 {
                eprintln!("WARNING: Permissions on {0} are too open. \nTo fix this please try executing the following command: \noci setup repair-file-permissions --file {0} \nAlternatively to hide this warning, you may set the environment variable, OCI_CLI_SUPPRESS_FILE_PERMISSIONS_WARNING: \nexport OCI_CLI_SUPPRESS_FILE_PERMISSIONS_WARNING=True\n",path.display());
            }
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// Profile names accepted in config files and session directories.
pub fn valid_profile(name: &str) -> bool {
    !matches!(name, "" | "." | "..")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-@".contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    #[test]
    fn invalid_entry() {
        assert!(profile("[DEFAULT]\ninvalid", "DEFAULT", Path::new("config")).is_err());
    }
    #[test]
    fn inherits_default_config_and_overrides_values() {
        let text = "# profile\n[DEFAULT]\nuser = first\nregion = us-ashburn-1\n[other]\nuser=second\nkey_file=~/a=b\n";
        let config = profile(text, "other", Path::new("config")).unwrap();
        assert_eq!(config["region"], "us-ashburn-1");
        assert_eq!(config["user"], "second");
        assert_eq!(config["key_file"], "~/a=b");
        assert!(profile(text, "missing", Path::new("config")).is_err());
    }
}
