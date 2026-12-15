pub mod autocomplete;
pub mod bootstrap;

use crate::{parameters::Values, Result};
use md5::{Digest, Md5};
use roci::session::{self, store::valid_profile};
use rsa::{
    pkcs1::DecodeRsaPublicKey,
    pkcs8::{EncodePrivateKey, EncodePublicKey, LineEnding},
    RsaPrivateKey, RsaPublicKey,
};
use std::{
    env, fs,
    io::{self, BufRead, BufReader, IsTerminal, Read, Write},
    path::{Component, Path, PathBuf},
    process::ExitCode,
};
use zeroize::Zeroizing;

const DEFAULT_KEY: &str = "oci_api_key";
const KEY_LABEL: &str = "OCI_API_KEY";
const ABORT: &str = "Aborted!";
const CANCELED: &str = "Config creation canceled.";
const UPLOAD: &str =
    "\n\n    If you haven't already uploaded your API Signing public key through the
    console, follow the instructions on the page linked below in the section
    'How to upload the public key':

        https://docs.cloud.oracle.com/Content/API/Concepts/apisigningkey.htm#How2\n\n";
const WALKTHROUGH: &str =
    "    This command provides a walkthrough of creating a valid CLI config file.

    The following links explain where to find the information required by this
    script:

    User API Signing Key, OCID and Tenancy OCID:

        https://docs.cloud.oracle.com/Content/API/Concepts/apisigningkey.htm#Other

    Region:

        https://docs.cloud.oracle.com/Content/General/Concepts/regions.htm

    General config documentation:

        https://docs.cloud.oracle.com/Content/API/Concepts/sdkconfig.htm\n\n";

#[derive(Debug)]
struct Usage(String);

#[derive(Debug)]
struct OptionUsage(String);

impl std::fmt::Display for OptionUsage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for OptionUsage {}

impl std::fmt::Display for Usage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Usage {}

pub fn run(display: &str, result: Result<()>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            if let Some(usage) = error.downcast_ref::<OptionUsage>() {
                crate::parameters::Failure::Usage(format!(
                    "Usage: oci {display} [OPTIONS]\n\nError: {usage}"
                ))
                .report()
            } else if let Some(usage) = error.downcast_ref::<Usage>() {
                eprintln!(
                    "Usage: oci {display} [OPTIONS]\n\nError: {usage}\n\n{}\n",
                    crate::parameters::TIP
                );
                ExitCode::from(2)
            } else if let Some(error) = error.downcast_ref::<crate::output::StdoutError>() {
                println!("{error}");
                ExitCode::FAILURE
            } else {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        }
    }
}

fn line(text: &str) -> Option<String> {
    print!("{text}");
    let _ = io::stdout().flush();
    let mut value = String::new();
    (io::stdin().read_line(&mut value).ok()? > 0)
        .then(|| value.trim_end_matches(['\r', '\n']).to_owned())
}

fn prompt(question: &str, default: Option<&str>) -> Result<String> {
    let text = match default {
        Some(value) => format!("{question} [{value}]: "),
        None => format!("{question}: "),
    };
    loop {
        let value = line(&text).ok_or(ABORT)?;
        if !value.is_empty() {
            return Ok(value);
        }
        if let Some(value) = default {
            return Ok(value.to_owned());
        }
    }
}

fn confirm(question: &str, default: bool) -> Result<bool> {
    session::confirm(question, default, &mut line).map_err(|_| ABORT.into())
}

fn hidden(text: &'static str) -> Result<Zeroizing<String>> {
    let terminal = io::stdin().is_terminal();
    loop {
        if !terminal {
            eprintln!("Warning: Password input may be echoed.");
        }
        let result = crate::input::secret(text).map(Zeroizing::new);
        match result {
            Ok(value) => {
                if !terminal {
                    eprintln!();
                }
                if !value.is_empty() {
                    return Ok(value);
                }
            }
            Err(_) => {
                println!();
                return Err(ABORT.into());
            }
        }
    }
}

fn passphrase() -> Result<Option<Zeroizing<String>>> {
    loop {
        let first =
            hidden("Enter a passphrase for your private key (\"N/A\" for no passphrase): ")?;
        if first == hidden("Repeat for confirmation: ")? {
            return Ok((first.as_str() != "N/A").then_some(first));
        }
        println!("Error: The two entered values do not match.");
    }
}

fn oci_home() -> Result<PathBuf> {
    let home = env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .ok_or("Home directory is unavailable")?;
    Ok(PathBuf::from(home).join(".oci"))
}

