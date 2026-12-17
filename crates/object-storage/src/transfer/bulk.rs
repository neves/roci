//! Bulk Object Storage operations: bulk upload, download, deletion,
//! version deletion and sync, running through the shared transfer
//! client and upload helpers.

use super::{
    flag, get, object_target, parallel_map, render, with_query, Body, Headers, TransferClient,
};
use glob::{MatchOptions, Pattern};
use roci_cli_engine::output::Format;
use roci_cli_engine::parameters::Values;
use roci_cli_engine::Result;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};

mod download;
mod upload;
pub(super) use download::download;
pub(super) use upload::upload;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListedObject {
    name: String,
    version_id: Option<String>,
    size: Option<u64>,
    time_modified: Option<String>,
    archival_state: Option<String>,
}

struct Listing<'a> {
    client: &'a TransferClient<'a>,
    bucket: &'a str,
    prefix: Option<&'a str>,
    delimiter: Option<&'a str>,
    versioned: bool,
    exact_name: Option<&'a str>,
    fields: &'a str,
}

impl Listing<'_> {
    fn page(&self, cursor: Option<&str>) -> Result<(Vec<ListedObject>, Option<String>)> {
        let mut query = Vec::new();
        if let Some(prefix) = self.prefix {
            query.push(("prefix", prefix));
        }
        if let Some(start) = if self.versioned {
            self.exact_name
        } else {
            cursor
        } {
            query.push(("start", start));
        }
        query.push(("limit", "1000"));
        if let Some(delimiter) = self.delimiter {
            query.push(("delimiter", delimiter));
        }
        query.push(("fields", self.fields));
        let (collection, operation) = if self.versioned {
            if let Some(cursor) = cursor {
                query.push(("page", cursor));
            }
            ("objectversions", "list_object_versions")
        } else {
            ("o", "list_objects")
        };
        let target = with_query(format!("{}/{collection}", self.bucket), &query);
        let response = self.client.send(
            "GET",
            operation,
            &target,
            &Headers::new(),
            None,
            Body::Empty,
            None,
        )?;
        let next_page = response.header("opc-next-page").map(str::to_owned);
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Page {
            #[serde(default)]
            objects: Vec<ListedObject>,
            #[serde(default)]
            items: Vec<ListedObject>,
            next_start_with: Option<String>,
        }
        let page: Page = serde_json::from_reader(response.into_reader())?;
        let (objects, next) = if self.versioned {
            (page.items, next_page)
        } else {
            (page.objects, page.next_start_with)
        };
        Ok((objects, next.filter(|token| !token.is_empty())))
    }
}

struct Filter {
    include: Vec<Pattern>,
    exclude: Vec<Pattern>,
}

impl Filter {
    fn new(values: &Values) -> Result<Self> {
        let compile = |name: &str| {
            values
                .get(name)
                .into_iter()
                .flatten()
                .map(|pattern| fnmatch_pattern(pattern))
                .collect()
        };
        if values.contains_key("include") && values.contains_key("exclude") {
            return Err(
                "UsageError: The --include and --exclude parameters cannot both be provided."
                    .into(),
            );
        }
        Ok(Self {
            include: compile("include"),
            exclude: compile("exclude"),
        })
    }

    fn filtered(&self) -> bool {
        !self.include.is_empty() || !self.exclude.is_empty()
    }

    fn allows(&self, name: &str, prefix: Option<&str>) -> bool {
        let alternate = prefix
            .filter(|prefix| prefix.contains('/'))
            .and_then(|prefix| {
                let separator = if prefix.ends_with('/') { "" } else { "/" };
                name.strip_prefix(prefix)?.strip_prefix(separator)
            });
        match alternate {
            Some(alternate) => self.allows_names(&[name, alternate]),
            None => self.allows_names(&[name]),
        }
    }

    fn allows_names(&self, names: &[&str]) -> bool {
        let options = MatchOptions {
            case_sensitive: !cfg!(windows),
            require_literal_separator: false,
            require_literal_leading_dot: false,
        };
        let matches =
            |pattern: &Pattern| names.iter().any(|name| pattern.matches_with(name, options));
        (self.include.is_empty() || self.include.iter().any(matches))
            && !self.exclude.iter().any(matches)
    }
}

