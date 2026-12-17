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
use std::{fs::File, path::Path, process::ExitCode};

const USAGE: &str = "\
Usage: roci doctor [--profile NAME] [--config-file PATH] [--region REGION] [--auth TYPE]

Diagnose local OCI configuration and authentication setup without
contacting OCI. Reuses the `profile diagnose` checks for the
effective profile, config discovery, referenced files and auth
inputs, and prints concise findings with remediation. No credential
values are displayed, no authentication is attempted, no network
requests are made and no configuration is written.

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
            for (field, path) in &diagnosis.referenced_files {
                if Path::new(path).is_file() && File::open(path).is_err() {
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

/// Entry point from the executable. `args` are the words after
/// `doctor`; global options were already extracted by the parser
/// scan, so any remaining word is a usage error in this ticket.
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
    if !args.is_empty() {
        eprint!("{USAGE}");
        return ExitCode::from(2);
    }
    let report = report(global, explicit_profile);
    print!("{}", render_human(&report));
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
}
