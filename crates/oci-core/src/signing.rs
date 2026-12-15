use crate::Result;
use base64::{engine::general_purpose::STANDARD, Engine};
use ring::{
    rand::SystemRandom,
    signature::{RsaKeyPair, RSA_PKCS1_SHA256},
};

pub trait SigningKey: Send {
    fn signature(&self, message: &str) -> Result<String>;
}

impl SigningKey for RsaKeyPair {
    fn signature(&self, message: &str) -> Result<String> {
        let key = self;
        encode_signature(key.public().modulus_len(), &|signature| {
            key.sign(
                &RSA_PKCS1_SHA256,
                &SystemRandom::new(),
                message.as_bytes(),
                signature,
            )
        })
    }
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
    pub host: Option<&'a str>,
    pub delegated: Option<&'a str>,
    pub target: &'a str,
    pub method: &'a str,
    pub content_type: &'a str,
    pub body: Option<&'a [u8]>,
}

pub fn sign_request(
    key: &dyn SigningKey,
    key_id: &str,
    request: Request<'_>,
) -> Result<(String, Option<String>)> {
    if key_id.contains(['"', '\r', '\n']) {
        return Err("invalid signing key identifier".into());
    }
    let Request {
        date,
        host,
        delegated,
        target,
        method,
        body,
        content_type,
    } = request;
    let method = method.to_ascii_lowercase();
    let mut message = format!("date: {date}\n(request-target): {method} {target}");
    let mut headers = String::from("date (request-target)");
    if let Some(host) = host {
        message.push_str(&format!("\nhost: {host}"));
        headers.push_str(" host");
    }
    if let Some(token) = delegated {
        message.push_str(&format!("\nopc-obo-token: {token}"));
        headers.push_str(" opc-obo-token");
    }
    let digest = body.map(|body| {
        let hash = STANDARD.encode(ring::digest::digest(&ring::digest::SHA256, body));
        headers.push_str(" content-length content-type x-content-sha256");
        message.push_str(&format!(
            "\ncontent-length: {}\ncontent-type: {content_type}\nx-content-sha256: {hash}",
            body.len()
        ));
        hash
    });
    key.signature(&message).map(|signature|(
        format!(
            r#"Signature version="1",keyId="{key_id}",algorithm="rsa-sha256",headers="{headers}",signature="{signature}""#
        ),
        digest,
    ))
}
#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{KeyPair, UnparsedPublicKey, RSA_PKCS1_2048_8192_SHA256};
    use rsa::pkcs8::EncodePrivateKey;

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

    #[test]
    fn temporary_rsa_signature_verifies_with_public_key() {
        let key = rsa::RsaPrivateKey::new(&mut rand::rngs::OsRng, 2048).unwrap();
        let pair = RsaKeyPair::from_pkcs8(key.to_pkcs8_der().unwrap().as_bytes()).unwrap();
        let encoded = SigningKey::signature(&pair, "known message").unwrap();
        let signature = STANDARD.decode(encoded).unwrap();
        assert_eq!(signature.len(), 256);
        UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, pair.public_key().as_ref())
            .verify(b"known message", &signature)
            .unwrap();
    }
}

#[cfg(test)]
mod recording_tests {
    use super::*;
    use std::cell::RefCell;

    struct RecordingKey {
        messages: RefCell<Vec<String>>,
        outcome: std::result::Result<String, String>,
    }

    impl RecordingKey {
        fn ok() -> Self {
            Self {
                messages: RefCell::new(Vec::new()),
                outcome: Ok("c2ln".into()),
            }
        }
        fn failing() -> Self {
            Self {
                messages: RefCell::new(Vec::new()),
                outcome: Err("synthetic signer failure".into()),
            }
        }
        fn calls(&self) -> usize {
            self.messages.borrow().len()
        }
        fn message(&self) -> String {
            self.messages.borrow()[0].clone()
        }
    }

    impl SigningKey for RecordingKey {
        fn signature(&self, message: &str) -> Result<String> {
            self.messages.borrow_mut().push(message.to_owned());
            match &self.outcome {
                Ok(signature) => Ok(signature.clone()),
                Err(error) => Err(error.clone().into()),
            }
        }
    }

    const DATE: &str = "Tue, 15 Dec 2026 18:00:00 GMT";

