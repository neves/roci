//! Structural decoding of security-token payloads. No signature
//! verification is performed; callers own expiry and identity policy.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    /// Not exactly three dot-separated segments.
    Segments,
    /// The payload segment is not unpadded URL-safe Base64.
    PayloadEncoding,
    /// The decoded payload is not JSON.
    PayloadJson,
    /// The token contains characters outside the request-token allowlist.
    InvalidEncoding,
}

/// Decode only the middle segment of a three-segment token as JSON.
/// The value need not be an object.
pub fn decode_payload(token: &str) -> Result<serde_json::Value, DecodeError> {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    let segments: Vec<_> = token.split('.').collect();
    let [_, payload, _] = segments.as_slice() else {
        return Err(DecodeError::Segments);
    };
    let bytes = URL_SAFE_NO_PAD
        .decode(payload)
        .map_err(|_| DecodeError::PayloadEncoding)?;
    serde_json::from_slice(&bytes).map_err(|_| DecodeError::PayloadJson)
}

/// Exact request-token character allowlist: ASCII alphanumeric plus
/// hyphen, underscore and dot.
pub fn valid_token_characters(token: &str) -> bool {
    token
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
}

/// Decode a request token: structural decoding first, then the character
/// allowlist, so payload failures win over forbidden outer characters.
/// Expiry, tenant checks and renewal stay with the caller.
pub fn request_claims(token: &str) -> Result<serde_json::Value, DecodeError> {
    let claims = decode_payload(token)?;
    if !valid_token_characters(token) {
        return Err(DecodeError::InvalidEncoding);
    }
    Ok(claims)
}

/// The claims carry no signed-integer `exp`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidExpiry;

/// Request-token expiry decision: expired only when `now` is strictly
/// greater than `exp`, so the token remains usable at its exact expiry
/// second. The time supplier runs only after `exp` is successfully
/// extracted, preserving the caller's clock-read point. Login uses a
/// different comparison and does not share this decision.
pub fn request_token_expired(
    claims: &serde_json::Value,
    now: impl FnOnce() -> i64,
) -> Result<bool, InvalidExpiry> {
    let exp = claims["exp"].as_i64().ok_or(InvalidExpiry)?;
    Ok(now() > exp)
}

/// A valid token's signing identity, or expiry represented separately
/// from decoding failure so callers can choose renewal vs rejection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SigningIdentity {
    Valid(String),
    Expired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentityError {
    Decode(DecodeError),
    InvalidExpiry,
}

