use md5::{Digest, Md5};
use rsa::{
    pkcs8::{EncodePrivateKey, EncodePublicKey, LineEnding},
    RsaPrivateKey, RsaPublicKey,
};
use std::{
    fs,
    io::{self, Write},
    path::Path,
};
use zeroize::Zeroizing;

use crate::Result;

pub(super) const KEY_LABEL: &str = "OCI_API_KEY";

/// Key-pair persistence for setup: staging both keys beside their
/// destinations, locking the directory and revalidating destinations,
/// publishing public then private, and rolling the public key back when
/// private publication fails. Prompts and overwrite confirmation stay with
/// setup; this module only moves bytes.
pub(super) fn stage_file(path: &Path, data: &[u8]) -> Result<tempfile::NamedTempFile> {
    let mut stage = tempfile::NamedTempFile::new_in(
        path.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    )?;
    stage.write_all(data)?;
    Ok(stage)
}

pub(super) fn publish_file(
    stage: tempfile::NamedTempFile,
    path: &Path,
    replace: bool,
) -> Result<()> {
    if replace {
        stage.persist(path)?;
    } else {
        stage.persist_noclobber(path)?;
    }
    Ok(())
}

pub(super) fn private_file(path: &Path, data: &[u8], replace: bool) -> Result<()> {
    publish_file(stage_file(path, data)?, path, replace)
}

pub(super) fn fingerprint(der: &[u8]) -> String {
    Md5::digest(der)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(":")
}

pub(super) struct PublicKeyMaterial {
    pub(super) pem: String,
    pub(super) fingerprint: String,
}

pub(super) fn public_key_material(key: &RsaPublicKey) -> Result<PublicKeyMaterial> {
    key.to_public_key_der().map_err(Into::into).and_then(|der| {
        der.to_pem("PUBLIC KEY", LineEnding::LF)
            .map(|pem| PublicKeyMaterial {
                pem,
                fingerprint: fingerprint(der.as_bytes()),
            })
            .map_err(Into::into)
    })
}

pub(super) fn private_pem(key: &RsaPrivateKey, pass: Option<&str>) -> Result<Zeroizing<String>> {
    let mut pem = match pass {
        Some(pass) => key.to_pkcs8_encrypted_pem(&mut rand::rngs::OsRng, pass, LineEnding::LF)?,
        None => key.to_pkcs8_pem(LineEnding::LF)?,
    };
    pem.push_str(KEY_LABEL);
    Ok(pem)
}

pub(super) fn key_exists(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => Ok(true),
        Ok(_) => Err(format!("Expected a regular key file at {}", path.display()).into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

pub(super) fn write_key_pair(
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

pub(super) fn lock_key_pair(
    public: &Path,
    private: &Path,
    expected: [bool; 2],
) -> Result<fs::File> {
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

pub(super) fn publish_private_key(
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

#[cfg(test)]
pub(super) fn multiprime_key() -> RsaPrivateKey {
    RsaPrivateKey::from_primes(
        [61u32, 53, 47].into_iter().map(Into::into).collect(),
        65537u32.into(),
    )
    .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
