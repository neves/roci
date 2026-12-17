#[allow(dead_code)]
mod support;

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[path = "support/linux_io_fault.rs"]
mod linux_io_fault;

use serde_json::{json, Value};
use std::{
    fs,
    io::{Cursor, Seek, Write},
    path::Path,
    process::{Command, Output},
};
use tiny_http::{Header, Request, Response, Server, StatusCode};

const BUCKET: &str = "/n/store/b/demo";
const OBJECTS: &str = "/n/store/b/demo/o?limit=1000&fields=name";
const VERSIONS: &str = "/n/store/b/demo/objectversions?limit=1000&fields=name";
const DOWNLOADS: &str =
    "/n/store/b/demo/o?limit=1000&fields=name%2Csize%2CtimeModified%2CarchivalState";

type RequestCheck<'a> = Box<dyn FnOnce(&mut Request) + Send + 'a>;

struct Step<'a> {
    method: &'a str,
    path: &'a str,
    status: u16,
    body: Vec<u8>,
    headers: Vec<Header>,
    check: Option<RequestCheck<'a>>,
    chunked: bool,
}

impl<'a> Step<'a> {
    fn new(method: &'a str, path: &'a str, status: u16, body: impl Into<Vec<u8>>) -> Self {
        Self {
            method,
            path,
            status,
            body: body.into(),
            headers: Vec::new(),
            check: None,
            chunked: false,
        }
    }

    fn json(method: &'a str, path: &'a str, status: u16, body: Value) -> Self {
        Self::new(method, path, status, body.to_string()).header("content-type", "application/json")
    }

    fn get(path: &'a str, body: Value) -> Self {
        Self::json("GET", path, 200, body)
    }

    fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push(Header::from_bytes(name, value).unwrap());
        self
    }

    fn chunked(mut self) -> Self {
        self.chunked = true;
        self
    }

    fn check(mut self, check: impl FnOnce(&mut Request) + Send + 'a) -> Self {
        self.check = Some(Box::new(check));
        self
    }
}

fn run(
    args: &[&str],
    root: Option<&Path>,
    input: impl AsRef<[u8]>,
    steps: Vec<Step<'_>>,
) -> Output {
    run_with_command(
        Command::new(env!("CARGO_BIN_EXE_roci")),
        args,
        root,
        input,
        steps,
    )
}

