use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[path = "support/linux_io_fault.rs"]
mod linux_io_fault;

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn setup_keys_removes_staged_files_after_a_write_error() {
    let home = tempfile::tempdir().unwrap();
    let key_dir = home.path().join(".oci");
    let library = linux_io_fault::compile(home.path());
    let mut command = fixture_command(home.path());
    command
        .env("LD_PRELOAD", library)
        .env("ROCI_TEST_WRITE_PATH_PREFIX", key_dir.join(".tmp"));
    let output = run_setup(command, &["keys", "--passphrase", "fixture"], "");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("Input/output error"));
    let entries: Vec<_> = fs::read_dir(key_dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(entries, [".roci-setup-keys.lock"]);
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn setup_keys_preserves_the_previous_pair_if_private_staging_fails() {
    let home = tempfile::tempdir().unwrap();
    let key_dir = home.path().join(".oci");
    fs::create_dir(&key_dir).unwrap();
    let public = key_dir.join("oci_api_key_public.pem");
    let private = key_dir.join("oci_api_key.pem");
    fs::write(&public, b"old public").unwrap();
    fs::write(&private, b"old private").unwrap();
    let library = linux_io_fault::compile(home.path());
    let mut command = fixture_command(home.path());
    command
        .env("LD_PRELOAD", library)
        .env("ROCI_TEST_WRITE_PATH_PREFIX", key_dir.join(".tmp"))
        .env("ROCI_TEST_WRITE_FAILURE_CALL", "2");
    let output = run_setup(
        command,
        &["keys", "--passphrase", "fixture", "--overwrite"],
        "",
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("Input/output error"));
    assert_eq!(fs::read(public).unwrap(), b"old public");
    assert_eq!(fs::read(private).unwrap(), b"old private");
    assert_eq!(fs::read_dir(key_dir).unwrap().count(), 3);
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn setup_keys_preserves_the_previous_pair_if_public_backup_staging_fails() {
    let home = tempfile::tempdir().unwrap();
    let key_dir = home.path().join(".oci");
    fs::create_dir(&key_dir).unwrap();
    let public = key_dir.join("oci_api_key_public.pem");
    let private = key_dir.join("oci_api_key.pem");
    fs::write(&public, b"old public").unwrap();
    fs::write(&private, b"old private").unwrap();
    let library = linux_io_fault::compile(home.path());
    let mut command = fixture_command(home.path());
    command
        .env("LD_PRELOAD", library)
        .env("ROCI_TEST_WRITE_PATH_PREFIX", key_dir.join(".tmp"))
        .env("ROCI_TEST_WRITE_FAILURE_CALL", "3");
    let output = run_setup(
        command,
        &["keys", "--passphrase", "fixture", "--overwrite"],
        "",
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("Input/output error"));
    assert_eq!(fs::read(public).unwrap(), b"old public");
    assert_eq!(fs::read(private).unwrap(), b"old private");
    assert_eq!(fs::read_dir(key_dir).unwrap().count(), 3);
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn setup_config_does_not_publish_credentials_when_key_staging_fails() {
    let home = tempfile::tempdir().unwrap();
    let key_dir = home.path().join(".oci");
    let library = linux_io_fault::compile(home.path());
    let mut command = fixture_command(home.path());
    command
        .env("LD_PRELOAD", library)
        .env("ROCI_TEST_WRITE_PATH_PREFIX", key_dir.join(".tmp"));
    let output = run_setup(
        command,
        &["config"],
        "\nocid1.user.oc1..fixture\nocid1.tenancy.oc1..fixture\nus-phoenix-1\n\n\n\nN/A\nN/A\n",
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("Input/output error"));
    assert!(!key_dir.join("config").exists());
    assert_eq!(fs::read_dir(key_dir).unwrap().count(), 1);
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn setup_autocomplete_keeps_the_profile_when_script_staging_fails() {
    let home = tempfile::tempdir().unwrap();
    let profile = home.path().join(".bashrc");
    fs::write(&profile, b"# keep\n").unwrap();
    let library = linux_io_fault::compile(home.path());
    let script_directory = home.path().join(".oci/bin");
    let mut command = fixture_command(home.path());
    command
        .env("LD_PRELOAD", library)
        .env("ROCI_TEST_WRITE_PATH_PREFIX", script_directory.join(".tmp"));
    let output = run_setup(command, &["autocomplete"], "\n\n");
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("Unable to symlink"));
    assert_eq!(fs::read(&profile).unwrap(), b"# keep\n");
    assert_eq!(fs::read_dir(script_directory).unwrap().count(), 0);
}

#[cfg(target_os = "linux")]
#[test]
fn setup_autocomplete_rejects_a_relative_home_when_the_working_directory_is_gone() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let mut command = command_in_removed_directory(home.path(), cwd.path());
    command.env("HOME", "relative-home");
    let output = run_setup(command, &["autocomplete"], "");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(!cwd.path().exists());
    assert!(String::from_utf8_lossy(&output.stderr).contains("No such file or directory"));
}

#[cfg(target_os = "linux")]
#[test]
fn setup_bootstrap_rejects_a_relative_home_when_the_working_directory_is_gone() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let mut command = command_in_removed_directory(home.path(), cwd.path());
    command.env("HOME", "relative-home");
    let output = run_setup(command, &["bootstrap", "--profile-name", "BOOT"], "");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(!cwd.path().exists());
    assert!(String::from_utf8_lossy(&output.stderr).contains("No such file or directory"));
}

#[test]
fn setup_bootstrap_reports_an_invalid_global_timeout() {
    let home = tempfile::tempdir().unwrap();
    let output = setup(home.path(), &["bootstrap", "--read-timeout", "wrong"], "");
    // Invalid root option values are rejected before dispatch, as in
    // the pinned reference.
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "Usage: oci [OPTIONS] [COMMAND] [ARGS]...\n\nError: Invalid value for '--read-timeout': 'wrong' is not a valid integer.\n"
    );
    assert!(!home.path().join(".oci").exists());
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn setup_keys_preserves_the_old_pair_when_the_backup_mode_cannot_be_set() {
    let home = tempfile::tempdir().unwrap();
    let key_dir = home.path().join(".oci");
    fs::create_dir(&key_dir).unwrap();
    let public = key_dir.join("oci_api_key_public.pem");
    let private = key_dir.join("oci_api_key.pem");
    fs::write(&public, b"old public").unwrap();
    fs::write(&private, b"old private").unwrap();
    let mut command = fixture_command(home.path());
    command
        .env("LD_PRELOAD", linux_io_fault::compile(home.path()))
        .env("ROCI_TEST_FCHMOD_PATH_PREFIX", key_dir.join(".tmp"));
    let output = run_setup(
        command,
        &["keys", "--passphrase", "fixture", "--overwrite"],
        "",
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("Input/output error"));
    assert_eq!(fs::read(public).unwrap(), b"old public");
    assert_eq!(fs::read(private).unwrap(), b"old private");
    assert_eq!(fs::read_dir(key_dir).unwrap().count(), 3);
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn setup_autocomplete_preserves_the_profile_when_the_script_mode_cannot_be_set() {
    let home = tempfile::tempdir().unwrap();
    let profile = home.path().join(".bashrc");
    let directory = home.path().join(".oci/bin");
    fs::write(&profile, b"# keep\n").unwrap();
    let mut command = fixture_command(home.path());
    command
        .env("LD_PRELOAD", linux_io_fault::compile(home.path()))
        .env("ROCI_TEST_FCHMOD_PATH_PREFIX", directory.join(".tmp"));
    let output = run_setup(command, &["autocomplete"], "\n\n");
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("Unable to symlink"));
    assert_eq!(fs::read(profile).unwrap(), b"# keep\n");
    assert_eq!(fs::read_dir(directory).unwrap().count(), 0);
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn setup_autocomplete_reports_when_the_shell_profile_cannot_be_appended() {
    let home = tempfile::tempdir().unwrap();
    let profile = home.path().join(".bashrc");
    fs::write(&profile, b"# keep\n").unwrap();
    let mut command = fixture_command(home.path());
    command
        .env("LD_PRELOAD", linux_io_fault::compile(home.path()))
        .env("ROCI_TEST_WRITE_PATH_PREFIX", &profile);
    let output = run_setup(command, &["autocomplete"], "\n\n");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("Input/output error"));
    assert_eq!(fs::read(profile).unwrap(), b"# keep\n");
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn setup_keys_preserves_both_keys_when_reading_the_public_backup_fails() {
    let home = tempfile::tempdir().unwrap();
    let directory = home.path().join(".oci");
    fs::create_dir(&directory).unwrap();
    let public = directory.join("oci_api_key_public.pem");
    let private = directory.join("oci_api_key.pem");
    fs::write(&public, b"old public").unwrap();
    fs::write(&private, b"old private").unwrap();
    let mut command = fixture_command(home.path());
    command
        .env("LD_PRELOAD", linux_io_fault::compile(home.path()))
        .env("ROCI_TEST_READ_PATH_PREFIX", &public);
    let output = run_setup(
        command,
        &["keys", "--passphrase", "fixture", "--overwrite"],
        "",
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("Input/output error"));
    assert_eq!(fs::read(public).unwrap(), b"old public");
    assert_eq!(fs::read(private).unwrap(), b"old private");
    assert_eq!(fs::read_dir(directory).unwrap().count(), 3);
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn setup_autocomplete_falls_back_when_a_staging_file_cannot_be_created() {
    let home = tempfile::tempdir().unwrap();
    let profile = home.path().join(".bashrc");
    let directory = home.path().join(".oci/bin");
    fs::write(&profile, b"# keep\n").unwrap();
    let mut command = fixture_command(home.path());
    command
        .env("LD_PRELOAD", linux_io_fault::compile(home.path()))
        .env("ROCI_TEST_CREATE_PATH_PREFIX", directory.join(".tmp"));
    let output = run_setup(command, &["autocomplete"], "\n\n");
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("Unable to symlink"));
    assert_eq!(fs::read(profile).unwrap(), b"# keep\n");
    assert_eq!(fs::read_dir(directory).unwrap().count(), 0);
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn setup_keys_keeps_a_public_destination_created_concurrently() {
    let home = tempfile::tempdir().unwrap();
    let directory = home.path().join(".oci");
    let collision = directory.join("oci_api_key_public.pem");
    let mut command = fixture_command(home.path());
    command
        .env("LD_PRELOAD", linux_io_fault::compile(home.path()))
        .env("ROCI_TEST_WRITE_PATH_PREFIX", directory.join(".tmp"))
        .env("ROCI_TEST_CREATE_DIRECTORY_BEFORE_WRITE", &collision);
    let output = run_setup(command, &["keys", "--passphrase", "fixture"], "");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("File exists"));
    assert!(collision.is_dir());
    assert!(!directory.join("oci_api_key.pem").exists());
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn setup_keys_rolls_back_when_the_private_destination_appears() {
    let home = tempfile::tempdir().unwrap();
    let directory = home.path().join(".oci");
    let collision = directory.join("oci_api_key.pem");
    let mut command = fixture_command(home.path());
    command
        .env("LD_PRELOAD", linux_io_fault::compile(home.path()))
        .env("ROCI_TEST_WRITE_PATH_PREFIX", directory.join(".tmp"))
        .env("ROCI_TEST_CREATE_DIRECTORY_BEFORE_WRITE", &collision);
    let output = run_setup(command, &["keys", "--passphrase", "fixture"], "");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("File exists"));
    assert!(collision.is_dir());
    assert!(!directory.join("oci_api_key_public.pem").exists());
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn setup_keys_preserves_existing_files_when_backup_metadata_fails() {
    let home = tempfile::tempdir().unwrap();
    let directory = home.path().join(".oci");
    fs::create_dir(&directory).unwrap();
    let public = directory.join("oci_api_key_public.pem");
    let private = directory.join("oci_api_key.pem");
    fs::write(&public, b"old public").unwrap();
    fs::write(&private, b"old private").unwrap();
    let mut command = fixture_command(home.path());
    command
        .env("LD_PRELOAD", linux_io_fault::compile(home.path()))
        .env("ROCI_TEST_STAT_PATH_PREFIX", &public);
    let output = run_setup(
        command,
        &["keys", "--passphrase", "fixture", "--overwrite"],
        "",
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("Input/output error"));
    assert_eq!(fs::read(public).unwrap(), b"old public");
    assert_eq!(fs::read(private).unwrap(), b"old private");
    assert_eq!(fs::read_dir(directory).unwrap().count(), 3);
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn setup_autocomplete_does_not_change_the_profile_if_link_staging_cannot_start() {
    let home = tempfile::tempdir().unwrap();
    let profile = home.path().join(".bashrc");
    let links = home.path().join("lib");
    fs::write(&profile, b"# keep\n").unwrap();
    let mut command = fixture_command(home.path());
    command
        .env("LD_PRELOAD", linux_io_fault::compile(home.path()))
        .env("ROCI_TEST_MKDIR_PATH_PREFIX", links.join(".tmp"));
    let output = run_setup(command, &["autocomplete"], "\n\n");
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("Unable to symlink"));
    assert_eq!(fs::read(profile).unwrap(), b"# keep\n");
    assert_eq!(fs::read_dir(links).unwrap().count(), 0);
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn setup_autocomplete_does_not_change_the_profile_if_symlink_creation_fails() {
    let home = tempfile::tempdir().unwrap();
    let profile = home.path().join(".bashrc");
    let script = home.path().join(".oci/bin/oci_autocomplete.sh");
    fs::write(&profile, b"# keep\n").unwrap();
    let mut command = fixture_command(home.path());
    command
        .env("LD_PRELOAD", linux_io_fault::compile(home.path()))
        .env("ROCI_TEST_SYMLINK_SOURCE_PREFIX", &script);
    let output = run_setup(command, &["autocomplete"], "\n\n");
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("Unable to symlink"));
    assert_eq!(fs::read(profile).unwrap(), b"# keep\n");
    assert_eq!(fs::read_dir(home.path().join("lib")).unwrap().count(), 0);
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn setup_autocomplete_reports_an_error_resolving_the_profile_parent() {
    let home = tempfile::tempdir().unwrap();
    let parent = home.path().join("parent");
    let profile = home.path().join(".bashrc");
    fs::create_dir(&parent).unwrap();
    fs::write(&profile, b"# keep\n").unwrap();
    let mut command = fixture_command(home.path());
    command
        .env("LD_PRELOAD", linux_io_fault::compile(home.path()))
        .env("ROCI_TEST_BROKEN_REALPATH", &parent);
    let output = run_setup(command, &["autocomplete"], "parent/missing\n");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("Input/output error"));
    assert_eq!(fs::read(profile).unwrap(), b"# keep\n");
    assert!(!parent.join("missing").exists());
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn setup_autocomplete_reports_an_unresolvable_filesystem_root() {
    let home = tempfile::tempdir().unwrap();
    let profile = home.path().join(".bashrc");
    fs::write(&profile, b"# keep\n").unwrap();
    let mut command = fixture_command(home.path());
    command
        .env("LD_PRELOAD", linux_io_fault::compile(home.path()))
        .env("ROCI_TEST_MISSING_REALPATH", "/");
    let output = run_setup(command, &["autocomplete"], "/\n");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("No such file or directory"));
    assert_eq!(fs::read(profile).unwrap(), b"# keep\n");
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn setup_config_preserves_an_existing_key_when_its_absolute_path_is_unavailable() {
    use rsa::pkcs8::{EncodePrivateKey, LineEnding};

    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("key.pem");
    let key = roci::session::session_key(2048).unwrap();
    let pem = key.to_pkcs8_pem(LineEnding::LF).unwrap();
    fs::write(&path, pem.as_bytes()).unwrap();
    let mut command = fixture_command(home.path());
    command
        .env("LD_PRELOAD", linux_io_fault::compile(home.path()))
        .env("ROCI_TEST_FAIL_GETCWD", "1");
    let output = run_setup(
        command,
        &["config"],
        "\nocid1.user.oc1..fixture\nocid1.tenancy.oc1..fixture\nus-phoenix-1\nn\nkey.pem\n",
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("No such file or directory"));
    assert_eq!(fs::read(path).unwrap(), pem.as_bytes());
    assert!(!home.path().join(".oci/config").exists());
}

#[cfg(all(target_os = "linux", target_env = "gnu", target_endian = "little"))]
#[test]
fn setup_keys_reports_an_entropy_error_without_writing_keys() {
    let home = tempfile::tempdir().unwrap();
    let mut command = fixture_command(home.path());
    command
        .env("LD_PRELOAD", linux_io_fault::compile(home.path()))
        .env("ROCI_TEST_DENY_KEY_ENTROPY", "1");
    let output = run_setup(command, &["keys", "--passphrase", "fixture"], "");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("session key generation failed"));
    assert_eq!(fs::read_dir(home.path().join(".oci")).unwrap().count(), 0);
}

#[cfg(all(target_os = "linux", target_env = "gnu", target_endian = "little"))]
#[test]
fn setup_config_does_not_publish_a_profile_if_key_entropy_is_unavailable() {
    let home = tempfile::tempdir().unwrap();
    let mut command = fixture_command(home.path());
    command
        .env("LD_PRELOAD", linux_io_fault::compile(home.path()))
        .env("ROCI_TEST_DENY_KEY_ENTROPY", "1");
    let output = run_setup(
        command,
        &["config"],
        "\nocid1.user.oc1..fixture\nocid1.tenancy.oc1..fixture\nus-phoenix-1\n\n\n\nN/A\nN/A\n",
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("session key generation failed"));
    assert!(!home.path().join(".oci").exists());
}

#[test]
fn setup_keys_reports_a_key_directory_lock_conflict() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join(".oci");
    fs::create_dir(&dir).unwrap();
    let lock = fs::File::create(dir.join(".roci-setup-keys.lock")).unwrap();
    lock.try_lock().unwrap();
    let output = setup(home.path(), &["keys", "--passphrase", "fixture"], "");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("Could not lock"));
    assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn setup_keys_does_not_replace_key_files_when_staging_cannot_start() {
    let home = tempfile::tempdir().unwrap();
    let directory = home.path().join(".oci");
    let mut command = fixture_command(home.path());
    command
        .env("LD_PRELOAD", linux_io_fault::compile(home.path()))
        .env("ROCI_TEST_CREATE_PATH_PREFIX", directory.join(".tmp"));
    let output = run_setup(command, &["keys", "--passphrase", "fixture"], "");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("Input/output error"));
    assert_eq!(fs::read_dir(directory).unwrap().count(), 1);
}

#[cfg(unix)]
#[test]
fn setup_config_does_not_write_a_profile_that_cannot_represent_the_key_path() {
    let parent = tempfile::tempdir().unwrap();
    let home = parent.path().join("line\nbreak");
    fs::create_dir(&home).unwrap();
    let output = setup(
        &home,
        &["config"],
        "\nocid1.user.oc1..fixture\nocid1.tenancy.oc1..fixture\nus-phoenix-1\n\n\n\nN/A\nN/A\n",
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("Invalid config key path or passphrase")
    );
    assert!(!home.join(".oci/config").exists());
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn setup_config_keeps_a_config_path_created_during_key_staging() {
    let home = tempfile::tempdir().unwrap();
    let directory = home.path().join(".oci");
    let config = directory.join("config");
    let mut command = fixture_command(home.path());
    command
        .env("LD_PRELOAD", linux_io_fault::compile(home.path()))
        .env("ROCI_TEST_WRITE_PATH_PREFIX", directory.join(".tmp"))
        .env("ROCI_TEST_CREATE_DIRECTORY_BEFORE_WRITE", &config);
    let output = run_setup(
        command,
        &["config"],
        "\nocid1.user.oc1..fixture\nocid1.tenancy.oc1..fixture\nus-phoenix-1\n\n\n\nN/A\nN/A\n",
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("Is a directory"));
    assert!(config.is_dir());
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn setup_config_reports_failure_to_create_the_config_directory() {
    let home = tempfile::tempdir().unwrap();
    let config_dir = home.path().join("profiles");
    let mut command = fixture_command(home.path());
    command
        .env("LD_PRELOAD", linux_io_fault::compile(home.path()))
        .env("ROCI_TEST_MKDIR_PATH_PREFIX", &config_dir);
    let output = run_setup(
        command,
        &["config"],
        "profiles/config\nocid1.user.oc1..fixture\nocid1.tenancy.oc1..fixture\nus-phoenix-1\n\n\n\nN/A\nN/A\n",
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("Input/output error"));
    assert!(!config_dir.exists());
}

#[test]
fn setup_keys_accepts_an_empty_output_path_as_the_current_directory() {
    let home = tempfile::tempdir().unwrap();
    let output = setup(home.path(), &["keys", "--output-dir", ""], "N/A\nN/A\n");
    assert!(output.status.success(), "{output:?}");
    assert!(home.path().join("oci_api_key.pem").is_file());
    assert!(home.path().join("oci_api_key_public.pem").is_file());
    assert!(!home.path().join(".oci").exists());
}

fn fixture_command(home: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
    command
        .env_clear()
        .envs(std::env::vars().filter(|(key, _)| key == "LLVM_PROFILE_FILE"))
        .env("HOME", home)
        .env("USERPROFILE", home)
        .current_dir(home);
    command
}

fn setup(home: &Path, args: &[&str], answers: &str) -> Output {
    run_setup(fixture_command(home), args, answers)
}

fn run_setup(mut command: Command, args: &[&str], answers: impl AsRef<[u8]>) -> Output {
    let mut child = command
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
        .write_all(answers.as_ref())
        .unwrap();
    child.wait_with_output().unwrap()
}

#[cfg(target_os = "linux")]
fn command_in_removed_directory(home: &Path, directory: &Path) -> Command {
    let mut command = Command::new("/bin/bash");
    command
        .env_clear()
        .envs(std::env::vars().filter(|(key, _)| key == "LLVM_PROFILE_FILE"))
        .env("HOME", home)
        .env("USERPROFILE", home)
        .current_dir(directory)
        .args([
            "-ec",
            "rmdir -- \"$PWD\"; exec \"$@\"",
            "_",
            env!("CARGO_BIN_EXE_roci"),
        ]);
    command
}

#[cfg(target_os = "linux")]
#[test]
fn setup_config_reports_a_relative_path_from_a_removed_working_directory() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let output = run_setup(
        command_in_removed_directory(home.path(), cwd.path()),
        &["config"],
        "relative-config\n",
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(!cwd.path().exists());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("No such file or directory"),
        "{output:?}"
    );
    assert!(!home.path().join(".oci/config").exists());
}

#[cfg(target_os = "linux")]
#[test]
fn setup_config_cannot_generate_keys_in_a_removed_working_directory() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let output = run_setup(
        command_in_removed_directory(home.path(), cwd.path()),
        &["config"],
        "\nocid1.user.oc1..fixture\nocid1.tenancy.oc1..fixture\nus-phoenix-1\n\nrelative-keys\n",
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(!cwd.path().exists());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("No such file or directory"),
        "{output:?}"
    );
    assert!(!home.path().join(".oci/config").exists());
}

#[cfg(target_os = "linux")]
#[test]
fn setup_autocomplete_rejects_a_relative_profile_from_a_removed_working_directory() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let output = run_setup(
        command_in_removed_directory(home.path(), cwd.path()),
        &["autocomplete"],
        "n\nrelative-profile\n",
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(!cwd.path().exists());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("No such file or directory"),
        "{output:?}"
    );
    assert!(!home.path().join(".oci/config").exists());
}