fn expand(path: &str) -> Result<PathBuf> {
    match path.strip_prefix('~') {
        Some("") => Ok(oci_home()?.parent().unwrap().to_owned()),
        Some(tail) if tail.starts_with('/') || (cfg!(windows) && tail.starts_with('\\')) => {
            Ok(oci_home()?.parent().unwrap().join(&tail[1..]))
        }
        _ => Ok(path.into()),
    }
}

fn absolute(path: &Path) -> io::Result<PathBuf> {
    let mut normalized = PathBuf::new();
    for part in std::path::absolute(path)?.components() {
        if part == Component::ParentDir {
            normalized.pop();
        } else {
            normalized.push(part);
        }
    }
    Ok(normalized)
}

fn create_directory(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.recursive(true).create(path)
}

fn stage_file(path: &Path, data: &[u8]) -> Result<tempfile::NamedTempFile> {
    let mut stage = tempfile::NamedTempFile::new_in(
        path.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    )?;
    stage.write_all(data)?;
    Ok(stage)
}

fn publish_file(stage: tempfile::NamedTempFile, path: &Path, replace: bool) -> Result<()> {
    if replace {
        stage.persist(path)?;
    } else {
        stage.persist_noclobber(path)?;
    }
    Ok(())
}

fn private_file(path: &Path, data: &[u8], replace: bool) -> Result<()> {
    publish_file(stage_file(path, data)?, path, replace)
}