fn run_with_command(
    mut command: Command,
    args: &[&str],
    root: Option<&Path>,
    input: impl AsRef<[u8]>,
    steps: Vec<Step<'_>>,
) -> Output {
    let home = support::home(&serde_json::from_value(json!({"path": "/", "reply": null})).unwrap());
    let server = Server::http("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}", server.server_addr());
    let mut stdin = tempfile::tempfile().unwrap();
    stdin.write_all(input.as_ref()).unwrap();
    stdin.rewind().unwrap();
    let (operation, flags) = args.split_first().unwrap();
    command
        .env_clear()
        .envs(std::env::vars_os().filter(|(name, _)| name == "LLVM_PROFILE_FILE"))
        .env("HOME", home.path())
        .env("USERPROFILE", home.path())
        .args([
            "os",
            "object",
            operation,
            "-ns",
            "store",
            "-bn",
            "demo",
            "--no-retry",
            "--read-timeout",
            "3",
            "--endpoint",
        ])
        .arg(endpoint)
        .args(flags)
        .stdin(stdin);
    if let Some(root) = root {
        command.current_dir(root);
    }
    std::thread::scope(|scope| {
        let handler = scope.spawn(|| {
            for step in steps {
                let mut request = server
                    .recv()
                    .map_err(|_| format!("missing {} {}", step.method, step.path))?;
                let observed = format!("{} {}", request.method(), request.url());
                let expected = format!("{} {}", step.method, step.path);
                if observed != expected {
                    request.respond(Response::empty(400)).unwrap();
                    return Err(format!("expected {expected}, got {observed}"));
                }
                if let Some(check) = step.check {
                    check(&mut request);
                }
                let length = step.body.len();
                request
                    .respond(
                        Response::new(
                            StatusCode(step.status),
                            step.headers,
                            Cursor::new(step.body),
                            (!step.chunked).then_some(length),
                            None,
                        )
                        .with_chunked_threshold(usize::MAX),
                    )
                    .unwrap();
            }
            if let Ok(request) = server.recv() {
                let observed = format!("{} {}", request.method(), request.url());
                request.respond(Response::empty(400)).unwrap();
                return Err(format!("unexpected {observed}"));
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

#[cfg(target_os = "linux")]
fn command_without_worker_slots() -> Command {
    let mut command = Command::new("/bin/bash");
    command.args([
        "-ec",
        "ulimit -u 1; exec \"$@\"",
        "_",
        env!("CARGO_BIN_EXE_roci"),
    ]);
    command
}

fn succeeds(output: &Output) -> String {
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn fails(output: &Output, message: &str) {
    assert!(!output.status.success(), "{output:?}");
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(combined.contains(message), "{combined:?}");
}

fn objects(names: &[&str]) -> Value {
    json!({"objects": names.iter().map(|name| json!({"name": name})).collect::<Vec<_>>()})
}

#[test]
fn bulk_delete_reloads_shifted_pages_and_renders_failures() {
    let output = run(
        &[
            "bulk-delete",
            "--output",
            "table",
            "--parallel-operations-count",
            "1",
        ],
        None,
        "y\n",
        vec![
            Step::get(
                OBJECTS,
                json!({"objects": [{"name": "removed"}], "nextStartWith": "stale"}),
            ),
            Step::new("DELETE", "/n/store/b/demo/o/removed", 204, ""),
            Step::get(
                OBJECTS,
                json!({"objects": [{"name": "denied"}, {"name": "removed"}], "nextStartWith": "fresh"}),
            ),
            Step::json(
                "DELETE",
                "/n/store/b/demo/o/denied",
                403,
                json!({"code": "Denied", "message": "denied by fixture"}),
            ),
            Step::get(
                "/n/store/b/demo/o?start=fresh&limit=1000&fields=name",
                json!({"nextStartWith": ""}),
            ),
        ],
    );
    let stdout = succeeds(&output);
    assert!(stdout.contains("delete at least 1 objects"), "{stdout}");
    assert!(
        stdout.contains("Deleted") && stdout.contains("removed"),
        "{stdout}"
    );
    assert!(
        stdout.contains("Failed") && stdout.contains("denied by fixture"),
        "{stdout}"
    );
}

#[test]
fn bulk_delete_versions_pages_and_reports_version_failures() {
    let output = run(&["bulk-delete-versions", "--include", "*.txt", "--delimiter", "/", "--parallel-operations-count", "1"], None, "y\n", vec![
        Step::get("/n/store/b/demo/objectversions?limit=1000&delimiter=%2F&fields=name", json!({"items": [
            {"name": "skip.bin", "versionId": "a"},
            {"name": "denied.txt", "versionId": "b"},
        ]})).header("opc-next-page", "version cursor"),
        Step::json("DELETE", "/n/store/b/demo/o/denied.txt?versionId=b", 403, json!({"code": "Denied", "message": "version denied"})),
        Step::get("/n/store/b/demo/objectversions?limit=1000&delimiter=%2F&fields=name&page=version+cursor", json!({"items": [{"name": "done.txt", "versionId": "c"}]})),
        Step::new("DELETE", "/n/store/b/demo/o/done.txt?versionId=c", 204, ""),
    ]);
    fails(&output, "version denied");
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.contains("all matching object versions") && stdout.contains("done.txt,c"),
        "{stdout}"
    );
}

#[test]
fn bulk_delete_validates_listings_and_honors_confirmation() {
    for (args, input, steps, error) in [
        (
            vec!["bulk-delete", "--include", "*", "--exclude", "*"],
            "",
            vec![],
            "cannot both be provided",
        ),
        (
            vec![
                "bulk-delete-versions",
                "--object-name",
                "a",
                "--prefix",
                "a",
            ],
            "",
            vec![],
            "cannot be combined",
        ),
        (
            vec!["bulk-delete", "--parallel-operations-count", "0"],
            "",
            vec![],
            "max_workers",
        ),
        (
            vec!["bulk-delete", "--parallel-operations-count", "x"],
            "",
            vec![],
            "Invalid value",
        ),
        (
            vec!["bulk-delete-versions", "--dry-run"],
            "",
            vec![Step::get(VERSIONS, json!({"items": [{"name": "a"}]}))],
            "without a version ID",
        ),
        (
            vec!["bulk-delete", "--dry-run"],
            "",
            vec![Step::get(OBJECTS, objects(&[""]))],
            "empty object name",
        ),
        (
            vec!["bulk-delete", "--dry-run"],
            "",
            vec![
                Step::get(OBJECTS, json!({"nextStartWith": "again"})),
                Step::get(
                    "/n/store/b/demo/o?start=again&limit=1000&fields=name",
                    json!({"nextStartWith": "again"}),
                ),
            ],
            "repeated listing cursor",
        ),
        (
            vec!["bulk-delete"],
            "n\n",
            vec![Step::get(OBJECTS, objects(&["a"]))],
            "Abort",
        ),
        (
            vec!["bulk-delete", "--dry-run"],
            "",
            vec![Step::new("GET", OBJECTS, 200, "{")],
            "EOF",
        ),
        (
            vec!["bulk-delete", "--dry-run"],
            "",
            vec![Step::json(
                "GET",
                OBJECTS,
                403,
                json!({"message": "listing denied"}),
            )],
            "listing denied",
        ),
    ] {
        fails(&run(&args, None, input, steps), error);
    }
    let output = run(
        &["bulk-delete"],
        None,
        "",
        vec![Step::get(OBJECTS, objects(&[]))],
    );
    succeeds(&output);
    assert!(String::from_utf8_lossy(&output.stderr).contains("There are no objects to delete"));
}

#[test]
fn bulk_delete_dry_run_matches_character_classes_and_unclosed_brackets() {
    let output = run(
        &[
            "bulk-delete-versions",
            "--prefix",
            "logs/day",
            "--include",
            "[!b].txt",
            "--include",
            "[literal",
            "--dry-run",
            "--output",
            "table",
        ],
        None,
        "",
        vec![Step::get(
            "/n/store/b/demo/objectversions?prefix=logs%2Fday&limit=1000&fields=name",
            json!({"items": [
                {"name": "logs/day/a.txt", "versionId": "1"},
                {"name": "logs/day/b.txt", "versionId": "2"},
                {"name": "logs/day/[literal", "versionId": "3"},
                {"name": "logs/day-break/a.txt", "versionId": "4"},
            {"name": "elsewhere/a.txt", "versionId": "5"},
            ]}),
        )],
    );
    let stdout = succeeds(&output);
    for matched in ["Dry Run", "logs/day/a.txt,1", "logs/day/[literal,3"] {
        assert!(stdout.contains(matched), "{stdout}");
    }
    assert!(
        !stdout.contains("logs/day/b.txt") && !stdout.contains("day-break"),
        "{stdout}"
    );
}

fn request_header<'a>(request: &'a Request, name: &'static str) -> Option<&'a str> {
    request
        .headers()
        .iter()
        .find(|header| header.field.equiv(name))
        .map(|header| header.value.as_str())
}

#[test]
fn bulk_download_honors_each_overwrite_choice_and_handles_eof() {
    let root = tempfile::tempdir().unwrap();
    for name in ["a", "b", "c", "d"] {
        fs::write(root.path().join(name), "old").unwrap();
    }
    let args = [
        "bulk-download",
        "--dest-dir",
        ".",
        "--parallel-operations-count",
        "1",
    ];
    let output = run(
        &args,
        Some(root.path()),
        "invalid\nn\ny\na\n",
        vec![
            Step::get(
                DOWNLOADS,
                json!({"objects": (["a", "b", "c", "d"].map(|name| json!({"name": name, "size": 3})))}),
            ),
            Step::new("GET", "/n/store/b/demo/o/b", 200, "new"),
            Step::new("GET", "/n/store/b/demo/o/c", 200, "new"),
            Step::new("GET", "/n/store/b/demo/o/d", 200, "new"),
        ],
    );
    let stdout = succeeds(&output);
    assert!(
        stdout.contains("Error: invalid input") && stdout.contains("\"skipped-objects\""),
        "{stdout}"
    );
    for name in ["a", "b", "c", "d"] {
        assert_eq!(
            fs::read_to_string(root.path().join(name)).unwrap(),
            if name == "a" { "old" } else { "new" }
        );
    }
    fails(
        &run(
            &args,
            Some(root.path()),
            "",
            vec![Step::get(DOWNLOADS, objects(&["a"]))],
        ),
        "Aborted!",
    );
    assert_eq!(fs::read_to_string(root.path().join("a")).unwrap(), "old");

    let output = run(&args, Some(root.path()), "y\n", vec![
        Step::get(DOWNLOADS, json!({"nextStartWith": "second"})),
        Step::get("/n/store/b/demo/o?start=second&limit=1000&fields=name%2Csize%2CtimeModified%2CarchivalState", json!({"objects": [{"name": "a", "size": 3}]})),
        Step::new("GET", "/n/store/b/demo/o/a", 200, "new"),
    ]);
    assert!(succeeds(&output).contains("downloading more than 1000"));
    assert_eq!(fs::read_to_string(root.path().join("a")).unwrap(), "new");
}

#[test]
fn sync_download_renders_mixed_outcomes_and_creates_directory_markers() {
    let root = tempfile::tempdir().unwrap();
    let destination = root.path().join("destination");
    fs::create_dir_all(&destination).unwrap();
    let listing = "/n/store/b/demo/o?prefix=logs%2F&limit=1000&fields=name%2Csize%2CtimeModified%2CarchivalState";
    let args = [
        "sync",
        "--dest-dir",
        "destination",
        "--prefix",
        "logs/",
        "--delete",
        "--output",
        "table",
        "--parallel-operations-count",
        "1",
    ];
    fs::write(destination.join("stale"), "stale").unwrap();
    let output = run(
        &args,
        Some(root.path()),
        "",
        vec![
            Step::get(
                listing,
                json!({"objects": [
                    {"name": "elsewhere"},
                    {"name": "logs/"},
                    {"name": "logs/folder/"},
                    {"name": "logs/readme", "size": 3, "timeModified": "2020-01-01T00:00:00Z"},
                    {"name": "logs//readme"},
                ]}),
            ),
            Step::new("GET", "/n/store/b/demo/o/logs%2Ffolder%2F", 200, ""),
            Step::new("GET", "/n/store/b/demo/o/logs%2Freadme", 200, "new"),
        ],
    );
    fails(&output, "Multiple objects map to the same local path");
    let table = String::from_utf8(output.stdout).unwrap();
    for label in ["Skipped", "Downloaded", "Failed", "logs/readme"] {
        assert!(table.contains(label), "{table}");
    }
    assert!(destination.join("folder").is_dir());
    assert!(destination.join("stale").is_file());
    assert_eq!(fs::read(destination.join("readme")).unwrap(), b"new");
    assert_eq!(
        fs::metadata(destination.join("readme"))
            .unwrap()
            .modified()
            .unwrap(),
        std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_577_836_800)
    );

    let output = run(
        &args,
        Some(root.path()),
        "",
        vec![Step::get(listing, objects(&[]))],
    );
    assert!(succeeds(&output).contains("Deleted"));
    assert!(!destination.join("folder").exists() && !destination.join("stale").exists());
}

#[test]
fn sync_download_dry_run_reports_skips_and_invalid_parent_paths() {
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("blocking"), "keep").unwrap();
    let output = run(
        &["sync", "--dry-run", "--dest-dir", "."],
        Some(root.path()),
        "",
        vec![Step::get(
            DOWNLOADS,
            json!({"objects": [
                {"name": "blocking/file"},
                {"name": "skip", "archivalState": "Archived"},
                {"name": "bad:object"},
                {"name": "planned", "timeModified": "invalid"},
            ]}),
        )],
    );
    fails(&output, "Invalid destination path");
    assert!(String::from_utf8_lossy(&output.stderr).contains("not a safe relative path"));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.contains("Skipping object: skip") && stdout.contains("Downloading object: planned"),
        "{stdout}"
    );
    assert!(!root.path().join("planned").exists());

    let output = run(
        &["sync", "--dry-run", "--delete", "--dest-dir", "missing"],
        Some(root.path()),
        "",
        vec![Step::get(DOWNLOADS, objects(&["planned"]))],
    );
    assert!(succeeds(&output).contains("Downloading object: planned"));
    assert!(!root.path().join("missing").exists());
}

#[test]
fn bulk_download_checks_head_metadata_range_and_chunked_body() {
    let root = tempfile::tempdir().unwrap();
    let args = [
        "bulk-download",
        "--dest-dir",
        "new",
        "--no-overwrite",
        "--parallel-operations-count",
        "1",
        "--debug",
    ];
    let output = run(
        &args,
        Some(root.path()),
        "",
        vec![
            Step::get(DOWNLOADS, objects(&["large"])),
            Step::new("HEAD", "/n/store/b/demo/o/large", 200, "")
                .header("content-length", "134217729")
                .header("etag", "pinned"),
            Step::new("GET", "/n/store/b/demo/o/large", 206, "bad")
                .header("content-range", "bytes 1-3/134217729")
                .check(|req| {
                    assert_eq!(request_header(req, "range"), Some("bytes=0-134217727"));
                    assert_eq!(request_header(req, "if-match"), Some("pinned"));
                }),
        ],
    );
    fails(&output, "unexpected download range");
    assert_eq!(fs::read_dir(root.path().join("new")).unwrap().count(), 0);

    let output = run(
        &[
            "bulk-download",
            "--dest-dir",
            "new",
            "--no-multipart",
            "--overwrite",
            "--parallel-operations-count",
            "1",
        ],
        Some(root.path()),
        "",
        vec![
            Step::get(DOWNLOADS, objects(&["chunked"])),
            Step::new("GET", "/n/store/b/demo/o/chunked", 200, "abc").chunked(),
        ],
    );
    succeeds(&output);
    assert_eq!(fs::read(root.path().join("new/chunked")).unwrap(), b"abc");
}

#[test]
fn bulk_transfer_rejects_conflicting_options_and_unusable_paths() {
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("file"), "keep").unwrap();
    for (args, error) in [
        (
            vec!["sync", "--src-dir", ".", "--dest-dir", "."],
            "Only one",
        ),
        (vec!["sync"], "Either --src-dir or --dest-dir"),
        (
            vec!["sync", "--dest-dir", ".", "--content-type", "text/plain"],
            "cannot be specified with --dest-dir",
        ),
        (
            vec![
                "bulk-download",
                "--dest-dir",
                ".",
                "--overwrite",
                "--no-overwrite",
            ],
            "cannot be used together",
        ),
        (
            vec!["bulk-download", "--dest-dir", ".", "--part-size", "0"],
            "Invalid value for '--part-size'",
        ),
        (
            vec![
                "bulk-download",
                "--dest-dir",
                ".",
                "--multipart-download-threshold",
                "17592186044416",
            ],
            "--multipart-download-threshold is too large",
        ),
        (
            vec!["bulk-download", "--dest-dir", "file/missing"],
            "Not a directory",
        ),
        (
            vec![
                "bulk-download",
                "--dest-dir",
                ".",
                "--include",
                "*",
                "--exclude",
                "*.tmp",
            ],
            "cannot both be provided",
        ),
        (
            vec!["bulk-upload", "--src-dir", "file"],
            "does not have read permissions",
        ),
        (
            vec!["bulk-upload", "--src-dir", "missing"],
            "does not exist",
        ),
        (
            vec![
                "bulk-upload",
                "--src-dir",
                ".",
                "--parallel-upload-count",
                "1",
                "--no-multipart",
            ],
            "not applicable",
        ),
    ] {
        fails(&run(&args, Some(root.path()), "", vec![]), error);
    }
}

#[test]
fn bulk_download_leaves_the_old_file_when_confirmation_cannot_be_read() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("object");
    fs::write(&file, b"keep").unwrap();
    let output = run(
        &["bulk-download", "--dest-dir", "."],
        Some(root.path()),
        [0xff, b'\n'],
        vec![Step::get(DOWNLOADS, objects(&["object"]))],
    );
    fails(&output, "valid UTF-8");
    assert_eq!(fs::read(file).unwrap(), b"keep");
}

#[cfg(target_os = "linux")]
#[test]
fn bulk_download_reports_failure_to_create_its_destination() {
    let missing = format!("/proc/roci-test-{}", uuid::Uuid::new_v4());
    let output = run(&["bulk-download", "--dest-dir", &missing], None, "", vec![]);
    fails(&output, "No such file");
    assert!(!Path::new(&missing).exists());
}

fn check_body(request: &mut Request, expected: &[u8]) {
    let mut body = Vec::new();
    request.as_reader().read_to_end(&mut body).unwrap();
    assert!(body == expected, "unexpected payload for {}", request.url());
}

#[test]
fn bulk_upload_reports_checksum_outcomes_and_overwrite_conditions() {
    let source = tempfile::tempdir().unwrap();
    for name in ["different", "denied", "matching", "refused", "skipped"] {
        fs::write(source.path().join(name), "abc").unwrap();
    }
    let output = run(
        &[
            "bulk-upload",
            "--src-dir",
            ".",
            "--verify-checksum",
            "--parallel-upload-count",
            "1",
            "--output",
            "table",
        ],
        Some(source.path()),
        "y\nn\n",
        vec![
            Step::get(BUCKET, json!({})),
            Step::new("HEAD", "/n/store/b/demo/o/denied", 403, ""),
            Step::new("HEAD", "/n/store/b/demo/o/different", 404, ""),
            Step::new("HEAD", "/n/store/b/demo/o/matching", 200, "").header("etag", "old"),
            Step::new("HEAD", "/n/store/b/demo/o/refused", 404, ""),
            Step::new("HEAD", "/n/store/b/demo/o/skipped", 200, ""),
            Step::new("PUT", "/n/store/b/demo/o/different", 200, "")
                .header("opc-multipart-md5", "different")
                .check(|req| {
                    assert_eq!(request_header(req, "if-none-match"), Some("*"));
                    check_body(req, b"abc");
                }),
            Step::new("PUT", "/n/store/b/demo/o/matching", 200, "")
                .header("opc-content-md5", "kAFQmDzST7DWlj99KOF/cg==")
                .check(|req| {
                    assert_eq!(request_header(req, "if-match"), Some("old"));
                    check_body(req, b"abc");
                }),
            Step::json(
                "PUT",
                "/n/store/b/demo/o/refused",
                403,
                json!({"message": "put refused"}),
            ),
        ],
    );
    fails(&output, "md5 checksum does not match");
    let stdout = String::from_utf8(output.stdout).unwrap();
    for text in [
        "md5 checksum matches",
        "Skipped",
        "skipped",
        "denied",
        "put refused",
    ] {
        assert!(stdout.contains(text), "{stdout}");
    }
}

#[test]
fn bulk_upload_dry_run_only_prints_files_it_would_upload() {
    let source = tempfile::tempdir().unwrap();
    fs::write(source.path().join("new"), "abc").unwrap();
    fs::write(source.path().join("old"), "old").unwrap();
    let output = run(
        &[
            "bulk-upload",
            "--src-dir",
            ".",
            "--dry-run",
            "--no-overwrite",
        ],
        Some(source.path()),
        "",
        vec![
            Step::get(BUCKET, json!({})),
            Step::new("HEAD", "/n/store/b/demo/o/new", 404, ""),
            Step::new("HEAD", "/n/store/b/demo/o/old", 200, ""),
        ],
    );
    assert_eq!(succeeds(&output), "./new\n");
}

#[test]
fn bulk_upload_streams_multipart_files_in_part_order() {
    let source = tempfile::tempdir().unwrap();
    let first = vec![b'a'; 1024 * 1024];
    fs::write(source.path().join("large"), [&first[..], b"b"].concat()).unwrap();
    let output = run(&["bulk-upload", "--src-dir", ".", "--overwrite", "--disable-parallel-uploads", "--part-size", "1"], Some(source.path()), "", vec![
        Step::get(BUCKET, json!({})),
        Step::json("POST", "/n/store/b/demo/u", 200, json!({"uploadId": "upload"}))
            .check(|req| check_body(req, br#"{"object":"large"}"#)),
        Step::new("PUT", "/n/store/b/demo/u/large?uploadId=upload&uploadPartNum=1", 200, "").header("etag", "first")
            .check(|req| check_body(req, &first)),
        Step::new("PUT", "/n/store/b/demo/u/large?uploadId=upload&uploadPartNum=2", 200, "").header("etag", "second")
            .check(|req| check_body(req, b"b")),
        Step::new("POST", "/n/store/b/demo/u/large?uploadId=upload", 200, "").header("etag", "committed")
            .check(|req| check_body(req, br#"{"partsToCommit":[{"partNum":1,"etag":"first"},{"partNum":2,"etag":"second"}],"partsToExclude":[]}"#)),
    ]);
    let report: Value = serde_json::from_str(&succeeds(&output)).unwrap();
    assert_eq!(report["uploaded-objects"]["large"]["etag"], "committed");
}

#[test]
fn bulk_upload_reports_a_multipart_creation_failure() {
    let source = tempfile::tempdir().unwrap();
    fs::write(source.path().join("large"), vec![0; 1024 * 1024 + 1]).unwrap();
    let output = run(
        &[
            "bulk-upload",
            "--src-dir",
            ".",
            "--overwrite",
            "--part-size",
            "1",
        ],
        Some(source.path()),
        "",
        vec![
            Step::get(BUCKET, json!({})),
            Step::json(
                "POST",
                "/n/store/b/demo/u",
                403,
                json!({"message": "multipart refused"}),
            ),
        ],
    );
    fails(&output, "multipart refused");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["uploaded-objects"], json!({}));
    assert!(report["upload-failures"]["large"].is_string());
}

#[test]
fn sync_upload_checks_directory_markers_changes_and_remote_deletion_failures() {
    let source = tempfile::tempdir().unwrap();
    fs::create_dir(source.path().join("empty")).unwrap();
    fs::write(source.path().join("update"), "new").unwrap();
    let heads = || {
        vec![
            Step::get(BUCKET, json!({})),
            Step::new("HEAD", "/n/store/b/demo/o/update", 200, "old")
                .header("last-modified", "Thu, 01 Jan 1970 00:00:00 GMT"),
            Step::new("HEAD", "/n/store/b/demo/o/empty%2F", 200, ""),
        ]
    };
    let mut steps = heads();
    steps.extend([
        Step::new("PUT", "/n/store/b/demo/o/update", 200, "").check(|req| {
            assert_eq!(request_header(req, "if-match"), None);
            check_body(req, b"new");
        }),
        Step::get(
            OBJECTS,
            json!({"objects": [{"name": "update"}], "nextStartWith": "next"}),
        ),
        Step::get(
            "/n/store/b/demo/o?start=next&limit=1000&fields=name",
            objects(&["", ".", "..", "extra", "empty/"]),
        ),
        Step::json(
            "DELETE",
            "/n/store/b/demo/o/extra",
            403,
            json!({"message": "deletion refused"}),
        ),
    ]);
    let output = run(
        &["sync", "--src-dir", ".", "--delete", "--output", "table"],
        Some(source.path()),
        "",
        steps,
    );
    fails(&output, "deletion refused");
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.contains("Uploaded") && stdout.contains("Skipped") && stdout.contains("empty/"),
        "{stdout}"
    );

    let mut steps = heads();
    steps[1] = Step::new("HEAD", "/n/store/b/demo/o/update", 403, "");
    let output = run(
        &["sync", "--src-dir", ".", "--delete", "--dry-run"],
        Some(source.path()),
        "",
        steps,
    );
    fails(&output, "update:");
    assert!(String::from_utf8_lossy(&output.stdout).contains("Skipping file: ./empty/"));
}

#[test]
fn sync_upload_never_deletes_from_an_incomplete_listing() {
    let source = tempfile::tempdir().unwrap();
    let next = json!({"objects": [{"name": "extra"}], "nextStartWith": "again"});
    let output = run(
        &["sync", "--src-dir", ".", "--delete"],
        Some(source.path()),
        "",
        vec![
            Step::get(BUCKET, json!({})),
            Step::get(OBJECTS, next.clone()),
            Step::get("/n/store/b/demo/o?start=again&limit=1000&fields=name", next),
        ],
    );
    fails(&output, "repeated listing cursor");
}

#[test]
fn bulk_delete_dry_run_traverses_empty_pages_to_the_terminal_page() {
    // Representative generated case replayed through the loopback
    // recorder (ticket 91): an empty page with a continuation is
    // followed, item order is retained, and the terminal page
    // produces no trailing request — the recorder fails on any
    // request beyond these exact targets.
    let output = run(
        &["bulk-delete", "--dry-run"],
        None,
        "",
        vec![
            Step::get(
                OBJECTS,
                json!({"objects": [{"name": "a"}], "nextStartWith": "tok-b"}),
            ),
            Step::get(
                "/n/store/b/demo/o?start=tok-b&limit=1000&fields=name",
                json!({"objects": [], "nextStartWith": "tok-c"}),
            ),
            Step::get(
                "/n/store/b/demo/o?start=tok-c&limit=1000&fields=name",
                objects(&["b", "c"]),
            ),
        ],
    );
    let document: Value = serde_json::from_str(&succeeds(&output)).unwrap();
    assert_eq!(document["deleted-objects"], json!(["a", "b", "c"]));
    assert_eq!(document["delete-failures"], json!({}));
}

#[test]
fn sync_upload_never_deletes_from_a_cyclic_or_failed_listing() {
    // Minimized multi-step cycle (tok-a -> tok-b -> tok-a) and a
    // second-page failure, replayed through the loopback recorder:
    // the destructive sync consumer must not issue any DELETE for a
    // listing that never completed, so neither step list contains
    // one and the recorder rejects any extra request.
    let source = tempfile::tempdir().unwrap();
    let output = run(
        &["sync", "--src-dir", ".", "--delete"],
        Some(source.path()),
        "",
        vec![
            Step::get(BUCKET, json!({})),
            Step::get(
                OBJECTS,
                json!({"objects": [{"name": "extra-a"}], "nextStartWith": "tok-a"}),
            ),
            Step::get(
                "/n/store/b/demo/o?start=tok-a&limit=1000&fields=name",
                json!({"objects": [{"name": "extra-b"}], "nextStartWith": "tok-b"}),
            ),
            Step::get(
                "/n/store/b/demo/o?start=tok-b&limit=1000&fields=name",
                json!({"objects": [{"name": "extra-c"}], "nextStartWith": "tok-a"}),
            ),
        ],
    );
    fails(&output, "repeated listing cursor");

    let output = run(
        &["sync", "--src-dir", ".", "--delete"],
        Some(source.path()),
        "",
        vec![
            Step::get(BUCKET, json!({})),
            Step::get(
                OBJECTS,
                json!({"objects": [{"name": "extra"}], "nextStartWith": "tok-a"}),
            ),
            Step::json(
                "GET",
                "/n/store/b/demo/o?start=tok-a&limit=1000&fields=name",
                403,
                json!({"message": "listing refused"}),
            ),
        ],
    );
    fails(&output, "listing refused");
}

#[test]
fn sync_download_late_page_and_mixed_worker_failures_preserve_extras() {
    // Representative generated cases replayed through the loopback
    // recorder (ticket 93): a late listing page failure and a
    // failed download worker each suppress local deletion, while
    // the copy that already succeeded is not rolled back.
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("extra.txt"), "keep").unwrap();
    let args = ["sync", "--dest-dir", ".", "--delete"];
    let output = run(
        &args,
        Some(root.path()),
        "",
        vec![
            Step::get(
                DOWNLOADS,
                json!({"objects": [{"name": "new.txt", "size": 3}], "nextStartWith": "tok-b"}),
            ),
            Step::new("GET", "/n/store/b/demo/o/new.txt", 200, "new"),
            Step::json(
                "GET",
                "/n/store/b/demo/o?start=tok-b&limit=1000&fields=name%2Csize%2CtimeModified%2CarchivalState",
                403,
                json!({"message": "listing refused"}),
            ),
        ],
    );
    fails(&output, "listing refused");
    assert_eq!(fs::read(root.path().join("new.txt")).unwrap(), b"new");
    assert_eq!(fs::read(root.path().join("extra.txt")).unwrap(), b"keep");

    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("extra.txt"), "keep").unwrap();
    let output = run(
        &[
            "sync",
            "--dest-dir",
            ".",
            "--delete",
            "--parallel-operations-count",
            "1",
        ],
        Some(root.path()),
        "",
        vec![
            Step::get(
                DOWNLOADS,
                json!({"objects": [
                    {"name": "bad.txt", "size": 3},
                    {"name": "good.txt", "size": 3}
                ]}),
            ),
            Step::json(
                "GET",
                "/n/store/b/demo/o/bad.txt",
                403,
                json!({"message": "download refused"}),
            ),
            Step::new("GET", "/n/store/b/demo/o/good.txt", 200, "new"),
        ],
    );
    fails(&output, "download refused");
    assert_eq!(fs::read(root.path().join("good.txt")).unwrap(), b"new");
    assert_eq!(fs::read(root.path().join("extra.txt")).unwrap(), b"keep");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let report: Value = serde_json::from_str(&stdout[stdout.find('{').unwrap()..]).unwrap();
    assert_eq!(report["deleted-files"], json!([]));
}

#[test]
fn tla_counterexample_late_failure_after_complete_listing_preserves_extras() {
    // Ticket 97 defect experiment: removing the failed-transfers
    // precondition from the TLA+ sync model (verification/tla/)
    // yields the counterexample ListPage x3, Complete(a),
    // Complete(b), Fail(c), ConsiderExtra(extra1), Finish=applied.
    // The closest realizable download order is replayed here: the
    // listing completes, the last page's worker fails after earlier
    // workers succeeded, and the local extra must survive while the
    // successful copies are retained.
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("extra1.txt"), "keep").unwrap();
    let output = run(
        &[
            "sync",
            "--dest-dir",
            ".",
            "--delete",
            "--parallel-operations-count",
            "1",
        ],
        Some(root.path()),
        "",
        vec![
            Step::get(
                DOWNLOADS,
                json!({"objects": [
                    {"name": "a.txt", "size": 3},
                    {"name": "b.txt", "size": 3}
                ], "nextStartWith": "tok-b"}),
            ),
            Step::new("GET", "/n/store/b/demo/o/a.txt", 200, "aaa"),
            Step::new("GET", "/n/store/b/demo/o/b.txt", 200, "bbb"),
            Step::get(
                "/n/store/b/demo/o?start=tok-b&limit=1000&fields=name%2Csize%2CtimeModified%2CarchivalState",
                json!({"objects": [{"name": "c.txt", "size": 3}]}),
            ),
            Step::json(
                "GET",
                "/n/store/b/demo/o/c.txt",
                403,
                json!({"message": "download refused"}),
            ),
        ],
    );
    fails(&output, "download refused");
    assert_eq!(fs::read(root.path().join("a.txt")).unwrap(), b"aaa");
    assert_eq!(fs::read(root.path().join("b.txt")).unwrap(), b"bbb");
    assert_eq!(fs::read(root.path().join("extra1.txt")).unwrap(), b"keep");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let report: Value = serde_json::from_str(&stdout[stdout.find('{').unwrap()..]).unwrap();
    assert_eq!(report["deleted-files"], json!([]));
}

