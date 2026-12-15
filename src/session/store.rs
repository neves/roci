//! Stage the credentials and publish the selected profile last.
use super::login::Session;
use md5::{Digest, Md5};
use rsa::pkcs8::{EncodePrivateKey, EncodePublicKey, LineEnding};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use zeroize::Zeroizing;

pub fn valid_profile(name: &str) -> bool {
    !matches!(name, "" | "." | "..")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-@".contains(&b))
}

fn without_profile(source: &str, profile: &str) -> String {
    let mut keep = true;
    let mut result = String::new();
    for line in source.lines() {
        if let Some(section) = line
            .trim()
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
        {
            keep = section != profile;
        }
        if keep {
            result.push_str(line);
            result.push('\n');
        }
    }
    result
}

struct Pending {
    path: PathBuf,
    file: NamedTempFile,
}

fn stage(path: &Path, data: &[u8]) -> io::Result<Pending> {
    if path.is_symlink() || (path.exists() && !path.is_file()) {
        return Err(io::Error::other(format!(
            "Expected a regular file at {}",
            path.display()
        )));
    }
    NamedTempFile::new_in(path.parent().unwrap()).and_then(|mut file| {
        file.write_all(data)
            .and_then(|_| file.as_file().sync_all())
            .map(|_| Pending {
                file,
                path: path.to_owned(),
            })
    })
}

fn create_directory(path: &Path) -> io::Result<()> {
    if path.is_symlink() {
        return Err(io::Error::other(
            "Refusing to follow a session directory symlink",
        ));
    }
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.recursive(true).create(path)
}

