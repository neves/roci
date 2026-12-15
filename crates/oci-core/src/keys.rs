use crate::Result;
use ring::signature::RsaKeyPair;
use rustls_pki_types::{pem::PemObject, PrivateKeyDer};

/// Decode an unencrypted RSA private key from normalized PEM text.
/// Accepts PKCS#1 and PKCS#8 encodings; other key kinds are rejected.
pub fn plain(text: &str) -> Result<RsaKeyPair> {
    let pem = PrivateKeyDer::from_pem_slice(text.as_bytes())?;
    let key = match pem {
        PrivateKeyDer::Pkcs1(key) => RsaKeyPair::from_der(key.secret_pkcs1_der()),
        PrivateKeyDer::Pkcs8(key) => RsaKeyPair::from_pkcs8(key.secret_pkcs8_der()),
        _ => return Err("expected an RSA private key".into()),
    }
    .map_err(|_| "invalid RSA private key")?;
    Ok(key)
}

/// Failure to decode an encrypted private key. Carries no detail so
/// callers can map every stage to one diagnostic without leaking the
/// password or PEM contents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecryptError;

/// Decode an encrypted PKCS#8 RSA private key from normalized PEM text
/// with an already selected password.
pub fn encrypted_pkcs8(pem: &str, password: &str) -> std::result::Result<RsaKeyPair, DecryptError> {
    let (_, der) = pkcs8::der::SecretDocument::from_pem(pem).map_err(|_| DecryptError)?;
    let encrypted =
        pkcs8::EncryptedPrivateKeyInfo::try_from(der.as_bytes()).map_err(|_| DecryptError)?;
    let plain = encrypted.decrypt(password).map_err(|_| DecryptError)?;
    RsaKeyPair::from_pkcs8(plain.as_bytes()).map_err(|_| DecryptError)
}