#[cfg(target_os = "linux")]
#[test]
fn setup_bootstrap_rejects_a_relative_config_from_a_removed_working_directory() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let output = run_setup(
        command_in_removed_directory(home.path(), cwd.path()),
        &[
            "bootstrap",
            "--config-location",
            "relative-config",
            "--profile-name",
            "BOOT",
        ],
        "",
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(!cwd.path().exists());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("No such file or directory"),
        "{output:?}"
    );
    assert!(!home.path().join(".oci/config").exists());
}

#[test]
fn config_resolves_both_explicit_tilde_paths_against_the_same_home() {
    let home = tempfile::tempdir().unwrap();
    let mut command = fixture_command(home.path());
    command.env_remove("HOME");
    let output = run_setup(
        command,
        &["config"],
        "~/configs/../profile\nocid1.user.oc1..fixture\nocid1.tenancy.oc1..fixture\nus-phoenix-1\n\n~/signing\n\nN/A\nN/A\n",
    );
    assert!(output.status.success(), "{output:?}");
    let private = home.path().join("signing/oci_api_key.pem");
    let config = fs::read_to_string(home.path().join("profile")).unwrap();
    assert!(private.is_file());
    assert!(config.contains(&format!("key_file={}", private.display())));
}

#[test]
fn setup_keys_prints_the_fingerprint_of_the_published_public_key() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use md5::{Digest, Md5};

    let home = tempfile::tempdir().unwrap();
    let output = setup(home.path(), &["keys"], "N/A\nN/A\n");
    assert!(output.status.success(), "{output:?}");
    let pem = fs::read_to_string(home.path().join(".oci/oci_api_key_public.pem")).unwrap();
    let encoded: String = pem
        .lines()
        .filter(|line| !line.starts_with("-----"))
        .collect();
    let der = STANDARD.decode(encoded).unwrap();
    let expected = Md5::digest(&der)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join(":");
    assert!(String::from_utf8_lossy(&output.stdout)
        .contains(&format!("Public key fingerprint: {expected}\n")));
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
        "\n\nSTAGING\nWork\nocid1.user.oc1..fixture\nocid1.tenancy.oc1..fixture\nus-ashburn-1\nn\nkey.pem\nwrong\nnon-ascii-é\nfixture\ny\n",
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
    for answers in ["\n", "\n\n", "\nn\n", "\nn\ny\n"] {
        let out = setup(home.path(), &["config"], answers);
        assert_eq!(out.status.code(), Some(1));
        assert_eq!(out.stderr, b"Aborted!\n");
        assert_eq!(fs::read_to_string(&config).unwrap(), original);
    }
}

