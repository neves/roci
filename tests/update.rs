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

fn update_command(path: &Path, fixture: &Path, mode: &str) -> Command {
    let search = std::env::join_paths(
        std::iter::once(fixture.join("bin"))
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let mut command = Command::new(path);
    command
        .env("PATH", search)
        .env("UPDATE_FIXTURE", fixture)
        .env("UPDATE_INSTALLED", path)
        .env("UPDATE_MODE", mode)
        .env("UPDATE_CURRENT", env!("CARGO_PKG_VERSION"))
        .env("UPDATE_NEW", version_after_current())
        .arg("update");
    command
}

fn invoke(path: &Path, fixture: &Path, mode: &str, flags: &[&str]) -> Output {
    update_command(path, fixture, mode)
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

    let output = update_command(&installed, fixture, "ok")
        .env("PATH", fixture.join("missing-tools"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("run GitHub CLI (gh)"));
    assert!(String::from_utf8_lossy(&output.stderr).contains("next step: install the GitHub CLI"));

    let lock_path = bin.join(".roci.update.lock");
    fs::create_dir(&lock_path).unwrap();
    let output = invoke(&installed, fixture, "ok", &[]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("roci update:"));
    fs::remove_dir(&lock_path).unwrap();

    {
        let lock = fs::File::create(&lock_path).unwrap();
        lock.try_lock().unwrap();
        let result = invoke(&installed, fixture, "ok", &[]);
        assert_eq!(result.status.code(), Some(1), "{result:?}");
        assert!(String::from_utf8_lossy(&result.stderr).contains("lock the update"));
        assert!(String::from_utf8_lossy(&result.stderr)
            .contains("next step: another update may be running"));
        assert_eq!(fs::read(&installed).unwrap(), original);
    }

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
    let sbom = format!(
        "{{\"bomFormat\":\"CycloneDX\",\"metadata\":{{\"component\":{{\"name\":\"roci\",\"version\":\"{}\",\"hashes\":[{{\"alg\":\"SHA-256\",\"content\":\"{sum}\"}}],\"properties\":[{{\"name\":\"roci:artifact\",\"value\":\"{archive}\"}}]}}}}}}",
        version_after_current()
    );
    fs::write(
        fixture.join(archive.replace(".tar.gz", ".sbom.json")),
        &sbom,
    )
    .unwrap();

    #[cfg(target_os = "linux")]
    {
        let output = invoke(&installed, fixture, "sync-fail", &[]);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("Invalid argument"));
        assert_eq!(fs::read(&installed).unwrap(), original);
    }

    for (mode, flags, expected, message) in [
        ("ok", &["--help"][..], 0, "Usage: roci update"),
        ("ok", &["--bogus"][..], 2, "Usage: roci update"),
        ("ok", &["--check"][..], 0, "available"),
        ("current", &[][..], 0, "up to date"),
        ("older", &[][..], 0, "up to date"),
        ("bad-tag", &[][..], 1, "invalid release"),
        ("bad-version", &[][..], 1, "invalid release version"),
        (
            "noncanonical-version",
            &[][..],
            1,
            "invalid release version",
        ),
        ("view-fail", &[][..], 1, "query latest release failed"),
        ("draft", &[][..], 1, "stable release"),
        ("malformed-json", &[][..], 1, "roci update:"),
        ("download-fail", &[][..], 1, "download release failed"),
        ("missing-sums", &[][..], 1, "roci update:"),
        ("bad-sums", &[][..], 1, "missing from SHA256SUMS"),
        ("malformed-sums", &[][..], 1, "invalid SHA256SUMS entry"),
        ("duplicate-sums", &[][..], 1, "invalid SHA256SUMS checksum"),
        ("bad-digest", &[][..], 1, "checksum mismatch"),
        ("attest-fail", &[][..], 1, "attestation"),
        ("sbom-swapped", &[][..], 1, "SBOM does not describe"),
        ("staged-file-exists", &[][..], 1, "os error 17"),
        ("extract-fail", &[][..], 1, "extract release binary failed"),
        ("wrong-version", &[][..], 1, "does not report"),
        ("version-exit", &[][..], 1, "does not report its version"),
        ("version-unavailable", &[][..], 1, "roci update:"),
        ("version-non-utf8", &[][..], 1, "invalid utf-8"),
        ("candidate-disappears", &[][..], 1, "os error 2"),
        ("missing-archive", &[][..], 1, "roci-"),
        ("ok", &[][..], 0, "Updated roci"),
    ] {
        let out = invoke(&installed, fixture, mode, flags);
        let text = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
        assert_eq!(out.status.code(), Some(expected), "{mode}: {text}");
        assert!(text.contains(message), "{mode}: {text}");
        if expected == 1 {
            assert!(text.contains("next step:"), "{mode}: {text}");
            assert!(stale_stages(&bin).is_empty(), "{mode}: stage left behind");
        } else {
            assert!(!text.contains("next step:"), "{mode}: {text}");
        }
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

    executable(&installed, &original);
    let output = invoke(&installed, fixture, "already-updated", &[]);
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("up to date"));
    assert_eq!(fs::read(&installed).unwrap(), new.as_bytes());

    executable(&installed, &original);
    let output = invoke(&installed, fixture, "installed-version-invalid", &[]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("invalid release version: invalid"));
    assert_eq!(fs::read(&installed).unwrap(), b"#!/bin/sh\necho invalid\n");

    executable(&installed, &original);
    let output = invoke(&installed, fixture, "installed-file-disappears", &[]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("No such file"));
    let moved = installed.with_extension("moved");
    assert_eq!(fs::read(&moved).unwrap(), original);
    fs::rename(&moved, &installed).unwrap();

    let output = invoke(&installed, fixture, "replace-fail", &[]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("Is a directory"));
    assert_eq!(fs::read(&moved).unwrap(), original);
    fs::remove_dir(&installed).unwrap();
    fs::rename(&moved, &installed).unwrap();

    let output = invoke(&installed, fixture, "stage-unavailable", &[]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("No such file"));
    assert!(fixture.join("bin.moved/roci").is_file());
}

#[cfg(target_os = "linux")]
#[test]
fn checksum_read_failure_keeps_the_installed_binary() {
    let fixture = TempDir::new().unwrap();
    let fixture = fixture.path();
    let bin = fixture.join("bin");
    fs::create_dir(&bin).unwrap();
    executable(&bin.join("gh"), include_bytes!("fixtures/update-gh.sh"));
    let installed = bin.join("roci");
    let original = fs::read(env!("CARGO_BIN_EXE_roci")).unwrap();
    executable(&installed, &original);
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        _ => return,
    };
    let libc = if cfg!(target_env = "musl") {
        "-musl"
    } else {
        ""
    };
    let archive = format!("roci-linux-{arch}{libc}.tar.gz");
    fs::write(fixture.join(&archive), []).unwrap();
    fs::write(
        fixture.join("SHA256SUMS"),
        format!("{}  {archive}\n", "0".repeat(64)),
    )
    .unwrap();

    let output = invoke(&installed, fixture, "unreadable-archive", &[]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("Is a directory"));
    assert_eq!(fs::read(&installed).unwrap(), original);
}

