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
    profile_name: Option<String>,
) -> Result<HashMap<String, String>> {
    const DEFAULT_PATH: &str = "~/.oci/config";
    let config = config
        .filter(|p| p != DEFAULT_PATH)
        .or_else(|| env::var("OCI_CLI_CONFIG_FILE").ok());
    let name = profile_name.or_else(|| env::var("OCI_CLI_PROFILE").ok());
    let path = expand(config.as_deref().unwrap_or(DEFAULT_PATH))?;
    let text = fs::read_to_string(&path)?;
    profile(&text, name.as_deref().unwrap_or("DEFAULT"), &path)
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
