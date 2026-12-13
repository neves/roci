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

// Traditional OpenSSL PEM uses EVP_BytesToKey with MD5 and the first
// eight IV bytes as salt. This is only for reading existing RSA keys.
fn decrypt_legacy(pem: &str, password: &str) -> Result<RsaKeyPair> {
    use aes::cipher::{block_padding::Pkcs7, BlockDecryptMut, KeyIvInit};
    use md5::{Digest, Md5};
    use zeroize::Zeroizing;
    let mut lines = pem.lines().skip(2);
    let hex = lines
        .next()
        .and_then(|line| line.strip_prefix("DEK-Info: AES-256-CBC,"))
        .filter(|iv| iv.len() == 32)
        .ok_or(BAD_PASSWORD)?;
    let iv = u128::from_str_radix(hex, 16)
        .map_err(|_| BAD_PASSWORD)?
        .to_be_bytes();
    let data = lines
        .take_while(|line| !line.starts_with("-----END"))
        .collect::<String>();
    let mut ciphertext = Zeroizing::new(STANDARD.decode(data).map_err(|_| BAD_PASSWORD)?);
    let mut key = Zeroizing::new([0u8; 32]);
    let digest = |previous: &[u8]| {
        Md5::new()
            .chain_update(previous)
            .chain_update(password.as_bytes())
            .chain_update(&iv[..8])
            .finalize()
    };
    let first = digest(&[]);
    key[..16].copy_from_slice(&first);
    key[16..].copy_from_slice(&digest(&first));
    let cipher = cbc::Decryptor::<aes::Aes256>::new((&*key).into(), (&iv).into());
    cipher
        .decrypt_padded_mut::<Pkcs7>(&mut ciphertext)
        .ok()
        .and_then(|der| RsaKeyPair::from_der(der).ok())
        .ok_or_else(|| BAD_PASSWORD.into())
}

pub fn load(path: PathBuf, pass: Option<&str>) -> Result<RsaKeyPair> {
    crate::config::warn_permissions(&path);
    let text = zeroize::Zeroizing::new(std::fs::read_to_string(path)?);
    let text = text.trim().trim_end_matches("OCI_API_KEY").trim();
    if text.starts_with("-----BEGIN ENCRYPTED PRIVATE KEY-----") {
        return password(pass, rpassword::prompt_password).and_then(|p| decrypt_pkcs8(text, &p));
    }
    if text.lines().nth(1) == Some("Proc-Type: 4,ENCRYPTED") {
        return password(pass, rpassword::prompt_password).and_then(|p| decrypt_legacy(text, &p));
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

fn sign(key: &RsaKeyPair, message: &str) -> Result<String> {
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

pub struct Request<'a> {
    pub date: &'a str,
    pub host: &'a str,
    pub target: &'a str,
    pub method: &'a str,
    pub body: Option<&'a str>,
}

pub fn sign_request(
    key: &RsaKeyPair,
    key_id: &str,
    request: Request<'_>,
) -> Result<(String, Option<String>)> {
    if key_id.contains(['"', '\r', '\n']) {
        return Err("invalid signing key identifier".into());
    }
    let Request {
        date,
        host,
        target,
        method,
        body,
    } = request;
    let method = method.to_ascii_lowercase();
    let mut message = format!("date: {date}\n(request-target): {method} {target}\nhost: {host}");
    let mut headers = String::from("date (request-target) host");
    let digest = body.map(|body| {
        let hash = STANDARD.encode(ring::digest::digest(&ring::digest::SHA256, body.as_bytes()));
        headers.push_str(" content-length content-type x-content-sha256");
        message.push_str(&format!(
            "\ncontent-length: {}\ncontent-type: application/json\nx-content-sha256: {hash}",
            body.len()
        ));
        hash
    });
    sign(key,&message).map(|signature|(
        format!(
            r#"Signature version="1",keyId="{key_id}",algorithm="rsa-sha256",headers="{headers}",signature="{signature}""#
        ),
        digest,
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
