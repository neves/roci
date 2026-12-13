use std::{collections::HashMap, env, fs};

#[derive(Default)]
pub struct RcFile {
    sections: HashMap<String, HashMap<String, String>>,
}

impl RcFile {
    pub fn load(explicit: Option<String>) -> Self {
        const DEFAULT: &str = "~/.oci/oci_cli_rc";
        let files = [
            Some(explicit.unwrap_or_else(|| DEFAULT.into())),
            env::var("OCI_CLI_RC_FILE").ok(),
            Some(DEFAULT.into()),
            Some("~/.oci/cli-defaults".into()),
        ];
        let mut rc = Self::default();
        if let Some(text) = files
            .into_iter()
            .flatten()
            .find_map(|file| fs::read_to_string(crate::config::expand(&file).ok()?).ok())
        {
            let mut section = String::new();
            for line in text.lines().map(str::trim) {
                if line.is_empty() || line.starts_with(['#', ';']) {
                    continue;
                }
                if let Some(header) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                    section = header.to_owned();
                } else if let Some((key, value)) = line.split_once(['=', ':']) {
                    rc.sections
                        .entry(section.clone())
                        .or_default()
                        .insert(key.trim().to_lowercase(), value.trim().to_owned());
                }
            }
        }
        rc
    }
    pub fn profile(&self, explicit: Option<String>) -> Option<String> {
        explicit
            .or_else(|| env::var("OCI_CLI_PROFILE").ok())
            .or_else(|| {
                self.sections
                    .get("OCI_CLI_SETTINGS")?
                    .get("default_profile")
                    .cloned()
            })
    }
}
