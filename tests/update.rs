#![cfg(unix)]

use ring::digest::{digest, SHA256};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output},
};
use tempfile::TempDir;

fn executable(path: &Path, contents: impl AsRef<[u8]>) {
    fs::write(path, contents).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn version_after_current() -> String {
    let version = env!("CARGO_PKG_VERSION");
    let (prefix, patch) = version.rsplit_once('.').unwrap();
    format!("{prefix}.{}", patch.parse::<u32>().unwrap() + 1)
}

fn invoke(path: &Path, fixture: &Path, mode: &str, flags: &[&str]) -> Output {
    let search = std::env::join_paths(
        std::iter::once(fixture.join("bin"))
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    Command::new(path)
        .env("PATH", search)
        .env("UPDATE_FIXTURE", fixture)
        .env("UPDATE_MODE", mode)
        .env("UPDATE_CURRENT", env!("CARGO_PKG_VERSION"))
        .env("UPDATE_NEW", version_after_current())
        .arg("update")
        .args(flags)
        .output()
        .unwrap()
}

#[test]
fn direct_install_checks_then_replaces_only_verified_binary() {
    let fixture = TempDir::new().unwrap();
    let fixture = fixture.path();
    let bin = fixture.join("bin");
    fs::create_dir(&bin).unwrap();
    let installed = bin.join("roci");
    let original = fs::read(env!("CARGO_BIN_EXE_roci")).unwrap();
    executable(&installed, &original);
    executable(&bin.join("gh"), include_bytes!("fixtures/update-gh.sh"));

    let platform = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => "linux-x64",
        ("linux", "aarch64") => "linux-arm64",
        ("macos", "x86_64") => "darwin-x64",
        ("macos", "aarch64") => "darwin-arm64",
        other => panic!("unsupported test platform {other:?}"),
    };
    let platform = if cfg!(target_env = "musl") {
        format!("{platform}-musl")
    } else {
        platform.to_owned()
    };
    let archive = format!("roci-{platform}.tar.gz");
    let archive_file = fixture.join(&archive);
    let new = format!("#!/bin/sh\nprintf '%s\\n' '{}'\n", version_after_current());
    executable(&fixture.join("roci"), &new);
    assert!(Command::new("tar")
        .current_dir(fixture)
        .args(["-czf", &archive, "roci"])
        .status()
        .unwrap()
        .success());
    let sum = digest(&SHA256, &fs::read(&archive_file).unwrap());
    let sum: String = sum
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    fs::write(fixture.join("SHA256SUMS"), format!("{sum}  {archive}\n")).unwrap();

    for (mode, flags, expected, message) in [
        ("ok", &["--help"][..], 0, "Usage: roci update"),
        ("ok", &["--bogus"][..], 2, "Usage: roci update"),
        ("ok", &["--check"][..], 0, "available"),
        ("current", &[][..], 0, "up to date"),
        ("older", &[][..], 0, "up to date"),
        ("bad-tag", &[][..], 1, "invalid release"),
        ("draft", &[][..], 1, "stable release"),
        ("bad-sums", &[][..], 1, "missing from SHA256SUMS"),
        ("bad-digest", &[][..], 1, "checksum mismatch"),
        ("attest-fail", &[][..], 1, "attestation"),
        ("wrong-version", &[][..], 1, "does not report"),
        ("missing-archive", &[][..], 1, "roci-"),
        ("ok", &[][..], 0, "Updated roci"),
    ] {
        let out = invoke(&installed, fixture, mode, flags);
        let text = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
        assert_eq!(out.status.code(), Some(expected), "{mode}: {text}");
        assert!(text.contains(message), "{mode}: {text}");
        let expected = if message == "Updated roci" {
            new.as_bytes()
        } else {
            &original
        };
        assert!(fs::read(&installed).unwrap() == expected, "{mode}");
    }
    assert_eq!(
        Command::new(&installed)
            .arg("--version")
            .output()
            .unwrap()
            .stdout,
        format!("{}\n", version_after_current()).as_bytes()
    );
}