#[test]
fn detects_managed_installs_in_configured_directories() {
    let fixture = TempDir::new().unwrap();
    let manager_root = fixture.path().join("custom-package-dir");
    fs::create_dir(&manager_root).unwrap();
    let installed = manager_root.join("roci");
    let original = fs::read(env!("CARGO_BIN_EXE_roci")).unwrap();
    executable(&installed, &original);

    let result = update_command(&installed, fixture.path(), "view-fail")
        .env_remove("SCOOP")
        .env_remove("SCOOP_GLOBAL")
        .env("MISE_DATA_DIR", &manager_root)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stderr).contains("Use mise to update"));
    assert_eq!(fs::read(&installed).unwrap(), original);
}

#[test]
fn diagnostics_never_echo_gh_stderr_or_environment_secrets() {
    let fixture = TempDir::new().unwrap();
    let fixture = fixture.path();
    let bin = fixture.join("bin");
    fs::create_dir(&bin).unwrap();
    executable(&bin.join("gh"), include_bytes!("fixtures/update-gh.sh"));
    let installed = bin.join("roci");
    let original = fs::read(env!("CARGO_BIN_EXE_roci")).unwrap();
    executable(&installed, &original);

    let output = update_command(&installed, fixture, "view-fail-secret")
        .env("UPDATE_SECRET", "synthetic-secret-value")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("query latest release failed"), "{stderr}");
    assert!(stderr.contains("next step:"), "{stderr}");
    assert!(!stderr.contains("synthetic-secret-value"), "{stderr}");
    assert_eq!(fs::read(&installed).unwrap(), original);
}

