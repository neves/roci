use std::time::{Duration, Instant, SystemTime};

use url::{Position, Url};

use crate::signer::SigningKey;
use crate::Result;

/// The current signing identity. Credential refresh replaces it in place so
/// later requests in the same invocation sign with the refreshed key.
pub struct Signer {
    pub key_id: String,
    pub key: Box<dyn SigningKey>,
}

/// One service request supplied by a workflow. Retries resend exactly this
/// method, target, payload bytes, and headers; only the date, signature,
/// and (unless fixed) request ID are regenerated per attempt.
pub struct Request<'a> {
    pub method: &'a str,
    pub url: &'a Url,
    pub accept: &'a str,
    pub content_type: &'a str,
    pub body: Option<&'a [u8]>,
    /// Sign the body digest. Namespace lookups send no signed body.
    pub sign_body: bool,
    pub delegated: Option<&'a str>,
    /// Request ID reused across attempts, when the workflow fixed one.
    pub fixed_request_id: Option<&'a str>,
    pub client_request_id: Option<&'a str>,
    pub headers: Vec<(&'a str, &'a str)>,
    /// Extra header decoration (customer-encryption keys), applied per
    /// attempt after the standard headers.
    pub decorate: &'a dyn Fn(ureq::Request) -> ureq::Request,
    pub service: &'a str,
    /// Operation name used in service-error diagnostics.
    pub operation: &'a str,
    /// Whether a transient failure may be retried for this request.
    pub retryable: bool,
    /// Treat a 304 response as an error (object metadata HEAD).
    pub not_modified_is_error: bool,
    /// A 404 completes the request successfully (deletion waiter poll).
    pub accept_not_found: bool,
}

/// How an attempt loop ended. Workflows handle the response, or map the
/// failure to their own diagnostics.
pub enum Outcome {
    Response(Box<ureq::Response>),
    AcceptedNotFound,
    Failed(Box<dyn std::error::Error>),
}

/// The shared service-request attempt loop: signing, retries with backoff,
/// and one credential refresh on an authentication failure.
pub struct Sender {
    agent: ureq::Agent,
    debug: bool,
    no_retry: bool,
    max_retries: i64,
    principal_auth: bool,
    sleep: fn(Duration),
}

impl Sender {
    pub fn new(
        agent: ureq::Agent,
        debug: bool,
        no_retry: bool,
        max_retries: i64,
        principal_auth: bool,
    ) -> Self {
        Self {
            agent,
            debug,
            no_retry,
            max_retries,
            principal_auth,
            sleep: std::thread::sleep,
        }
    }

    fn limit(&self) -> i64 {
        if self.no_retry {
            1
        } else if self.max_retries == 0 {
            8
        } else {
            self.max_retries
        }
    }

