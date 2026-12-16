//! `os bucket delete --empty`: remove replication policies,
//! pre-authenticated requests, objects (or object versions) and
//! uncommitted multipart uploads, in that order, then delete the
//! bucket itself. Ordinary bucket deletion keeps its established
//! generated path; this module only runs for `--empty`.

use super::{
    flag, get, object_target, parallel_map, path_segment, render, with_query, Body, Headers,
    TransferClient,
};
use roci_cli_engine::output::Format;
use roci_cli_engine::parameters::Values;
use roci_cli_engine::Result;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::io::Read as _;

/// Confirmation shown before emptying a bucket without `--force`.
pub const PROMPT: &str = "This command will delete the bucket as well as all replication policies, pre-authenticated requests, objects and uncommitted multipart uploads associated with it. Are you sure you wish to continue?";

const PAGE_SIZE: i64 = 1000;
const NONE_LEN: &str = "object of type 'NoneType' has no len()";
const NOT_ITERABLE: &str = "TypeError: 'NoneType' object is not iterable";
const REPEATED_CURSOR: &str = "Object Storage returned a repeated listing cursor";

enum Action {
    Delete {
        target: String,
        operation: &'static str,
    },
    Fail(String),
}

struct Job {
    label: Option<String>,
    action: Action,
}

impl Job {
    fn delete(label: String, target: String, operation: &'static str) -> Self {
        Self {
            label: Some(label),
            action: Action::Delete { target, operation },
        }
    }

    fn fail(label: Option<String>, error: String) -> Self {
        Self {
            label,
            action: Action::Fail(error),
        }
    }
}

#[derive(Default)]
struct Component {
    deleted: Vec<Value>,
    failures: BTreeMap<String, String>,
    last_progress: Option<String>,
}

impl Component {
    fn delete_jobs(
        &mut self,
        client: &TransferClient<'_>,
        type_name: &str,
        jobs: &[Job],
        workers: usize,
    ) -> Result<()> {
        let outcomes = parallel_map(jobs, workers, |job| match &job.action {
            Action::Delete { target, operation } => client
                .send(
                    "DELETE",
                    operation,
                    target,
                    &Headers::new(),
                    None,
                    Body::Empty,
                    None,
                )
                .map(drop)
                .map_err(|error| error.to_string()),
            Action::Fail(error) => Err(error.clone()),
        })?;
        for (job, outcome) in jobs.iter().zip(outcomes) {
            if let Some(label) = &job.label {
                let text = progress_label(type_name, label, columns());
                if self.last_progress.as_deref() != Some(&text) {
                    eprintln!("{text}");
                    self.last_progress = Some(text);
                }
                println!();
            }
            match outcome {
                Ok(()) => self
                    .deleted
                    .push(job.label.clone().map(Value::String).unwrap_or(Value::Null)),
                Err(error) => {
                    self.failures
                        .insert(job.label.clone().unwrap_or_else(|| "null".into()), error);
                }
            }
        }
        Ok(())
    }

    fn document(&self) -> Value {
        json!({
            "delete-failures": self.failures,
            "deleted-objects": self.deleted,
        })
    }

    fn rows(&self, type_name: &str, dry: bool, rows: &mut Vec<Value>) {
        for (label, error) in &self.failures {
            let mut row = Map::new();
            row.insert("action".into(), "Failed".into());
            row.insert(type_name.into(), label.clone().into());
            row.insert("error-message".into(), error.clone().into());
            rows.push(Value::Object(row));
        }
        let action = if dry { "Dry Run" } else { "Deleted" };
        for label in &self.deleted {
            rows.push(json!({"action": action, "name": label, "type": type_name}));
        }
    }
}

/// Terminal width for progress labels, as the reference reads it.
fn columns() -> usize {
    std::env::var("COLUMNS")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|width| *width > 0)
        .unwrap_or(80)
}

/// `Deleted <type> <name>`, shortening long names the way the
/// reference progress bar does: keep the final path component when
/// it fits in half the terminal, otherwise show `item`.
fn progress_label(type_name: &str, label: &str, columns: usize) -> String {
    let prefix = format!("Deleted {type_name}");
    let remaining = (columns / 2).saturating_sub(prefix.len() + 1);
    let shown = if label.len() > remaining {
        let base = &label[label.rfind('/').map_or(0, |index| index + 1)..];
        if base.len() > remaining || base.is_empty() {
            "item"
        } else {
            base
        }
    } else {
        label
    };
    format!("{prefix} {shown}")
}

