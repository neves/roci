use std::{collections::HashMap, env, fs};

#[derive(Default)]
pub struct RcFile {
    location: String,
    defaults: HashMap<String, String>,
    sections: HashMap<String, HashMap<String, String>>,
}

impl RcFile {
    pub fn load(explicit: Option<String>) -> Self {
        const DEFAULT: &str = "~/.oci/oci_cli_rc";
        let mut rc = Self {
            location: explicit.clone().unwrap_or_else(|| DEFAULT.into()),
            ..Self::default()
        };
        let files = [
            Some(explicit.unwrap_or_else(|| DEFAULT.into())),
            env::var("OCI_CLI_RC_FILE").ok(),
            Some(DEFAULT.into()),
            Some("~/.oci/cli-defaults".into()),
        ];
        if let Some(text) = files.into_iter().flatten().find_map(|file| {
            let path = crate::config::expand(&file).ok()?;
            let text = fs::read_to_string(&path).ok()?;
            rc.location = path.display().to_string();
            Some(text)
        }) {
            let mut section = String::new();
            let mut previous = None;
            for raw in text.lines() {
                let line = raw.trim();
                if line.is_empty() || line.starts_with(['#', ';']) {
                    continue;
                }
                if raw.starts_with(char::is_whitespace) {
                    if let Some(value) = previous.as_ref().and_then(|key: &String| {
                        rc.sections.get_mut(&section).unwrap().get_mut(key)
                    }) {
                        value.push('\n');
                        value.push_str(line);
                        continue;
                    }
                }
                previous = None;
                if let Some(header) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                    section = header.to_owned();
                } else if let Some((key, value)) = line.split_once(['=', ':']) {
                    previous = Some(key.trim().to_lowercase());
                    rc.sections
                        .entry(section.clone())
                        .or_default()
                        .insert(key.trim().to_lowercase(), value.trim().to_owned());
                }
            }
        }
        rc
    }
    pub fn query(&self, expression: String) -> Result<String, String> {
        let Some(name) = expression.strip_prefix("query://") else {
            return Ok(expression);
        };
        self.sections.get("OCI_CLI_CANNED_QUERIES").and_then(|queries|queries.get(name)).cloned().ok_or_else(||format!("UsageError: Query {name} is not defined in your OCI CLI configuration file: {}",self.location))
    }

    pub fn select(&mut self, explicit: Option<String>) -> Option<String> {
        let profile = self.profile(explicit);
        let name = profile.as_deref().unwrap_or("DEFAULT");
        if self.sections.contains_key(name) {
            self.defaults = self.sections.get("DEFAULT").cloned().unwrap_or_default();
            self.defaults.extend(self.sections[name].clone());
        }
        profile
    }
    pub fn value(&self, path: &str, flags: &[String]) -> Option<&str> {
        if self.defaults.is_empty() {
            return None;
        }
        let mut parts: Vec<_> = path.split_whitespace().collect();
        loop {
            let prefix = parts.join(".");
            for flag in flags {
                let name = flag.trim_start_matches('-');
                let key = if prefix.is_empty() {
                    name.to_owned()
                } else {
                    format!("{prefix}.{name}")
                };
                if let Some(value) = self.defaults.get(&key) {
                    return Some(value);
                }
            }
            parts.pop()?;
        }
    }
    pub fn setting(&self, name: &str) -> Option<&str> {
        self.defaults
            .get(name)
            .or_else(|| {
                self.sections
                    .get("OCI_CLI_SETTINGS")
                    .and_then(|s| s.get(name))
            })
            .map(String::as_str)
    }

    pub fn aliases(&self, flags: &mut Vec<String>) {
        if let Some(map) = self.sections.get("OCI_CLI_PARAM_ALIASES") {
            for (alias, canonical) in map {
                if alias.starts_with('-') && flags.contains(canonical) {
                    flags.push(alias.clone());
                }
            }
        }
    }
    fn profile(&self, explicit: Option<String>) -> Option<String> {
        explicit
            .or_else(|| env::var("OCI_CLI_PROFILE").ok())
            .or_else(|| {
                self.sections
                    .get("OCI_CLI_SETTINGS")?
                    .get("default_profile")
                    .cloned()
            })
    }
    pub fn command(&self, parent: &str, word: &str) -> String {
        let Some(target) = self
            .sections
            .get("OCI_CLI_COMMAND_ALIASES")
            .and_then(|map| map.get(word))
        else {
            return word.to_owned();
        };
        let replacement = if let Some((prefix, name)) = target.rsplit_once('.') {
            if prefix.replace('.', " ") != parent {
                return word.to_owned();
            }
            name
        } else {
            target
        };
        let path = format!("{parent} {word}");
        if crate::help::lookup(path.trim_start()).is_some() {
            eprintln!("Could not use '{word}' as an alias for '{replacement}' as it belongs to an existing command under '{parent}'");
            return word.to_owned();
        }
        replacement.to_owned()
    }
}