    pub fn send(
        &self,
        request: &Request<'_>,
        signer: &mut Signer,
        refresh: &dyn Fn() -> Result<Signer>,
    ) -> Result<Outcome> {
        let host = &request.url[Position::BeforeHost..Position::AfterPort];
        let start = Instant::now();
        let limit = self.limit();
        let mut attempt = 0;
        let mut refreshed = false;
        loop {
            attempt += 1;
            // Paths, queries, headers and bodies can contain credentials.
            if self.debug {
                eprintln!(
                    "DEBUG: {} {} (attempt {attempt})",
                    request.method,
                    &request.url[..Position::AfterPort]
                );
            }
            let date = httpdate::fmt_http_date(SystemTime::now());
            let (auth, digest) = crate::signer::sign_request(
                signer.key.as_ref(),
                &signer.key_id,
                crate::signer::Request {
                    date: &date,
                    host: Some(host),
                    delegated: request.delegated,
                    target: &request.url[Position::BeforePath..],
                    method: request.method,
                    content_type: request.content_type,
                    body: request.sign_body.then_some(request.body).flatten(),
                },
            )?;
            let request_id = request
                .fixed_request_id
                .map(str::to_owned)
                .unwrap_or_else(crate::request_id::fresh);
            let mut outgoing = self
                .agent
                .request(request.method, request.url.as_str())
                .set("date", &date)
                .set("opc-request-id", &request_id)
                .set("authorization", &auth)
                .set("accept", request.accept)
                .set("content-type", request.content_type);
            if let Some(id) = request.client_request_id {
                outgoing = outgoing.set("opc-client-request-id", id);
            }
            if let Some(token) = request.delegated {
                outgoing = outgoing.set("opc-obo-token", token);
            }
            outgoing = (request.decorate)(outgoing);
            for &(header, value) in &request.headers {
                outgoing = outgoing.set(header, value);
            }
            if !self.no_retry {
                outgoing = outgoing.set("opc-client-retries", "true");
            }
            let response = match digest {
                Some(hash) => outgoing
                    .set("x-content-sha256", &hash)
                    .send_bytes(request.body.unwrap()),
                None => outgoing.call(),
            };
            let response = match response {
                Ok(response) if request.not_modified_is_error && response.status() == 304 => {
                    Err(ureq::Error::Status(304, response))
                }
                response => response,
            };
            match response {
                Ok(response) => {
                    if self.debug {
                        eprintln!("DEBUG: HTTP {}", response.status());
                    }
                    return Ok(Outcome::Response(Box::new(response)));
                }
                Err(error) => {
                    if self.principal_auth
                        && !refreshed
                        && matches!(error, ureq::Error::Status(401, _))
                    {
                        *signer = refresh()?;
                        refreshed = true;
                        attempt -= 1;
                        continue;
                    }
                    if request.accept_not_found && matches!(error, ureq::Error::Status(404, _)) {
                        return Ok(Outcome::AcceptedNotFound);
                    }
                    let (transient, err) = crate::service_error::format_error(
                        error,
                        request.method,
                        request.service,
                        request.operation,
                        &request_id,
                    );
                    if !request.retryable
                        || !transient
                        || !can_retry(attempt, limit, start.elapsed())
                    {
                        return Ok(Outcome::Failed(err));
                    }
                    let random = uuid::Uuid::new_v4();
                    let jitter = f64::from(random.as_bytes()[0]) / 255.0;
                    (self.sleep)(backoff(attempt, jitter));
                }
            }
        }
    }
}

pub(crate) fn can_retry(attempt: i64, limit: i64, elapsed: Duration) -> bool {
    attempt < limit && elapsed < Duration::from_secs(600)
}

