use super::*;
use cap_fs_ext::DirExt;
use cap_std::{ambient_authority, fs::Dir};
use roci_cli_engine::download::CustomerKey;
use std::{
    fs, io,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

const DOWNLOAD_FIELDS: &str = "name,size,timeModified,archivalState";
const MIB: u64 = 1024 * 1024;

pub(in crate::transfer) fn download(
    client: &TransferClient<'_>,
    bucket: &str,
    values: &Values,
    format: &Format,
) -> Result<()> {
    upload::validate_overwrite(values)?;
    let mode = Mode::Bulk {
        overwrite: flag(values, "overwrite"),
        no_overwrite: flag(values, "no_overwrite"),
    };
    run(
        client,
        bucket,
        values,
        format,
        get(values, "download_dir").unwrap(),
        mode,
    )
}

pub(super) fn sync_download(
    client: &TransferClient<'_>,
    bucket: &str,
    values: &Values,
    format: &Format,
    path: &str,
) -> Result<()> {
    for name in [
        "cache_control",
        "content_disposition",
        "content_encoding",
        "content_language",
        "content_type",
        "metadata",
        "storage_tier",
    ] {
        if get(values, name).is_some_and(|value| !value.is_empty()) {
            return Err(format!(
                "UsageError: Option --{} cannot be specified with --dest-dir",
                name.replace('_', "-")
            )
            .into());
        }
    }
    run(
        client,
        bucket,
        values,
        format,
        path,
        Mode::Sync {
            delete: flag(values, "delete"),
        },
    )
}

#[derive(Clone, Copy)]
enum Mode {
    Bulk { overwrite: bool, no_overwrite: bool },
    Sync { delete: bool },
}

fn run(
    client: &TransferClient<'_>,
    bucket: &str,
    values: &Values,
    format: &Format,
    path: &str,
    mode: Mode,
) -> Result<()> {
    let filter = Filter::new(values)?;
    let dry = flag(values, "dry_run");
    let sync = matches!(mode, Mode::Sync { .. });
    let (mut overwrite, no_overwrite) = match mode {
        Mode::Bulk {
            overwrite,
            no_overwrite,
        } => (overwrite, no_overwrite),
        Mode::Sync { .. } => (true, false),
    };
    let options = DownloadOptions::new(values)?;
    let root = Destination::new(path, dry)?;
    let listing = Listing {
        client,
        bucket,
        prefix: get(values, "prefix"),
        delimiter: get(values, "delimiter"),
        versioned: false,
        exact_name: None,
        fields: DOWNLOAD_FIELDS,
    };
    let mut summary = DownloadResult::default();
    let mut cursor = None;
    let mut seen = HashSet::new();
    let mut destinations = HashSet::new();
    loop {
        let (objects, next) = listing.page(cursor.as_deref())?;
        if cursor.is_none() && next.is_some() && !(dry || overwrite || no_overwrite) {
            overwrite = roci_cli_engine::input::confirm(
                "You are downloading more than 1000 objects, do you want to overwrite all?",
            );
        }
        let mut jobs = Vec::new();
        for object in objects {
            let relative = if sync {
                let Some(relative) = object.name.strip_prefix(listing.prefix.unwrap_or_default())
                else {
                    continue;
                };
                relative
            } else {
                &object.name
            };
            let relative = relative.strip_prefix('/').unwrap_or(relative);
            if !filter.allows(&object.name, listing.prefix) {
                continue;
            }
            if sync && relative.is_empty() && object.name.ends_with('/') {
                summary.skipped.push(object.name);
                continue;
            }
            let (path, state) = match root.inspect(relative) {
                Ok(path) => path,
                Err(error) => {
                    summary.failures.insert(object.name, error.to_string());
                    continue;
                }
            };
            if sync
                && state
                    .as_ref()
                    .is_some_and(|state| state.is_dir() != object.name.ends_with('/'))
            {
                summary.failures.insert(
                    object.name,
                    format!(
                        "File/directory conflict at {}",
                        root.path.join(path).display()
                    ),
                );
                continue;
            }
            if !destinations.insert(path_key(&path)) {
                summary.failures.insert(
                    object.name,
                    "Multiple objects map to the same local path".into(),
                );
                continue;
            }
            let modified = if sync { remote_time(&object) } else { None };
            let archived = sync
                && object.archival_state.as_deref().is_some_and(|state| {
                    !state.is_empty() && !state.eq_ignore_ascii_case("restored")
                });
            if archived
                || state.as_ref().is_some_and(|state| {
                    state.is_dir()
                        || no_overwrite
                        || (sync
                            && !requires_sync(
                                state.len(),
                                state.modified().ok().map(|time| time.into_std()),
                                object.size,
                                modified,
                                false,
                            ))
                })
            {
                summary.skipped.push(object.name);
                continue;
            }
            if dry {
                if sync {
                    println!("Downloading object: {}", object.name);
                } else {
                    println!("{}", object.name);
                }
                continue;
            }
            if state.is_some() && !overwrite {
                match overwrite_choice(relative)? {
                    Choice::Skip => {
                        summary.skipped.push(object.name);
                        continue;
                    }
                    Choice::Replace => {}
                    Choice::ReplaceAll => overwrite = true,
                }
            }
            jobs.push(DownloadJob {
                object,
                path,
                modified,
                replace: state.is_some() || overwrite,
            });
        }
        summary.execute(client, bucket, &options, &root, &jobs)?;
        if !next_cursor(&mut cursor, &mut seen, next)? {
            break;
        }
    }
    if dry && sync {
        for name in &summary.skipped {
            println!("Skipping object: {name}");
        }
    }
    let deleted = if matches!(mode, Mode::Sync { delete: true }) {
        // Preserve local state when the remote listing or a transfer fails.
        Some(if summary.failures.is_empty() {
            root.delete_extra(&filter, listing.prefix, &destinations, dry)?
        } else {
            Vec::new()
        })
    } else {
        None
    };
    summary.finish(format, dry, deleted)
}

fn remote_time(object: &ListedObject) -> Option<SystemTime> {
    let timestamp = chrono::DateTime::parse_from_rfc3339(object.time_modified.as_deref()?)
        .ok()?
        .timestamp();
    chrono::DateTime::from_timestamp(timestamp, 0).map(Into::into)
}

fn path_key(path: &Path) -> PathBuf {
    #[cfg(any(windows, target_os = "macos"))]
    let key = path.to_string_lossy().to_lowercase().into();
    #[cfg(not(any(windows, target_os = "macos")))]
    let key = path.to_owned();
    key
}

enum Choice {
    Skip,
    Replace,
    ReplaceAll,
}

fn overwrite_choice(name: &str) -> Result<Choice> {
    loop {
        print!("WARNING: {name} already exists. Are you sure you want to overwrite it? [y/N/yes to (a)ll] (Y, N, A) [N]: ");
        io::stdout().flush()?;
        let mut input = String::new();
        if io::stdin().read_line(&mut input)? == 0 {
            return Err("Aborted!".into());
        }
        match input.trim().to_ascii_lowercase().as_str() {
            "" | "n" => return Ok(Choice::Skip),
            "y" => return Ok(Choice::Replace),
            "a" => return Ok(Choice::ReplaceAll),
            _ => println!("Error: invalid input"),
        }
    }
}

struct Destination {
    path: PathBuf,
    dir: Option<Dir>,
}

impl Destination {
    fn new(path: &str, dry: bool) -> Result<Self> {
        let expanded = roci_cli_engine::config::expand(path)?;
        let open = || {
            if let Some(leaf) = expanded.file_name() {
                let parent = expanded
                    .parent()
                    .filter(|path| !path.as_os_str().is_empty())
                    .unwrap_or(Path::new("."));
                Dir::open_ambient_dir(parent, ambient_authority())?.open_dir_nofollow(leaf)
            } else {
                Dir::open_ambient_dir(&expanded, ambient_authority())
            }
        };
        let dir = match open() {
            Ok(dir) => Some(dir),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if dry {
                    None
                } else {
                    fs::create_dir_all(&expanded)?;
                    Some(open()?)
                }
            }
            Err(error) => {
                return Err(format!(
                    "UsageError: The specified --dest-dir {path} (expanded to: {}) does not have write permissions: {error}",
                    expanded.display()
                ).into());
            }
        };
        Ok(Self {
            path: expanded,
            dir,
        })
    }

    fn inspect(&self, name: &str) -> Result<(PathBuf, Option<cap_std::fs::Metadata>)> {
        let name = name.strip_suffix('/').unwrap_or(name);
        let mut path = PathBuf::new();
        let parts = name.split('/');
        for part in parts {
            if part.is_empty() || matches!(part, "." | "..") || part.contains(['\\', ':', '\0']) {
                return Err("Object name is not a safe relative path".into());
            }
            #[cfg(windows)]
            if part.ends_with([' ', '.']) {
                return Err("Object name is not a safe relative path".into());
            }
            path.push(part);
        }
        Ok((path.clone(), self.inspect_path(&path)?))
    }

    fn inspect_path(&self, path: &Path) -> Result<Option<cap_std::fs::Metadata>> {
        let Some(dir) = &self.dir else {
            return Ok(None);
        };
        let mut current = PathBuf::new();
        let mut components = path.components().peekable();
        while let Some(part) = components.next() {
            current.push(part);
            match dir.symlink_metadata(&current) {
                Ok(meta) if meta.is_symlink() => {
                    return Err(format!(
                        "Destination path uses a symlink: {}",
                        self.path.join(&current).display()
                    )
                    .into());
                }
                Ok(meta) if components.peek().is_none() && (meta.is_dir() || meta.is_file()) => {
                    return Ok(Some(meta));
                }
                Ok(meta) if meta.is_dir() => {}
                Ok(_) => {
                    return Err(format!("Invalid destination path: {}", current.display()).into())
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(error) => return Err(error.into()),
            }
        }
        Ok(None)
    }

    fn save(
        &self,
        job: &DownloadJob,
        write: &mut dyn FnMut(&mut fs::File) -> Result<()>,
    ) -> Result<()> {
        let dir = self.dir.as_ref().expect("download destination is open");
        let temporary = format!(".roci-download-{}", uuid::Uuid::new_v4());
        let mut options = cap_std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use cap_std::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = dir.open_with(&temporary, &options)?.into_std();
        let result = write(&mut file).and_then(|()| {
            if let Some(time) = job.modified {
                file.set_times(fs::FileTimes::new().set_accessed(time).set_modified(time))?;
            }
            Ok(())
        });
        drop(file);
        let result = result.and_then(|()| {
            self.inspect_path(&job.path)?;
            if job.object.name.ends_with('/') {
                dir.create_dir_all(&job.path)?;
            } else {
                let parent = job.path.parent().expect("relative destination");
                if !parent.as_os_str().is_empty() {
                    dir.create_dir_all(parent)?;
                }
                // Resolve every write relative to the open root, including the
                // final install, so swapping a component to a symlink cannot
                // redirect the write outside the destination.
                if job.replace {
                    dir.rename(&temporary, dir, &job.path)?;
                } else {
                    dir.hard_link(&temporary, dir, &job.path)?;
                }
            }
            Ok(())
        });
        let _ = dir.remove_file(&temporary);
        result
    }

    fn delete_extra(
        &self,
        filter: &Filter,
        prefix: Option<&str>,
        destinations: &HashSet<PathBuf>,
        dry: bool,
    ) -> Result<Vec<String>> {
        let mut deleted = Vec::new();
        if let Some(dir) = &self.dir {
            // Preserve ancestors of planned downloads in dry runs as well.
            let protected: HashSet<_> = destinations
                .iter()
                .flat_map(|path| path.ancestors().map(Path::to_path_buf))
                .collect();
            LocalDeletion {
                dir,
                root: &self.path,
                filter,
                prefix,
                protected: &protected,
                dry,
                deleted: &mut deleted,
            }
            .visit(Path::new("."))?;
        }
        Ok(deleted)
    }
}

struct LocalDeletion<'a> {
    dir: &'a Dir,
    root: &'a Path,
    filter: &'a Filter,
    prefix: Option<&'a str>,
    protected: &'a HashSet<PathBuf>,
    dry: bool,
    deleted: &'a mut Vec<String>,
}

