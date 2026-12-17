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

/// Whether an ordinary transient failure may be retried for one request.
///
/// The policy names the operation semantics that make a resend safe in
/// the pinned CLI: a read, or the exceptional object-metadata HEAD.
/// Every other operation is a mutation for this purpose, including
/// methods that are idempotent in general (DELETE, PUT): no broader
/// idempotency assumption is made. There is no boolean constructor, so
/// a handler cannot opt a mutation into transient retries by setting a
/// loose flag; it must name the semantics it claims.
///
/// This is distinct from the invocation's retry limit (`--no-retry` /
/// `--max-retries`, held by [`Sender`]) and from the one-time principal
/// credential refresh on a 401, which applies whatever the policy is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetryPolicy {
    eligibility: Eligibility,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Eligibility {
    Read,
    ObjectMetadata,
    Mutation,
}

impl RetryPolicy {
    /// A GET operation: resending it repeats a read.
    pub fn read() -> Self {
        Self {
            eligibility: Eligibility::Read,
        }
    }

    /// The object-metadata HEAD operations (`os object head` and
    /// `os object restore-status`): the pinned exception that retries
    /// a HEAD.
    pub fn object_metadata() -> Self {
        Self {
            eligibility: Eligibility::ObjectMetadata,
        }
    }

    /// Any other operation: an ambiguous transient failure may already
    /// have reached the service, so it is returned to the workflow
    /// after one signed request.
    pub fn mutation() -> Self {
        Self {
            eligibility: Eligibility::Mutation,
        }
    }

    /// Derive the policy from the operation being executed.
    ///
    /// `method` is the operation's method, not necessarily the wire
    /// method: the object-download probe sends HEAD for a GET operation
    /// and stays a read. `object_metadata` is the operation's metadata
    /// response kind, and only a HEAD operation may claim that
    /// exception; the flag on any other method does not opt it in.
    pub fn for_operation(method: &str, object_metadata: bool) -> Self {
        match (method, object_metadata) {
            ("GET", _) => Self::read(),
            ("HEAD", true) => Self::object_metadata(),
            _ => Self::mutation(),
        }
    }

    fn allows_transient_retry(self) -> bool {
        matches!(
            self.eligibility,
            Eligibility::Read | Eligibility::ObjectMetadata
        )
    }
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
    pub retry_policy: RetryPolicy,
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
    elapsed: fn(Instant) -> Duration,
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
            elapsed: |start| start.elapsed(),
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
                    if !request.retry_policy.allows_transient_retry()
                        || !transient
                        || !can_retry(attempt, limit, (self.elapsed)(start))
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

pub fn can_retry(attempt: i64, limit: i64, elapsed: Duration) -> bool {
    attempt < limit && elapsed < Duration::from_secs(600)
}

pub fn backoff(attempt: i64, jitter: f64) -> Duration {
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
        retries: String,
    }

    enum Reply {
        Status(u16),
        StatusBody(u16, &'static str),
        /// Close without answering: the request may have reached the
        /// service, so the failure is ambiguous.
        Drop,
    }

    /// Serve the given statuses in order, recording each request.
    fn serve(statuses: Vec<u16>) -> (Url, Arc<Mutex<Vec<Seen>>>) {
        let (url, seen, _) = serve_script(statuses.into_iter().map(Reply::Status).collect());
        (url, seen)
    }

