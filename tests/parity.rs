use std::process::Command;

#[test]
fn version_goldens() {
    let cases = versions();
    assert_eq!(
        cases.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
        ["version", "version-short", "version-before-help"]
    );
    for case in cases {
        check(&case).unwrap();
    }
}

#[test]
fn wrong_version_is_rejected() {
    let mut case = versions().remove(0);
    case.stdout = "0.0.0\n".into();
    assert_eq!(check(&case).unwrap_err(), "version: stdout mismatch");
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Case {
    id: String,
    argv: Vec<String>,
    stdout: String,
    stderr: String,
    exit_code: i32,
}

fn versions() -> Vec<Case> {
    serde_json::from_str(include_str!("cases/version.json")).unwrap()
}

fn check(case: &Case) -> Result<(), String> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
    command.env_clear().args(&case.argv);
    if let Some(profile) = std::env::var_os("LLVM_PROFILE_FILE") {
        command.env("LLVM_PROFILE_FILE", profile);
    }
    let observed = command.output().expect("execute roci");
    for (field, matches) in [
        ("exit code", observed.status.code() == Some(case.exit_code)),
        ("stdout", observed.stdout == case.stdout.as_bytes()),
        ("stderr", observed.stderr == case.stderr.as_bytes()),
    ] {
        if !matches {
            return Err(format!("{}: {field} mismatch", case.id));
        }
    }
    println!("PASS {}", case.id);
    Ok(())
}
