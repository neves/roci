//! Object Storage transfers, still owned by the executable until tickets
//! 09-10 move them into `roci-object-storage`. Metadata, restore and copy
//! behavior already lives in that crate.

mod transfer;

use crate::parameters::Values;

use crate::{output::Format, signer::SigningKey, Result};
use std::{
    sync::Mutex,
    time::{Instant, SystemTime},
};
use transfer::{Body, Headers};
use url::{Position, Url};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum TransferKind {
    Put,
    ResumePut,
    BulkDelete,
    BulkDeleteVersions,
    BulkUpload,
    BulkDownload,
    Sync,
}

impl TransferKind {
    pub(crate) fn from_command(command: &str) -> Option<Self> {
        match command {
            "os object put" => Some(Self::Put),
            "os object resume-put" => Some(Self::ResumePut),
            "os object bulk-delete" => Some(Self::BulkDelete),
            "os object bulk-delete-versions" => Some(Self::BulkDeleteVersions),
            "os object bulk-upload" => Some(Self::BulkUpload),
            "os object bulk-download" => Some(Self::BulkDownload),
            "os object sync" => Some(Self::Sync),
            _ => None,
        }
    }
}

pub fn is_transfer(command: &str) -> bool {
    TransferKind::from_command(command).is_some()
}

pub fn transfer_operation(command: &str) -> &str {
    if is_transfer(command) {
        "os ns get"
    } else {
        command
    }
}

pub struct TransferClient<'a> {
    pub agent: ureq::Agent,
    pub url: Url,
    pub signer: Mutex<(String, Box<dyn SigningKey>)>,
    pub refresh: Option<&'a (dyn Fn() -> Result<crate::instance::Identity> + Sync)>,
    pub delegated: Option<&'a str>,
    pub request_id: Option<&'a str>,
    pub debug: bool,
    pub retry_limit: i64,
}

impl TransferClient<'_> {
    #[allow(clippy::too_many_arguments)]
    fn send(
        &self,
        method: &str,
        operation: &str,
        target: &str,
        headers: &Headers,
        key: Option<&crate::download::CustomerKey>,
        body: Body<'_>,
        allowed_status: Option<u16>,
    ) -> Result<ureq::Response> {
        let mut url = self.url.clone();
        crate::endpoint::set_target(&mut url, target);
        let content_type = headers
            .get("content-type")
            .map_or("application/json", String::as_str);
        let start = Instant::now();
        let mut refresh = self.refresh;
        let mut attempt = 1;
        loop {
            if self.debug {
                eprintln!(
                    "DEBUG: {method} {} (attempt {attempt})",
                    &url[..Position::AfterPort]
                );
            }
            let date = httpdate::fmt_http_date(SystemTime::now());
            let ((auth, digest), signing_id) = {
                let guard = self.signer.lock().expect("signing key lock");
                let (signer_id, signer) = &*guard;
                (
                    crate::signer::sign_request(
                        signer.as_ref(),
                        signer_id,
                        crate::signer::Request {
                            date: &date,
                            host: Some(&url[Position::BeforeHost..Position::AfterPort]),
                            target: &url[Position::BeforePath..],
                            delegated: self.delegated,
                            method,
                            content_type,
                            body: body.signing_bytes(),
                        },
                    )?,
                    signer_id.clone(),
                )
            };
            let id = self
                .request_id
                .map(str::to_owned)
                .unwrap_or_else(crate::request_id::fresh);
            let mut request = self
                .agent
                .request(method, url.as_str())
                .set("date", &date)
                .set("authorization", &auth)
                .set("opc-request-id", &id)
                .set("accept", "application/json")
                .set("content-type", content_type);
            if let Some(digest) = digest {
                request = request.set("x-content-sha256", &digest);
            }
            if self.retry_limit > 0 {
                request = request.set("opc-client-retries", "true");
            }
            if let Some(token) = self.delegated {
                request = request.set("opc-obo-token", token);
            }
            if let Some(key) = key {
                request = key.apply(request);
            }
            for (name, value) in headers {
                request = request.set(name, value);
            }
            match body.send(request) {
                Ok(response) if (200..300).contains(&response.status()) => return Ok(response),
                Ok(response) => {
                    return Err(format!("unexpected HTTP status {}", response.status()).into())
                }
                Err(error) => {
                    let error = match *error {
                        ureq::Error::Status(status, response) if Some(status) == allowed_status => {
                            return Ok(response)
                        }
                        ureq::Error::Status(401, _) if refresh.is_some() => {
                            let mut signer = self.signer.lock().expect("signing key lock");
                            let acquire = refresh.take().unwrap();
                            if signer.0 == signing_id {
                                let identity = acquire()?;
                                *signer = (identity.key_id, Box::new(identity.key));
                            }
                            continue;
                        }
                        error => error,
                    };
                    let (transient, error) = crate::service_error::format_error(
                        error,
                        method,
                        "object_storage",
                        operation,
                        &id,
                    );
                    if !transient
                        || !(matches!(method, "HEAD" | "GET") || operation == "upload_part")
                        || !crate::client::can_retry(attempt, self.retry_limit, start.elapsed())
                    {
                        return Err(error);
                    }
                    let jitter = f64::from(uuid::Uuid::new_v4().as_bytes()[0]) / 255.0;
                    std::thread::sleep(crate::client::backoff(attempt, jitter));
                    attempt += 1;
                }
            }
        }
    }
}

