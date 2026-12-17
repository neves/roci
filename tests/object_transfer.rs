mod support;

use serde_json::json;
use std::process::Command;

fn command(args: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
    command
        .env_clear()
        .envs(std::env::vars().filter(|(name, _)| name == "LLVM_PROFILE_FILE"))
        .args(args.split_whitespace());
    command
}

#[test]
fn put_resolves_a_missing_namespace_and_uploads_binary_with_the_basename() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("test.bin");
    let bytes = &[0, 255, 65, 10];
    std::fs::write(&file, bytes).unwrap();
    let mut command = command("os object put -bn demo --force --file");
    command.arg(&file);
    let exchange = serde_json::from_value(json!({
        "namespaces": ["store"],
        "path": "/n/store/b/demo/o/test.bin",
        "method": "PUT",
        "headers": {"content-type": "application/octet-stream"},
        "body_bytes": bytes,
        "unsignedBody": true,
        "reply": null,
        "responseHeaders": {"etag": "test-etag", "opc-content-md5": "test-md5"}
    }))
    .unwrap();
    let output = support::run(&mut command, &exchange).unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stderr, b"Uploading object\n");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap(),
        json!({"etag": "test-etag", "opc-content-md5": "test-md5"})
    );
}

#[test]
fn bulk_delete_dry_run_retries_a_transient_listing_error() {
    let mut command = command("os object bulk-delete -ns store -bn demo --dry-run --max-retries 2");
    let exchange = serde_json::from_value(json!({
        "path": "/n/store/b/demo/o?limit=1000&fields=name",
        "prior": [503],
        "reply": {"objects": [{"name": "only-listed"}]}
    }))
    .unwrap();
    let output = support::run(&mut command, &exchange).unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap(),
        json!({"delete-failures": {}, "deleted-objects": ["only-listed"]})
    );
}

fn run_steps(command: &mut Command, steps: &[serde_json::Value]) -> std::process::Output {
    run_steps_before_reply(command, steps, |_| {})
}

fn run_steps_before_reply(
    command: &mut Command,
    steps: &[serde_json::Value],
    before_reply: impl Fn(usize) + Sync,
) -> std::process::Output {
    use tiny_http::{Header, Response, Server};

    let home = support::home(&serde_json::from_value(json!({"path": "/", "reply": null})).unwrap());
    let server = Server::http("127.0.0.1:0").unwrap();
    let host = server.server_addr().to_string();
    command
        .env("HOME", home.path())
        .env("USERPROFILE", home.path())
        .args(["--endpoint", &format!("http://{host}"), "--no-retry"]);
    std::thread::scope(|scope| {
        let handler = scope.spawn(|| {
            let mut requests = server.incoming_requests();
            for (index, step) in steps.iter().enumerate() {
                let Some(mut request) = requests.next() else {
                    return Err(format!("missing request to {}", step["path"]));
                };
                let expected_body = step["body_bytes"].as_array().map_or_else(
                    || step["body"].as_str().unwrap_or("").as_bytes().to_vec(),
                    |bytes| {
                        bytes
                            .iter()
                            .map(|byte| byte.as_u64().unwrap() as u8)
                            .collect()
                    },
                );
                let mut actual_body = Vec::new();
                request.as_reader().read_to_end(&mut actual_body).unwrap();
                assert!(
                    actual_body == expected_body,
                    "unexpected payload for {}",
                    request.url()
                );
                if let Some(headers) = step["headers"].as_object() {
                    for (name, expected) in headers {
                        let actual = request.headers().iter().find(|header| {
                            header.field.as_str().as_str().eq_ignore_ascii_case(name)
                        });
                        assert_eq!(
                            actual.map(|h| h.value.as_str()),
                            expected.as_str(),
                            "header {name}"
                        );
                    }
                }
                let mut fields = step.clone();
                let fields_map = fields.as_object_mut().unwrap();
                let binary = fields_map.remove("binaryReply");
                let repeat = fields_map
                    .remove("repeatReply")
                    .and_then(|value| value.as_u64());
                let exchange: support::Exchange = serde_json::from_value(fields).unwrap();
                support::verify(
                    &request,
                    &exchange.path,
                    &host,
                    true,
                    &exchange,
                    false,
                    None,
                )?;
                let data = match binary {
                    Some(value) => serde_json::from_value(value).unwrap(),
                    None => serde_json::to_vec(&step["reply"]).unwrap(),
                };
                let (body, length): (Box<dyn std::io::Read + Send>, _) =
                    if let Some(length) = repeat {
                        use std::io::Read;
                        (
                            Box::new(std::io::repeat(b'a').take(length)),
                            length as usize,
                        )
                    } else {
                        let len = data.len();
                        (Box::new(std::io::Cursor::new(data)), len)
                    };
                let mut response = Response::new(
                    tiny_http::StatusCode(step["status"].as_u64().unwrap_or(200) as u16),
                    Vec::new(),
                    body,
                    Some(length),
                    None,
                );
                if let Some(headers) = step["responseHeaders"].as_object() {
                    for (name, value) in headers {
                        response = response.with_header(
                            Header::from_bytes(name.as_str(), value.as_str().unwrap()).unwrap(),
                        );
                    }
                }
                before_reply(index);
                request.respond(response).unwrap();
            }
            if let Some(request) = requests.next() {
                return Err(format!(
                    "unexpected request: {} {}",
                    request.method(),
                    request.url()
                ));
            }
            Ok(())
        });
        let output = command.output().unwrap();
        server.unblock();
        handler
            .join()
            .unwrap()
            .unwrap_or_else(|error| panic!("{error}; {output:?}"));
        output
    })
}

