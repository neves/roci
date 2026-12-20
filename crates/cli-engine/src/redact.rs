//! Redact credential material from diagnostic text.
//!
//! Applied at the diagnostic boundary (service-error rendering and the
//! executable's final error report), never to intentional command
//! payload output. Field names and surrounding context are retained so
//! errors stay actionable; only the secret values are replaced.

const KEYS: &[&str] = &[
    "pass_phrase",
    "passphrase",
    "security_token",
    "security-token",
    "private_key",
    "private-key",
    "authorization",
    "signature",
    "opc-customer-secret",
    "customer-secret",
    "secret_key",
    "access_token",
    "refresh_token",
    "id_token",
];

const PLACEHOLDER: &str = "[REDACTED]";

/// True when `text` contains a credential marker this module redacts.
/// Used by tests to prove the detector finds deliberate markers.
pub fn contains_secret(text: &str) -> bool {
    redact(text) != text
}

pub fn redact(text: &str) -> String {
    let mut out = redact_pem(text);
    for key in KEYS {
        out = redact_key_values(&out, key);
    }
    out
}

fn redact_pem(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("-----BEGIN ") {
        let Some(header_end) = rest[start..].find("PRIVATE KEY-----") else {
            break;
        };
        let body_start = start + header_end + "PRIVATE KEY-----".len();
        out.push_str(&rest[..body_start]);
        out.push_str(PLACEHOLDER);
        match rest[body_start..].find("-----END ") {
            Some(end) => {
                rest = &rest[body_start + end..];
            }
            None => {
                return out;
            }
        }
    }
    out.push_str(rest);
    out
}

fn redact_key_values(text: &str, key: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    while let Some(found) = lower[cursor..].find(key) {
        let key_start = cursor + found;
        let key_end = key_start + key.len();
        // Require a separator ( =, :, or quoted JSON form ) after the key,
        // allowing surrounding quotes/spaces: "pass_phrase": "value".
        let tail = &text[key_end..];
        let skipped = tail.len() - tail.trim_start_matches(['"', '\'', ' ', '\t']).len();
        let after_sep = &tail[skipped..];
        if !(after_sep.starts_with('=') || after_sep.starts_with(':')) {
            out.push_str(&text[cursor..key_end]);
            cursor = key_end;
            continue;
        }
        let value_tail = after_sep[1..].trim_start_matches([' ', '\t']);
        let quote = value_tail
            .chars()
            .next()
            .filter(|c| *c == '"' || *c == '\'');
        let value_start_in_tail = tail.len() - value_tail.len() + quote.map_or(0, char::len_utf8);
        let value = &tail[value_start_in_tail..];
        let value_len = match quote {
            Some(q) => value.find(q).unwrap_or(value.len()),
            None => {
                // The closing bracket in our placeholder belongs to the value.
                let rest = value.strip_prefix(PLACEHOLDER).unwrap_or(value);
                value.len() - rest.len()
                    + rest
                        .find(|c: char| {
                            c.is_whitespace() || matches!(c, ',' | ';' | ')' | ']' | '}' | '"')
                        })
                        .unwrap_or(rest.len())
            }
        };
        if value_len == 0 || &value[..value_len] == PLACEHOLDER {
            out.push_str(&text[cursor..key_end]);
            cursor = key_end;
            continue;
        }
        let value_start = key_end + value_start_in_tail;
        out.push_str(&text[cursor..value_start]);
        out.push_str(PLACEHOLDER);
        cursor = value_start + value_len;
    }
    out.push_str(&text[cursor..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detector_finds_deliberate_markers() {
        assert!(contains_secret("pass_phrase=MARKER-1"));
        assert!(contains_secret(
            "-----BEGIN RSA PRIVATE KEY-----\nMARKER-2\n-----END RSA PRIVATE KEY-----"
        ));
        assert!(!contains_secret("operation list_regions failed"));
        assert_eq!(
            redact("-----BEGIN CERTIFICATE-----\npublic\n-----END CERTIFICATE-----"),
            "-----BEGIN CERTIFICATE-----\npublic\n-----END CERTIFICATE-----"
        );
    }

    #[test]
    fn redacts_values_keeps_field_names_and_context() {
        let text = "config error: pass_phrase=MARKER-1 security_token: MARKER-2 \
                    \"authorization\": \"Signature MARKER-3\" retrying";
        let out = redact(text);
        for marker in ["MARKER-1", "MARKER-2", "MARKER-3"] {
            assert!(!out.contains(marker), "{out}");
        }
        assert!(out.contains("pass_phrase=[REDACTED]"), "{out}");
        assert!(out.contains("security_token: [REDACTED]"), "{out}");
        assert!(out.contains("retrying"), "{out}");
    }

    #[test]
    fn redacts_pem_body_and_unterminated_pem() {
        let pem = "key: -----BEGIN PRIVATE KEY-----\nMARKER\n-----END PRIVATE KEY----- done";
        let out = redact(pem);
        assert!(!out.contains("MARKER\n"), "{out}");
        assert!(out.contains("done"), "{out}");
        let unterminated = redact("-----BEGIN PRIVATE KEY-----MARKER");
        assert!(!unterminated.contains("MARKER"), "{unterminated}");
    }

    #[test]
    fn unquoted_placeholder_is_stable_and_does_not_hide_a_suffix() {
        let once = "security_token=[REDACTED], done";
        assert_eq!(redact(once), once);
        assert_eq!(redact("security_token=[REDACTED]extra, done"), once);
    }

    #[test]
    fn leaves_nonsecret_text_unchanged() {
        for text in [
            "token expired for user ocid1.user.oc1..aaaa",
            "signature verification failed",
            "pass_phrase is required",
            "pass_phrase=",
            "the secret_key_id field is missing",
        ] {
            assert_eq!(redact(text), text, "{text}");
        }
    }
}
