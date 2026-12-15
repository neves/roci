use crate::{download::CustomerKey, output::Format, parameters::Values, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use md5::{Digest, Md5};
use serde_json::{Map, Value};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Read},
    path::Path,
};

pub(super) mod bulk;
mod multipart;
pub(super) use bulk::delete;
pub(super) use multipart::resume_put;

pub(super) type Headers = BTreeMap<String, String>;

pub(super) enum Body<'a> {
    Empty,
    Bytes(&'a [u8]),
    Json(&'a [u8]),
    File(&'a File, u64, u64),
}

impl<'a> Body<'a> {
    pub(super) fn signing_bytes(&self) -> Option<&'a [u8]> {
        match self {
            Self::Json(bytes) => Some(bytes),
            _ => None,
        }
    }

    pub(super) fn send(
        &self,
        request: ureq::Request,
    ) -> std::result::Result<ureq::Response, Box<ureq::Error>> {
        match self {
            Self::Empty => request.call(),
            Self::Bytes(bytes) | Self::Json(bytes) => request.send_bytes(bytes),
            Self::File(file, offset, length) => {
                let request = request.set("content-length", &length.to_string());
                if *length == 0 {
                    request.send_bytes(&[])
                } else {
                    request.send(RangeReader {
                        file,
                        offset: *offset,
                        remaining: *length,
                    })
                }
            }
        }
        .map_err(Box::new)
    }
}

pub(super) fn get<'a>(values: &'a Values, name: &str) -> Option<&'a str> {
    values.get(name).map(|value| value[0].as_str())
}

pub(super) fn flag(values: &Values, name: &str) -> bool {
    get(values, name) == Some("true")
}

pub(super) fn render(value: Value, format: &Format) -> Result<()> {
    crate::output::write_document(&mut io::stdout().lock(), value, format)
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
    if path == Path::new("-") && flag(values, "no_multipart") {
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
    if path == Path::new("-") {
        let response = multipart::put_stdin(client, bucket, name, &options, conditions)?;
        render(display_headers(&response, PUT_HEADERS), format)?;
        return if flag(values, "verify_checksum") {
            Err(crate::output::StdoutError("Cannot open file to generate hash".into()).into())
        } else {
            Ok(())
        };
    }
    let (file, length) = open_file(path)?;
    let part_size = multipart::part_size(values, length, 128)?;
    let (response, md5) = if multipart::use_multipart(values, length, part_size) {
        multipart::put_file(
            client, bucket, name, path, &file, length, part_size, &options, conditions, true,
        )?
    } else {
        if values.contains_key("parallel_upload_count") {
            eprintln!("Warning: File is being uploaded as a single part so --parallel-upload-count will be ignored.");
        }
        let response = put_single(client, &target, &options, path, &file, length, conditions)?;
        let md5 = if flag(values, "verify_checksum") {
            Some(file_md5(&file, length)?)
        } else {
            None
        };
        (response, md5)
    };
    render(display_headers(&response, PUT_HEADERS), format)?;
    if let Some(md5) = md5 {
        verify_md5(&response, &md5)?;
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
    let mut headers = options.single_headers(path, conditions);
    if let Some(algorithm) = get(options.values, "opc_checksum_algorithm") {
        if !CHECKSUM_HEADERS
            .iter()
            .any(|name| headers.contains_key(*name))
        {
            checksum_header(
                algorithm,
                &mut RangeReader {
                    file,
                    offset: 0,
                    remaining: length,
                },
                &mut headers,
            )?;
        }
    }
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

fn open_file(path: &Path) -> Result<(File, u64)> {
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(format!(
            "Error: Invalid value for '--file': File '{}' is a directory.",
            path.display()
        )
        .into());
    }
    Ok((file, metadata.len()))
}

fn file_md5(file: &File, length: u64) -> Result<String> {
    let mut digest = Md5::new();
    io::copy(
        &mut RangeReader {
            file,
            offset: 0,
            remaining: length,
        },
        &mut digest,
    )?;
    Ok(STANDARD.encode(digest.finalize()))
}

struct RangeReader<'a> {
    file: &'a File,
    offset: u64,
    remaining: u64,
}

impl Read for RangeReader<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let length = self.remaining.min(buffer.len() as u64) as usize;
        if length == 0 {
            return Ok(0);
        }
        #[cfg(unix)]
        let count =
            std::os::unix::fs::FileExt::read_at(self.file, &mut buffer[..length], self.offset)?;
        #[cfg(windows)]
        let count = std::os::windows::fs::FileExt::seek_read(
            self.file,
            &mut buffer[..length],
            self.offset,
        )?;
        if count == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "upload source shrank during transfer",
            ));
        }
        self.remaining -= count as u64;
        self.offset += count as u64;
        Ok(count)
    }
}