fn fnmatch_pattern(pattern: &str) -> Pattern {
    let mut normalized = String::with_capacity(pattern.len());
    let mut chars = pattern.chars().peekable();
    while let Some(ch) = chars.next() {
        normalized.push(ch);
        match ch {
            // Python fnmatch treats consecutive stars as one wildcard, even
            // when they form a path component.
            '*' => while chars.next_if_eq(&'*').is_some() {},
            '[' => {
                normalized.extend(chars.next_if_eq(&'!'));
                normalized.extend(chars.next());
                for member in chars.by_ref() {
                    normalized.push(member);
                    if member == ']' {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    Pattern::new(&normalized)
        .unwrap_or_else(|_| Pattern::new(&Pattern::escape(pattern)).expect("escaped glob"))
}

fn operation_workers(values: &Values) -> Result<usize> {
    let workers = get(values, "parallel_operations_count")
        .map(str::parse::<usize>)
        .transpose()
        .map_err(|_| "ValueError: max_workers must be greater than 0")?
        .unwrap_or(10);
    if workers == 0 {
        return Err("ValueError: max_workers must be greater than 0".into());
    }
    Ok(workers.min(1000))
}

/// Cursor state for one paginated bulk listing.
///
/// The contract every bulk consumer relies on: `advance` returns
/// `Ok(true)` only for a continuation token never returned before,
/// `Ok(false)` for a terminal page (no token, or an empty one, which
/// `Listing::page` also filters out), and an error for a repeated
/// token — including a cycle longer than one step — so traversal
/// always terminates and a failed or cyclic listing is never
/// reported complete. Property-tested in
/// `crates/object-storage/tests/property_pagination.rs`.
#[derive(Default)]
pub struct ListingCursor {
    current: Option<String>,
    seen: HashSet<String>,
}

impl ListingCursor {
    pub fn new() -> Self {
        Self::default()
    }

    /// Token for the next page request, `None` for the first page.
    pub fn current(&self) -> Option<&str> {
        self.current.as_deref()
    }

    /// Record a page's continuation token. See the type contract.
    pub fn advance(&mut self, next: Option<String>) -> Result<bool> {
        let Some(next) = next.filter(|token| !token.is_empty()) else {
            return Ok(false);
        };
        if !self.seen.insert(next.clone()) {
            return Err("Object Storage returned a repeated listing cursor".into());
        }
        self.current = Some(next);
        Ok(true)
    }
}

#[derive(Default)]
struct Deletion {
    deleted: Vec<String>,
    failures: BTreeMap<String, String>,
}

impl Deletion {
    fn delete(
        &mut self,
        client: &TransferClient<'_>,
        bucket: &str,
        objects: &[(String, Option<String>)],
        workers: usize,
    ) -> Result<()> {
        let outcomes = parallel_map(objects, workers, |(object, version)| {
            let mut target = object_target(bucket, "o", object);
            if let Some(version) = version {
                target = with_query(target, &[("versionId", version)]);
            }
            client
                .send(
                    "DELETE",
                    "delete_object",
                    &target,
                    &Headers::new(),
                    None,
                    Body::Empty,
                    None,
                )
                .map(drop)
                .map_err(|error| error.to_string())
        })?;
        for ((name, version), outcome) in objects.iter().zip(outcomes) {
            let label = object_label(name, version.as_deref());
            eprintln!("Deleted object {label}");
            println!();
            match outcome {
                Ok(()) => self.deleted.push(label),
                Err(error) => {
                    self.failures.insert(label, error);
                }
            }
        }
        Ok(())
    }

    fn rows(&self, dry: bool) -> Vec<Value> {
        let mut rows: Vec<_> = self
            .failures
            .iter()
            .map(|(name, error)| json!({"action":"Failed","object":name,"error-message":error}))
            .collect();
        let action = if dry { "Dry Run" } else { "Deleted" };
        rows.extend(
            self.deleted
                .iter()
                .map(|name| json!({"action":action,"name":name,"type":"object"})),
        );
        rows
    }
}

fn object_label(name: &str, version: Option<&str>) -> String {
    version.map_or_else(|| name.to_owned(), |version| format!("{name},{version}"))
}

pub(super) fn delete(
    client: &TransferClient<'_>,
    bucket: &str,
    values: &Values,
    format: &Format,
    versioned: bool,
) -> Result<()> {
    let filter = Filter::new(values)?;
    let prefix = get(values, "prefix");
    let exact_name = get(values, "object_name").filter(|name| !name.is_empty());
    if versioned && exact_name.is_some() && (prefix.is_some() || filter.filtered()) {
        return Err("UsageError: The --object-name parameter cannot be combined with either --prefix or --include or --exclude".into());
    }
    let listing = Listing {
        client,
        bucket,
        prefix,
        delimiter: get(values, "delimiter"),
        versioned,
        exact_name,
        fields: "name",
    };
    let dry = flag(values, "dry_run");
    let force = flag(values, "force");
    let workers = if dry { 1 } else { operation_workers(values)? };
    let mut result = Deletion::default();
    let mut cursor = ListingCursor::new();
    let mut processed = HashSet::new();
    let mut first = true;
    loop {
        let (objects, next) = listing.page(cursor.current())?;
        let mut jobs = Vec::new();
        for object in objects {
            if exact_name.is_some_and(|name| name != object.name)
                || !filter.allows(
                    object.name.trim_start_matches('/'),
                    versioned.then_some(prefix).flatten(),
                )
            {
                continue;
            }
            if versioned && object.version_id.as_ref().is_none_or(String::is_empty) {
                return Err("Object Storage returned a version without a version ID".into());
            }
            if object.name.is_empty() {
                return Err("Object Storage returned an empty object name".into());
            }
            let job = (object.name, object.version_id.filter(|_| versioned));
            if processed.insert(job.clone()) {
                jobs.push(job);
            }
        }
        if dry {
            result.deleted.extend(
                jobs.into_iter()
                    .map(|(name, version)| object_label(&name, version.as_deref())),
            );
        } else {
            if first && !force {
                let kind = if versioned {
                    "object versions"
                } else {
                    "objects"
                };
                let message = if filter.filtered() {
                    format!("WARNING: This command will delete all matching {kind} in the bucket. Please use --dry-run to list the objects which would be deleted. Are you sure you wish to continue?")
                } else if jobs.is_empty() && next.is_none() {
                    eprintln!(
                        "There are no objects to delete in {}",
                        values["bucket_name"][0]
                    );
                    return Ok(());
                } else {
                    format!("WARNING: This command will delete at least {} {kind}. Are you sure you wish to continue?", jobs.len())
                };
                if !roci_cli_engine::input::confirm(&message) {
                    return Err("Abort: ".into());
                }
            }
            let before = result.deleted.len();
            result.delete(client, bucket, &jobs, workers)?;
            // A successful deletion shifts objects toward this page. Retry it
            // before advancing so a cursor based on the old page skips nothing.
            if next.is_some() && result.deleted.len() > before {
                first = false;
                continue;
            }
        }
        first = false;
        if !cursor.advance(next)? {
            break;
        }
    }
    let failures = !result.failures.is_empty();
    let document = if format.table {
        Value::Array(result.rows(dry))
    } else {
        json!({"delete-failures":result.failures,"deleted-objects":result.deleted})
    };
    render(document, format)?;
    if failures && versioned {
        return Err(roci_cli_engine::output::SilentError.into());
    }
    Ok(())
}

pub(super) fn sync(
    client: &TransferClient<'_>,
    bucket: &str,
    values: &Values,
    format: &Format,
) -> Result<()> {
    let source = get(values, "src_dir").filter(|path| !path.is_empty());
    let destination = get(values, "dest_dir").filter(|path| !path.is_empty());
    match (source, destination) {
        (Some(_), Some(_)) => Err(
            "UsageError: Only one of --src-dir or --dest-dir options can be specified at a time"
                .into(),
        ),
        (None, None) => {
            Err("UsageError: Either --src-dir or --dest-dir options must be specified".into())
        }
        (Some(_), None) => upload::sync_upload(client, bucket, values, format),
        (None, Some(path)) => download::sync_download(client, bucket, values, format, path),
    }
}

fn requires_sync(
    local_size: u64,
    local_time: Option<std::time::SystemTime>,
    remote_size: Option<u64>,
    remote_time: Option<std::time::SystemTime>,
    to_remote: bool,
) -> bool {
    if Some(local_size) != remote_size {
        return true;
    }
    match local_time.zip(remote_time) {
        Some((local, remote)) if to_remote => local > remote,
        Some((local, remote)) => local < remote,
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn sync_checks_size_first_then_uses_the_transfer_direction() {
        let older = Some(UNIX_EPOCH);
        let newer = Some(UNIX_EPOCH + Duration::from_secs(1));
        assert!(requires_sync(3, older, Some(4), older, true));
        assert!(requires_sync(3, None, Some(3), older, true));
        assert!(requires_sync(3, newer, Some(3), older, true));
        assert!(!requires_sync(3, newer, Some(3), older, false));
        assert!(requires_sync(3, older, Some(3), newer, false));
        assert!(!requires_sync(3, older, Some(3), older, true));
    }

    #[test]
    fn worker_counts_reject_bad_numbers_and_clamp_large_values() {
        let values =
            |count: &str| Values::from([("parallel_operations_count".into(), vec![count.into()])]);
        assert!(operation_workers(&values("no number")).is_err());
        assert!(operation_workers(&values("0")).is_err());
        assert_eq!(operation_workers(&values("2000")).unwrap(), 1000);
    }
}
