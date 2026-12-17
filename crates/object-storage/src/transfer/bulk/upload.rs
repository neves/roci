use super::super::multipart;
use super::super::upload::{
    display_headers, file_md5, open_file, put_single, upload_options, UploadOptions,
};
use super::*;
use std::{
    fs,
    path::{Path, PathBuf},
};

struct LocalFile {
    path: PathBuf,
    name: String,
    directory_marker: bool,
}

pub(in crate::transfer) fn upload(
    client: &TransferClient<'_>,
    bucket: &str,
    values: &Values,
    format: &Format,
) -> Result<()> {
    let filter = Filter::new(values)?;
    upload_options(values)?;
    validate_overwrite(values)?;
    let dry = flag(values, "dry_run");
    let overwrite = flag(values, "overwrite");
    let no_overwrite = flag(values, "no_overwrite");
    let root = source_directory(values)?;
    let prefix = get(values, "object_prefix").unwrap_or_default();
    client.send(
        "GET",
        "get_bucket",
        bucket,
        &Headers::new(),
        None,
        Body::Empty,
        None,
    )?;
    let options = UploadOptions::new(values)?;
    let files = local_files(
        &root,
        &filter,
        prefix,
        !flag(values, "no_follow_symlinks"),
        false,
    )?;
    let mut summary = UploadResult::default();
    let mut jobs = Vec::new();
    for file in files {
        let target = object_target(bucket, "o", &file.name);
        let conditions = if overwrite {
            Headers::new()
        } else {
            match head(client, &target) {
                Ok(response) if response.status() == 404 => new_object(),
                Ok(response) => {
                    if no_overwrite
                        || !roci_cli_engine::input::confirm(&format!(
                            "WARNING: {} already exists. Are you sure you want to overwrite it?",
                            file.name
                        ))
                    {
                        summary.skipped.push(file.name);
                        continue;
                    }
                    replace_object(&response)
                }
                Err(error) => {
                    summary.failures.insert(file.name, error.to_string().into());
                    continue;
                }
            }
        };
        if dry {
            println!("{}", file.path.display());
        } else {
            jobs.push((file, conditions));
        }
    }
    if dry {
        return Ok(());
    }
    // Bulk upload's parallel-upload-count controls files. Multipart parts run
    // sequentially within each file so the transfer uses one worker pool.
    let workers = if flag(values, "disable_parallel_uploads") {
        1
    } else {
        get(values, "parallel_upload_count")
            .and_then(|value| value.parse().ok())
            .unwrap_or(10)
    };
    summary.execute(client, bucket, &options, &jobs, workers)?;
    summary.render(format, None)
}

pub(super) fn validate_overwrite(values: &Values) -> Result<()> {
    if flag(values, "overwrite") && flag(values, "no_overwrite") {
        return Err(
            "UsageError: The options --overwrite and --no-overwrite cannot be used together."
                .into(),
        );
    }
    Ok(())
}

fn source_directory(values: &Values) -> Result<PathBuf> {
    let source = get(values, "src_dir").unwrap();
    let directory = roci_cli_engine::config::expand(source)?;
    if !directory.is_dir() {
        let reason = if directory.exists() {
            "does not have read permissions"
        } else {
            "does not exist"
        };
        return Err(format!(
            "UsageError: The specified --src-dir {source} (expanded to: {}) {reason}",
            directory.display()
        )
        .into());
    }
    Ok(directory)
}