fn fingerprint(key: &RsaPublicKey) -> Result<String> {
    Ok(Md5::digest(key.to_public_key_der()?.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(":"))
}

fn private_pem(key: &RsaPrivateKey, pass: Option<&str>) -> Result<Zeroizing<String>> {
    let mut pem = match pass {
        Some(pass) => key.to_pkcs8_encrypted_pem(&mut rand::rngs::OsRng, pass, LineEnding::LF)?,
        None => key.to_pkcs8_pem(LineEnding::LF)?,
    };
    pem.push_str(KEY_LABEL);
    Ok(pem)
}

fn key_exists(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => Ok(true),
        Ok(_) => Err(format!("Expected a regular key file at {}", path.display()).into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn confirm_key(path: &Path, exists: bool, overwrite: bool) -> Result<bool> {
    if !exists || overwrite {
        return Ok(true);
    }
    confirm(
        &format!(
            "File {} already exists, do you want to overwrite?",
            path.display()
        ),
        false,
    )
}

fn write_key_pair(
    public_path: &Path,
    private_path: &Path,
    key: &RsaPrivateKey,
    pass: Option<&str>,
    [public_exists, private_exists]: [bool; 2],
) -> Result<()> {
    // Use one lock per directory because one pair's public path can be another pair's private path.
    let lock_path = private_path.with_file_name(".roci-setup-keys.lock");
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)?;
    lock.try_lock()
        .map_err(|error| format!("Could not lock {}: {error}", lock_path.display()))?;
    if [key_exists(public_path)?, key_exists(private_path)?] != [public_exists, private_exists] {
        return Err("Key files changed during setup".into());
    }

    let public_pem = key.to_public_key().to_public_key_pem(LineEnding::LF)?;
    let private_pem = private_pem(key, pass)?;
    let public = stage_file(public_path, public_pem.as_bytes())?;
    let private = stage_file(private_path, private_pem.as_bytes())?;
    let previous_public = if public_exists {
        let backup = stage_file(public_path, &fs::read(public_path)?)?;
        backup
            .as_file()
            .set_permissions(fs::metadata(public_path)?.permissions())?;
        Some(backup)
    } else {
        None
    };
    publish_file(public, public_path, public_exists)?;
    if let Err(error) = publish_file(private, private_path, private_exists) {
        let restored: Result<()> = match previous_public {
            Some(backup) => {
                let path = backup.path().to_owned();
                let mut backup = backup;
                backup.disable_cleanup(true);
                backup.persist(public_path).map(drop).map_err(|error| {
                    format!(
                        "{} (previous public key saved at {})",
                        error.error,
                        path.display()
                    )
                    .into()
                })
            }
            None => fs::remove_file(public_path).map_err(Into::into),
        };
        restored.map_err(|restore| {
            format!(
                "Could not write {} ({error}) or restore {} ({restore})",
                private_path.display(),
                public_path.display()
            )
        })?;
        return Err(error);
    }
    println!("Public key written to: {}", public_path.display());
    println!("Private key written to: {}", private_path.display());
    Ok(())
}

fn validate_profile(name: &str) -> Result<()> {
    if valid_profile(name) {
        return Ok(());
    }
    let message = if matches!(name, "." | "..") {
        format!("Invalid profile name '{name}': Profile name cannot be '.' or '..'.")
    } else if name.is_empty() {
        "Profile name must be a non-empty string.".to_owned()
    } else {
        format!("Invalid profile name '{name}'. Profile names may only contain letters, numbers, '.', '_', '-', or '@'.")
    };
    Err(Usage(message).into())
}

fn read_config(path: &Path) -> Result<Option<Zeroizing<String>>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(Zeroizing::new(text))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

struct Config {
    path: PathBuf,
    profile: String,
    existing: Option<Zeroizing<String>>,
    update: ConfigUpdate,
}

enum ConfigUpdate {
    New,
    Append,
    ReplaceProfile,
}

fn config_location(home: &Path) -> Result<Option<Config>> {
    let default = home.join("config");
    let path = loop {
        let path = expand(&prompt(
            "Enter a location for your config",
            default.to_str(),
        )?)?;
        if !path.is_dir() {
            break absolute(&path)?;
        }
        println!("Error: Config location must be a filename not a directory");
    };
    let existing = read_config(&path)?;
    if let Some(source) = &existing {
        if let Ok((defaults, sections)) = crate::profile_list::parse(source) {
            if confirm(&format!("Config file: {} already exists. Do you want add a profile here? (If no, you will be prompted to overwrite the file)", path.display()), true)? {
                let mut names: Vec<_> = sections.iter().map(|(name, _)| name.to_ascii_uppercase()).collect();
                if !defaults.is_empty() {
                    names.push("DEFAULT".to_owned());
                }
                loop {
                    let profile = prompt("Enter the name of the profile you would like to create", None)?;
                    validate_profile(&profile)?;
                    let upper = profile.to_ascii_uppercase();
                    if !names.contains(&upper) {
                        return Ok(Some(Config { path, profile, existing, update: ConfigUpdate::Append }));
                    }
                    println!("Profile {upper} already exists in config. Cannot specify a profile that conflicts with any existing profile(s): {}", names.join(", "));
                }
            }
        }
        if !confirm(
            &format!(
                "File: {} already exists. Do you want to overwrite (Removes existing profiles!!!)?",
                path.display()
            ),
            false,
        )? {
            return Ok(None);
        }
    }
    Ok(Some(Config {
        path,
        existing,
        profile: "DEFAULT".into(),
        update: ConfigUpdate::New,
    }))
}

fn ocid(question: &str) -> Result<String> {
    loop {
        let value = prompt(question, None)?;
        let parts: Vec<_> = value.split(['.', ':']).collect();
        if parts.len() >= 5
            && !parts[0].is_empty()
            && !parts.last().unwrap().is_empty()
            && parts.iter().all(|v| {
                v.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            })
        {
            return Ok(value);
        }
        println!("Error: Invalid OCID format. Instructions to find OCIDs: https://docs.cloud.oracle.com/Content/API/Concepts/apisigningkey.htm#Other");
    }
}

fn external_region(region: &str) -> bool {
    let matches = |value: &serde_json::Value| {
        [
            "realmKey",
            "realmDomainComponent",
            "regionKey",
            "regionIdentifier",
        ]
        .into_iter()
        .all(|key| value[key].as_str().is_some_and(|s| !s.is_empty()))
            && value["regionIdentifier"]
                .as_str()
                .is_some_and(|id| id.eq_ignore_ascii_case(region))
    };
    env::var("OCI_REGION_METADATA")
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .is_some_and(|value| matches(&value))
        || oci_home()
            .ok()
            .and_then(|home| fs::read(home.join("regions-config.json")).ok())
            .and_then(|text| serde_json::from_slice::<Vec<serde_json::Value>>(&text).ok())
            .is_some_and(|regions| regions.iter().any(matches))
}

struct SigningKey {
    path: PathBuf,
    fingerprint: String,
    pass: Option<Zeroizing<String>>,
}

fn generate_config_key(home: &Path) -> Result<Option<SigningKey>> {
    let dir = prompt(
        "Enter a directory for your keys to be created",
        home.to_str(),
    )?;
    let dir = absolute(&expand(&dir)?)?;
    let name = prompt("Enter a name for your key", Some(DEFAULT_KEY))?;
    let public_path = dir.join(format!("{name}_public.pem"));
    let path = dir.join(format!("{name}.pem"));
    let key = session::session_key(2048)?;
    create_directory(&dir)?;
    let public_exists = key_exists(&public_path)?;
    let private_exists = key_exists(&path)?;
    if !confirm_key(&public_path, public_exists, false)? {
        return Ok(None);
    }
    let pass = passphrase()?;
    if !confirm_key(&path, private_exists, false)? {
        return Ok(None);
    }
    write_key_pair(
        &public_path,
        &path,
        &key,
        pass.as_deref().map(String::as_str),
        [public_exists, private_exists],
    )?;
    Ok(Some(SigningKey {
        path,
        fingerprint: fingerprint(&key.to_public_key())?,
        pass,
    }))
}

fn existing_key() -> Result<SigningKey> {
    loop {
        let name = prompt(
            "Enter the location of your API Signing private key file",
            None,
        )?;
        let path = expand(&name)?;
        if !path.is_file() {
            println!("Error: No file found at: {}", path.display());
            continue;
        }
        let pem = Zeroizing::new(fs::read_to_string(&path)?);
        let clean = pem.trim();
        let encrypted = clean.starts_with("-----BEGIN ENCRYPTED PRIVATE KEY-----")
            || clean.lines().nth(1) == Some("Proc-Type: 4,ENCRYPTED");
        let key = if encrypted {
            None
        } else if let Ok(key) = crate::signer::parse(&pem, Some("")) {
            Some(key)
        } else {
            println!(
                "Error: Could not load file as private key. File: {}",
                path.display()
            );
            continue;
        };
        let path = absolute(&path)?;
        if !pem.ends_with(KEY_LABEL) {
            println!("Warning: To increase security of your API key located at {}, append an extra line with 'OCI_API_KEY' at the end. For more information, refer to https://docs.oracle.com/iaas/Content/API/Concepts/apisigningkey.htm", path.display());
        }
        let (key, pass) = match key {
            Some(key) => (key, None),
            None => loop {
                let pass = hidden("Enter the passphrase for your private key: ")?;
                if pass.is_ascii() {
                    if let Ok(key) = crate::signer::parse(&pem, Some(&pass)) {
                        break (key, Some(pass));
                    }
                }
                println!("Error: Incorrect passphrase, could not decrypt private key");
            },
        };
        let public = RsaPublicKey::from_pkcs1_der(key.public().as_ref())?;
        return Ok(SigningKey {
            path,
            fingerprint: fingerprint(&public)?,
            pass,
        });
    }
}

impl Config {
    fn save(
        &self,
        user: &str,
        tenancy: &str,
        region: &str,
        key: &SigningKey,
        remember: bool,
    ) -> Result<()> {
        self.publish(self.stage(user, tenancy, region, key, remember)?)
    }

    fn stage(
        &self,
        user: &str,
        tenancy: &str,
        region: &str,
        key: &SigningKey,
        remember: bool,
    ) -> Result<tempfile::NamedTempFile> {
        let key_path = key.path.to_string_lossy();
        let pass = key.pass.as_deref().filter(|_| remember);
        if key_path.contains(['\r', '\n']) || pass.is_some_and(|p| p.contains(['\r', '\n'])) {
            return Err("Invalid config key path or passphrase".into());
        }
        let mut text = Zeroizing::new(String::new());
        if let Some(previous) = &self.existing {
            match self.update {
                ConfigUpdate::New => {}
                ConfigUpdate::Append => {
                    text.push_str(previous);
                    text.push_str("\n\n");
                }
                ConfigUpdate::ReplaceProfile => {
                    bootstrap::retain_other_config(previous, &self.profile, &mut text);
                    text.push_str("\n\n");
                }
            }
        }
        text.push_str(&format!("[{}]\nuser={user}\nfingerprint={}\nkey_file={key_path}\ntenancy={tenancy}\nregion={region}\n", self.profile, key.fingerprint));
        if let Some(pass) = pass {
            text.push_str("pass_phrase=");
            text.push_str(pass);
            text.push('\n');
        }
        create_directory(self.path.parent().unwrap())?;
        self.ensure_current()?;
        stage_file(&self.path, text.as_bytes())
    }

    fn ensure_current(&self) -> Result<()> {
        if read_config(&self.path)? != self.existing {
            return Err(
                format!("Config file changed during setup: {}", self.path.display()).into(),
            );
        }
        Ok(())
    }

    fn publish(&self, stage: tempfile::NamedTempFile) -> Result<()> {
        self.ensure_current()?;
        publish_file(stage, &self.path, self.existing.is_some())
    }
}

pub fn configure() -> Result<()> {
    println!("{WALKTHROUGH}");
    let home = oci_home()?;
    let Some(config) = config_location(&home)? else {
        println!("{CANCELED}");
        return Ok(());
    };
    let user = ocid("Enter a user OCID")?;
    let tenancy = ocid("Enter a tenancy OCID")?;
    let region = session::prompt_region(&mut line, external_region).map_err(|_| ABORT)?;
    let key = if confirm("Do you want to generate a new API Signing RSA key pair? (If you decline you will be asked to supply the path to an existing key.)", true)? {
        let Some(key) = generate_config_key(&home)? else {
            println!("{CANCELED}");
            return Ok(());
        };
        key
    } else {
        existing_key()?
    };
    println!("Fingerprint: {}", key.fingerprint);
    let remember = key.pass.is_some() && confirm("Do you want to write your passphrase to the config file? (If not, you will need to enter it when prompted each time you run an oci command)", false)?;
    config.save(&user, &tenancy, &region, &key, remember)?;
    println!("Config written to {}\n{UPLOAD}", config.path.display());
    Ok(())
}

fn option<'a>(values: &'a Values, name: &str) -> Option<&'a str> {
    values
        .get(name)
        .and_then(|value| value.first())
        .map(String::as_str)
}

