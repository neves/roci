use super::upload::*;
use super::{
    flag, get, object_target, parallel_map, render, with_query, Body, Headers, TransferClient,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use md5::{Digest, Md5};
use roci_cli_engine::{download::CustomerKey, output::Format, parameters::Values, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Read},
    path::Path,
};

const MIB: u64 = 1024 * 1024;
const MAX_PARTS: u64 = 10_000;

/// Byte range of one planned multipart part. Part numbers start
/// at 1; ranges are contiguous and cover the payload exactly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartRange {
    pub number: u64,
    pub offset: u64,
    pub length: u64,
}

/// Multipart part planning for one payload.
///
/// The contract every multipart consumer relies on: the part size
/// is a positive number of MiB, raised when needed so the payload
/// needs at most 10,000 parts, and arithmetic overflow is a
/// controlled usage error rather than a wrapped size. Ranges
/// `1..=count` are contiguous, nonoverlapping and cover exactly
/// `length` bytes (a short last part included); a zero-length
/// payload plans zero parts. Property-tested in
/// `crates/object-storage/tests/property_multipart.rs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MultipartPlan {
    length: u64,
    part_size: u64,
    count: u64,
}

impl MultipartPlan {
    /// Plan from an explicit `--part-size` MiB value (or the
    /// caller's default), raising it to respect the part limit.
    pub fn from_mib(requested_mib: Option<u64>, length: u64, default_mib: u64) -> Result<Self> {
        let requested = requested_mib.unwrap_or(default_mib);
        let mib = requested.max(length.div_ceil(MAX_PARTS * MIB));
        let bytes = mib
            .checked_mul(MIB)
            .filter(|bytes| *bytes > 0 && requested > 0)
            .ok_or("UsageError: --part-size must be a positive number of MiB")?;
        Self::with_part_size(length, bytes)
    }

    /// Plan from a part size already expressed in bytes. A zero
    /// size or a payload needing more than 10,000 parts is a
    /// controlled error, never a wrapped or truncated plan.
    pub fn with_part_size(length: u64, part_size: u64) -> Result<Self> {
        if part_size == 0 {
            return Err("UsageError: --part-size must be a positive number of MiB".into());
        }
        let count = length.div_ceil(part_size);
        if count > MAX_PARTS {
            return Err("Multipart upload exceeds 10000 parts".into());
        }
        Ok(Self {
            length,
            part_size,
            count,
        })
    }

    pub fn part_size(&self) -> u64 {
        self.part_size
    }

    pub fn count(&self) -> u64 {
        self.count
    }

    /// Range of part `number`, or `None` outside `1..=count`.
    pub fn range(&self, number: u64) -> Option<PartRange> {
        if !(1..=self.count).contains(&number) {
            return None;
        }
        // `offset < length` by construction, so neither the
        // multiplication nor the subtraction can overflow.
        let offset = (number - 1) * self.part_size;
        Some(PartRange {
            number,
            offset,
            length: (self.length - offset).min(self.part_size),
        })
    }

    /// Every planned range, in part-number order.
    pub fn ranges(&self) -> Vec<PartRange> {
        (1..=self.count)
            .map(|number| self.range(number).expect("part in plan"))
            .collect()
    }
}

/// Assembly of one multipart upload's completed parts.
///
/// Prior parts are reused through `resume` (validated against the
/// plan: in range, not duplicated, and the recorded size must
/// match the planned range), newly uploaded parts are added
/// through `record` in whatever order workers finish, and
/// `finish` releases the parts in part-number order only when
/// every planned part is present — a missing or failed required
/// part therefore prevents a completion request. Property-tested
/// in `crates/object-storage/tests/property_multipart.rs`.
pub struct MultipartAssembly<T> {
    plan: MultipartPlan,
    completed: BTreeMap<u64, T>,
}

impl<T> MultipartAssembly<T> {
    pub fn new(plan: MultipartPlan) -> Self {
        Self {
            plan,
            completed: BTreeMap::new(),
        }
    }