/// A string field of a listing item. The SDK stringifies numbers and
/// booleans; anything else reads as absent.
fn field(item: &Value, name: &str) -> Option<String> {
    match item.get(name) {
        Some(Value::String(text)) => Some(text.clone()),
        Some(Value::Bool(value)) => Some(if *value { "True" } else { "False" }.into()),
        Some(Value::Number(number)) => Some(number.to_string()),
        _ => None,
    }
}

fn blank(value: &Option<String>) -> bool {
    value.as_deref().is_none_or(|text| text.trim().is_empty())
}

fn value_error(wire: &str) -> String {
    format!("ValueError: Parameter {wire} cannot be None, whitespace or empty string")
}

/// One signed listing request: the decoded reply and the raw
/// `opc-next-page` header, which may be present but empty.
fn fetch(
    client: &TransferClient<'_>,
    target: &str,
    operation: &str,
) -> Result<(Value, Option<String>)> {
    let response = client.send(
        "GET",
        operation,
        target,
        &Headers::new(),
        None,
        Body::Empty,
        None,
    )?;
    let next = response.header("opc-next-page").map(str::to_owned);
    let mut text = String::new();
    response.into_reader().read_to_string(&mut text)?;
    let reply = if text.trim().is_empty() {
        Value::Null
    } else {
        serde_json::from_str(&text)?
    };
    Ok((reply, next))
}

/// A usable pagination token: present and non-empty.
fn token(next: &Option<String>) -> Option<&str> {
    next.as_deref().filter(|token| !token.is_empty())
}

/// The three bucket components listed as a bare JSON array.
#[derive(Clone, Copy)]
enum Collection {
    ReplicationPolicies,
    PreauthenticatedRequests,
    MultipartUploads,
}

impl Collection {
    fn type_name(self) -> &'static str {
        match self {
            Self::ReplicationPolicies => "replication-policy",
            Self::PreauthenticatedRequests => "preauth-request",
            Self::MultipartUploads => "multipart-upload",
        }
    }

    fn list_operation(self) -> &'static str {
        match self {
            Self::ReplicationPolicies => "list_replication_policies",
            Self::PreauthenticatedRequests => "list_preauthenticated_requests",
            Self::MultipartUploads => "list_multipart_uploads",
        }
    }

    fn label_field(self) -> &'static str {
        match self {
            Self::MultipartUploads => "object",
            _ => "name",
        }
    }

    fn list_target(self, bucket: &str, limit: i64, page: Option<&str>) -> String {
        let limit = limit.to_string();
        match self {
            // The SDK orders this operation's query page before limit.
            Self::ReplicationPolicies => {
                let mut query = Vec::new();
                if let Some(page) = page {
                    query.push(("page", page));
                }
                query.push(("limit", limit.as_str()));
                with_query(format!("{bucket}/replicationPolicies"), &query)
            }
            Self::PreauthenticatedRequests => {
                let mut query = vec![("limit", limit.as_str())];
                if let Some(page) = page {
                    query.push(("page", page));
                }
                with_query(format!("{bucket}/p"), &query)
            }
            Self::MultipartUploads => {
                let mut query = vec![("limit", limit.as_str())];
                if let Some(page) = page {
                    query.push(("page", page));
                }
                with_query(format!("{bucket}/u"), &query)
            }
        }
    }

    fn job(self, bucket: &str, item: &Value) -> Job {
        let label = field(item, self.label_field());
        let Some(name) = label.clone() else {
            return Job::fail(None, NONE_LEN.into());
        };
        match self {
            Self::ReplicationPolicies => {
                let id = field(item, "id");
                if blank(&id) {
                    Job::fail(label, value_error("replicationId"))
                } else {
                    Job::delete(
                        name,
                        format!(
                            "{bucket}/replicationPolicies/{}",
                            path_segment(&id.expect("checked non-blank"))
                        ),
                        "delete_replication_policy",
                    )
                }
            }
            Self::PreauthenticatedRequests => {
                let id = field(item, "id");
                if blank(&id) {
                    Job::fail(label, value_error("parId"))
                } else {
                    Job::delete(
                        name,
                        format!(
                            "{bucket}/p/{}",
                            path_segment(&id.expect("checked non-blank"))
                        ),
                        "delete_preauthenticated_request",
                    )
                }
            }
            Self::MultipartUploads => {
                if name.trim().is_empty() {
                    Job::fail(label, value_error("objectName"))
                } else {
                    let mut target = object_target(bucket, "u", &name);
                    if let Some(upload_id) = field(item, "uploadId") {
                        target = with_query(target, &[("uploadId", &upload_id)]);
                    }
                    Job::delete(name, target, "abort_multipart_upload")
                }
            }
        }
    }
}