fn ordered_deletion_entries(
    entries: &mut dyn Iterator<Item = io::Result<cap_std::fs::DirEntry>>,
) -> io::Result<Vec<(cap_std::fs::DirEntry, cap_std::fs::FileType)>> {
    // Finish reading entry types before making any changes in this directory.
    let mut entries = entries
        .map(|entry| entry.and_then(|entry| entry.file_type().map(|kind| (entry, kind))))
        .collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_key(|(entry, _)| entry.file_name());
    Ok(entries)
}

impl LocalDeletion<'_> {
    /// Return whether this directory is empty (or would be after a dry run).
    fn visit(&mut self, directory: &Path) -> Result<bool> {
        let entries = self
            .dir
            .read_dir(directory)
            .and_then(|mut entries| ordered_deletion_entries(&mut entries))?;
        let mut empty = true;
        for (entry, kind) in entries {
            let path = if directory == Path::new(".") {
                PathBuf::from(entry.file_name())
            } else {
                directory.join(entry.file_name())
            };
            if kind.is_dir() {
                let child_empty = self.visit(&path)?;
                let can_remove = child_empty
                    && !self.protected.contains(&path_key(&path))
                    && self.allows(&path, true)?;
                if can_remove {
                    self.remove(&path, true)?;
                } else {
                    empty = false;
                }
            } else if kind.is_file()
                && !self.protected.contains(&path_key(&path))
                && self.allows(&path, false)?
            {
                self.remove(&path, false)?;
            } else {
                // Keep symlinks, special files and paths outside the selected set.
                empty = false;
            }
        }
        Ok(empty)
    }

    fn allows(&self, path: &Path, directory: bool) -> Result<bool> {
        if !self.filter.filtered() {
            return Ok(true);
        }
        let relative = upload::object_path(Path::new(""), path)?;
        let marker = format!("{relative}/");
        let mut names = vec![relative.as_str()];
        if directory {
            names.push(&marker);
        }
        let prefix = self.prefix.filter(|prefix| prefix.contains('/'));
        let qualified = prefix.map(|prefix| format!("{prefix}{relative}"));
        let qualified_marker = directory
            .then(|| prefix.map(|prefix| format!("{prefix}{marker}")))
            .flatten();
        names.extend(qualified.as_deref());
        names.extend(qualified_marker.as_deref());
        Ok(self.filter.allows_names(&names))
    }

    fn remove(&mut self, path: &Path, directory: bool) -> Result<()> {
        if !self.dry {
            let outcome = if directory {
                self.dir.remove_dir(path)
            } else {
                self.dir.remove_file(path)
            };
            match outcome {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
                Err(error) => return Err(error.into()),
            }
        }
        let mut display = self.root.join(path).display().to_string();
        if directory {
            display.push('/');
        }
        println!("Deleting : {display}");
        self.deleted.push(display);
        Ok(())
    }
}

