//! OCI console login. Only the public half of the new session key leaves the process.
use base64::{
    engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD},
    Engine,
};
use rsa::{traits::PublicKeyParts, RsaPrivateKey};
use std::io::Read;
use tiny_http::{Method, Response, Server};
use url::Url;
use zeroize::Zeroizing;

pub struct Login {
    pub url: Url,
    server: Server,
    region: String,
    nonce: String,
    key: RsaPrivateKey,
}

pub struct Session {
    pub region: String,
    pub key: RsaPrivateKey,
    pub tenant: String,
    pub user: String,
    pub token: Zeroizing<String>,
}

fn claims(token: &str) -> Result<(String, String), String> {
    use roci_oci_core::token::DecodeError;
    let claims = roci_oci_core::token::decode_payload(token).map_err(|error| match error {
        DecodeError::Segments => "Malformed security token",
        // The structural decoder never reports InvalidEncoding.
        DecodeError::PayloadEncoding | DecodeError::InvalidEncoding => {
            "Malformed security token payload"
        }
        DecodeError::PayloadJson => "Invalid token claims",
    })?;
    let now: chrono::DateTime<chrono::Utc> = std::time::SystemTime::now().into();
    use roci_oci_core::token::LoginError;
    roci_oci_core::token::validate_login(token, &claims, now.timestamp()).map_err(|error| {
        match error {
            LoginError::InvalidOrExpired => "Invalid or expired security token",
            LoginError::InvalidTenant => "Invalid tenant",
            LoginError::InvalidUser => "Invalid user",
        }
        .into()
    })
}

impl Login {
    pub fn start(region: &str, port: u16) -> Result<Self, String> {
        let region = region.to_ascii_lowercase();
        let (name, domain) = roci_oci_core::regions::lookup(&region)
            .ok_or_else(|| format!("Error: {region} is not a valid region."))?;
        let server = Server::http(("127.0.0.1", port)).map_err(|_| {
            format!("Could not complete bootstrap process because port {port} is already in use.")
        })?;
        super::session_key(2048).map(|key| {
            let jwk = serde_json::json!({
                "kty": "RSA",
                "n": URL_SAFE_NO_PAD.encode(key.n().to_bytes_be()),
                "e": URL_SAFE_NO_PAD.encode(key.e().to_bytes_be()),
                "kid": "Ignored"
            });
            let nonce = uuid::Uuid::new_v4().to_string();
            let mut url = Url::parse(&format!(
                "https://login.{name}.{domain}/v1/oauth2/authorize"
            ))
            .expect("embedded region");
            let port = server.server_addr().to_ip().unwrap().port();
            url.query_pairs_mut().extend_pairs([
                ("action", "login"),
                ("client_id", "iaas_console"),
                ("response_type", "token id_token"),
                ("nonce", &nonce),
                ("scope", "openid"),
                ("public_key", &URL_SAFE.encode(jwk.to_string())),
                ("redirect_uri", &format!("http://localhost:{port}")),
            ]);
            Self {
                url,
                region: name.to_owned(),
                server,
                key,
                nonce,
            }
        })
    }

    fn port(&self) -> u16 {
        self.server.server_addr().to_ip().unwrap().port()
    }

