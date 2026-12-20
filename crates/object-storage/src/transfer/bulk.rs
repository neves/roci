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
use std::path::{Path, PathBuf};

mod download;
#[cfg(test)]
mod property_download;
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

/// Include/exclude selection for bulk and sync transfers. Public so
/// the sync deletion planner below can be property-tested with the
/// same filter the consumers build from command values.
pub struct Filter {
    include: Vec<Pattern>,
    exclude: Vec<Pattern>,
}

impl Filter {
    /// Build a filter from include and exclude patterns; providing
    /// both kinds is a usage error, as on the command line.
    pub fn from_patterns(include: &[&str], exclude: &[&str]) -> Result<Self> {
        if !include.is_empty() && !exclude.is_empty() {
            return Err(
                "UsageError: The --include and --exclude parameters cannot both be provided."
                    .into(),
            );
        }
        Ok(Self {
            include: include
                .iter()
                .map(|pattern| fnmatch_pattern(pattern))
                .collect(),
            exclude: exclude
                .iter()
                .map(|pattern| fnmatch_pattern(pattern))
                .collect(),
        })
    }

    fn new(values: &Values) -> Result<Self> {
        if values.contains_key("include") && values.contains_key("exclude") {
            return Err(
                "UsageError: The --include and --exclude parameters cannot both be provided."
                    .into(),
            );
        }
        let patterns = |name: &str| {
            values
                .get(name)
                .into_iter()
                .flatten()
                .map(String::as_str)
                .collect::<Vec<_>>()
        };
        Self::from_patterns(&patterns("include"), &patterns("exclude"))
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

/// Kind of a destination entry considered for sync deletion.
/// Symlinks and special files are never eligible: sync preserves
/// local symlinks rather than following or removing them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncExtraKind {
    File,
    Directory,
    Symlink,
    Other,
}

/// What a finished [`SyncDeletionPlan`] permits its consumer to do.
#[derive(Debug, PartialEq, Eq)]
pub enum SyncDeletionOutcome<T> {
    /// A prerequisite failed or deletion is disabled: remove
    /// nothing, whatever extras were collected. Earlier successful
    /// copies are not rolled back; only deletion is suppressed.
    Suppressed,
    /// Dry run with every prerequisite met: report these extras as
    /// planned deletions and mutate nothing.
    Planned(Vec<T>),
    /// Every prerequisite met: remove exactly these extras.
    Applied(Vec<T>),
}

/// Deletion planner shared by both sync directions.
///
/// The safety contract: extras are collected first (remote objects
/// across every listing page when uploading, local entries in
/// post-order when downloading) and released only by `finish`, and
/// only when deletion is enabled, the source listing completed and
/// no required transfer failed. A dry run releases the same extras
/// as `Planned` instead of `Applied`, so planned output and actual
/// mutations can never diverge. Eligibility is decided when an
/// extra is considered: filtered paths, selected source entries and
/// symlinks are never collected. Property-tested in
/// `crates/object-storage/tests/property_sync.rs` and modeled in
/// `verification/tla/Sync.tla` (ticket 97, `docs/verification.md`);
/// update the model when this gate or its consumers' ordering
/// changes.
pub struct SyncDeletionPlan<T> {
    delete: bool,
    dry: bool,
    transfer_failures: usize,
    listing_complete: bool,
    extras: Vec<T>,
    seen: HashSet<String>,
    blocked: Vec<PathBuf>,
}

impl<T> SyncDeletionPlan<T> {
    pub fn new(delete: bool, dry: bool, transfer_failures: usize) -> Self {
        Self {
            delete,
            dry,
            transfer_failures,
            listing_complete: false,
            extras: Vec::new(),
            seen: HashSet::new(),
            blocked: Vec::new(),
        }
    }

    /// Whether the consumer may start collecting extras at all:
    /// with deletion disabled or a failed transfer it must not even
    /// list the destination for extras, so no request or walk is
    /// spent on a deletion that cannot happen.
    pub fn may_collect_extras(&self) -> bool {
        self.delete && self.transfer_failures == 0
    }