#[test]
fn package_managed_installs_can_check_but_cannot_replace_their_binaries() {
    let fixture = TempDir::new().unwrap();
    let fixture = fixture.path();
    let bin = fixture.join("bin");
    fs::create_dir(&bin).unwrap();
    executable(&bin.join("gh"), include_bytes!("fixtures/update-gh.sh"));

    let original = fs::read(env!("CARGO_BIN_EXE_roci")).unwrap();
    for (relative, manager) in [
        ("node_modules/roci/bin", "npm"),
        ("Cellar/roci/bin", "Homebrew"),
        ("scoop/apps/roci/current", "Scoop"),
        ("mise/installs/roci/current", "mise"),
    ] {
        let install_dir = fixture.join(relative);
        fs::create_dir_all(&install_dir).unwrap();
        let installed = install_dir.join("roci");
        executable(&installed, &original);

        let result = invoke(&installed, fixture, "view-fail", &[]);
        assert_eq!(result.status.code(), Some(1), "{manager}: {result:?}");
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(&format!("Use {manager} to update"))
        );
        assert!(String::from_utf8_lossy(&result.stderr)
            .contains("next step: update through that package manager"));

        let result = invoke(&installed, fixture, "ok", &["--check"]);
        assert!(result.status.success(), "{manager}: {result:?}");
        assert!(String::from_utf8_lossy(&result.stdout).contains("is available"));
        assert_eq!(fs::read(&installed).unwrap(), original);
    }
}

fn stage_release(fixture: &Path) -> Vec<u8> {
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
    let new = format!("#!/bin/sh\nprintf '%s\\n' '{}'\n", version_after_current());
    executable(&fixture.join("roci"), &new);
    assert!(Command::new("tar")
        .current_dir(fixture)
        .args(["-czf", &archive, "roci"])
        .status()
        .unwrap()
        .success());
    let sum = digest(&SHA256, &fs::read(fixture.join(&archive)).unwrap());
    let sum: String = sum
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    fs::write(fixture.join("SHA256SUMS"), format!("{sum}  {archive}\n")).unwrap();
    let sbom = format!(
        "{{\"bomFormat\":\"CycloneDX\",\"metadata\":{{\"component\":{{\"name\":\"roci\",\"version\":\"{}\",\"hashes\":[{{\"alg\":\"SHA-256\",\"content\":\"{sum}\"}}],\"properties\":[{{\"name\":\"roci:artifact\",\"value\":\"{archive}\"}}]}}}}}}",
        version_after_current()
    );
    fs::write(
        fixture.join(archive.replace(".tar.gz", ".sbom.json")),
        &sbom,
    )
    .unwrap();
    new.into_bytes()
}

fn stale_stages(bin: &Path) -> Vec<String> {
    fs::read_dir(bin)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".roci-update-"))
        .collect()
}

#[test]
fn killed_update_keeps_previous_binary_and_next_run_recovers() {
    let fixture = TempDir::new().unwrap();
    let fixture = fixture.path();
    let bin = fixture.join("bin");
    fs::create_dir(&bin).unwrap();
    let installed = bin.join("roci");
    let original = fs::read(env!("CARGO_BIN_EXE_roci")).unwrap();
    executable(&installed, &original);
    executable(&bin.join("gh"), include_bytes!("fixtures/update-gh.sh"));
    let new = stage_release(fixture);
    let original_digest = digest(&SHA256, &original);

    // Interrupt (SIGKILL) while the download is in flight: the stage
    // directory is left behind, but the installed binary is untouched
    // and still runs.
    let mut child = update_command(&installed, fixture, "download-sleep")
        .spawn()
        .unwrap();
    for _ in 0..200 {
        if fixture.join("download-started").exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(fixture.join("download-started").exists());
    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!(
        digest(&SHA256, &fs::read(&installed).unwrap()).as_ref(),
        original_digest.as_ref()
    );
    let version = Command::new(&installed).arg("--version").output().unwrap();
    assert_eq!(
        String::from_utf8(version.stdout).unwrap().trim(),
        env!("CARGO_PKG_VERSION")
    );
    assert_eq!(
        stale_stages(&bin).len(),
        1,
        "killed update leaves its stage"
    );

    // A failed update cleans its own stage; the stale one is reclaimed
    // at the start of the next run under the lock.
    let output = invoke(&installed, fixture, "download-fail", &[]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(stale_stages(&bin).is_empty(), "{:?}", stale_stages(&bin));
    assert_eq!(fs::read(&installed).unwrap(), original);

    // Retry succeeds, installs the verified binary, leaves no stages.
    let output = invoke(&installed, fixture, "ok", &[]);
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("Updated roci"));
    assert_eq!(fs::read(&installed).unwrap(), new);
    assert!(stale_stages(&bin).is_empty());
    let version = Command::new(&installed).arg("--version").output().unwrap();
    assert_eq!(
        String::from_utf8(version.stdout).unwrap().trim(),
        version_after_current()
    );
}
