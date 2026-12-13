use std::process::ExitCode;

const MODES: &[&str] = &[
    "api_key",
    "instance_principal",
    "security_token",
    "instance_obo_user",
    "resource_principal",
    "oke_workload_identity",
    "pkcs11",
];

pub fn select(
    flag: Option<String>,
    rc: &crate::rc::RcFile,
    path: &str,
) -> Result<String, ExitCode> {
    let mode = if let Some(value) = flag {
        if !MODES.contains(&value.as_str()) {
            eprintln!("Usage: oci [OPTIONS] [COMMAND] [ARGS]...\n\nError: Invalid value for '--auth': '{value}' is not one of '{}'.",MODES.join("', '"));
            return Err(ExitCode::from(2));
        }
        value
    } else if let Ok(value) = std::env::var("OCI_CLI_AUTH") {
        if !MODES.contains(&value.as_str()) {
            return Err(crate::parameters::Failure::Usage(format!("Usage: oci [OPTIONS] [COMMAND] [ARGS]...\n\nError: Invalid value for OCI_CLI_AUTH: invalid choice: {value}. (choose from {})",MODES.join(", "))).report());
        }
        value
    } else {
        rc.value(path, &["auth".to_owned()])
            .unwrap_or("api_key")
            .to_owned()
    };
    if mode != "api_key" {
        eprintln!("roci: authentication mode {mode} is not implemented yet");
        return Err(ExitCode::from(3));
    }
    Ok(mode)
}
