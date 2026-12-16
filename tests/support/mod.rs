use base64::{engine::general_purpose::STANDARD, Engine};
use ring::signature::{UnparsedPublicKey, RSA_PKCS1_2048_8192_SHA256};
use rsa::{
    pkcs1::{EncodeRsaPrivateKey, EncodeRsaPublicKey, LineEnding},
    pkcs8::EncodePrivateKey,
    RsaPrivateKey,
};
use std::{
    fs,
    process::{Command, Output},
    sync::OnceLock,
    thread,
};
use tiny_http::{Request, Response, Server};

#[cfg(windows)]
pub fn preserve_system_root(command: &mut Command) {
    // Winsock uses SystemRoot to locate its provider DLL even for loopback.
    if let Some(root) = std::env::var_os("SystemRoot") {
        command.env("SystemRoot", root);
    }
}

#[derive(Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Page {
    pub status: Option<u16>,
    path: String,
    pub reply: serde_json::Value,
    #[serde(default)]
    method: Option<String>,
    #[serde(default)]
    headers: std::collections::HashMap<String, String>,
    #[serde(default, rename = "responseHeaders")]
    response_headers: std::collections::HashMap<String, String>,
    #[serde(default)]
    body: String,
    next: Option<String>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Exchange {
    #[serde(default)]
    pub namespaces: Vec<String>,
    #[serde(default, rename = "omitRegion")]
    omit_region: bool,
    pub request_id: Option<String>,
    #[serde(rename = "expectedRequests")]
    expected_requests: Option<usize>,
    token: Option<String>,
    pub etag: Option<String>,
    pub work: Option<String>,
    pub binary: Option<Vec<u8>>,
    preflight: Option<bool>,
    method: Option<String>,
    #[serde(default)]
    pub body: String,
    pub body_bytes: Option<Vec<u8>>,
    #[serde(default, rename = "unsignedBody")]
    unsigned_body: bool,
    rc: Option<String>,
    next: Option<String>,
    #[serde(default)]
    pub pages: Vec<Page>,
    pub path: String,
    #[serde(default)]
    pub headers: std::collections::HashMap<String, String>,
    pub reply: serde_json::Value,
    #[serde(default, rename = "responseHeaders")]
    response_headers: std::collections::HashMap<String, String>,
    status: Option<u16>,
    #[serde(default)]
    prior: Vec<u16>,
    #[serde(default, rename = "delayMs")]
    delay_ms: u64,
    #[serde(default)]
    raw: bool,
    #[serde(default)]
    pkcs8: bool,
}

pub fn key() -> &'static RsaPrivateKey {
    static KEY: OnceLock<RsaPrivateKey> = OnceLock::new();
    KEY.get_or_init(|| RsaPrivateKey::new(&mut rand::rngs::OsRng, 2048).unwrap())
}

