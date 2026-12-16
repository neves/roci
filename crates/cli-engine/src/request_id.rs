//! Request ID propagation is opt-in and persists across CLI invocations.
use std::{env, fs, io::Write, path::PathBuf};

pub fn fresh() -> String {
    uuid::Uuid::new_v4()
        .simple()
        .to_string()
        .to_ascii_uppercase()
}

fn stored(path: &std::path::Path, field: &str) -> Option<String> {
    fs::read_to_string(path).ok()?.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        (key.trim() == field && !value.trim().is_empty()).then(|| value.trim().to_owned())
    })
}

fn normalized(raw: &str) -> String {
    let mut parts = raw.split('/');
    let prefix = parts.next().unwrap();
    let stack = parts
        .next()
        .filter(|v| !v.is_empty())
        .map_or_else(fresh, str::to_owned);
    format!("{prefix}/{stack}")
}

pub fn propagated(setting: Option<&str>, requested: Option<String>) -> Option<String> {
    let state = std::path::Path::new("propagation.txt");
    if let Some(value) = setting {
        // Replace the directory entry instead of following an existing symlink.
        let result = tempfile::NamedTempFile::new_in(".").and_then(|mut file| {
            write!(file, "PROPAGATION_ENABLED:{value}")
                .and_then(|_| file.persist(state).map(drop).map_err(Into::into))
        });
        if let Err(error) = result {
            println!("Error occurred while writing to file propagation.txt: {error}");
        }
    }
    let saved = stored(state, "PROPAGATION_ENABLED");
    if !setting
        .or(saved.as_deref())
        .is_some_and(|v| v.eq_ignore_ascii_case("true"))
    {
        return None;
    }
    let path = env::var_os("OCI_PYSDK_PROPAGATION_REQUEST_ID_FILE")
        .map(PathBuf::from)
        .or_else(|| crate::config::expand("~/.oci/sdk_propagation.txt").ok());
    if let Some(existing) = path
        .as_ref()
        .and_then(|file| stored(file, "PROPAGATION_REQUEST_ID"))
    {
        return Some(normalized(&existing));
    }
    let id = normalized(&requested.filter(|s| !s.is_empty()).unwrap_or_else(fresh));
    if let Some(file) = path.filter(|file| file.file_name().is_some()) {
        let _ = fs::create_dir_all(file.parent().unwrap())
            .and_then(|_| fs::File::create_new(file))
            .and_then(|mut file| write!(file, "PROPAGATION_REQUEST_ID:{id}"));
    }
    Some(id)
}