    #[test]
    fn ordinary_service_request_contract() {
        let key = RecordingKey::ok();
        let (authorization, digest) = sign_request(
            &key,
            "ocid1.tenancy.oc1..aaa/ocid1.user.oc1..bbb/aa:bb",
            Request {
                date: DATE,
                host: Some("identity.eu-amsterdam-1.oci.oraclecloud.com:443"),
                delegated: None,
                target: "/20160918/regions?limit=2",
                method: "GET",
                content_type: "application/json",
                body: None,
            },
        )
        .unwrap();
        assert_eq!(key.calls(), 1);
        assert_eq!(
            key.message(),
            "date: Tue, 15 Dec 2026 18:00:00 GMT\n\
             (request-target): get /20160918/regions?limit=2\n\
             host: identity.eu-amsterdam-1.oci.oraclecloud.com:443"
        );
        assert!(!key.message().ends_with('\n'));
        assert_eq!(digest, None);
        assert_eq!(
            authorization,
            "Signature version=\"1\",keyId=\"ocid1.tenancy.oc1..aaa/ocid1.user.oc1..bbb/aa:bb\",\
             algorithm=\"rsa-sha256\",headers=\"date (request-target) host\",signature=\"c2ln\""
        );
    }

    #[test]
    fn delegated_request_with_body_contract() {
        let key = RecordingKey::ok();
        let (authorization, digest) = sign_request(
            &key,
            "tenancy/user/fingerprint",
            Request {
                date: DATE,
                host: Some("objectstorage.eu-amsterdam-1.oraclecloud.com"),
                delegated: Some("synthetic-delegation-token"),
                target: "/n/ns/b/bucket/o/object",
                method: "PUT",
                content_type: "text/plain",
                body: Some(b"hello"),
            },
        )
        .unwrap();
        assert_eq!(
            key.message(),
            "date: Tue, 15 Dec 2026 18:00:00 GMT\n\
             (request-target): put /n/ns/b/bucket/o/object\n\
             host: objectstorage.eu-amsterdam-1.oraclecloud.com\n\
             opc-obo-token: synthetic-delegation-token\n\
             content-length: 5\n\
             content-type: text/plain\n\
             x-content-sha256: LPJNul+wow4m6DsqxbninhsWHlwfp0JecwQzYpOLmCQ="
        );
        assert_eq!(
            digest.as_deref(),
            Some("LPJNul+wow4m6DsqxbninhsWHlwfp0JecwQzYpOLmCQ=")
        );
        assert_eq!(
            authorization,
            "Signature version=\"1\",keyId=\"tenancy/user/fingerprint\",\
             algorithm=\"rsa-sha256\",headers=\"date (request-target) host opc-obo-token \
             content-length content-type x-content-sha256\",signature=\"c2ln\""
        );
    }

    #[test]
    fn hostless_federation_request_contract() {
        let key = RecordingKey::ok();
        let (authorization, digest) = sign_request(
            &key,
            "ocid1.tenancy.oc1..aaa/fed-x509/AA:BB",
            Request {
                date: DATE,
                host: None,
                delegated: None,
                target: "/v1/x509",
                method: "POST",
                content_type: "application/json",
                body: Some(b"{}"),
            },
        )
        .unwrap();
        assert_eq!(
            key.message(),
            "date: Tue, 15 Dec 2026 18:00:00 GMT\n\
             (request-target): post /v1/x509\n\
             content-length: 2\n\
             content-type: application/json\n\
             x-content-sha256: RBNvo1WzZ4oRRq0W9+hknpT7T8If536DEMBg9hyq/4o="
        );
        assert_eq!(
            digest.as_deref(),
            Some("RBNvo1WzZ4oRRq0W9+hknpT7T8If536DEMBg9hyq/4o=")
        );
        assert_eq!(
            authorization,
            "Signature version=\"1\",keyId=\"ocid1.tenancy.oc1..aaa/fed-x509/AA:BB\",\
             algorithm=\"rsa-sha256\",headers=\"date (request-target) content-length \
             content-type x-content-sha256\",signature=\"c2ln\""
        );
    }

    #[test]
    fn absent_and_present_empty_bodies_differ() {
        let absent = RecordingKey::ok();
        let (_, digest) = sign_request(
            &absent,
            "id",
            Request {
                date: DATE,
                host: None,
                delegated: None,
                target: "/",
                method: "DELETE",
                content_type: "application/json",
                body: None,
            },
        )
        .unwrap();
        assert_eq!(digest, None);
        assert_eq!(
            absent.message(),
            "date: Tue, 15 Dec 2026 18:00:00 GMT\n(request-target): delete /"
        );

        let empty = RecordingKey::ok();
        let (authorization, digest) = sign_request(
            &empty,
            "id",
            Request {
                date: DATE,
                host: None,
                delegated: None,
                target: "/",
                method: "DELETE",
                content_type: "application/json",
                body: Some(b""),
            },
        )
        .unwrap();
        assert_eq!(
            digest.as_deref(),
            Some("47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=")
        );
        assert_eq!(
            empty.message(),
            "date: Tue, 15 Dec 2026 18:00:00 GMT\n\
             (request-target): delete /\n\
             content-length: 0\n\
             content-type: application/json\n\
             x-content-sha256: 47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU="
        );
        assert!(authorization.contains(
            "headers=\"date (request-target) content-length content-type x-content-sha256\""
        ));
    }