#[test]
fn config_incomplete_answers_never_write_credentials() {
    let home = tempfile::tempdir().unwrap();
    let prefix = "\nocid1.user.oc1..fixture\n";
    let tenancy = "ocid1.tenancy.oc1..fixture\n";
    let region = "us-ashburn-1\n";
    for tail in [
        String::new(),
        tenancy.to_owned(),
        format!("{tenancy}{region}"),
        format!("{tenancy}{region}y\n"),
        format!("{tenancy}{region}y\n\n"),
        format!("{tenancy}{region}y\n\n\n"),
        format!("{tenancy}{region}n\n"),
    ] {
        let output = setup(home.path(), &["config"], &format!("{prefix}{tail}"));
        assert_eq!(output.status.code(), Some(1), "{tail:?}: {output:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("Aborted!"));
        assert!(!home.path().join(".oci/config").exists());
        assert!(!home.path().join(".oci/oci_api_key.pem").exists());
    }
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

#[cfg(target_os = "linux")]
#[test]
fn setup_keys_uses_hidden_prompts_in_a_terminal() {
    let home = tempfile::tempdir().unwrap();
    let mut child = Command::new("timeout")
        .args(["10", "script", "-q", "-e", "-E", "never", "-c"])
        .arg(r#"exec "$ROCI_SETUP_TEST_BIN" setup keys"#)
        .arg("/dev/null")
        .env("ROCI_SETUP_TEST_BIN", env!("CARGO_BIN_EXE_roci"))
        .env("HOME", home.path())
        .env("USERPROFILE", home.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"N/A\nN/A\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Public key fingerprint:"));
    assert!(!stdout.contains("Password input may be echoed"));
    assert!(home.path().join(".oci/oci_api_key.pem").is_file());
}

#[test]
fn setup_keys_requires_the_passphrase_confirmation_before_writing() {
    let home = tempfile::tempdir().unwrap();
    let output = setup(home.path(), &["keys"], "fixture\n");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("Aborted!"));
    assert!(!home.path().join(".oci/oci_api_key.pem").exists());
}

#[test]
fn setup_keys_reports_an_unset_home_for_tilde_paths() {
    let home = tempfile::tempdir().unwrap();
    let mut command = fixture_command(home.path());
    command.env_remove("HOME").env_remove("USERPROFILE");
    let output = run_setup(command, &["keys", "--passphrase", "fixture"], "");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("Home directory is unavailable"));

    for (path, relative) in [("~", ""), ("~/keys", "keys")] {
        let mut command = fixture_command(home.path());
        command.env_remove("HOME").env_remove("USERPROFILE");
        let output = run_setup(
            command,
            &["keys", "--passphrase", "fixture", "--output-dir", path],
            "",
        );
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("Home directory is unavailable"));

        let output = setup(
            home.path(),
            &["keys", "--passphrase", "fixture", "--output-dir", path],
            "",
        );
        assert!(output.status.success(), "{output:?}");
        assert!(home.path().join(relative).join("oci_api_key.pem").is_file());
    }
}

