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
    if !MODES.contains(&mode.as_str()) {
        eprintln!("roci: invalid authentication mode {mode}");
        return Err(ExitCode::from(3));
    }
    Ok(mode)
}

pub fn session(
    config: &std::collections::HashMap<String, String>,
) -> crate::Result<Option<String>> {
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
            .and_then(|token| valid_id(token.trim()))
    })
}

pub fn token_id(token: &str) -> crate::Result<String> {
    valid_id(token).and_then(|id| id.ok_or_else(|| "Expired security token".into()))
}

fn valid_id(token: &str) -> crate::Result<Option<String>> {
    use roci_oci_core::token::{IdentityError, SigningIdentity};
    match roci_oci_core::token::signing_identity(token, || {
        let now: chrono::DateTime<chrono::Utc> = std::time::SystemTime::now().into();
        now.timestamp()
    }) {
        Ok(SigningIdentity::Valid(id)) => Ok(Some(id)),
        Ok(SigningIdentity::Expired) => Ok(None),
        Err(IdentityError::InvalidExpiry) => Err("KeyError: 'exp'".into()),
        Err(IdentityError::Decode(error)) => Err(decode_message(error).into()),
    }
}

fn decode_message(error: roci_oci_core::token::DecodeError) -> &'static str {
    use roci_oci_core::token::DecodeError;
    match error {
        DecodeError::Segments => "DecodeError: Not enough segments",
        DecodeError::PayloadEncoding => "DecodeError: Invalid payload padding",
        DecodeError::PayloadJson => "DecodeError: Invalid payload string",
        DecodeError::InvalidEncoding => "DecodeError: Invalid token encoding",
    }
}

pub fn delegation(
    config: Option<String>,
    profile: Option<String>,
) -> crate::Result<zeroize::Zeroizing<String>> {
    let (_, values) = crate::config::load(config, profile, false, false)?;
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
    let claims = roci_oci_core::token::request_claims(token).map_err(decode_message)?;
    Ok(claims)
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};

    fn token(exp: i64) -> String {
        format!(
            "e30.{}.YWJj",
            URL_SAFE_NO_PAD.encode(format!("{{\"exp\":{exp}}}"))
        )
    }

    #[test]
    fn direct_expiry_is_an_error_and_never_a_renewal_option() {
        assert_eq!(
            token_id(&token(0)).unwrap_err().to_string(),
            "Expired security token"
        );
        assert_eq!(
            valid_id(&token(0)).unwrap(),
            None,
            "profile path keeps the empty option for renewal"
        );
        let valid = token(4102444800);
        assert_eq!(token_id(&valid).unwrap(), format!("ST${valid}"));
        assert_eq!(
            token_id("malformed").unwrap_err().to_string(),
            "DecodeError: Not enough segments"
        );
    }

    #[test]
    fn profile_file_errors_are_unchanged() {
        let config = std::collections::HashMap::from([(
            "security_token_file".to_string(),
            "/nonexistent/roci-token".to_string(),
        )]);
        assert!(session(&config)
            .unwrap_err()
            .to_string()
            .contains("does not exist"));
        let empty = std::collections::HashMap::new();
        assert!(session(&empty)
            .unwrap_err()
            .to_string()
            .contains("must be specified"));
    }
}
