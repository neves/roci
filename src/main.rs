mod client;
mod config;
mod endpoint;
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
    let op = match (
        first.as_deref(),
        args.next().as_deref(),
        args.next().as_deref(),
    ) {
        (Some("iam"), Some("region"), Some("list")) => &regions::LIST,
        (Some("os"), Some("ns"), Some("get")) => &namespace::GET,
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
