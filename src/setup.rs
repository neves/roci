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
    io::{self, BufRead, BufReader, IsTerminal, Write},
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

fn hidden(text: &'static str) -> std::result::Result<Zeroizing<String>, &'static str> {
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
                return Err(ABORT);
            }
        }
    }
}

fn passphrase() -> std::result::Result<Option<Zeroizing<String>>, &'static str> {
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

fn home_relative(path: &str) -> Option<&str> {
    #[cfg(windows)]
    let separators = ['/', '\\'];
    #[cfg(not(windows))]
    let separators = ['/'];
    path.strip_prefix('~').and_then(|tail| {
        if tail.is_empty() {
            Some(tail)
        } else {
            tail.strip_prefix(separators)
        }
    })
}

fn expand_at_home(path: &str, oci: &Path) -> PathBuf {
    let home = oci.parent().unwrap();
    match home_relative(path) {
        Some("") => home.to_owned(),
        Some(relative) => home.join(relative),
        None => path.into(),
    }
}

fn expand(path: &str) -> Result<PathBuf> {
    if home_relative(path).is_none() {
        return Ok(path.into());
    }
    oci_home().map(|oci| expand_at_home(path, &oci))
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

fn fingerprint(der: &[u8]) -> String {
    Md5::digest(der)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(":")
}

struct PublicKeyMaterial {
    pem: String,
    fingerprint: String,
}

fn public_key_material(key: &RsaPublicKey) -> Result<PublicKeyMaterial> {
    key.to_public_key_der().map_err(Into::into).and_then(|der| {
        der.to_pem("PUBLIC KEY", LineEnding::LF)
            .map(|pem| PublicKeyMaterial {
                pem,
                fingerprint: fingerprint(der.as_bytes()),
            })
            .map_err(Into::into)
    })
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
) -> Result<String> {
    let _lock = lock_key_pair(public_path, private_path, [public_exists, private_exists])?;
    let (material, public, private) = public_key_material(&key.to_public_key())
        .and_then(|material| private_pem(key, pass).map(|pem| (material, pem)))
        .and_then(|(material, private_pem)| {
            let public = stage_file(public_path, material.pem.as_bytes())?;
            let private = stage_file(private_path, private_pem.as_bytes())?;
            Ok((material, public, private))
        })?;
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
    publish_private_key(
        private,
        private_path,
        private_exists,
        public_path,
        previous_public,
    )?;
    println!("Public key written to: {}", public_path.display());
    println!("Private key written to: {}", private_path.display());
    Ok(material.fingerprint)
}

fn lock_key_pair(public: &Path, private: &Path, expected: [bool; 2]) -> Result<fs::File> {
    // Use one lock per directory because one pair's public path can be another pair's private path.
    let lock_path = private.with_file_name(".roci-setup-keys.lock");
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)?;
    lock.try_lock()
        .map_err(|error| format!("Could not lock {}: {error}", lock_path.display()))?;
    if [key_exists(public)?, key_exists(private)?] != expected {
        return Err("Key files changed during setup".into());
    }
    Ok(lock)
}

fn publish_private_key(
    private: tempfile::NamedTempFile,
    private_path: &Path,
    private_exists: bool,
    public_path: &Path,
    previous_public: Option<tempfile::NamedTempFile>,
) -> Result<()> {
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
        let name = prompt("Enter a location for your config", default.to_str())?;
        let path = expand_at_home(&name, home);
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
    let dir = absolute(&expand_at_home(&dir, home))?;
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
    let fingerprint = write_key_pair(
        &public_path,
        &path,
        &key,
        pass.as_deref().map(String::as_str),
        [public_exists, private_exists],
    )?;
    Ok(Some(SigningKey {
        path,
        fingerprint,
        pass,
    }))
}