#[test]
fn setup_keys_preserves_both_files_when_an_overwrite_prompt_ends_at_eof() {
    let home = tempfile::tempdir().unwrap();
    let oci = home.path().join(".oci");
    fs::create_dir(&oci).unwrap();
    let public = oci.join("oci_api_key_public.pem");
    let private = oci.join("oci_api_key.pem");
    fs::write(&public, "old public").unwrap();
    fs::write(&private, "old private").unwrap();
    for answers in ["", "y\n"] {
        let output = setup(home.path(), &["keys", "--passphrase", "fixture"], answers);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("Aborted!"));
        assert_eq!(fs::read_to_string(&public).unwrap(), "old public");
        assert_eq!(fs::read_to_string(&private).unwrap(), "old private");
    }
}

#[test]
fn setup_keys_requires_a_writable_key_lock() {
    let home = tempfile::tempdir().unwrap();
    let oci = home.path().join(".oci");
    fs::create_dir_all(oci.join(".roci-setup-keys.lock")).unwrap();
    let output = setup(home.path(), &["keys", "--passphrase", "fixture"], "");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(!oci.join("oci_api_key.pem").exists());
    assert!(!oci.join("oci_api_key_public.pem").exists());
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
fn keys_rechecks_both_files_after_overwrite_confirmation() {
    use std::io::{BufReader, Read};

    let home = tempfile::tempdir().unwrap();
    let path = home.path();
    let public = path.join("oci_api_key_public.pem");
    let private = path.join("oci_api_key.pem");
    for changed in [&public, &private] {
        fs::write(&public, b"existing public").unwrap();
        fs::write(&private, b"existing private").unwrap();
        let mut child = fixture_command(path)
            .args([
                "setup",
                "keys",
                "--output-dir",
                ".",
                "--passphrase",
                "fixture",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        for key in [&public, &private] {
            let name = key.file_name().unwrap().to_str().unwrap();
            let mut text = Vec::new();
            while !text.ends_with(b"[y/N]: ") {
                let mut byte = [0];
                stdout.read_exact(&mut byte).unwrap();
                text.push(byte[0]);
            }
            assert!(String::from_utf8_lossy(&text).contains(name));
            if key == &private {
                fs::remove_file(changed).unwrap();
                fs::create_dir(changed).unwrap();
            }
            stdin.write_all(b"y\n").unwrap();
        }
        drop(stdin);
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("Expected a regular key file"));
        assert!(changed.is_dir());
        if changed == &public {
            assert_eq!(fs::read(&private).unwrap(), b"existing private");
        } else {
            assert_eq!(fs::read(&public).unwrap(), b"existing public");
        }
        fs::remove_dir(changed).unwrap();
    }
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

#[test]
fn config_validates_locations_profiles_and_existing_keys() {
    use rsa::pkcs8::{EncodePrivateKey, LineEnding};

    let home = tempfile::tempdir().unwrap();
    let oci = home.path().join(".oci");
    fs::create_dir(&oci).unwrap();
    let config = oci.join("config");
    let original = "[DEFAULT]\nregion=us-phoenix-1\n";
    fs::write(&config, original).unwrap();

    for (answers, expected_code, expected) in [
        ("\n\n.\n", 2, "Profile name cannot be '.' or '..'"),
        ("\n\nname/child\n", 2, "Invalid profile name 'name/child'"),
    ] {
        let out = setup(home.path(), &["config"], answers);
        assert_eq!(out.status.code(), Some(expected_code), "{out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(expected),
            "{out:?}"
        );
    }
    let out = setup(home.path(), &["config"], "~\n\nn\nn\n");
    assert!(out.status.success(), "{out:?}");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Config location must be a filename"));
    assert!(stdout.contains("Config creation canceled."));
    assert_eq!(fs::read_to_string(&config).unwrap(), original);

    let key = roci::session::session_key(2048).unwrap();
    fs::write(
        home.path().join("key.pem"),
        key.to_pkcs8_pem(LineEnding::LF).unwrap().as_bytes(),
    )
    .unwrap();
    fs::write(home.path().join("invalid.pem"), "not a private key").unwrap();
    let region = serde_json::json!({
        "realmKey":"oc99", "realmDomainComponent":"example.invalid",
        "regionKey":"TST", "regionIdentifier":"xx-fixture-1"
    });
    let mut command = fixture_command(home.path());
    command
        .env_remove("HOME")
        .env("OCI_REGION_METADATA", region.to_string());
    let out = run_setup(
        command,
        &["config"],
        "\nn\ny\n\nwrong\nocid1.user.oc1..illegal!\nocid1.user.oc1..fixture\nocid1.tenancy.oc1..fixture\nxx-fixture-1\nn\nmissing.pem\ninvalid.pem\n./.oci/../key.pem\n",
    );
    assert!(out.status.success(), "{out:?}");
    let stdout = String::from_utf8_lossy(&out.stdout);
    for message in [
        "Invalid OCID format",
        "No file found at",
        "Could not load file as private key",
        "append an extra line",
    ] {
        assert!(stdout.contains(message), "{message}: {stdout}");
    }
    let saved = fs::read_to_string(config).unwrap();
    assert!(saved.contains("region=xx-fixture-1\n"));
    assert!(saved.contains(&format!(
        "key_file={}\n",
        home.path().join("key.pem").display()
    )));
}

#[test]
fn config_loads_local_region_metadata_and_honors_overwrite_declines() {
    let home = tempfile::tempdir().unwrap();
    let oci = home.path().join(".oci");
    fs::create_dir(&oci).unwrap();
    fs::write(
        oci.join("regions-config.json"),
        r#"[{"regionIdentifier":"xx-fixture-1"},{"realmKey":"oc99","realmDomainComponent":"example.invalid","regionKey":"TST","regionIdentifier":"xx-fixture-1"}]"#,
    ).unwrap();
    let public = oci.join("oci_api_key_public.pem");
    let private = oci.join("oci_api_key.pem");
    fs::write(&public, "previous public").unwrap();
    fs::write(&private, "previous private").unwrap();
    for answers in ["n\n", "y\n\ndifferent\nvalues\nN/A\nN/A\nn\n"] {
        let out = setup(
            home.path(),
            &["config"],
            &format!("\nocid1.user.oc1..fixture\nocid1.tenancy.oc1..fixture\nxx-fixture-1\n\n\n\n{answers}"),
        );
        assert!(out.status.success(), "{out:?}");
        assert!(String::from_utf8_lossy(&out.stdout).contains("Config creation canceled."));
        if answers.starts_with('y') {
            assert!(
                String::from_utf8_lossy(&out.stdout).contains("two entered values do not match")
            );
        }
        assert_eq!(fs::read_to_string(&public).unwrap(), "previous public");
        assert_eq!(fs::read_to_string(&private).unwrap(), "previous private");
        assert!(!oci.join("config").exists());
    }
}

#[test]
fn setup_reports_unreadable_configs_and_missing_home() {
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join("invalid"), [0xff]).unwrap();
    let out = setup(home.path(), &["config"], "invalid\n");
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("valid UTF-8"),
        "{out:?}"
    );

    let mut command = fixture_command(home.path());
    command.env_remove("HOME").env_remove("USERPROFILE");
    let out = run_setup(command, &["config"], "");
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("Home directory is unavailable"));

    let out = run_setup(fixture_command(home.path()), &["config"], [0xff, b'\n']);
    assert_eq!(out.stderr, b"Aborted!\n");

    fs::create_dir(home.path().join(".oci")).unwrap();
    let config = home.path().join(".oci/config");
    fs::write(&config, "no section header\n").unwrap();
    let out = setup(home.path(), &["config"], "\n\n");
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("Config creation canceled."));
    assert_eq!(fs::read_to_string(config).unwrap(), "no section header\n");

    fs::write(
        home.path().join(".oci/config"),
        "[WORK]\nregion=us-phoenix-1\n",
    )
    .unwrap();
    let out = setup(home.path(), &["config"], "\n\nWORK\n");
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("with any existing profile(s): WORK\n"));
}