    /// Serve a scripted reply per request, recording each signed
    /// request. A script entry that no request arrives for ends the
    /// server after a short wait, so a caller can join the handle to
    /// prove no further request was sent.
    fn serve_script(
        script: Vec<Reply>,
    ) -> (Url, Arc<Mutex<Vec<Seen>>>, std::thread::JoinHandle<()>) {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let url = Url::parse(&format!(
            "http://{}/20160918/widgets?limit=1",
            server.server_addr()
        ))
        .unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let recorded = seen.clone();
        let handle = std::thread::spawn(move || {
            for reply in script {
                let Ok(Some(mut request)) = server.recv_timeout(Duration::from_secs(1)) else {
                    break;
                };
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
                    retries: header("opc-client-retries"),
                });
                let (status, text) = match reply {
                    Reply::Status(status) => (
                        status,
                        if status == 200 {
                            "[]"
                        } else {
                            "{\"code\":\"InternalError\",\"message\":\"boom\"}"
                        },
                    ),
                    Reply::StatusBody(status, text) => (status, text),
                    Reply::Drop => continue,
                };
                let response = tiny_http::Response::from_string(text).with_status_code(status);
                request.respond(response).unwrap();
            }
        });
        (url, seen, handle)
    }

    fn sender(principal_auth: bool, max_retries: i64) -> Sender {
        Sender {
            agent: ureq::Agent::new(),
            debug: false,
            no_retry: false,
            max_retries,
            principal_auth,
            sleep: |_| {},
            elapsed: |start| start.elapsed(),
        }
    }

    fn request<'a>(url: &'a Url, body: &'a [u8]) -> Request<'a> {
        spec(url, "GET", RetryPolicy::read(), body)
    }

    fn spec<'a>(
        url: &'a Url,
        method: &'a str,
        retry_policy: RetryPolicy,
        body: &'a [u8],
    ) -> Request<'a> {
        Request {
            method,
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
            retry_policy,
            not_modified_is_error: false,
            accept_not_found: false,
        }
    }

    #[test]
    fn retry_caps_and_jitter() {
        assert!(can_retry(7, 8, Duration::ZERO));
        assert!(!can_retry(8, 8, Duration::ZERO));
        assert!(!can_retry(1, 8, Duration::from_secs(600)));
        // Attempt and elapsed boundaries, on both sides of each limit.
        assert!(!can_retry(1, 1, Duration::ZERO));
        assert!(can_retry(1, 2, Duration::from_millis(599_999)));
        assert!(!can_retry(1, 2, Duration::from_secs(600)));
        assert!(can_retry(7, 8, Duration::from_millis(599_999)));
        assert!(!can_retry(8, 8, Duration::from_millis(599_999)));
        assert_eq!(backoff(1, 0.5), Duration::from_millis(1500));
        assert_eq!(backoff(3, 0.25), Duration::from_millis(4250));
        assert_eq!(backoff(5, 1.0), Duration::from_secs(17));
        assert_eq!(backoff(6, 0.0), Duration::from_secs(30));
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
        assert!(seen[1].authorization.contains("tenancy/user/fingerprint"));
        assert_ne!(seen[0].request_id, seen[1].request_id);
        assert_eq!(seen[0].retries, "true");
        assert_eq!(seen[1].retries, "true");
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
        // The spare 200 proves the mutation is not resent: a retry
        // would succeed instead of returning the failure.
        let (url, seen) = serve(vec![500, 200]);
        let spec = spec(&url, "POST", RetryPolicy::mutation(), b"{}");
        let refreshes = Cell::new(0);
        let outcome = sender(false, 0)
            .send(&spec, &mut signer("key"), &refresh_counter(&refreshes))
            .unwrap();
        assert_eq!(refreshes.get(), 0);
        assert!(matches!(outcome, Outcome::Failed(_)));
        assert_eq!(seen.lock().unwrap().len(), 1);

        let (url, seen) = serve(vec![404, 200]);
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

    #[test]
    fn operation_semantics_derive_the_retry_policy() {
        // (operation method, object-metadata response, policy). The
        // metadata flag on a mutation does not opt it into retries,
        // and neither does a generally idempotent method.
        let cases = [
            ("GET", false, RetryPolicy::read()),
            ("GET", true, RetryPolicy::read()),
            ("HEAD", true, RetryPolicy::object_metadata()),
            ("HEAD", false, RetryPolicy::mutation()),
            ("POST", false, RetryPolicy::mutation()),
            ("POST", true, RetryPolicy::mutation()),
            ("PUT", true, RetryPolicy::mutation()),
            ("DELETE", false, RetryPolicy::mutation()),
            ("PATCH", false, RetryPolicy::mutation()),
        ];
        for (method, object_metadata, expected) in cases {
            assert_eq!(
                RetryPolicy::for_operation(method, object_metadata),
                expected,
                "{method} object_metadata={object_metadata}"
            );
        }
        assert!(RetryPolicy::read().allows_transient_retry());
        assert!(RetryPolicy::object_metadata().allows_transient_retry());
        assert!(!RetryPolicy::mutation().allows_transient_retry());
    }

    #[test]
    fn signed_request_counts_follow_the_retry_policy_matrix() {
        // (wire method, policy, statuses, signed requests, succeeds).
        // Failure cases carry a spare 200 so an unwanted resend would
        // change both the count and the outcome.
        let cases: [(&str, RetryPolicy, Vec<u16>, usize, bool); 7] = [
            ("GET", RetryPolicy::read(), vec![500, 200], 2, true),
            (
                "HEAD",
                RetryPolicy::object_metadata(),
                vec![500, 200],
                2,
                true,
            ),
            ("POST", RetryPolicy::mutation(), vec![500, 200], 1, false),
            ("PUT", RetryPolicy::mutation(), vec![503, 200], 1, false),
            ("DELETE", RetryPolicy::mutation(), vec![429, 200], 1, false),
            ("PATCH", RetryPolicy::mutation(), vec![500, 200], 1, false),
            ("HEAD", RetryPolicy::mutation(), vec![500, 200], 1, false),
        ];
        for (method, policy, statuses, signed, succeeds) in cases {
            let (url, seen) = serve(statuses);
            let refreshes = Cell::new(0);
            let outcome = sender(false, 0)
                .send(
                    &spec(&url, method, policy, b"{}"),
                    &mut signer("key"),
                    &refresh_counter(&refreshes),
                )
                .unwrap();
            assert_eq!(refreshes.get(), 0, "{method}");
            assert_eq!(
                matches!(outcome, Outcome::Response(_)),
                succeeds,
                "{method}"
            );
            let seen = seen.lock().unwrap();
            assert_eq!(seen.len(), signed, "{method}");
            for request in seen.iter() {
                assert_eq!(request.method, method);
                assert!(request.authorization.contains("key"), "{method}");
                assert_eq!(request.retries, "true", "{method}");
            }
            if signed == 2 {
                assert_ne!(seen[0].request_id, seen[1].request_id, "{method}");
            }
        }
    }

    #[test]
    fn ambiguous_mutation_failures_are_not_retried() {
        // A transient conflict and a dropped connection can both mean
        // the mutation already reached the service.
        let (url, seen, _server) = serve_script(vec![
            Reply::StatusBody(409, "{\"code\":\"IncorrectState\",\"message\":\"busy\"}"),
            Reply::Status(200),
        ]);
        let refreshes = Cell::new(0);
        let outcome = sender(false, 0)
            .send(
                &spec(&url, "POST", RetryPolicy::mutation(), b"{}"),
                &mut signer("key"),
                &refresh_counter(&refreshes),
            )
            .unwrap();
        assert!(matches!(outcome, Outcome::Failed(_)));
        assert_eq!(seen.lock().unwrap().len(), 1);

        // Joining the server proves no second signed request arrived
        // for the spare 200.
        let (url, seen, server) = serve_script(vec![Reply::Drop, Reply::Status(200)]);
        let outcome = sender(false, 0)
            .send(
                &spec(&url, "POST", RetryPolicy::mutation(), b"{}"),
                &mut signer("key"),
                &refresh_counter(&refreshes),
            )
            .unwrap();
        server.join().unwrap();
        assert!(matches!(outcome, Outcome::Failed(_)));
        assert_eq!(seen.lock().unwrap().len(), 1);

        // The same dropped connection is retried for a read.
        let (url, seen, server) = serve_script(vec![Reply::Drop, Reply::Status(200)]);
        let outcome = sender(false, 0)
            .send(
                &request(&url, b"{}"),
                &mut signer("key"),
                &refresh_counter(&refreshes),
            )
            .unwrap();
        server.join().unwrap();
        assert!(matches!(outcome, Outcome::Response(response) if response.status() == 200));
        assert_eq!(seen.lock().unwrap().len(), 2);
    }

    #[test]
    fn a_no_retry_invocation_sends_one_signed_request() {
        let (url, seen) = serve(vec![500, 200]);
        let mut sender = sender(false, 0);
        sender.no_retry = true;
        let refreshes = Cell::new(0);
        let outcome = sender
            .send(
                &request(&url, b"{}"),
                &mut signer("key"),
                &refresh_counter(&refreshes),
            )
            .unwrap();
        assert!(matches!(outcome, Outcome::Failed(_)));
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].retries, "");
    }

    #[test]
    fn a_second_401_after_refresh_and_a_transient_failure_cannot_loop() {
        // Limit 2: the refresh must not consume the budget (the 500
        // is retried), and the second 401 must not refresh again.
        let (url, seen) = serve(vec![401, 500, 401, 200]);
        let refreshes = Cell::new(0);
        let outcome = sender(true, 2)
            .send(
                &request(&url, b"{}"),
                &mut signer("old-key"),
                &refresh_counter(&refreshes),
            )
            .unwrap();
        assert_eq!(refreshes.get(), 1);
        assert!(matches!(outcome, Outcome::Failed(_)));
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 3);
        assert!(seen[0].authorization.contains("old-key"));
        assert!(seen[1].authorization.contains("new-key"));
        assert!(seen[2].authorization.contains("new-key"));
    }

    #[test]
    fn refresh_applies_whatever_the_policy_and_retry_limit() {
        // A mutation still refreshes once on a 401; its following
        // transient failure is then returned without a resend.
        let (url, seen) = serve(vec![401, 500, 200]);
        let refreshes = Cell::new(0);
        let outcome = sender(true, 0)
            .send(
                &spec(&url, "POST", RetryPolicy::mutation(), b"{}"),
                &mut signer("old-key"),
                &refresh_counter(&refreshes),
            )
            .unwrap();
        assert_eq!(refreshes.get(), 1);
        assert!(matches!(outcome, Outcome::Failed(_)));
        assert_eq!(seen.lock().unwrap().len(), 2);

        // A no-retry invocation still refreshes once on a 401.
        let (url, seen) = serve(vec![401, 200]);
        let mut sender = sender(true, 0);
        sender.no_retry = true;
        let outcome = sender
            .send(
                &request(&url, b"{}"),
                &mut signer("old-key"),
                &refresh_counter(&refreshes),
            )
            .unwrap();
        assert_eq!(refreshes.get(), 2);
        assert!(matches!(outcome, Outcome::Response(response) if response.status() == 200));
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0].retries, "");
        assert_eq!(seen[1].retries, "");
    }

    #[test]
    fn attempt_and_elapsed_boundaries_stop_the_sender() {
        // (max retries, controlled elapsed, statuses, signed, succeeds)
        let run = |max_retries: i64,
                   elapsed: fn(Instant) -> Duration,
                   statuses: Vec<u16>|
         -> (bool, usize) {
            let (url, seen) = serve(statuses);
            let mut sender = sender(false, max_retries);
            sender.elapsed = elapsed;
            let refreshes = Cell::new(0);
            let outcome = sender
                .send(
                    &request(&url, b"{}"),
                    &mut signer("key"),
                    &refresh_counter(&refreshes),
                )
                .unwrap();
            let signed = seen.lock().unwrap().len();
            (matches!(outcome, Outcome::Response(_)), signed)
        };
        // The attempt budget is exhausted before the spare 200.
        assert_eq!(
            run(2, |start| start.elapsed(), vec![500, 500, 200]),
            (false, 2)
        );
        // A user limit of one attempt sends one signed request.
        assert_eq!(run(1, |start| start.elapsed(), vec![500, 200]), (false, 1));
        // Just inside the elapsed limit the transient failure retries;
        // at the limit it does not, however much budget remains.
        assert_eq!(
            run(0, |_| Duration::from_millis(599_999), vec![500, 200]),
            (true, 2)
        );
        assert_eq!(
            run(0, |_| Duration::from_secs(600), vec![500, 200]),
            (false, 1)
        );
    }
}