struct DownloadOptions {
    key: Option<CustomerKey>,
    workers: usize,
    part_size: u64,
    threshold: Option<u64>,
}

impl DownloadOptions {
    fn new(values: &Values) -> Result<Self> {
        let mib = |name: &str| -> Result<u64> {
            get(values, name)
                .unwrap_or("128")
                .parse::<u64>()?
                .checked_mul(MIB)
                .filter(|bytes| *bytes > 0)
                .ok_or_else(|| {
                    format!("UsageError: --{} is too large", name.replace('_', "-")).into()
                })
        };
        Ok(Self {
            key: get(values, "encryption_key_file")
                .map(CustomerKey::load_compatible)
                .transpose()?,
            workers: operation_workers(values)?,
            part_size: mib("part_size")?,
            threshold: (!flag(values, "no_multipart"))
                .then(|| mib("multipart_download_threshold"))
                .transpose()?,
        })
    }

    fn transfer(
        &self,
        client: &TransferClient<'_>,
        bucket: &str,
        job: &DownloadJob,
        file: &mut fs::File,
    ) -> Result<()> {
        let target = object_target(bucket, "o", &job.object.name);
        let send = |method: &str, headers: &Headers| {
            let operation = if method == "HEAD" {
                "head_object"
            } else {
                "get_object"
            };
            client.send(
                method,
                operation,
                &target,
                headers,
                self.key.as_ref(),
                Body::Empty,
                None,
            )
        };
        let mut size = if job.object.name.ends_with('/') {
            Some(0)
        } else {
            job.object.size
        };
        let mut etag = None;
        if size.is_none() && self.threshold.is_some() {
            let head = send("HEAD", &Headers::new())?;
            size = content_length(&head);
            etag = head.header("etag").map(str::to_owned);
        }
        let mut headers = Headers::new();
        if let Some(tag) = etag {
            headers.insert("if-match".into(), tag);
        }
        if let Some(length) = size.filter(|length| {
            self.threshold
                .is_some_and(|threshold| *length > threshold && *length > self.part_size)
        }) {
            let mut start = 0;
            while start < length {
                let end = start.saturating_add(self.part_size).min(length) - 1;
                headers.insert("range".into(), format!("bytes={start}-{end}"));
                let response = send("GET", &headers)?;
                if response.status() != 206
                    || response
                        .header("content-range")
                        .is_some_and(|range| range != format!("bytes {start}-{end}/{length}"))
                {
                    return Err("Object Storage returned an unexpected download range".into());
                }
                if let Some(tag) = response.header("etag") {
                    headers
                        .entry("if-match".into())
                        .or_insert_with(|| tag.to_owned());
                }
                copy(response, file, Some(end - start + 1))?;
                start = end + 1;
            }
        } else {
            copy(send("GET", &headers)?, file, size)?;
        }
        Ok(())
    }
}