#[cfg(unix)]
#[test]
fn setup_keys_rejects_invalid_utf8_from_standard_input() {
    let home = tempfile::tempdir().unwrap();
    let output = run_setup(
        fixture_command(home.path()),
        &["keys", "--passphrase-file", "-"],
        [0xff, b'\n'],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("valid UTF-8"));
    assert!(!home.path().join(".oci").exists());
}

#[cfg(unix)]
#[test]
fn setup_reports_non_directory_parents_and_invalid_passphrase_bytes() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path();
    fs::write(path.join("blocker"), "regular file").unwrap();
    fs::write(path.join("bad-pass"), [0xff]).unwrap();

    for args in [
        &["keys", "--passphrase-file", "bad-pass"][..],
        &[
            "keys",
            "--passphrase",
            "fixture",
            "--output-dir",
            "blocker/keys",
        ],
        &[
            "keys",
            "--passphrase",
            "fixture",
            "--key-name",
            "blocker/key",
            "--output-dir",
            ".",
        ],
    ] {
        let out = setup(path, args, "");
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(
            error.contains("Not a directory") || error.contains("valid UTF-8"),
            "{out:?}"
        );
    }
    assert!(!path.join(".oci").exists());
}

#[cfg(unix)]
#[test]
fn config_credential_errors_leave_the_config_unwritten() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path();
    fs::write(path.join("blocker"), "keep").unwrap();
    fs::write(path.join("bad-pem"), [0xff]).unwrap();
    fs::write(
        path.join("encrypted.pem"),
        "-----BEGIN ENCRYPTED PRIVATE KEY-----\n",
    )
    .unwrap();
    fs::create_dir_all(path.join("bad-public/oci_api_key_public.pem")).unwrap();
    fs::create_dir_all(path.join("bad-private/oci_api_key.pem")).unwrap();
    fs::create_dir(path.join("existing")).unwrap();
    let public = path.join("existing/oci_api_key_public.pem");
    let private = path.join("existing/oci_api_key.pem");
    fs::write(&public, "existing public").unwrap();
    fs::write(&private, "existing private").unwrap();

    let identity = "ocid1.user.oc1..fixture\nocid1.tenancy.oc1..fixture\nus-ashburn-1\n";
    for (destination, answers, message) in [
        ("", "y\nblocker/keys\n\n", "Not a directory"),
        ("", "y\nbad-public\n\n", "Expected a regular key file"),
        ("", "y\nbad-private\n\n", "Expected a regular key file"),
        ("", "y\nexisting\n\n", "Aborted!"),
        ("", "y\nexisting\n\ny\nN/A\nN/A\n", "Aborted!"),
        ("", "n\nbad-pem\n", "valid UTF-8"),
        ("", "n\nencrypted.pem\n", "Aborted!"),
        ("", "y\nnew-keys\n\nfixture\nfixture\n", "Aborted!"),
        (
            "new-keys/other-key.pem",
            "y\nnew-keys\nother-key\nN/A\nN/A\n",
            "Config file changed during setup",
        ),
    ] {
        let output = setup(
            path,
            &["config"],
            &format!("{destination}\n{identity}{answers}"),
        );
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(message),
            "{output:?}"
        );
        assert!(!path.join(".oci/config").exists());
    }
    assert_eq!(fs::read_to_string(public).unwrap(), "existing public");
    assert_eq!(fs::read_to_string(private).unwrap(), "existing private");
    assert_eq!(fs::read_to_string(path.join("blocker")).unwrap(), "keep");
    assert!(fs::read_to_string(path.join("new-keys/other-key.pem"))
        .unwrap()
        .starts_with("-----BEGIN PRIVATE KEY-----"));
}

