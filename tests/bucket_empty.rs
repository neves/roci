//! `os bucket delete --empty` against loopback fixtures: partial
//! failures, malformed listings and other cases whose reference
//! output embeds a Python traceback (with local paths and a
//! timestamp), so they cannot be recorded as parity goldens. The
//! request sequence, exit status and output structure still match
//! the pinned reference captures.

#[allow(dead_code)]
mod support;

use serde_json::{json, Value};
use std::{
    io::{Cursor, Seek, Write},
    process::{Command, Output},
};
use tiny_http::{Header, Response, Server, StatusCode};

const BUCKET: &str = "/n/store/b/demo";
const REP: &str = "/n/store/b/demo/replicationPolicies?limit=1000";
const PAR: &str = "/n/store/b/demo/p?limit=1000";
const OBJECTS: &str = "/n/store/b/demo/o?limit=1000&fields=name";
const VERSIONS: &str = "/n/store/b/demo/objectversions?limit=1000&fields=name";
const UPLOADS: &str = "/n/store/b/demo/u?limit=1000";

struct Step {
    method: &'static str,
    path: String,
    status: u16,
    body: Vec<u8>,
    headers: Vec<Header>,
}

impl Step {
    fn json(method: &'static str, path: &str, status: u16, body: Value) -> Self {
        Self {
            method,
            path: path.into(),
            status,
            body: body.to_string().into_bytes(),
            headers: vec![Header::from_bytes("content-type", "application/json").unwrap()],
        }
    }

    fn get(path: &str, body: Value) -> Self {
        Self::json("GET", path, 200, body)
    }

    fn bucket(versioning: &str) -> Self {
        Self::get(BUCKET, json!({"name": "demo", "versioning": versioning}))
    }

    fn delete(path: &str) -> Self {
        Self {
            method: "DELETE",
            path: path.into(),
            status: 204,
            body: Vec::new(),
            headers: Vec::new(),
        }
    }

    fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push(Header::from_bytes(name, value).unwrap());
        self
    }
}

fn run(args: &[&str], stdin: &str, steps: Vec<Step>) -> Output {
    run_env(args, stdin, steps, &[])
}

fn run_env(args: &[&str], stdin: &str, steps: Vec<Step>, env: &[(&str, &str)]) -> Output {
    run_command(
        Command::new(env!("CARGO_BIN_EXE_roci")),
        args,
        stdin,
        steps,
        env,
    )
}