pub(crate) fn backoff(attempt: i64, jitter: f64) -> Duration {
    Duration::from_secs_f64((2f64.powi((attempt - 1).min(5) as i32) + jitter).min(30.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::sync::{Arc, Mutex};

    struct StubKey;
    impl SigningKey for StubKey {
        fn signature(&self, _message: &str) -> Result<String> {
            Ok("stub-signature".into())
        }
    }

    fn signer(key_id: &str) -> Signer {
        Signer {
            key_id: key_id.into(),
            key: Box::new(StubKey),
        }
    }

    fn refresh_counter(count: &Cell<usize>) -> impl Fn() -> Result<Signer> + '_ {
        || {
            count.set(count.get() + 1);
            Ok(signer("new-key"))
        }
    }

    #[derive(Debug)]
    struct Seen {
        method: String,
        url: String,
        body: String,
        authorization: String,
        request_id: String,
    }

    /// Serve the given statuses in order, recording each request.
    fn serve(statuses: Vec<u16>) -> (Url, Arc<Mutex<Vec<Seen>>>) {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let url = Url::parse(&format!(
            "http://{}/20160918/widgets?limit=1",
            server.server_addr()
        ))
        .unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let recorded = seen.clone();
        std::thread::spawn(move || {
            for status in statuses {
                let mut request = server.recv().unwrap();
                let mut body = String::new();
                request.as_reader().read_to_string(&mut body).unwrap();
                let header = |name: &str| {
                    request
                        .headers()
                        .iter()
                        .find(|header| header.field.to_string().eq_ignore_ascii_case(name))
                        .map(|header| header.value.as_str().to_owned())
                        .unwrap_or_default()
                };
                recorded.lock().unwrap().push(Seen {
                    method: request.method().as_str().to_owned(),
                    url: request.url().to_owned(),
                    body,
                    authorization: header("authorization"),
                    request_id: header("opc-request-id"),
                });
                let response = tiny_http::Response::from_string(if status == 200 {
                    "[]"
                } else {
                    "{\"code\":\"InternalError\",\"message\":\"boom\"}"
                })
                .with_status_code(status);
                request.respond(response).unwrap();
            }
        });
        (url, seen)
    }

    fn sender(principal_auth: bool, max_retries: i64) -> Sender {
        Sender {
            agent: ureq::Agent::new(),
            debug: false,
            no_retry: false,
            max_retries,
            principal_auth,
            sleep: |_| {},
        }
    }

    fn request<'a>(url: &'a Url, body: &'a [u8]) -> Request<'a> {
        Request {
            method: "GET",
            url,
            accept: "application/json",
            content_type: "application/json",
            body: Some(body),
            sign_body: true,
            delegated: None,
            fixed_request_id: None,
            client_request_id: None,
            headers: Vec::new(),
            decorate: &|request| request,
            service: "widgets",
            operation: "list_widgets",
            retryable: true,
            not_modified_is_error: false,
            accept_not_found: false,
        }
    }

    #[test]
    fn retry_caps_and_jitter() {
        assert!(can_retry(7, 8, Duration::ZERO));
        assert!(!can_retry(8, 8, Duration::ZERO));
        assert!(!can_retry(1, 8, Duration::from_secs(600)));
        assert_eq!(backoff(1, 0.5), Duration::from_millis(1500));
        assert_eq!(backoff(3, 0.25), Duration::from_millis(4250));
        assert_eq!(backoff(8, 1.0), Duration::from_secs(30));
        assert_eq!(sender(false, 0).limit(), 8);
        assert_eq!(sender(false, 3).limit(), 3);
        let mut no_retry = sender(false, 3);
        no_retry.no_retry = true;
        assert_eq!(no_retry.limit(), 1);
    }

    #[test]
    fn a_retry_resends_the_same_request_with_fresh_signing() {
        let (url, seen) = serve(vec![500, 200]);
        let body = br#"{"displayName":"example"}"#;
        let refreshes = Cell::new(0);
        let outcome = sender(false, 0)
            .send(
                &request(&url, body),
                &mut signer("tenancy/user/fingerprint"),
                &refresh_counter(&refreshes),
            )
            .unwrap();
        assert_eq!(refreshes.get(), 0);
        assert!(matches!(outcome, Outcome::Response(response) if response.status() == 200));
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0].method, seen[1].method);
        assert_eq!(seen[0].url, seen[1].url);
        assert_eq!(seen[0].body, seen[1].body);
        assert!(seen[0].authorization.contains("tenancy/user/fingerprint"));
        assert_ne!(seen[0].request_id, seen[1].request_id);
    }

    #[test]
    fn credential_refresh_happens_once_and_does_not_consume_an_attempt() {
        let (url, seen) = serve(vec![401, 500, 200]);
        let refreshes = Cell::new(0);
        // One retry is allowed: the 401 refresh must not consume it, so the
        // transient 500 is still retried.
        let outcome = sender(true, 2)
            .send(
                &request(&url, b"{}"),
                &mut signer("old-key"),
                &refresh_counter(&refreshes),
            )
            .unwrap();
        assert_eq!(refreshes.get(), 1);
        assert!(matches!(outcome, Outcome::Response(response) if response.status() == 200));
        let seen = seen.lock().unwrap();
        assert!(seen[0].authorization.contains("old-key"));
        assert!(seen[1].authorization.contains("new-key"));
        assert!(seen[2].authorization.contains("new-key"));
    }

    #[test]
    fn non_retryable_and_exhausted_failures_are_returned_to_the_workflow() {
        let (url, seen) = serve(vec![500]);
        let mut spec = request(&url, b"{}");
        spec.retryable = false;
        let refreshes = Cell::new(0);
        let outcome = sender(false, 0)
            .send(&spec, &mut signer("key"), &refresh_counter(&refreshes))
            .unwrap();
        assert_eq!(refreshes.get(), 0);
        assert!(matches!(outcome, Outcome::Failed(_)));
        assert_eq!(seen.lock().unwrap().len(), 1);

        let (url, seen) = serve(vec![404]);
        let mut spec = request(&url, b"{}");
        spec.accept_not_found = true;
        let refreshes = Cell::new(0);
        let outcome = sender(false, 0)
            .send(&spec, &mut signer("key"), &refresh_counter(&refreshes))
            .unwrap();
        assert_eq!(refreshes.get(), 0);
        assert!(matches!(outcome, Outcome::AcceptedNotFound));
        assert_eq!(seen.lock().unwrap().len(), 1);
    }
}
