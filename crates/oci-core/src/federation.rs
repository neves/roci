pub fn certificate(pem: &str) -> Result<String, String> {
    let mut lines = pem.trim().lines();
    if lines.next() != Some("-----BEGIN CERTIFICATE-----") {
        return Err("invalid certificate PEM".into());
    }
    let mut data = String::new();
    for line in lines {
        if line == "-----END CERTIFICATE-----" {
            return Ok(data);
        }
        data.push_str(line.trim());
    }
    Err("unterminated certificate".into())
}

pub fn identity(encoded: &str) -> Result<String, String> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use ring::digest::{digest, SHA1_FOR_LEGACY_USE_ONLY};
    use x509_cert::{der::Decode, Certificate};

    let bytes = STANDARD
        .decode(encoded)
        .map_err(|_| "invalid certificate encoding")?;
    let cert = Certificate::from_der(&bytes).map_err(|_| "invalid X.509 certificate")?;
    let tenant = cert
        .tbs_certificate
        .subject
        .0
        .iter()
        .flat_map(|set| set.0.iter())
        .find_map(|attr| {
            let value = std::str::from_utf8(attr.value.value()).unwrap_or_default();
            value
                .strip_prefix("opc-tenant:")
                .or_else(|| value.strip_prefix("opc-identity:"))
        })
        .ok_or("The certificate does not contain a tenancy OCID")?;
    let fingerprint = digest(&SHA1_FOR_LEGACY_USE_ONLY, &bytes);
    let hex = fingerprint
        .as_ref()
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(":");
    Ok(format!("{tenant}/fed-x509/{hex}"))
}

#[cfg(test)]
mod tests {
    use super::certificate;

    #[test]
    fn strips_wrappers_and_trims_payload_lines() {
        assert_eq!(
            certificate("  -----BEGIN CERTIFICATE-----\r\n  abc \r\ndef\r\n-----END CERTIFICATE-----\r\ntrailing"),
            Ok("abcdef".into())
        );
    }

    #[test]
    fn empty_payload_is_allowed() {
        assert_eq!(
            certificate("-----BEGIN CERTIFICATE-----\n-----END CERTIFICATE-----"),
            Ok(String::new())
        );
    }

    #[test]
    fn returns_at_first_terminator() {
        assert_eq!(
            certificate("-----BEGIN CERTIFICATE-----\nabc\n-----END CERTIFICATE-----\nmore\n-----END CERTIFICATE-----"),
            Ok("abc".into())
        );
    }

    #[test]
    fn identity_distinguishes_encoding_and_der_failures() {
        assert_eq!(
            super::identity("!"),
            Err("invalid certificate encoding".into())
        );
        assert_eq!(
            super::identity("AAAA"),
            Err("invalid X.509 certificate".into())
        );
    }

    #[test]
    fn distinguishes_bad_first_line_from_missing_terminator() {
        assert_eq!(
            certificate("-----BEGIN PRIVATE KEY-----\nabc\n-----END PRIVATE KEY-----"),
            Err("invalid certificate PEM".into())
        );
        assert_eq!(certificate(""), Err("invalid certificate PEM".into()));
        assert_eq!(
            certificate("-----BEGIN CERTIFICATE-----\nabc"),
            Err("unterminated certificate".into())
        );
    }
}