/// Build the `ST$<token>` signing identity for a valid request token,
/// preserving the original token bytes without normalization.
pub fn signing_identity(
    token: &str,
    now: impl FnOnce() -> i64,
) -> Result<SigningIdentity, IdentityError> {
    let claims = request_claims(token).map_err(IdentityError::Decode)?;
    let expired = request_token_expired(&claims, now).map_err(|_| IdentityError::InvalidExpiry)?;
    if expired {
        return Ok(SigningIdentity::Expired);
    }
    Ok(SigningIdentity::Valid(format!("ST${token}")))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginError {
    InvalidOrExpired,
    InvalidTenant,
    InvalidUser,
}

/// Post-decode browser-login validation. Unlike request tokens, login
/// rejects `exp` less than or equal to `now`, with a signed-integer
/// default of zero for missing or malformed `exp`; either that or a
/// forbidden token character fails before identifiers are checked.
/// Tenant is validated before `sub`; both must be nonempty ASCII
/// alphanumeric with dot, hyphen and underscore also allowed.
pub fn validate_login(
    token: &str,
    claims: &serde_json::Value,
    now: i64,
) -> Result<(String, String), LoginError> {
    if !valid_token_characters(token) || claims["exp"].as_i64().unwrap_or_default() <= now {
        return Err(LoginError::InvalidOrExpired);
    }
    let identifier = |claim: &str| {
        claims[claim]
            .as_str()
            .filter(|value| {
                !value.is_empty()
                    && value
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b".-_".contains(&byte))
            })
            .map(str::to_owned)
    };
    Ok((
        identifier("tenant").ok_or(LoginError::InvalidTenant)?,
        identifier("sub").ok_or(LoginError::InvalidUser)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::{decode_payload, DecodeError};
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};

    fn token(payload: &str) -> String {
        format!("e30.{}.YWJj", URL_SAFE_NO_PAD.encode(payload))
    }

    #[test]
    fn segment_count_is_exact() {
        assert_eq!(decode_payload(""), Err(DecodeError::Segments));
        assert_eq!(decode_payload("one"), Err(DecodeError::Segments));
        assert_eq!(decode_payload("one.two"), Err(DecodeError::Segments));
        assert_eq!(
            decode_payload("one.two.three.four"),
            Err(DecodeError::Segments)
        );
    }

    #[test]
    fn padded_or_invalid_payload_is_an_encoding_failure() {
        // "YQ==" is padded; the unpadded form decodes to "a".
        assert_eq!(
            decode_payload("e30.YQ==.YWJj"),
            Err(DecodeError::PayloadEncoding)
        );
        assert_eq!(
            decode_payload("e30.!.YWJj"),
            Err(DecodeError::PayloadEncoding)
        );
        assert_eq!(decode_payload("e30.YQ.YWJj"), Err(DecodeError::PayloadJson));
    }

    #[test]
    fn invalid_json_and_scalar_json_are_distinct() {
        assert_eq!(
            decode_payload(&token("not json")),
            Err(DecodeError::PayloadJson)
        );
        assert_eq!(decode_payload(&token("42")).unwrap(), 42);
        assert_eq!(decode_payload(&token("\"text\"")).unwrap(), "text");
        assert_eq!(
            decode_payload(&token("null")).unwrap(),
            serde_json::Value::Null
        );
    }

    #[test]
    fn valid_claims_decode_and_payload_error_beats_outer_characters() {
        let claims = decode_payload(&token("{\"exp\":100,\"tenant\":\"t\"}")).unwrap();
        assert_eq!(claims["exp"], 100);
        assert_eq!(claims["tenant"], "t");
        // Forbidden outer characters are not this stage's concern, and a
        // bad payload still reports the payload failure first.
        assert_eq!(
            decode_payload("!bad!.!.!bad!"),
            Err(DecodeError::PayloadEncoding)
        );
        assert!(decode_payload(&format!("!e30.{}.YWJj!", URL_SAFE_NO_PAD.encode("{}"))).is_ok());
    }
    #[test]
    fn request_claims_reject_forbidden_characters_after_decoding() {
        use super::{request_claims, valid_token_characters};
        let payload = URL_SAFE_NO_PAD.encode("{\"tenant\":\"t\"}");
        // Valid punctuation and empty outer segments decode; no exp needed.
        assert!(request_claims(&format!("a-b_c.{payload}.d-e_f")).is_ok());
        assert!(request_claims(&format!(".{payload}.")).is_ok());
        assert!(valid_token_characters("Ab9-_."));
        // Forbidden characters in header or signature, and non-ASCII.
        for bad in [
            format!("!e30.{payload}.YWJj"),
            format!("e30.{payload}.YWJj!"),
            format!("e30.{payload}.YWJj "),
            format!("é30.{payload}.YWJj"),
            format!("e30.{payload}.YWJj\n"),
        ] {
            assert_eq!(
                request_claims(&bad),
                Err(DecodeError::InvalidEncoding),
                "{bad:?}"
            );
        }
        // Competing failures: payload errors still win.
        assert_eq!(
            request_claims("!bad!.!.!bad!"),
            Err(DecodeError::PayloadEncoding)
        );
        assert_eq!(request_claims("!only"), Err(DecodeError::Segments));
    }
    #[test]
    fn request_expiry_is_strictly_greater_than_exp() {
        use super::{request_token_expired, InvalidExpiry};
        let claims = serde_json::json!({"exp": 100});
        assert_eq!(request_token_expired(&claims, || 99), Ok(false));
        assert_eq!(request_token_expired(&claims, || 100), Ok(false));
        assert_eq!(request_token_expired(&claims, || 101), Ok(true));
        let clock_reads = std::cell::Cell::new(0);
        let clock = || {
            clock_reads.set(clock_reads.get() + 1);
            100
        };
        assert_eq!(request_token_expired(&claims, clock), Ok(false));
        assert_eq!(clock_reads.get(), 1);
        for bad in [
            serde_json::json!({}),
            serde_json::json!({"exp": null}),
            serde_json::json!({"exp": "100"}),
            serde_json::json!({"exp": 100.5}),
            serde_json::json!({"exp": u64::MAX}),
            serde_json::json!(42),
        ] {
            assert_eq!(
                request_token_expired(&bad, clock),
                Err(InvalidExpiry),
                "{bad}"
            );
            assert_eq!(clock_reads.get(), 1, "clock must not be read for {bad}");
        }
        // Malformed payload precedence: decoding fails before expiry.
        assert_eq!(
            super::request_claims("e30.!.YWJj"),
            Err(DecodeError::PayloadEncoding)
        );
    }
    #[test]
    fn signing_identity_prefixes_valid_tokens_and_separates_expiry() {
        use super::{signing_identity, IdentityError, SigningIdentity};
        let valid = token("{\"exp\":100}");
        assert_eq!(
            signing_identity(&valid, || 100),
            Ok(SigningIdentity::Valid(format!("ST${valid}")))
        );
        assert_eq!(
            signing_identity(&valid, || 101),
            Ok(SigningIdentity::Expired)
        );
        assert_eq!(
            signing_identity(&token("{}"), || 0),
            Err(IdentityError::InvalidExpiry)
        );
        let malformed = "secret-token-value";
        let error = signing_identity(malformed, || 0).unwrap_err();
        assert_eq!(error, IdentityError::Decode(DecodeError::Segments));
        assert!(!format!("{error:?}").contains(malformed));
    }
    #[test]
    fn login_validation_rejects_at_expiry_and_checks_identifiers_in_order() {
        use super::{validate_login, LoginError};
        let claims = serde_json::json!({"exp": 100, "tenant": "tenant-1", "sub": "user_1.x"});
        let token = token(&claims.to_string());
        assert_eq!(
            validate_login(&token, &claims, 99),
            Ok(("tenant-1".into(), "user_1.x".into()))
        );
        // Login comparison differs from request tokens: at expiry rejects.
        assert_eq!(
            validate_login(&token, &claims, 100),
            Err(LoginError::InvalidOrExpired)
        );
        assert_eq!(
            validate_login(&token, &claims, 101),
            Err(LoginError::InvalidOrExpired)
        );
        for bad_exp in [
            serde_json::json!({"tenant": "t", "sub": "u"}),
            serde_json::json!({"exp": "100", "tenant": "t", "sub": "u"}),
            serde_json::json!({"exp": 100.5, "tenant": "t", "sub": "u"}),
            serde_json::json!({"exp": null, "tenant": "t", "sub": "u"}),
        ] {
            assert_eq!(
                validate_login(&token, &bad_exp, 0),
                Err(LoginError::InvalidOrExpired),
                "{bad_exp}"
            );
        }
        assert_eq!(
            validate_login("!bad.token.here", &claims, 99),
            Err(LoginError::InvalidOrExpired)
        );
        for (claims, error) in [
            (
                serde_json::json!({"exp": 100, "sub": "u"}),
                LoginError::InvalidTenant,
            ),
            (
                serde_json::json!({"exp": 100, "tenant": "", "sub": "u"}),
                LoginError::InvalidTenant,
            ),
            (
                serde_json::json!({"exp": 100, "tenant": 42, "sub": "u"}),
                LoginError::InvalidTenant,
            ),
            (
                serde_json::json!({"exp": 100, "tenant": "bad tenant", "sub": "u"}),
                LoginError::InvalidTenant,
            ),
            (
                serde_json::json!({"exp": 100, "tenant": "t"}),
                LoginError::InvalidUser,
            ),
            (
                serde_json::json!({"exp": 100, "tenant": "t", "sub": ""}),
                LoginError::InvalidUser,
            ),
            (
                serde_json::json!({"exp": 100, "tenant": "t", "sub": 42}),
                LoginError::InvalidUser,
            ),
            (
                serde_json::json!({"exp": 100, "tenant": "t", "sub": "bad/user"}),
                LoginError::InvalidUser,
            ),
            // Both invalid: tenant reported first.
            (serde_json::json!({"exp": 100}), LoginError::InvalidTenant),
        ] {
            assert_eq!(validate_login(&token, &claims, 99), Err(error), "{claims}");
        }
    }
}