#[test]
fn sync_upload_mixed_outcomes_suppress_deletion_and_dry_run_plan_matches_live() {
    // Mixed successful and failed uploads never reach the remote
    // listing, so no DELETE can be issued; the successful copy is
    // reported, not rolled back.
    let source = tempfile::tempdir().unwrap();
    fs::write(source.path().join("a.txt"), "aaa").unwrap();
    fs::write(source.path().join("b.txt"), "bbb").unwrap();
    let output = run(
        &[
            "sync",
            "--src-dir",
            ".",
            "--delete",
            "--parallel-operations-count",
            "1",
        ],
        Some(source.path()),
        "",
        vec![
            Step::get(BUCKET, json!({})),
            Step::new("HEAD", "/n/store/b/demo/o/a.txt", 404, ""),
            Step::new("HEAD", "/n/store/b/demo/o/b.txt", 404, ""),
            Step::new("PUT", "/n/store/b/demo/o/a.txt", 200, ""),
            Step::json(
                "PUT",
                "/n/store/b/demo/o/b.txt",
                403,
                json!({"message": "upload refused"}),
            ),
        ],
    );
    fails(&output, "upload refused");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let report: Value = serde_json::from_str(&stdout[stdout.find('{').unwrap()..]).unwrap();
    assert!(
        report["uploaded-objects"].get("a.txt").is_some(),
        "{report}"
    );
    assert!(report["upload-failures"].get("b.txt").is_some(), "{report}");
    assert_eq!(report["deleted-objects"], json!([]));

    // The dry-run plan and the live deletions are the same eligible
    // set under prefix, filter and pagination; the dry run sends
    // no PUT or DELETE, which the recorder would reject.
    let source = tempfile::tempdir().unwrap();
    fs::write(source.path().join("new.txt"), "new").unwrap();
    let listing = "/n/store/b/demo/o?prefix=pre%2F&limit=1000&fields=name";
    let second = "/n/store/b/demo/o?prefix=pre%2F&start=tok-b&limit=1000&fields=name";
    let pages = || {
        vec![
            Step::get(
                listing,
                json!({"objects": [
                    {"name": "pre/extra.txt"},
                    {"name": "pre/extra.bin"},
                    {"name": "outside.txt"}
                ], "nextStartWith": "tok-b"}),
            ),
            Step::get(second, objects(&["pre/new.txt", "pre/also.txt"])),
        ]
    };
    let mut steps = vec![
        Step::get(BUCKET, json!({})),
        Step::new("HEAD", "/n/store/b/demo/o/pre%2Fnew.txt", 404, ""),
    ];
    steps.extend(pages());
    let output = run(
        &[
            "sync",
            "--src-dir",
            ".",
            "--prefix",
            "pre/",
            "--include",
            "*.txt",
            "--delete",
            "--dry-run",
        ],
        Some(source.path()),
        "",
        steps,
    );
    assert_eq!(
        succeeds(&output),
        "Uploading file: ./new.txt\nDeleting object: pre/extra.txt\nDeleting object: pre/also.txt\n"
    );

    let mut steps = vec![
        Step::get(BUCKET, json!({})),
        Step::new("HEAD", "/n/store/b/demo/o/pre%2Fnew.txt", 404, ""),
        Step::new("PUT", "/n/store/b/demo/o/pre%2Fnew.txt", 200, "")
            .check(|req| check_body(req, b"new")),
    ];
    steps.extend(pages());
    steps.extend([
        Step::new("DELETE", "/n/store/b/demo/o/pre%2Fextra.txt", 204, ""),
        Step::new("DELETE", "/n/store/b/demo/o/pre%2Falso.txt", 204, ""),
    ]);
    let output = run(
        &[
            "sync",
            "--src-dir",
            ".",
            "--prefix",
            "pre/",
            "--include",
            "*.txt",
            "--delete",
            "--parallel-operations-count",
            "1",
        ],
        Some(source.path()),
        "",
        steps,
    );
    let stdout = succeeds(&output);
    let report: Value = serde_json::from_str(&stdout[stdout.find('{').unwrap()..]).unwrap();
    assert_eq!(
        report["deleted-objects"],
        json!(["pre/extra.txt", "pre/also.txt"])
    );
}

