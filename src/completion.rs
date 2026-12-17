//! `roci completion <shell>`: a local extension command, registered
//! separately from the pinned OCI routes (like `roci doctor`). It
//! prints the supported shell's completion definition to stdout —
//! the same script `setup autocomplete` installs — without
//! modifying shell startup files or any other file, and without
//! network access. Status text never enters the script.
//!
//! Exit status: 0 on success, 2 for usage errors, including an
//! unsupported shell.

use std::{io::Write, process::ExitCode};

const USAGE: &str = "\
Usage: roci completion <shell>

Print the shell completion definition for <shell> to stdout, for
example `roci completion bash >> ~/.bashrc` or
`roci completion powershell >> $PROFILE`. Supported shells: bash,
powershell. The script is the same one `roci setup autocomplete`
installs; generation modifies no startup file and no other file.

Exit status: 0 = script printed, 2 = usage error (including an
unsupported shell).
";

/// Entry point from the executable. `args` are the words after
/// `completion`; global options were already extracted by the
/// parser scan, so exactly one shell selector remains.
pub fn run(args: &[String], help: bool) -> ExitCode {
    run_to(args, help, &mut std::io::stdout().lock())
}

fn run_to(args: &[String], help: bool, out: &mut dyn Write) -> ExitCode {
    if help {
        print!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let [shell] = args else {
        eprint!("{USAGE}");
        return ExitCode::from(2);
    };
    let Some(script) = roci_setup::autocomplete::script(shell) else {
        eprintln!(
            "roci completion: unsupported shell '{shell}' (supported: {})",
            roci_setup::autocomplete::SUPPORTED_SHELLS.join(", ")
        );
        eprint!("{USAGE}");
        return ExitCode::from(2);
    };
    // Stdout carries only the script, byte for byte.
    match write_script(script, out) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("roci completion: could not write completion script: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Write exactly the script bytes; a write failure is an error,
/// never a silently truncated definition reported as success.
fn write_script(script: &str, out: &mut dyn Write) -> std::io::Result<()> {
    out.write_all(script.as_bytes()).and_then(|()| out.flush())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FailingWriter;
    impl Write for FailingWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::Error::other("flush failed"))
        }
    }

    #[test]
    fn write_is_exact_and_reports_failure() {
        let script = roci_setup::autocomplete::script("bash").unwrap();
        let mut out = Vec::new();
        write_script(script, &mut out).unwrap();
        assert_eq!(out, script.as_bytes());
        assert!(write_script(script, &mut FailingWriter).is_err());
        // The entry point maps a write failure to exit 1, never a
        // truncated script reported as success.
        assert_eq!(
            run_to(&["bash".to_owned()], false, &mut FailingWriter),
            ExitCode::FAILURE
        );
        let mut out = Vec::new();
        assert_eq!(
            run_to(&["bash".to_owned()], false, &mut out),
            ExitCode::SUCCESS
        );
        assert_eq!(out, script.as_bytes());
    }
}
