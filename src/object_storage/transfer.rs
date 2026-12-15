use crate::{download::CustomerKey, output::Format, parameters::Values, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use md5::{Digest, Md5};
use serde_json::{Map, Value};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
};

pub(super) type Headers = BTreeMap<String, String>;

pub(super) enum Body<'a> {
    Empty,
    File(&'a File, u64, u64),
}

impl Body<'_> {
    pub(super) fn send(&self, request: ureq::Request) -> Result<ureq::Response> {
        match self {
            Self::Empty => Ok(request.call()?),
            Self::File(mut file, offset, length) => {
                file.seek(SeekFrom::Start(*offset))?;
                let request = request.set("content-length", &length.to_string());
                if *length == 0 {
                    Ok(request.send_bytes(&[])?)
                } else {
                    Ok(request.send(file.take(*length))?)
                }
            }
        }
    }
}

pub(super) fn get<'a>(values: &'a Values, name: &str) -> Option<&'a str> {
    values.get(name).map(|value| value[0].as_str())
}

pub(super) fn flag(values: &Values, name: &str) -> bool {
    get(values, name) == Some("true")
}

pub(super) fn render(value: Value, format: &Format) -> Result<()> {
    crate::output::write_envelope(&mut io::stdout().lock(), value, format)
}

const PUT_HEADERS: &[&str] = &[
    "etag",
    "opc-content-md5",
    "last-modified",
    "opc-multipart-md5",
    "opc-content-crc32c",
    "opc-content-sha256",
    "opc-content-sha384",
    "opc-multipart-sha256",
    "opc-multipart-sha384",
];

fn display_headers(response: &ureq::Response, names: &[&str]) -> Value {
    Value::Object(
        names
            .iter()
            .filter_map(|name| {
                response
                    .header(name)
                    .map(|value| ((*name).to_owned(), value.into()))
            })
            .collect(),
    )
}

pub(super) fn object_name<'a>(values: &'a Values, file: &'a Path) -> Result<&'a str> {
    if let Some(name) = get(values, "name").filter(|name| !name.is_empty()) {
        return Ok(name);
    }
    if file == Path::new("-") {
        return Err(
            "UsageError: Option \"--name\" must be provided when reading object from stdin".into(),
        );
    }
    file.file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "Invalid object name".into())
}

pub(super) fn upload_options(values: &Values) -> Result<()> {
    if values.contains_key("parallel_upload_count") {
        for option in ["disable_parallel_uploads", "no_multipart"] {
            if flag(values, option) {
                return Err(format!("UsageError: The option --parallel-upload-count is not applicable when using the --{} flag.", option.replace('_', "-")).into());
            }
        }
    }
    Ok(())
}

fn supplied_headers(values: &Values, names: &[&str]) -> Headers {
    names
        .iter()
        .filter_map(|name| {
            get(values, &name.replace('-', "_")).map(|value| ((*name).to_owned(), value.to_owned()))
        })
        .collect()
}

fn content_type(values: &Values, path: &Path) -> Option<String> {
    let value = get(values, "content_type")?;
    if value != "auto" {
        return Some(value.into());
    }
    let kind = match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "txt" | "log" => "text/plain",
        "html" | "htm" => "text/html",
        "csv" => "text/csv",
        "json" => "application/json",
        "xml" => "application/xml",
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "zip" => "application/zip",
        _ => return None,
    };
    Some(kind.into())
}

const CONTENT_HEADERS: &[&str] = &[
    "content-language",
    "content-encoding",
    "content-disposition",
    "cache-control",
    "storage-tier",
];
const CHECKSUM_HEADERS: &[&str] = &[
    "opc-content-crc32c",
    "opc-content-sha256",
    "opc-content-sha384",
];

pub(super) struct UploadOptions<'a> {
    values: &'a Values,
    key: Option<CustomerKey>,
    metadata: Map<String, Value>,
}

impl<'a> UploadOptions<'a> {
    pub(super) fn new(values: &'a Values) -> Result<Self> {
        let metadata = get(values, "metadata")
            .map(|value| {
                crate::input::json("metadata", value).map_err(|error| match error {
                    crate::parameters::Failure::Missing(message)
                    | crate::parameters::Failure::Usage(message) => message,
                })
            })
            .transpose()?
            .and_then(|value| value.as_object().cloned())
            .unwrap_or_default();
        let key = get(values, "encryption_key_file")
            .map(CustomerKey::load)
            .transpose()?;
        Ok(Self {
            values,
            key,
            metadata,
        })
    }

