use crate::Result;
use base64::{engine::general_purpose::STANDARD, Engine};
use ring::{
    rand::SystemRandom,
    signature::{RsaKeyPair, RSA_PKCS1_SHA256},
};
use rustls_pki_types::{pem::PemObject, PrivateKeyDer};
use std::path::PathBuf;
const BAD_PASSWORD: &str =
    "The provided key is not a private key, or the provided passphrase is incorrect.";

fn password(
    configured: Option<&str>,
    prompt: fn(&'static str) -> std::io::Result<String>,
) -> Result<String> {
    if let Some(pass) = configured {
        return Ok(pass.to_owned());
    }
    prompt("Private key passphrase:").map_err(|_| "Private key passphrase:EOFError: ".into())
}

fn decrypt_pkcs8(pem: &str, password: &str) -> Result<RsaKeyPair> {
    let (_, der) = pkcs8::der::SecretDocument::from_pem(pem).map_err(|_| BAD_PASSWORD)?;
    let encrypted =
        pkcs8::EncryptedPrivateKeyInfo::try_from(der.as_bytes()).map_err(|_| BAD_PASSWORD)?;
    let plain = encrypted.decrypt(password).map_err(|_| BAD_PASSWORD)?;
    RsaKeyPair::from_pkcs8(plain.as_bytes()).map_err(|_| BAD_PASSWORD.into())
}

fn load(path: PathBuf, pass: Option<&str>) -> Result<RsaKeyPair> {
    crate::config::warn_permissions(&path);
    let text = std::fs::read_to_string(path)?;
    let text = text.trim().trim_end_matches("OCI_API_KEY").trim();
    if text.starts_with("-----BEGIN ENCRYPTED PRIVATE KEY-----") {
        return password(pass, rpassword::prompt_password).and_then(|p| decrypt_pkcs8(text, &p));
    }
    let pem = PrivateKeyDer::from_pem_slice(text.as_bytes())?;
    let key = match pem {
        PrivateKeyDer::Pkcs1(key) => RsaKeyPair::from_der(key.secret_pkcs1_der()),
        PrivateKeyDer::Pkcs8(key) => RsaKeyPair::from_pkcs8(key.secret_pkcs8_der()),
        _ => return Err("expected an RSA private key".into()),
    }
    .map_err(|_| "invalid RSA private key")?;
    Ok(key)
}

fn sign(key: RsaKeyPair, message: &str) -> Result<String> {
    encode_signature(key.public().modulus_len(), &|signature| {
        key.sign(
            &RSA_PKCS1_SHA256,
            &SystemRandom::new(),
            message.as_bytes(),
            signature,
        )
    })
}

fn encode_signature(
    length: usize,
    sign: &dyn Fn(&mut [u8]) -> std::result::Result<(), ring::error::Unspecified>,
) -> Result<String> {
    let mut signature = vec![0; length];
    sign(&mut signature).map_err(|_| "RSA signing failed")?;
    Ok(STANDARD.encode(signature))
}

pub fn sign_get(
    key_path: PathBuf,
    pass: Option<&str>,
    key_id: &str,
    date: &str,
    host: &str,
    target: &str,
) -> Result<String> {
    let message = format!("date: {date}\n(request-target): get {target}\nhost: {host}");
    sign(load(key_path, pass)?, &message).map(|signature|format!(
        r#"Signature version="1",keyId="{key_id}",algorithm="rsa-sha256",headers="date (request-target) host",signature="{signature}""#
    ))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prompt_when_unconfigured() {
        assert_eq!(
            password(Some("stored"), rpassword::prompt_password).unwrap(),
            "stored"
        );
        assert_eq!(password(None, |_| Ok("typed".into())).unwrap(), "typed");
        assert!(password(None, |_| Err(std::io::ErrorKind::UnexpectedEof.into())).is_err());
    }

    #[test]
    fn signature_is_base64_encoded() {
        let encoded = encode_signature(3, &|buf| {
            buf.copy_from_slice(b"abc");
            Ok(())
        })
        .unwrap();
        assert_eq!(encoded, "YWJj");
    }

    #[test]
    fn failed_signer_never_returns_a_partial_signature() {
        let error = encode_signature(256, &|buffer| {
            buffer[0] = 1;
            Err(ring::error::Unspecified)
        })
        .unwrap_err();
        assert_eq!(error.to_string(), "RSA signing failed");
    }
}