#[cfg(unix)]
#[test]
fn sync_delete_preserves_selected_and_local_symlinks() {
    // Symlink scenarios are conditional on Unix symlink creation:
    // a followed source symlink is a selected entry whose remote
    // object survives, and a local destination symlink is neither
    // walked nor removed while a plain extra beside it is deleted.
    let source = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("data"), "data").unwrap();
    std::os::unix::fs::symlink(
        outside.path().join("data"),
        source.path().join("linked.txt"),
    )
    .unwrap();
    let output = run(
        &["sync", "--src-dir", ".", "--delete"],
        Some(source.path()),
        "",
        vec![
            Step::get(BUCKET, json!({})),
            Step::new("HEAD", "/n/store/b/demo/o/linked.txt", 200, "")
                .header("content-length", "4")
                .header("last-modified", "Thu, 01 Jan 2099 00:00:00 GMT")
                .header("etag", "same"),
            Step::get(OBJECTS, objects(&["linked.txt", "extra.txt"])),
            Step::new("DELETE", "/n/store/b/demo/o/extra.txt", 204, ""),
        ],
    );
    let stdout = succeeds(&output);
    let report: Value = serde_json::from_str(&stdout[stdout.find('{').unwrap()..]).unwrap();
    assert_eq!(report["skipped-objects"], json!(["linked.txt"]));
    assert_eq!(report["deleted-objects"], json!(["extra.txt"]));

    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("extra.txt"), "gone").unwrap();
    fs::write(outside.path().join("keep"), "untouched").unwrap();
    std::os::unix::fs::symlink(outside.path(), root.path().join("link")).unwrap();
    let _socket = std::os::unix::net::UnixListener::bind(root.path().join("socket")).unwrap();
    let output = run(
        &["sync", "--dest-dir", ".", "--delete"],
        Some(root.path()),
        "",
        vec![Step::get(DOWNLOADS, objects(&[]))],
    );
    let stdout = succeeds(&output);
    let report: Value = serde_json::from_str(&stdout[stdout.find('{').unwrap()..]).unwrap();
    assert_eq!(report["deleted-files"], json!(["./extra.txt"]));
    assert!(!root.path().join("extra.txt").exists());
    assert!(fs::symlink_metadata(root.path().join("link"))
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(fs::read(outside.path().join("keep")).unwrap(), b"untouched");
    assert!(root.path().join("socket").exists());
}

