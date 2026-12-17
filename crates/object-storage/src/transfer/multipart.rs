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
    fs::File,
    io::{self, Read},
    path::Path,
};

pub use super::plan::{
    next_stdin_part, use_multipart_for, MultipartAssembly, MultipartPlan, PartRange,
};
#[cfg(test)]
use super::plan::{MAX_PARTS, MIB};

impl MultipartPlan {
    /// Plan from command values: the explicit `--part-size` MiB
    /// value when present, otherwise the caller's default.
    pub fn from_values(values: &Values, length: u64, default_mib: u64) -> Result<Self> {
        let requested = get(values, "part_size")
            .map(str::parse::<u64>)
            .transpose()
            .map_err(|_| "UsageError: --part-size must be a positive number of MiB")?;
        Ok(Self::from_mib(requested, length, default_mib)?)
    }
}

pub fn part_size(values: &Values, length: u64, default_mib: u64) -> Result<u64> {
    Ok(MultipartPlan::from_values(values, length, default_mib)?.part_size())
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