fn collection_items(reply: &Value) -> Vec<Value> {
    reply.as_array().cloned().unwrap_or_default()
}

fn dry_collection(
    client: &TransferClient<'_>,
    bucket: &str,
    collection: Collection,
) -> Result<Component> {
    let mut component = Component::default();
    let mut page: Option<String> = None;
    let mut seen = HashSet::new();
    loop {
        let target = collection.list_target(bucket, PAGE_SIZE, page.as_deref());
        let (reply, next) = fetch(client, &target, collection.list_operation())?;
        for item in collection_items(&reply) {
            component.deleted.push(
                field(&item, collection.label_field())
                    .map(Value::String)
                    .unwrap_or(Value::Null),
            );
        }
        match token(&next) {
            Some(next) if seen.insert(next.to_owned()) => page = Some(next.to_owned()),
            Some(_) => return Err(REPEATED_CURSOR.into()),
            None => return Ok(component),
        }
    }
}

fn delete_collection(
    client: &TransferClient<'_>,
    bucket: &str,
    collection: Collection,
    workers: usize,
) -> Result<Component> {
    let mut component = Component::default();
    loop {
        // List up to a page-size of items, following tokens while the
        // remaining limit allows, then delete that batch. A final
        // token means more remain, so list again from the start:
        // deletions have shifted the remaining items forward.
        let mut limit = PAGE_SIZE;
        let mut page: Option<String> = None;
        let mut seen = HashSet::new();
        let mut jobs = Vec::new();
        let mut last_next;
        loop {
            let target = collection.list_target(bucket, limit, page.as_deref());
            let (reply, next) = fetch(client, &target, collection.list_operation())?;
            let items = collection_items(&reply);
            limit -= items.len() as i64;
            jobs.extend(items.iter().map(|item| collection.job(bucket, item)));
            last_next = next.clone();
            match token(&next) {
                Some(next) if limit > 0 => {
                    if !seen.insert(next.to_owned()) {
                        return Err(REPEATED_CURSOR.into());
                    }
                    page = Some(next.to_owned());
                }
                _ => break,
            }
        }
        component.delete_jobs(client, collection.type_name(), &jobs, workers)?;
        if last_next.is_none() {
            return Ok(component);
        }
    }
}

/// The `name,versionId` label of an object version. A missing name
/// or version aborts the whole command in the reference.
fn version_label(item: &Value) -> Result<String> {
    match (field(item, "name"), field(item, "versionId")) {
        (Some(name), Some(version)) => Ok(format!("{name},{version}")),
        (Some(_), None) => {
            Err("TypeError: can only concatenate str (not \"NoneType\") to str".into())
        }
        (None, _) => {
            Err("TypeError: unsupported operand type(s) for +: 'NoneType' and 'str'".into())
        }
    }
}

fn object_job(bucket: &str, item: &Value) -> Job {
    let label = field(item, "name");
    let Some(name) = label.clone() else {
        return Job::fail(None, NONE_LEN.into());
    };
    if name.trim().is_empty() {
        Job::fail(label, value_error("objectName"))
    } else {
        Job::delete(
            name.clone(),
            object_target(bucket, "o", &name),
            "delete_object",
        )
    }
}

fn version_job(bucket: &str, item: &Value) -> Result<Job> {
    let label = version_label(item)?;
    let name = field(item, "name").expect("version label checked the name");
    if name.trim().is_empty() {
        return Ok(Job::fail(Some(label), value_error("objectName")));
    }
    let version = field(item, "versionId").expect("version label checked the version");
    let target = with_query(
        object_target(bucket, "o", &name),
        &[("versionId", &version)],
    );
    Ok(Job::delete(label, target, "delete_object"))
}

/// Objects or object versions, listed through the `objects`/`items`
/// envelope the reference iterates directly.
fn object_items(reply: &Value, versioned: bool) -> Result<Vec<Value>> {
    let key = if versioned { "items" } else { "objects" };
    reply
        .get(key)
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(|| NOT_ITERABLE.into())
}