fn path_segment(value: &str) -> String {
    crate::operation::encode(value).replace('+', "%20")
}

fn object_target(bucket: &str, collection: &str, object: &str) -> String {
    format!("{bucket}/{collection}/{}", path_segment(object))
}

pub fn transfer(
    client: &mut TransferClient<'_>,
    kind: TransferKind,
    command: &str,
    args: &Values,
    format: &Format,
    region: Option<&str>,
    routing: crate::endpoint::Routing,
) -> Result<()> {
    let namespace = match transfer::get(args, "namespace").filter(|name| !name.is_empty()) {
        Some(name) => name.to_owned(),
        None => {
            let lookup = client
                .send(
                    "GET",
                    "get_namespace",
                    "/n",
                    &Headers::new(),
                    None,
                    Body::Empty,
                    None,
                )
                .and_then(|response| crate::namespace::decode(response.into_string()?));
            let name = lookup
                .ok()
                .and_then(|value| value.as_str().map(str::to_owned))
                .filter(|name| !name.is_empty())
                .ok_or_else(|| crate::namespace::lookup_error(command, "namespace").0)?;
            client.url = crate::endpoint::for_namespace(
                client.url.clone(),
                "objectstorage.{region}.{domain}",
                region,
                routing,
                &name,
            );
            name
        }
    };
    let bucket = format!(
        "/n/{}/b/{}",
        path_segment(&namespace),
        path_segment(&args["bucket_name"][0])
    );
    match kind {
        TransferKind::Put => transfer::put(client, &bucket, args, format),
        TransferKind::ResumePut => transfer::resume_put(client, &bucket, args, format),
        TransferKind::BulkDelete => transfer::delete(client, &bucket, args, format, false),
        TransferKind::BulkDeleteVersions => transfer::delete(client, &bucket, args, format, true),
        TransferKind::BulkUpload => transfer::bulk::upload(client, &bucket, args, format),
        TransferKind::BulkDownload => transfer::bulk::download(client, &bucket, args, format),
        TransferKind::Sync => transfer::bulk::sync(client, &bucket, args, format),
    }
}

fn with_query(mut path: String, parameters: &[(&str, &str)]) -> String {
    use std::fmt::Write;
    for (name, value) in parameters {
        let delimiter = if path.contains('?') { '&' } else { '?' };
        write!(
            path,
            "{delimiter}{name}={}",
            crate::operation::encode(value)
        )
        .expect("writing to String");
    }
    path
}