// Traditional OpenSSL PEM uses EVP_BytesToKey with MD5 and the first
// eight IV bytes as salt. This is only for reading existing RSA keys.
/// Decode a legacy encrypted RSA private key from normalized PEM text
/// with an already selected password.
pub fn legacy_encrypted(
    pem: &str,
    password: &str,
) -> std::result::Result<RsaKeyPair, DecryptError> {
    use aes::cipher::{block_padding::Pkcs7, BlockDecryptMut, KeyIvInit};
    use base64::{engine::general_purpose::STANDARD, Engine};
    use md5::{Digest, Md5};
    use zeroize::Zeroizing;
    let mut lines = pem.lines().skip(2);
    let hex = lines
        .next()
        .and_then(|line| line.strip_prefix("DEK-Info: AES-256-CBC,"))
        .filter(|iv| iv.len() == 32)
        .ok_or(DecryptError)?;
    let iv = u128::from_str_radix(hex, 16)
        .map_err(|_| DecryptError)?
        .to_be_bytes();
    let data = lines
        .take_while(|line| !line.starts_with("-----END"))
        .collect::<String>();
    let mut ciphertext = Zeroizing::new(STANDARD.decode(data).map_err(|_| DecryptError)?);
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
        .ok_or(DecryptError)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::KeyPair;
    use rsa::{
        pkcs1::EncodeRsaPrivateKey,
        pkcs8::{EncodePrivateKey, LineEnding},
    };

    #[test]
    fn both_plain_encodings_decode_to_the_same_key() {
        let key = rsa::RsaPrivateKey::new(&mut rand::rngs::OsRng, 2048).unwrap();
        let pkcs8 = key.to_pkcs8_pem(LineEnding::LF).unwrap();
        let pkcs1 = key.to_pkcs1_pem(LineEnding::LF).unwrap();
        let from_pkcs8 = plain(&pkcs8).unwrap();
        let from_pkcs1 = plain(&pkcs1).unwrap();
        assert_eq!(
            from_pkcs8.public_key().as_ref(),
            from_pkcs1.public_key().as_ref()
        );
    }

    #[test]
    fn malformed_pem_keeps_original_error() {
        let error = plain("not a key").unwrap_err();
        assert!(!error.to_string().is_empty());
        assert_ne!(error.to_string(), "invalid RSA private key");
        assert_ne!(error.to_string(), "expected an RSA private key");
    }

    #[test]
    fn unsupported_key_kind_is_rejected() {
        // Disposable synthetic EC key.
        let error = plain("-----BEGIN EC PRIVATE KEY-----\nMHcCAQEEIBuWt62PJ8qiqWWyHShr/Z5+gO8S1ZTwQaNllfEnrMZjoAoGCCqGSM49\nAwEHoUQDQgAEjImfgHiWUU28+br3KI0K1Wrxy1fneYagzqN9thpyEgc0xMT2sbdr\n1dRWnpi8Ou0QL9gYr8Df1P/ccsHPdPhABg==\n-----END EC PRIVATE KEY-----").unwrap_err();
        assert_eq!(error.to_string(), "expected an RSA private key");
    }

    #[test]
    fn bad_der_is_rejected_as_invalid_rsa() {
        for label in ["PRIVATE KEY", "RSA PRIVATE KEY"] {
            let pem =
                format!("-----BEGIN {label}-----\nbm90LWRlci1hdC1hbGw=\n-----END {label}-----");
            let error = plain(&pem).unwrap_err();
            assert_eq!(error.to_string(), "invalid RSA private key");
        }
    }
    #[test]
    fn encrypted_pkcs8_decodes_with_selected_password() {
        let key = rsa::RsaPrivateKey::new(&mut rand::rngs::OsRng, 2048).unwrap();
        let pem = key
            .to_pkcs8_encrypted_pem(&mut rand::rngs::OsRng, "secret", LineEnding::LF)
            .unwrap();
        let decoded = encrypted_pkcs8(&pem, "secret").unwrap();
        let plain_pem = key.to_pkcs8_pem(LineEnding::LF).unwrap();
        assert_eq!(
            decoded.public_key().as_ref(),
            plain(&plain_pem).unwrap().public_key().as_ref()
        );
        assert_eq!(encrypted_pkcs8(&pem, "wrong").unwrap_err(), DecryptError);
    }

    #[test]
    fn encrypted_pkcs8_rejects_malformed_envelope() {
        assert_eq!(
            encrypted_pkcs8(
                "-----BEGIN ENCRYPTED PRIVATE KEY-----\ngarbage\n-----END ENCRYPTED PRIVATE KEY-----",
                "secret"
            )
            .unwrap_err(),
            DecryptError
        );
    }

    #[test]
    fn encrypted_pkcs8_rejects_non_rsa_key() {
        // Disposable synthetic encrypted EC key, password "secret".
        assert_eq!(
            encrypted_pkcs8("-----BEGIN ENCRYPTED PRIVATE KEY-----\nMIHsMFcGCSqGSIb3DQEFDTBKMCkGCSqGSIb3DQEFDDAcBAiwGrZtdNEk1QICCAAw\nDAYIKoZIhvcNAgkFADAdBglghkgBZQMEASoEEDjYMhcXh7d6BbQt7FpUwy4EgZB/\n62ihCVxmREV9Arkasfj1J1TRWXa6nxxv8MOm2sB5jOozWb50Iv0FVV856ARCnXkm\n6Wz2RYsSyM+kvP7hT5lx51wW9TP3V4ArB/A3narYLCxk9Jxn78pacYPxoHGrU8Hy\nr8TX4eocSjNiBrqsGerKXtlkvjLHl0MYyj78fSLixBBF2gSSPx6t2sLsYlHIgFo=\n-----END ENCRYPTED PRIVATE KEY-----", "secret").unwrap_err(),
            DecryptError
        );
    }
    // Disposable synthetic legacy key, password "secret", generated
    // with OpenSSL traditional PEM encryption.
    const LEGACY: &str = "-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\nDEK-Info: AES-256-CBC,DFE440D39D71243F4D3D14ACDA8583A3\n\nViJRp8y6iPkJT6K1pTXAO5Mz38sqB62ar2R6Or91pFXApGPIhK/+eV0ELLbpHm4P\npHv2t6UkxO6IcYweDoywZrz24oMawJrLIj9XmPFv32X/fJSeTq4l0s8+C2wygcUc\nrKWPTPhIna4e0wE0ZPQM7OGz9GEOoNFg7pa2mpBNackO/Aps1P4hQ0ujEwYEk4We\nLNA2GxIit+oT/MPyAJlNn6LqUK41V9An1kYlCLkcWz8xbiru+s9knV6LgLEGRlnV\ncpnzi9mOGAZrr4WzMgp6FVmD3HnIZCzaIXLB0BB2sksoVN31JbYxPbl15KpseEGD\nz0Vc9iJ+F5y9L/TBq9EPp+aSG+g5GRPZ8BX4piuto4W+8qTG+1cfdaVawYIoM92W\n4bh7PcSxDaLZVLxWSrVVuKgJLO1glb9gQr/3787XTHYaa9h36WYTKm8edol2s+TQ\njV/lfIAHOvHxojVWcZID0BLysiWuGkelnCEFSL4YD3CseKli7vgXdsBsZe7PCZM4\nKXNThR4Z6q1OFvfkPd1gU28xDPk0fD5Awa1fjhDa2AbylPzpf0E4Co1tiJdy3xBo\nKZlPBuQbRff0xGVlJ7ElukbbjcpXc9mh/sqPqijnZt/RFADHi8oXxRqKiP8YhmuS\nZemApEPENG696a6GopoH5mLHMgBx2FQdM5E8RUwamFHZCGW0vJC/nvBMU1hGz1fi\nkAmc2h7um+dCO9TFiAnSQEwOxjBBsKftoCUXKzxi/yimV1DGyAm0BcF8966XYsKk\n8/S+FepptOvPhwJnWECv3LEyNYnbX0GWReuXTIYbrLBxlfuNixIiUKLlXjoPQhqC\nadxqiUwHmLOwXhE+RI7SlmQgw4QSuax5xThNC/WuoqcHtvRhW9atc49jL7Nr/jwZ\nDuqBH7aR2naMAEK+5QcWpK2GBiQ2CBJIX8Qa+pbcQ6gDEuqpCYwzH5ZpCw04hWUm\ntP9WWaWbp5oyOaHqPA3Kmd/58UMjLFa7XMvA77hIQ7XUCnDkXEdlMFWcGa8WTaVH\n3PcdzfLLHc6Bc3oWu3znkOFfFn0iB2lsX5+ycay5L+soOBUQBNRwzIvifVOQVi6r\nUyFJzSBNOGqD4HoX6cSabMl4tMQx/pPE4pQPLdvETl4oyqq90kpo4qEJodZH9w67\nQK0jQ7KV8gNLTcWkQkjQRiZKgk4P05LSbpVqjB6xmaSauYAtsxzx5xwjTHLMTgy8\nUi3uD/c2XNZx29GfPkg+4zw0hqdjc57C6XO8ipI/W9ys+S3fpIZxKRLjBkrV7zoi\nJm3f+SQjjAe4LAh95O1B/7anWTmLLUPygUgy+FhXaszZEYLzluahI7/P/nx0rbQL\nTqwgf2aUbg+aH9mZoq0b73+1S44tbRhdfkz0zpiKXEE/UJE01u/3Qq9IF3U3Y2aV\nc5XD3/BMb84pJfkc/ZcBCfpvw0b7wcUGuyUbPMUEG8FtB80gj0r2iXFtzixE9bXu\nLBVITvJcqIX+ko6V65VH0n9/TuJ9BQKwQs/pGmuJtdw7cZVn+m3nkuIYD2VPunNw\nlhvKvNmmZcz8/MICmVrHtzB1lfdHT+EQUrrUqgoaLEKemcKdstwPpxs6tAlmWfuW\n-----END RSA PRIVATE KEY-----";
    const LEGACY_PLAIN: &str = "-----BEGIN PRIVATE KEY-----\nMIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQCQrDW/6AbS7Onj\n1du2kzjYsHMY5QASxZcKuISSsjFNWx04pVFnigXXegtRLrjnoPGr6iEh4dgWXrMl\n7lqQP7TcxXXtt8SC39i6+/LvQ46Ofh2qYRC/OZC4HYgGWbANGDWwkbL1hyxPPDWK\nU6gHxSpmooRrrZiCRJYh+/0CJa3L/0pNoMMuai6QXvGuhndr70DtFiVI6LWQdbge\nd3eKqlTsOfQ2wxJgC6MUKg3DhXoNBG+h4D2Vr78lCkwgSCr38xfZag98yQaqmpr4\nBv1EUGVs4KCxRZz8Fju50HIxG3ZyJGck/HNNWFeR7I1wLbpspZaBQC4UL6HUw/97\nsIIr+XLPAgMBAAECggEAAvx+PFcRxpc7v+3RYNQ3jC5R2EwbbRSSQmP+RV9Tds4d\nE4CpTLXXDdRn5cxNGZrprvhgqE5jieXfVNBPiXXtlp3Zo7qM9+NrzRBLIRBuVORA\nwILLnoB8GEQKMF3ExvOelOWtCALUsbedQBzrjwPm4cKt13srdr6FStZLKeXIaWzB\nRKLJJ0hEB+P9zjYFTNH3c7fbzCjQWovkiOfNg8JzTbF3VloCA/O+N7j9b3ooxTJX\nu09kaDgy4fAluG1gojwHdZb/TzPXXQLBz09lQnD6bxg+CJ4uWxvFe0M3gJ5OTPFS\nHKHUetdd3NhZCYkrEjWU8Uf3WIAkHB2ltj62NDRE4QKBgQDLCtEkqCl2ISsES0ai\n2xBki6t0zOzj5p3N8q2eJpQPD80mxwKxFToNt8KKUOAJvNAvMpMyeG6XWWpxhSZU\nRrEYIQvKo6BOIUkHGjvYBDEH4ikIUXuH/yXRvf+wORd852IsLjsPOOJM+xrI+RXg\ni3hK4G1zWAZgMG5GUSu+VVgYJQKBgQC2aArtnNgWuHij2YSAnNFV7jAxdwYEMoBv\nF3A5AC0onZqhQ+WNbg//45gKs6tLzILzN00Y0BUenEWJ9Tp3PSr4TGqqA7V7XXfz\ndM3DQarH9Hx9t9uI3COfm2ZC++mI5h5NhJ5cYicvfPe2e9Kz2ODaTRWGas+EqLIH\nJvTcHVDC4wKBgQCTodXYNX2QKyXABYviti4BLZ0JXEeSngh3ytB6gcp9+RtN6r4G\nTEzd1JNbRtrfua4V40wsEm03FwjSaeIovQ3fYYfVW4wfwwv6YhTJSKLt/H+hUL3l\ncJvrGZ9kXt65LvSu8x52PwIsvxgGsTY7Aq4Ao5Zxm7tnDU/hSPvpdNyNEQKBgFUQ\nkkAbi/6UitZGo29jMpCzYtA+pJSihJjKQnCir2yoiys3wb7CHD4GgqpC/dh8iHkq\nSg8PQzoiQJ/EuD5RTU+8O2YMEr90aHMl/qtXXXCgiMoMSxo5J3fQfdExL8jDIFCg\nT0XgFEwmKFN2zV1IABxuJGKqPxqrnVKOjVR1a2tnAoGALvOoDxA8hLPhG2CfcWAj\nJzDk7YrtNcKzvGAz92JtL9Pq91XenLlKzTXIejNG30kBFO5I4A43hPhj4hUpdnqQ\n7HqjdWpHw/t6qSaAuKa06nwWy3GW3gxd8mnlR1sN8YorLqQrHeEfLYTM2J6fZNBa\ns6FpcAqf13O0Dw5Lub02/jg=\n-----END PRIVATE KEY-----";

    #[test]
    fn legacy_decodes_to_original_key() {
        let decoded = legacy_encrypted(LEGACY, "secret").unwrap();
        assert_eq!(
            decoded.public_key().as_ref(),
            plain(LEGACY_PLAIN).unwrap().public_key().as_ref()
        );
        assert_eq!(legacy_encrypted(LEGACY, "wrong").unwrap_err(), DecryptError);
    }

    #[test]
    fn legacy_rejects_bad_headers_and_iv() {
        let cases = [
            // Unsupported cipher in DEK-Info.
            LEGACY.replace("AES-256-CBC", "AES-128-CBC"),
            // IV too short.
            "-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\nDEK-Info: AES-256-CBC,ABCD\nAAAA\n-----END RSA PRIVATE KEY-----".into(),
            // Non-hex IV of the right length.
            format!(
                "-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\nDEK-Info: AES-256-CBC,{}\nAAAA\n-----END RSA PRIVATE KEY-----",
                "Z".repeat(32)
            ),
            // Missing DEK-Info line entirely.
            "-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\nAAAA\n-----END RSA PRIVATE KEY-----".into(),
        ];
        for case in cases {
            assert_eq!(legacy_encrypted(&case, "secret").unwrap_err(), DecryptError);
        }
    }

    #[test]
    fn legacy_rejects_corrupt_payloads() {
        let header = LEGACY.lines().take(3).collect::<Vec<_>>().join("\n");
        for payload in ["!!!not-base64!!!", "AAAAAAAAAAAAAAAAAAAAAA=="] {
            let pem = format!("{header}\n{payload}\n-----END RSA PRIVATE KEY-----");
            assert_eq!(legacy_encrypted(&pem, "secret").unwrap_err(), DecryptError);
        }
    }

    #[test]
    fn legacy_rejects_bad_der_after_valid_decryption() {
        use aes::cipher::{block_padding::Pkcs7, BlockEncryptMut, KeyIvInit};
        use base64::{engine::general_purpose::STANDARD, Engine};
        use md5::{Digest, Md5};
        // Encrypt non-DER plaintext with the legacy scheme so decryption
        // and unpadding succeed but key parsing must fail.
        let iv = [7u8; 16];
        let digest = |previous: &[u8]| {
            Md5::new()
                .chain_update(previous)
                .chain_update(b"secret")
                .chain_update(&iv[..8])
                .finalize()
        };
        let first = digest(&[]);
        let mut key = [0u8; 32];
        key[..16].copy_from_slice(&first);
        key[16..].copy_from_slice(&digest(&first));
        let mut buffer = [0u8; 32];
        buffer[..7].copy_from_slice(b"not-der");
        let ciphertext = cbc::Encryptor::<aes::Aes256>::new((&key).into(), (&iv).into())
            .encrypt_padded_mut::<Pkcs7>(&mut buffer, 7)
            .unwrap();
        let pem = format!(
            "-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\nDEK-Info: AES-256-CBC,{}\n{}\n-----END RSA PRIVATE KEY-----",
            iv.iter().map(|b| format!("{b:02X}")).collect::<String>(),
            STANDARD.encode(ciphertext)
        );
        assert_eq!(legacy_encrypted(&pem, "secret").unwrap_err(), DecryptError);
    }
}
