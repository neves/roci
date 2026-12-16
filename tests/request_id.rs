use rsa::pkcs8::{EncodePrivateKey, LineEnding};
use std::{fs, process::Command};
use tiny_http::{Response, Server};

#[test]
fn request_ids_are_propagated_only_when_enabled() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path();
    let pem = rsa::RsaPrivateKey::new(&mut rand::rngs::OsRng, 2048)
        .unwrap()
        .to_pkcs8_pem(LineEnding::LF)
        .unwrap();
    fs::write(root.join("key"), pem.as_bytes()).unwrap();
    fs::write(
        root.join("config"),
        "[DEFAULT]\nregion=iad\nuser=test\ntenancy=test\nfingerprint=00\nkey_file=~/key\n",
    )
    .unwrap();
    let server = Server::http("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}", server.server_addr());
    let file = root.join("propagation.txt");
    let ids = root.join("id");
    let invoke_with_file = |args: &[&str], id_path: &std::path::Path| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_roci"));
        cmd.env_clear()
            .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
            .current_dir(root)
            .env("HOME", root)
            .env("OCI_PYSDK_PROPAGATION_REQUEST_ID_FILE", id_path)
            .args([
                "iam",
                "region",
                "list",
                "--config-file",
                "config",
                "--endpoint",
                &endpoint,
            ])
            .args(args);
        if file.is_dir() {
            cmd.env_remove("OCI_PYSDK_PROPAGATION_REQUEST_ID_FILE");
        }
        let run = std::thread::spawn(move || cmd.output().unwrap());
        let Some(req) = server
            .recv_timeout(std::time::Duration::from_secs(3))
            .unwrap()
        else {
            panic!("{:?}", run.join().unwrap());
        };
        let header = req
            .headers()
            .iter()
            .find(|h| h.field.equiv("opc-request-id"))
            .unwrap()
            .value
            .as_str()
            .to_owned();
        req.respond(
            Response::from_string("[]").with_header(
                "opc-request-id: response/stack/service"
                    .parse::<tiny_http::Header>()
                    .unwrap(),
            ),
        )
        .unwrap();
        let result = run.join().unwrap();
        assert!(result.status.success(), "{result:?}");
        header
    };
    let invoke = |args: &[&str]| invoke_with_file(args, &ids);
    let random = invoke(&["--opc-request-id", "ignored"]);
    assert_eq!(random.len(), 32);
    assert!(!file.exists());
    assert_eq!(
        invoke(&[
            "--request-id",
            "first/stack/detail",
            "--enable-propagation",
            "True"
        ]),
        "first/stack"
    );
    assert_eq!(
        fs::read_to_string(&ids).unwrap(),
        "PROPAGATION_REQUEST_ID:first/stack"
    );
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "PROPAGATION_ENABLED:True"
    );
    assert_eq!(
        invoke(&["--opc-client-request-id", "ignored/stack"]),
        "first/stack"
    );
    assert_eq!(invoke(&["--enable-propagation", "False"]).len(), 32);
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "PROPAGATION_ENABLED:False"
    );
    fs::remove_file(&ids).unwrap();
    let next = invoke(&[
        "--enable-propagation=True",
        "--opc-client-request-id",
        "prefix",
    ]);
    assert_eq!(next.strip_prefix("prefix/").unwrap().len(), 32);
    fs::remove_file(&ids).unwrap();
    assert_eq!(invoke(&[]).len(), 65);
    fs::write(
        &ids,
        "unrelated\nOTHER:a\nPROPAGATION_REQUEST_ID:root/saved/rest",
    )
    .unwrap();
    assert_eq!(invoke(&[]), "root/saved");
    assert_eq!(
        invoke_with_file(&["--request-id", "only/request"], std::path::Path::new("")),
        "only/request"
    );
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    assert_eq!(
        invoke(&["--enable-propagation", "True", "--request-id", "test/stack"]),
        "test/stack"
    );
    assert_eq!(
        fs::read_to_string(root.join(".oci/sdk_propagation.txt")).unwrap(),
        "PROPAGATION_REQUEST_ID:test/stack"
    );
}

#[test]
fn propagation_choice_is_case_sensitive() {
    let result = Command::new(env!("CARGO_BIN_EXE_roci"))
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .args(["iam", "region", "list", "--enable-propagation", "true"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
    // The pinned reference reports invalid root option values on stderr.
    assert!(result.stdout.is_empty(), "{result:?}");
    assert_eq!(
        String::from_utf8_lossy(&result.stderr),
        "Usage: oci [OPTIONS] [COMMAND] [ARGS]...\n\nError: Invalid value for '--enable-propagation': 'true' is not one of 'True', 'False'.\n"
    );
}
