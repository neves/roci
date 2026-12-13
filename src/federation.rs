use base64::{engine::general_purpose::STANDARD, Engine};
use ring::digest::{digest, SHA1_FOR_LEGACY_USE_ONLY};
use x509_cert::{der::Decode, Certificate};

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