fn local_files(
    root: &Path,
    filter: &Filter,
    prefix: &str,
    follow: bool,
    empty_directories: bool,
) -> Result<Vec<LocalFile>> {
    fn walk(
        root: &Path,
        directory: &Path,
        follow: bool,
        empty_directories: bool,
        ancestors: &mut HashSet<PathBuf>,
        files: &mut Vec<(PathBuf, bool)>,
    ) -> Result<()> {
        let identity = fs::canonicalize(directory)?;
        if !ancestors.insert(identity.clone()) {
            return Ok(());
        }
        let mut entries = fs::read_dir(directory)?.collect::<std::io::Result<Vec<_>>>()?;
        if empty_directories && entries.is_empty() && directory != root {
            files.push((directory.into(), true));
        }
        entries.sort_by_key(|entry| entry.file_name());
        let mut subdirectories = Vec::new();
        for entry in entries {
            let kind = entry.file_type()?;
            let path = entry.path();
            let kind = if kind.is_symlink() {
                if !follow {
                    continue;
                }
                match fs::metadata(&path) {
                    Ok(metadata) => metadata.file_type(),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(error) => return Err(error.into()),
                }
            } else {
                kind
            };
            if kind.is_dir() {
                subdirectories.push(path);
            } else if kind.is_file() {
                files.push((path, false));
            }
        }
        for subdirectory in subdirectories {
            walk(
                root,
                &subdirectory,
                follow,
                empty_directories,
                ancestors,
                files,
            )?;
        }
        ancestors.remove(&identity);
        Ok(())
    }
    let mut entries = Vec::new();
    walk(
        root,
        root,
        follow,
        empty_directories,
        &mut HashSet::new(),
        &mut entries,
    )?;
    let mut files = Vec::new();
    for (path, directory_marker) in entries {
        let mut relative = object_path(root, &path)?;
        if directory_marker {
            relative.push('/');
        }
        let name = format!("{prefix}{relative}");
        let selected = if empty_directories {
            filter.allows(&name, Some(prefix))
        } else {
            filter.allows(&relative, None)
        };
        if selected {
            files.push(LocalFile {
                path,
                name,
                directory_marker,
            });
        }
    }
    Ok(files)
}

pub(super) fn object_path(root: &Path, path: &Path) -> Result<String> {
    path.strip_prefix(root)?
        .components()
        .map(|component| {
            component
                .as_os_str()
                .to_str()
                .ok_or_else(|| "Object Storage cannot represent a non-UTF-8 path".into())
        })
        .collect::<Result<Vec<_>>>()
        .map(|components| components.join("/"))
}

fn head(client: &TransferClient<'_>, target: &str) -> Result<ureq::Response> {
    client.send(
        "HEAD",
        "head_object",
        target,
        &Headers::new(),
        None,
        Body::Empty,
        Some(404),
    )
}

fn new_object() -> Headers {
    [("if-none-match".into(), "*".into())].into()
}

fn replace_object(response: &ureq::Response) -> Headers {
    response
        .header("etag")
        .map(|value| [("if-match".into(), value.into())].into())
        .unwrap_or_default()
}

#[derive(Default)]
struct UploadResult {
    uploaded: BTreeMap<String, Value>,
    failures: BTreeMap<String, Value>,
    skipped: Vec<String>,
}

impl UploadResult {
    fn execute(
        &mut self,
        client: &TransferClient<'_>,
        bucket: &str,
        options: &UploadOptions<'_>,
        jobs: &[(LocalFile, Headers)],
        workers: usize,
    ) -> Result<()> {
        let mut values = options.values.clone();
        values.insert("disable_parallel_uploads".into(), vec!["true".into()]);
        let options = UploadOptions {
            values: &values,
            key: options.key.clone(),
            metadata: options.metadata.clone(),
        };
        let outcomes = parallel_map(jobs, workers, |(file, conditions)| {
            let run = || -> Result<_> {
                let target = object_target(bucket, "o", &file.name);
                if file.directory_marker {
                    let response = client.send(
                        "PUT",
                        "put_object",
                        &target,
                        &options.single_headers(&file.path, conditions.clone()),
                        options.key.as_ref(),
                        Body::Bytes(&[]),
                        None,
                    )?;
                    return Ok((true, display_headers(&response, BULK_PUT_HEADERS)));
                }
                let (source, length) = open_file(&file.path)?;
                let plan = multipart::MultipartPlan::from_values(options.values, length, 128)?;
                let size = plan.part_size();
                let (response, checksum) = if !flag(options.values, "no_multipart") && length > size
                {
                    multipart::put_file(
                        client,
                        bucket,
                        &file.name,
                        &file.path,
                        &source,
                        plan,
                        &options,
                        conditions.clone(),
                        false,
                    )?
                } else {
                    let response = put_single(
                        client,
                        &target,
                        &options,
                        &file.path,
                        &source,
                        length,
                        conditions.clone(),
                    )?;
                    let checksum = flag(options.values, "verify_checksum")
                        .then(|| file_md5(&source, length))
                        .transpose()?;
                    (response, checksum)
                };
                let mut info = display_headers(&response, BULK_PUT_HEADERS);
                let mut verified = true;
                if let Some(checksum) = checksum {
                    let server = response
                        .header("opc-content-md5")
                        .or_else(|| response.header("opc-multipart-md5"));
                    verified = server == Some(&checksum);
                    let result = if verified {
                        "matches"
                    } else {
                        "does not match"
                    };
                    info["verify-md5-checksum"] =
                        format!("md5 checksum {result} [Local: {checksum}]").into();
                }
                Ok((verified, info))
            };
            run().map_err(|error| error.to_string())
        })?;
        for ((file, _), outcome) in jobs.iter().zip(outcomes) {
            eprintln!("Uploaded {}", file.name);
            println!();
            match outcome {
                Ok((true, info)) => {
                    self.uploaded.insert(file.name.clone(), info);
                }
                Ok((false, info)) => {
                    self.failures.insert(file.name.clone(), info);
                }
                Err(error) => {
                    self.failures.insert(file.name.clone(), error.into());
                }
            }
        }
        Ok(())
    }

