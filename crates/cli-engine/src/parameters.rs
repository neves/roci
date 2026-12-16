use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
pub type Values = BTreeMap<String, Vec<String>>;
use roci_command_data::PARAMETERS as SERVICES;
pub const TIP:&str="For OCI CLI commands and parameters suggestion, auto completion and other useful features, try the Interactive mode by typing `oci -i`.";

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Param {
    pub name: String,
    pub flags: Vec<String>,
    pub flag: bool,
    pub required: bool,
    pub multiple: bool,
    pub choices: Vec<String>,
    #[serde(rename = "type")]
    pub kind: String,
    min: Option<i64>,
    max: Option<i64>,
    range: String,
}

fn load(data: &[u8]) -> HashMap<String, Vec<Param>> {
    let decoded = miniz_oxide::inflate::decompress_to_vec_zlib(data).expect("parameter archive");
    serde_json::from_slice(&decoded).expect("embedded option metadata")
}

pub fn for_leaf(path: &str) -> Vec<Param> {
    let root = path.split(' ').next().unwrap();
    let i = SERVICES
        .binary_search_by_key(&root, |(name, _)| *name)
        .unwrap();
    load(SERVICES[i].1).remove(path).unwrap()
}

#[derive(Debug)]
pub enum Failure {
    Usage(String),
    Missing(String),
}
impl Failure {
    pub fn report(self) -> std::process::ExitCode {
        match self {
            Self::Usage(message) => {
                println!("{message}\n\n{TIP}");
                std::process::ExitCode::from(2)
            }
            Self::Missing(message) => {
                eprintln!("{message}");
                std::process::ExitCode::FAILURE
            }
        }
    }
}

pub fn image_transfer(path: &str) -> bool {
    path.starts_with("compute image import ") || path.starts_with("compute image export ")
}

pub fn log_analytics_group_by_id(path: &str) -> bool {
    matches!(
        path,
        "log-analytics log-group change-compartment"
            | "log-analytics log-group delete"
            | "log-analytics log-group get"
            | "log-analytics log-group update"
    )
}

pub const OS_MANAGEMENT_ANALYTICS: &str = "os-management-hub managed-instance summarize-analytics";

