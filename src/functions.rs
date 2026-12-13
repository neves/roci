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