    /// Planned ranges not yet completed, in part-number order:
    /// exactly the parts a fresh or resumed upload must send.
    pub fn pending(&self) -> Vec<PartRange> {
        self.plan
            .ranges()
            .into_iter()
            .filter(|range| !self.completed.contains_key(&range.number))
            .collect()
    }

    /// Reuse a part already on the server, validating it against
    /// the plan before it can be committed.
    pub fn resume(&mut self, number: u64, size: Option<u64>, part: T) -> Result<()> {
        let Some(range) = self.plan.range(number) else {
            return Err("ValueError: There are more parts on the server than parts to resume, please check the upload ID.".into());
        };
        if self.completed.contains_key(&number) {
            return Err("ValueError: There are more parts on the server than parts to resume, please check the upload ID.".into());
        }
        if let Some(actual) = size.filter(|actual| *actual != range.length) {
            let mib = actual as f64 / MIB as f64;
            return Err(format!("ValueError: Cannot resume upload with different part size. Parts were uploaded with a part size of {mib:?} MiB").into());
        }
        self.completed.insert(number, part);
        Ok(())
    }

    /// Record a newly uploaded part, in worker completion order.
    pub fn record(&mut self, number: u64, part: T) -> Result<()> {
        if self.plan.range(number).is_none() || self.completed.contains_key(&number) {
            return Err(format!("Multipart upload returned an unexpected part {number}").into());
        }
        self.completed.insert(number, part);
        Ok(())
    }

    /// Release the completed parts in part-number order for the
    /// commit request, or fail naming the first missing part.
    pub fn finish(self) -> Result<Vec<T>> {
        if let Some(missing) = (1..=self.plan.count).find(|n| !self.completed.contains_key(n)) {
            return Err(format!("Multipart upload is missing part {missing}").into());
        }
        Ok(self.completed.into_values().collect())
    }
}

impl MultipartPlan {
    /// Plan from command values: the explicit `--part-size` MiB
    /// value when present, otherwise the caller's default.
    pub fn from_values(values: &Values, length: u64, default_mib: u64) -> Result<Self> {
        let requested = get(values, "part_size")
            .map(str::parse::<u64>)
            .transpose()
            .map_err(|_| "UsageError: --part-size must be a positive number of MiB")?;
        Self::from_mib(requested, length, default_mib)
    }
}

pub fn part_size(values: &Values, length: u64, default_mib: u64) -> Result<u64> {
    Ok(MultipartPlan::from_values(values, length, default_mib)?.part_size())
}

/// Whether a payload uses multipart upload. OCI compares the
/// explicit MiB threshold with the file's byte count, so an
/// explicit `--part-size 1` makes every file longer than one byte
/// multipart; without it the threshold is the part size in bytes.
pub fn use_multipart_for(
    explicit_part_size: bool,
    no_multipart: bool,
    length: u64,
    part_size: u64,
) -> bool {
    let threshold = if explicit_part_size {
        part_size / MIB
    } else {
        part_size
    };
    !no_multipart && length > threshold
}

pub(super) fn use_multipart(values: &Values, length: u64, part_size: u64) -> bool {
    use_multipart_for(
        values.contains_key("part_size"),
        flag(values, "no_multipart"),
        length,
        part_size,
    )
}

fn create(
    client: &TransferClient<'_>,
    bucket: &str,
    name: &str,
    path: &Path,
    options: &UploadOptions<'_>,
    mut headers: Headers,
) -> Result<String> {
    let mut details = json!({"object": name});
    if let Some(value) = content_type(options.values, path) {
        details["contentType"] = value.into();
    }
    for (wire, option) in [
        ("contentLanguage", "content_language"),
        ("contentEncoding", "content_encoding"),
        ("contentDisposition", "content_disposition"),
        ("cacheControl", "cache_control"),
        ("storageTier", "storage_tier"),
    ] {
        if let Some(value) = get(options.values, option) {
            details[wire] = value.into();
        }
    }
    if !options.metadata.is_empty() {
        details["metadata"] = Value::Object(
            options
                .metadata
                .iter()
                .map(|(key, value)| {
                    let key = if key.starts_with("opc-meta-") {
                        key.clone()
                    } else {
                        format!("opc-meta-{key}")
                    };
                    (key, metadata_text(value).into())
                })
                .collect(),
        );
    }
    headers.extend(supplied_headers(
        options.values,
        &["opc-sse-kms-key-id", "opc-checksum-algorithm"],
    ));
    let payload = details.to_string();
    #[derive(Deserialize)]
    struct Created {
        #[serde(rename = "uploadId")]
        upload_id: String,
    }
    let response = client.send(
        "POST",
        "create_multipart_upload",
        &format!("{bucket}/u"),
        &headers,
        options.key.as_ref(),
        Body::Json(payload.as_bytes()),
        None,
    )?;
    let result: Created = serde_json::from_reader(response.into_reader())?;
    if result.upload_id.is_empty() {
        return Err("Object Storage returned an empty upload ID".into());
    }
    Ok(result.upload_id)
}

