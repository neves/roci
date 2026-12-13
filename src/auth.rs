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
    if !matches!(
        mode.as_str(),
        "api_key"
            | "security_token"
            | "instance_principal"
            | "instance_obo_user"
            | "resource_principal"
            | "oke_workload_identity"
    ) {
        eprintln!("roci: authentication mode {mode} is not implemented yet");
        return Err(ExitCode::from(3));
    }
    Ok(mode)
}

pub fn session(config: &std::collections::HashMap<String, String>) -> crate::Result<String> {
    let Some(file) = config.get("security_token_file").filter(|s| !s.is_empty()) else {
        return Err("ERROR: Config value for 'security_token_file' must be specified when using --auth security_token".into());
    };
    crate::config::expand(file).and_then(|path| {
        if !path.exists() {
            return Err(format!(
                "ERROR: File specified by 'security_token_file' does not exist: {}",
                path.display()
            )
            .into());
        }
        crate::config::warn_permissions(&path);
        std::fs::read_to_string(path)
            .map_err(Into::into)
            .and_then(|token| token_id(token.trim()))
    })
}

pub fn token_id(token: &str) -> crate::Result<String> {
    let claims = claims(token)?;
    let exp = claims["exp"].as_i64().ok_or("KeyError: 'exp'")?;
    let now: chrono::DateTime<chrono::Utc> = std::time::SystemTime::now().into();
    if now.timestamp() > exp {
        print!("ERROR: This CLI session has expired, so it cannot currently be used to run commands\nDo you want to re-authenticate your CLI session profile? [Y/n]: ");
        return Err("Abort: ".into());
    }
    Ok(format!("ST${token}"))
}

pub fn delegation(
    config: Option<String>,
    profile: Option<String>,
) -> crate::Result<zeroize::Zeroizing<String>> {
    let values = crate::config::load(config, profile)?;
    let path = values
        .get("delegation_token_file")
        .ok_or("ERROR: Please specify the location of the delegation_token_file in the config.")?;
    crate::config::expand(path).and_then(|file| {
        if !file.exists() {
            return Err(format!(
                "ERROR: delegation_token_file not found at {}",
                file.display()
            )
            .into());
        }
        let token = zeroize::Zeroizing::new(
            std::fs::read_to_string(file).map_err(|e| format!("ERROR: {e}"))?,
        );
        if token.trim().contains(['\r', '\n']) {
            return Err("ERROR: invalid delegation token".into());
        }
        Ok(token)
    })
}

pub fn claims(token: &str) -> crate::Result<serde_json::Value> {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    let segments: Vec<_> = token.split('.').collect();
    let [_, payload, _] = segments.as_slice() else {
        return Err("DecodeError: Not enough segments".into());
    };
    let bytes = URL_SAFE_NO_PAD
        .decode(payload)
        .map_err(|_| "DecodeError: Invalid payload padding")?;
    let claims: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|_| "DecodeError: Invalid payload string")?;
    if !token
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
    {
        return Err("DecodeError: Invalid token encoding".into());
    }
    Ok(claims)
}