    fn render(self, format: &Format, deletion: Option<Deletion>) -> Result<()> {
        let failed = !self.failures.is_empty()
            || deletion
                .as_ref()
                .is_some_and(|result| !result.failures.is_empty());
        let document = if format.table {
            let mut rows = Vec::new();
            for (name, info) in self.uploaded {
                let mut row = json!({"action":"Uploaded","name":name,"type":"file"});
                // Every successful upload records a JSON object of response headers.
                row.as_object_mut()
                    .unwrap()
                    .extend(info.as_object().expect("upload response headers").clone());
                rows.push(row);
            }
            rows.extend(self.failures.into_iter().map(|(name, error)| json!({"action":"Failed","name":name,"type":"file","error-message":error})));
            rows.extend(
                self.skipped
                    .into_iter()
                    .map(|name| json!({"action":"Skipped","name":name,"type":"file"})),
            );
            if let Some(deletion) = deletion {
                rows.extend(deletion.rows(false));
            }
            Value::Array(rows)
        } else {
            let mut document = json!({"uploaded-objects":self.uploaded,"upload-failures":self.failures,"skipped-objects":self.skipped});
            if let Some(deletion) = deletion {
                document["deleted-objects"] = json!(deletion.deleted);
                document["delete-failures"] = json!(deletion.failures);
            }
            document
        };
        render(document, format)?;
        if failed {
            Err(roci_cli_engine::output::SilentError.into())
        } else {
            Ok(())
        }
    }
}

const BULK_PUT_HEADERS: &[&str] = &[
    "etag",
    "last-modified",
    "opc-content-md5",
    "opc-multipart-md5",
];