fn objects_target(
    bucket: &str,
    versioned: bool,
    start: Option<&str>,
    page: Option<&str>,
) -> String {
    let limit = PAGE_SIZE.to_string();
    if versioned {
        let mut query = vec![("limit", limit.as_str()), ("fields", "name")];
        if let Some(page) = page {
            query.push(("page", page));
        }
        with_query(format!("{bucket}/objectversions"), &query)
    } else {
        let mut query = Vec::new();
        if let Some(start) = start {
            query.push(("start", start));
        }
        query.push(("limit", limit.as_str()));
        query.push(("fields", "name"));
        with_query(format!("{bucket}/o"), &query)
    }
}

fn dry_objects(client: &TransferClient<'_>, bucket: &str, versioned: bool) -> Result<Component> {
    let operation = if versioned {
        "list_object_versions"
    } else {
        "list_objects"
    };
    let mut component = Component::default();
    let mut cursor: Option<String> = None;
    let mut seen = HashSet::new();
    loop {
        let target = if versioned {
            objects_target(bucket, true, None, cursor.as_deref())
        } else {
            objects_target(bucket, false, cursor.as_deref(), None)
        };
        let (reply, next) = fetch(client, &target, operation)?;
        for item in object_items(&reply, versioned)? {
            if versioned {
                component.deleted.push(version_label(&item)?.into());
            } else {
                component.deleted.push(
                    field(&item, "name")
                        .map(Value::String)
                        .unwrap_or(Value::Null),
                );
            }
        }
        let next = if versioned {
            token(&next).map(str::to_owned)
        } else {
            field(&reply, "nextStartWith").filter(|start| !start.is_empty())
        };
        match next {
            Some(next) if seen.insert(next.clone()) => cursor = Some(next),
            Some(_) => return Err(REPEATED_CURSOR.into()),
            None => return Ok(component),
        }
    }
}

fn delete_objects(
    client: &TransferClient<'_>,
    bucket: &str,
    versioned: bool,
    workers: usize,
) -> Result<Component> {
    let operation = if versioned {
        "list_object_versions"
    } else {
        "list_objects"
    };
    let mut component = Component::default();
    loop {
        // Always list the first page: deletions shift the next items
        // into it, and a failed deletion is retried on the next pass
        // while a further page exists.
        let target = objects_target(bucket, versioned, None, None);
        let (reply, next) = fetch(client, &target, operation)?;
        let items = object_items(&reply, versioned)?;
        if items.is_empty() {
            return Ok(component);
        }
        let mut jobs = Vec::new();
        for item in &items {
            if versioned {
                match version_job(bucket, item) {
                    Ok(job) => jobs.push(job),
                    Err(error) => {
                        // Earlier deletions still run; the label
                        // error is the one reported.
                        let _ = component.delete_jobs(client, "object", &jobs, workers);
                        return Err(error);
                    }
                }
            } else {
                jobs.push(object_job(bucket, item));
            }
        }
        component.delete_jobs(client, "object", &jobs, workers)?;
        let more = if versioned {
            next.is_some()
        } else {
            field(&reply, "nextStartWith").is_some()
        };
        if !more {
            return Ok(component);
        }
    }
}

/// Parallel delete workers, validated where the reference builds its
/// first delete pool: after the bucket read, before any listing.
fn workers(values: &Values) -> Result<usize> {
    let count = get(values, "parallel_operations_count")
        .map(str::parse::<i64>)
        .transpose()
        .map_err(|_| "ValueError: max_workers must be greater than 0")?
        .unwrap_or(10);
    match count {
        0 => Err("ValueError: Number of processes must be at least 1".into()),
        ..0 => Err("ValueError: semaphore initial value must be >= 0".into()),
        _ => Ok((count as usize).min(1000)),
    }
}