pub fn verify(
    req: &Request,
    path: &str,
    host: &str,
    no_retry: bool,
    exchange: &Exchange,
    head: bool,
    page: Option<&Page>,
) -> Result<(), String> {
    let header = |name: &'static str| {
        req.headers()
            .iter()
            .find(|h| h.field.equiv(name))
            .map(|h| h.value.as_str())
            .unwrap_or("")
    };
    let content_type = page
        .and_then(|page| page.headers.get("content-type"))
        .or_else(|| exchange.headers.get("content-type"))
        .map_or("application/json", String::as_str);
    let signed_body =
        matches!(req.method().as_str(), "POST" | "PUT" | "PATCH") && !exchange.unsigned_body;
    let body = exchange.expected_body(page);
    let expected_method = page.and_then(|page| page.method.as_deref()).or_else(|| {
        if page.is_some() {
            Some("GET")
        } else {
            None
        }
    });
    if req.method().as_str()
        != if head {
            "HEAD"
        } else if let Some(method) = expected_method {
            method
        } else {
            exchange.method.as_deref().unwrap_or("GET")
        }
        || req.url() != path
        || header("host") != host
        || req.body_length().unwrap_or(0) != body.len()
    {
        return Err(format!(
            "unexpected request target, host or body: expected {path}, got {} {}",
            req.method(),
            req.url()
        ));
    }
    for (name, value) in [
        (
            "accept",
            page.and_then(|page| page.headers.get("accept"))
                .or_else(|| exchange.headers.get("accept"))
                .map_or("application/json", String::as_str),
        ),
        ("content-type", content_type),
        ("opc-client-retries", if no_retry { "" } else { "true" }),
    ] {
        if header(name) != value {
            return Err(format!("incorrect {name}"));
        }
    }
    let date = header("date");
    httpdate::parse_http_date(date).map_err(|_| "invalid date")?;
    let auth = header("authorization")
        .strip_prefix("Signature ")
        .ok_or("missing Signature")?;
    let key_id = exchange
        .token
        .as_ref()
        .map(|s| format!("ST${s}"))
        .unwrap_or_else(|| "test-tenancy/test-user/test-fingerprint".into());
    let mut fields = std::collections::HashMap::new();
    for pair in auth.split(',') {
        let (name, value) = pair.trim().split_once('=').ok_or("invalid authorization")?;
        let value = value
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .ok_or("unquoted field")?;
        if fields.insert(name, value).is_some() {
            return Err("duplicate field".into());
        }
    }
    for (name, value) in [
        ("version", "1"),
        ("algorithm", "rsa-sha256"),
        (
            "headers",
            if !signed_body {
                "date (request-target) host"
            } else {
                "date (request-target) host content-length content-type x-content-sha256"
            },
        ),
        ("keyId", key_id.as_str()),
    ] {
        if fields.get(name) != Some(&value) {
            return Err(format!("incorrect {name}"));
        }
    }
    let signature = STANDARD
        .decode(fields.get("signature").ok_or("missing signature")?)
        .map_err(|_| "invalid signature encoding")?;
    let public = key().to_public_key().to_pkcs1_der().unwrap();
    let method = req.method().as_str().to_ascii_lowercase();
    let mut message = format!("date: {date}\n(request-target): {method} {path}\nhost: {host}");
    if signed_body {
        let digest = STANDARD.encode(ring::digest::digest(&ring::digest::SHA256, &body));
        if header("x-content-sha256") != digest {
            return Err("incorrect content digest".into());
        }
        message.push_str(&format!(
            "\ncontent-length: {}\ncontent-type: {content_type}\nx-content-sha256: {digest}",
            body.len()
        ));
    }
    UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, public.as_bytes())
        .verify(message.as_bytes(), &signature)
        .map_err(|_| "signature verification failed".into())
}

pub fn run(command: &mut Command, exchange: &Exchange) -> Result<Output, String> {
    let server = Server::http("127.0.0.1:0").unwrap();
    run_with_server(&server, command, exchange)
}

pub fn home(exchange: &Exchange) -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join(".oci");
    fs::create_dir(&dir).unwrap();
    if let Some(rc) = &exchange.rc {
        fs::write(dir.join("oci_cli_rc"), rc).unwrap();
    }
    let pem = if exchange.pkcs8 {
        key().to_pkcs8_pem(LineEnding::LF).unwrap()
    } else {
        key().to_pkcs1_pem(LineEnding::LF).unwrap()
    };
    fs::write(dir.join("key.pem"), pem.as_bytes()).unwrap();
    let region = if exchange.omit_region {
        ""
    } else {
        "region=us-ashburn-1\n"
    };
    fs::write(dir.join("config"), format!(
        "[DEFAULT]\ntenancy=test-tenancy\nuser=test-user\nfingerprint=test-fingerprint\n{region}key_file=~/.oci/key.pem\n"
    )).unwrap();
    if let Some(token) = &exchange.token {
        fs::write(dir.join("token"), token).unwrap();
        fs::write(dir.join("config"),"[DEFAULT]\nregion=us-ashburn-1\nkey_file=~/.oci/key.pem\nsecurity_token_file=~/.oci/token\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(dir.join("token"), fs::Permissions::from_mode(0o600)).unwrap();
        }
    }
    #[cfg(unix)]
    for file in ["key.pem", "config"] {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir.join(file), fs::Permissions::from_mode(0o600)).unwrap();
    }
    home
}