struct Upload<'a> {
    client: &'a TransferClient<'a>,
    target: String,
    key: Option<&'a CustomerKey>,
}

#[derive(serde::Serialize)]
struct UploadedPart {
    #[serde(rename = "partNum")]
    number: u64,
    etag: String,
    #[serde(skip)]
    md5: Option<[u8; 16]>,
}

impl Upload<'_> {
    fn new<'a>(
        client: &'a TransferClient<'a>,
        bucket: &str,
        name: &str,
        id: &str,
        key: Option<&'a CustomerKey>,
    ) -> Upload<'a> {
        Upload {
            client,
            target: with_query(object_target(bucket, "u", name), &[("uploadId", id)]),
            key,
        }
    }

    fn part(&self, number: u64, body: Body<'_>, mut headers: Headers) -> Result<UploadedPart> {
        headers.insert("content-type".into(), "application/octet-stream".into());
        let target = with_query(
            self.target.clone(),
            &[("uploadPartNum", &number.to_string())],
        );
        let response = self.client.send(
            "PUT",
            "upload_part",
            &target,
            &headers,
            self.key,
            body,
            None,
        )?;
        let etag = response
            .header("etag")
            .ok_or("Upload part response did not include an ETag")?;
        Ok(UploadedPart {
            number,
            etag: etag.to_owned(),
            md5: None,
        })
    }

    fn commit(&self, parts: &[UploadedPart]) -> Result<ureq::Response> {
        let payload = json!({"partsToCommit":parts,"partsToExclude":[]}).to_string();
        self.client.send(
            "POST",
            "commit_multipart_upload",
            &self.target,
            &Headers::new(),
            None,
            Body::Json(payload.as_bytes()),
            None,
        )
    }

    fn abort(&self) -> Result<()> {
        self.client.send(
            "DELETE",
            "abort_multipart_upload",
            &self.target,
            &Headers::new(),
            None,
            Body::Empty,
            None,
        )?;
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
pub fn put_file(
    client: &TransferClient<'_>,
    bucket: &str,
    name: &str,
    path: &Path,
    file: &File,
    plan: MultipartPlan,
    options: &UploadOptions<'_>,
    conditions: Headers,
    progress: bool,
) -> Result<(ureq::Response, Option<String>)> {
    for name in [
        "content-md5",
        "opc_content_sha256",
        "opc_content_sha384",
        "opc_content_crc32c",
    ] {
        if get(options.values, &name.replace('-', "_")).is_some() {
            eprintln!("Warning: The --{name} option cannot be used with multipart uploads. It will be ignored.");
        }
    }
    let id = create(client, bucket, name, path, options, conditions)?;
    if progress {
        eprintln!(
            "Upload ID: {id}\nSplit file into {} parts for upload.",
            plan.count()
        );
    }
    let upload = Upload::new(client, bucket, name, &id, options.key.as_ref());
    let parts = file_parts(&upload, file, options.values, MultipartAssembly::new(plan));
    if progress {
        eprintln!("Uploading object");
    }
    let parts = parts?;
    flag(options.values, "verify_checksum")
        .then(|| multipart_md5(&parts))
        .transpose()
        .and_then(|md5| upload.commit(&parts).map(|response| (response, md5)))
}

fn multipart_md5(parts: &[UploadedPart]) -> Result<String> {
    let mut digest = Md5::new();
    for part in parts {
        let sum = part
            .md5
            .ok_or("Local MD5 checksum was not calculated for an upload part")?;
        digest.update(sum);
    }
    Ok(format!(
        "{}-{}",
        STANDARD.encode(digest.finalize()),
        parts.len()
    ))
}

fn file_parts(
    upload: &Upload<'_>,
    file: &File,
    values: &Values,
    mut assembly: MultipartAssembly<UploadedPart>,
) -> Result<Vec<UploadedPart>> {
    let pending = assembly.pending();
    let workers = if flag(values, "disable_parallel_uploads") {
        1
    } else {
        get(values, "parallel_upload_count")
            .and_then(|value| value.parse().ok())
            .unwrap_or(10)
    };
    let uploaded = parallel_map(&pending, workers, |range| {
        let (number, offset, length) = (range.number, range.offset, range.length);
        let body = Body::File(file, offset, length);
        let mut headers = Headers::new();
        if let Some(algorithm) = get(values, "opc_checksum_algorithm") {
            headers.insert("opc-checksum-algorithm".into(), algorithm.into());
            checksum_header(
                algorithm,
                &mut RangeReader {
                    file,
                    offset,
                    remaining: length,
                },
                &mut headers,
            )
            .map_err(|error| error.to_string())?;
        }
        let md5 = if flag(values, "verify_checksum") {
            let mut digest = Md5::new();
            io::copy(
                &mut RangeReader {
                    file,
                    offset,
                    remaining: length,
                },
                &mut digest,
            )
            .map_err(|error| error.to_string())?;
            Some(digest.finalize().into())
        } else {
            None
        };
        let mut part = upload
            .part(number, body, headers)
            .map_err(|error| error.to_string())?;
        part.md5 = md5;
        Ok::<_, String>(part)
    })?;
    for result in uploaded {
        let part = result?;
        // Pending ranges are unique and in plan, so a worker
        // result always records; `finish` still guards completion.
        assembly
            .record(part.number, part)
            .expect("uploaded part was pending");
    }
    assembly.finish()
}

pub(super) fn put_stdin(
    client: &TransferClient<'_>,
    bucket: &str,
    name: &str,
    options: &UploadOptions<'_>,
    conditions: Headers,
) -> Result<ureq::Response> {
    let size = part_size(options.values, 0, 10)?;
    let id = create(
        client,
        bucket,
        name,
        Path::new(name),
        options,
        conditions.clone(),
    )?;
    let upload = Upload::new(client, bucket, name, &id, options.key.as_ref());
    let parts = match read_parts(&mut io::stdin().lock(), size, &mut |number, bytes| {
        let headers = [("content-md5".into(), STANDARD.encode(Md5::digest(bytes)))].into();
        upload.part(number, Body::Bytes(bytes), headers)
    }) {
        Ok(parts) => parts,
        Err(error) => {
            if let Err(abort_error) = upload.abort() {
                eprintln!("Could not abort upload {id}: {abort_error}");
            }
            return Err(error);
        }
    };
    if parts.is_empty() {
        upload.abort()?;
        let target = object_target(bucket, "o", name);
        let mut headers = options.single_headers(Path::new(name), conditions);
        if content_type(options.values, Path::new(name)).is_none() {
            headers.insert("content-type".into(), "application/json".into());
        }
        return client.send(
            "PUT",
            "put_object",
            &target,
            &headers,
            options.key.as_ref(),
            Body::Bytes(&[]),
            None,
        );
    }
    let response = upload.commit(&parts)?;
    eprintln!("Uploading object part");
    Ok(response)
}

type UploadPart<'a> = dyn FnMut(u64, &[u8]) -> Result<UploadedPart> + 'a;

fn read_parts(
    source: &mut dyn Read,
    size: u64,
    upload: &mut UploadPart<'_>,
) -> Result<Vec<UploadedPart>> {
    let mut parts = Vec::new();
    loop {
        let mut bytes = Vec::new();
        (&mut *source).take(size).read_to_end(&mut bytes)?;
        if bytes.is_empty() {
            return Ok(parts);
        }
        parts.push(next_stdin_part(parts.len() as u64).and_then(|number| upload(number, &bytes))?);
    }
}

/// Next sequential part number for a stdin upload of unknown
/// length, refusing to submit beyond the 10,000-part limit.
pub fn next_stdin_part(completed: u64) -> Result<u64> {
    if completed >= MAX_PARTS {
        return Err("Multipart stdin upload exceeds 10000 parts".into());
    }
    Ok(completed + 1)
}

pub(super) fn resume_put(
    client: &TransferClient<'_>,
    bucket: &str,
    values: &Values,
    format: &Format,
) -> Result<()> {
    upload_options(values)?;
    let path = Path::new(get(values, "file").unwrap());
    if path == Path::new("-") {
        return Err("UsageError: Stdin is not supported by resume-put".into());
    }
    let name = object_name(values, path)?;
    let (file, length) = open_file(path)?;
    if length == 0 {
        return Ok(());
    }
    let plan = MultipartPlan::from_values(values, length, 128)?;
    let upload = Upload::new(
        client,
        bucket,
        name,
        get(values, "upload_id").unwrap(),
        None,
    );
    eprintln!("Uploading object");
    let parts = uploaded_parts(&upload, plan)?;
    let parts = file_parts(&upload, &file, values, parts)?;
    let response = upload.commit(&parts)?;
    render(display_headers(&response, PUT_HEADERS), format)
}

fn uploaded_parts(
    upload: &Upload<'_>,
    plan: MultipartPlan,
) -> Result<MultipartAssembly<UploadedPart>> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Uploaded {
        part_number: u64,
        etag: String,
        size: Option<u64>,
    }
    let mut target = upload.target.clone();
    let mut seen = std::collections::HashSet::new();
    let mut parts = MultipartAssembly::new(plan);
    loop {
        let response = upload.client.send(
            "GET",
            "list_multipart_upload_parts",
            &target,
            &Headers::new(),
            None,
            Body::Empty,
            None,
        )?;
        let next = response
            .header("opc-next-page")
            .filter(|token| !token.is_empty())
            .map(str::to_owned);
        let page: Vec<Uploaded> = serde_json::from_reader(response.into_reader())?;
        for part in page {
            parts.resume(
                part.part_number,
                part.size,
                UploadedPart {
                    number: part.part_number,
                    etag: part.etag,
                    md5: None,
                },
            )?;
        }
        let Some(next) = next else { return Ok(parts) };
        if !seen.insert(next.clone()) {
            return Err("Object Storage returned a repeated multipart page token".into());
        }
        target = with_query(upload.target.clone(), &[("page", &next)]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stdin_upload_does_not_submit_more_than_the_supported_parts() {
        let mut input = io::repeat(0).take(MAX_PARTS + 1);
        let mut submitted = 0;
        let error = read_parts(&mut input, 1, &mut |number, bytes| {
            submitted += 1;
            assert_eq!(number, submitted);
            assert_eq!(bytes, [0]);
            Ok(UploadedPart {
                number,
                etag: "fixture".into(),
                md5: None,
            })
        })
        .err()
        .unwrap();
        assert_eq!(submitted, MAX_PARTS);
        assert!(error.to_string().contains("10000 parts"));
    }
    use super::super::tests::client;

    #[test]
    fn multipart_checksum_combines_local_part_digests_in_upload_order() {
        let parts = [
            UploadedPart {
                number: 1,
                etag: "first".into(),
                md5: Some(Md5::digest(b"a").into()),
            },
            UploadedPart {
                number: 2,
                etag: "second".into(),
                md5: Some(Md5::digest(b"b").into()),
            },
        ];
        assert_eq!(multipart_md5(&parts).unwrap(), "luAkuiB0/nfo6WW6Q6cEvg==-2");
    }

    #[test]
    fn part_size_validates_mib_values_and_respects_the_service_limit() {
        for invalid in ["-1", "0", "not-a-size", "18446744073709551615"] {
            let values = Values::from([("part_size".into(), vec![invalid.into()])]);
            assert!(part_size(&values, 1, 128)
                .unwrap_err()
                .to_string()
                .contains("positive number of MiB"));
        }
        assert_eq!(
            part_size(&Values::new(), MIB * MAX_PARTS + 1, 1).unwrap(),
            2 * MIB
        );
    }

    #[test]
    fn stdin_parts_stop_at_the_service_limit() {
        assert_eq!(next_stdin_part(MAX_PARTS - 1).unwrap(), MAX_PARTS);
        assert_eq!(
            next_stdin_part(MAX_PARTS).unwrap_err().to_string(),
            "Multipart stdin upload exceeds 10000 parts"
        );
    }

    #[test]
    fn stdin_upload_does_not_send_a_part_beyond_the_service_limit() {
        let input = vec![0; MAX_PARTS as usize + 1];
        let mut uploaded = 0;
        let error = read_parts(&mut input.as_slice(), 1, &mut |number, bytes| {
            assert_eq!(bytes, [0]);
            uploaded += 1;
            assert_eq!(number, uploaded);
            Ok(UploadedPart {
                number,
                etag: "part".into(),
                md5: None,
            })
        })
        .err()
        .unwrap();
        assert_eq!(uploaded, MAX_PARTS);
        assert_eq!(
            error.to_string(),
            "Multipart stdin upload exceeds 10000 parts"
        );
    }

    #[test]
    fn verified_upload_requires_a_local_checksum_for_each_part() {
        let part = UploadedPart {
            number: 1,
            etag: "etag".into(),
            md5: None,
        };
        assert!(multipart_md5(&[part])
            .unwrap_err()
            .to_string()
            .contains("Local MD5 checksum"));
    }

    #[test]
    fn file_upload_without_progress_still_creates_and_commits_all_parts() {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let client = client(format!("http://{}", server.server_addr()).parse().unwrap());
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), b"ab").unwrap();
        let values = Values::from([("disable_parallel_uploads".into(), vec!["true".into()])]);
        let options = UploadOptions::new(&values).unwrap();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                for (method, path, body, response) in [
                    ("POST", "/bucket/u", r#"{"object":"object"}"#, r#"{"uploadId":"id"}"#),
                    ("PUT", "/bucket/u/object?uploadId=id&uploadPartNum=1", "a", ""),
                    ("PUT", "/bucket/u/object?uploadId=id&uploadPartNum=2", "b", ""),
                    ("POST", "/bucket/u/object?uploadId=id", r#"{"partsToCommit":[{"partNum":1,"etag":"part"},{"partNum":2,"etag":"part"}],"partsToExclude":[]}"#, ""),
                ] {
                    let mut request = server.recv_timeout(std::time::Duration::from_secs(3)).unwrap().expect("upload request");
                    assert_eq!(request.method().as_str(), method);
                    assert_eq!(request.url(), path);
                    let mut received = String::new();
                    request.as_reader().read_to_string(&mut received).unwrap();
                    assert_eq!(received, body);
                    request.respond(tiny_http::Response::from_string(response)
                        .with_header(tiny_http::Header::from_bytes("etag","part").unwrap())).unwrap();
                }
            });
            let (_, checksum) = put_file(
                &client,
                "/bucket",
                "object",
                file.path(),
                file.as_file(),
                MultipartPlan::with_part_size(2, 1).unwrap(),
                &options,
                Headers::new(),
                false,
            )
            .unwrap();
            assert_eq!(checksum, None);
        });
    }

    #[test]
    fn a_truncated_upload_source_fails_during_either_checksum() {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let client = client(format!("http://{}", server.server_addr()).parse().unwrap());
        let upload = Upload::new(&client, "/bucket", "object", "active", None);
        let file = tempfile::tempfile().unwrap();
        for (name, value) in [
            ("opc_checksum_algorithm", "SHA256"),
            ("verify_checksum", "true"),
        ] {
            let values = Values::from([(name.into(), vec![value.into()])]);
            let error = file_parts(
                &upload,
                &file,
                &values,
                MultipartAssembly::new(MultipartPlan::with_part_size(1, 1).unwrap()),
            )
            .err()
            .unwrap();
            assert_eq!(error.to_string(), "upload source shrank during transfer");
            assert!(server.try_recv().unwrap().is_none());
        }
    }
}
