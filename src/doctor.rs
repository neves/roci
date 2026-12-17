//! `roci doctor`: a local extension command, registered separately
//! from the pinned OCI routes (like `roci update`). It renders the
//! shared profile diagnosis (`profile diagnose` checks) as concise
//! findings with remediation. It displays no credential values,
//! attempts no authentication, makes no network requests and writes
//! no configuration.
//!
//! Exit status: 0 when the status is `ok` or `warning`, 1 when any
//! finding has `error` severity (including an unreadable config
//! file), 2 for usage errors.

use crate::profile_diagnose::{self, Finding};
use serde_json::{json, Map, Value};
use std::{fs::File, io::Write, path::Path, process::ExitCode};

const USAGE: &str = "\
Usage: roci doctor [--json] [--profile NAME] [--config-file PATH] [--region REGION] [--auth TYPE]

Diagnose local OCI configuration and authentication setup without
contacting OCI. Reuses the `profile diagnose` checks for the
effective profile, config discovery, referenced files and auth
inputs, and prints concise findings with remediation. No credential
values are displayed, no authentication is attempted, no network
requests are made and no configuration is written.

With --json (or --output json) stdout carries only one JSON
document: status, profile, config-file, region, effective-region,
auth-type, effective-auth-type and findings in check order, each
with severity, code, message, action and, when applicable, field
and path. Human output is the default and is unchanged.

Exit status: 0 = ok or warning, 1 = error findings (including an
unreadable config file), 2 = usage error.
";

/// One doctor finding: a diagnosis finding plus its remediation.
pub struct DoctorFinding {
    pub severity: &'static str,
    pub code: &'static str,
    pub message: String,
    pub field: Option<String>,
    pub path: Option<String>,
    pub action: &'static str,
}

/// The doctor report: safe context plus findings in check order.
pub struct Report {
    pub status: &'static str,
    pub profile: String,
    pub config_file: Option<String>,
    pub region: Option<String>,
    pub effective_region: Option<String>,
    pub auth_type: &'static str,
    pub effective_auth_type: String,
    pub findings: Vec<DoctorFinding>,
}

impl Report {
    pub fn exit_code(&self) -> ExitCode {
        if self.status == "error" {
            ExitCode::FAILURE
        } else {
            ExitCode::SUCCESS
        }
    }
}

/// Remediation for each stable finding code.
fn action(code: &str) -> &'static str {
    match code {
        "config_not_found" => {
            "Create the config file (for example with `roci setup config`) or point --config-file or OCI_CLI_CONFIG_FILE at an existing file."
        }
        "config_unreadable" => {
            "Fix the config file syntax at the reported section or line, then rerun `roci doctor`."
        }
        "config_path_fallback_used" => {
            "No action needed; move the config to ~/.oci/config to use the default path."
        }
        "missing_profile" => {
            "Add a section for this profile to the config file, or select an existing profile with --profile."
        }
        "unknown_auth_type" => {
            "Add the fields for one auth type (API key: user, tenancy, fingerprint, key_file; or a token file), or select one with --auth."
        }
        "missing_required_field" => {
            "Set the named field in the profile, or select the auth type the profile is configured for with --auth."
        }
        "region_missing" => {
            "Set region in the profile, or provide --region or OCI_CLI_REGION."
        }
        "missing_credential_file" => {
            "Restore the referenced file, or update the profile field to point at an existing file."
        }
        "credential_file_unreadable" => {
            "Make the referenced file readable by the user running roci, or update the profile field to point at a readable file."
        }
        "ambiguous_auth_config" => {
            "Keep only the fields for one auth type in the profile so the effective auth type is unambiguous."
        }
        "region_overridden_by_env" => {
            "No action needed if the override is intended; unset OCI_CLI_REGION to use the profile region."
        }
        "auth_overridden_by_env" => {
            "Unset OCI_CLI_AUTH to use the profile auth type, or keep it if the override is intended."
        }
        _ => "Review the finding and correct the local configuration, then rerun `roci doctor`.",
    }
}

/// True when the file's permission bits grant read to nobody. A
/// metadata error is not this signal; the open attempt reports it.
#[cfg(unix)]
fn has_no_read_bits(path: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|metadata| metadata.permissions().mode() & 0o444 == 0)
}

#[cfg(not(unix))]
fn has_no_read_bits(_path: &str) -> bool {
    false
}

fn doctor_finding(finding: Finding) -> DoctorFinding {
    DoctorFinding {
        severity: finding.severity,
        code: finding.code,
        message: finding.message,
        field: finding.field,
        path: finding.path,
        action: action(finding.code),
    }
}

