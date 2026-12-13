use crate::{instance::Identity, Result};
use std::{env, fs, path::Path};
use zeroize::Zeroizing;

fn source(value: String) -> Result<Zeroizing<String>> {
    if Path::new(&value).is_absolute() {
        return fs::read_to_string(value)
            .map(Zeroizing::new)
            .map_err(Into::into);
    }
    Ok(Zeroizing::new(value))
}

fn required(name: &str, reason: &str) -> Result<Zeroizing<String>> {
    env::var(name).map_err(|_|format!("ValueError: {reason} Resource principals authentication can only be used in certain OCI services. Please check that the OCI service you're running this code from supports Resource principals. See https://docs.oracle.com/en-us/iaas/Content/API/Concepts/sdk_authentication_methods.htm#sdk_authentication_methods_resource_principal for more info.").into()).and_then(source)
}

pub fn acquire() -> Result<Identity> {
    match env::var("OCI_RESOURCE_PRINCIPAL_VERSION") {
        Ok(version) if version == "2.2" => {}
        Ok(version) => {
            return Err(
                format!("OSError: Unsupported OCI_RESOURCE_PRINCIPAL_VERSION: {version}").into(),
            )
        }
        Err(_) => return Err("OSError: OCI_RESOURCE_PRINCIPAL_VERSION is not defined".into()),
    }
    let token = required(
        "OCI_RESOURCE_PRINCIPAL_RPST",
        "session_token was not provided",
    )?;
    let pem = required(
        "OCI_RESOURCE_PRINCIPAL_PRIVATE_PEM",
        "private_key must be provided",
    )?;
    let pass = env::var("OCI_RESOURCE_PRINCIPAL_PRIVATE_PEM_PASSPHRASE")
        .ok()
        .map(source)
        .transpose()?;
    let key=crate::signer::parse(&pem,pass.as_ref().map(|s|s.as_str())).map_err(|_|"InvalidPrivateKey: The provided key is not a private key, or the provided passphrase is incorrect.")?;
    let key_id = crate::auth::token_id(token.trim())?;
    Ok(Identity {
        key_id,
        key,
        region: env::var("OCI_RESOURCE_PRINCIPAL_REGION").unwrap_or_default(),
    })
}
