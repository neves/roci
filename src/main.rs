mod client;
mod config;
mod endpoint;
mod help;
mod index;
mod namespace;
mod output;
mod service_error;
mod signer;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
mod regions;

use std::{env, process::ExitCode};

const REFERENCE_VERSION: &str = "3.98.0";

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let first = args.next();
    if matches!(first.as_deref(), Some("--version" | "-v")) {
        println!("{REFERENCE_VERSION}");
        return ExitCode::SUCCESS;
    }
    let mut args = first.into_iter().chain(args).peekable();
    let mut parts = Vec::new();
    while let Some(arg) = args.next_if(|s| !s.starts_with('-')) {
        parts.push(arg);
    }
    let path = parts.join(" ");
    let leaf = index::lookup(&path);
    let help_flag = matches!(
        args.peek().map(String::as_str),
        Some("--help" | "-h" | "-?")
    );
    if help_flag || (leaf.is_none() && args.peek().is_none()) {
        if let Some(text) = help::lookup(&path) {
            if !path.is_empty() && leaf.is_none() {
                eprint!("{text}");
                return ExitCode::from(2);
            }
            print!("{text}");
            return ExitCode::SUCCESS;
        }
    }
    let op = match leaf {
        Some("iam region list") => &regions::LIST,
        Some("os ns get") => &namespace::GET,
        Some(known) => {
            eprintln!("roci: {known} is not implemented yet");
            return ExitCode::from(3);
        }
        _ => {
            eprintln!("Usage: roci --version | iam region list | os ns get [OPTIONS]");
            return ExitCode::from(2);
        }
    };
    let options = match client::Options::parse(args) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(2);
        }
    };
    if options.no_retry && options.max_retries != 0 {
        print!("Usage: oci [OPTIONS] [COMMAND] [ARGS]...\n\nError: The option --max-retries is not applicable when using the --no-retry flag.\n\nFor OCI CLI commands and parameters suggestion, auto completion and other useful features, try the Interactive mode by typing `oci -i`.\n");
        return ExitCode::from(2);
    }
    match client::execute(op, options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