fn existing_key(home: &Path) -> Result<SigningKey> {
    loop {
        let name = prompt(
            "Enter the location of your API Signing private key file",
            None,
        )?;
        let path = expand_at_home(&name, home);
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
        return RsaPublicKey::from_pkcs1_der(key.public().as_ref())
            .map_err(Into::into)
            .and_then(|public| public.to_public_key_der().map_err(Into::into))
            .map(|der| SigningKey {
                path,
                fingerprint: fingerprint(der.as_bytes()),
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
        existing_key(&home)?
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

fn invalid_passphrase_file(name: &str, reason: &str) -> OptionUsage {
    OptionUsage(format!(
        "Invalid value for '--passphrase-file': '{name}': {reason}"
    ))
}

fn passphrase_file_error(name: &str, error: io::Error) -> OptionUsage {
    let reason = match error.kind() {
        io::ErrorKind::NotFound => "No such file or directory",
        io::ErrorKind::PermissionDenied => "Permission denied",
        _ => return invalid_passphrase_file(name, &error.to_string()),
    };
    invalid_passphrase_file(name, reason)
}

fn stdin_passphrase(mut input: impl BufRead, terminal: bool, text: &mut String) -> io::Result<()> {
    if terminal {
        input.read_line(text)?;
    } else {
        input.read_to_string(text)?;
    }
    Ok(())
}

pub fn keys(values: &Values) -> Result<()> {
    let supplied = option(values, "passphrase").filter(|p| !p.is_empty());
    let file = option(values, "passphrase_file");
    let source = match file {
        None | Some("-") => None,
        Some(name) => {
            if Path::new(name).is_dir() {
                return Err(invalid_passphrase_file(name, "Is a directory").into());
            }
            Some(fs::File::open(name).map_err(|error| passphrase_file_error(name, error))?)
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
            } else {
                let stdin = io::stdin();
                stdin_passphrase(stdin.lock(), stdin.is_terminal(), &mut text)?;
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
    let fingerprint = write_key_pair(
        &public,
        &private,
        &key,
        pass.as_deref().map(String::as_str),
        [public_exists, private_exists],
    )?;
    println!("Public key fingerprint: {fingerprint}\n{UPLOAD}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation_rejects_an_empty_profile_name() {
        assert!(validate_profile("WORK").is_ok());
        assert!(validate_profile(".").is_err());
        assert!(validate_profile("a b").is_err());
        assert_eq!(
            validate_profile("").unwrap_err().to_string(),
            "Profile name must be a non-empty string."
        );
    }

    #[test]
    fn missing_passphrase_file_has_a_stable_cli_diagnostic() {
        let error = passphrase_file_error("fixture", io::ErrorKind::NotFound.into());
        assert_eq!(
            error.to_string(),
            "Invalid value for '--passphrase-file': 'fixture': No such file or directory"
        );
    }

    #[test]
    fn key_pair_publication_rejects_an_unencodable_private_key() {
        let directory = tempfile::tempdir().unwrap();
        let public = directory.path().join("key_public.pem");
        let private = directory.path().join("key.pem");
        let error =
            write_key_pair(&public, &private, &multiprime_key(), None, [false; 2]).unwrap_err();
        assert!(error.downcast_ref::<pkcs8::Error>().is_some(), "{error}");
        assert!(!public.exists());
        assert!(!private.exists());
    }

    #[test]
    fn encrypted_private_key_encoding_rejects_a_multiprime_key() {
        let error = private_pem(&multiprime_key(), Some("fixture")).unwrap_err();
        assert!(error.downcast_ref::<pkcs8::Error>().is_some(), "{error}");
    }

    #[test]
    fn private_key_encoding_rejects_a_multiprime_key() {
        let key = multiprime_key();
        let error = private_pem(&key, None).unwrap_err();
        assert!(error.downcast_ref::<pkcs8::Error>().is_some(), "{error}");
    }

    pub(super) fn multiprime_key() -> RsaPrivateKey {
        RsaPrivateKey::from_primes(
            [61u32, 53, 47].into_iter().map(Into::into).collect(),
            65537u32.into(),
        )
        .unwrap()
    }

    #[test]
    fn key_pair_lock_revalidates_both_destinations() {
        let dir = tempfile::tempdir().unwrap();
        let private = dir.path().join("key.pem");
        let public = dir.path().join("key_public.pem");
        let lock_path = dir.path().join(".roci-setup-keys.lock");
        let acquire = || lock_key_pair(&public, &private, [false, false]);

        fs::create_dir(&lock_path).unwrap();
        assert!(acquire().unwrap_err().is::<io::Error>());
        fs::remove_dir(&lock_path).unwrap();

        let lock = fs::File::create(&lock_path).unwrap();
        lock.lock().unwrap();
        assert!(acquire()
            .unwrap_err()
            .to_string()
            .contains("Could not lock"));
        lock.unlock().unwrap();

        for path in [&public, &private] {
            fs::create_dir(path).unwrap();
            let error = acquire().unwrap_err().to_string();
            assert_eq!(
                error,
                format!("Expected a regular key file at {}", path.display())
            );
            fs::remove_dir(path).unwrap();
        }
        assert!(acquire().is_ok());

        fs::write(&private, b"concurrent key").unwrap();
        assert_eq!(
            acquire().unwrap_err().to_string(),
            "Key files changed during setup"
        );
        assert!(!public.exists());
        assert_eq!(fs::read(&private).unwrap(), b"concurrent key");
    }

    #[test]
    fn failed_private_publication_restores_or_removes_public_key() {
        let dir = tempfile::tempdir().unwrap();
        let public = dir.path().join("public.pem");
        let private = dir.path().join("private.pem");
        fs::create_dir(&private).unwrap();

        for previous in [Some(b"previous public".as_slice()), None] {
            let backup = previous.map(|previous| stage_file(&public, previous).unwrap());
            fs::write(&public, b"new public").unwrap();
            let stage = stage_file(&private, b"private").unwrap();

            assert!(publish_private_key(stage, &private, true, &public, backup).is_err());
            assert!(private.is_dir());
            if let Some(previous) = previous {
                assert_eq!(fs::read(&public).unwrap(), previous);
            } else {
                assert!(!public.exists());
            }
        }
    }

    #[test]
    fn failed_rollback_reports_both_paths_and_keeps_the_backup() {
        let dir = tempfile::tempdir().unwrap();
        let public = dir.path().join("public.pem");
        let private = dir.path().join("private.pem");
        fs::create_dir(&public).unwrap();
        fs::create_dir(&private).unwrap();
        let backup = stage_file(&public, b"previous public").unwrap();
        let saved = backup.path().to_owned();
        let stage = stage_file(&private, b"private").unwrap();

        let error = publish_private_key(stage, &private, true, &public, Some(backup))
            .unwrap_err()
            .to_string();
        assert!(error.contains(&format!("Could not write {}", private.display())));
        assert!(error.contains(&format!("restore {}", public.display())));
        assert!(error.contains(&format!("previous public key saved at {}", saved.display())));
        assert_eq!(fs::read(saved).unwrap(), b"previous public");
    }

    #[test]
    fn staging_requires_an_existing_parent_and_publication_honors_no_clobber() {
        let dir = tempfile::tempdir().unwrap();
        let missing_parent = dir.path().join("missing/key.pem");
        assert_eq!(
            private_file(&missing_parent, b"new key", false)
                .unwrap_err()
                .downcast_ref::<io::Error>()
                .unwrap()
                .kind(),
            io::ErrorKind::NotFound
        );
        let key = dir.path().join("key.pem");
        fs::write(&key, b"existing key").unwrap();
        let error = private_file(&key, b"new key", false).unwrap_err();
        assert_eq!(
            error
                .downcast_ref::<tempfile::PersistError>()
                .unwrap()
                .error
                .kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(key).unwrap(), b"existing key");
    }

    #[test]
    fn config_rejects_line_breaks_in_serialized_credentials() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config {
            path: dir.path().join("config"),
            profile: "DEFAULT".into(),
            existing: None,
            update: ConfigUpdate::New,
        };
        for (path, pass) in [
            ("key\nregion=bogus", None),
            ("key", Some("a\rregion=bogus")),
        ] {
            let key = SigningKey {
                path: path.into(),
                fingerprint: "fixture".into(),
                pass: pass.map(|value| Zeroizing::new(value.to_owned())),
            };
            assert_eq!(
                config
                    .stage("user", "tenant", "region", &key, true)
                    .unwrap_err()
                    .to_string(),
                "Invalid config key path or passphrase"
            );
            assert!(!config.path.exists());
        }
    }

    #[test]
    fn config_staging_preserves_existing_paths_on_write_failure() {
        let dir = tempfile::tempdir().unwrap();
        let parent = dir.path().join("parent");
        fs::write(&parent, b"keep").unwrap();
        let mut config = Config {
            path: parent.join("config"),
            profile: "DEFAULT".into(),
            existing: None,
            update: ConfigUpdate::New,
        };
        let key = SigningKey {
            path: parent.join("key"),
            fingerprint: "fixture".into(),
            pass: None,
        };
        assert!(config
            .save("user", "tenant", "region", &key, false)
            .is_err());
        assert_eq!(fs::read(&parent).unwrap(), b"keep");

        config.path = dir.path().join("config");
        let staged = config
            .stage("user", "tenant", "region", &key, false)
            .unwrap();
        fs::create_dir(&config.path).unwrap();
        assert!(config.publish(staged).is_err());
        assert!(config.path.is_dir());
    }

    #[test]
    fn passphrase_stdin_reads_a_terminal_line_without_waiting_for_eof() {
        let mut input = &b"first line\nsecond line\n"[..];
        let mut text = String::new();
        stdin_passphrase(&mut input, true, &mut text).unwrap();
        assert_eq!(text, "first line\n");
        assert_eq!(input, b"second line\n");
        text.clear();
        stdin_passphrase(input, false, &mut text).unwrap();
        assert_eq!(text, "second line\n");
        for terminal in [true, false] {
            let error = stdin_passphrase(&b"\xff\n"[..], terminal, &mut text).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        }
    }

    #[test]
    fn key_generation_accepts_an_absolute_name_with_empty_output_directory() {
        let dir = tempfile::tempdir().unwrap();
        let name = dir.path().join("key");
        let values = Values::from([
            ("output_dir".into(), vec![String::new()]),
            ("key_name".into(), vec![name.to_string_lossy().into_owned()]),
            ("passphrase".into(), vec!["fixture".into()]),
        ]);
        keys(&values).unwrap();
        assert!(name.with_extension("pem").is_file());
        assert!(dir.path().join("key_public.pem").is_file());
    }

    #[test]
    fn passphrase_file_reports_access_and_other_io_errors() {
        assert_eq!(
            passphrase_file_error("secret", io::ErrorKind::PermissionDenied.into()).to_string(),
            "Invalid value for '--passphrase-file': 'secret': Permission denied"
        );
        assert_eq!(
            passphrase_file_error("secret", io::Error::other("fixture error")).to_string(),
            "Invalid value for '--passphrase-file': 'secret': fixture error"
        );
        assert_eq!(
            validate_profile("").unwrap_err().to_string(),
            "Profile name must be a non-empty string."
        );
    }
}