#[test]
fn keys_validates_passphrase_sources_and_replaces_existing_keys() {
    let home = tempfile::tempdir().unwrap();
    for (args, input, expected) in [
        (vec!["--passphrase-file", "."], "", "Is a directory"),
        (
            vec!["--passphrase-file", "missing"],
            "",
            "No such file or directory",
        ),
        (
            vec!["--passphrase-file", "-", "--passphrase", "test"],
            "",
            "Cannot specify both",
        ),
        (
            vec!["--passphrase-file", "-"],
            "\nignored\n",
            "must specify a password in the first line",
        ),
        (
            vec!["--passphrase-file", "-"],
            "  ",
            "must specify a password in the first line",
        ),
    ] {
        let mut setup_args = vec!["keys"];
        setup_args.extend(args);
        let out = setup(home.path(), &setup_args, input);
        assert_eq!(out.status.code(), Some(2), "{out:?}");
        assert!(
            String::from_utf8_lossy(&out.stdout).contains(expected),
            "{out:?}"
        );
    }
    let oci = home.path().join(".oci");
    fs::create_dir(&oci).unwrap();
    let public = oci.join("oci_api_key_public.pem");
    let private = oci.join("oci_api_key.pem");
    fs::write(&public, "old public").unwrap();
    fs::create_dir(&private).unwrap();
    let args = ["keys", "--passphrase", "fixture", "--overwrite"];
    let out = setup(home.path(), &args, "");
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("Expected a regular key file"));
    assert_eq!(fs::read_to_string(&public).unwrap(), "old public");
    fs::remove_dir(&private).unwrap();
    fs::write(&private, "old private").unwrap();

    let out = setup(home.path(), &args, "");
    assert!(out.status.success(), "{out:?}");
    assert!(fs::read_to_string(public)
        .unwrap()
        .starts_with("-----BEGIN PUBLIC KEY-----"));
    assert!(fs::read_to_string(private)
        .unwrap()
        .starts_with("-----BEGIN ENCRYPTED PRIVATE KEY-----"));
}