pub(super) fn sync_upload(
    client: &TransferClient<'_>,
    bucket: &str,
    values: &Values,
    format: &Format,
) -> Result<()> {
    let filter = Filter::new(values)?;
    let root = source_directory(values)?;
    let (options, workers) = UploadOptions::new(values)
        .and_then(|options| operation_workers(values).map(|workers| (options, workers)))?;
    let prefix = get(values, "prefix");
    let dry = flag(values, "dry_run");
    let delete = flag(values, "delete");
    client.send(
        "GET",
        "get_bucket",
        bucket,
        &Headers::new(),
        None,
        Body::Empty,
        None,
    )?;

    let files = local_files(
        &root,
        &filter,
        prefix.unwrap_or_default(),
        !flag(values, "no_follow_symlinks"),
        true,
    )?;
    let mut summary = UploadResult::default();
    let mut jobs = Vec::new();
    let mut present = HashSet::new();
    let mut dry_skipped = Vec::new();
    for file in files {
        if delete {
            present.insert(file.name.clone());
        }
        match sync_conditions(client, bucket, &file) {
            Ok(Some(conditions)) if !dry => jobs.push((file, conditions)),
            Ok(Some(_)) => println!("Uploading file: {}", display_source(&file)),
            Ok(None) if dry => dry_skipped.push(display_source(&file)),
            Ok(None) => summary.skipped.push(file.name),
            Err(error) => {
                summary.failures.insert(file.name, error.to_string().into());
            }
        }
    }
    for path in dry_skipped {
        println!("Skipping file: {path}");
    }
    summary.execute(client, bucket, &options, &jobs, workers)?;
    // Only mirror deletions after the source has been read and copied
    // successfully, and only from a complete remote listing: the
    // plan collects extras across every page and releases them
    // solely when each prerequisite held.
    let mut plan = SyncDeletionPlan::new(delete, dry, summary.failures.len());
    if plan.may_collect_extras() {
        let listing = Listing {
            client,
            bucket,
            prefix,
            delimiter: None,
            versioned: false,
            exact_name: None,
            fields: "name",
        };
        let mut cursor = ListingCursor::new();
        loop {
            let (objects, next) = listing.page(cursor.current())?;
            for object in &objects {
                plan.consider_remote_extra(&object.name, prefix, &filter, &present);
            }
            match cursor.advance(next) {
                Ok(true) => continue,
                Ok(false) => break,
                Err(error) => return Err(error),
            }
        }
        plan.complete_listing();
    }
    let deletion = match plan.finish() {
        SyncDeletionOutcome::Planned(names) => {
            for name in names {
                println!("Deleting object: {name}");
            }
            Some(Deletion::default())
        }
        SyncDeletionOutcome::Applied(names) => {
            let mut deletion = Deletion::default();
            let jobs: Vec<_> = names.into_iter().map(|name| (name, None)).collect();
            deletion.delete(client, bucket, &jobs, workers)?;
            Some(deletion)
        }
        SyncDeletionOutcome::Suppressed => delete.then(Deletion::default),
    };
    if dry {
        for (name, error) in &summary.failures {
            eprintln!("{name}: {}", error.as_str().unwrap_or_default());
        }
        if summary.failures.is_empty() {
            Ok(())
        } else {
            Err(roci_cli_engine::output::SilentError.into())
        }
    } else {
        summary.render(format, deletion)
    }
}

fn display_source(file: &LocalFile) -> String {
    let mut path = file.path.display().to_string();
    if file.directory_marker {
        path.push('/');
    }
    path
}

fn sync_conditions(
    client: &TransferClient<'_>,
    bucket: &str,
    file: &LocalFile,
) -> Result<Option<Headers>> {
    let response = head(client, &object_target(bucket, "o", &file.name))?;
    if response.status() == 404 {
        return Ok(Some(new_object()));
    }
    if file.directory_marker {
        return Ok(None);
    }
    let local = fs::metadata(&file.path)?;
    let remote_size = response
        .header("content-length")
        .and_then(|value| value.parse().ok());
    let remote_time = response
        .header("last-modified")
        .and_then(|value| httpdate::parse_http_date(value).ok());
    Ok(requires_sync(
        local.len(),
        local.modified().ok(),
        remote_size,
        remote_time,
        true,
    )
    .then(|| replace_object(&response)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_upload_rejects_an_invalid_worker_count_before_transport() {
        let root = tempfile::tempdir().unwrap();
        let values = Values::from([
            ("src_dir".into(), vec![root.path().display().to_string()]),
            ("parallel_operations_count".into(), vec!["0".into()]),
        ]);
        let client = super::super::super::tests::client("http://127.0.0.1:1".parse().unwrap());
        let error = sync_upload(&client, "/bucket", &values, &Format::default()).unwrap_err();
        assert_eq!(
            error.to_string(),
            "ValueError: max_workers must be greater than 0"
        );
    }

    #[test]
    fn source_paths_must_exist_and_remain_relative_to_the_root() {
        let root = tempfile::tempdir().unwrap();
        let missing = root.path().join("removed");
        let filter = Filter::new(&Values::new()).unwrap();
        assert!(local_files(&missing, &filter, "", true, false).is_err());
        assert!(object_path(&missing, root.path()).is_err());
    }
}