fn content_length(response: &ureq::Response) -> Option<u64> {
    response.header("content-length")?.parse().ok()
}

fn copy(response: ureq::Response, file: &mut fs::File, expected: Option<u64>) -> Result<()> {
    let expected = expected.or_else(|| content_length(&response));
    let limit = expected.map_or(u64::MAX, |size| size.saturating_add(1));
    let received = io::copy(&mut response.into_reader().take(limit), file)?;
    if expected.is_some_and(|size| size != received) {
        return Err("Object Storage returned an unexpected download length".into());
    }
    Ok(())
}

struct DownloadJob {
    object: ListedObject,
    path: PathBuf,
    modified: Option<SystemTime>,
    replace: bool,
}

#[derive(Default)]
struct DownloadResult {
    downloaded: Vec<String>,
    failures: BTreeMap<String, String>,
    skipped: Vec<String>,
}

impl DownloadResult {
    fn execute(
        &mut self,
        client: &TransferClient<'_>,
        bucket: &str,
        options: &DownloadOptions,
        root: &Destination,
        jobs: &[DownloadJob],
    ) -> Result<()> {
        let outcomes = parallel_map(jobs, options.workers, |job| {
            root.save(job, &mut |file| options.transfer(client, bucket, job, file))
                .map_err(|error| error.to_string())
        })?;
        for (job, outcome) in jobs.iter().zip(outcomes) {
            let name = &job.object.name;
            eprintln!("Downloaded {name}");
            if !client.debug {
                println!();
            }
            match outcome {
                Ok(()) => self.downloaded.push(name.clone()),
                Err(error) => {
                    self.failures.insert(name.clone(), error);
                }
            }
        }
        Ok(())
    }

