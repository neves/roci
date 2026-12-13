mod config;
mod endpoint;
mod service_error;
mod signer;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
mod regions;

use std::{env, process::ExitCode};

const REFERENCE_VERSION: &str = "3.98.0";

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    match args.next().as_deref() {
        Some("--version" | "-v") => {
            println!("{REFERENCE_VERSION}");
            ExitCode::SUCCESS
        }
        Some("iam")
            if args.next().as_deref() == Some("region")
                && args.next().as_deref() == Some("list") =>
        {
            let options = match regions::Options::parse(args) {
                Ok(options) => options,
                Err(error) => {
                    eprintln!("{error}");
                    return ExitCode::from(2);
                }
            };
            match regions::list(options) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("{error}");
                    ExitCode::FAILURE
                }
            }
        }
        _ => {
            eprintln!("Usage: roci --version | iam region list [--config-file PATH] [--profile NAME] [--endpoint URL]");
            ExitCode::from(2)
        }
    }
}