// The caller must use the server for just one exchange at a time. The
// request handler drains the server queue through the unblock sent after exit.
pub fn run_with_server(
    server: &Server,
    command: &mut Command,
    exchange: &Exchange,
) -> Result<Output, String> {
    let home = home(exchange);
    #[cfg(windows)]
    preserve_system_root(command);
    let no_retry = command.get_args().any(|arg| arg == "--no-retry");
    let host = server.server_addr().to_string();
    command
        .env("HOME", home.path())
        .env("USERPROFILE", home.path())
        .args(["--endpoint", &format!("http://{host}")]);
    thread::scope(|scope| {
        let handler = scope.spawn(|| {
            let mut observed = vec![];
            let mut request_ids = std::collections::BTreeSet::new();
            while let Ok(mut req) = server.recv() {
                if let Some(namespace) = exchange.namespaces.get(observed.len()) {
                    let namespace_page = Page {
                        status: None,
                        path: "/n".into(),
                        reply: serde_json::Value::Null,
                        method: Some("GET".into()),
                        headers: [("content-type".into(), "application/json".into())].into(),
                        response_headers: Default::default(),
                        body: String::new(),
                        next: None,
                    };
                    observed.push(verify(
                        &req,
                        "/n",
                        &host,
                        no_retry,
                        exchange,
                        false,
                        Some(&namespace_page),
                    ));
                    let _ = req.respond(Response::from_string(
                        serde_json::to_string(namespace).unwrap(),
                    ));
                    continue;
                }
                let index = observed.len() - exchange.namespaces.len();
                let id = req
                    .headers()
                    .iter()
                    .find(|h| h.field.equiv("opc-request-id"))
                    .unwrap()
                    .value
                    .as_str();
                if let Some(expected) = &exchange.request_id {
                    if index == 0 {
                        assert_eq!(id, expected, "initial request ID");
                    }
                }
                assert!(
                    request_ids.insert(id.to_owned()),
                    "request ID reused across attempts"
                );
                let head = exchange.preflight.unwrap_or(exchange.binary.is_some()) && index == 0;
                for name in [
                    "if-match",
                    "if-none-match",
                    "range",
                    "opc-compartment-id",
                    "term-id",
                    "sender",
                    "recipients",
                    "compartment-id",
                    "content-disposition",
                    "opc-sse-customer-key",
                    "opc-sse-customer-key-sha256",
                    "opc-sse-customer-algorithm",
                    "opc-source-sse-customer-key",
                    "opc-source-sse-customer-key-sha256",
                    "opc-source-sse-customer-algorithm",
                    "opc-sse-kms-key-id",
                ] {
                    if head && name == "range" {
                        continue;
                    }
                    let actual = req
                        .headers()
                        .iter()
                        .find(|h| h.field.equiv(name))
                        .map(|h| h.value.as_str());
                    // A page may carry its own expected headers (for
                    // example if-match only on the final request);
                    // other pages expect none of these headers.
                    let expected = match exchange
                        .pages
                        .get(index.saturating_sub(1 + exchange.prior.len()))
                        .filter(|_| index > exchange.prior.len())
                    {
                        Some(page) => page.headers.get(name).map(String::as_str),
                        None => exchange.headers.get(name).map(String::as_str),
                    };
                    if actual != expected {
                        observed.push(Err(format!("unexpected {name}")));
                    }
                }
                if let Some(expected) = exchange.headers.get("opc-client-request-id") {
                    let actual = req
                        .headers()
                        .iter()
                        .find(|header| header.field.equiv("opc-client-request-id"));
                    assert_eq!(
                        actual.map(|header| header.value.as_str()),
                        Some(expected.as_str())
                    );
                }
                let prior = exchange.prior.get(index);
                let page = index
                    .checked_sub(1 + exchange.prior.len())
                    .and_then(|index| exchange.pages.get(index));
                let (path, reply, next) = match page {
                    Some(page) => (&page.path, &page.reply, &page.next),
                    None => (&exchange.path, &exchange.reply, &exchange.next),
                };
                let mut sent = Vec::new();
                req.as_reader().read_to_end(&mut sent).unwrap();
                let expected_body = exchange.expected_body(page);
                observed.push(if sent == expected_body {
                    verify(&req, path, &host, no_retry, exchange, head, page)
                } else {
                    Err(format!(
                        "unexpected request body: {}",
                        String::from_utf8_lossy(&sent)
                    ))
                });
                thread::sleep(std::time::Duration::from_millis(exchange.delay_ms));
                if let Some(bytes) = &exchange.binary {
                    let mut response = Response::from_data(bytes.clone()).with_header(
                        "Content-MD5: AAAAAAAAAAAAAAAAAAAAAA=="
                            .parse::<tiny_http::Header>()
                            .unwrap(),
                    );
                    if !head && exchange.headers.contains_key("range") {
                        response = response.with_status_code(206);
                    }
                    let _ = req.respond(response);
                    continue;
                }
                let response = Response::from_string(if prior.is_some() {
                    r#"{"code":"IncorrectState","message":"try again"}"#.to_owned()
                } else if exchange.raw {
                    reply.as_str().unwrap().to_owned()
                } else {
                    reply.to_string()
                })
                .with_status_code(
                    prior
                        .copied()
                        .or_else(|| page.and_then(|p| p.status))
                        .or(exchange.status)
                        .unwrap_or(200),
                )
                .with_header(
                    "opc-request-id: test-request"
                        .parse::<tiny_http::Header>()
                        .unwrap(),
                )
                .with_header(
                    "Content-Type: application/json"
                        .parse::<tiny_http::Header>()
                        .unwrap(),
                );
                let mut response = response;
                if let Some(work) = exchange.work.as_ref().filter(|_| page.is_none()) {
                    response.add_header(
                        tiny_http::Header::from_bytes("opc-work-request-id", work.as_bytes())
                            .unwrap(),
                    );
                }
                if let Some(etag) = &exchange.etag {
                    response.add_header(
                        tiny_http::Header::from_bytes("etag", etag.as_bytes()).unwrap(),
                    );
                }
                if let Some(page) = page {
                    for (header, value) in &page.response_headers {
                        response.add_header(
                            tiny_http::Header::from_bytes(header.as_bytes(), value.as_bytes())
                                .unwrap(),
                        );
                    }
                }
                for (header, value) in &exchange.response_headers {
                    response.add_header(
                        tiny_http::Header::from_bytes(header.as_bytes(), value.as_bytes()).unwrap(),
                    );
                }
                if let Some(token) = next {
                    response.add_header(
                        tiny_http::Header::from_bytes("opc-next-page", token.as_bytes()).unwrap(),
                    );
                }
                let _ = req.respond(response);
            }
            observed
        });
        let output = command.output();
        server.unblock();
        let observed = handler.join().unwrap();
        let output = output.map_err(|e| e.to_string())?;
        let expected = exchange.expected_requests.unwrap_or(
            1 + exchange.namespaces.len()
                + usize::from(exchange.preflight.unwrap_or(exchange.binary.is_some()))
                + exchange.prior.len()
                + exchange.pages.len(),
        );
        if observed.len() != expected {
            return Err(format!(
                "expected {expected} requests, got {}; exit {}; stdout: {}; stderr: {}",
                observed.len(),
                output.status.code().unwrap_or_default(),
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            ));
        }
        for result in observed {
            result?;
        }
        let mut output = output;
        if [
            b"ServiceError:".as_slice(),
            b"TransientServiceError:",
            b"RequestException:",
        ]
        .iter()
        .any(|prefix| output.stderr.windows(prefix.len()).any(|s| s == *prefix))
        {
            let text = String::from_utf8(output.stderr).unwrap();
            let data: serde_json::Value =
                serde_json::from_str(&text[text.find('{').unwrap()..]).unwrap();
            let timestamp = data["timestamp"].as_str().unwrap();
            if text.starts_with("RequestException:") {
                chrono::NaiveDateTime::parse_from_str(timestamp, "%Y-%m-%dT%H:%M:%S%.f").unwrap();
            } else {
                chrono::DateTime::parse_from_rfc3339(timestamp).unwrap();
            }
            output.stderr = text
                .replace(timestamp, "{timestamp}")
                .replace(&format!("http://{host}"), "{url}")
                .into_bytes();
        }
        Ok(output)
    })
}

impl Exchange {
    fn expected_body(&self, page: Option<&Page>) -> Vec<u8> {
        if let Some(page) = page {
            page.body.as_bytes().to_vec()
        } else {
            self.body_bytes
                .clone()
                .unwrap_or_else(|| self.body.as_bytes().to_vec())
        }
    }
}