fn parallel_map<T: Sync, R: Send>(
    items: &[T],
    workers: usize,
    process: impl Fn(&T) -> R + Sync,
) -> Result<Vec<R>> {
    parallel_map_with_builder(items, workers, process, std::thread::Builder::new)
}

fn parallel_map_with_builder<T: Sync, R: Send>(
    items: &[T],
    workers: usize,
    process: impl Fn(&T) -> R + Sync,
    builder: impl Fn() -> std::thread::Builder,
) -> Result<Vec<R>> {
    if workers <= 1 || items.len() <= 1 {
        return Ok(items.iter().map(process).collect());
    }
    let size = items.len().div_ceil(workers);
    let chunks = items.len().div_ceil(size);
    let mut results = Vec::with_capacity(chunks);
    results.resize_with(chunks, Vec::new);
    let jobs = items
        .chunks(size)
        .zip(&mut results)
        .map(|(chunk, result)| {
            let process = &process;
            Box::new(move || result.extend(chunk.iter().map(process))) as Box<dyn FnOnce() + Send>
        })
        .collect();
    run_workers(jobs, &builder)?;
    Ok(results.into_iter().flatten().collect())
}

fn run_workers(
    jobs: Vec<Box<dyn FnOnce() + Send + '_>>,
    builder: &dyn Fn() -> std::thread::Builder,
) -> Result<()> {
    std::thread::scope(|scope| {
        let mut threads = Vec::with_capacity(jobs.len());
        let started = jobs.into_iter().try_for_each(|job| {
            threads.push(builder().spawn_scoped(scope, job)?);
            Ok::<_, std::io::Error>(())
        });
        let mut result = started.map_err(Into::into);
        // Join every started worker so a later panic cannot escape the scope.
        for thread in threads {
            result = result.and(
                thread
                    .join()
                    .map_err(|_| "Object Storage worker panicked".into()),
            );
        }
        result
    })
}