    fn single_headers(&self, path: &Path, conditions: Headers) -> Headers {
        let mut headers = conditions;
        headers.extend(supplied_headers(self.values, CONTENT_HEADERS));
        headers.extend(supplied_headers(self.values, CHECKSUM_HEADERS));
        headers.extend(supplied_headers(
            self.values,
            &[
                "content-md5",
                "opc-checksum-algorithm",
                "opc-sse-kms-key-id",
            ],
        ));
        headers.insert(
            "content-type".into(),
            content_type(self.values, path).unwrap_or_else(|| "application/octet-stream".into()),
        );
        headers.extend(
            self.metadata
                .iter()
                .map(|(key, value)| (format!("opc-meta-{key}"), metadata_text(value))),
        );
        headers
    }
}

fn metadata_text(value: &Value) -> String {
    value
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| value.to_string())
}

pub(super) fn put(
    client: &super::TransferClient<'_>,
    bucket: &str,
    values: &Values,
    format: &Format,
) -> Result<()> {
    upload_options(values)?;
    let path = Path::new(get(values, "file").unwrap());
    let name = object_name(values, path)?;
    if path == Path::new("-") {
        return Err(
            "UsageError: The --no-multipart flag is not valid when taking input from STDIN.".into(),
        );
    }
    let target = super::object_target(bucket, "o", name);
    let mut conditions = supplied_headers(values, &["if-match"]);
    if !flag(values, "force") {
        let response = client.send(
            "HEAD",
            "head_object",
            &target,
            &conditions,
            None,
            Body::Empty,
            Some(404),
        )?;
        if response.status() == 404 {
            conditions.insert("if-none-match".into(), "*".into());
        } else {
            if flag(values, "no_overwrite") {
                eprintln!("The object already exists and was not overwritten");
                return Ok(());
            }
            if !crate::confirm(
                "WARNING: This object already exists. Are you sure you want to overwrite it?",
            ) {
                return Err("Abort: ".into());
            }
            if let Some(etag) = response.header("etag") {
                conditions
                    .entry("if-match".into())
                    .or_insert_with(|| etag.to_owned());
            }
        }
    }
    let options = UploadOptions::new(values)?;
    let file = File::open(path)?;
    let info = file.metadata()?;
    if !info.is_file() {
        return Err(format!(
            "Error: Invalid value for '--file': File '{}' is a directory.",
            path.display()
        )
        .into());
    }
    if values.contains_key("parallel_upload_count") {
        eprintln!("Warning: File is being uploaded as a single part so --parallel-upload-count will be ignored.");
    }
    let response = put_single(
        client,
        &target,
        &options,
        path,
        &file,
        info.len(),
        conditions,
    )?;
    render(display_headers(&response, PUT_HEADERS), format)?;
    if flag(values, "verify_checksum") {
        let mut reader = &file;
        reader.seek(SeekFrom::Start(0))?;
        let mut checksum = Md5::new();
        io::copy(&mut reader, &mut checksum)?;
        let local = STANDARD.encode(checksum.finalize());
        verify_md5(&response, &local)?;
    }
    Ok(())
}

pub(super) fn put_single(
    client: &super::TransferClient<'_>,
    target: &str,
    options: &UploadOptions<'_>,
    path: &Path,
    file: &File,
    length: u64,
    conditions: Headers,
) -> Result<ureq::Response> {
    let headers = options.single_headers(path, conditions);
    let response = client.send(
        "PUT",
        "put_object",
        target,
        &headers,
        options.key.as_ref(),
        Body::File(file, 0, length),
        None,
    );
    if length > 0 {
        eprintln!("Uploading object");
    }
    response
}

fn verify_md5(response: &ureq::Response, local: &str) -> Result<()> {
    let matches = response
        .header("opc-content-md5")
        .or_else(|| response.header("opc-multipart-md5"))
        == Some(local);
    if !matches {
        return Err(format!("md5 checksum does not match [Local: {local}]").into());
    }
    eprintln!("md5 checksum matches [Local: {local}]");
    Ok(())
}