pub fn keys(values: &Values) -> Result<()> {
    let supplied = option(values, "passphrase").filter(|p| !p.is_empty());
    let file = option(values, "passphrase_file");
    let source = match file {
        None | Some("-") => None,
        Some(name) => {
            let invalid = |reason: &str| {
                OptionUsage(format!(
                    "Invalid value for '--passphrase-file': '{name}': {reason}"
                ))
            };
            if Path::new(name).is_dir() {
                return Err(invalid("Is a directory").into());
            }
            Some(fs::File::open(name).map_err(|error| {
                let reason = match error.kind() {
                    io::ErrorKind::NotFound => "No such file or directory",
                    io::ErrorKind::PermissionDenied => "Permission denied",
                    _ => return invalid(&error.to_string()),
                };
                invalid(reason)
            })?)
        }
    };
    let pass = match (supplied, file) {
        (Some(_), Some(_)) => {
            return Err(OptionUsage(
                "Cannot specify both passphrase and passphrase-file options".into(),
            )
            .into());
        }
        (Some(pass), None) => Some(Zeroizing::new(pass.to_owned())),
        (None, Some(_)) => {
            let mut text = Zeroizing::new(String::new());
            if let Some(file) = source {
                BufReader::new(file).read_line(&mut text)?;
            } else if io::stdin().is_terminal() {
                io::stdin().read_line(&mut text)?;
            } else {
                io::stdin().read_to_string(&mut text)?;
            }
            // Python text mode normalizes CRLF and CR, retaining the newline.
            if let Some(end) = text.find(['\r', '\n']) {
                text.truncate(end);
                text.push('\n');
            }
            if text.trim().is_empty() {
                return Err(OptionUsage(
                    "passphrase-file must specify a password in the first line of the file".into(),
                )
                .into());
            }
            Some(text)
        }
        (None, None) => passphrase()?,
    };

    let dir = match option(values, "output_dir") {
        Some(path) => expand(path)?,
        None => oci_home()?,
    };
    if !dir.as_os_str().is_empty() {
        create_directory(&dir)?;
    }
    let name = option(values, "key_name").unwrap_or(DEFAULT_KEY);
    let overwrite = option(values, "overwrite").is_some_and(crate::client::truthy);
    let public = dir.join(format!("{name}_public.pem"));
    let private = dir.join(format!("{name}.pem"));
    let public_exists = key_exists(&public)?;
    let private_exists = key_exists(&private)?;
    if !confirm_key(&public, public_exists, overwrite)?
        || !confirm_key(&private, private_exists, overwrite)?
    {
        return Ok(());
    }
    let key = session::session_key(2048)?;
    write_key_pair(
        &public,
        &private,
        &key,
        pass.as_deref().map(String::as_str),
        [public_exists, private_exists],
    )?;
    println!(
        "Public key fingerprint: {}\n{UPLOAD}",
        fingerprint(&key.to_public_key())?
    );
    Ok(())
}
