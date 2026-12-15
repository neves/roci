use super::*;
use crate::object_storage::transfer::{
    display_headers, file_md5, multipart, open_file, put_single, upload_options, UploadOptions,
};
use std::{
    fs,
    path::{Path, PathBuf},
};

struct LocalFile {
    path: PathBuf,
    name: String,
}

pub(in crate::object_storage) fn upload(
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
    let files = local_files(&root, &filter, prefix, !flag(values, "no_follow_symlinks"))?;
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
                        || !crate::confirm(&format!(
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
    let directory = crate::config::expand(source)?;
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

fn local_files(root: &Path, filter: &Filter, prefix: &str, follow: bool) -> Result<Vec<LocalFile>> {
    fn walk(
        root: &Path,
        directory: &Path,
        filter: &Filter,
        prefix: &str,
        follow: bool,
        ancestors: &mut HashSet<PathBuf>,
        files: &mut Vec<LocalFile>,
    ) -> Result<()> {
        let identity = fs::canonicalize(directory)?;
        if !ancestors.insert(identity.clone()) {
            return Ok(());
        }
        let mut entries = fs::read_dir(directory)?.collect::<std::io::Result<Vec<_>>>()?;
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
                let relative = object_path(root, &path)?;
                if filter.allows(&relative, None) {
                    files.push(LocalFile {
                        name: format!("{prefix}{relative}"),
                        path,
                    });
                }
            }
        }
        for subdirectory in subdirectories {
            walk(
                root,
                &subdirectory,
                filter,
                prefix,
                follow,
                ancestors,
                files,
            )?;
        }
        ancestors.remove(&identity);
        Ok(())
    }
    let mut files = Vec::new();
    walk(
        root,
        root,
        filter,
        prefix,
        follow,
        &mut HashSet::new(),
        &mut files,
    )?;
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
                let source = open_file(&file.path)?;
                let length = source.metadata()?.len();
                let size = multipart::part_size(options.values, length, 128)?;
                let target = object_target(bucket, "o", &file.name);
                let (response, checksum) = if !flag(options.values, "no_multipart") && length > size
                {
                    multipart::put_file(
                        client,
                        bucket,
                        &file.name,
                        &file.path,
                        &source,
                        length,
                        size,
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
                let mut info = display_headers(
                    &response,
                    &[
                        "etag",
                        "last-modified",
                        "opc-content-md5",
                        "opc-multipart-md5",
                    ],
                );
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
                if let Some(info) = info.as_object() {
                    row.as_object_mut().unwrap().extend(info.clone());
                }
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
            Err(crate::output::SilentError.into())
        } else {
            Ok(())
        }
    }
}