    /// Record that the source listing reached its terminal page.
    /// Without this, `finish` suppresses every collected extra, so
    /// a late page error or repeated cursor deletes nothing.
    pub fn complete_listing(&mut self) {
        self.listing_complete = true;
    }

    /// Release the collected extras, or suppress them when any
    /// prerequisite failed. See the type contract.
    pub fn finish(self) -> SyncDeletionOutcome<T> {
        if !self.delete || self.transfer_failures > 0 || !self.listing_complete {
            SyncDeletionOutcome::Suppressed
        } else if self.dry {
            SyncDeletionOutcome::Planned(self.extras)
        } else {
            SyncDeletionOutcome::Applied(self.extras)
        }
    }
}

impl SyncDeletionPlan<String> {
    /// Consider one listed remote object as an upload-direction
    /// extra. Eligible only inside the prefix, allowed by the
    /// filter, not among the selected source entries (`present`)
    /// and not already collected from an earlier page. The empty
    /// and dot names a listing can contain are never deleted.
    pub fn consider_remote_extra(
        &mut self,
        name: &str,
        prefix: Option<&str>,
        filter: &Filter,
        present: &HashSet<String>,
    ) -> bool {
        let eligible = name.starts_with(prefix.unwrap_or_default())
            && !matches!(name, "" | "." | "..")
            && filter.allows(name, prefix)
            && !present.contains(name)
            && self.seen.insert(name.to_owned());
        if eligible {
            self.extras.push(name.to_owned());
        }
        eligible
    }
}

impl<T> SyncDeletionPlan<T> {
    /// Consider one local destination entry as a download-direction
    /// extra, in post-order (children before their directory).
    /// Eligible only as a regular file or a directory that would be
    /// empty once the planned deletions happen, outside the
    /// protected download destinations and their ancestors, and
    /// allowed by the filter under its relative or prefix-qualified
    /// name. An ineligible entry blocks every ancestor directory.
    pub fn consider_local_extra(
        &mut self,
        relative: &Path,
        kind: SyncExtraKind,
        filter: &Filter,
        prefix: Option<&str>,
        protected: &HashSet<PathBuf>,
        item: T,
    ) -> Result<bool> {
        let directory = kind == SyncExtraKind::Directory;
        let eligible = matches!(kind, SyncExtraKind::File | SyncExtraKind::Directory)
            && !protected.contains(&path_key(relative))
            && !(directory
                && self
                    .blocked
                    .iter()
                    .any(|path| path != relative && path.starts_with(relative)))
            && local_filter_allows(filter, relative, directory, prefix)?
            && self.seen.insert(relative.to_string_lossy().into_owned());
        if eligible {
            self.extras.push(item);
        } else {
            self.blocked.push(relative.to_owned());
        }
        Ok(eligible)
    }
}

fn local_filter_allows(
    filter: &Filter,
    relative: &Path,
    directory: bool,
    prefix: Option<&str>,
) -> Result<bool> {
    if !filter.filtered() {
        return Ok(true);
    }
    let relative = upload::object_path(Path::new(""), relative)?;
    let marker = format!("{relative}/");
    let mut names = vec![relative.as_str()];
    if directory {
        names.push(&marker);
    }
    let prefix = prefix.filter(|prefix| prefix.contains('/'));
    let qualified = prefix.map(|prefix| format!("{prefix}{relative}"));
    let qualified_marker = directory
        .then(|| prefix.map(|prefix| format!("{prefix}{marker}")))
        .flatten();
    names.extend(qualified.as_deref());
    names.extend(qualified_marker.as_deref());
    Ok(filter.allows_names(&names))
}

/// Destination path identity for duplicate and protection checks:
/// case-insensitive where the filesystem is.
pub(super) fn path_key(path: &Path) -> PathBuf {
    #[cfg(any(windows, target_os = "macos"))]
    let key = path.to_string_lossy().to_lowercase().into();
    #[cfg(not(any(windows, target_os = "macos")))]
    let key = path.to_owned();
    key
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
