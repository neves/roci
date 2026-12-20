#![cfg(unix)]

use ring::digest::{digest, SHA256};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Child, Command, Output, Stdio},
    sync::RwLock,
};
use tempfile::TempDir;

// A child inherits other test threads' writable file descriptors until exec,
// even with CLOEXEC. Executing one of those files in the meantime fails with
// ETXTBSY. Keep writes and process creation disjoint, including tar and the
// version probes. Release the guard before waiting for the child.
static EXECUTABLES: RwLock<()> = RwLock::new(());

trait FixtureCommand {
    fn fixture_spawn(&mut self) -> Child;
    fn fixture_output(&mut self) -> Output;
}

impl FixtureCommand for Command {
    fn fixture_spawn(&mut self) -> Child {
        let _guard = EXECUTABLES.read().unwrap();
        self.spawn().unwrap()
    }

    fn fixture_output(&mut self) -> Output {
        self.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .fixture_spawn()
            .wait_with_output()
            .unwrap()
    }
}

fn executable(path: &Path, contents: impl AsRef<[u8]>) {
    let _guard = EXECUTABLES.write().unwrap();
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
        .fixture_output()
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
        .fixture_output();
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
        .fixture_spawn()
        .wait()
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
            .fixture_output()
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
        .fixture_output();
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
        .fixture_output();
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

fn stage_release(fixture: &Path) -> (Vec<u8>, String) {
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
        .fixture_spawn()
        .wait()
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
    (new.into_bytes(), archive)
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
    let (new, _archive) = stage_release(fixture);
    let original_digest = digest(&SHA256, &original);

    // Interrupt (SIGKILL) while the download is in flight: the stage
    // directory is left behind, but the installed binary is untouched
    // and still runs.
    let mut child = update_command(&installed, fixture, "download-blocked")
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .fixture_spawn();
    for _ in 0..200 {
        if fixture.join("download-started").exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(fixture.join("download-started").exists());
    child.kill().unwrap();
    // Closing stdin releases the simulated download. Drain its inherited
    // stderr to EOF before inspecting the stage or starting recovery.
    let interrupted = child.wait_with_output().unwrap();
    assert!(!interrupted.status.success());
    assert!(interrupted.stderr.is_empty(), "{interrupted:?}");
    assert_eq!(
        digest(&SHA256, &fs::read(&installed).unwrap()).as_ref(),
        original_digest.as_ref()
    );
    let version = Command::new(&installed).arg("--version").fixture_output();
    assert_eq!(
        String::from_utf8(version.stdout).unwrap().trim(),
        env!("CARGO_PKG_VERSION")
    );
    let stages = stale_stages(&bin);
    assert_eq!(stages.len(), 1, "killed update leaves its stage");
    assert!(
        fs::read_dir(bin.join(&stages[0])).unwrap().next().is_none(),
        "the interrupted download must not copy release files"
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
    let version = Command::new(&installed).arg("--version").fixture_output();
    assert_eq!(
        String::from_utf8(version.stdout).unwrap().trim(),
        version_after_current()
    );
}

// ---------------------------------------------------------------------
// Ticket 95: self-update recovery state transitions.
//
// Independent model derived from src/update.rs, tracking the installed
// artifact separately from staged files.  Order inside one install
// attempt: managed refusal -> release query -> lock -> installed
// version -> reclaim stale stages -> stage -> download -> checksum ->
// SBOM -> attestation (archive, SBOM, SHA256SUMS) -> extract ->
// candidate version -> sync candidate -> rename replace -> directory
// sync (best effort) -> stage cleanup on drop.
//
// Legal states are (Old | NewVerified) x (no stage | stale stage).
// Only Success and KillAfterReplace may change the installed artifact,
// and both imply every verification step already passed.  Paths that
// never reach staging (managed, --check, up-to-date, query/lock/
// installed-version failure, kill before staging) leave a stale stage
// in place; the next attempt that reaches staging reclaims it under
// the lock.  Clean failures and success remove their own stage; a
// kill inside staging or during cleanup leaves a stale stage.
//
// Bounds: all sequences of up to 4 events over the 18-event alphabet
// below (104,976 length-4 sequences) from the initial state, Unix
// rename replacement.  Outside the model: the Windows two-rename
// window (roci.exe briefly absent, roci.previous.exe is the manual
// recovery), power-loss durability beyond the best-effort directory
// sync, a same-directory writer swapping files between verification
// and rename, trust in gh/tar themselves, and cleanup remnants that
// are not `.roci-update-*` directories.  There is no public rollback
// or downgrade transition: NewVerified never returns to Old.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Installed {
    Old,
    NewVerified,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Stage {
    None,
    Stale,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct ModelState {
    installed: Installed,
    stage: Stage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Event {
    ManagedRefusal,
    Check,
    UpToDate,
    QueryFail,
    LockFail,
    InstalledVersionFail,
    DownloadFail,
    ChecksumFail,
    SbomFail,
    AttestationFail,
    ExtractFail,
    CandidateVersionFail,
    SyncFail,
    ReplaceFail,
    KillBeforeStage,
    KillInStage,
    KillAfterReplace,
    Success,
}

const EVENTS: [Event; 18] = [
    Event::ManagedRefusal,
    Event::Check,
    Event::UpToDate,
    Event::QueryFail,
    Event::LockFail,
    Event::InstalledVersionFail,
    Event::DownloadFail,
    Event::ChecksumFail,
    Event::SbomFail,
    Event::AttestationFail,
    Event::ExtractFail,
    Event::CandidateVersionFail,
    Event::SyncFail,
    Event::ReplaceFail,
    Event::KillBeforeStage,
    Event::KillInStage,
    Event::KillAfterReplace,
    Event::Success,
];

/// Returns the next state and whether a *verified* candidate was
/// selected for installation by this event.
fn model_transition(before: ModelState, event: Event) -> (ModelState, bool) {
    use Event::*;
    match event {
        // Never reach staging: installed artifact and any stale
        // stage are both untouched.
        ManagedRefusal | Check | UpToDate | QueryFail | LockFail | InstalledVersionFail
        | KillBeforeStage => (before, false),
        // Reached staging and failed cleanly (including every
        // verification failure): stale stage reclaimed, own stage
        // removed on drop, installed artifact preserved.
        DownloadFail | ChecksumFail | SbomFail | AttestationFail | ExtractFail
        | CandidateVersionFail | SyncFail | ReplaceFail => (
            ModelState {
                installed: before.installed,
                stage: Stage::None,
            },
            false,
        ),
        // Killed with a stage on disk (download through cleanup):
        // previous artifact still installed, stage left stale.
        KillInStage => (
            ModelState {
                installed: before.installed,
                stage: Stage::Stale,
            },
            false,
        ),
        // Killed after the rename but before cleanup/reporting: the
        // verified candidate is already installed, stage left stale.
        KillAfterReplace => (
            ModelState {
                installed: Installed::NewVerified,
                stage: Stage::Stale,
            },
            true,
        ),
        Success => (
            ModelState {
                installed: Installed::NewVerified,
                stage: Stage::None,
            },
            true,
        ),
    }
}

fn check_transition(
    before: ModelState,
    event: Event,
    after: ModelState,
    verified_selected: bool,
) -> Result<(), String> {
    if verified_selected && !matches!(event, Event::Success | Event::KillAfterReplace) {
        return Err(format!("{event:?} selected a candidate before replacement"));
    }
    if after.installed != before.installed {
        if !verified_selected || after.installed != Installed::NewVerified {
            return Err(format!(
                "{event:?} installed an unverified candidate: {before:?} -> {after:?}"
            ));
        }
        if !matches!(event, Event::Success | Event::KillAfterReplace) {
            return Err(format!("{event:?} changed the installed artifact"));
        }
    }
    if matches!(
        event,
        Event::ChecksumFail
            | Event::SbomFail
            | Event::AttestationFail
            | Event::CandidateVersionFail
    ) && after.installed != before.installed
    {
        return Err(format!(
            "verification failure {event:?} did not preserve the installed executable"
        ));
    }
    if before.installed == Installed::NewVerified && after.installed == Installed::Old {
        return Err(format!("{event:?} downgraded the installed artifact"));
    }
    Ok(())
}

/// Tool invocations the model predicts for representative events, in
/// order.  Verification steps after the failing one must not run.
fn predicted_trace(event: Event, archive: &str) -> Vec<String> {
    let view = "gh release view".to_owned();
    let download = "gh release download".to_owned();
    let attest = |subject: &str| format!("gh attestation verify {subject}");
    let sbom = archive.replace(".tar.gz", ".sbom.json");
    let tar = format!("tar -xOzf {archive} roci");
    match event {
        Event::ManagedRefusal => vec![],
        Event::Check | Event::UpToDate | Event::QueryFail => vec![view],
        Event::DownloadFail | Event::ChecksumFail | Event::SbomFail => vec![view, download],
        Event::AttestationFail => vec![view, download, attest(archive)],
        Event::ExtractFail
        | Event::CandidateVersionFail
        | Event::SyncFail
        | Event::ReplaceFail
        | Event::Success => vec![
            view,
            download,
            attest(archive),
            attest(&sbom),
            attest("SHA256SUMS"),
            tar,
        ],
        other => panic!("no fixture trace predicted for {other:?}"),
    }
}

#[test]
fn enumerated_update_sequences_never_install_unverified_candidates() {
    let initial = ModelState {
        installed: Installed::Old,
        stage: Stage::None,
    };
    let mut stack = vec![(initial, 0usize)];
    let mut reachable = std::collections::HashSet::from([initial]);
    let (mut leaves, mut transitions) = (0usize, 0usize);
    let (mut changed, mut verification_failures, mut kill_stale, mut reclaimed) = (0, 0, 0, 0);
    while let Some((state, depth)) = stack.pop() {
        if depth == 4 {
            leaves += 1;
            continue;
        }
        for event in EVENTS {
            let (after, verified) = model_transition(state, event);
            check_transition(state, event, after, verified)
                .unwrap_or_else(|error| panic!("depth {depth} {state:?} {event:?}: {error}"));
            transitions += 1;
            changed += usize::from(after.installed != state.installed);
            verification_failures += usize::from(matches!(
                event,
                Event::ChecksumFail
                    | Event::SbomFail
                    | Event::AttestationFail
                    | Event::CandidateVersionFail
            ));
            kill_stale += usize::from(
                matches!(event, Event::KillInStage | Event::KillAfterReplace)
                    && after.stage == Stage::Stale,
            );
            reclaimed += usize::from(state.stage == Stage::Stale && after.stage == Stage::None);
            reachable.insert(after);
            stack.push((after, depth + 1));
        }
    }
    assert_eq!(leaves, EVENTS.len().pow(4));
    assert_eq!(
        transitions,
        (1..=4).map(|depth| EVENTS.len().pow(depth)).sum::<usize>()
    );
    // All four legal states are reachable, and every interesting
    // transition family actually occurred in the enumeration.
    assert_eq!(reachable.len(), 4, "{reachable:?}");
    assert!(changed > 0 && verification_failures > 0 && kill_stale > 0 && reclaimed > 0);
}

#[test]
fn invariant_checker_rejects_an_invalid_replacement() {
    // Mutant: allow a checksum failure to replace the installed
    // binary with the unverified candidate.  The checker must flag
    // the trace; this is the deliberately broken case for the model.
    let before = ModelState {
        installed: Installed::Old,
        stage: Stage::None,
    };
    let mutant_after = ModelState {
        installed: Installed::NewVerified,
        stage: Stage::None,
    };
    let error = check_transition(before, Event::ChecksumFail, mutant_after, false).unwrap_err();
    assert!(error.contains("unverified"), "{error}");
    // Mutant downgrade is rejected too: no rollback transition exists.
    let error = check_transition(
        ModelState {
            installed: Installed::NewVerified,
            stage: Stage::None,
        },
        Event::Success,
        before,
        true,
    )
    .unwrap_err();
    assert!(
        error.contains("unverified") || error.contains("downgraded"),
        "{error}"
    );
}

fn sha256_hex(bytes: &[u8]) -> String {
    digest(&SHA256, bytes)
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn assert_installed(path: &Path, expected: &[u8], version: &str) {
    let actual = fs::read(path).unwrap();
    assert_eq!(sha256_hex(&actual), sha256_hex(expected), "digest");
    let output = Command::new(path).arg("--version").fixture_output();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), version);
}

fn install_tar_logger(bin: &Path) {
    let real_tar = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|dir| dir.join("tar"))
        .find(|candidate| candidate.is_file())
        .expect("tar on PATH");
    assert!(!real_tar.to_string_lossy().contains('\''));
    executable(
        &bin.join("tar"),
        format!(
            "#!/bin/sh\nif [ -n \"${{UPDATE_LOG:-}}\" ]; then printf 'tar %s\\n' \"$*\" >> \"$UPDATE_LOG\"; fi\nexec '{}' \"$@\"\n",
            real_tar.display()
        ),
    );
}

fn invoke_logged(path: &Path, fixture: &Path, mode: &str, flags: &[&str]) -> (Output, Vec<String>) {
    let log = fixture.join("invocations.log");
    let _ = fs::remove_file(&log);
    let output = update_command(path, fixture, mode)
        .env("UPDATE_LOG", &log)
        .args(flags)
        .fixture_output();
    let trace = fs::read_to_string(&log)
        .unwrap_or_default()
        .lines()
        .map(|line| {
            let words: Vec<_> = line.split_whitespace().collect();
            match words.as_slice() {
                ["gh", "attestation", "verify", subject, ..] => {
                    format!("gh attestation verify {subject}")
                }
                ["gh", "release", verb, ..] => format!("gh release {verb}"),
                _ => line.to_owned(),
            }
        })
        .collect();
    (output, trace)
}

/// Direct-install fixture with logging fake tools; returns
/// (installed path, original bytes, new bytes, archive name).
fn trace_fixture(fixture: &Path) -> (std::path::PathBuf, Vec<u8>, Vec<u8>, String) {
    let bin = fixture.join("bin");
    fs::create_dir(&bin).unwrap();
    executable(&bin.join("gh"), include_bytes!("fixtures/update-gh.sh"));
    install_tar_logger(&bin);
    let installed = bin.join("roci");
    let original = fs::read(env!("CARGO_BIN_EXE_roci")).unwrap();
    executable(&installed, &original);
    let (new, archive) = stage_release(fixture);
    (installed, original, new, archive)
}

#[test]
fn failure_then_retry_trace_matches_model() {
    let fixture = TempDir::new().unwrap();
    let fixture = fixture.path();
    let (installed, original, new, archive) = trace_fixture(fixture);
    let bin = installed.parent().unwrap();

    // Each verification/download failure preserves the installed
    // executable (digest and version) and stops the tool trace at
    // the boundary the model predicts.
    for (mode, event) in [
        ("download-fail", Event::DownloadFail),
        ("bad-digest", Event::ChecksumFail),
        ("sbom-swapped", Event::SbomFail),
        ("attest-fail", Event::AttestationFail),
        ("wrong-version", Event::CandidateVersionFail),
    ] {
        let (output, trace) = invoke_logged(&installed, fixture, mode, &[]);
        assert_eq!(output.status.code(), Some(1), "{mode}: {output:?}");
        assert_eq!(trace, predicted_trace(event, &archive), "{mode}");
        assert_installed(&installed, &original, env!("CARGO_PKG_VERSION"));
        assert!(stale_stages(bin).is_empty(), "{mode}: stage left behind");
    }

    // Retry after the failures installs exactly the verified
    // candidate, with the full predicted invocation order.
    let (output, trace) = invoke_logged(&installed, fixture, "ok", &[]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(trace, predicted_trace(Event::Success, &archive));
    assert_installed(&installed, &new, &version_after_current());
    assert!(stale_stages(bin).is_empty());
}

#[test]
fn interrupted_cleanup_trace_matches_model() {
    let fixture = TempDir::new().unwrap();
    let fixture = fixture.path();
    let (installed, original, new, archive) = trace_fixture(fixture);
    let bin = installed.parent().unwrap().to_owned();
    let seed_stale = || {
        let stale = bin.join(".roci-update-interrupted");
        fs::create_dir(&stale).unwrap();
        fs::write(stale.join("partial.tar.gz"), b"partial").unwrap();
    };

    // A stale stage from a killed update survives --check, which
    // never reaches staging.
    seed_stale();
    let (output, trace) = invoke_logged(&installed, fixture, "ok", &["--check"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(trace, predicted_trace(Event::Check, &archive));
    assert_eq!(stale_stages(&bin).len(), 1);
    assert_installed(&installed, &original, env!("CARGO_PKG_VERSION"));

    // The next install attempt reclaims it under the lock even when
    // that attempt itself fails, and removes its own stage.
    let (output, trace) = invoke_logged(&installed, fixture, "download-fail", &[]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(trace, predicted_trace(Event::DownloadFail, &archive));
    assert!(stale_stages(&bin).is_empty(), "{:?}", stale_stages(&bin));
    assert_installed(&installed, &original, env!("CARGO_PKG_VERSION"));

    // Interrupted cleanup followed by a successful retry: stale
    // stage reclaimed, verified candidate installed, nothing left.
    seed_stale();
    let (output, trace) = invoke_logged(&installed, fixture, "ok", &[]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(trace, predicted_trace(Event::Success, &archive));
    assert!(stale_stages(&bin).is_empty());
    assert_installed(&installed, &new, &version_after_current());
}

#[test]
fn managed_install_trace_matches_model() {
    let fixture = TempDir::new().unwrap();
    let fixture = fixture.path();
    let bin = fixture.join("bin");
    fs::create_dir(&bin).unwrap();
    executable(&bin.join("gh"), include_bytes!("fixtures/update-gh.sh"));
    install_tar_logger(&bin);
    let install_dir = fixture.join("mise/installs/roci/current");
    fs::create_dir_all(&install_dir).unwrap();
    let installed = install_dir.join("roci");
    let original = fs::read(env!("CARGO_BIN_EXE_roci")).unwrap();
    executable(&installed, &original);
    let (_new, archive) = stage_release(fixture);
    let stale = install_dir.join(".roci-update-interrupted");
    fs::create_dir(&stale).unwrap();

    // Refusal happens before any tool invocation; digest, version
    // and even a stale stage are untouched.
    let (output, trace) = invoke_logged(&installed, fixture, "ok", &[]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("Use mise to update"));
    assert_eq!(trace, predicted_trace(Event::ManagedRefusal, &archive));
    assert!(stale.is_dir());
    assert_installed(&installed, &original, env!("CARGO_PKG_VERSION"));

    // --check only queries the release and still replaces nothing.
    let (output, trace) = invoke_logged(&installed, fixture, "ok", &["--check"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(trace, predicted_trace(Event::Check, &archive));
    assert!(stale.is_dir());
    assert_installed(&installed, &original, env!("CARGO_PKG_VERSION"));
}