#[test]
fn completion_resolves_commands_flags_and_value_positions() {
    let home = tempfile::tempdir().unwrap();
    for (words, cursor, expected) in [
        ("roci ses", "1", "session\n"),
        ("roci --region", "2", ""),
        ("roci --region us-phoenix-1 setup au", "4", "autocomplete\n"),
        ("roci --region=us-phoenix-1 setup au", "3", "autocomplete\n"),
        ("roci --unknown setup au", "3", "autocomplete\n"),
        ("roci setup keys --passphrase-file", "4", ""),
        (
            "roci setup keys --passphrase-file test --passphrase-f",
            "5",
            "--passphrase-file\n",
        ),
        ("roci setup keys name", "3", ""),
        ("roci setup", "0", ""),
        ("roci setup", "8", ""),
        ("roci setup", "invalid", ""),
    ] {
        let out = fixture_command(home.path())
            .env("_OCI_COMPLETE", "complete")
            .env("COMP_WORDS", words)
            .env("COMP_CWORD", cursor)
            .output()
            .unwrap();
        assert!(out.status.success(), "{words}: {out:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "{words}");
    }
}

#[cfg(unix)]
#[test]
fn autocomplete_handles_profile_selection_and_filesystem_errors() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path();
    let out = setup(path, &["autocomplete"], "");
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("EOF when reading a line"));

    let out = setup(path, &["autocomplete"], "n\n\n");
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("No suitable profile"));

    let out = setup(path, &["autocomplete"], "invalid\ny\nn\n");
    assert!(out.status.success(), "{out:?}");
    let created = path.join(if cfg!(target_os = "macos") {
        ".bash_profile"
    } else {
        ".bashrc"
    });
    assert!(created.is_file());
    assert!(String::from_utf8_lossy(&out.stdout).contains("Tab completion not set up"));
    assert!(!path.join(".oci/bin/oci_autocomplete.sh").exists());
    fs::remove_file(&created).unwrap();
    fs::create_dir(&created).unwrap();
    let out = setup(path, &["autocomplete"], "y\n");
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(created.is_dir());
    fs::remove_dir(&created).unwrap();

    let profile = path.join(".bash_profile");
    fs::write(&profile, "# fixture\n").unwrap();
    fs::write(path.join("lib"), "block symlink directory").unwrap();
    let out = setup(path, &["autocomplete"], "\n\n");
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("Unable to symlink"));
    assert_eq!(fs::read_to_string(&profile).unwrap(), "# fixture\n");
    fs::remove_file(path.join("lib")).unwrap();

    let out = setup(path, &["autocomplete"], "not-created\n\n");
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("Automatically created rc file"));
    assert!(fs::read_to_string(path.join("not-created"))
        .unwrap()
        .contains("lib/oci_autocomplete.sh"));

    fs::write(path.join("bad-encoding"), [0xff]).unwrap();
    let out = setup(path, &["autocomplete"], "bad-encoding\n\n");
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("valid UTF-8"));

    let out = setup(path, &["autocomplete"], "bad-encoding/child\n");
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("Not a directory"));

    let out = setup(path, &["autocomplete"], "missing/child\n\n");
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(!path.join("missing").exists());

    let link = path.join("lib/oci_autocomplete.sh");
    fs::remove_file(&link).unwrap();
    fs::create_dir(&link).unwrap();
    let out = setup(path, &["autocomplete"], "\n\n");
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("Unable to symlink"));
    assert_eq!(fs::read_to_string(profile).unwrap(), "# fixture\n");
}