    fn finish(self, format: &Format, dry: bool, deleted: Option<Vec<String>>) -> Result<()> {
        let failed = !self.failures.is_empty();
        if dry {
            for (name, error) in self.failures {
                eprintln!("{name}: {error}");
            }
        } else {
            let document = if format.table {
                let mut rows: Vec<_> = self
                    .downloaded
                    .into_iter()
                    .map(|name| json!({"action":"Downloaded","name":name,"type":"object"}))
                    .collect();
                rows.extend(self.failures.into_iter().map(|(name, error)| json!({"action":"Failed","name":name,"type":"object","error-message":error})));
                rows.extend(
                    self.skipped
                        .into_iter()
                        .map(|name| json!({"action":"Skipped","name":name,"type":"object"})),
                );
                rows.extend(
                    deleted
                        .into_iter()
                        .flatten()
                        .map(|name| json!({"action":"Deleted","name":name,"type":"file"})),
                );
                Value::Array(rows)
            } else {
                let mut doc = json!({"downloaded-objects":self.downloaded,"download-failures":self.failures,"skipped-objects":self.skipped});
                if let Some(deleted) = deleted {
                    doc["deleted-files"] = json!(deleted);
                }
                doc
            };
            render(document, format)?;
        }
        if failed {
            Err(roci_cli_engine::output::SilentError.into())
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_deletion_removes_only_the_planned_entries_in_live_mode() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("file");
        let directory = root.path().join("directory");
        fs::write(&file, b"data").unwrap();
        fs::create_dir(&directory).unwrap();
        let destination = Destination::new(root.path().to_str().unwrap(), false).unwrap();
        let mut deleted = Vec::new();
        let mut deletion = LocalDeletion {
            dir: destination.dir.as_ref().unwrap(),
            root: &destination.path,
            filter: &Filter::new(&Values::new()).unwrap(),
            prefix: None,
            protected: &HashSet::new(),
            dry: true,
            deleted: &mut deleted,
        };
        deletion.remove(Path::new("file"), false).unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"data");

        deletion.dry = false;
        deletion.remove(Path::new("file"), false).unwrap();
        deletion.remove(Path::new("directory"), true).unwrap();
        assert!(!file.exists());
        assert!(!directory.exists());
    }

