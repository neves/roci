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
            ExitCode::FAILURE
        }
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
        return Err(format!(
            "query latest release: {}",
            String::from_utf8_lossy(&information.stderr).trim()
        )
        .into());
    }
    let release: Release = serde_json::from_slice(&information.stdout)?;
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

    let stage = tempfile::tempdir_in(directory)?;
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
        ]),
        "download release",
    )?;
    verify_checksum(stage.path(), archive)?;
    require_success(
        github()
            .current_dir(stage.path())
            .args(["attestation", "verify", archive])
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
    println!("Updated roci to {version}");
    Ok(())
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
    let archive_path = directory.join(archive);
    let mut archive = File::open(&archive_path)
        .map_err(|err| format!("read {}: {err}", archive_path.display()))?;
    let mut hash = Context::new(&SHA256);
    let mut buffer = [0; 32768];
    loop {
        let count = archive.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    let actual: String = hash
        .finish()
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if !actual.eq_ignore_ascii_case(expected) {
        return Err("checksum mismatch for release archive".into());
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
}
