use crate::Result;
use base64::{engine::general_purpose::STANDARD, Engine};
use ring::{
    rand::SystemRandom,
    signature::{RsaKeyPair, RSA_PKCS1_SHA256},
};
use rustls_pki_types::{pem::PemObject, PrivateKeyDer};
use std::path::PathBuf;
fn sign(path: PathBuf, message: &str) -> Result<String> {
    crate::config::warn_permissions(&path);
    let pem = PrivateKeyDer::from_pem_file(path)?;
    let key = match pem {
        PrivateKeyDer::Pkcs1(key) => RsaKeyPair::from_der(key.secret_pkcs1_der()),
        PrivateKeyDer::Pkcs8(key) => RsaKeyPair::from_pkcs8(key.secret_pkcs8_der()),
        _ => return Err("expected an RSA private key".into()),
    }
    .map_err(|_| "invalid RSA private key")?;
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
    key_id: &str,
    date: &str,
    host: &str,
    target: &str,
) -> Result<String> {
    let message = format!("date: {date}\n(request-target): get {target}\nhost: {host}");
    let signature = sign(key_path, &message)?;
    Ok(format!(
        r#"Signature version="1",keyId="{key_id}",algorithm="rsa-sha256",headers="date (request-target) host",signature="{signature}""#
    ))
}
#[cfg(test)]
mod tests {
    use super::*;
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