fn checksum_header(
    algorithm: &str,
    reader: &mut dyn Read,
    headers: &mut Headers,
) -> io::Result<()> {
    use ring::digest::{Context, SHA256, SHA384};
    let mut buffer = [0u8; 32 * 1024];
    let (header, digest) = match algorithm.to_ascii_uppercase().as_str() {
        "SHA256" | "SHA384" => {
            let sha256 = algorithm.eq_ignore_ascii_case("SHA256");
            let (header, algo) = if sha256 {
                ("opc-content-sha256", &SHA256)
            } else {
                ("opc-content-sha384", &SHA384)
            };
            let mut digest = Context::new(algo);
            loop {
                let size = reader.read(&mut buffer)?;
                if size == 0 {
                    break;
                }
                digest.update(&buffer[..size]);
            }
            (header, STANDARD.encode(digest.finish().as_ref()))
        }
        "CRC32C" => {
            let table: [u32; 256] = std::array::from_fn(|index| {
                (0..8).fold(index as u32, |crc, _| {
                    (crc >> 1) ^ (0x82F63B78 & 0u32.wrapping_sub(crc & 1))
                })
            });
            let mut crc = u32::MAX;
            loop {
                let size = reader.read(&mut buffer)?;
                if size == 0 {
                    break;
                }
                for &byte in &buffer[..size] {
                    crc = (crc >> 8) ^ table[((crc as u8) ^ byte) as usize];
                }
            }
            ("opc-content-crc32c", STANDARD.encode((!crc).to_be_bytes()))
        }
        _ => return Ok(()),
    };
    headers.insert(header.into(), digest);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_type_uses_an_explicit_value_or_the_file_extension() {
        let explicit = Values::from([("content_type".into(), vec!["image/webp".into()])]);
        assert_eq!(
            content_type(&explicit, Path::new("x.txt")).as_deref(),
            Some("image/webp")
        );

        let values = Values::from([("content_type".into(), vec!["auto".into()])]);
        for (filename, expected) in [
            ("x.LOG", Some("text/plain")),
            ("x.htm", Some("text/html")),
            ("x.csv", Some("text/csv")),
            ("x.json", Some("application/json")),
            ("x.xml", Some("application/xml")),
            ("x.pdf", Some("application/pdf")),
            ("x.png", Some("image/png")),
            ("x.jpeg", Some("image/jpeg")),
            ("x.gif", Some("image/gif")),
            ("x.zip", Some("application/zip")),
            ("x.unknown", None),
            ("x", None),
        ] {
            assert_eq!(
                content_type(&values, Path::new(filename)).as_deref(),
                expected
            );
        }
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let path = Path::new(std::ffi::OsStr::from_bytes(b"x.\xff"));
            assert_eq!(content_type(&values, path), None);
            assert_eq!(
                object_name(&Values::new(), path).unwrap_err().to_string(),
                "Invalid object name"
            );
        }
    }

    #[test]
    fn range_checksums_match_known_vectors_and_propagate_io_errors() {
        let source = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(source.path(), b"x123456789y").unwrap();
        for (algorithm, header, digest) in [
            (
                "sha256",
                "opc-content-sha256",
                "FeKw08M4keuw8e9gnsQZQgwg4yDOlMZfvIwzEkSOsiU=",
            ),
            (
                "SHA384",
                "opc-content-sha384",
                "60VdVtLBpp3mToMgEfM5PUXz+jHWhC8hr5LS/kacSZ2l4xeYRzNKGEecjR3t6hvj",
            ),
            ("CRC32C", "opc-content-crc32c", "4waSgw=="),
        ] {
            let range = |remaining| RangeReader {
                file: source.as_file(),
                offset: 1,
                remaining,
            };
            let mut headers = Headers::new();
            checksum_header(algorithm, &mut range(9), &mut headers).unwrap();
            assert_eq!(headers[header], digest);
            let error =
                checksum_header(algorithm, &mut range(11), &mut Headers::new()).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
        }
        let mut headers = Headers::new();
        checksum_header("unsupported", &mut io::empty(), &mut headers).unwrap();
        assert!(headers.is_empty());
        assert_eq!(
            file_md5(source.as_file(), 12)
                .unwrap_err()
                .downcast::<io::Error>()
                .unwrap()
                .kind(),
            io::ErrorKind::UnexpectedEof
        );

        let write_only = File::create(source.path()).unwrap();
        let mut reader = RangeReader {
            file: &write_only,
            offset: 0,
            remaining: 1,
        };
        assert!(reader.read(&mut [0]).is_err());
    }

    #[test]
    fn an_unrecognized_checksum_algorithm_leaves_the_body_and_headers_alone() {
        let mut body = io::Cursor::new(b"payload");
        let mut headers = Headers::from([("content-type".into(), "text/plain".into())]);
        checksum_header("unsupported", &mut body, &mut headers).unwrap();
        assert_eq!(body.position(), 0);
        assert_eq!(
            headers,
            Headers::from([("content-type".into(), "text/plain".into())])
        );
    }

    #[test]
    fn a_truncated_single_upload_fails_before_sending_its_checksum() {
        use crate::object_storage::transfer_tests::client;

        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let client = client(format!("http://{}", server.server_addr()).parse().unwrap());
        let file = tempfile::tempfile().unwrap();
        let values = Values::from([("opc_checksum_algorithm".into(), vec!["SHA256".into()])]);
        let options = UploadOptions::new(&values).unwrap();
        let error = put_single(
            &client,
            "/object",
            &options,
            Path::new("object"),
            &file,
            1,
            Headers::new(),
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "upload source shrank during transfer");
        assert!(server.try_recv().unwrap().is_none());
    }

    #[test]
    fn upload_options_report_invalid_metadata_and_encryption_keys() {
        let invalid_json = Values::from([("metadata".into(), vec!["{".into()])]);
        assert!(UploadOptions::new(&invalid_json).is_err());

        let key = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(key.path(), b"invalid base64!").unwrap();
        let values = Values::from([(
            "encryption_key_file".into(),
            vec![key.path().to_str().unwrap().into()],
        )]);
        assert_eq!(
            UploadOptions::new(&values).err().unwrap().to_string(),
            "invalid base64 customer encryption key"
        );
    }
}