#[cfg(unix)]
#[test]
fn sync_download_propagates_local_listing_errors_without_deleting() {
    use std::os::unix::ffi::OsStrExt;

    let root = tempfile::tempdir().unwrap();
    let destination = root.path().join("destination");
    let nested = destination.join("nested");
    fs::create_dir_all(&nested).unwrap();
    let invalid = nested.join(std::ffi::OsStr::from_bytes(b"invalid\xff"));
    fs::write(&invalid, b"keep").unwrap();
    let output = run(
        &[
            "sync",
            "--dest-dir",
            "destination",
            "--delete",
            "--include",
            "*",
        ],
        Some(root.path()),
        "",
        vec![Step::get(DOWNLOADS, objects(&[]))],
    );
    fails(&output, "non-UTF-8");
    assert_eq!(fs::read(invalid).unwrap(), b"keep");
}

#[cfg(unix)]
#[test]
fn bulk_upload_handles_symlink_cycles_dangling_targets_and_special_files() {
    use std::os::unix::{fs::symlink, net::UnixListener};

    let source = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("data"), "abc").unwrap();
    symlink(outside.path().join("data"), source.path().join("linked")).unwrap();
    symlink("missing", source.path().join("dangling")).unwrap();
    symlink(".", source.path().join("inside-cycle")).unwrap();
    let _socket = UnixListener::bind(source.path().join("socket")).unwrap();
    let args = ["bulk-upload", "--src-dir", ".", "--overwrite", "--dry-run"];
    let output = run(
        &args,
        Some(source.path()),
        "",
        vec![Step::get(BUCKET, json!({}))],
    );
    assert_eq!(succeeds(&output), "./linked\n");

    let mut no_follow = args.to_vec();
    no_follow.push("--no-follow-symlinks");
    let output = run(
        &no_follow,
        Some(source.path()),
        "",
        vec![Step::get(BUCKET, json!({}))],
    );
    assert!(succeeds(&output).is_empty());

    symlink("self", source.path().join("self")).unwrap();
    fails(
        &run(
            &args,
            Some(source.path()),
            "",
            vec![Step::get(BUCKET, json!({}))],
        ),
        "Too many levels",
    );
    fs::remove_file(source.path().join("self")).unwrap();

    use std::os::unix::ffi::OsStrExt;
    fs::write(
        source.path().join(std::ffi::OsStr::from_bytes(b"bad\xff")),
        "",
    )
    .unwrap();
    fails(
        &run(
            &args,
            Some(source.path()),
            "",
            vec![Step::get(BUCKET, json!({}))],
        ),
        "non-UTF-8",
    );
}