impl Session {
    pub fn persist(
        &self,
        config: &Path,
        root: &Path,
        profile: &str,
        pass: Option<&str>,
        remember: bool,
    ) -> io::Result<()> {
        if !valid_profile(profile)
            || pass.is_some_and(|p| p.contains(['\n', '\r']))
            || root.to_string_lossy().contains(['\n', '\r'])
        {
            return Err(io::Error::other(
                "Invalid session profile, path or passphrase",
            ));
        }
        let previous = Zeroizing::new(fs::read_to_string(config)?);
        let dir = root.join(profile);
        create_directory(root).and_then(|_| create_directory(&dir))?;
        let path = dir.join("oci_api_key.pem");
        let token = dir.join("token");
        let public = self.key.to_public_key();
        let der = public.to_public_key_der().expect("generated public key");
        let fingerprint = Md5::digest(der.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<Vec<_>>()
            .join(":");
        let mut text = Zeroizing::new(without_profile(&previous, profile));
        text.push_str(&format!(
            "\n[{profile}]\nfingerprint={fingerprint}\nkey_file={}\ntenancy={}\nregion={}\n",
            path.display(),
            self.tenant,
            self.region
        ));
        if let (Some(secret), true) = (pass, remember) {
            text.push_str("pass_phrase=");
            text.push_str(secret);
            text.push('\n');
        }
        text.push_str(&format!("security_token_file={}\n", token.display()));
        let public = public
            .to_public_key_pem(LineEnding::LF)
            .expect("generated public key");
        let pem = match pass {
            Some(pass) => {
                self.key
                    .to_pkcs8_encrypted_pem(&mut rand::rngs::OsRng, pass, LineEnding::LF)
            }
            None => self.key.to_pkcs8_pem(LineEnding::LF),
        };
        pem.map_err(io::Error::other).and_then(|mut private| {
            private.push_str("OCI_API_KEY");
            let files = [
                (dir.join("oci_api_key_public.pem"), public.as_bytes()),
                (path, private.as_bytes()),
                (token, self.token.as_bytes()),
                (config.to_owned(), text.as_bytes()),
            ];
            files
                .iter()
                .map(|(path, bytes)| stage(path, bytes))
                .collect::<io::Result<Vec<_>>>()
                .and_then(|pending| {
                    pending
                        .into_iter()
                        .try_for_each(|p| p.file.persist(p.path).map(drop).map_err(Into::into))
                })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsa::pkcs8::DecodePrivateKey;
    fn sample() -> Session {
        Session {
            key: super::super::session_key(2048).unwrap(),
            tenant: "test-tenant".into(),
            user: "test-user".into(),
            token: Zeroizing::new("test-token".into()),
            region: "us-ashburn-1".into(),
        }
    }
    #[test]
    fn refresh_preserves_other_profiles_and_protects_files() {
        let home = tempfile::Builder::new()
            .prefix("old-session-")
            .tempdir()
            .unwrap();
        let config = home.path().join("config");
        let root = home.path().join("sessions");
        fs::write(&config,"# retained\n[DEFAULT]\nregion=phx\n[work]\nkey_file=old\npass_phrase=old\n[other]\nuser=stays\n").unwrap();
        let session = sample();
        session
            .persist(&config, &root, "work", None, false)
            .unwrap();
        let text = fs::read_to_string(&config).unwrap();
        assert!(text.contains("[DEFAULT]\nregion=phx"));
        assert!(text.contains("[other]\nuser=stays"));
        assert!(text.contains("region=us-ashburn-1"));
        assert_eq!(text.matches("[work]").count(), 1);
        let profile = root.join("work");
        let private = profile.join("oci_api_key.pem");
        let key_entry = format!("key_file={}", private.display());
        assert_eq!(
            text.lines()
                .filter(|line| line.starts_with("key_file="))
                .collect::<Vec<_>>(),
            [key_entry.as_str()]
        );
        assert!(!text.lines().any(|line| line.starts_with("pass_phrase=")));
        assert_eq!(
            fs::read_to_string(profile.join("token")).unwrap(),
            "test-token"
        );
        let pem = fs::read_to_string(&private).unwrap();
        assert!(pem.ends_with("OCI_API_KEY"));
        assert_eq!(
            rsa::RsaPrivateKey::from_pkcs8_pem(pem.trim_end_matches("OCI_API_KEY")).unwrap(),
            session.key
        );
        assert!(profile.join("oci_api_key_public.pem").is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for file in [private.clone(), profile.join("token"), config.clone()] {
                assert_eq!(fs::metadata(file).unwrap().permissions().mode() & 0o077, 0);
            }
        }
        session
            .persist(&config, &root, "work", Some("fixture"), false)
            .unwrap();
        assert!(!fs::read_to_string(&config)
            .unwrap()
            .contains("pass_phrase="));
        let pem = fs::read_to_string(&private).unwrap();
        assert_eq!(
            rsa::RsaPrivateKey::from_pkcs8_encrypted_pem(
                pem.trim_end_matches("OCI_API_KEY"),
                "fixture"
            )
            .unwrap(),
            session.key
        );
        session
            .persist(&config, &root, "DEFAULT", Some("fixture"), true)
            .unwrap();
        assert!(fs::read_to_string(&config)
            .unwrap()
            .contains("pass_phrase=fixture"));
    }

    #[test]
    fn failed_preflight_keeps_existing_credentials() {
        let home = tempfile::tempdir().unwrap();
        let config = home.path().join("config");
        let root = home.path().join("sessions");
        let session = sample();
        for bad in ["", "../other", ".", "..", "a/b", "a\nb"] {
            assert!(session.persist(&config, &root, bad, None, false).is_err());
        }
        assert!(session
            .persist(&config, &root, "work", None, false)
            .is_err());
        fs::write(&config, "[work]\nregion=old\n").unwrap();
        fs::write(&root, "blocked").unwrap();
        assert!(session
            .persist(&config, &root, "work", None, false)
            .is_err());
        fs::remove_file(&root).unwrap();
        let profile = root.join("work");
        fs::create_dir_all(profile.join("token")).unwrap();
        let private = profile.join("oci_api_key.pem");
        fs::write(&private, "old").unwrap();
        assert!(session
            .persist(&config, &root, "work", None, false)
            .is_err());
        assert_eq!(fs::read_to_string(&private).unwrap(), "old");
        assert_eq!(fs::read_to_string(&config).unwrap(), "[work]\nregion=old\n");
        assert!(session
            .persist(&config, &root, "work", Some("bad\nline"), true)
            .is_err());
    }
}
#[cfg(unix)]
#[test]
fn session_directories_cannot_redirect_writes() {
    let home = tempfile::tempdir().unwrap();
    let link = home.path().join("link");
    std::os::unix::fs::symlink(home.path(), &link).unwrap();
    assert!(create_directory(&link).is_err());
}