/// Build the report from the shared diagnosis. A config file that
/// cannot be loaded becomes a single error finding instead of the
/// `profile diagnose` ClickException, so doctor always explains.
pub fn report(global: &[String], explicit_profile: Option<&str>) -> Report {
    match profile_diagnose::diagnose(global, explicit_profile) {
        Ok(mut diagnosis) => {
            // Doctor-only check: a referenced file that exists but
            // cannot be opened. Opening reads no credential material.
            // Permission bits are checked too: a mode with no read
            // bits is a misconfiguration even where the effective
            // uid (root) could still open the file. Both signals are
            // always evaluated (bitwise `|`), so neither masks the
            // other.
            for (field, path) in &diagnosis.referenced_files {
                if Path::new(path).is_file() && (File::open(path).is_err() | has_no_read_bits(path))
                {
                    diagnosis.findings.push(Finding {
                        severity: "error",
                        code: "credential_file_unreadable",
                        message: format!(
                            "Profile '{}' references {field} that exists but cannot be read: {path}.",
                            diagnosis.profile
                        ),
                        field: Some(field.clone()),
                        path: Some(path.clone()),
                    });
                }
            }
            diagnosis.refresh_status();
            Report {
                status: diagnosis.status,
                profile: diagnosis.profile,
                config_file: Some(diagnosis.config_file),
                region: diagnosis.region,
                effective_region: diagnosis.effective_region,
                auth_type: diagnosis.auth_type,
                effective_auth_type: diagnosis.effective_auth_type,
                findings: diagnosis.findings.into_iter().map(doctor_finding).collect(),
            }
        }
        Err(error) => {
            let code = if error.starts_with("Config file not found") {
                "config_not_found"
            } else {
                "config_unreadable"
            };
            Report {
                status: "error",
                profile: profile_diagnose::effective_profile_name(global, explicit_profile),
                config_file: None,
                region: None,
                effective_region: None,
                auth_type: "unknown",
                effective_auth_type: "unknown".into(),
                findings: vec![DoctorFinding {
                    severity: "error",
                    code,
                    message: error,
                    field: None,
                    path: None,
                    action: action(code),
                }],
            }
        }
    }
}

fn safe(text: &str) -> String {
    roci_cli_engine::redact::redact(text)
}

fn shown(value: &Option<String>) -> String {
    value.as_deref().map_or_else(|| "(none)".into(), safe)
}

/// Concise human rendering. Deterministic: context lines in fixed
/// order, findings in check order. Every interpolated value passes
/// through credential redaction.
pub fn render_human(report: &Report) -> String {
    let mut out = format!(
        "roci doctor: {}\nprofile: {}\nconfig file: {}\nregion: {}\neffective region: {}\nauth type: {}\neffective auth type: {}\n",
        report.status,
        safe(&report.profile),
        shown(&report.config_file),
        shown(&report.region),
        shown(&report.effective_region),
        report.auth_type,
        safe(&report.effective_auth_type),
    );
    if report.findings.is_empty() {
        out.push_str("findings: none\n");
    } else {
        out.push_str("findings:\n");
        for finding in &report.findings {
            out.push_str(&format!(
                "- {} {}: {}\n  action: {}\n",
                finding.severity,
                finding.code,
                safe(&finding.message),
                finding.action
            ));
            if let Some(field) = &finding.field {
                out.push_str(&format!("  field: {}\n", safe(field)));
            }
            if let Some(path) = &finding.path {
                out.push_str(&format!("  path: {}\n", safe(path)));
            }
        }
    }
    out
}

fn safe_value(value: &Option<String>) -> Value {
    value
        .as_deref()
        .map_or(Value::Null, |text| json!(safe(text)))
}

/// Machine-readable rendering of the same report: stable finding
/// codes/severities, safe (redacted) context, message and action,
/// findings in deterministic check order. Serialization or write
/// failure is an error, never a healthy-looking result.
pub fn write_json(report: &Report, out: &mut dyn Write) -> Result<(), String> {
    let findings: Vec<Value> = report
        .findings
        .iter()
        .map(|finding| {
            let mut item = Map::new();
            item.insert("severity".into(), json!(finding.severity));
            item.insert("code".into(), json!(finding.code));
            item.insert("message".into(), json!(safe(&finding.message)));
            item.insert("action".into(), json!(finding.action));
            if let Some(field) = &finding.field {
                item.insert("field".into(), json!(safe(field)));
            }
            if let Some(path) = &finding.path {
                item.insert("path".into(), json!(safe(path)));
            }
            Value::Object(item)
        })
        .collect();
    let document = json!({
        "status": report.status,
        "profile": safe(&report.profile),
        "config-file": safe_value(&report.config_file),
        "region": safe_value(&report.region),
        "effective-region": safe_value(&report.effective_region),
        "auth-type": report.auth_type,
        "effective-auth-type": safe(&report.effective_auth_type),
        "findings": findings,
    });
    // The document holds only plain JSON values, so serialization
    // cannot fail; if it ever did, panicking before any stdout
    // write still cannot be mistaken for a healthy result.
    let text = serde_json::to_string_pretty(&document).expect("doctor document serializes");
    writeln!(out, "{text}")
        .and_then(|()| out.flush())
        .map_err(|error| format!("could not write doctor result as JSON: {error}"))
}