#[test]
fn bulk_upload_reports_an_invalid_output_query() {
    let root = tempfile::tempdir().unwrap();
    let output = run(
        &["bulk-upload", "--src-dir", ".", "--query", "data["],
        Some(root.path()),
        "",
        vec![Step::get(BUCKET, json!({}))],
    );
    fails(&output, "Invalid jmespath expression");
}

#[test]
fn bulk_operations_propagate_query_and_listing_failures() {
    let root = tempfile::tempdir().unwrap();
    for (flags, path) in [
        (vec!["bulk-delete", "--dry-run"], OBJECTS),
        (vec!["bulk-download", "--dest-dir", "."], DOWNLOADS),
    ] {
        let mut args = flags.clone();
        args.extend(["--query", "data["]);
        fails(
            &run(
                &args,
                Some(root.path()),
                "",
                vec![Step::get(path, objects(&[]))],
            ),
            "Invalid jmespath expression",
        );
        fails(
            &run(
                &flags,
                Some(root.path()),
                "",
                vec![Step::json(
                    "GET",
                    path,
                    403,
                    json!({"message": "listing refused"}),
                )],
            ),
            "listing refused",
        );
    }
    fails(
        &run(&["bulk-download", "--dest-dir", ".", "--dry-run"], Some(root.path()), "", vec![
            Step::get(DOWNLOADS, json!({"nextStartWith": "again"})),
            Step::get("/n/store/b/demo/o?start=again&limit=1000&fields=name%2Csize%2CtimeModified%2CarchivalState", json!({"nextStartWith": "again"})),
        ]),
        "repeated listing cursor",
    );
}

#[test]
#[cfg(target_os = "linux")]
fn bulk_download_leaves_the_destination_empty_when_workers_cannot_start() {
    let root = tempfile::tempdir().unwrap();
    let output = run_with_command(
        command_without_worker_slots(),
        &["bulk-download", "--dest-dir", ".", "--overwrite"],
        Some(root.path()),
        "",
        vec![Step::get(DOWNLOADS, objects(&["first", "second"]))],
    );
    fails(&output, "Resource temporarily unavailable");
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
}

#[cfg(target_os = "linux")]
#[test]
fn bulk_upload_stops_when_workers_cannot_start() {
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("first"), b"first").unwrap();
    fs::write(root.path().join("second"), b"second").unwrap();
    let output = run_with_command(
        command_without_worker_slots(),
        &["bulk-upload", "--src-dir", ".", "--overwrite"],
        Some(root.path()),
        "",
        vec![Step::get(BUCKET, json!({}))],
    );
    fails(&output, "Resource temporarily unavailable");
}

#[cfg(target_os = "linux")]
#[test]
fn bulk_delete_makes_no_mutations_when_workers_cannot_start() {
    let output = run_with_command(
        command_without_worker_slots(),
        &["bulk-delete", "--force"],
        None,
        "",
        vec![Step::get(OBJECTS, objects(&["first", "second"]))],
    );
    fails(&output, "Resource temporarily unavailable");
}

#[cfg(target_os = "linux")]
#[test]
fn sync_upload_does_not_list_remote_extras_when_workers_cannot_start() {
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("first"), b"first").unwrap();
    fs::write(root.path().join("second"), b"second").unwrap();
    let output = run_with_command(
        command_without_worker_slots(),
        &["sync", "--src-dir", ".", "--delete"],
        Some(root.path()),
        "",
        vec![
            Step::get(BUCKET, json!({})),
            Step::new("HEAD", "/n/store/b/demo/o/first", 404, ""),
            Step::new("HEAD", "/n/store/b/demo/o/second", 404, ""),
        ],
    );
    fails(&output, "Resource temporarily unavailable");
}

#[cfg(target_os = "linux")]
#[test]
fn sync_upload_cannot_delete_remote_extras_without_workers() {
    let root = tempfile::tempdir().unwrap();
    let output = run_with_command(
        command_without_worker_slots(),
        &["sync", "--src-dir", ".", "--delete"],
        Some(root.path()),
        "",
        vec![
            Step::get(BUCKET, json!({})),
            Step::get(OBJECTS, objects(&["first", "second"])),
        ],
    );
    fails(&output, "Resource temporarily unavailable");
}

#[cfg(target_os = "linux")]
#[test]
fn multipart_put_stops_when_part_workers_cannot_start() {
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("large"), vec![0; 1024 * 1024 + 1]).unwrap();
    let output = run_with_command(
        command_without_worker_slots(),
        &[
            "put",
            "--file",
            "large",
            "--force",
            "--part-size",
            "1",
            "--parallel-upload-count",
            "2",
        ],
        Some(root.path()),
        "",
        vec![Step::json(
            "POST",
            "/n/store/b/demo/u",
            200,
            json!({"uploadId": "upload"}),
        )],
    );
    fails(&output, "Resource temporarily unavailable");
}

#[cfg(unix)]
#[test]
fn sync_download_preserves_an_empty_directory_with_an_unrepresentable_name() {
    use std::os::unix::ffi::OsStrExt;

    let root = tempfile::tempdir().unwrap();
    let invalid = root
        .path()
        .join(std::ffi::OsStr::from_bytes(b"invalid\xff"));
    fs::create_dir(&invalid).unwrap();
    let output = run(
        &["sync", "--dest-dir", ".", "--delete", "--include", "*"],
        Some(root.path()),
        "",
        vec![Step::get(DOWNLOADS, objects(&[]))],
    );
    fails(&output, "non-UTF-8");
    assert!(invalid.is_dir());
}

#[test]
fn bulk_upload_rejects_a_part_size_that_overflows_bytes() {
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("file"), b"data").unwrap();
    let output = run(
        &[
            "bulk-upload",
            "--src-dir",
            ".",
            "--overwrite",
            "--part-size",
            "17592186044416",
        ],
        Some(root.path()),
        "",
        vec![Step::get(BUCKET, json!({}))],
    );
    fails(&output, "--part-size must be a positive number of MiB");
}

#[cfg(target_os = "linux")]
#[test]
fn bulk_download_preserves_the_existing_file_when_its_prompt_cannot_flush() {
    let root = tempfile::tempdir().unwrap();
    let existing = root.path().join("existing");
    fs::write(&existing, b"keep").unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
    command.stdout(
        fs::OpenOptions::new()
            .write(true)
            .open("/dev/full")
            .unwrap(),
    );
    let output = run_with_command(
        command,
        &["bulk-download", "--dest-dir", "."],
        Some(root.path()),
        "y\n",
        vec![Step::get(DOWNLOADS, objects(&["existing"]))],
    );
    fails(&output, "No space left on device");
    assert_eq!(fs::read(&existing).unwrap(), b"keep");
}

#[cfg(target_os = "linux")]
fn command_with_explicit_credentials_and_no_home() -> Command {
    let mut command = Command::new("/bin/bash");
    command.args([
        "-ec",
        r#"export OCI_CLI_CONFIG_FILE="$HOME/.oci/config" OCI_CLI_KEY_FILE="$HOME/.oci/key.pem"
           unset HOME
           exec "$@""#,
        "_",
        env!("CARGO_BIN_EXE_roci"),
    ]);
    command
}

#[cfg(target_os = "linux")]
#[test]
fn bulk_download_requires_home_to_expand_a_tilde_destination() {
    let output = run_with_command(
        command_with_explicit_credentials_and_no_home(),
        &["bulk-download", "--dest-dir", "~/data"],
        None,
        "",
        vec![],
    );
    fails(&output, "environment variable not found");
}

#[cfg(target_os = "linux")]
#[test]
fn bulk_upload_requires_home_to_expand_a_tilde_source() {
    let output = run_with_command(
        command_with_explicit_credentials_and_no_home(),
        &["bulk-upload", "--src-dir", "~/data"],
        None,
        "",
        vec![],
    );
    fails(&output, "environment variable not found");
}

#[cfg(target_os = "linux")]
fn command_without_privileged_file_access() -> Command {
    let mut command = Command::new("/bin/bash");
    command.args([
        "-ec",
        r#"if (( EUID == 0 )); then
               exec setpriv --bounding-set=-dac_override,-dac_read_search "$@"
           fi
           exec "$@""#,
        "_",
        env!("CARGO_BIN_EXE_roci"),
    ]);
    command
}

#[cfg(target_os = "linux")]
#[test]
fn sync_download_reports_when_an_extra_file_cannot_be_removed() {
    use std::os::unix::fs::PermissionsExt;

    let root = tempfile::tempdir().unwrap();
    let extra = root.path().join("extra");
    fs::write(&extra, b"keep").unwrap();
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o555)).unwrap();
    let output = run_with_command(
        command_without_privileged_file_access(),
        &["sync", "--dest-dir", ".", "--delete"],
        Some(root.path()),
        "",
        vec![Step::get(DOWNLOADS, objects(&[]))],
    );
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
    fails(&output, "Permission denied");
    assert_eq!(fs::read(extra).unwrap(), b"keep");
}

