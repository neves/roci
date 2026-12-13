use crate::parameters::Values;
use serde_json::{json, Value};

const OBJECT_FIELDS: [(&str, &str); 4] = [
    ("bucketName", "bucket_name"),
    ("namespace", "namespace"),
    ("objectName", "object_name"),
    ("objectVersionId", "object_version_id"),
];

pub fn prepare(path: &str, args: &mut Values) -> Result<(), String> {
    let source = match path {
        "fn function update archive-function" => archive_update(args)?,
        "fn function update container-function" => {
            let mut source = json!({"sourceType": "CONTAINER_IMAGE"});
            add_fields(
                &mut source,
                args,
                &[("image", "image"), ("imageDigest", "image_digest")],
            );
            source
        }
        _ => {
            if let Some(file) = args
                .get_mut("archive_file")
                .filter(|_| path.starts_with("fn function create "))
            {
                file[0] = crate::body::encode_function_archive(&file[0])?;
            }
            return Ok(());
        }
    };
    args.insert("source_details".into(), vec![source.to_string()]);
    Ok(())
}

fn argument<'a>(args: &'a Values, name: &str) -> Option<&'a str> {
    args.get(name).map(|values| values[0].as_str())
}

fn add_fields(value: &mut Value, args: &Values, fields: &[(&str, &str)]) {
    for &(wire, name) in fields {
        if let Some(text) = argument(args, name) {
            value[wire] = text.into();
        }
    }
}

fn archive_update(args: &Values) -> Result<Value, String> {
    let mut source = json!({"sourceType": "ARCHIVE"});
    if let Some(archive) = archive_source(args)? {
        source["archiveSourceDetails"] = archive;
    }
    if let Some(runtime) = runtime_config(args)? {
        source["runtimeConfig"] = runtime;
    }
    add_fields(&mut source, args, &[("handler", "handler")]);
    Ok(source)
}

fn archive_source(args: &Values) -> Result<Option<Value>, String> {
    let object_options = OBJECT_FIELDS
        .iter()
        .any(|(_, name)| args.contains_key(*name));
    match (argument(args, "archive_file"), object_options) {
        (Some(_), true) => Err("UsageError: Cannot specify --archive-file with Object Storage archive options: --bucket-name, --namespace, --object-name, --object-version-id.".into()),
        (Some(file), false) => Ok(Some(json!({
            "archiveSourceType": "DIRECT_ARCHIVE",
            "archiveFile": crate::body::encode_function_archive(file)?,
        }))),
        (None, true) => {
            if OBJECT_FIELDS[..3].iter().any(|(_, name)| !args.contains_key(*name)) {
                return Err("UsageError: Must specify --bucket-name, --namespace and --object-name together when using Object Storage archive options.".into());
            }
            let mut archive = json!({"archiveSourceType": "OBJECT_STORAGE_ARCHIVE"});
            add_fields(&mut archive, args, &OBJECT_FIELDS);
            Ok(Some(archive))
        }
        (None, false) => Ok(None),
    }
}

fn runtime_config(args: &Values) -> Result<Option<Value>, String> {
    let name = argument(args, "functions_runtime_name");
    let version = argument(args, "functions_runtime_version_id");
    match argument(args, "runtime_config") {
        None if name.is_some() || version.is_some() => Err("UsageError: Must specify --runtime-config when using --functions-runtime-name or --functions-runtime-version-id.".into()),
        None => Ok(None),
        Some("FUNCTION_UPDATE") => {
            let name = name.ok_or("UsageError: Must specify --functions-runtime-name when --runtime-config is FUNCTION_UPDATE.")?;
            Ok(Some(json!({"runtimeConfigType": "FUNCTION_UPDATE", "functionsRuntimeName": name})))
        }
        Some(_) => {
            let version = version.ok_or("UsageError: Must specify --functions-runtime-version-id when --runtime-config is MANUAL.")?;
            let mut config = json!({"runtimeConfigType": "MANUAL", "functionsRuntimeVersionId": version});
            add_fields(&mut config, args, &[("functionsRuntimeName", "functions_runtime_name")]);
            Ok(Some(config))
        }
    }
}

pub struct EndpointCache {
    path: std::path::PathBuf,
    scope: Value,
}

impl EndpointCache {
    pub fn new(config: Option<&str>, mut scope: Value) -> Option<Self> {
        use std::path::{Component, PathBuf};

        let env_config = std::env::var("OCI_CLI_CONFIG_FILE").ok();
        let config = config.or(env_config.as_deref()).unwrap_or("~/.oci/config");
        std::path::absolute(crate::body::expand_file_path(config))
            .ok()
            .map(|path| {
                // The reference normalizes the spelling without resolving symlinks.
                let mut config = PathBuf::new();
                for part in path.components() {
                    match part {
                        Component::ParentDir => {
                            config.pop();
                        }
                        part => config.push(part.as_os_str()),
                    }
                }
                scope["config_file"] = config.to_string_lossy().as_ref().into();
                Self {
                    path: config.with_file_name("functions-invoke-endpoint-cache.json"),
                    scope,
                }
            })
    }

    pub fn apply_defaults(&mut self, region: Option<String>, endpoint: Option<String>) {
        for (key, value) in [("region", region), ("endpoint", endpoint)] {
            if self.scope[key] == "" {
                self.scope[key] = value.unwrap_or_default().into();
            }
        }
    }

    pub fn invalidate(mut self) {
        use std::fmt::Write as _;
        use std::io::Write as _;

        let Ok(input) = std::fs::read(&self.path) else {
            return;
        };
        let Ok(mut cache) = serde_json::from_slice::<Value>(&input) else {
            return;
        };
        if cache["version"] != 1 {
            return;
        }
        let Some(entries) = cache.get_mut("entries").and_then(Value::as_object_mut) else {
            return;
        };

        self.scope.sort_all_objects();
        let data = crate::body::encode(&self.scope);
        let digest = ring::digest::digest(&ring::digest::SHA256, data.as_bytes());
        let mut key = String::with_capacity(64);
        for byte in digest.as_ref() {
            write!(key, "{byte:02x}").expect("write to string");
        }
        if entries.remove(&key).is_none() {
            return;
        }
        cache.sort_all_objects();
        let data = serde_json::to_string_pretty(&cache).expect("serialize endpoint cache");
        let data = crate::body::escape_json(&data);
        let dir = self.path.parent().expect("absolute config directory");
        let _ = tempfile::NamedTempFile::new_in(dir).and_then(|mut output| {
            writeln!(output, "{data}")
                .and_then(|()| output.persist(&self.path).map(drop).map_err(Into::into))
        });
    }
}
