use std::process::Command;
fn cli() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_roci"));
    c.env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .args(["iam", "region", "list", "--auth", "pkcs11", "--no-retry"]);
    c
}

#[test]
fn missing_config_and_cancelled_pin_stop_before_loading_a_module() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("config");
    for (config, message) in [
        ("", "'user', 'tenancy', 'region'"),
        ("user=example\ntenancy=example\n", "'region'"),
        (
            "user=example\ntenancy=example\nregion=iad\n",
            "PKCS#11 PIN entry was cancelled",
        ),
    ] {
        std::fs::write(&path, format!("[DEFAULT]\n{config}")).unwrap();
        let output = cli()
            .arg("--config-file")
            .arg(&path)
            .env("HOME", home.path())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(message),
            "{output:?}"
        );
    }
}

// Run in a dedicated test process so the temporary module configuration is isolated.
#[test]
fn signs_with_a_temporary_software_token() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use cryptoki::{
        context::{CInitializeArgs, CInitializeFlags, Pkcs11},
        object::{Attribute as A, CertificateType, KeyType, ObjectClass},
        session::UserType,
        types::AuthPin,
    };
    use md5::{Digest, Md5};
    use ring::signature::{UnparsedPublicKey, RSA_PKCS1_2048_8192_SHA256};
    use rsa::pkcs1::EncodeRsaPublicKey;
    use rsa::{
        pkcs8::{EncodePrivateKey, EncodePublicKey, LineEnding},
        traits::{PrivateKeyParts, PublicKeyParts},
    };
    use tiny_http::{Response, Server};
    let Some(module) = [
        "/usr/lib/softhsm/libsofthsm2.so",
        "/usr/lib/pkcs11/libsofthsm2.so",
        "/usr/local/lib/softhsm/libsofthsm2.so",
    ]
    .iter()
    .map(std::path::PathBuf::from)
    .chain(std::env::var_os("ROCI_TEST_SOFTHSM").map(std::path::PathBuf::from))
    .find(|p| p.is_file()) else {
        // Strict CI mode (ROCI_REQUIRE_TESTS=1) makes the token
        // scenario mandatory: a missing module is a setup failure,
        // not a skip. Local runs keep the optional path.
        assert!(
            !matches!(std::env::var("ROCI_REQUIRE_TESTS").as_deref(), Ok(v) if !v.is_empty() && v != "0"),
            "SoftHSM module required by ROCI_REQUIRE_TESTS but not found; \
             install softhsm2 (apt) or set ROCI_TEST_SOFTHSM to a \
             libsofthsm2.so path (see scripts/fetch-softhsm.sh)"
        );
        eprintln!("SoftHSM unavailable (optional locally; set ROCI_REQUIRE_TESTS=1 to require it)");
        return;
    };
    let home = tempfile::tempdir().unwrap();
    let conf = home.path().join("softhsm.conf");
    let tokens = home.path().join("tokens");
    std::fs::create_dir(&tokens).unwrap();
    std::fs::write(
        &conf,
        format!(
            "directories.tokendir = {}\nobjectstore.backend = file\n",
            tokens.display()
        ),
    )
    .unwrap();
    std::env::set_var("SOFTHSM2_CONF", &conf);
    let provider = Pkcs11::new(&module).unwrap();
    provider
        .initialize(CInitializeArgs::new(CInitializeFlags::OS_LOCKING_OK))
        .unwrap();
    assert_eq!(
        provider
            .get_library_info()
            .unwrap()
            .manufacturer_id()
            .trim(),
        "SoftHSM"
    );
    let slots = provider.get_slots_with_token().unwrap();
    assert_eq!(slots.len(), 1);
    let slot = slots[0];
    assert!(!provider.get_token_info(slot).unwrap().token_initialized());
    let so = AuthPin::new("temporary-so".into());
    let user = AuthPin::new("temporary-user".into());
    provider.init_token(slot, &so, "roci-test").unwrap();
    let session = provider.open_rw_session(slot).unwrap();
    session.login(UserType::So, Some(&so)).unwrap();
    session.init_pin(&user).unwrap();
    session.logout().unwrap();
    session.login(UserType::User, Some(&user)).unwrap();
    let config = home.path().join("config");
    std::fs::write(
        &config,
        "[DEFAULT]\nuser=example\ntenancy=tenant\nregion=iad\n",
    )
    .unwrap();
    let base = || {
        let mut cmd = cli();
        cmd.arg("--config-file")
            .arg(&config)
            .env("SOFTHSM2_CONF", &conf)
            .env("OCI_CLI_PKCS11_MODULE_PATH", &module)
            .env("OCI_CLI_PKCS11_KEY_ID", "04")
            .env("OCI_CLI_PKCS11_PIN", "temporary-user")
            .env("OCI_CLI_PKCS11_TOKEN_LABEL", "roci-test");
        cmd
    };
    let absent = || {
        let result = base()
            .args(["--endpoint", "http://localhost:1"])
            .output()
            .unwrap();
        assert!(!result.status.success());
        assert!(
            String::from_utf8_lossy(&result.stderr).contains("not found on the token"),
            "{result:?}"
        );
    };
    absent();
    let key = rsa::RsaPrivateKey::new(&mut rand::rngs::OsRng, 2048).unwrap();
    let pem = key.to_pkcs8_pem(LineEnding::LF).unwrap();
    let pair = rcgen::KeyPair::from_pem(&pem).unwrap();
    let cert = rcgen::CertificateParams::default()
        .self_signed(&pair)
        .unwrap();
    session
        .create_object(&[
            A::Class(ObjectClass::PRIVATE_KEY),
            A::KeyType(KeyType::RSA),
            A::Token(true),
            A::Private(true),
            A::Sign(true),
            A::Id(vec![4]),
            A::Label(b"fixture key".to_vec()),
            A::Modulus(key.n().to_bytes_be()),
            A::PublicExponent(key.e().to_bytes_be()),
            A::PrivateExponent(key.d().to_bytes_be()),
            A::Prime1(key.primes()[0].to_bytes_be()),
            A::Prime2(key.primes()[1].to_bytes_be()),
            A::Exponent1(key.dp().unwrap().to_bytes_be()),
            A::Exponent2(key.dq().unwrap().to_bytes_be()),
            A::Coefficient(key.crt_coefficient().unwrap().to_bytes_be()),
        ])
        .unwrap();
    absent();
    session
        .create_object(&[
            A::Class(ObjectClass::CERTIFICATE),
            A::CertificateType(CertificateType::X_509),
            A::Token(true),
            A::Subject(vec![]),
            A::Id(vec![4]),
            A::Label(b"fixture".to_vec()),
            A::Value(cert.der().to_vec()),
        ])
        .unwrap();
    let serial = provider
        .get_token_info(slot)
        .unwrap()
        .serial_number()
        .trim()
        .to_owned();
    drop(session);
    let fingerprint = Md5::digest(key.to_public_key().to_public_key_der().unwrap().as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(":");
    for mode in ["computed", "override", "serial", "auto"] {
        let server = Server::http("127.0.0.1:0").unwrap();
        let host = server.server_addr().to_string();
        let mut cmd = base();
        cmd.args(["--endpoint", &format!("http://{host}")]);
        if mode == "serial" {
            cmd.env_remove("OCI_CLI_PKCS11_TOKEN_LABEL")
                .env("OCI_CLI_PKCS11_TOKEN_SERIAL", &serial);
        }
        if mode == "auto" {
            cmd.env_remove("OCI_CLI_PKCS11_TOKEN_LABEL");
        }
        let expected = if mode == "override" {
            cmd.env("OCI_CLI_PKCS11_KEY_ID_OVERRIDE", "replacement")
                .env("OCI_CLI_PKCS11_SLOT_LABEL", "card-auth")
                .env("OCI_CLI_PKCS11_TOKEN_SERIAL", "ignored");
            "replacement".to_owned()
        } else {
            format!("tenant/example/{fingerprint}")
        };
        let child = std::thread::spawn(move || cmd.output().unwrap());
        let Some(req) = server
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap()
        else {
            drop(server);
            panic!("{:?}", child.join().unwrap())
        };
        let header = |name: &'static str| {
            req.headers()
                .iter()
                .find(|h| h.field.equiv(name))
                .unwrap()
                .value
                .as_str()
        };
        let auth = header("authorization");
        assert!(auth.contains(&format!("keyId=\"{expected}\"")));
        let signature = STANDARD
            .decode(
                auth.split("signature=\"")
                    .nth(1)
                    .unwrap()
                    .trim_end_matches('"'),
            )
            .unwrap();
        let message = format!(
            "date: {}\n(request-target): get /20160918/regions\nhost: {host}",
            header("date")
        );
        UnparsedPublicKey::new(
            &RSA_PKCS1_2048_8192_SHA256,
            key.to_public_key().to_pkcs1_der().unwrap().as_bytes(),
        )
        .verify(message.as_bytes(), &signature)
        .unwrap();
        req.respond(Response::from_string("[]")).unwrap();
        let output = child.join().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(!String::from_utf8_lossy(&output.stderr).contains("temporary-user"));
    }
    // Positive evidence for required-test verification: the token
    // key signed loopback requests and every signature verified.
    eprintln!("ROCI_REQUIRED_EVIDENCE pkcs11-signed-loopback-verified");
    let result = base()
        .env_remove("OCI_CLI_PKCS11_MODULE_PATH")
        .env("OCI_CLI_PKCS11_MODULE_PATH", "")
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("module"),
        "{result:?}"
    );
    let rc = home.path().join("oci_cli_rc");
    std::fs::write(
        &rc,
        "[DEFAULT]\npkcs11_key_id=04\n[OCI_CLI_SETTINGS]\npkcs11_token_label=missing\n",
    )
    .unwrap();
    let result = base()
        .arg("--cli-rc-file")
        .arg(&rc)
        .env_remove("OCI_CLI_PKCS11_KEY_ID")
        .env_remove("OCI_CLI_PKCS11_TOKEN_LABEL")
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("token"),
        "{result:?}"
    );
    for (field, value, message) in [
        ("KEY_ID", "-1", "non-negative"),
        ("TOKEN_LABEL", "missing", "token"),
        ("MODULE_PATH", "missing-module", "module"),
        ("PIN", "wrong", "PIN"),
    ] {
        let result = base()
            .env(format!("OCI_CLI_PKCS11_{field}"), value)
            .args(["--endpoint", "http://localhost:1"])
            .output()
            .unwrap();
        assert!(!result.status.success());
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(message),
            "{result:?}"
        );
    }
}
