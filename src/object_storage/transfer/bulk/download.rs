use super::*;
use crate::download::CustomerKey;
use cap_std::{ambient_authority, fs::Dir};
use std::{
    fs, io,
    io::{Read, Write},
    path::{Path, PathBuf},
};

const DOWNLOAD_FIELDS: &str = "name,size,timeModified,archivalState";
const MIB: u64 = 1024 * 1024;

pub(in crate::object_storage) fn download(
    client: &TransferClient<'_>,
    bucket: &str,
    values: &Values,
    format: &Format,
) -> Result<()> {
    let filter = Filter::new(values)?;
    upload::validate_overwrite(values)?;
    let dry = flag(values, "dry_run");
    let no_overwrite = flag(values, "no_overwrite");
    let mut overwrite = flag(values, "overwrite");
    let options = DownloadOptions::new(values)?;
    let root = Destination::new(get(values, "download_dir").unwrap(), dry)?;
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
            overwrite = crate::confirm(
                "You are downloading more than 1000 objects, do you want to overwrite all?",
            );
        }
        let mut jobs = Vec::new();
        for object in objects {
            let relative = object.name.strip_prefix('/').unwrap_or(&object.name);
            if !filter.allows(relative, listing.prefix) {
                continue;
            }
            let (path, state) = match root.inspect(relative) {
                Ok(path) => path,
                Err(error) => {
                    summary.failures.insert(object.name, error.to_string());
                    continue;
                }
            };
            if state.as_ref().is_some_and(|state| state.is_dir())
                || (state.is_some() && no_overwrite)
            {
                summary.skipped.push(object.name);
                continue;
            }
            if !destinations.insert(path.clone()) {
                summary.failures.insert(
                    object.name,
                    "Multiple objects map to the same local path".into(),
                );
                continue;
            }
            if dry {
                println!("{}", object.name);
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
                replace: state.is_some() || overwrite,
            });
        }
        summary.execute(client, bucket, &options, &root, &jobs)?;
        if !next_cursor(&mut cursor, &mut seen, next)? {
            break;
        }
    }
    summary.finish(format, dry, None)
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
        let expanded = crate::config::expand(path)?;
        let open = || {
            if fs::symlink_metadata(&expanded)?.is_symlink() {
                return Err(io::Error::other("destination directory is a symlink"));
            }
            Dir::open_ambient_dir(&expanded, ambient_authority())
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
            if part.is_empty()
                || matches!(part, "." | "..")
                || part.contains(['\\', ':', '\0'])
                || (cfg!(windows) && part.ends_with([' ', '.']))
            {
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
        write: impl FnOnce(&mut fs::File) -> Result<()>,
    ) -> Result<()> {
        let dir = self.dir.as_ref().expect("download destination is open");
        let temporary = format!(".roci-download-{}", uuid::Uuid::new_v4());
        let mut file = dir
            .open_with(
                &temporary,
                cap_std::fs::OpenOptions::new().write(true).create_new(true),
            )?
            .into_std();
        let result = write(&mut file);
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
    let mut body = response.into_reader();
    let received = if let Some(size) = expected {
        io::copy(&mut (&mut body).take(size.saturating_add(1)), file)?
    } else {
        io::copy(&mut body, file)?
    };
    if expected.is_some_and(|size| size != received) {
        return Err("Object Storage returned an unexpected download length".into());
    }
    Ok(())
}

struct DownloadJob {
    object: ListedObject,
    path: PathBuf,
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
            root.save(job, |file| options.transfer(client, bucket, job, file))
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

    fn finish(self, format: &Format, dry: bool, deleted: Option<Vec<PathBuf>>) -> Result<()> {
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
                if let Some(deleted) = deleted {
                    rows.extend(
                        deleted
                            .into_iter()
                            .map(|name| json!({"action":"Deleted","name":name,"type":"file"})),
                    );
                }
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
            Err(crate::output::SilentError.into())
        } else {
            Ok(())
        }
    }
}