pub fn parse(
    path: &str,
    display: &str,
    rc: &crate::rc::RcFile,
    mut args: impl Iterator<Item = String>,
    help: bool,
    transfer_namespace: bool,
) -> Result<Values, Failure> {
    let mut params = for_leaf(path);
    if path == "compute instance list-vnics" {
        // The pinned CLI's final command processor adds this shortcut
        // after the parameter capture the embedded data comes from.
        for param in &mut params {
            if param.name == "compartment_id" {
                param.flags.push("-c".into());
            }
        }
    }
    for param in &mut params {
        rc.aliases(&mut param.flags);
    }
    let mut values = Values::new();
    let usage = if path == OS_MANAGEMENT_ANALYTICS {
        let help = crate::help::lookup(path).expect("embedded analytics help");
        let (usage, _) = help.split_once("\n\n").expect("embedded analytics usage");
        format!("{}\n\nError:", usage.replacen(path, display, 1))
    } else {
        format!("Usage: oci {display} [OPTIONS]\n\nError:")
    };
    // Click defers unexpected positional arguments until option parsing
    // and value conversion have had their chance to fail, and reports
    // all of them together.
    let mut extra: Vec<String> = Vec::new();
    while let Some(arg) = args.next() {
        let mut parts = arg.splitn(2, '=');
        let flag = parts.next().unwrap();
        let inline = parts.next();
        let Some(param) = params.iter().find(|p| p.flags.iter().any(|s| s == flag)) else {
            if !flag.starts_with('-') {
                extra.push(arg);
                continue;
            }
            let mut msg = format!("{usage} No such option '{flag}'.");
            if let Some(tip) = suggest(flag, &params) {
                msg.push_str(&format!(" Did you mean '{tip}'?"));
            }
            return Err(Failure::Usage(msg));
        };
        let raw = if param.flag {
            if inline.is_some() {
                return Err(Failure::Usage(format!(
                    "Error: Option '{flag}' does not take a value."
                )));
            }
            "true".to_owned()
        } else {
            inline
                .map(str::to_owned)
                .or_else(|| args.next())
                .ok_or_else(|| {
                    Failure::Usage(format!("Error: Option '{flag}' requires an argument."))
                })?
        };
        let bucket = values.entry(param.name.clone()).or_default();
        if !param.multiple {
            bucket.clear();
        }
        bucket.push(raw);
    }
    if help {
        return Ok(values);
    }
    if let Some(input) = values.get("from_json") {
        let value = crate::input::json("from-json", &input[0])?;
        if !(value.is_object()
            || value.is_null()
            || value == false
            || value == 0
            || value == ""
            || value.as_array().is_some_and(Vec::is_empty))
        {
            return Err(Failure::Missing(
                "We expect a JSON object to be provided to --from-json".into(),
            ));
        }
        crate::input::merge(&value, &params, &mut values);
    }
    let mut missing = vec![];
    for param in &params {
        if !values.contains_key(&param.name) {
            if let Some(raw) = rc.value(display, &param.flags) {
                let items = if param.multiple {
                    raw.lines().map(str::to_owned).collect()
                } else {
                    vec![raw.to_owned()]
                };
                values.insert(param.name.clone(), items);
            }
        }
        let Some(items) = values.get_mut(&param.name) else {
            let infer_namespace = path.starts_with("os ")
                && matches!(param.name.as_str(), "namespace" | "namespace_name");
            if param.required && !infer_namespace {
                let flag = if image_transfer(path) || path == "os object list" {
                    param
                        .flags
                        .iter()
                        .find(|flag| flag.starts_with("--"))
                        .unwrap()
                } else {
                    &param.flags[0]
                };
                missing.push(flag.as_str());
            }
            continue;
        };
        for value in items {
            if (param.name == "namespace_name" || (param.name == "namespace" && transfer_namespace))
                && !log_analytics_group_by_id(path)
                && !matches!(
                    path,
                    "os object list-object-versions" | "os object reencrypt" | "os object copy"
                )
                && (value.is_empty()
                    || value
                        .bytes()
                        .any(|c| !(c.is_ascii_alphanumeric() || b"_-./".contains(&c))))
            {
                let names = param.flags.join("' / '");
                return Err(Failure::Usage(format!("{usage} Invalid value for '{names}': must contain only letters, digits, underscores, hyphens, forward slashes and periods")));
            }
            let invalid = |reason: String| {
                Failure::Usage(format!(
                    "{usage} Invalid value for '{}': {reason}",
                    param.flags[0]
                ))
            };
            match param.kind.as_str() {
                "datetime" => *value = crate::datetime::convert(value).map_err(invalid)?,
                "integer" | "integer range" => {
                    let number = value
                        .trim()
                        .parse::<i64>()
                        .map_err(|_| invalid(format!("'{value}' is not a valid integer.")))?;
                    if number < param.min.unwrap_or(i64::MIN)
                        || number > param.max.unwrap_or(i64::MAX)
                    {
                        return Err(invalid(format!(
                            "{number} is not in the range {}.",
                            param.range
                        )));
                    }
                    *value = number.to_string();
                }
                "float" => {
                    let number = value
                        .trim()
                        .parse::<f64>()
                        .map_err(|_| invalid(format!("'{value}' is not a valid float.")))?;
                    *value = number.to_string();
                }
                "boolean" => {
                    *value = match value.trim().to_ascii_lowercase().as_str() {
                        "1"|"t"|"true"|"y"|"yes"|"on" => "true",
                        ""|"0"|"f"|"false"|"n"|"no"|"off" => "false",
                        _ => return Err(invalid(format!("'{value}' is not a valid boolean. Recognized values: , 0, 1, f, false, n, no, off, on, t, true, y, yes"))),
                    }.to_owned();
                }
                _ => {}
            }
            if !param.choices.is_empty() {
                *value = param
                    .choices
                    .iter()
                    .find(|c| c.eq_ignore_ascii_case(value))
                    .ok_or_else(|| {
                        invalid(format!(
                            "invalid choice: {value}. (choose from {})",
                            param.choices.join(", ")
                        ))
                    })?
                    .clone();
            }
        }
    }
    if !extra.is_empty() {
        let noun = if extra.len() == 1 {
            "argument"
        } else {
            "arguments"
        };
        return Err(Failure::Usage(format!(
            "{usage} Got unexpected extra {noun} ({})",
            extra.join(" ")
        )));
    }
    if !missing.is_empty() {
        return Err(Failure::Missing(format!(
            "{usage} Missing option(s) {}.",
            missing.join(", ")
        )));
    }
    if path.starts_with("compute image import ") {
        // Use the callback's field names for JSON errors and read each file once.
        for tag in ["defined_tags", "freeform_tags"] {
            if let Some(raw) = values.get_mut(tag) {
                raw[0] = crate::input::json(tag, &raw[0])?.to_string();
            }
        }
    }
    Ok(values)
}