/// Entry point from the executable. `args` are the words after
/// `doctor`; global options were already extracted by the parser
/// scan, so the only remaining accepted word is `--json`.
pub fn run(
    global: &[String],
    explicit_profile: Option<&str>,
    args: &[String],
    help: bool,
) -> ExitCode {
    if help {
        print!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let output = global
        .windows(2)
        .filter(|pair| pair[0] == "--output")
        .map(|pair| pair[1].as_str())
        .next_back();
    if args.iter().any(|arg| arg != "--json") || output == Some("table") {
        eprint!("{USAGE}");
        return ExitCode::from(2);
    }
    let report = report(global, explicit_profile);
    if !args.is_empty() || output == Some("json") {
        // Stdout carries only the JSON document; a formatting or
        // write failure goes to stderr and exits 1, never healthy.
        if let Err(error) = write_json(&report, &mut std::io::stdout().lock()) {
            eprintln!("roci doctor: {error}");
            return ExitCode::FAILURE;
        }
    } else {
        print!("{}", render_human(&report));
    }
    report.exit_code()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_code_has_specific_remediation() {
        for code in [
            "config_not_found",
            "config_unreadable",
            "config_path_fallback_used",
            "missing_profile",
            "unknown_auth_type",
            "missing_required_field",
            "region_missing",
            "missing_credential_file",
            "credential_file_unreadable",
            "ambiguous_auth_config",
            "region_overridden_by_env",
            "auth_overridden_by_env",
        ] {
            assert!(!action(code).starts_with("Review the finding"), "{code}");
        }
        assert!(action("some_future_code").starts_with("Review the finding"));
    }

    #[test]
    fn human_rendering_is_deterministic_and_redacted() {
        let report = Report {
            status: "error",
            profile: "Lab".into(),
            config_file: None,
            region: None,
            effective_region: Some("us-phoenix-1".into()),
            auth_type: "unknown",
            effective_auth_type: "api_key".into(),
            findings: vec![DoctorFinding {
                severity: "error",
                code: "missing_credential_file",
                message: "key pass_phrase=DOCTOR-SECRET missing".into(),
                field: Some("key_file".into()),
                path: Some("/tmp/pass_phrase=DOCTOR-SECRET".into()),
                action: action("missing_credential_file"),
            }],
        };
        let rendered = render_human(&report);
        assert_eq!(rendered, render_human(&report));
        assert!(!rendered.contains("DOCTOR-SECRET"), "{rendered}");
        assert!(rendered.contains("config file: (none)"));
        assert!(rendered.contains("field: key_file"));
        assert_eq!(report.exit_code(), ExitCode::FAILURE);
        let healthy = Report {
            status: "warning",
            findings: Vec::new(),
            ..report
        };
        assert!(render_human(&healthy).contains("findings: none"));
        assert_eq!(healthy.exit_code(), ExitCode::SUCCESS);
    }

    struct FailingWriter;
    impl Write for FailingWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::Error::other("flush failed"))
        }
    }

    #[test]
    fn json_rendering_escapes_redacts_and_reports_write_failure() {
        let report = Report {
            status: "error",
            profile: "La\"b\\c".into(),
            config_file: Some("/tmp/config".into()),
            region: None,
            effective_region: None,
            auth_type: "unknown",
            effective_auth_type: "api_key".into(),
            findings: vec![DoctorFinding {
                severity: "error",
                code: "missing_credential_file",
                message: "pass_phrase=DOCTOR-SECRET".into(),
                field: Some("key_file".into()),
                path: Some("/tmp/pass_phrase=DOCTOR-SECRET".into()),
                action: action("missing_credential_file"),
            }],
        };
        let mut out = Vec::new();
        write_json(&report, &mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(!text.contains("DOCTOR-SECRET"), "{text}");
        let parsed: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed["profile"], "La\"b\\c");
        assert_eq!(parsed["config-file"], "/tmp/config");
        assert!(parsed["region"].is_null());
        assert_eq!(parsed["findings"][0]["code"], "missing_credential_file");
        assert_eq!(parsed["findings"][0]["field"], "key_file");
        // A formatting/write failure is an error, not a healthy result.
        assert!(write_json(&report, &mut FailingWriter).is_err());
    }
}