/// Empty the bucket and, unless this is a dry run or a component
/// deletion failed, delete the bucket itself. The caller has already
/// prompted when the namespace was supplied; without one, namespace
/// resolution ran first and the prompt happens here.
pub fn empty(
    client: &mut TransferClient<'_>,
    bucket: &str,
    values: &Values,
    format: &Format,
    namespace_supplied: bool,
) -> Result<()> {
    client.retry_mutations = true;
    let dry = flag(values, "dry_run");
    if !dry
        && !flag(values, "force")
        && !namespace_supplied
        && !roci_cli_engine::input::confirm(PROMPT)
    {
        return Err("Abort: ".into());
    }
    if values["bucket_name"][0].trim().is_empty() {
        return Err(value_error("bucketName").into());
    }
    let (reply, _) = fetch(client, bucket, "get_bucket")?;
    let versioned = match reply.get("versioning") {
        None | Some(Value::Null) => {
            return Err("AttributeError: 'NoneType' object has no attribute 'lower'".into())
        }
        Some(versioning) => versioning.as_str() != Some("Disabled"),
    };
    let workers = if dry { 1 } else { workers(values)? };
    let mut components: Vec<(&str, Component)> = Vec::new();
    for collection in [
        Collection::ReplicationPolicies,
        Collection::PreauthenticatedRequests,
    ] {
        let component = if dry {
            dry_collection(client, bucket, collection)?
        } else {
            delete_collection(client, bucket, collection, workers)?
        };
        components.push((collection.type_name(), component));
    }
    let objects = if dry {
        dry_objects(client, bucket, versioned)?
    } else {
        delete_objects(client, bucket, versioned, workers)?
    };
    components.push(("object", objects));
    let uploads = if dry {
        dry_collection(client, bucket, Collection::MultipartUploads)?
    } else {
        delete_collection(client, bucket, Collection::MultipartUploads, workers)?
    };
    components.push((Collection::MultipartUploads.type_name(), uploads));

    let document = if format.table {
        let mut rows = Vec::new();
        for (type_name, component) in &components {
            component.rows(type_name, dry, &mut rows);
        }
        Value::Array(rows)
    } else {
        let mut combined = Map::new();
        for (type_name, component) in &components {
            combined.insert((*type_name).into(), component.document());
        }
        Value::Object(combined)
    };
    render(document, format)?;
    if dry {
        return Ok(());
    }
    if components
        .iter()
        .any(|(_, component)| !component.failures.is_empty())
    {
        return Err(roci_cli_engine::output::SilentError.into());
    }
    let mut headers = Headers::new();
    if let Some(etag) = get(values, "if_match") {
        headers.insert("if-match".into(), etag.to_owned());
    }
    client
        .send(
            "DELETE",
            "delete_bucket",
            bucket,
            &headers,
            None,
            Body::Empty,
            None,
        )
        .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_labels_shorten_long_names() {
        assert_eq!(
            progress_label("object", "a.txt", 80),
            "Deleted object a.txt"
        );
        let long = "a".repeat(60);
        assert_eq!(progress_label("object", &long, 80), "Deleted object item");
        assert_eq!(
            progress_label("object", &format!("dir/{long}"), 80),
            "Deleted object item"
        );
        assert_eq!(
            progress_label("object", &format!("{long}/b.txt"), 80),
            "Deleted object b.txt"
        );
        assert_eq!(
            progress_label("object", &format!("{long}/"), 80),
            "Deleted object item"
        );
        assert_eq!(
            progress_label("replication-policy", &long, 200),
            format!("Deleted replication-policy {long}")
        );
    }

    #[test]
    fn listing_fields_stringify_scalars() {
        let item = json!({"name": "a", "count": 3, "on": true, "off": false, "nested": {}});
        assert_eq!(field(&item, "name").as_deref(), Some("a"));
        assert_eq!(field(&item, "count").as_deref(), Some("3"));
        assert_eq!(field(&item, "on").as_deref(), Some("True"));
        assert_eq!(field(&item, "off").as_deref(), Some("False"));
        assert_eq!(field(&item, "nested"), None);
        assert_eq!(field(&item, "missing"), None);
    }

    #[test]
    fn worker_counts_match_the_reference_validation() {
        let values =
            |count: &str| Values::from([("parallel_operations_count".into(), vec![count.into()])]);
        assert_eq!(workers(&Values::new()).unwrap(), 10);
        assert_eq!(workers(&values("1")).unwrap(), 1);
        assert_eq!(workers(&values("2000")).unwrap(), 1000);
        assert_eq!(
            workers(&values("0")).unwrap_err().to_string(),
            "ValueError: Number of processes must be at least 1"
        );
        assert_eq!(
            workers(&values("-2")).unwrap_err().to_string(),
            "ValueError: semaphore initial value must be >= 0"
        );
        assert!(workers(&values("x")).is_err());
    }

    #[test]
    fn version_labels_require_name_and_version() {
        assert_eq!(
            version_label(&json!({"name": "a", "versionId": "v"})).unwrap(),
            "a,v"
        );
        assert!(version_label(&json!({"name": "a"}))
            .unwrap_err()
            .to_string()
            .contains("can only concatenate"));
        assert!(version_label(&json!({"versionId": "v"}))
            .unwrap_err()
            .to_string()
            .contains("unsupported operand"));
    }
}