    pub fn finish(self) -> Result<Session, String> {
        let host = format!("localhost:{}", self.port());
        let path = format!("/token/{}", self.nonce);
        for mut request in self.server.incoming_requests() {
            let local = request
                .headers()
                .iter()
                .any(|h| h.field.equiv("Host") && h.value.as_str() == host);
            if !local {
                let _ = request.respond(Response::empty(403));
                continue;
            }
            if request.method() == &Method::Get && request.url() == "/" {
                // Send the fragment in a POST so credentials stay out of URLs and access logs.
                let html=r#"<!doctype html><meta charset="utf-8"><title>OCI login</title><script>
                const fragment = location.hash.slice(1);
                history.replaceState(null, "", "/");
                fetch("PATH", {method:"POST",body:fragment}).then(response => {
                    document.body.textContent = response.ok ? "Authorization completed! Please close this window and return to the terminal." : "Invalid authorization response.";
                });
                </script><body>Completing authorization…</body>"#.replace("PATH",&path);
                let _ = request.respond(
                    Response::from_string(html)
                        .with_header(
                            tiny_http::Header::from_bytes(
                                "Content-Type",
                                "text/html; charset=utf-8",
                            )
                            .unwrap(),
                        )
                        .with_header(
                            tiny_http::Header::from_bytes("Cache-Control", "no-store").unwrap(),
                        ),
                );
                continue;
            }
            if request.method() != &Method::Post || request.url() != path {
                let _ = request.respond(Response::empty(404));
                continue;
            }
            let mut body = Zeroizing::new(Vec::new());
            let read = request.as_reader().take(65537).read_to_end(&mut body);
            let token = url::form_urlencoded::parse(&body)
                .find(|(k, _)| k == "security_token")
                .map(|(_, v)| Zeroizing::new(v.into_owned()));
            if let (Ok(0..=65536), Some(token)) = (read, token) {
                if let Ok((tenant, user)) = claims(&token) {
                    let _ = request.respond(Response::empty(200));
                    return Ok(Session {
                        region: self.region,
                        key: self.key,
                        tenant,
                        user,
                        token,
                    });
                }
            }
            let _ = request.respond(Response::empty(400));
        }
        Err("Session callback stopped".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    fn token(claims: serde_json::Value) -> String {
        format!("e30.{}.YWJj", URL_SAFE_NO_PAD.encode(claims.to_string()))
    }
    #[test]
    fn validates_credentials_before_persistence() {
        for bad in [
            "malformed".to_string(),
            "e30.!.abc".into(),
            "e30.YQ.abc".into(),
            token(serde_json::json!({"exp":0,"tenant":"t","sub":"u"})),
            token(serde_json::json!({"exp":4102444800_u64,"tenant":"invalid\nvalue","sub":"u"})),
            token(serde_json::json!({"exp":4102444800_u64,"tenant":"t"})),
        ] {
            assert!(claims(&bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn malformed_login_tokens_keep_their_three_messages() {
        assert_eq!(claims("malformed").unwrap_err(), "Malformed security token");
        assert_eq!(
            claims("e30.!.abc").unwrap_err(),
            "Malformed security token payload"
        );
        assert_eq!(claims("e30.YQ.abc").unwrap_err(), "Invalid token claims");
        // Mixed faults: segment count, then encoding, then JSON wins.
        assert_eq!(claims("!.!").unwrap_err(), "Malformed security token");
        assert_eq!(
            claims("!e30.!.abc!").unwrap_err(),
            "Malformed security token payload"
        );
        // Valid JSON with a forbidden outer character reaches the combined
        // character/expiry check.
        let valid = token(serde_json::json!({"exp":4102444800_u64,"tenant":"t","sub":"u"}));
        let forbidden = valid.replacen("e30", "!30", 1);
        assert_eq!(
            claims(&forbidden).unwrap_err(),
            "Invalid or expired security token"
        );
    }
    #[test]
    fn login_region_validation_precedes_listener() {
        let login = Login::start("IAD", 0).unwrap();
        assert_eq!(
            login.url.host_str(),
            Some("login.us-ashburn-1.oraclecloud.com")
        );
        let port = login.port();
        // Unknown region is rejected before binding, even on an occupied port.
        assert_eq!(
            Login::start("NoSuch-1", port).err().unwrap(),
            "Error: nosuch-1 is not a valid region."
        );
    }
    #[test]
    fn url_and_callback_keep_the_key_local() {
        assert!(Login::start("unknown", 0).is_err());
        let login = Login::start("iad", 0).unwrap();
        let url = login.url.clone();
        assert_eq!(url.host_str(), Some("login.us-ashburn-1.oraclecloud.com"));
        let query: HashMap<_, _> = url.query_pairs().collect();
        assert_eq!(query["client_id"], "iaas_console");
        assert_eq!(query["response_type"], "token id_token");
        let jwk: serde_json::Value =
            serde_json::from_slice(&URL_SAFE.decode(query["public_key"].as_bytes()).unwrap())
                .unwrap();
        assert_eq!(jwk["kty"], "RSA");
        assert_eq!(jwk["kid"], "Ignored");
        assert_eq!(jwk["e"], "AQAB");
        assert_eq!(jwk.as_object().unwrap().len(), 4);
        let port = login.port();
        assert!(Login::start("iad", port).is_err());
        assert_eq!(query["redirect_uri"], format!("http://localhost:{port}"));
        let address = format!("http://127.0.0.1:{port}");
        let host = format!("localhost:{port}");
        let worker = std::thread::spawn(move || login.finish());
        assert!(ureq::get(&address)
            .call()
            .unwrap_err()
            .to_string()
            .contains("403"));
        let html = ureq::get(&address)
            .set("Host", &host)
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        assert!(html.contains("location.hash"));
        assert!(!html.contains("console.log"));
        assert!(ureq::post(&format!("{address}/bad"))
            .set("Host", &host)
            .send_string("bad")
            .is_err());
        let uri = format!("{address}/token/{}", query["nonce"]);
        assert!(ureq::post(&uri)
            .set("Host", &host)
            .send_string("no_token=true")
            .is_err());
        assert!(ureq::post(&uri)
            .set("Host", &host)
            .send_string("security_token=bad")
            .is_err());
        let valid = token(serde_json::json!({"sub":"user","exp":4102444800_u64,"tenant":"tenant"}));
        let response = ureq::post(&uri)
            .set("Host", &host)
            .send_string(&format!("security_token={valid}"))
            .unwrap();
        assert_eq!(response.status(), 200);
        let session = worker.join().unwrap().unwrap();
        assert_eq!(session.tenant, "tenant");
        assert_eq!(&*session.token, &valid);
        assert_eq!(
            jwk["n"],
            URL_SAFE_NO_PAD.encode(session.key.n().to_bytes_be())
        );
    }
}
#[test]
fn interrupted_callback_stops_waiting() {
    let login = Login::start("us-ashburn-1", 0).unwrap();
    login.server.unblock();
    assert!(login.finish().is_err());
}