fn run_command(
    mut command: Command,
    args: &[&str],
    stdin: &str,
    steps: Vec<Step>,
    env: &[(&str, &str)],
) -> Output {
    let home = support::home(&serde_json::from_value(json!({"path": "/", "reply": null})).unwrap());
    let server = Server::http("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}", server.server_addr());
    let mut input = tempfile::tempfile().unwrap();
    input.write_all(stdin.as_bytes()).unwrap();
    input.rewind().unwrap();
    command
        .env_clear()
        .envs(std::env::vars_os().filter(|(name, _)| name == "LLVM_PROFILE_FILE"))
        .env("HOME", home.path())
        .env("USERPROFILE", home.path())
        .args(args)
        .args(["--endpoint", &endpoint])
        .stdin(input);
    for (name, value) in env {
        command.env(name, value);
    }
    std::thread::scope(|scope| {
        let handler = scope.spawn(|| {
            for step in steps {
                let request = server
                    .recv()
                    .map_err(|_| format!("missing {} {}", step.method, step.path))?;
                let observed = format!("{} {}", request.method(), request.url());
                let expected = format!("{} {}", step.method, step.path);
                if observed != expected {
                    request.respond(Response::empty(400)).unwrap();
                    return Err(format!("expected {expected}, got {observed}"));
                }
                let length = step.body.len();
                request
                    .respond(Response::new(
                        StatusCode(step.status),
                        step.headers,
                        Cursor::new(step.body),
                        Some(length),
                        None,
                    ))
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

fn empty_args<'a>(extra: &[&'a str]) -> Vec<&'a str> {
    let mut args = vec![
        "os",
        "bucket",
        "delete",
        "-ns",
        "store",
        "-bn",
        "demo",
        "--empty",
        "--force",
        "--parallel-operations-count",
        "1",
    ];
    args.extend(extra);
    args
}

fn report(output: &Output) -> Value {
    let stdout = String::from_utf8(output.stdout.clone()).unwrap();
    let start = stdout.find('{').expect("JSON report");
    serde_json::from_str(&stdout[start..]).unwrap()
}

#[test]
fn partial_failures_in_every_component_skip_bucket_deletion() {
    let denied = |code: &str, message: &str| json!({"code": code, "message": message});
    let output = run(
        &empty_args(&[]),
        "",
        vec![
            Step::bucket("Disabled"),
            Step::get(REP, json!([{"id": "rep1", "name": "policy-a"}])),
            Step::json(
                "DELETE",
                "/n/store/b/demo/replicationPolicies/rep1",
                403,
                denied("E1", "rep denied"),
            ),
            Step::get(PAR, json!([{"id": "par1", "name": "par-a"}])),
            Step::json(
                "DELETE",
                "/n/store/b/demo/p/par1",
                403,
                denied("E2", "par denied"),
            ),
            Step::get(OBJECTS, json!({"objects": [{"name": "a.txt"}]})),
            Step::json(
                "DELETE",
                "/n/store/b/demo/o/a.txt",
                403,
                denied("E3", "obj denied"),
            ),
            Step::get(UPLOADS, json!([{"object": "up-a", "uploadId": "upl1"}])),
            Step::json(
                "DELETE",
                "/n/store/b/demo/u/up-a?uploadId=upl1",
                403,
                denied("E4", "upl denied"),
            ),
        ],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stderr.starts_with(
        b"Deleted replication-policy policy-a\nDeleted preauth-request par-a\nDeleted object a.txt\nDeleted multipart-upload up-a\n"
    ));
    let report = report(&output);
    for (component, label, code) in [
        ("replication-policy", "policy-a", "E1"),
        ("preauth-request", "par-a", "E2"),
        ("object", "a.txt", "E3"),
        ("multipart-upload", "up-a", "E4"),
    ] {
        assert_eq!(report[component]["deleted-objects"], json!([]));
        let failure = report[component]["delete-failures"][label]
            .as_str()
            .unwrap();
        assert!(failure.contains(code), "{failure}");
        assert!(failure.contains("ServiceError:"), "{failure}");
    }
}

#[test]
fn a_failed_object_is_retried_while_a_further_page_exists() {
    let output = run(
        &empty_args(&[]),
        "",
        vec![
            Step::bucket("Disabled"),
            Step::get(REP, json!([])),
            Step::get(PAR, json!([])),
            Step::get(
                OBJECTS,
                json!({"objects": [{"name": "bad.txt"}], "nextStartWith": "z.txt"}),
            ),
            Step::json(
                "DELETE",
                "/n/store/b/demo/o/bad.txt",
                403,
                json!({"code": "Denied", "message": "denied by fixture"}),
            ),
            Step::get(
                OBJECTS,
                json!({"objects": [{"name": "bad.txt"}, {"name": "z.txt"}]}),
            ),
            Step::delete("/n/store/b/demo/o/bad.txt"),
            Step::delete("/n/store/b/demo/o/z.txt"),
            Step::get(UPLOADS, json!([])),
        ],
    );
    // The first failure is still reported, so the bucket stays.
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stderr.clone()).unwrap(),
        "Deleted object bad.txt\nDeleted object z.txt\n"
    );
    let report = report(&output);
    assert_eq!(
        report["object"]["deleted-objects"],
        json!(["bad.txt", "z.txt"])
    );
    assert!(report["object"]["delete-failures"]["bad.txt"]
        .as_str()
        .unwrap()
        .contains("denied by fixture"));
}

#[test]
fn malformed_listing_items_fail_locally_or_abort_like_the_reference() {
    // Missing labels record a null failure without a delete request;
    // missing identifiers fail with the SDK parameter error.
    for (steps, component) in [
        (
            vec![
                Step::bucket("Disabled"),
                Step::get(REP, json!([{"id": "rep1"}])),
                Step::get(PAR, json!([])),
                Step::get(OBJECTS, json!({"objects": []})),
                Step::get(UPLOADS, json!([])),
            ],
            "replication-policy",
        ),
        (
            vec![
                Step::bucket("Disabled"),
                Step::get(REP, json!([{"name": "policy-a"}])),
                Step::get(PAR, json!([])),
                Step::get(OBJECTS, json!({"objects": []})),
                Step::get(UPLOADS, json!([])),
            ],
            "replication-policy",
        ),
        (
            vec![
                Step::bucket("Disabled"),
                Step::get(REP, json!([])),
                Step::get(PAR, json!([{}])),
                Step::get(OBJECTS, json!({"objects": []})),
                Step::get(UPLOADS, json!([])),
            ],
            "preauth-request",
        ),
        (
            vec![
                Step::bucket("Disabled"),
                Step::get(REP, json!([])),
                Step::get(PAR, json!([{"name": "par-a"}])),
                Step::get(OBJECTS, json!({"objects": []})),
                Step::get(UPLOADS, json!([])),
            ],
            "preauth-request",
        ),
        (
            vec![
                Step::bucket("Disabled"),
                Step::get(REP, json!([])),
                Step::get(PAR, json!([])),
                Step::get(OBJECTS, json!({"objects": [{}]})),
                Step::get(UPLOADS, json!([])),
            ],
            "object",
        ),
        (
            vec![
                Step::bucket("Disabled"),
                Step::get(REP, json!([])),
                Step::get(PAR, json!([])),
                Step::get(OBJECTS, json!({"objects": [{"name": ""}]})),
                Step::get(UPLOADS, json!([])),
            ],
            "object",
        ),
        (
            vec![
                Step::bucket("Disabled"),
                Step::get(REP, json!([])),
                Step::get(PAR, json!([])),
                Step::get(OBJECTS, json!({"objects": []})),
                Step::get(UPLOADS, json!([{"uploadId": "upl1"}])),
            ],
            "multipart-upload",
        ),
        (
            vec![
                Step::bucket("Disabled"),
                Step::get(REP, json!([])),
                Step::get(PAR, json!([])),
                Step::get(OBJECTS, json!({"objects": []})),
                Step::get(UPLOADS, json!([{"object": " "}])),
            ],
            "multipart-upload",
        ),
    ] {
        let output = run(&empty_args(&[]), "", steps);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let report = report(&output);
        assert_eq!(
            report[component]["delete-failures"]
                .as_object()
                .unwrap()
                .len(),
            1,
            "{report}"
        );
    }

    // An upload without an upload ID is aborted without the query.
    let output = run(
        &empty_args(&[]),
        "",
        vec![
            Step::bucket("Disabled"),
            Step::get(REP, json!([])),
            Step::get(PAR, json!([])),
            Step::get(OBJECTS, json!({"objects": []})),
            Step::get(UPLOADS, json!([{"object": "up-a"}])),
            Step::delete("/n/store/b/demo/u/up-a"),
            Step::delete(BUCKET),
        ],
    );
    assert!(output.status.success(), "{output:?}");

    // A version without an ID aborts after earlier deletions.
    let output = run(
        &empty_args(&[]),
        "",
        vec![
            Step::bucket("Enabled"),
            Step::get(REP, json!([])),
            Step::get(PAR, json!([])),
            Step::get(
                VERSIONS,
                json!({"items": [{"name": "a.txt", "versionId": "v1"}, {"name": "b.txt"}]}),
            ),
            Step::delete("/n/store/b/demo/o/a.txt?versionId=v1"),
        ],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8(output.stderr.clone())
        .unwrap()
        .contains("can only concatenate"));

    // Missing object envelopes abort with the reference TypeError.
    for (versioning, path) in [("Disabled", OBJECTS), ("Enabled", VERSIONS)] {
        let output = run(
            &empty_args(&[]),
            "",
            vec![
                Step::bucket(versioning),
                Step::get(REP, json!([])),
                Step::get(PAR, json!([])),
                Step::get(path, json!({})),
            ],
        );
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(String::from_utf8(output.stderr.clone())
            .unwrap()
            .contains("not iterable"));
    }

    // A dry run lists a missing object name as null.
    let output = run(
        &[
            "os",
            "bucket",
            "delete",
            "-ns",
            "store",
            "-bn",
            "demo",
            "--empty",
            "--dry-run",
        ],
        "",
        vec![
            Step::bucket("Disabled"),
            Step::get(REP, json!([{}])),
            Step::get(PAR, json!([])),
            Step::get(OBJECTS, json!({"objects": [{}]})),
            Step::get(UPLOADS, json!([])),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let report = report(&output);
    assert_eq!(report["object"]["deleted-objects"], json!([null]));
    assert_eq!(
        report["replication-policy"]["deleted-objects"],
        json!([null])
    );
}

#[test]
fn repeated_cursors_and_exhausted_limits_relist_from_the_start() {
    // A repeated dry-run cursor stops instead of looping forever.
    let output = run(
        &[
            "os",
            "bucket",
            "delete",
            "-ns",
            "store",
            "-bn",
            "demo",
            "--empty",
            "--dry-run",
        ],
        "",
        vec![
            Step::bucket("Disabled"),
            Step::get(REP, json!([])).header("opc-next-page", "same"),
            Step::get(
                "/n/store/b/demo/replicationPolicies?page=same&limit=1000",
                json!([]),
            )
            .header("opc-next-page", "same"),
        ],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8(output.stderr.clone())
        .unwrap()
        .contains("repeated listing cursor"));

    let output = run(
        &[
            "os",
            "bucket",
            "delete",
            "-ns",
            "store",
            "-bn",
            "demo",
            "--empty",
            "--dry-run",
        ],
        "",
        vec![
            Step::bucket("Disabled"),
            Step::get(REP, json!([])),
            Step::get(PAR, json!([])),
            Step::get(
                OBJECTS,
                json!({"objects": [{"name": "a.txt"}], "nextStartWith": "b.txt"}),
            ),
            Step::get(
                "/n/store/b/demo/o?start=b.txt&limit=1000&fields=name",
                json!({"objects": [], "nextStartWith": "b.txt"}),
            ),
        ],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8(output.stderr.clone())
        .unwrap()
        .contains("repeated listing cursor"));

    // A full page exhausts the limit, so the batch is deleted and
    // listing restarts even though a token remains.
    let full: Vec<Value> = (0..1000).map(|_| json!({})).collect();
    let output = run(
        &empty_args(&[]),
        "",
        vec![
            Step::bucket("Disabled"),
            Step::get(REP, Value::Array(full)).header("opc-next-page", "more"),
            Step::get(REP, json!([])),
            Step::get(PAR, json!([])),
            Step::get(OBJECTS, json!({"objects": []})),
            Step::get(UPLOADS, json!([])),
        ],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let report = report(&output);
    assert!(report["replication-policy"]["delete-failures"]["null"]
        .as_str()
        .unwrap()
        .contains("NoneType"));
}

#[test]
fn progress_labels_follow_terminal_width() {
    let long = "a".repeat(60);
    for (columns, expected) in [
        ("200", format!("Deleted object {long}\n")),
        ("abc", "Deleted object item\n".into()),
        ("0", "Deleted object item\n".into()),
    ] {
        let output = run_env(
            &empty_args(&[]),
            "",
            vec![
                Step::bucket("Disabled"),
                Step::get(REP, json!([])),
                Step::get(PAR, json!([])),
                Step::get(OBJECTS, json!({"objects": [{"name": long}]})),
                Step::delete(&format!("/n/store/b/demo/o/{long}")),
                Step::get(UPLOADS, json!([])),
                Step::delete(BUCKET),
            ],
            &[("COLUMNS", columns)],
        );
        assert!(output.status.success(), "{output:?}");
        assert_eq!(String::from_utf8(output.stderr.clone()).unwrap(), expected);
    }
}

#[test]
fn namespace_resolution_and_prompt_order() {
    // Without a namespace, lookup runs before the prompt.
    let output = run(
        &["os", "bucket", "delete", "-bn", "demo", "--empty"],
        "y\n",
        vec![
            Step::get("/n", json!("store")),
            Step::bucket("Disabled"),
            Step::get(REP, json!([])),
            Step::get(PAR, json!([])),
            Step::get(OBJECTS, json!({"objects": []})),
            Step::get(UPLOADS, json!([])),
            Step::delete(BUCKET),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8(output.stdout.clone())
        .unwrap()
        .starts_with("This command will delete the bucket"));

    // A non-string namespace reply stops before the prompt.
    let output = run(
        &[
            "os", "bucket", "delete", "-bn", "demo", "--empty", "--force",
        ],
        "",
        vec![Step::get("/n", json!({}))],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8(output.stderr.clone())
        .unwrap()
        .contains("namespace-name"));

    // Namespace replies the validation rejects stop the command.
    for reply in [json!("a b"), json!(""), json!(null)] {
        let output = run(
            &[
                "os", "bucket", "delete", "-bn", "demo", "--empty", "--force",
            ],
            "",
            vec![Step::get("/n", reply)],
        );
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(String::from_utf8(output.stderr.clone())
            .unwrap()
            .contains("Unable to retrieve namespace"));
    }

    // An unquoted namespace reply is taken as the namespace text.
    let output = run(
        &[
            "os", "bucket", "delete", "-bn", "demo", "--empty", "--force",
        ],
        "",
        vec![
            Step {
                method: "GET",
                path: "/n".into(),
                status: 200,
                body: b"store".to_vec(),
                headers: Vec::new(),
            },
            Step::bucket("Disabled"),
            Step::get(REP, json!([])),
            Step::get(PAR, json!([])),
            Step::get(OBJECTS, json!({"objects": []})),
            Step::get(UPLOADS, json!([])),
            Step::delete(BUCKET),
        ],
    );
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn from_json_and_query_errors() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("input.json");
    std::fs::write(&input, r#"{"empty": true, "force": true}"#).unwrap();
    let from_json = format!("file://{}", input.display());
    let output = run(
        &[
            "os",
            "bucket",
            "delete",
            "-ns",
            "store",
            "-bn",
            "demo",
            "--from-json",
            &from_json,
        ],
        "",
        vec![
            Step::bucket("Disabled"),
            Step::get(REP, json!([])),
            Step::get(PAR, json!([])),
            Step::get(OBJECTS, json!({"objects": []})),
            Step::get(UPLOADS, json!([])),
            Step::delete(BUCKET),
        ],
    );
    assert!(output.status.success(), "{output:?}");

    // A bad query fails at render time, before bucket deletion.
    let output = run(
        &empty_args(&["--query", "object["]),
        "",
        vec![
            Step::bucket("Disabled"),
            Step::get(REP, json!([])),
            Step::get(PAR, json!([])),
            Step::get(OBJECTS, json!({"objects": []})),
            Step::get(UPLOADS, json!([])),
        ],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
}

#[test]
fn table_failures_empty_bodies_and_repeated_actual_cursors() {
    // Table output lists failures before deletions, keyed by type.
    let output = run(
        &empty_args(&["--output", "table"]),
        "",
        vec![
            Step::bucket("Disabled"),
            Step::get(REP, json!([])),
            Step::get(PAR, json!([])),
            Step::get(
                OBJECTS,
                json!({"objects": [{"name": "bad.txt"}, {"name": "good.txt"}]}),
            ),
            Step::json(
                "DELETE",
                "/n/store/b/demo/o/bad.txt",
                403,
                json!({"code": "Denied", "message": "denied by fixture"}),
            ),
            Step::delete("/n/store/b/demo/o/good.txt"),
            Step::get(UPLOADS, json!([])),
        ],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stdout = String::from_utf8(output.stdout.clone()).unwrap();
    assert!(
        stdout.contains("Failed") && stdout.contains("bad.txt"),
        "{stdout}"
    );
    assert!(
        stdout.contains("Deleted") && stdout.contains("good.txt"),
        "{stdout}"
    );

    // An empty listing body reads as an empty collection.
    let output = run(
        &empty_args(&[]),
        "",
        vec![
            Step::bucket("Disabled"),
            Step {
                method: "GET",
                path: REP.into(),
                status: 200,
                body: Vec::new(),
                headers: Vec::new(),
            },
            Step::get(PAR, json!([])),
            Step::get(OBJECTS, json!({"objects": []})),
            Step::get(UPLOADS, json!([])),
            Step::delete(BUCKET),
        ],
    );
    assert!(output.status.success(), "{output:?}");

    // A repeated token in an actual (non-dry) listing stops.
    let output = run(
        &empty_args(&[]),
        "",
        vec![
            Step::bucket("Disabled"),
            Step::get(REP, json!([])).header("opc-next-page", "same"),
            Step::get(
                "/n/store/b/demo/replicationPolicies?page=same&limit=1000",
                json!([]),
            )
            .header("opc-next-page", "same"),
        ],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8(output.stderr.clone())
        .unwrap()
        .contains("repeated listing cursor"));

    // A blank version name fails locally.
    let output = run(
        &empty_args(&[]),
        "",
        vec![
            Step::bucket("Enabled"),
            Step::get(REP, json!([])),
            Step::get(PAR, json!([])),
            Step::get(
                VERSIONS,
                json!({"items": [{"name": "", "versionId": "v1"}]}),
            ),
            Step::get(UPLOADS, json!([])),
        ],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let report = report(&output);
    assert!(report["object"]["delete-failures"][",v1"]
        .as_str()
        .unwrap()
        .contains("objectName"));
}

#[test]
fn listing_failures_in_dry_runs_and_bad_bodies() {
    let dry = [
        "os",
        "bucket",
        "delete",
        "-ns",
        "store",
        "-bn",
        "demo",
        "--empty",
        "--dry-run",
    ];
    let denied = json!({"code": "Denied", "message": "denied by fixture"});
    // Dry-run listing failure in a collection, in objects, and in
    // the final uploads collection.
    for steps in [
        vec![
            Step::bucket("Disabled"),
            Step::json("GET", REP, 403, denied.clone()),
        ],
        vec![
            Step::bucket("Disabled"),
            Step::get(REP, json!([])),
            Step::get(PAR, json!([])),
            Step::json("GET", OBJECTS, 403, denied.clone()),
        ],
        vec![
            Step::bucket("Disabled"),
            Step::get(REP, json!([])),
            Step::get(PAR, json!([])),
            Step::get(OBJECTS, json!({"objects": []})),
            Step::json("GET", UPLOADS, 403, denied.clone()),
        ],
        // Missing dry-run object envelope and a version without ID.
        vec![
            Step::bucket("Disabled"),
            Step::get(REP, json!([])),
            Step::get(PAR, json!([])),
            Step::get(OBJECTS, json!({})),
        ],
        vec![
            Step::bucket("Enabled"),
            Step::get(REP, json!([])),
            Step::get(PAR, json!([])),
            Step::get(VERSIONS, json!({"items": [{"name": "a.txt"}]})),
        ],
    ] {
        let output = run(&dry, "", steps);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
    }

    // Invalid JSON and non-UTF-8 listing bodies fail the command.
    for body in [b"{".to_vec(), vec![0xff, 0xfe]] {
        let output = run(
            &empty_args(&[]),
            "",
            vec![
                Step::bucket("Disabled"),
                Step {
                    method: "GET",
                    path: REP.into(),
                    status: 200,
                    body,
                    headers: Vec::new(),
                },
            ],
        );
        assert_eq!(output.status.code(), Some(1), "{output:?}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn delete_pools_report_worker_spawn_failures() {
    fn without_worker_slots() -> Command {
        let mut command = Command::new("/bin/bash");
        command.args([
            "-ec",
            "ulimit -u 1; exec \"$@\"",
            "_",
            env!("CARGO_BIN_EXE_roci"),
        ]);
        command
    }
    let args = [
        "os",
        "bucket",
        "delete",
        "-ns",
        "store",
        "-bn",
        "demo",
        "--empty",
        "--force",
        "--parallel-operations-count",
        "2",
    ];
    // Collection delete pool.
    let output = run_command(
        without_worker_slots(),
        &args,
        "",
        vec![
            Step::bucket("Disabled"),
            Step::get(
                REP,
                json!([{"id": "rep1", "name": "a"}, {"id": "rep2", "name": "b"}]),
            ),
        ],
        &[],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8(output.stderr.clone())
        .unwrap()
        .contains("Resource temporarily unavailable"));

    // Object delete pool.
    let output = run_command(
        without_worker_slots(),
        &args,
        "",
        vec![
            Step::bucket("Disabled"),
            Step::get(REP, json!([])),
            Step::get(PAR, json!([])),
            Step::get(
                OBJECTS,
                json!({"objects": [{"name": "a.txt"}, {"name": "b.txt"}]}),
            ),
        ],
        &[],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8(output.stderr.clone())
        .unwrap()
        .contains("Resource temporarily unavailable"));
}