// Click suggests close names. Count matching contiguous blocks recursively.
fn matches(a: &[u8], b: &[u8]) -> usize {
    let mut best = (0, 0, 0);
    for (i, x) in a.iter().enumerate() {
        for (j, y) in b.iter().enumerate() {
            if x != y {
                continue;
            }
            let n = a[i..]
                .iter()
                .zip(&b[j..])
                .take_while(|(l, r)| l == r)
                .count();
            if n > best.0 {
                best = (n, i, j);
            }
        }
    }
    let (n, i, j) = best;
    if n == 0 {
        0
    } else {
        n + matches(&a[..i], &b[..j]) + matches(&a[i + n..], &b[j + n..])
    }
}

fn suggest<'a>(name: &str, params: &'a [Param]) -> Option<&'a str> {
    suggest_word(
        name,
        params
            .iter()
            .flat_map(|p| p.flags.iter().map(String::as_str)),
    )
}

/// Click's close-match suggestion: the candidate with the highest
/// difflib-style ratio, when it reaches 0.6.
pub(crate) fn suggest_word<'a>(
    name: &str,
    candidates: impl Iterator<Item = &'a str>,
) -> Option<&'a str> {
    candidates
        .map(|candidate| {
            let score = 200 * matches(name.as_bytes(), candidate.as_bytes())
                / (name.len() + candidate.len());
            (score, candidate)
        })
        .filter(|(score, _)| *score >= 60)
        .max()
        .map(|(_, s)| s)
}

pub fn deployment(create: bool, values: &mut Values) -> Result<(), &'static str> {
    if create && !values.contains_key("deployment_name") {
        return Err("Usage: oci goldengate deployment create [OPTIONS]\n\nError: Missing option(s) --deployment-name.");
    }
    let credentials = ["admin_username", "password_secret_id", "admin_password"];
    match values.get("credential_store").map(|v| v[0].as_str()) {
        None if !create => {
            if values.contains_key("identity_domain_id")
                || credentials.iter().any(|key| values.contains_key(*key))
            {
                return Err("UsageError: --credential-store is required if changing admin username, password secret ID, admin password or identity domain ID.");
            }
        }
        Some("IAM") => {
            if !values.contains_key("identity_domain_id") {
                return Err(
                    "UsageError: --identity-domain-id is required if using IAM credential store.",
                );
            }
            for key in credentials {
                values.remove(key);
            }
        }
        _ => {
            values.remove("identity_domain_id");
            if !values.contains_key("admin_username") {
                return Err("UsageError: --admin-username is required if using GOLDENGATE credential store.");
            }
            if values.contains_key("password_secret_id") {
                values.remove("admin_password");
            } else if !values.contains_key("admin_password") {
                return Err("UsageError: Either --password-secret-id or --admin-password is required if using GOLDENGATE credential store.");
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_leaves_have_option_metadata() {
        let mut paths: std::collections::HashSet<_> =
            include_str!("../../../data/commands.txt").lines().collect();
        for (_, data) in SERVICES {
            for (path, options) in load(data) {
                assert!(paths.remove(path.as_str()));
                for param in options {
                    assert!(!param.flags.is_empty(), "{path}");
                }
            }
        }
        assert!(paths.is_empty());
    }
}