#[test]
fn multipart_put_creates_upload_sends_parts_and_commits_etags_in_order() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("data");
    let first = vec![0xff; 1024 * 1024];
    let second = vec![0, 1];
    std::fs::write(&file, [&first[..], &second[..]].concat()).unwrap();
    let mut command = command("os object put -ns store -bn demo --force --part-size 1 --disable-parallel-uploads --name a/b --file");
    command.arg(&file);
    let output = run_steps(
        &mut command,
        &[
            json!({"path":"/n/store/b/demo/u", "method":"POST", "body":r#"{"object":"a/b"}"#, "reply":{"uploadId":"upload+"}}),
            json!({"path":"/n/store/b/demo/u/a%2Fb?uploadId=upload%2B&uploadPartNum=1", "method":"PUT",
            "headers":{"content-type":"application/octet-stream"}, "unsignedBody":true, "body_bytes":first,
            "responseHeaders":{"etag":"one"}, "reply":null}),
            json!({"path":"/n/store/b/demo/u/a%2Fb?uploadId=upload%2B&uploadPartNum=2", "method":"PUT",
            "headers":{"content-type":"application/octet-stream"}, "unsignedBody":true, "body_bytes":second,
            "responseHeaders":{"etag":"two"}, "reply":null}),
            json!({"path":"/n/store/b/demo/u/a%2Fb?uploadId=upload%2B", "method":"POST",
            "body":r#"{"partsToCommit":[{"partNum":1,"etag":"one"},{"partNum":2,"etag":"two"}],"partsToExclude":[]}"#,
            "responseHeaders":{"etag":"all"}, "reply":null}),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap(),
        json!({"etag":"all"})
    );
}

#[test]
fn multipart_put_compares_the_committed_checksum_to_local_bytes() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use md5::{Digest, Md5};

    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("data");
    let first = vec![3; 1024 * 1024];
    let second = vec![4, 5];
    std::fs::write(&file, [&first[..], &second[..]].concat()).unwrap();
    let wrong = Md5::digest(b"wrong data");
    let aggregate = format!(
        "{}-2",
        STANDARD.encode(Md5::digest([&wrong[..], &wrong[..]].concat()))
    );
    let mut command = command("os object put -ns store -bn demo --force --part-size 1 --disable-parallel-uploads --verify-checksum --file");
    command.arg(&file);
    let output = run_steps(
        &mut command,
        &[
            json!({"path":"/n/store/b/demo/u","method":"POST","body":r#"{"object":"data"}"#,"reply":{"uploadId":"upload"}}),
            json!({"path":"/n/store/b/demo/u/data?uploadId=upload&uploadPartNum=1","method":"PUT","body_bytes":first,
            "headers":{"content-type":"application/octet-stream"},"unsignedBody":true,"responseHeaders":{"etag":"one","opc-content-md5":STANDARD.encode(wrong)},"reply":null}),
            json!({"path":"/n/store/b/demo/u/data?uploadId=upload&uploadPartNum=2","method":"PUT","body_bytes":second,
            "headers":{"content-type":"application/octet-stream"},"unsignedBody":true,"responseHeaders":{"etag":"two","opc-content-md5":STANDARD.encode(wrong)},"reply":null}),
            json!({"path":"/n/store/b/demo/u/data?uploadId=upload","method":"POST",
            "body":r#"{"partsToCommit":[{"partNum":1,"etag":"one"},{"partNum":2,"etag":"two"}],"partsToExclude":[]}"#,
            "responseHeaders":{"opc-multipart-md5":aggregate},"reply":null}),
        ],
    );
    assert!(!output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("md5 checksum does not match"));
}

#[test]
fn resume_put_reads_all_part_pages_and_uploads_only_missing_parts() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("data");
    let mut bytes = vec![3; 1024 * 1024];
    bytes.extend_from_slice(&[4, 5]);
    std::fs::write(&file, bytes).unwrap();
    let mut command =
        command("os object resume-put -ns store -bn demo --part-size 1 --upload-id active --file");
    command.arg(&file);
    let root = "/n/store/b/demo/u/data?uploadId=active";
    let output = run_steps(
        &mut command,
        &[
            json!({"path":root,"reply":[],"responseHeaders":{"opc-next-page":"next/"}}),
            json!({"path":format!("{root}&page=next%2F"),"reply":[{"partNumber":1,"etag":"existing","size":1048576}]}),
            json!({"path":format!("{root}&uploadPartNum=2"),"method":"PUT","headers":{"content-type":"application/octet-stream"},
            "unsignedBody":true,"body_bytes":[4,5],"responseHeaders":{"etag":"added"},"reply":null}),
            json!({"path":root,"method":"POST","body":r#"{"partsToCommit":[{"partNum":1,"etag":"existing"},{"partNum":2,"etag":"added"}],"partsToExclude":[]}"#,
            "responseHeaders":{"etag":"done"},"reply":null}),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stderr, b"Uploading object\n");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap(),
        json!({"etag":"done"})
    );
}

#[test]
fn multipart_failed_part_prevents_the_completion_request() {
    // A failed second part (fresh put, then resumed put reusing
    // part 1) ends the upload: the recorder rejects any further
    // request, so no commit can follow the failure.
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("data");
    let mut bytes = vec![3; 1024 * 1024];
    bytes.extend_from_slice(&[4, 5]);
    std::fs::write(&file, &bytes).unwrap();
    let root = "/n/store/b/demo/u/data?uploadId=active";
    let failed_part = json!({"path":format!("{root}&uploadPartNum=2"),"method":"PUT","status":403,
        "headers":{"content-type":"application/octet-stream"},"unsignedBody":true,
        "body_bytes":[4,5],"reply":null});

    let mut cli = command(
        "os object put -ns store -bn demo --force --part-size 1 --disable-parallel-uploads --file",
    );
    cli.arg(&file);
    let output = run_steps(
        &mut cli,
        &[
            json!({"path":"/n/store/b/demo/u","method":"POST","body":r#"{"object":"data"}"#,"reply":{"uploadId":"active"}}),
            json!({"path":format!("{root}&uploadPartNum=1"),"method":"PUT",
                "headers":{"content-type":"application/octet-stream"},"unsignedBody":true,
                "body_bytes":vec![3; 1024 * 1024],"responseHeaders":{"etag":"one"},"reply":null}),
            failed_part.clone(),
        ],
    );
    assert_transfer_error(output, "403");

    let mut cli =
        command("os object resume-put -ns store -bn demo --part-size 1 --upload-id active --file");
    cli.arg(&file);
    let output = run_steps(
        &mut cli,
        &[
            json!({"path":root,"reply":[{"partNumber":1,"etag":"existing","size":1048576}]}),
            failed_part,
        ],
    );
    assert_transfer_error(output, "403");
}

#[test]
fn resume_put_reuses_out_of_order_parts_and_commits_in_order() {
    // Both parts already exist, listed in reverse across pages:
    // nothing is re-uploaded and the commit metadata is ordered
    // by part number regardless of listing order.
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("data");
    let mut bytes = vec![3; 1024 * 1024];
    bytes.extend_from_slice(&[4, 5]);
    std::fs::write(&file, bytes).unwrap();
    let mut cli =
        command("os object resume-put -ns store -bn demo --part-size 1 --upload-id active --file");
    cli.arg(&file);
    let root = "/n/store/b/demo/u/data?uploadId=active";
    let output = run_steps(
        &mut cli,
        &[
            json!({"path":root,"reply":[{"partNumber":2,"etag":"existing-two","size":2}],
                "responseHeaders":{"opc-next-page":"next"}}),
            json!({"path":format!("{root}&page=next"),
                "reply":[{"partNumber":1,"etag":"existing-one","size":1048576}]}),
            json!({"path":root,"method":"POST",
                "body":r#"{"partsToCommit":[{"partNum":1,"etag":"existing-one"},{"partNum":2,"etag":"existing-two"}],"partsToExclude":[]}"#,
                "responseHeaders":{"etag":"done"},"reply":null}),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap(),
        json!({"etag":"done"})
    );
}

#[test]
fn bulk_delete_versions_deletes_only_selected_version_ids() {
    let mut command = command("os object bulk-delete-versions -ns store -bn demo --object-name a/b --force --parallel-operations-count 1");
    let output = run_steps(
        &mut command,
        &[
            json!({"path":"/n/store/b/demo/objectversions?start=a%2Fb&limit=1000&fields=name","reply":{
            "items":[{"name":"a/b","versionId":"v+1","isDeleteMarker":true},{"name":"a/b","versionId":"v2"},
                {"name":"other","versionId":"v3"}]}}),
            json!({"path":"/n/store/b/demo/o/a%2Fb?versionId=v%2B1","method":"DELETE","status":204,"reply":null}),
            json!({"path":"/n/store/b/demo/o/a%2Fb?versionId=v2","method":"DELETE","status":204,"reply":null}),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap(),
        json!({"delete-failures":{},"deleted-objects":["a/b,v+1","a/b,v2"]})
    );
}

#[test]
fn bulk_upload_filters_nested_files_and_sends_binary_data_with_the_object_prefix() {
    let source = tempfile::tempdir().unwrap();
    std::fs::create_dir(source.path().join("nested")).unwrap();
    std::fs::write(source.path().join("nested/keep.bin"), [0, 255, 7]).unwrap();
    std::fs::write(source.path().join("ignore.txt"), b"ignore").unwrap();
    let mut command = command("os object bulk-upload -ns store -bn demo --overwrite --object-prefix backup/ --include *.bin --src-dir");
    command.arg(source.path());
    let output = run_steps(
        &mut command,
        &[
            json!({"path":"/n/store/b/demo","reply":{}}),
            json!({"path":"/n/store/b/demo/o/backup%2Fnested%2Fkeep.bin","method":"PUT",
                "body_bytes":[0,255,7],"headers":{"content-type":"application/octet-stream"},"unsignedBody":true,"reply":null,"responseHeaders":{"etag":"uploaded"}}),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap(),
        json!({"uploaded-objects":{"backup/nested/keep.bin":{"etag":"uploaded"}},"upload-failures":{},"skipped-objects":[]})
    );
}

#[test]
fn bulk_download_filters_treat_repeated_stars_as_one_wildcard() {
    let directory = tempfile::tempdir().unwrap();
    for (flag, expected) in [
        ("--include", "report.txt\nreport-2026.txt\n"),
        ("--exclude", "other.txt\n"),
    ] {
        let mut command = command("os object bulk-download -ns store -bn demo --dry-run");
        command.args([flag, "report**.txt", "--dest-dir"]);
        command.arg(directory.path());
        let output = run_steps(
            &mut command,
            &[
                json!({"path":"/n/store/b/demo/o?limit=1000&fields=name%2Csize%2CtimeModified%2CarchivalState",
                "reply":{"objects":[{"name":"report.txt"},{"name":"report-2026.txt"},{"name":"other.txt"}]}}),
            ],
        );
        assert!(output.status.success(), "{output:?}");
        assert_eq!(String::from_utf8(output.stdout).unwrap(), expected);
    }
}

#[test]
fn bulk_download_follows_listing_cursors_and_keeps_the_prefix_in_local_paths() {
    let directory = tempfile::tempdir().unwrap();
    let dest = directory.path().join("new");
    let mut command = command("os object bulk-download -ns store -bn demo --prefix logs/ --include *.bin --no-overwrite --parallel-operations-count 1 --dest-dir");
    command.arg(&dest);
    let output = run_steps(
        &mut command,
        &[
            json!({"path":"/n/store/b/demo/o?prefix=logs%2F&limit=1000&fields=name%2Csize%2CtimeModified%2CarchivalState",
                "reply":{"objects":[{"name":"logs/skip.txt"}],"nextStartWith":"logs/next+"}}),
            json!({"path":"/n/store/b/demo/o?prefix=logs%2F&start=logs%2Fnext%2B&limit=1000&fields=name%2Csize%2CtimeModified%2CarchivalState",
                "reply":{"objects":[{"name":"logs/nested/file.bin","size":3}]}}),
            json!({"path":"/n/store/b/demo/o/logs%2Fnested%2Ffile.bin","binaryReply":[0,255,3],"reply":null}),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        std::fs::read(dest.join("logs/nested/file.bin")).unwrap(),
        [0, 255, 3]
    );
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap(),
        json!({"downloaded-objects":["logs/nested/file.bin"],"download-failures":{},"skipped-objects":[]})
    );
}

#[cfg(unix)]
#[test]
fn bulk_download_rejects_traversal_and_symlink_destinations_before_requesting_objects() {
    use std::os::unix::fs::symlink;

    let directory = tempfile::tempdir().unwrap();
    let dest = directory.path().join("dest");
    let outside = directory.path().join("outside");
    std::fs::create_dir(&dest).unwrap();
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(outside.join("keep"), b"original").unwrap();
    symlink(&outside, dest.join("link")).unwrap();
    symlink(outside.join("keep"), dest.join("leaf")).unwrap();

    let mut command = command("os object bulk-download -ns store -bn demo --overwrite --dest-dir");
    command.arg(&dest);
    let output = run_steps(
        &mut command,
        &[
            json!({"path":"/n/store/b/demo/o?limit=1000&fields=name%2Csize%2CtimeModified%2CarchivalState",
            "reply":{"objects":[{"name":"../outside/keep"},{"name":"link/keep"},{"name":"leaf"},{"name":"//outside/keep"},{"name":"..\\outside\\keep"}]}}),
        ],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["download-failures"].as_object().unwrap().len(), 5);
    assert_eq!(std::fs::read(outside.join("keep")).unwrap(), b"original");
}

#[test]
fn bulk_download_dry_run_does_not_create_its_destination() {
    let directory = tempfile::tempdir().unwrap();
    let dest = directory.path().join("absent");
    let mut command = command("os object bulk-download -ns store -bn demo --dry-run --dest-dir");
    command.arg(&dest);
    let output = run_steps(
        &mut command,
        &[
            json!({"path":"/n/store/b/demo/o?limit=1000&fields=name%2Csize%2CtimeModified%2CarchivalState",
            "reply":{"objects":[{"name":"nested/test.bin"}]}}),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"nested/test.bin\n");
    assert!(!dest.exists());
}

#[test]
fn bulk_download_preserves_the_destination_when_a_range_is_incomplete() {
    let dest = tempfile::tempdir().unwrap();
    let file = dest.path().join("large");
    std::fs::write(&file, b"original").unwrap();
    let mut command = command("os object bulk-download -ns store -bn demo --overwrite --dest-dir");
    command.arg(dest.path());
    let output = run_steps(
        &mut command,
        &[
            json!({"path":"/n/store/b/demo/o?limit=1000&fields=name%2Csize%2CtimeModified%2CarchivalState",
                "reply":{"objects":[{"name":"large","size":134217729}]}}),
            json!({"path":"/n/store/b/demo/o/large","headers":{"range":"bytes=0-134217727"},
                "status":206,"responseHeaders":{"content-range":"bytes 0-134217727/134217729"},"binaryReply":[1,2,3],"reply":null}),
        ],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(std::fs::read(file).unwrap(), b"original");
    assert_eq!(std::fs::read_dir(dest.path()).unwrap().count(), 1);
}

#[test]
fn sync_upload_skips_unchanged_files_and_deletes_only_matching_remote_objects() {
    let source = tempfile::tempdir().unwrap();
    std::fs::write(source.path().join("new.txt"), b"new").unwrap();
    std::fs::write(source.path().join("same.txt"), b"same").unwrap();
    std::fs::write(source.path().join("ignored.bin"), b"other").unwrap();
    let mut command = command("os object sync -ns store -bn demo --prefix pre/ --include *.txt --delete --parallel-operations-count 1 --src-dir");
    command.arg(source.path());
    let output = run_steps(
        &mut command,
        &[
            json!({"path":"/n/store/b/demo","reply":{}}),
            json!({"path":"/n/store/b/demo/o/pre%2Fnew.txt","method":"HEAD","status":404,"reply":null}),
            json!({"path":"/n/store/b/demo/o/pre%2Fsame.txt","method":"HEAD","reply":null,
                "responseHeaders":{"content-length":"4","last-modified":"Thu, 01 Jan 2099 00:00:00 GMT","etag":"same"}}),
            json!({"path":"/n/store/b/demo/o/pre%2Fnew.txt","method":"PUT","body":"new","unsignedBody":true,"reply":null,
                "headers":{"content-type":"application/octet-stream","if-none-match":"*"},"responseHeaders":{"etag":"uploaded"}}),
            json!({"path":"/n/store/b/demo/o?prefix=pre%2F&limit=1000&fields=name","reply":{
                "objects":[{"name":"pre/extra.txt"},{"name":"pre/extra.bin"},{"name":"outside.txt"},{"name":"pre/new.txt"},{"name":"pre/same.txt"}]}}),
            json!({"path":"/n/store/b/demo/o/pre%2Fextra.txt","method":"DELETE","status":204,"reply":null}),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap(),
        json!({"uploaded-objects":{"pre/new.txt":{"etag":"uploaded"}},"upload-failures":{},"skipped-objects":["pre/same.txt"],
            "delete-failures":{},"deleted-objects":["pre/extra.txt"]})
    );
}

#[test]
fn sync_upload_delete_preserves_prefix_qualified_exclusions() {
    let source = tempfile::tempdir().unwrap();
    std::fs::write(source.path().join("secret.txt"), b"local").unwrap();
    let mut command = command("os object sync -ns store -bn demo --prefix pre/ --exclude pre/secret.txt --delete --src-dir");
    command.arg(source.path());
    let output = run_steps(
        &mut command,
        &[
            json!({"path":"/n/store/b/demo","reply":{}}),
            json!({"path":"/n/store/b/demo/o?prefix=pre%2F&limit=1000&fields=name","reply":{"objects":[{"name":"pre/secret.txt"}]}}),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()["deleted-objects"],
        json!([])
    );
}

#[test]
fn sync_upload_dry_run_lists_uploads_and_deletes_without_sending_mutations() {
    let source = tempfile::tempdir().unwrap();
    std::fs::write(source.path().join("new.txt"), b"new").unwrap();
    let mut command = command("os object sync -ns store -bn demo --delete --dry-run --src-dir");
    command.arg(source.path());
    let output = run_steps(
        &mut command,
        &[
            json!({"path":"/n/store/b/demo","reply":{}}),
            json!({"path":"/n/store/b/demo/o/new.txt","method":"HEAD","status":404,"reply":null}),
            json!({"path":"/n/store/b/demo/o?limit=1000&fields=name","reply":{"objects":[{"name":"old.txt"}]}}),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!(
            "Uploading file: {}\nDeleting object: old.txt\n",
            source.path().join("new.txt").display()
        )
    );
}

#[test]
fn sync_download_strips_the_prefix_and_preserves_current_archived_and_excluded_files() {
    use std::{
        fs,
        time::{Duration, UNIX_EPOCH},
    };

    let dest = tempfile::tempdir().unwrap();
    let date = UNIX_EPOCH + Duration::from_secs(1_577_836_800);
    for (name, bytes) in [
        ("same.txt", b"same"),
        ("archived.txt", b"arch"),
        ("obsolete.txt", b"gone"),
        ("keep.bin", b"keep"),
    ] {
        let path = dest.path().join(name);
        fs::write(&path, bytes).unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(date)
            .unwrap();
    }
    let mut command = command("os object sync -ns store -bn demo --prefix pre/ --include *.txt --delete --parallel-operations-count 1 --dest-dir");
    command.arg(dest.path());
    let output = run_steps(
        &mut command,
        &[
            json!({"path":"/n/store/b/demo/o?prefix=pre%2F&limit=1000&fields=name%2Csize%2CtimeModified%2CarchivalState",
            "reply":{"objects":[
                {"name":"pre/same.txt","size":4,"timeModified":"2020-01-01T00:00:00.999Z"},
                {"name":"pre/archived.txt","size":99,"archivalState":"Archived"},
                {"name":"pre/nested/new.txt","size":3,"timeModified":"2020-01-01T00:00:00.999Z"},
                {"name":"pre/ignored.bin","size":3}
            ]}}),
            json!({"path":"/n/store/b/demo/o/pre%2Fnested%2Fnew.txt","binaryReply":[78,69,87],"reply":null}),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let path = dest.path().join("nested/new.txt");
    assert_eq!(fs::read(&path).unwrap(), b"NEW");
    assert_eq!(fs::metadata(path).unwrap().modified().unwrap(), date);
    assert_eq!(fs::read(dest.path().join("same.txt")).unwrap(), b"same");
    assert_eq!(fs::read(dest.path().join("archived.txt")).unwrap(), b"arch");
    assert_eq!(fs::read(dest.path().join("keep.bin")).unwrap(), b"keep");
    assert!(!dest.path().join("obsolete.txt").exists());
    let report: serde_json::Value = serde_json::from_slice(
        &output.stdout[output.stdout.iter().position(|&byte| byte == b'{').unwrap()..],
    )
    .unwrap();
    assert_eq!(report["downloaded-objects"], json!(["pre/nested/new.txt"]));
    assert_eq!(
        report["skipped-objects"],
        json!(["pre/same.txt", "pre/archived.txt"])
    );
    assert_eq!(
        report["deleted-files"],
        json!([dest.path().join("obsolete.txt")])
    );
}

#[test]
fn sync_download_conflict_preserves_the_directory_and_suppresses_deletions() {
    let dest = tempfile::tempdir().unwrap();
    std::fs::create_dir(dest.path().join("collision")).unwrap();
    let child = dest.path().join("collision/keep.txt");
    let unrelated = dest.path().join("unrelated.txt");
    std::fs::write(&child, b"keep").unwrap();
    std::fs::write(&unrelated, b"unrelated").unwrap();
    let mut command = command("os object sync -ns store -bn demo --delete --dest-dir");
    command.arg(dest.path());
    let output = run_steps(
        &mut command,
        &[
            json!({"path":"/n/store/b/demo/o?limit=1000&fields=name%2Csize%2CtimeModified%2CarchivalState",
            "reply":{"objects":[{"name":"collision","size":3}]}}),
        ],
    );
    assert_eq!(std::fs::read(child).unwrap(), b"keep");
    assert_eq!(std::fs::read(unrelated).unwrap(), b"unrelated");
    assert!(!output.status.success(), "{output:?}");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(report["download-failures"]["collision"].is_string());
    assert_eq!(report["deleted-files"], json!([]));
}

#[test]
fn sync_download_delete_preserves_filtered_out_empty_directories() {
    let dest = tempfile::tempdir().unwrap();
    let keep = dest.path().join("keep");
    let remove = dest.path().join("remove");
    std::fs::create_dir(&keep).unwrap();
    std::fs::create_dir(&remove).unwrap();
    let mut command =
        command("os object sync -ns store -bn demo --delete --exclude keep/ --dest-dir");
    command.arg(dest.path());
    let output = run_steps(
        &mut command,
        &[
            json!({"path":"/n/store/b/demo/o?limit=1000&fields=name%2Csize%2CtimeModified%2CarchivalState",
            "reply":{"objects":[]}}),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    assert!(keep.is_dir());
    assert!(!remove.exists());
}

#[test]
fn sync_download_dry_run_reports_deletions_and_preserves_the_local_tree() {
    let dest = tempfile::tempdir().unwrap();
    let stale = dest.path().join("sub/stale.txt");
    std::fs::create_dir(dest.path().join("sub")).unwrap();
    std::fs::write(&stale, b"stale").unwrap();
    let mut command = command("os object sync -ns store -bn demo --dry-run --delete --dest-dir");
    command.arg(dest.path());
    let output = run_steps(
        &mut command,
        &[
            json!({"path":"/n/store/b/demo/o?limit=1000&fields=name%2Csize%2CtimeModified%2CarchivalState",
            "reply":{"objects":[{"name":"new.txt","size":3}]}}),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!(
            "Downloading object: new.txt\nDeleting : {}\nDeleting : {}/\n",
            stale.display(),
            dest.path().join("sub").display()
        )
    );
    assert_eq!(std::fs::read(stale).unwrap(), b"stale");
    assert!(!dest.path().join("new.txt").exists());
}

#[cfg(unix)]
#[test]
fn sync_download_delete_does_not_walk_symlinked_directories() {
    let dest = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let keep = outside.path().join("keep");
    std::fs::write(&keep, b"untouched").unwrap();
    std::os::unix::fs::symlink(outside.path(), dest.path().join("link")).unwrap();
    let mut command = command("os object sync -ns store -bn demo --delete --dest-dir");
    command.arg(dest.path());
    let output = run_steps(
        &mut command,
        &[
            json!({"path":"/n/store/b/demo/o?limit=1000&fields=name%2Csize%2CtimeModified%2CarchivalState",
            "reply":{"objects":[]}}),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["deleted-files"], json!([]));
    assert_eq!(std::fs::read(keep).unwrap(), b"untouched");
}

#[test]
fn sync_upload_emits_zero_length_objects_for_empty_directories() {
    let source = tempfile::tempdir().unwrap();
    std::fs::create_dir(source.path().join("empty")).unwrap();
    let mut command = command("os object sync -ns store -bn demo --src-dir");
    command.arg(source.path());
    let output = run_steps(
        &mut command,
        &[
            json!({"path":"/n/store/b/demo","reply":{}}),
            json!({"path":"/n/store/b/demo/o/empty%2F","method":"HEAD","status":404,"reply":null}),
            json!({"path":"/n/store/b/demo/o/empty%2F","method":"PUT","unsignedBody":true,"reply":null,
                "headers":{"content-type":"application/octet-stream","if-none-match":"*"},"responseHeaders":{"etag":"marker"}}),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        report["uploaded-objects"],
        json!({"empty/":{"etag":"marker"}})
    );
}

#[cfg(unix)]
#[test]
fn bulk_download_rejects_a_symlink_given_as_the_destination_with_a_trailing_slash() {
    let directory = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let link = directory.path().join("link");
    std::os::unix::fs::symlink(outside.path(), &link).unwrap();
    let mut command = command("os object bulk-download -ns store -bn demo --overwrite --dest-dir");
    command.arg(format!("{}/", link.display()));
    let output = run_steps(&mut command, &[]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(std::fs::read_dir(outside.path()).unwrap().next().is_none());
}

#[test]
fn bulk_download_assembles_multiple_ranges_and_pins_the_object_etag() {
    use std::io::{Read, Seek, SeekFrom};

    let dest = tempfile::tempdir().unwrap();
    let mut command =
        command("os object bulk-download -ns store -bn demo --no-overwrite --dest-dir");
    command.arg(dest.path());
    let output = run_steps(
        &mut command,
        &[
            json!({"path":"/n/store/b/demo/o?limit=1000&fields=name%2Csize%2CtimeModified%2CarchivalState",
                "reply":{"objects":[{"name":"large","size":134217729}]}}),
            json!({"path":"/n/store/b/demo/o/large","headers":{"range":"bytes=0-134217727"},
                "status":206,"responseHeaders":{"content-range":"bytes 0-134217727/134217729","etag":"first"},
                "repeatReply":134217728,"reply":null}),
            json!({"path":"/n/store/b/demo/o/large","headers":{"range":"bytes=134217728-134217728","if-match":"first"},
                "status":206,"responseHeaders":{"content-range":"bytes 134217728-134217728/134217729"},
                "binaryReply":[98],"reply":null}),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let mut file = std::fs::File::open(dest.path().join("large")).unwrap();
    assert_eq!(file.metadata().unwrap().len(), 134_217_729);
    file.seek(SeekFrom::End(-2)).unwrap();
    let mut tail = [0; 2];
    file.read_exact(&mut tail).unwrap();
    assert_eq!(&tail, b"ab");
}

fn stdin_bytes(command: &mut Command, bytes: &[u8]) {
    use std::io::{Seek, Write};
    let mut input = tempfile::tempfile().unwrap();
    input.write_all(bytes).unwrap();
    input.rewind().unwrap();
    command.stdin(input);
}

fn assert_transfer_error(output: std::process::Output, message: &str) {
    assert!(!output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(message)
            || String::from_utf8_lossy(&output.stdout).contains(message),
        "{output:?}"
    );
}

#[test]
fn put_applies_create_and_overwrite_conditions() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("data");
    std::fs::write(&file, b"body").unwrap();
    let target = "/n/store/b/demo/o/data";
    for (head, prompt, expected) in [
        (
            json!({"path":target,"method":"HEAD","status":404,"reply":null}),
            "",
            "if-none-match",
        ),
        (
            json!({"path":target,"method":"HEAD","responseHeaders":{"etag":"existing"},"reply":null}),
            "yes\n",
            "if-match",
        ),
        (
            json!({"path":target,"method":"HEAD","reply":null}),
            "yes\n",
            "",
        ),
    ] {
        let mut cli = command("os object put -ns store -bn demo --file");
        cli.arg(&file);
        stdin_bytes(&mut cli, prompt.as_bytes());
        let mut put = json!({"path":target,"method":"PUT","body":"body","headers":{"content-type":"application/octet-stream"},"unsignedBody":true,"reply":null});
        if !expected.is_empty() {
            put["headers"][expected] = (if expected == "if-match" {
                "existing"
            } else {
                "*"
            })
            .into();
        }
        let output = run_steps(&mut cli, &[head, put]);
        assert!(output.status.success(), "{output:?}");
    }

    let head = json!({"path":target,"method":"HEAD","reply":null});
    let mut cli = command("os object put -ns store -bn demo --no-overwrite --file");
    cli.arg(&file);
    let output = run_steps(&mut cli, std::slice::from_ref(&head));
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("already exists"));

    let mut cli = command("os object put -ns store -bn demo --file");
    cli.arg(&file);
    stdin_bytes(&mut cli, b"no\n");
    assert_transfer_error(run_steps(&mut cli, &[head]), "Abort");

    let mut cli = command("os object put -ns store -bn demo --file");
    cli.arg(&file);
    assert_transfer_error(
        run_steps(
            &mut cli,
            &[json!({
                "path":target,"method":"HEAD","status":403,"reply":null
            })],
        ),
        "403",
    );
}

#[test]
fn put_uploads_an_empty_file_with_encryption_and_supplied_checksum() {
    use base64::{engine::general_purpose::STANDARD, Engine};

    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("data.txt");
    let key_file = directory.path().join("key");
    let raw_key = [4; 32];
    let key = STANDARD.encode(raw_key);
    let key_hash = STANDARD.encode(ring::digest::digest(&ring::digest::SHA256, &raw_key));
    std::fs::write(&file, []).unwrap();
    std::fs::write(&key_file, &key).unwrap();
    let mut cli = command("os object put -ns store -bn demo --force --verify-checksum --parallel-upload-count 2 --content-type auto --opc-checksum-algorithm SHA256 --opc-content-sha256 supplied --encryption-key-file");
    cli.arg(&key_file)
        .arg("--file")
        .arg(&file)
        .args(["--metadata", r#"{"owner":"operator","enabled":true}"#]);
    let md5 = "1B2M2Y8AsgTpgAmY7PhCfg==";
    let output = run_steps(
        &mut cli,
        &[json!({
            "path":"/n/store/b/demo/o/data.txt","method":"PUT","unsignedBody":true,"reply":null,
            "headers":{"content-type":"text/plain","opc-content-sha256":"supplied","opc-checksum-algorithm":"SHA256",
            "opc-sse-customer-algorithm":"AES256","opc-sse-customer-key":key,"opc-sse-customer-key-sha256":key_hash,
            "opc-meta-owner":"operator","opc-meta-enabled":"true"},
            "responseHeaders":{"opc-content-md5":md5}
        })],
    );
    assert!(output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("--parallel-upload-count will be ignored"));
    assert!(stderr.contains(&format!("md5 checksum matches [Local: {md5}]")));
}

#[test]
fn put_validates_input_before_uploading() {
    let directory = tempfile::tempdir().unwrap();
    for (args, message) in [
        ("--file -", "must be provided"),
        (
            "--file - --name data --no-multipart",
            "not valid when taking input",
        ),
        (
            "--file - --name data --parallel-upload-count 2 --disable-parallel-uploads",
            "not applicable",
        ),
        (
            "--file - --name data --parallel-upload-count 2 --no-multipart",
            "not applicable",
        ),
    ] {
        let mut cli = command(&format!("os object put -ns store -bn demo --force {args}"));
        assert_transfer_error(run_steps(&mut cli, &[]), message);
    }
    for file in [
        directory.path().to_owned(),
        directory.path().join("missing"),
    ] {
        let mut cli = command("os object put -ns store -bn demo --force --file");
        cli.arg(&file);
        let output = run_steps(&mut cli, &[]);
        assert!(!output.status.success(), "{output:?}");
    }
}

#[test]
fn put_stdin_commits_parts_and_reports_unavailable_verification() {
    let create = json!({"path":"/n/store/b/demo/u","method":"POST","body":r#"{"object":"data"}"#,"reply":{"uploadId":"id"}});
    let part = json!({"path":"/n/store/b/demo/u/data?uploadId=id&uploadPartNum=1","method":"PUT","unsignedBody":true,
        "body":"hello","headers":{"content-type":"application/octet-stream","content-md5":"XUFAKrxLKna5cZ2REBfFkg=="},
        "responseHeaders":{"etag":"part"},"reply":null});
    let commit = json!({"path":"/n/store/b/demo/u/data?uploadId=id","method":"POST","reply":null,
        "body":r#"{"partsToCommit":[{"partNum":1,"etag":"part"}],"partsToExclude":[]}"#,
        "responseHeaders":{"etag":"committed"}});
    for verify in [false, true] {
        let mut cli = command("os object put -ns store -bn demo --force --file - --name data");
        if verify {
            cli.arg("--verify-checksum");
        }
        stdin_bytes(&mut cli, b"hello");
        let output = run_steps(&mut cli, &[create.clone(), part.clone(), commit.clone()]);
        assert!(String::from_utf8_lossy(&output.stdout).contains("committed"));
        if verify {
            assert_transfer_error(output, "Cannot open file to generate hash");
        } else {
            assert!(output.status.success(), "{output:?}");
        }
    }
}

#[test]
fn put_stdin_aborts_empty_uploads_before_sending_an_empty_object() {
    for content_type in [None, Some("text/plain")] {
        let mut cli = command("os object put -ns store -bn demo --force --file - --name data");
        let body = if let Some(content_type) = content_type {
            cli.args(["--content-type", content_type]);
            r#"{"object":"data","contentType":"text/plain"}"#
        } else {
            r#"{"object":"data"}"#
        };
        let output = run_steps(
            &mut cli,
            &[
                json!({"path":"/n/store/b/demo/u","method":"POST","body":body,"reply":{"uploadId":"id"}}),
                json!({"path":"/n/store/b/demo/u/data?uploadId=id","method":"DELETE","status":204,"reply":null}),
                json!({"path":"/n/store/b/demo/o/data","method":"PUT","unsignedBody":true,
                "headers":{"content-type":content_type.unwrap_or("application/json")},"reply":null}),
            ],
        );
        assert!(output.status.success(), "{output:?}");
    }
}

#[test]
fn put_stdin_keeps_the_original_error_when_aborting_a_failed_upload() {
    for status in [204, 403] {
        let mut cli = command("os object put -ns store -bn demo --force --file - --name data");
        stdin_bytes(&mut cli, b"body");
        let output = run_steps(
            &mut cli,
            &[
                json!({"path":"/n/store/b/demo/u","method":"POST","body":r#"{"object":"data"}"#,"reply":{"uploadId":"id"}}),
                json!({"path":"/n/store/b/demo/u/data?uploadId=id&uploadPartNum=1","method":"PUT","unsignedBody":true,
                "body":"body","headers":{"content-type":"application/octet-stream"},"reply":null}),
                json!({"path":"/n/store/b/demo/u/data?uploadId=id","method":"DELETE","status":status,"reply":null}),
            ],
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stderr).contains("Could not abort upload"),
            status == 403
        );
        assert_transfer_error(output, "Upload part response did not include an ETag");
    }
}

#[test]
fn multipart_put_sends_metadata_and_part_checksums() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("data.txt");
    std::fs::write(&file, b"123456789").unwrap();
    let mut cli = command("os object put -ns store -bn demo --force --part-size 1 --parallel-upload-count 2 --content-type auto --content-language en --content-md5 ignored --opc-checksum-algorithm CRC32C --file");
    cli.arg(&file).args([
        "--metadata",
        r#"{"opc-meta-owner":"operator","enabled":true}"#,
    ]);
    let output = run_steps(
        &mut cli,
        &[
            json!({"path":"/n/store/b/demo/u","method":"POST","reply":{"uploadId":"id"},
            "headers":{"opc-checksum-algorithm":"CRC32C"},
            "body":r#"{"object":"data.txt","contentType":"text/plain","contentLanguage":"en","metadata":{"opc-meta-owner":"operator","opc-meta-enabled":"true"}}"#}),
            json!({"path":"/n/store/b/demo/u/data.txt?uploadId=id&uploadPartNum=1","method":"PUT","unsignedBody":true,
            "body":"123456789","headers":{"content-type":"application/octet-stream","opc-checksum-algorithm":"CRC32C","opc-content-crc32c":"4waSgw=="},
            "responseHeaders":{"etag":"part"},"reply":null}),
            json!({"path":"/n/store/b/demo/u/data.txt?uploadId=id","method":"POST","reply":null,
            "body":r#"{"partsToCommit":[{"partNum":1,"etag":"part"}],"partsToExclude":[]}"#}),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("--content-md5 option cannot be used"));
}

#[test]
fn multipart_put_stops_when_the_service_rejects_create_part_or_commit() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("data");
    std::fs::write(&file, b"body").unwrap();
    let create = json!({"path":"/n/store/b/demo/u","method":"POST","body":r#"{"object":"data"}"#,"reply":{"uploadId":"id"}});
    let part = json!({"path":"/n/store/b/demo/u/data?uploadId=id&uploadPartNum=1","method":"PUT","body":"body","unsignedBody":true,
        "headers":{"content-type":"application/octet-stream"},"responseHeaders":{"etag":"part"},"reply":null});
    let commit = json!({"path":"/n/store/b/demo/u/data?uploadId=id","method":"POST","reply":null,
        "body":r#"{"partsToCommit":[{"partNum":1,"etag":"part"}],"partsToExclude":[]}"#});
    for failed_step in 0..3 {
        let mut steps = [create.clone(), part.clone(), commit.clone()];
        steps[failed_step]["status"] = 503.into();
        let mut cli = command("os object put -ns store -bn demo --force --part-size 1 --file");
        cli.arg(&file);
        assert_transfer_error(run_steps(&mut cli, &steps[..=failed_step]), "503");
    }

    for reply in [json!({"uploadId":""}), json!({})] {
        let mut cli = command("os object put -ns store -bn demo --force --part-size 1 --file");
        cli.arg(&file);
        let mut step = create.clone();
        step["reply"] = reply;
        let output = run_steps(&mut cli, &[step]);
        assert!(!output.status.success(), "{output:?}");
    }
}

#[test]
fn resume_put_rejects_inconsistent_server_parts_and_pagination() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("data");
    std::fs::write(&file, b"body").unwrap();
    let target = "/n/store/b/demo/u/data?uploadId=id";
    for (steps, message) in [
        (
            vec![json!({"path":target,"reply":[{"partNumber":2,"etag":"out-of-range"}]})],
            "more parts on the server",
        ),
        (
            vec![
                json!({"path":target,"reply":[{"partNumber":1,"etag":"same"},{"partNumber":1,"etag":"duplicate"}]}),
            ],
            "more parts on the server",
        ),
        (
            vec![json!({"path":target,"reply":[{"partNumber":1,"etag":"wrong-size","size":2}]})],
            "different part size",
        ),
        (
            vec![
                json!({"path":target,"reply":[],"responseHeaders":{"opc-next-page":"same"}}),
                json!({"path":format!("{target}&page=same"),"reply":[],"responseHeaders":{"opc-next-page":"same"}}),
            ],
            "repeated multipart page token",
        ),
        (
            vec![json!({"path":target,"status":403,"reply":null})],
            "403",
        ),
        (
            vec![json!({"path":target,"reply":[{"partNumber":1}]})],
            "missing field",
        ),
    ] {
        let mut cli = command("os object resume-put -ns store -bn demo --upload-id id --file");
        cli.arg(&file);
        assert_transfer_error(run_steps(&mut cli, &steps), message);
    }
}

#[test]
fn resume_put_validates_options_and_skips_an_empty_file() {
    let directory = tempfile::tempdir().unwrap();
    let empty = directory.path().join("empty");
    std::fs::write(&empty, []).unwrap();
    let mut cli = command("os object resume-put -ns store -bn demo --upload-id id --file");
    cli.arg(&empty);
    let output = run_steps(&mut cli, &[]);
    assert!(output.status.success(), "{output:?}");

    let mut cli = command("os object resume-put -ns store -bn demo --upload-id id --file -");
    assert_transfer_error(run_steps(&mut cli, &[]), "Stdin is not supported");

    let mut cli = command("os object resume-put -ns store -bn demo --upload-id id --file .");
    assert_transfer_error(run_steps(&mut cli, &[]), "Invalid object name");

    let mut cli = command("os object resume-put -ns store -bn demo --upload-id id --file");
    cli.arg(directory.path());
    assert_transfer_error(run_steps(&mut cli, &[]), "is a directory");

    let file = directory.path().join("data");
    std::fs::write(&file, b"body").unwrap();
    for (args, message) in [
        ("--part-size 0", "--part-size must be a positive"),
        (
            "--parallel-upload-count 2 --disable-parallel-uploads",
            "not applicable",
        ),
    ] {
        let mut cli = command(&format!(
            "os object resume-put -ns store -bn demo --upload-id id {args} --file"
        ));
        cli.arg(&file);
        assert_transfer_error(run_steps(&mut cli, &[]), message);
    }
}

#[test]
fn put_rejects_bad_customer_keys_and_part_sizes_before_uploading() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("data");
    std::fs::write(&file, b"body").unwrap();

    let mut cli = command("os object put -ns store -bn demo --force --part-size 0 --file");
    cli.arg(&file);
    assert_transfer_error(run_steps(&mut cli, &[]), "--part-size must be a positive");

    let mut cli = command("os object put -ns store -bn demo --force --file");
    cli.arg(file)
        .arg("--encryption-key-file")
        .arg(directory.path().join("missing"));
    assert_transfer_error(run_steps(&mut cli, &[]), "No such file");
}

#[test]
fn transfer_put_reports_namespace_lookup_failures_and_unexpected_redirects() {
    for response in [
        json!({"path":"/n","status":403,"reply":null}),
        json!({"path":"/n","reply":""}),
        json!({"path":"/n","reply":null,"repeatReply":10 * 1024 * 1024 + 1}),
    ] {
        let mut cli = command("os object put -bn demo --force --file - --name data");
        assert_transfer_error(run_steps(&mut cli, &[response]), "namespace");
    }
    let mut cli = command("os object put -ns store -bn demo --file - --name data");
    let response =
        json!({"path":"/n/store/b/demo/o/data","method":"HEAD","status":302,"reply":null});
    assert_transfer_error(
        run_steps(&mut cli, &[response]),
        "unexpected HTTP status 302",
    );
}

#[test]
fn single_put_calculates_checksums_without_starting_multipart() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("data");
    std::fs::write(&file, b"123456789").unwrap();
    let step = json!({"path":"/n/store/b/demo/o/data","method":"PUT","body":"123456789","unsignedBody":true,
        "headers":{"content-type":"application/octet-stream","opc-checksum-algorithm":"CRC32C","opc-content-crc32c":"4waSgw=="},
        "responseHeaders":{"etag":"received"},"reply":null});
    let mut cli = command("os object put -ns store -bn demo --force --no-multipart --part-size 1 --opc-checksum-algorithm CRC32C --file");
    cli.arg(&file);
    let output = run_steps(&mut cli, std::slice::from_ref(&step));
    assert!(output.status.success(), "{output:?}");

    cli.args(["--query", "data["]);
    let output = run_steps(&mut cli, &[step]);
    assert!(!output.status.success(), "{output:?}");
}

#[test]
fn single_put_propagates_request_and_local_checksum_errors() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("data");
    std::fs::write(&file, b"body").unwrap();
    let mut cli = command("os object put -ns store -bn demo --force --verify-checksum --file");
    cli.arg(&file);
    let mut step = json!({"path":"/n/store/b/demo/o/data","method":"PUT","body":"body","unsignedBody":true,
        "headers":{"content-type":"application/octet-stream"},"status":403,"reply":null});
    assert_transfer_error(run_steps(&mut cli, std::slice::from_ref(&step)), "403");

    let mut cli = command("os object put -ns store -bn demo --force --verify-checksum --file");
    cli.arg(&file);
    step["status"] = 200.into();
    let output = run_steps_before_reply(&mut cli, &[step], |_| {
        std::fs::File::create(&file).unwrap();
    });
    assert_transfer_error(output, "upload source shrank during transfer");
}

#[test]
fn put_stdin_propagates_errors_from_creating_aborting_and_committing() {
    let create = json!({"path":"/n/store/b/demo/u","method":"POST","body":r#"{"object":"data"}"#,"reply":{"uploadId":"id"}});
    let part = json!({"path":"/n/store/b/demo/u/data?uploadId=id&uploadPartNum=1","method":"PUT","unsignedBody":true,
        "body":"body","headers":{"content-type":"application/octet-stream"},"responseHeaders":{"etag":"part"},"reply":null});
    let mut denied_create = create.clone();
    denied_create["status"] = 403.into();

    let mut cli =
        command("os object put -ns store -bn demo --force --file - --name data --part-size 0");
    assert_transfer_error(run_steps(&mut cli, &[]), "--part-size must be a positive");
    let mut cli = command("os object put -ns store -bn demo --force --file - --name data");
    assert_transfer_error(run_steps(&mut cli, &[denied_create]), "403");
    let mut cli = command("os object put -ns store -bn demo --force --file - --name data");
    let abort = json!({"path":"/n/store/b/demo/u/data?uploadId=id","method":"DELETE","status":403,"reply":null});
    assert_transfer_error(run_steps(&mut cli, &[create.clone(), abort]), "403");

    let commit = json!({"path":"/n/store/b/demo/u/data?uploadId=id","method":"POST","reply":null,
        "body":r#"{"partsToCommit":[{"partNum":1,"etag":"part"}],"partsToExclude":[]}"#});
    for (status, query) in [(503, "{}"), (200, "data[")] {
        let mut cli = command("os object put -ns store -bn demo --force --file - --name data");
        cli.args(["--query", query]);
        stdin_bytes(&mut cli, b"body");
        let mut response = commit.clone();
        response["status"] = status.into();
        let output = run_steps(&mut cli, &[create.clone(), part.clone(), response]);
        assert!(!output.status.success(), "{output:?}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn put_stdin_aborts_the_upload_if_reading_stdin_fails() {
    let directory = tempfile::tempdir().unwrap();
    let mut cli = command("os object put -ns store -bn demo --force --file - --name data");
    cli.stdin(std::fs::File::open(directory.path()).unwrap());
    let output = run_steps(
        &mut cli,
        &[
            json!({"path":"/n/store/b/demo/u","method":"POST","body":r#"{"object":"data"}"#,"reply":{"uploadId":"id"}}),
            json!({"path":"/n/store/b/demo/u/data?uploadId=id","method":"DELETE","status":204,"reply":null}),
        ],
    );
    assert_transfer_error(output, "Is a directory");
}

#[test]
fn resume_put_does_not_continue_after_a_failed_part_or_commit() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("data");
    std::fs::write(&file, b"body").unwrap();
    let target = "/n/store/b/demo/u/data?uploadId=id";
    for (reply, failed_request) in [
        (
            json!([]),
            json!({"path":format!("{target}&uploadPartNum=1"),"method":"PUT","status":403,"reply":null,
            "headers":{"content-type":"application/octet-stream"},"body":"body","unsignedBody":true}),
        ),
        (
            json!([{"partNumber":1,"etag":"existing"}]),
            json!({"path":target,"method":"POST","status":403,"reply":null,
            "body":r#"{"partsToCommit":[{"partNum":1,"etag":"existing"}],"partsToExclude":[]}"#}),
        ),
    ] {
        let mut cli = command("os object resume-put -ns store -bn demo --upload-id id --file");
        cli.arg(&file);
        let output = run_steps(
            &mut cli,
            &[json!({"path":target,"reply":reply}), failed_request],
        );
        assert_transfer_error(output, "403");
    }
}