#[cfg(target_os = "linux")]
#[test]
fn sync_download_reports_when_an_extra_directory_cannot_be_removed() {
    use std::os::unix::fs::PermissionsExt;

    let root = tempfile::tempdir().unwrap();
    let extra = root.path().join("extra");
    fs::create_dir(&extra).unwrap();
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o555)).unwrap();
    let output = run_with_command(
        command_without_privileged_file_access(),
        &["sync", "--dest-dir", ".", "--delete"],
        Some(root.path()),
        "",
        vec![Step::get(DOWNLOADS, objects(&[]))],
    );
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
    fails(&output, "Permission denied");
    assert!(extra.is_dir());
}

#[cfg(target_os = "linux")]
#[test]
fn sync_upload_preserves_remote_extras_when_a_source_subdirectory_cannot_be_read() {
    use std::os::unix::fs::PermissionsExt;

    let root = tempfile::tempdir().unwrap();
    let blocked = root.path().join("blocked");
    fs::create_dir(&blocked).unwrap();
    fs::set_permissions(&blocked, fs::Permissions::from_mode(0o000)).unwrap();
    let output = run_with_command(
        command_without_privileged_file_access(),
        &["sync", "--src-dir", ".", "--delete"],
        Some(root.path()),
        "",
        vec![Step::get(BUCKET, json!({}))],
    );
    fs::set_permissions(&blocked, fs::Permissions::from_mode(0o700)).unwrap();
    fails(&output, "Permission denied");
}

#[test]
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn put_sends_no_request_when_local_file_metadata_cannot_be_read() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("source");
    fs::write(&file, b"keep").unwrap();
    let library = linux_io_fault::compile(root.path());
    let mut command = Command::new("/usr/bin/env");
    command
        .arg(format!("LD_PRELOAD={}", library.display()))
        .arg(format!("ROCI_TEST_FSTAT_PATH_PREFIX={}", file.display()))
        .arg(env!("CARGO_BIN_EXE_roci"));
    let output = run_with_command(
        command,
        &["put", "--file", "source", "--force"],
        Some(root.path()),
        "",
        vec![],
    );
    fails(&output, "Input/output error");
    assert_eq!(fs::read(file).unwrap(), b"keep");
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn command_with_io_fault(fixture: &Path, variable: &str, path: &Path) -> Command {
    let library = linux_io_fault::compile(fixture);
    let mut command = Command::new("/usr/bin/env");
    command
        .arg(format!("LD_PRELOAD={}", library.display()))
        .arg(format!("{variable}={}", path.display()))
        .arg(env!("CARGO_BIN_EXE_roci"));
    command
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn sync_download_preserves_files_when_applying_the_remote_timestamp_fails() {
    let root = tempfile::tempdir().unwrap();
    let original = root.path().join("object");
    let extra = root.path().join("extra");
    fs::write(&original, b"old content").unwrap();
    fs::write(&extra, b"keep").unwrap();
    let faults = tempfile::tempdir().unwrap();
    let output = run_with_command(
        command_with_io_fault(
            faults.path(),
            "ROCI_TEST_FUTIMENS_PATH_PREFIX",
            &root.path().join(".roci-download-"),
        ),
        &["sync", "--dest-dir", ".", "--delete"],
        Some(root.path()),
        "",
        vec![
            Step::get(
                DOWNLOADS,
                json!({"objects": [
                    {"name":"object","size":3,"timeModified":"2026-01-01T00:00:00Z"}
                ]}),
            ),
            Step::new("GET", "/n/store/b/demo/o/object", 200, "new"),
        ],
    );
    fails(&output, "Input/output error");
    assert_eq!(fs::read(original).unwrap(), b"old content");
    assert_eq!(fs::read(extra).unwrap(), b"keep");
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 2);
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn sync_upload_does_not_mutate_remote_objects_after_a_directory_read_error() {
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("local"), b"local").unwrap();
    let faults = tempfile::tempdir().unwrap();
    let output = run_with_command(
        command_with_io_fault(faults.path(), "ROCI_TEST_READDIR_PATH_PREFIX", root.path()),
        &["sync", "--src-dir", ".", "--delete"],
        Some(root.path()),
        "",
        vec![Step::get(BUCKET, json!({}))],
    );
    fails(&output, "Input/output error");
}

#[test]
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn bulk_download_does_not_write_through_a_replaced_destination() {
    let root = tempfile::tempdir().unwrap();
    let destination = root.path().join("destination");
    let faults = tempfile::tempdir().unwrap();
    let output = run_with_command(
        command_with_io_fault(
            faults.path(),
            "ROCI_TEST_REPLACE_CREATED_DIRECTORY",
            &destination,
        ),
        &["bulk-download", "--dest-dir", destination.to_str().unwrap()],
        Some(root.path()),
        "",
        vec![],
    );
    fails(&output, "Not a directory");
    assert_eq!(fs::read(destination).unwrap(), b"");
}

#[test]
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn sync_upload_stops_if_an_untyped_source_entry_cannot_be_inspected() {
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("unknown-entry"), b"keep").unwrap();
    let faults = tempfile::tempdir().unwrap();
    let output = run_with_command(
        command_with_io_fault(
            faults.path(),
            "ROCI_TEST_UNTYPED_DIRECTORY_PREFIX",
            root.path(),
        ),
        &["sync", "--src-dir", ".", "--delete"],
        Some(root.path()),
        "",
        vec![Step::get(BUCKET, json!({}))],
    );
    fails(&output, "Input/output error");
}

#[test]
fn put_preserves_an_explicit_content_type() {
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("source.txt"), b"data").unwrap();
    let out = run(
        &[
            "put",
            "--file",
            "source.txt",
            "--force",
            "--content-type",
            "application/x-roci",
        ],
        Some(root.path()),
        "",
        vec![
            Step::new("PUT", "/n/store/b/demo/o/source.txt", 200, "").check(|request| {
                assert_eq!(
                    request_header(request, "content-type"),
                    Some("application/x-roci")
                )
            }),
        ],
    );
    succeeds(&out);
}

#[cfg(target_os = "linux")]
#[test]
fn sync_download_stops_at_an_unreadable_local_subdirectory() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    let blocked = root.path().join("blocked");
    fs::create_dir(&blocked).unwrap();
    fs::set_permissions(&blocked, fs::Permissions::from_mode(0o000)).unwrap();
    let output = run_with_command(
        command_without_privileged_file_access(),
        &["sync", "--dest-dir", ".", "--delete"],
        Some(root.path()),
        "",
        vec![Step::get(DOWNLOADS, objects(&[]))],
    );
    fs::set_permissions(&blocked, fs::Permissions::from_mode(0o700)).unwrap();
    fails(&output, "Permission denied");
    assert!(blocked.is_dir());
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn bulk_upload_stops_when_source_canonicalization_fails() {
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("source"), b"data").unwrap();
    let faults = tempfile::tempdir().unwrap();
    let output = run_with_command(
        command_with_io_fault(faults.path(), "ROCI_TEST_BROKEN_REALPATH", root.path()),
        &[
            "bulk-upload",
            "--src-dir",
            root.path().to_str().unwrap(),
            "--overwrite",
        ],
        Some(root.path()),
        "",
        vec![Step::get(BUCKET, json!({}))],
    );
    fails(&output, "Input/output error");
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn put_does_not_send_an_object_when_its_checksum_cannot_be_read() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("source");
    fs::write(&file, b"data").unwrap();
    let faults = tempfile::tempdir().unwrap();
    let output = run_with_command(
        command_with_io_fault(faults.path(), "ROCI_TEST_PREAD_PATH_PREFIX", &file),
        &[
            "put",
            "--file",
            "source",
            "--force",
            "--opc-checksum-algorithm",
            "SHA256",
        ],
        Some(root.path()),
        "",
        vec![],
    );
    fails(&output, "Input/output error");
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn multipart_put_does_not_send_a_part_when_its_service_checksum_cannot_be_read() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("source");
    fs::write(&file, vec![0; 1024 * 1024 + 1]).unwrap();
    let faults = tempfile::tempdir().unwrap();
    let output = run_with_command(
        command_with_io_fault(faults.path(), "ROCI_TEST_PREAD_PATH_PREFIX", &file),
        &[
            "put",
            "--file",
            "source",
            "--force",
            "--part-size",
            "1",
            "--disable-parallel-uploads",
            "--opc-checksum-algorithm",
            "SHA256",
        ],
        Some(root.path()),
        "",
        vec![Step::json(
            "POST",
            "/n/store/b/demo/u",
            200,
            json!({"uploadId": "upload"}),
        )],
    );
    fails(&output, "Input/output error");
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn multipart_put_does_not_send_a_part_when_its_local_md5_cannot_be_read() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("source");
    fs::write(&file, vec![0; 1024 * 1024 + 1]).unwrap();
    let faults = tempfile::tempdir().unwrap();
    let output = run_with_command(
        command_with_io_fault(faults.path(), "ROCI_TEST_PREAD_PATH_PREFIX", &file),
        &[
            "put",
            "--file",
            "source",
            "--force",
            "--part-size",
            "1",
            "--disable-parallel-uploads",
            "--verify-checksum",
        ],
        Some(root.path()),
        "",
        vec![Step::json(
            "POST",
            "/n/store/b/demo/u",
            200,
            json!({"uploadId": "upload"}),
        )],
    );
    fails(&output, "Input/output error");
}

