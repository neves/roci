use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

fn setup(home: &Path, args: &[&str], answers: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_roci"))
        .env_clear()
        .envs(std::env::vars().filter(|(key, _)| key == "LLVM_PROFILE_FILE"))
        .env("HOME", home)
        .env("USERPROFILE", home)
        .current_dir(home)
        .arg("setup")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(answers.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn config_writes_an_api_signing_profile_and_key_pair() {
    let home = tempfile::tempdir().unwrap();
    let out = setup(
        home.path(),
        &["config"],
        "\nocid1.user.oc1..fixture\nocid1.tenancy.oc1..fixture\n1\n\n\n\nN/A\nN/A\n",
    );
    assert!(out.status.success(), "{out:?}");
    let dir = home.path().join(".oci");
    let text = fs::read_to_string(dir.join("config")).unwrap();
    assert!(text.starts_with("[DEFAULT]\nuser=ocid1.user.oc1..fixture\nfingerprint="));
    assert!(text.contains("\ntenancy=ocid1.tenancy.oc1..fixture\nregion=af-casablanca-1\n"));
    assert!(text.contains(&format!(
        "key_file={}\n",
        dir.join("oci_api_key.pem").display()
    )));
    assert!(fs::read_to_string(dir.join("oci_api_key.pem"))
        .unwrap()
        .ends_with("OCI_API_KEY"));
    assert!(fs::read_to_string(dir.join("oci_api_key_public.pem"))
        .unwrap()
        .starts_with("-----BEGIN PUBLIC KEY-----"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(dir.join("config"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
}

#[test]
fn config_reuses_an_encrypted_key_and_preserves_existing_profiles() {
    use rsa::pkcs8::{EncodePrivateKey, LineEnding};

    let home = tempfile::tempdir().unwrap();
    let key = roci::session::session_key(2048).unwrap();
    let mut pem = key
        .to_pkcs8_encrypted_pem(&mut rand::rngs::OsRng, "fixture", LineEnding::LF)
        .unwrap();
    pem.push_str("OCI_API_KEY");
    fs::write(home.path().join("key.pem"), pem.as_bytes()).unwrap();
    fs::create_dir(home.path().join(".oci")).unwrap();
    let config = home.path().join(".oci/config");
    let original = "# existing\n[DEFAULT]\nregion=us-phoenix-1\n[staging]\nuser=old\n";
    fs::write(&config, original).unwrap();

    let out = setup(
        home.path(),
        &["config"],
        "\n\nSTAGING\nWork\nocid1.user.oc1..fixture\nocid1.tenancy.oc1..fixture\nus-ashburn-1\nn\nkey.pem\nwrong\nfixture\ny\n",
    );
    assert!(out.status.success(), "{out:?}");
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("Profile STAGING already exists"));
    assert!(stdout.contains("Incorrect passphrase, could not decrypt private key"));
    let saved = fs::read_to_string(config).unwrap();
    assert!(saved.starts_with(original));
    assert!(saved.contains("[Work]\nuser=ocid1.user.oc1..fixture\n"));
    assert!(saved.contains("region=us-ashburn-1\npass_phrase=fixture\n"));
}

#[test]
fn config_keeps_the_old_config_when_input_ends_after_overwrite_confirmation() {
    let home = tempfile::tempdir().unwrap();
    fs::create_dir(home.path().join(".oci")).unwrap();
    let config = home.path().join(".oci/config");
    let original = "[DEFAULT]\nregion=us-phoenix-1\n";
    fs::write(&config, original).unwrap();
    let out = setup(home.path(), &["config"], "\nn\ny\n");
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(out.stderr, b"Aborted!\n");
    assert_eq!(fs::read_to_string(config).unwrap(), original);
}

#[test]
fn keys_reads_the_first_passphrase_line_and_writes_a_matching_pair() {
    use rsa::{
        pkcs8::{DecodePrivateKey, DecodePublicKey},
        RsaPrivateKey, RsaPublicKey,
    };

    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join("secret"), "first line\r\nignored\n").unwrap();
    let out = setup(
        home.path(),
        &[
            "keys",
            "--key-name",
            "work",
            "--output-dir",
            "./keys",
            "--passphrase-file",
            "secret",
        ],
        "",
    );
    assert!(out.status.success(), "{out:?}");
    let public = fs::read_to_string(home.path().join("keys/work_public.pem")).unwrap();
    let private = fs::read_to_string(home.path().join("keys/work.pem")).unwrap();
    let private = RsaPrivateKey::from_pkcs8_encrypted_pem(
        private.strip_suffix("OCI_API_KEY").unwrap(),
        "first line\n",
    )
    .unwrap();
    assert_eq!(
        private.to_public_key(),
        RsaPublicKey::from_public_key_pem(&public).unwrap()
    );
    assert!(String::from_utf8(out.stdout)
        .unwrap()
        .contains("Public key fingerprint: "));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for (name, expected) in [
            ("keys", 0o700),
            ("keys/work.pem", 0o600),
            ("keys/work_public.pem", 0o600),
        ] {
            assert_eq!(
                fs::metadata(home.path().join(name))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                expected
            );
        }
    }
}

#[test]
fn keys_keeps_the_existing_pair_when_either_overwrite_is_declined() {
    let home = tempfile::tempdir().unwrap();
    let public = home.path().join("work_public.pem");
    let private = home.path().join("work.pem");
    fs::write(&public, "old public").unwrap();
    fs::write(&private, "old private").unwrap();
    let args = ["keys", "--key-name", "work", "--output-dir", "."];

    for answers in ["N/A\nN/A\nn\n", "N/A\nN/A\ny\nn\n"] {
        let out = setup(home.path(), &args, answers);
        assert!(out.status.success(), "{out:?}");
        let stdout = String::from_utf8(out.stdout).unwrap();
        assert!(stdout.contains("do you want to overwrite?"));
        assert!(!stdout.contains("key written") && !stdout.contains("fingerprint"));
        assert_eq!(fs::read_to_string(&public).unwrap(), "old public");
        assert_eq!(fs::read_to_string(&private).unwrap(), "old private");
    }
    fs::remove_file(&public).unwrap();
    let out = setup(home.path(), &args, "N/A\nN/A\nn\n");
    assert!(out.status.success(), "{out:?}");
    assert!(!public.exists());
    assert_eq!(fs::read_to_string(private).unwrap(), "old private");
}

#[cfg(unix)]
#[test]
fn autocomplete_installs_idempotent_working_bash_completion() {
    let executable = env!("CARGO_BIN_EXE_roci");
    let home = tempfile::tempdir().unwrap();
    let profile = home.path().join(".bashrc");
    fs::write(&profile, "# keep this line\n").unwrap();
    for _ in 0..2 {
        let out = setup(home.path(), &["autocomplete"], "\n\n");
        assert!(out.status.success(), "{out:?}");
    }
    let rc = fs::read_to_string(&profile).unwrap();
    assert!(rc.starts_with("# keep this line\n"));
    assert_eq!(rc.matches("source ").count(), 1, "{rc}");
    assert!(home.path().join("lib/oci_autocomplete.sh").is_symlink());
    let out = Command::new("bash")
        .args([
            "--noprofile",
            "--norc",
            "-c",
            r#"
            source "$1"
            COMP_WORDS=(roci setup au)
            COMP_CWORD=2
            _oci_completion "$2"
            printf '%s\n' "${COMPREPLY[@]}"
            COMP_WORDS=(roci setup keys --passphrase-f)
            COMP_CWORD=3
            _oci_completion "$2"
            printf '%s\n' "${COMPREPLY[@]}"
        "#,
            "bash",
        ])
        .arg(&profile)
        .arg(executable)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"autocomplete\n--passphrase-file\n");
}
