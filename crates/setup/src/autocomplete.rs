use crate::Result;
use std::{collections::BTreeSet, env, fs, io::Write, path::Path};

const DECLINED: &str = "Exiting script. Tab completion not set up.";

/// Shells with a completion definition, in documented order. These
/// are exactly the shells the `setup autocomplete` installer has
/// always supported; generation does not expand that set.
pub const SUPPORTED_SHELLS: [&str; 2] = ["bash", "powershell"];

const BASH_SCRIPT: &str = r#"_oci_completion() {
    local word
    COMPREPLY=()
    while IFS= read -r word; do
        COMPREPLY+=("$word")
    done < <(COMP_WORDS="${COMP_WORDS[*]}" COMP_CWORD="$COMP_CWORD" _OCI_COMPLETE=complete "$1")
    return 0
}

complete -F _oci_completion -o default oci roci
"#;

const POWERSHELL_SCRIPT: &str = r#"Register-ArgumentCompleter -Native -CommandName oci,roci -ScriptBlock {
    param($wordToComplete, $commandAst, $cursorPosition)
    $words = $commandAst.ToString().Substring(0, $cursorPosition - $commandAst.Extent.StartOffset)
    $saved = $env:COMP_WORDS, $env:COMP_CWORD, $env:_OCI_COMPLETE
    try {
        $env:COMP_WORDS = $words
        $env:COMP_CWORD = [string]([regex]::Matches($words.TrimEnd(), '\S+').Count - [int]($wordToComplete -ne ''))
        $env:_OCI_COMPLETE = 'complete'
        & ($commandAst.GetCommandName())
    } finally {
        $env:COMP_WORDS, $env:COMP_CWORD, $env:_OCI_COMPLETE = $saved
    }
}
"#;

/// The completion definition for `shell`, byte-identical to the
/// script the installer writes, or `None` for an unsupported shell.
/// Pure generation: no files are read or written.
pub fn script(shell: &str) -> Option<&'static str> {
    match shell {
        "bash" => Some(BASH_SCRIPT),
        "powershell" => Some(POWERSHELL_SCRIPT),
        _ => None,
    }
}

pub fn complete() -> bool {
    if env::var("_OCI_COMPLETE").as_deref() != Ok("complete") {
        return false;
    }
    let words = env::var("COMP_WORDS").unwrap_or_default();
    let Some(cursor) = env::var("COMP_CWORD")
        .ok()
        .and_then(|word| word.parse::<usize>().ok())
    else {
        return true;
    };
    let words: Vec<_> = words.split_whitespace().collect();
    if cursor == 0 || cursor > words.len() {
        return true;
    }
    let prefix = words.get(cursor).copied().unwrap_or_default();
    let options = include_str!("../../../data/global-options.txt");
    let globals = || options.lines().filter_map(|row| row.split_once(' '));
    let mut previous = words[1..cursor].iter().copied();
    let mut path = Vec::new();
    let mut leaf = false;
    let mut local = Vec::<roci_cli_engine::parameters::Param>::new();
    while let Some(word) = previous.next() {
        let flag = word.split('=').next().unwrap();
        if let Some((_, kind)) = globals().find(|(name, _)| *name == flag) {
            if kind == "value" && flag == word && previous.next().is_none() {
                return true;
            }
        } else if leaf {
            if flag == word
                && local
                    .iter()
                    .any(|p| !p.flag && p.flags.iter().any(|name| name == flag))
                && previous.next().is_none()
            {
                return true;
            }
        } else if !word.starts_with('-') {
            path.push(word);
            if let Some(command) = roci_cli_engine::index::lookup(&path.join(" ")) {
                leaf = true;
                local = roci_cli_engine::parameters::for_leaf(command);
            }
        }
    }

    if prefix.starts_with('-') {
        let mut flags: BTreeSet<String> = globals().map(|(flag, _)| flag.to_owned()).collect();
        flags.extend(local.into_iter().flat_map(|param| param.flags));
        for flag in flags.into_iter().filter(|f| f.starts_with(prefix)) {
            println!("{flag}");
        }
    } else if !leaf {
        let parent = if path.is_empty() {
            String::new()
        } else {
            format!("{} ", path.join(" "))
        };
        let children: BTreeSet<_> = include_str!("../../../data/commands.txt")
            .lines()
            .filter_map(|command| command.strip_prefix(&parent)?.split_whitespace().next())
            .filter(|child| child.starts_with(prefix))
            .collect();
        for child in children {
            println!("{child}");
        }
    }
    true
}

fn append(path: &Path, marker: &str, source: &str) -> Result<bool> {
    let exists = match fs::read_to_string(path) {
        Ok(contents) => contents.contains(marker),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(error) => return Err(error.into()),
    };
    if !exists {
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        writeln!(file, "\n{source}")?;
    }
    Ok(!exists)
}

