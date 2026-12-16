//! Shared CLI invocation machinery: argument scanning and parsing,
//! rc-file handling, command resolution and aliases, and global options.
//! The engine depends only on command data and OCI core; command groups
//! depend on the engine, never the reverse.

pub mod auth;
pub mod body;
pub mod client;
pub mod command;
pub mod config;
pub mod data_integration;
pub mod datetime;
pub mod dispatch;
pub mod download;
pub mod endpoint;
pub mod env_guard;
pub mod global_options;
pub mod help;
pub mod index;
pub mod input;
pub mod namespace;
pub mod operation;
pub mod output;
pub mod parameters;
pub mod parser;
pub mod pkcs11;
pub mod profile_list;
pub mod query;
pub mod rc;
pub mod redact;
pub mod regions;
pub mod request_id;
pub mod service_error;
pub mod signer;
pub mod table;
pub mod template;
pub mod transport;
pub mod waiter;

pub const REFERENCE_VERSION: &str = "3.98.0";

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[cfg(test)]
mod tests {
    use super::*;

    fn invocation(words: &[&str]) -> (command::Resolved, Vec<String>) {
        let scanned = parser::scan(words.iter().map(|w| w.to_string())).unwrap();
        let rc = rc::RcFile::load(Some("/nonexistent/roci-rc".into()));
        let (resolved, args) = command::resolve(&rc, scanned.rest);
        (resolved, args.collect())
    }

    #[test]
    fn generated_list_resolves_and_parses_without_the_cli() {
        let (resolved, args) = invocation(&[
            "iam",
            "availability-domain",
            "list",
            "--compartment-id",
            "ocid1.tenancy.oc1..example",
        ]);
        assert_eq!(resolved.leaf, Some("iam availability-domain list"));
        let rc = rc::RcFile::load(Some("/nonexistent/roci-rc".into()));
        let values = parameters::parse(
            resolved.leaf.unwrap(),
            &resolved.display,
            &rc,
            args.into_iter(),
            false,
            false,
        )
        .unwrap();
        assert_eq!(values["compartment_id"], ["ocid1.tenancy.oc1..example"]);
    }

    #[test]
    fn missing_unknown_and_help_errors_are_reported_first() {
        let rc = rc::RcFile::load(Some("/nonexistent/roci-rc".into()));
        let (resolved, args) = invocation(&["iam", "availability-domain", "list"]);
        let missing = parameters::parse(
            resolved.leaf.unwrap(),
            &resolved.display,
            &rc,
            args.into_iter(),
            false,
            false,
        );
        assert!(matches!(missing, Err(parameters::Failure::Missing(_))));

        let (resolved, args) = invocation(&["iam", "region", "list", "--bogus"]);
        let unknown = parameters::parse(
            resolved.leaf.unwrap(),
            &resolved.display,
            &rc,
            args.into_iter(),
            false,
            false,
        );
        assert!(matches!(unknown, Err(parameters::Failure::Usage(_))));

        let (group, _) = invocation(&["iam", "region"]);
        assert!(group.help().unwrap().error);
        // Conflicting global flags are rejected during resolution.
        let conflict = global_options::resolve(
            vec!["--no-retry".into(), "--max-retries".into(), "2".into()],
            &rc,
            "iam region list",
        );
        assert!(conflict.is_err());
    }
}