#[cfg(unix)]
#[test]
fn autocomplete_aborts_without_changing_a_profile() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path();
    let mut no_home = fixture_command(path);
    no_home.env_remove("HOME").env_remove("USERPROFILE");
    let output = run_setup(no_home, &["autocomplete"], "");
    assert!(String::from_utf8_lossy(&output.stderr).contains("Home directory is unavailable"));

    let output = setup(path, &["autocomplete"], "n\n");
    assert!(String::from_utf8_lossy(&output.stderr).contains("EOF when reading a line"));

    let profile = path.join(".bash_profile");
    fs::write(&profile, b"# keep\n").unwrap();
    for answers in ["", "\n"] {
        let output = setup(path, &["autocomplete"], answers);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert_eq!(fs::read(&profile).unwrap(), b"# keep\n");
    }

    let script_dir = path.join(".oci/bin");
    fs::create_dir_all(&script_dir).unwrap();
    let script = script_dir.join("oci_autocomplete.sh");
    fs::create_dir(&script).unwrap();
    let output = setup(path, &["autocomplete"], "\n\n");
    assert!(String::from_utf8_lossy(&output.stdout).contains("Unable to symlink"));
    assert!(script.is_dir());
    assert_eq!(fs::read(&profile).unwrap(), b"# keep\n");

    fs::remove_dir(&script).unwrap();
    fs::remove_dir(&script_dir).unwrap();
    fs::write(&script_dir, "keep").unwrap();
    let output = setup(path, &["autocomplete"], "\n\n");
    assert!(String::from_utf8_lossy(&output.stdout).contains("Unable to symlink"));
    assert_eq!(fs::read_to_string(&script_dir).unwrap(), "keep");
    assert_eq!(fs::read(&profile).unwrap(), b"# keep\n");
}