#[cfg(unix)]
pub fn install() -> Result<()> {
    use std::{
        io,
        os::unix::fs::{symlink, PermissionsExt},
        path::PathBuf,
    };

    const NAME: &str = "oci_autocomplete.sh";
    fn realpath(path: &Path) -> io::Result<PathBuf> {
        match path.canonicalize() {
            Ok(path) => Ok(path),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let parent = realpath(path.parent().ok_or(error)?)?;
                Ok(parent.join(path.file_name().unwrap()))
            }
            Err(error) => Err(error),
        }
    }
    fn read(question: &str) -> Result<String> {
        super::line(&format!("\n===> {question}"))
            .ok_or_else(|| "EOFError: EOF when reading a line".into())
    }

    println!("To set up autocomplete, we would update few lines in rc/bash_profile file.");
    let oci = super::absolute(&super::oci_home()?)?;
    let home = oci.parent().unwrap();
    let mut profiles = [home.join(".bashrc"), home.join(".bash_profile")];
    profiles.rotate_left(usize::from(cfg!(target_os = "macos")));
    let default = profiles.iter().find(|path| path.is_file());
    let candidate = &profiles[0];
    let mut selected = None;
    if default.is_none() {
        loop {
            let answer = read(&format!(
                "Could not automatically find a suitable file to use. Create {} now? (Y/n): ",
                candidate.display()
            ))?;
            match answer.to_ascii_lowercase().as_str() {
                "y" | "" => {
                    fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(candidate)?;
                    selected = Some(candidate.clone());
                    break;
                }
                "n" => break,
                _ => {}
            }
        }
    }
    let selected = match selected {
        Some(path) => path,
        None => {
            let question =
                "Enter a path to an rc file to update (file will be created if it does not exist)";
            let answer = if let Some(default) = default {
                read(&format!(
                    "{question} (leave blank to use '{}'): ",
                    default.display()
                ))?
            } else {
                read(&format!("{question}: "))?
            };
            if !answer.is_empty() {
                super::expand_at_home(&answer, &oci)
            } else {
                default
                    .cloned()
                    .ok_or("CLIInstallError: No suitable profile file found.")?
            }
        }
    };

    let rc = realpath(&super::absolute(&selected)?)?;
    if !rc.is_file() {
        println!("-- Automatically created rc file at '{}'", rc.display());
    }
    let script = oci.join("bin").join(NAME);
    let link = home.join("lib").join(NAME);
    let quoted = link
        .to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('$', "\\$")
        .replace('`', "\\`");
    let source = format!("[[ -e \"{quoted}\" ]] && source \"{quoted}\"");
    println!("Using tab completion script at: {}", script.display());
    if !super::confirm(
        &format!(
            "We need to add a few lines to your {} file. Please confirm this is ok.",
            rc.display()
        ),
        true,
    )? {
        println!("{DECLINED}");
        return Ok(());
    }

    let install_script = || -> Result<()> {
        fs::create_dir_all(script.parent().unwrap())?;
        let mut staged = tempfile::NamedTempFile::new_in(script.parent().unwrap())?;
        staged.write_all(BASH_SCRIPT.as_bytes())?;
        staged
            .as_file()
            .set_permissions(fs::Permissions::from_mode(0o644))?;
        staged.persist(&script)?;
        let parent = link.parent().unwrap();
        fs::create_dir_all(parent)?;
        let temporary = tempfile::tempdir_in(parent)?;
        let pending = temporary.path().join(NAME);
        symlink(&script, &pending)?;
        fs::rename(&pending, &link)?;
        Ok(())
    };
    if install_script().is_err() {
        println!("Unable to symlink ~/lib/oci_autocomplete.sh to {source}. \nAdd '{source}' to your rc file and restart your terminal for the changes to take effect.");
        return Ok(());
    }
    if !append(&rc, "lib/oci_autocomplete.sh", &source)? {
        println!("It looks like tab completion for oci is already configured in {}. If you want to re-run the setup command please remove the line containing 'oci_autocomplete.sh' from {} and run oci setup authenticate again.\n", rc.display(), rc.display());
    }
    println!("Success! \n Restart your terminal or Run '{source}' for the changes to take effect.");
    Ok(())
}

#[cfg(windows)]
pub fn install() -> Result<()> {
    use std::{path::PathBuf, process::Command};

    const NAME: &str = "OciTabExpansion.ps1";
    let script = super::oci_home()?.join("bin").join(NAME);
    println!("Using tab completion script at: {}", script.display());
    let output = Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; $PROFILE",
        ])
        .output()?;
    if !output.status.success() {
        return Err("Could not locate the PowerShell profile".into());
    }
    let profile = PathBuf::from(String::from_utf8(output.stdout)?.trim());
    if !super::confirm(&format!("To set up autocomplete, we need to add a few lines to your Powershell profile: {}. Please confirm this is ok.", profile.display()), true)? {
        println!("{DECLINED}");
        return Ok(());
    }
    fs::create_dir_all(script.parent().unwrap())?;
    fs::write(&script, POWERSHELL_SCRIPT)?;
    if let Some(parent) = profile.parent() {
        fs::create_dir_all(parent)?;
    }
    let escaped = script.to_string_lossy().replace('\'', "''");
    if append(&profile, NAME, &format!(". '{escaped}'"))? {
        println!("Success!\nReload your Powershell profile or restart your shell for the changes to take effect.");
    } else {
        println!(
            "It looks like tab completion for oci is already configured in {}.",
            profile.display()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_generation_is_deterministic_and_shell_scoped() {
        for shell in SUPPORTED_SHELLS {
            let generated = script(shell).expect("supported shell");
            assert_eq!(generated, script(shell).unwrap());
            assert!(generated.contains("roci"), "{shell}");
            // No status or warning text rides along in the script.
            assert!(!generated.contains("Success"), "{shell}");
            assert!(!generated.contains("Exiting"), "{shell}");
        }
        assert!(script("bash")
            .unwrap()
            .contains("complete -F _oci_completion"));
        assert!(script("powershell")
            .unwrap()
            .contains("Register-ArgumentCompleter"));
        for unsupported in ["zsh", "fish", "pwsh", "BASH", ""] {
            assert_eq!(script(unsupported), None, "{unsupported}");
        }
    }
}