    #[cfg(unix)]
    #[test]
    fn destination_inspection_distinguishes_nested_files_from_missing_and_conflicting_paths() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("nested")).unwrap();
        fs::write(root.path().join("nested/file"), b"data").unwrap();
        std::os::unix::fs::symlink("nested", root.path().join("link")).unwrap();
        let destination = Destination::new(root.path().to_str().unwrap(), false).unwrap();
        assert!(destination
            .inspect_path(Path::new("nested/file"))
            .unwrap()
            .unwrap()
            .is_file());
        assert!(destination
            .inspect_path(Path::new("nested/missing"))
            .unwrap()
            .is_none());
        assert!(destination
            .inspect_path(Path::new("nested/file/child"))
            .is_err());
        assert!(destination.inspect_path(Path::new("link/file")).is_err());

        let absent = root.path().join("absent");
        let dry = Destination::new(absent.to_str().unwrap(), true).unwrap();
        assert!(dry
            .inspect_path(Path::new("nested/file"))
            .unwrap()
            .is_none());
        assert!(!absent.exists());
    }

    #[test]
    fn deletion_listing_records_entry_types_in_name_order() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("z-directory")).unwrap();
        fs::write(root.path().join("a-file"), b"data").unwrap();
        let dir = Dir::open_ambient_dir(root.path(), ambient_authority()).unwrap();
        let entries = ordered_deletion_entries(&mut dir.read_dir(".").unwrap()).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].0.file_name(), "a-file");
        assert!(entries[0].1.is_file());
        assert_eq!(entries[1].0.file_name(), "z-directory");
        assert!(entries[1].1.is_dir());
    }

    #[test]
    fn incomplete_directory_listing_cannot_produce_a_deletion_plan() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("keep"), b"keep").unwrap();
        let dir = Dir::open_ambient_dir(root.path(), ambient_authority()).unwrap();
        let mut entries = dir
            .read_dir(".")
            .unwrap()
            .chain(std::iter::once(Err(io::ErrorKind::PermissionDenied.into())));
        let error = ordered_deletion_entries(&mut entries).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(fs::read(root.path().join("keep")).unwrap(), b"keep");
    }

    #[test]
    fn invalid_download_option_values_fail_before_listing() {
        for (name, value, error) in [
            ("part_size", "invalid", "invalid digit"),
            ("part_size", "0", "--part-size is too large"),
            (
                "multipart_download_threshold",
                "0",
                "--multipart-download-threshold is too large",
            ),
            ("encryption_key_file", "", "No such file"),
            ("parallel_operations_count", "0", "max_workers"),
        ] {
            let values = Values::from([(name.into(), vec![value.into()])]);
            let error_message = DownloadOptions::new(&values).err().unwrap().to_string();
            assert!(error_message.contains(error), "{error_message}");
        }
    }

    #[test]
    fn destination_inspection_reports_invalid_and_empty_paths() {
        let root = tempfile::tempdir().unwrap();
        let destination = Destination::new(root.path().to_str().unwrap(), false).unwrap();
        assert!(destination.inspect_path(Path::new("")).unwrap().is_none());
        assert!(destination.inspect(&"a".repeat(256)).is_err());
    }

    #[test]
    fn local_deletion_tolerates_already_removed_entries_and_reports_other_errors() {
        let root = tempfile::tempdir().unwrap();
        let destination = Destination::new(root.path().to_str().unwrap(), false).unwrap();
        fs::create_dir(root.path().join("nonempty")).unwrap();
        fs::write(root.path().join("nonempty/file"), "keep").unwrap();
        let mut deleted = Vec::new();
        let mut deletion = LocalDeletion {
            dir: destination.dir.as_ref().unwrap(),
            root: &destination.path,
            filter: &Filter::new(&Values::new()).unwrap(),
            prefix: None,
            protected: &HashSet::new(),
            dry: false,
            deleted: &mut deleted,
        };
        deletion.remove(Path::new("missing"), false).unwrap();
        assert!(deletion.remove(Path::new("nonempty"), true).is_err());
        assert!(deletion.visit(Path::new("missing")).is_err());
        assert!(deleted.is_empty());
        assert_eq!(
            fs::read(root.path().join("nonempty/file")).unwrap(),
            b"keep"
        );
    }

    #[test]
    fn install_rechecks_the_path_and_preserves_conflicting_entries() {
        let root = tempfile::tempdir().unwrap();
        let dest = Destination::new(root.path().to_str().unwrap(), false).unwrap();

        for (name, path, replace, directory) in [
            ("marker/", "marker", true, false),
            ("rename", "rename", true, true),
            ("link", "link", false, false),
            ("parent/object", "parent/object", true, false),
        ] {
            let job = DownloadJob {
                object: serde_json::from_value(json!({"name": name})).unwrap(),
                path: path.into(),
                modified: None,
                replace,
            };
            let conflict = root.path().join(path.split('/').next().unwrap());
            let outcome = dest.save(&job, &mut |file| {
                file.write_all(b"temporary").unwrap();
                if directory {
                    fs::create_dir(&conflict).unwrap();
                } else {
                    fs::write(&conflict, "keep").unwrap();
                }
                Ok(())
            });
            assert!(outcome.is_err(), "{name}");
            if directory {
                assert!(conflict.is_dir());
            } else {
                assert_eq!(fs::read(conflict).unwrap(), b"keep");
            }
        }
        let job = DownloadJob {
            object: serde_json::from_value(json!({"name": "long parent"})).unwrap(),
            path: Path::new("missing").join("a".repeat(256)).join("object"),
            modified: None,
            replace: true,
        };
        assert!(dest.save(&job, &mut |_| Ok(())).is_err());
        for entry in fs::read_dir(root.path()).unwrap() {
            assert!(!entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".roci-download-"));
        }
    }

    #[test]
    fn copy_propagates_writer_errors_with_and_without_a_known_length() {
        let root = tempfile::NamedTempFile::new().unwrap();
        let mut read_only = fs::File::open(root.path()).unwrap();
        for length in [Some(3), None] {
            let response = ureq::Response::new(200, "OK", "abc").unwrap();
            assert!(copy(response, &mut read_only, length).is_err());
        }
        assert_eq!(fs::metadata(root.path()).unwrap().len(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn local_deletion_handles_directory_filters_and_reports_unrepresentable_names() {
        use std::os::unix::ffi::OsStrExt;

        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("nested")).unwrap();
        let dest = Destination::new(root.path().to_str().unwrap(), false).unwrap();
        let filter = Filter::new(&Values::from([(
            "include".into(),
            vec!["prefix/nested/".into()],
        )]))
        .unwrap();
        let deleted = dest
            .delete_extra(&filter, Some("prefix/"), &HashSet::new(), true)
            .unwrap();
        assert_eq!(deleted.len(), 1);
        assert!(deleted[0].ends_with("nested/"));
        assert!(root.path().join("nested").is_dir());

        let invalid = root
            .path()
            .join(std::ffi::OsStr::from_bytes(b"invalid\xff"));
        fs::write(&invalid, "keep").unwrap();
        let error = dest
            .delete_extra(&filter, Some("prefix/"), &HashSet::new(), false)
            .unwrap_err();
        assert!(error.to_string().contains("non-UTF-8"));
        assert_eq!(fs::read(invalid).unwrap(), b"keep");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn save_reports_failure_when_the_output_file_cannot_be_created() {
        let destination = Destination::new("/proc", false).unwrap();
        let called = std::cell::Cell::new(false);
        let job = DownloadJob {
            object: serde_json::from_value(json!({"name": "object"})).unwrap(),
            path: "object".into(),
            modified: None,
            replace: false,
        };
        let mut transfer = |_: &mut fs::File| {
            called.set(true);
            Ok(())
        };
        assert!(destination.save(&job, &mut transfer).is_err());
        assert!(!called.get());

        let root = tempfile::tempdir().unwrap();
        let destination = Destination::new(root.path().to_str().unwrap(), false).unwrap();
        destination.save(&job, &mut transfer).unwrap();
        assert!(called.get());
    }
}