#[cfg(test)]
mod transfer_tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct TestKey;

    struct FailedKey;

    impl SigningKey for FailedKey {
        fn signature(&self, _: &str) -> Result<String> {
            Err("test signing failure".into())
        }
    }

    impl SigningKey for TestKey {
        fn signature(&self, _: &str) -> Result<String> {
            Ok("test-signature".into())
        }
    }

    pub(super) fn client(url: Url) -> TransferClient<'static> {
        TransferClient {
            agent: ureq::AgentBuilder::new()
                .timeout(std::time::Duration::from_secs(2))
                .build(),
            url,
            signer: Mutex::new(("old-key".into(), Box::new(TestKey))),
            refresh: None,
            delegated: None,
            request_id: None,
            debug: false,
            retry_limit: 0,
        }
    }

    #[test]
    fn authentication_failure_refreshes_the_signer_for_the_next_attempt() {
        use rsa::pkcs8::EncodePrivateKey;

        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let mut client = client(format!("http://{}", server.server_addr()).parse().unwrap());
        let refreshes = AtomicUsize::new(0);
        let refresh = || {
            refreshes.fetch_add(1, Ordering::Relaxed);
            let der = crate::instance::session_key(2048)
                .unwrap()
                .to_pkcs8_der()
                .unwrap();
            Ok(crate::instance::Identity {
                region: "us-phoenix-1".into(),
                key_id: "new-key".into(),
                key: ring::signature::RsaKeyPair::from_pkcs8(der.as_bytes()).unwrap(),
            })
        };
        client.refresh = Some(&refresh);
        client.delegated = Some("delegated-test-token");
        client.request_id = Some("request-id");
        client.debug = true;

        std::thread::scope(|scope| {
            scope.spawn(|| {
                for (key, status) in [("old-key", 401), ("new-key", 204)] {
                    let request = server
                        .recv_timeout(std::time::Duration::from_secs(3))
                        .unwrap()
                        .expect("transfer request");
                    let header = |name| {
                        request
                            .headers()
                            .iter()
                            .find(|header| header.field.equiv(name))
                            .unwrap()
                            .value
                            .as_str()
                    };
                    assert!(header("authorization").contains(&format!("keyId=\"{key}\"")));
                    assert_eq!(header("opc-obo-token"), "delegated-test-token");
                    assert_eq!(header("opc-request-id"), "request-id");
                    request.respond(tiny_http::Response::empty(status)).unwrap();
                }
            });
            let response = client
                .send(
                    "HEAD",
                    "head_object",
                    "/object",
                    &Headers::new(),
                    None,
                    Body::Empty,
                    None,
                )
                .unwrap();
            assert_eq!(response.status(), 204);
        });
        assert_eq!(refreshes.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn failed_signing_prevents_sending_a_request() {
        let mut client = client("http://127.0.0.1:1".parse().unwrap());
        client.signer = Mutex::new(("broken".into(), Box::new(FailedKey)));
        let error = client
            .send(
                "HEAD",
                "head_object",
                "/object",
                &Headers::new(),
                None,
                Body::Empty,
                None,
            )
            .unwrap_err();
        assert_eq!(error.to_string(), "test signing failure");
    }

    #[test]
    fn encrypted_transfer_sends_customer_key_headers_and_rejects_a_redirect() {
        use std::io::Write;

        let mut key_file = tempfile::NamedTempFile::new().unwrap();
        key_file
            .write_all(b"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=")
            .unwrap();
        let key = crate::download::CustomerKey::load(key_file.path().to_str().unwrap()).unwrap();
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let client = client(format!("http://{}", server.server_addr()).parse().unwrap());
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let mut request = server
                    .recv_timeout(std::time::Duration::from_secs(4))
                    .unwrap()
                    .expect("encrypted object request");
                let header = |name| {
                    request
                        .headers()
                        .iter()
                        .find(|header| header.field.equiv(name))
                        .unwrap()
                        .value
                        .as_str()
                };
                assert_eq!(header("opc-sse-customer-algorithm"), "AES256");
                assert_eq!(header("content-type"), "application/json");
                assert_eq!(header("if-match"), "fixture-etag");
                assert_eq!(
                    header("x-content-sha256"),
                    "RBNvo1WzZ4oRRq0W9+hknpT7T8If536DEMBg9hyq/4o="
                );
                let mut body = String::new();
                request.as_reader().read_to_string(&mut body).unwrap();
                assert_eq!(body, "{}");
                request.respond(tiny_http::Response::empty(302)).unwrap();
            });
            let error = client
                .send(
                    "POST",
                    "commit_multipart_upload",
                    "/object",
                    &Headers::from([("if-match".into(), "fixture-etag".into())]),
                    Some(&key),
                    Body::Json(b"{}"),
                    None,
                )
                .unwrap_err();
            assert_eq!(error.to_string(), "unexpected HTTP status 302");
        });
    }

    #[test]
    fn transfer_retries_a_listing_but_does_not_repeat_a_mutation() {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let mut client = client(format!("http://{}", server.server_addr()).parse().unwrap());
        client.retry_limit = 2;
        std::thread::scope(|scope| {
            scope.spawn(|| {
                for (method, status) in [("GET", 503), ("GET", 404), ("DELETE", 503)] {
                    let request = server
                        .recv_timeout(std::time::Duration::from_secs(4))
                        .unwrap()
                        .expect("transfer");
                    assert_eq!(request.method().as_str(), method);
                    assert!(request.headers().iter().any(|header| {
                        header.field.equiv("opc-client-retries") && header.value.as_str() == "true"
                    }));
                    request.respond(tiny_http::Response::empty(status)).unwrap();
                }
            });
            let request = |method, operation, status| {
                client.send(
                    method,
                    operation,
                    "/object",
                    &Headers::new(),
                    None,
                    Body::Empty,
                    status,
                )
            };
            assert_eq!(
                request("GET", "get_object", Some(404)).unwrap().status(),
                404
            );
            let error = request("DELETE", "delete_object", None).unwrap_err();
            assert!(error.to_string().contains("TransientServiceError"));
            assert!(server.try_recv().unwrap().is_none());
        });
    }

    #[test]
    fn authentication_failure_propagates_an_error_from_refresh() {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let mut client = client(format!("http://{}", server.server_addr()).parse().unwrap());
        client.refresh = Some(&failed_refresh);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                server
                    .recv_timeout(std::time::Duration::from_secs(3))
                    .unwrap()
                    .unwrap()
                    .respond(tiny_http::Response::empty(401))
                    .unwrap();
            });
            let error = client
                .send(
                    "HEAD",
                    "head_object",
                    "/object",
                    &Headers::new(),
                    None,
                    Body::Empty,
                    None,
                )
                .unwrap_err();
            assert_eq!(error.to_string(), "test refresh failure");
        });
    }

    #[test]
    fn a_signer_already_refreshed_by_a_peer_is_reused() {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let mut client = client(format!("http://{}", server.server_addr()).parse().unwrap());
        // Sending a second request successfully also proves this was not called.
        client.refresh = Some(&failed_refresh);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                for (signing_id, status) in [("old-key", 401), ("new-key", 204)] {
                    let request = server
                        .recv_timeout(std::time::Duration::from_secs(3))
                        .unwrap()
                        .unwrap();
                    let authorization = request
                        .headers()
                        .iter()
                        .find(|header| header.field.equiv("authorization"))
                        .unwrap();
                    assert!(authorization
                        .value
                        .as_str()
                        .contains(&format!("keyId=\"{signing_id}\"")));
                    client.signer.lock().unwrap().0 = "new-key".into();
                    request.respond(tiny_http::Response::empty(status)).unwrap();
                }
            });
            let response = client
                .send(
                    "HEAD",
                    "head_object",
                    "/object",
                    &Headers::new(),
                    None,
                    Body::Empty,
                    None,
                )
                .unwrap();
            assert_eq!(response.status(), 204);
        });
    }

    fn failed_refresh() -> Result<crate::instance::Identity> {
        Err("test refresh failure".into())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn parallel_map_propagates_thread_creation_errors() {
        let map = |workers, fail| {
            let first = std::cell::Cell::new(true);
            parallel_map_with_builder(
                &[1, 2],
                workers,
                |n| *n,
                || {
                    let builder = std::thread::Builder::new();
                    // This stack cannot fit in the process address space.
                    if !first.replace(false) && fail {
                        builder.stack_size(usize::MAX / 2)
                    } else {
                        builder
                    }
                },
            )
        };
        let error = map(2, true).unwrap_err();
        assert!(error.downcast::<std::io::Error>().is_ok());
        assert_eq!(map(2, false).unwrap(), [1, 2]);
        assert_eq!(map(1, true).unwrap(), [1, 2]);
    }

    #[test]
    fn parallel_workers_preserve_input_order_and_report_panics() {
        let squares = parallel_map(&[3, 1, 2], 2, |n| n * n).unwrap();
        assert_eq!(squares, [9, 1, 4]);
        let error = parallel_map(&[1, 2], 2, |n| assert_eq!(*n, 2)).unwrap_err();
        assert_eq!(error.to_string(), "Object Storage worker panicked");
    }

    #[test]
    fn parallel_workers_report_multiple_panics_as_an_error() {
        let error = parallel_map(&[1, 2], 2, |_| panic!("worker failed")).unwrap_err();
        assert_eq!(error.to_string(), "Object Storage worker panicked");
    }

    #[test]
    fn transfer_routing_distinguishes_bulk_deletion_from_other_commands() {
        assert_eq!(TransferKind::from_command("os bucket list"), None);
        assert_eq!(TransferKind::from_command("os object delete"), None);
        assert_eq!(
            TransferKind::from_command("os object bulk-delete"),
            Some(TransferKind::BulkDelete)
        );
        assert_eq!(
            TransferKind::from_command("os object bulk-delete-versions"),
            Some(TransferKind::BulkDeleteVersions)
        );
    }
}