#[test]
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn bulk_download_keeps_the_old_file_when_writing_the_replacement_fails() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("object");
    fs::write(&file, b"keep").unwrap();
    let faults = tempfile::tempdir().unwrap();
    let output = run_with_command(
        command_with_io_fault(
            faults.path(),
            "ROCI_TEST_WRITE_PATH_PREFIX",
            &root.path().join(".roci-download-"),
        ),
        &["bulk-download", "--dest-dir", ".", "--overwrite"],
        Some(root.path()),
        "",
        vec![
            Step::get(
                DOWNLOADS,
                json!({"objects": [{"name": "object", "size": 3}]}),
            ),
            Step::new("GET", "/n/store/b/demo/o/object", 200, "new"),
        ],
    );
    fails(&output, "Input/output error");
    assert_eq!(fs::read(file).unwrap(), b"keep");
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
}

#[test]
fn bulk_download_reports_head_full_get_and_range_errors() {
    let root = tempfile::tempdir().unwrap();
    let error = |method, path| Step::json(method, path, 403, json!({"message": "read refused"}));
    let output = run(
        &[
            "bulk-download",
            "--dest-dir",
            ".",
            "--overwrite",
            "--parallel-operations-count",
            "1",
        ],
        Some(root.path()),
        "",
        vec![
            Step::get(
                DOWNLOADS,
                json!({"objects": [
                    {"name": "head"},
                    {"name": "full", "size": 1},
                    {"name": "range", "size": 134_217_729},
                ]}),
            ),
            error("HEAD", "/n/store/b/demo/o/head"),
            error("GET", "/n/store/b/demo/o/full"),
            error("GET", "/n/store/b/demo/o/range"),
        ],
    );
    fails(&output, "read refused");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    for name in ["head", "full", "range"] {
        assert!(report["download-failures"][name].is_string(), "{report}");
    }
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
}

#[test]
fn bulk_upload_preserves_failures_when_source_changes_during_preflight() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("file");
    fs::write(&path, "original").unwrap();
    let output = run(
        &["bulk-upload", "--src-dir", "."],
        Some(root.path()),
        "",
        vec![
            Step::get(BUCKET, json!({})),
            Step::new("HEAD", "/n/store/b/demo/o/file", 404, "")
                .check(|_| fs::remove_file(&path).unwrap()),
        ],
    );
    fails(&output, "No such file");

    fs::write(&path, "original").unwrap();
    let output = run(
        &["sync", "--src-dir", ".", "--dry-run"],
        Some(root.path()),
        "",
        vec![
            Step::get(BUCKET, json!({})),
            Step::new("HEAD", "/n/store/b/demo/o/file", 200, "original")
                .check(|_| fs::remove_file(&path).unwrap()),
        ],
    );
    fails(&output, "No such file");

    fs::write(&path, "original").unwrap();
    let output = run(
        &[
            "bulk-upload",
            "--src-dir",
            ".",
            "--verify-checksum",
            "--overwrite",
        ],
        Some(root.path()),
        "",
        vec![
            Step::get(BUCKET, json!({})),
            Step::new("PUT", "/n/store/b/demo/o/file", 200, "").check(|req| {
                check_body(req, b"original");
                fs::write(&path, "").unwrap();
            }),
        ],
    );
    fails(&output, "source shrank during transfer");
}

#[cfg(unix)]
#[test]
fn bulk_upload_reports_a_source_that_stops_being_a_directory() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    fs::create_dir(&source).unwrap();
    let output = run(
        &["bulk-upload", "--src-dir", "source", "--overwrite"],
        Some(root.path()),
        "",
        vec![Step::get(BUCKET, json!({})).check(|_| {
            fs::remove_dir(&source).unwrap();
            fs::write(&source, b"replacement").unwrap();
        })],
    );
    fails(&output, "Not a directory");
    assert_eq!(fs::read(source).unwrap(), b"replacement");
}

#[cfg(unix)]
#[test]
fn sync_upload_keeps_remote_extras_when_the_source_directory_is_replaced() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    fs::create_dir(&source).unwrap();
    let output = run(
        &["sync", "--src-dir", "source", "--delete"],
        Some(root.path()),
        "",
        vec![Step::get(BUCKET, json!({})).check(|_| {
            fs::remove_dir(&source).unwrap();
            fs::write(&source, b"replacement").unwrap();
        })],
    );
    fails(&output, "Not a directory");
    assert_eq!(fs::read(source).unwrap(), b"replacement");
}

#[test]
fn sync_download_preserves_existing_files_after_a_truncated_transfer() {
    let root = tempfile::tempdir().unwrap();
    let destination = root.path().join("nested/download");
    let extra = root.path().join("local-only");
    fs::create_dir(root.path().join("nested")).unwrap();
    fs::write(&destination, b"previous contents").unwrap();
    fs::write(&extra, b"keep").unwrap();
    let output = run(
        &["sync", "--dest-dir", ".", "--delete"],
        Some(root.path()),
        "",
        vec![
            Step::get(
                DOWNLOADS,
                json!({"objects": [{"name": "nested/download", "size": 4}]}),
            ),
            Step::new("GET", "/n/store/b/demo/o/nested%2Fdownload", 200, "abc").chunked(),
        ],
    );
    fails(&output, "unexpected download length");
    assert_eq!(fs::read(destination).unwrap(), b"previous contents");
    assert_eq!(fs::read(extra).unwrap(), b"keep");
    assert_eq!(fs::read_dir(root.path().join("nested")).unwrap().count(), 1);
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 2);
}

#[test]
fn bulk_upload_propagates_validation_and_bucket_access_failures() {
    let root = tempfile::tempdir().unwrap();
    for (flags, message, after_bucket) in [
        (
            vec![
                "bulk-upload",
                "--src-dir",
                ".",
                "--include",
                "*",
                "--exclude",
                "*",
            ],
            "cannot both be provided",
            false,
        ),
        (
            vec![
                "bulk-upload",
                "--src-dir",
                ".",
                "--overwrite",
                "--no-overwrite",
            ],
            "cannot be used together",
            false,
        ),
        (
            vec![
                "bulk-upload",
                "--src-dir",
                ".",
                "--encryption-key-file",
                "missing.key",
            ],
            "No such file",
            true,
        ),
        (
            vec!["sync", "--src-dir", ".", "--include", "*", "--exclude", "*"],
            "cannot both be provided",
            false,
        ),
        (
            vec!["sync", "--src-dir", "missing"],
            "does not exist",
            false,
        ),
        (
            vec![
                "sync",
                "--src-dir",
                ".",
                "--encryption-key-file",
                "missing.key",
            ],
            "No such file",
            false,
        ),
        (
            vec!["sync", "--src-dir", ".", "--parallel-operations-count", "0"],
            "Invalid value",
            false,
        ),
    ] {
        let steps = if after_bucket {
            vec![Step::get(BUCKET, json!({}))]
        } else {
            vec![]
        };
        fails(&run(&flags, Some(root.path()), "", steps), message);
    }
    for operation in ["bulk-upload", "sync"] {
        let args = [operation, "--src-dir", "."];
        fails(
            &run(
                &args,
                Some(root.path()),
                "",
                vec![Step::json(
                    "GET",
                    BUCKET,
                    403,
                    json!({"message": "bucket refused"}),
                )],
            ),
            "bucket refused",
        );
    }
}

#[test]
fn sync_upload_leaves_remote_extras_when_transfer_fails() {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("empty")).unwrap();
    let args = ["sync", "--src-dir", ".", "--delete"];
    let output = run(
        &args,
        Some(root.path()),
        "",
        vec![
            Step::get(BUCKET, json!({})),
            Step::new("HEAD", "/n/store/b/demo/o/empty%2F", 404, ""),
            Step::json(
                "PUT",
                "/n/store/b/demo/o/empty%2F",
                403,
                json!({"message": "marker refused"}),
            ),
        ],
    );
    fails(&output, "marker refused");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["deleted-objects"], json!([]));
    assert_eq!(report["delete-failures"], json!({}));

    let output = run(
        &args,
        Some(root.path()),
        "",
        vec![
            Step::get(BUCKET, json!({})),
            Step::new("HEAD", "/n/store/b/demo/o/empty%2F", 200, ""),
            Step::json("GET", OBJECTS, 403, json!({"message": "listing refused"})),
        ],
    );
    fails(&output, "listing refused");
}
