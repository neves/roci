use crate::Result;
use ring::digest::{Context, SHA256};
use serde::Deserialize;
use std::{
    env,
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::Read,
    path::Path,
    process::{Command, ExitCode, Stdio},
};

const REPO: &str = "neves/roci";
const WORKFLOW: &str = "neves/roci/.github/workflows/release.yml";
const USAGE: &str = "Usage: roci update [--check]\n\nCheck for or install a verified release of a directly installed roci binary.\n";

pub fn run(args: impl Iterator<Item = String>) -> ExitCode {
    let args = args.collect::<Vec<_>>();
    let check = match args.as_slice() {
        [] => false,
        [flag] if flag == "--check" => true,
        [flag] if matches!(flag.as_str(), "-h" | "--help") => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        _ => {
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match env::current_exe()
        .and_then(fs::canonicalize)
        .map_err(Into::into)
        .and_then(|executable| update(&executable, check))
    {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("roci update: {error}");
            eprintln!(
                "roci update: next step: {}",
                recovery_hint(&error.to_string())
            );
            ExitCode::FAILURE
        }
    }
}

/// Concise recovery guidance per failure family. Guidance never
/// suggests bypassing checksum, SBOM, or attestation verification,
/// and never invokes a package manager automatically.
fn recovery_hint(message: &str) -> &'static str {
    if message.starts_with("Use ") {
        "update through that package manager; `roci update --check` only reports availability and never replaces a package-managed binary"
    } else if message.contains("run GitHub CLI") {
        "install the GitHub CLI (gh), sign in with `gh auth login`, then retry; package-managed installs should update through their package manager"
    } else if message.contains("no release for") {
        "this platform has no published roci release asset; use a supported platform or build from source (`roci update --check` still reports availability)"
    } else if message.contains("checksum")
        || message.contains("SHA256SUMS")
        || message.contains("SBOM")
        || message.contains("attestation")
    {
        "verification failed and the installed binary was not changed; retry the update, and if it persists do not install the download manually - report it instead"
    } else if message.contains("invalid release")
        || message.contains("stable release")
        || message.contains("query latest release")
    {
        "check network access and `gh auth status`, then retry; if it persists, the latest published release may not be a stable roci release yet"
    } else if message.contains("download release") {
        "check network access and `gh auth status`, then retry the update"
    } else if message.contains("extract release binary") {
        "make sure `tar` is installed and on PATH, then retry; the verified download was not installed"
    } else if message.contains("lock the update") {
        "another update may be running; wait for it to finish, make sure the installation directory is writable, then retry"
    } else {
        "make sure the installation directory is writable and no other update is running, then retry; a failed update leaves the previous binary in place"
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Release {
    tag_name: String,
    is_draft: bool,
    is_prerelease: bool,
}

fn update(executable: &Path, check: bool) -> Result<()> {
    if !check {
        if let Some(manager) = package_manager(executable) {
            return Err(format!("Use {manager} to update {}", executable.display()).into());
        }
    }
    let information = github()
        .args([
            "release",
            "view",
            "--repo",
            REPO,
            "--json",
            "tagName,isDraft,isPrerelease",
        ])
        .output()
        .map_err(|err| format!("run GitHub CLI (gh): {err}"))?;
    if !information.status.success() {
        return Err(format!("query latest release failed ({})", information.status).into());
    }
    let release: Release = serde_json::from_slice(&information.stdout)
        .map_err(|err| format!("invalid release metadata: {err}"))?;
    if release.is_draft || release.is_prerelease {
        return Err("expected a published stable release".into());
    }
    let version = release
        .tag_name
        .strip_prefix('v')
        .ok_or("invalid release tag")?;
    let latest = version_parts(version)?;
    let current = env!("CARGO_PKG_VERSION");
    if latest
        <= [
            env!("CARGO_PKG_VERSION_MAJOR")
                .parse()
                .expect("Cargo major version"),
            env!("CARGO_PKG_VERSION_MINOR")
                .parse()
                .expect("Cargo minor version"),
            env!("CARGO_PKG_VERSION_PATCH")
                .parse()
                .expect("Cargo patch version"),
        ]
    {
        println!("roci {current} is up to date");
        return Ok(());
    }
    if check {
        println!("roci {version} is available (installed {current})");
        return Ok(());
    }

    let asset = release_asset(
        env::consts::OS,
        env::consts::ARCH,
        cfg!(target_env = "musl"),
    );
    asset.and_then(|(archive, member)| {
        install(
            executable,
            &release.tag_name,
            version,
            latest,
            &archive,
            member,
        )
    })
}

fn lock_installation(executable: &Path) -> Result<(File, &Path)> {
    let directory = executable
        .parent()
        .ok_or("executable has no parent directory")?;
    // Keep this file in place so concurrent processes always lock the same inode.
    let mut lock_name = OsString::from(".");
    lock_name.push(executable.file_name().ok_or("executable has no filename")?);
    lock_name.push(".update.lock");
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(directory.join(lock_name))?;
    lock.try_lock()
        .map_err(|err| format!("lock the update: {err}"))?;
    Ok((lock, directory))
}

fn install(
    executable: &Path,
    tag: &str,
    version: &str,
    latest: [u32; 3],
    archive: &str,
    member: &str,
) -> Result<()> {
    let (_lock, directory) = lock_installation(executable)?;
    let (installed_version, installed) = executable_version(executable)
        .and_then(|installed| Ok((version_parts(&installed)?, installed)))?;
    if latest <= installed_version {
        println!("roci {installed} is up to date");
        return Ok(());
    }

    // A previous update killed mid-download leaves its stage behind;
    // the lock guarantees no live updater owns it, so reclaim it here
    // instead of accumulating temporary directories beside the binary.
    clean_stale_stages(directory);
    let stage = tempfile::Builder::new()
        .prefix(".roci-update-")
        .tempdir_in(directory)?;
    require_success(
        github().current_dir(stage.path()).args([
            "release",
            "download",
            tag,
            "--repo",
            REPO,
            "--pattern",
            "SHA256SUMS",
            "--pattern",
            archive,
            "--pattern",
            &sbom_name(archive),
        ]),
        "download release",
    )?;
    verify_checksum(stage.path(), archive)?;
    verify_sbom(stage.path(), archive, version)?;
    for subject in [archive, &sbom_name(archive), "SHA256SUMS"] {
        require_success(
            github()
                .current_dir(stage.path())
                .args(["attestation", "verify", subject])
                .args([
                    "--repo",
                    REPO,
                    "--signer-workflow",
                    WORKFLOW,
                    "--source-ref",
                ])
                .arg(format!("refs/tags/{tag}"))
                .arg("--deny-self-hosted-runners")
                .stdout(Stdio::null()),
            "verify release attestation",
        )?;
    }

    let candidate = stage.path().join(member);
    let output = File::create_new(&candidate)?;
    require_success(
        Command::new("tar")
            .current_dir(stage.path())
            .args(["-xOzf", archive, member])
            .stdout(output),
        "extract release binary",
    )?;
    #[cfg(unix)]
    fs::metadata(executable)
        .and_then(|metadata| fs::set_permissions(&candidate, metadata.permissions()))?;
    if executable_version(&candidate)? != version {
        return Err(format!("release binary does not report version {version}").into());
    }
    OpenOptions::new()
        .write(true)
        .open(&candidate)?
        .sync_all()?;

    replace(executable, &candidate)?;
    // Make the rename itself durable before reporting success, so a
    // crash immediately after cannot resurrect the previous binary
    // (or lose the name entirely) on filesystems that need it.  Best
    // effort: the replacement already succeeded, so a sync failure
    // must not turn a completed update into a reported failure.
    #[cfg(unix)]
    let _ = File::open(directory).and_then(|dir| dir.sync_all());
    println!("Updated roci to {version}");
    Ok(())
}

fn clean_stale_stages(directory: &Path) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        if entry
            .file_name()
            .to_string_lossy()
            .starts_with(".roci-update-")
            && entry.path().is_dir()
        {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

fn version_parts(text: &str) -> Result<[u32; 3]> {
    let parts: Vec<_> = text.split('.').collect();
    let [major, minor, patch] = parts.as_slice() else {
        return Err(format!("invalid release version: {text}").into());
    };
    let parse = |part: &str| -> Result<u32> {
        let number: u32 = part.parse()?;
        if number.to_string() != part {
            return Err(format!("invalid release version: {text}").into());
        }
        Ok(number)
    };
    Ok([parse(major)?, parse(minor)?, parse(patch)?])
}

fn release_asset(os: &str, arch: &str, musl: bool) -> Result<(String, &'static str)> {
    const ASSETS: [((&str, &str, bool), &str, &str); 7] = [
        (("linux", "x86_64", false), "linux-x64", "roci"),
        (("linux", "x86_64", true), "linux-x64-musl", "roci"),
        (("linux", "aarch64", false), "linux-arm64", "roci"),
        (("linux", "aarch64", true), "linux-arm64-musl", "roci"),
        (("macos", "x86_64", false), "darwin-x64", "roci"),
        (("macos", "aarch64", false), "darwin-arm64", "roci"),
        (("windows", "x86_64", false), "windows-x64", "roci.exe"),
    ];
    ASSETS
        .iter()
        .find(|(target, _, _)| *target == (os, arch, musl))
        .map(|(_, platform, binary)| (format!("roci-{platform}.tar.gz"), *binary))
        .ok_or_else(|| format!("no release for {os}/{arch}").into())
}

fn package_manager(executable: &Path) -> Option<&'static str> {
    let path = executable
        .to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase();
    if path.contains("/node_modules/") {
        Some("npm")
    } else if path.contains("/cellar/") {
        Some("Homebrew")
    } else if path.contains("/scoop/apps/") || under_env(executable, &["SCOOP", "SCOOP_GLOBAL"]) {
        Some("Scoop")
    } else if path.contains("/mise/installs/") || under_env(executable, &["MISE_DATA_DIR"]) {
        Some("mise")
    } else if path.starts_with("/nix/store/") {
        Some("Nix")
    } else if executable.parent() == Some(Path::new("/usr/bin")) {
        Some("your system package manager")
    } else {
        None
    }
}

fn under_env(path: &Path, names: &[&str]) -> bool {
    names
        .iter()
        .filter_map(env::var_os)
        .filter_map(|directory| fs::canonicalize(directory).ok())
        .any(|directory| path.starts_with(directory))
}

fn executable_version(executable: &Path) -> Result<String> {
    let output = Command::new(executable).arg("--version").output()?;
    if !output.status.success() {
        return Err(format!("{} does not report its version", executable.display()).into());
    }
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

fn github() -> Command {
    let mut command = Command::new("gh");
    command
        .env("GH_HOST", "github.com")
        .env("GH_PROMPT_DISABLED", "1");
    command
}

fn require_success(command: &mut Command, description: &str) -> Result<()> {
    let status = command
        .status()
        .map_err(|error| format!("{description}: {error}"))?;
    if !status.success() {
        return Err(format!("{description} failed ({status})").into());
    }
    Ok(())
}

fn verify_checksum(directory: &Path, archive: &str) -> Result<()> {
    let mut expected = None;
    let manifest = fs::read_to_string(directory.join("SHA256SUMS"))?;
    for line in manifest.lines() {
        let mut fields = line.split_ascii_whitespace();
        let (Some(checksum), Some(name), None) = (fields.next(), fields.next(), fields.next())
        else {
            return Err("invalid SHA256SUMS entry".into());
        };
        if name.trim_start_matches('*') == archive {
            if expected.is_some()
                || checksum.len() != 64
                || !checksum.bytes().all(|b| b.is_ascii_hexdigit())
            {
                return Err("invalid SHA256SUMS checksum for release archive".into());
            }
            expected = Some(checksum);
        }
    }
    let expected = expected.ok_or("release archive missing from SHA256SUMS")?;
    if !sha256_file(&directory.join(archive))?.eq_ignore_ascii_case(expected) {
        return Err("checksum mismatch for release archive".into());
    }
    Ok(())
}

fn sha256_file(path: &Path) -> Result<String> {
    let mut file = File::open(path).map_err(|err| format!("read {}: {err}", path.display()))?;
    let mut hash = Context::new(&SHA256);
    let mut buffer = [0; 32768];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    Ok(hash
        .finish()
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

fn sbom_name(archive: &str) -> String {
    archive.replace(".tar.gz", ".sbom.json")
}

/// The SBOM must describe this exact archive and release version; a
/// swapped or stale SBOM is rejected before replacement.
fn verify_sbom(directory: &Path, archive: &str, version: &str) -> Result<()> {
    let text = fs::read_to_string(directory.join(sbom_name(archive)))
        .map_err(|err| format!("read release SBOM: {err}"))?;
    let sbom: serde_json::Value =
        serde_json::from_str(&text).map_err(|err| format!("parse release SBOM: {err}"))?;
    let component = &sbom["metadata"]["component"];
    let property = |name: &str| {
        component["properties"].as_array().and_then(|properties| {
            properties
                .iter()
                .find(|property| property["name"] == name)
                .and_then(|property| property["value"].as_str())
        })
    };
    let digest = component["hashes"]
        .as_array()
        .and_then(|hashes| {
            hashes
                .iter()
                .find(|hash| hash["alg"] == "SHA-256")
                .and_then(|hash| hash["content"].as_str())
        })
        .unwrap_or_default();
    if sbom["bomFormat"] != "CycloneDX"
        || component["name"] != "roci"
        || component["version"] != version
        || property("roci:artifact") != Some(archive)
        || !digest.eq_ignore_ascii_case(&sha256_file(&directory.join(archive))?)
    {
        return Err("release SBOM does not describe this archive".into());
    }
    Ok(())
}

fn replace(executable: &Path, candidate: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        // Windows permits renaming the running executable but blocks replacing it.
        let backup = executable.with_extension("previous.exe");
        fs::rename(executable, &backup)?;
        if let Err(error) = fs::rename(candidate, executable) {
            fs::rename(&backup, executable).map_err(|restore| {
                format!(
                    "replace failed ({error}); restore {} manually ({restore})",
                    backup.display()
                )
            })?;
            return Err(error.into());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        fs::rename(candidate, executable)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_archives_match_supported_targets() {
        for (os, arch, musl, asset, member) in [
            ("linux", "x86_64", false, "linux-x64", "roci"),
            ("linux", "x86_64", true, "linux-x64-musl", "roci"),
            ("linux", "aarch64", false, "linux-arm64", "roci"),
            ("linux", "aarch64", true, "linux-arm64-musl", "roci"),
            ("macos", "x86_64", false, "darwin-x64", "roci"),
            ("macos", "aarch64", false, "darwin-arm64", "roci"),
            ("windows", "x86_64", false, "windows-x64", "roci.exe"),
        ] {
            assert_eq!(
                release_asset(os, arch, musl).unwrap(),
                (format!("roci-{asset}.tar.gz"), member)
            );
        }
        assert_eq!(
            release_asset("windows", "aarch64", false)
                .unwrap_err()
                .to_string(),
            "no release for windows/aarch64"
        );
    }

    #[test]
    fn recovery_hints_cover_each_failure_family() {
        for (message, hint) in [
            ("Use npm to update /x/roci", "package manager"),
            ("run GitHub CLI (gh): No such file", "gh auth login"),
            (
                "no release for windows/aarch64",
                "no published roci release asset",
            ),
            ("checksum mismatch for release archive", "not changed"),
            ("invalid SHA256SUMS entry", "not changed"),
            ("release SBOM does not describe this archive", "not changed"),
            ("verify release attestation failed", "not changed"),
            ("invalid release tag", "gh auth status"),
            ("expected a published stable release", "gh auth status"),
            (
                "query latest release failed (exit status: 1)",
                "gh auth status",
            ),
            ("download release failed (exit status: 1)", "network access"),
            ("extract release binary failed", "`tar` is installed"),
            ("lock the update: busy", "another update may be running"),
            ("Permission denied (os error 13)", "writable"),
        ] {
            let text = recovery_hint(message);
            assert!(text.contains(hint), "{message}: {text}");
            assert!(!text.contains("skip"), "{message}: {text}");
        }
        // The unsupported-platform diagnostic carries its hint too.
        let error = release_asset("windows", "aarch64", false).unwrap_err();
        assert!(recovery_hint(&error.to_string()).contains("supported platform"));
    }

    #[test]
    fn recognizes_standard_managed_install_paths() {
        for (path, manager) in [
            ("/app/node_modules/roci/bin/roci", "npm"),
            ("/opt/homebrew/Cellar/roci/bin/roci", "Homebrew"),
            ("/home/operator/scoop/apps/roci/current/roci", "Scoop"),
            (
                "/home/operator/.local/share/mise/installs/roci/current/roci",
                "mise",
            ),
            ("/nix/store/pkg-roci/bin/roci", "Nix"),
            ("/usr/bin/roci", "your system package manager"),
        ] {
            assert_eq!(package_manager(Path::new(path)), Some(manager));
        }
        assert_eq!(package_manager(Path::new("/opt/roci/bin/roci")), None);
    }

    #[test]
    fn release_tool_reports_its_step_on_launch_or_exit_failure() {
        let fixture = tempfile::tempdir().unwrap();
        let mut command = Command::new(fixture.path().join("missing-tool"));
        let error = require_success(&mut command, "extract release binary").unwrap_err();
        assert!(error.to_string().starts_with("extract release binary:"));

        let executable = env::current_exe().unwrap();
        require_success(
            Command::new(&executable)
                .arg("--help")
                .stdout(Stdio::null()),
            "show test help",
        )
        .unwrap();
        let error = require_success(
            Command::new(&executable)
                .arg("--invalid-test-flag")
                .stderr(Stdio::null()),
            "run release tool",
        )
        .unwrap_err();
        assert!(error.to_string().starts_with("run release tool failed"));
    }

    #[test]
    fn rejects_nonnumeric_release_components() {
        for version in ["x.0.0", "1.x.0", "1.2.x", "1.2", "01.2.3"] {
            assert!(version_parts(version).is_err(), "{version}");
        }
        assert_eq!(version_parts("1.2.3").unwrap(), [1, 2, 3]);
    }

    #[test]
    fn cannot_lock_an_installation_without_a_named_binary() {
        for (path, message) in [
            ("/", "executable has no parent directory"),
            ("bin/..", "executable has no filename"),
        ] {
            assert_eq!(
                lock_installation(Path::new(path)).unwrap_err().to_string(),
                message
            );
        }
        let fixture = tempfile::tempdir().unwrap();
        let executable = fixture.path().join("roci");
        let lock_path = fixture.path().join(".roci.update.lock");
        fs::create_dir(&lock_path).unwrap();
        assert!(lock_installation(&executable).is_err());
        fs::remove_dir(&lock_path).unwrap();

        let (lock, parent) = lock_installation(&executable).unwrap();
        assert_eq!(parent, fixture.path());
        assert!(lock_installation(&executable)
            .unwrap_err()
            .to_string()
            .starts_with("lock the update:"));
        drop(lock);
        assert!(lock_installation(&executable).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn replacement_preserves_the_existing_binary_on_failure() {
        let fixture = tempfile::tempdir().unwrap();
        let installed = fixture.path().join("roci");
        fs::write(&installed, b"installed binary").unwrap();
        assert!(replace(&installed, &fixture.path().join("missing")).is_err());
        assert_eq!(fs::read(&installed).unwrap(), b"installed binary");
        let candidate = fixture.path().join("candidate");
        fs::write(&candidate, b"updated binary").unwrap();
        replace(&installed, &candidate).unwrap();
        assert_eq!(fs::read(&installed).unwrap(), b"updated binary");
    }
    #[test]
    fn stale_update_stages_are_reclaimed() {
        let fixture = tempfile::tempdir().unwrap();
        let stale = fixture.path().join(".roci-update-AbCdEf");
        fs::create_dir(&stale).unwrap();
        fs::write(stale.join("partial.tar.gz"), b"partial").unwrap();
        let unrelated = fixture.path().join("keep-me");
        fs::create_dir(&unrelated).unwrap();
        let lookalike_file = fixture.path().join(".roci-update-file");
        fs::write(&lookalike_file, b"not a stage").unwrap();
        clean_stale_stages(fixture.path());
        assert!(!stale.exists());
        assert!(unrelated.is_dir());
        assert!(lookalike_file.is_file());
        // A vanished install directory is not an error here; staging
        // itself reports it later.
        clean_stale_stages(&fixture.path().join("missing"));
    }

    #[test]
    fn sbom_must_describe_the_exact_archive_and_version() {
        let fixture = tempfile::tempdir().unwrap();
        let archive = "roci-linux-x64.tar.gz";
        fs::write(fixture.path().join(archive), b"archive bytes").unwrap();
        let digest = sha256_file(&fixture.path().join(archive)).unwrap();
        let write_sbom = |version: &str, artifact: &str, digest: &str| {
            fs::write(
                fixture.path().join(sbom_name(archive)),
                serde_json::json!({
                    "bomFormat": "CycloneDX",
                    "metadata": {"component": {
                        "name": "roci", "version": version,
                        "hashes": [{"alg": "SHA-256", "content": digest}],
                        "properties": [
                            {"name": "roci:artifact", "value": artifact}
                        ]
                    }}
                })
                .to_string(),
            )
            .unwrap();
        };
        write_sbom("1.2.3", archive, &digest);
        verify_sbom(fixture.path(), archive, "1.2.3").unwrap();
        // SBOM swapped from another version.
        write_sbom("1.2.4", archive, &digest);
        assert!(verify_sbom(fixture.path(), archive, "1.2.3").is_err());
        // SBOM for a different platform archive.
        write_sbom("1.2.3", "roci-darwin-arm64.tar.gz", &digest);
        assert!(verify_sbom(fixture.path(), archive, "1.2.3").is_err());
        // Altered digest.
        write_sbom("1.2.3", archive, &"0".repeat(64));
        assert!(verify_sbom(fixture.path(), archive, "1.2.3").is_err());
        // Missing and malformed SBOM.
        fs::remove_file(fixture.path().join(sbom_name(archive))).unwrap();
        assert!(verify_sbom(fixture.path(), archive, "1.2.3").is_err());
        fs::write(fixture.path().join(sbom_name(archive)), "not json").unwrap();
        assert!(verify_sbom(fixture.path(), archive, "1.2.3").is_err());
        // SBOM without digest or artifact property.
        fs::write(
            fixture.path().join(sbom_name(archive)),
            serde_json::json!({
                "bomFormat": "CycloneDX",
                "metadata": {"component": {"name": "roci", "version": "1.2.3"}}
            })
            .to_string(),
        )
        .unwrap();
        assert!(verify_sbom(fixture.path(), archive, "1.2.3").is_err());
        // Valid SBOM but the archive itself is gone.
        write_sbom("1.2.3", archive, &digest);
        fs::remove_file(fixture.path().join(archive)).unwrap();
        assert!(verify_sbom(fixture.path(), archive, "1.2.3").is_err());
    }

    #[test]
    fn altered_checksum_is_rejected() {
        let fixture = tempfile::tempdir().unwrap();
        let archive = "roci-linux-x64.tar.gz";
        fs::write(fixture.path().join(archive), b"archive bytes").unwrap();
        let digest = sha256_file(&fixture.path().join(archive)).unwrap();
        fs::write(
            fixture.path().join("SHA256SUMS"),
            format!("{digest}  {archive}\n"),
        )
        .unwrap();
        verify_checksum(fixture.path(), archive).unwrap();
        fs::write(
            fixture.path().join("SHA256SUMS"),
            format!("{}  {archive}\n", "0".repeat(64)),
        )
        .unwrap();
        assert_eq!(
            verify_checksum(fixture.path(), archive)
                .unwrap_err()
                .to_string(),
            "checksum mismatch for release archive"
        );
    }
}