    #[test]
    fn forbidden_key_identifiers_fail_before_signing() {
        for id in ["bad\"id", "bad\rid", "bad\nid"] {
            let key = RecordingKey::ok();
            let error = sign_request(
                &key,
                id,
                Request {
                    date: DATE,
                    host: None,
                    delegated: None,
                    target: "/",
                    method: "GET",
                    content_type: "application/json",
                    body: None,
                },
            )
            .unwrap_err();
            assert_eq!(error.to_string(), "invalid signing key identifier");
            assert_eq!(key.calls(), 0, "signer must not be called for {id:?}");
        }
    }

    #[test]
    fn signer_failure_propagates_once() {
        let key = RecordingKey::failing();
        let error = sign_request(
            &key,
            "id",
            Request {
                date: DATE,
                host: Some("example.com"),
                delegated: None,
                target: "/",
                method: "GET",
                content_type: "application/json",
                body: Some(b"hello"),
            },
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "synthetic signer failure");
        assert_eq!(key.calls(), 1);
    }
}

#[cfg(test)]
mod federation_tests {
    use super::*;
    use ring::signature::{KeyPair, UnparsedPublicKey, RSA_PKCS1_2048_8192_SHA256};
    use rsa::pkcs8::EncodePrivateKey;

    #[test]
    fn federation_signatures_omit_host_and_cover_the_body() {
        let key = rsa::RsaPrivateKey::new(&mut rand::rngs::OsRng, 2048).unwrap();
        let pair = RsaKeyPair::from_pkcs8(key.to_pkcs8_der().unwrap().as_bytes()).unwrap();
        for id in ["valid", "bad\n"] {
            let signed = sign_request(
                &pair,
                id,
                Request {
                    date: "test",
                    target: "/",
                    method: "GET",
                    content_type: "application/json",
                    body: None,
                    host: Some("localhost"),
                    delegated: None,
                },
            );
            assert_eq!(signed.is_ok(), id == "valid");
        }
        let req = Request {
            date: "test",
            target: "/v1/x509",
            host: None,
            delegated: None,
            method: "POST",
            content_type: "application/json",
            body: Some(b"{}"),
        };
        let (authorization, digest) = sign_request(&pair, "test/fed-x509/id", req).unwrap();
        assert!(authorization.contains(
            "headers=\"date (request-target) content-length content-type x-content-sha256\""
        ));
        let encoded = authorization
            .split("signature=\"")
            .nth(1)
            .unwrap()
            .trim_end_matches('"');
        let message=format!("date: test\n(request-target): post /v1/x509\ncontent-length: 2\ncontent-type: application/json\nx-content-sha256: {}",digest.unwrap());
        UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, pair.public_key().as_ref())
            .verify(message.as_bytes(), &STANDARD.decode(encoded).unwrap())
            .unwrap();
    }
}

#[cfg(test)]
mod multibyte_tests {
    use super::*;

    #[test]
    fn multibyte_body_uses_byte_length_and_digest() {
        struct FixedKey;
        impl SigningKey for FixedKey {
            fn signature(&self, message: &str) -> Result<String> {
                assert!(message.contains("content-length: 6\n"));
                assert!(message
                    .ends_with("x-content-sha256: PEhZHY0JikU49eAT389AbpSOrE0yd7EL9hTildYGgXk="));
                Ok("c2ln".into())
            }
        }
        let (_, digest) = sign_request(
            &FixedKey,
            "id",
            Request {
                date: "Tue, 15 Dec 2026 18:00:00 GMT",
                host: None,
                delegated: None,
                target: "/",
                method: "POST",
                content_type: "text/plain; charset=utf-8",
                body: Some("héllo".as_bytes()),
            },
        )
        .unwrap();
        assert_eq!(
            digest.as_deref(),
            Some("PEhZHY0JikU49eAT389AbpSOrE0yd7EL9hTildYGgXk=")
        );
    }
}
