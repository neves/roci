mod auth;
mod body;
mod client;
mod command_search;
mod compatibility;
mod completion;
mod config;
mod data_flow;
mod doctor;
mod endpoint;
mod firewall;
mod functions;
mod input;
mod instance;
mod oke;
mod operation;
mod output;
mod parameters;
mod pkcs11;
mod profile_current;
mod profile_diagnose;
mod resource;
mod rover;
mod signer;
mod transport;
mod update;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
mod release;

use roci_cli_engine::{command, global_options, parser, rc, template, waiter};
use std::{env, process::ExitCode};

const REFERENCE_VERSION: &str = "3.98.0";

/// One resolved invocation handed to its registered handler.
struct Invocation<'a> {
    op: &'a operation::Operation,
    operations: &'a std::collections::HashMap<&'static str, operation::Operation>,
    options: global_options::Options,
    values: &'a parameters::Values,
    display: &'a str,
    path: &'a str,
}

/// Generated commands execute from command data through the engine.
/// Retired per group as custom behavior migrates (tickets 08-15).
struct GeneratedHandler;

impl roci_cli_engine::dispatch::Handler<Invocation<'_>> for GeneratedHandler {
    fn handle(&self, invocation: Invocation<'_>) -> Result<()> {
        client::execute(
            invocation.op,
            invocation.operations,
            invocation.options,
            invocation.values,
            invocation.display,
            invocation.path,
        )
    }
}

/// Object Storage operations owned by `roci-object-storage`
/// (tickets 08-10): copy, head, restore, restore-status, put,
/// resume-put, bulk-delete, bulk-delete-versions, bulk-upload,
/// bulk-download and sync. They execute through the existing shared
/// client path, whose hooks delegate to the group crate.
struct ObjectStorageHandler;

impl roci_cli_engine::dispatch::Handler<Invocation<'_>> for ObjectStorageHandler {
    fn handle(&self, invocation: Invocation<'_>) -> Result<()> {
        client::execute(
            invocation.op,
            invocation.operations,
            invocation.options,
            invocation.values,
            invocation.display,
            invocation.path,
        )
    }
}

/// Compute commands owned by `roci-compute` (ticket 12):
/// volume-attachment list and instance list-vnics, registered and
/// validated by the group, executed through the shared engine path.
/// Database commands owned by `roci-database` (ticket 13): database
/// listing and patch preflight, executed through the shared engine
/// path whose hooks delegate to the group crate.
struct DatabaseHandler;

impl roci_cli_engine::dispatch::Handler<Invocation<'_>> for DatabaseHandler {
    fn handle(&self, invocation: Invocation<'_>) -> Result<()> {
        client::execute(
            invocation.op,
            invocation.operations,
            invocation.options,
            invocation.values,
            invocation.display,
            invocation.path,
        )
    }
}

struct ComputeHandler;

impl roci_cli_engine::dispatch::Handler<Invocation<'_>> for ComputeHandler {
    fn handle(&self, invocation: Invocation<'_>) -> Result<()> {
        client::execute(
            invocation.op,
            invocation.operations,
            invocation.options,
            invocation.values,
            invocation.display,
            invocation.path,
        )
    }
}

/// Browser login for setup bootstrap, over the Session group; setup
/// itself never imports it (ticket 14).
struct BootstrapLogin;

struct PendingBootstrapLogin(roci::session::login::Login);

impl roci_setup::bootstrap::PendingLogin for PendingBootstrapLogin {
    fn finish(self: Box<Self>) -> roci_setup::Result<roci_setup::bootstrap::BootstrapSession> {
        roci_session::renew::complete_login(self.0).map(|session| {
            roci_setup::bootstrap::BootstrapSession {
                region: session.region,
                key: session.key,
                tenant: session.tenant,
                user: session.user,
                token: session.token,
            }
        })
    }
}

impl roci_setup::bootstrap::LoginProvider for BootstrapLogin {
    fn start(
        &self,
        region: &str,
    ) -> std::result::Result<
        Box<dyn roci_setup::bootstrap::PendingLogin>,
        roci_setup::bootstrap::LoginFailure,
    > {
        roci::session::login::Login::start(region, 8181)
            .map(|login| {
                Box::new(PendingBootstrapLogin(login))
                    as Box<dyn roci_setup::bootstrap::PendingLogin>
            })
            .map_err(|error| {
                if error.contains("not a valid region") {
                    roci_setup::bootstrap::LoginFailure::InvalidRegion
                } else {
                    roci_setup::bootstrap::LoginFailure::Stdout(error)
                }
            })
    }
}

/// The owner label for a canonical leaf: the migrated command group
/// that claims it, or the generated-command fallback executed by the
/// engine from command data. Groups are checked in registration
/// order; the ownership tests prove no leaf is claimed by two groups,
/// so the order never silently resolves a conflict. Error-only and
/// legacy executable paths return before dispatch and never reach
/// this selection.
fn owner_of(canonical: &str) -> &'static str {
    if roci_object_storage::owns(canonical) {
        "roci-object-storage"
    } else if roci_database::owns(canonical) {
        "roci-database"
    } else if roci_compute::owns(canonical) {
        "roci-compute"
    } else {
        "generated"
    }
}

/// The handler registered for an owner label from `owner_of`.
fn handler_for<'a>(
    owner: &str,
) -> Box<dyn roci_cli_engine::dispatch::Handler<Invocation<'a>> + 'a> {
    match owner {
        "roci-object-storage" => Box::new(ObjectStorageHandler),
        "roci-database" => Box::new(DatabaseHandler),
        "roci-compute" => Box::new(ComputeHandler),
        _ => Box::new(GeneratedHandler),
    }
}

fn main() -> ExitCode {
    if roci_setup::autocomplete::complete() {
        return ExitCode::SUCCESS;
    }
    let mut args = env::args().skip(1).peekable();
    if args.next_if_eq("update").is_some() {
        return update::run(args);
    }
    let mut invocation = match parser::scan(args) {
        Ok(parsed) => parsed,
        Err(err) => {
            eprintln!("{err}");
            return ExitCode::from(2);
        }
    };
    if invocation.prompt || env::var_os("OCI_CLI_AUTO_PROMPT").is_some() {
        if let Err(status) = invocation.prompt_once() {
            return status;
        }
    }
    if invocation.version {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    if let Some(info) = invocation.info {
        return release::run(info);
    }
    if let Err(status) = global_options::validate(invocation.global.clone()) {
        return status;
    }
    let mut rc = rc::RcFile::load(invocation.rc_file.clone());
    if let Some(profile) = rc.select(invocation.profile.clone()) {
        invocation.global.extend(["--profile".into(), profile]);
    }
    // Local extension, registered separately from the pinned OCI
    // routes (like `roci update`): never resolved through the OCI
    // command inventory.
    if invocation
        .rest
        .first()
        .is_some_and(|word| word == "compatibility")
    {
        return compatibility::run(&rc, &invocation.rest[1..], invocation.help);
    }
    if invocation
        .rest
        .first()
        .is_some_and(|word| word == "completion")
    {
        return completion::run(&invocation.rest[1..], invocation.help);
    }
    if invocation
        .rest
        .first()
        .is_some_and(|word| word == "search-commands")
    {
        return command_search::run(&invocation.rest[1..], invocation.help);
    }
    if invocation.rest.first().is_some_and(|word| word == "doctor") {
        return doctor::run(
            &invocation.global,
            invocation.profile.as_deref(),
            &invocation.rest[1..],
            invocation.help,
        );
    }
    let (command, mut args) = command::resolve(&rc, invocation.rest);
    let path = &command.path;
    let display = &command.display;
    let leaf = command.leaf;
    let mut values = parameters::Values::new();
    if let Some(path) = leaf {
        if invocation.template.is_none() {
            invocation.template = command.template_default(&rc);
        }
        if !invocation.help
            && invocation
                .template
                .as_deref()
                .is_some_and(|name| template::render(path, name))
        {
            return ExitCode::SUCCESS;
        }
        values = match parameters::parse(
            path,
            display,
            &rc,
            args.by_ref(),
            invocation.help,
            roci_object_storage::transfer::is_transfer(path),
        ) {
            Ok(values) => values,
            Err(parameters::Failure::Missing(message))
                if parameters::image_transfer(path)
                    || parameters::log_analytics_group_by_id(path)
                    || path == parameters::OS_MANAGEMENT_ANALYTICS
                    || (path.starts_with("db patch") && path.ends_with(" by-database"))
                    || matches!(path, "os object list" | "os object list-object-versions") =>
            {
                println!("{message}");
                return ExitCode::FAILURE;
            }
            Err(failure) => return failure.report(),
        };
    }
    if (invocation.help || (leaf.is_none() && args.peek().is_none()))
        && command.unknown_diagnostic(args.peek()).is_none()
    {
        let help = command.help().expect("embedded help for resolved command");
        if help.error {
            eprint!("{}", help.text);
            return ExitCode::from(2);
        }
        print!("{}", help.text);
        return ExitCode::SUCCESS;
    }
    // These pinned callbacks fail after option parsing and before authentication.
    let callback_error = operation::error_only(path);
    if let Some(error) = callback_error {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    if path == "profile current" {
        return profile_current::run(&invocation.global, invocation.profile.as_deref());
    }
    if path == "profile list" {
        return roci_cli_engine::profile_list::run(
            &invocation.global,
            invocation.profile.as_deref(),
        );
    }
    if path == "profile diagnose" {
        return profile_diagnose::run(&invocation.global, invocation.profile.as_deref());
    }
    if path == "setup config" {
        return roci_setup::run(display, roci_setup::configure());
    }
    if path == "setup keys" {
        return roci_setup::run(display, roci_setup::keys(&values));
    }
    if path == "setup autocomplete" {
        return roci_setup::run(display, roci_setup::autocomplete::install());
    }
    if path == "setup bootstrap" {
        return roci_setup::run(
            display,
            roci_setup::bootstrap::run(&values, invocation.global, &rc, display, &BootstrapLogin),
        );
    }
    let resolved = leaf.and_then(|known| {
        operation::resolve(
            known,
            roci_object_storage::transfer::transfer_operation(known),
            |operations| {
                roci_compute::register(leaf, operations);
            },
        )
        .map(|(operations, key)| (known, operations, key))
    });
    let (operations, key) = match (leaf, resolved) {
        (Some(_), Some((_, operations, key))) => (operations, key),
        (Some(known), None) => {
            eprintln!("roci: {known} is not implemented yet");
            return ExitCode::from(3);
        }
        _ => {
            let (message, stdout) = command
                .unknown_diagnostic(args.peek())
                .expect("unknown command diagnostic");
            if stdout {
                println!("{message}");
            } else {
                eprintln!("{message}");
            }
            return ExitCode::from(2);
        }
    };
    let op = &operations[key.as_str()];
    if matches!(
        path.as_str(),
        "goldengate deployment create" | "goldengate deployment update"
    ) {
        if let Err(message) = parameters::deployment(path.ends_with(" create"), &mut values) {
            eprintln!("{message}");
            return ExitCode::FAILURE;
        }
    }
    if op.name == "write_sandbox_file"
        && values.contains_key("file") == values.contains_key("local_file")
    {
        eprintln!("UsageError: Specify exactly one of --file or --local-file");
        return ExitCode::FAILURE;
    }
    if let Err(message) = roci_compute::validate(path, &values) {
        eprintln!("{message}");
        return ExitCode::FAILURE;
    }
    if matches!(op.name, "put_attachment" | "put_awr_hub_object") {
        let file = &values["file"][0];
        let name = if op.name == "put_awr_hub_object" && values.contains_key("name") {
            values["name"][0].clone()
        } else if file == "-" {
            if op.name == "put_awr_hub_object" {
                eprintln!(
                    "UsageError: Option \"--name\" must be provided when reading object from stdin"
                );
                return ExitCode::FAILURE;
            }
            "<stdin>".to_owned()
        } else {
            std::path::Path::new(file)
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        };
        values.insert("upload_name".into(), vec![name]);
    }
    if let Err(message) = functions::prepare(path, &mut values) {
        println!("{message}");
        return ExitCode::FAILURE;
    }
    if let Err(error) = firewall::prepare(path, &mut values) {
        return error.report();
    }
    if matches!(
        path.as_str(),
        "data-flow application create"
            | "data-flow application update"
            | "data-flow run create"
            | "data-flow run submit"
    ) {
        if let Err(message) = data_flow::prepare(&mut values) {
            println!("{message}");
            return ExitCode::FAILURE;
        }
    }
    if path == "db backup list" {
        let supplied = |name| values.get(name).is_some_and(|values| !values[0].is_empty());
        let message = match (supplied("compartment_id"), supplied("database_id")) {
            (false, false) => Some("--compartment-id or --database-id must be provided"),
            (true, true) => {
                Some("You can only specify one of either --compartment-id or --database-id option")
            }
            _ => None,
        };
        if let Some(message) = message {
            println!("UsageError: {message}");
            return ExitCode::FAILURE;
        }
    }
    let log_group_error = if parameters::log_analytics_group_by_id(path) {
        [
            ("namespace_name", "namespace-name"),
            ("log_group_id", "log-analytics-log-group-id"),
        ]
        .into_iter()
        .find(|(option, _)| values.get(*option).is_some_and(|v| v[0].trim().is_empty()))
        .map(|(_, flag)| {
            format!("UsageError: Parameter --{flag} cannot be whitespace or empty string")
        })
    } else {
        None
    };
    if let Some(message) = log_group_error.as_ref().filter(|_| op.method != "DELETE") {
        println!("{message}");
        return ExitCode::FAILURE;
    }
    if path == "database-migration connection create-oracle-connection"
        && values.contains_key("sshkey_file")
        && values.get("ssh_key").is_some_and(|v| !v[0].is_empty())
    {
        eprintln!("Usage: oci {display} \n           [OPTIONS]\n\nError: Cannot specify both --sshkey-file and --ssh-key.");
        return ExitCode::FAILURE;
    }
    if path == "vault secret create-base64" {
        let auto = values
            .get("enable_auto_generation")
            .is_some_and(|v| v[0] == "true");
        let content = values
            .get("secret_content_content")
            .is_some_and(|v| !v[0].is_empty());
        let error = match (auto,content) {
            (false, false) => Some("Must specify either --secret-content-content or set --enable-auto-generation to true."),
            (true, true) => Some("Cannot specify both --secret-content-content and set --enable-auto-generation to true at the same time"),
            (true, false) if !values.contains_key("secret_generation_context") => Some("Must specify --secret-generation-context with --enable-auto-generation set to true."),
            _ => None,
        };
        if let Some(message) = error {
            eprintln!("UsageError: {message}");
            return ExitCode::FAILURE;
        }
    }
    if path == "iam user api-key upload" {
        let literal = values.get("key").is_some_and(|v| !v[0].is_empty());
        let file = values.get("key_file");
        if literal == file.is_some() {
            let message = if literal {
                "Cannot specify both --key and --key-file."
            } else {
                "Must specify either --key or --key-file."
            };
            eprintln!("Usage: oci {display} [OPTIONS]\n\nError: {message}");
            return ExitCode::FAILURE;
        }
    }
    for &(option, required) in &op.requires {
        if values.contains_key(option) && !values.contains_key(required) {
            eprintln!(
                "UsageError: Cannot specify --{} without --{}",
                option.replace('_', "-"),
                required.replace('_', "-")
            );
            return ExitCode::FAILURE;
        }
    }
    if matches!(
        path.as_str(),
        "os object list" | "os object list-object-versions"
    ) && values
        .get("all_pages")
        .is_some_and(|value| value[0] == "true")
        && values
            .get("limit")
            .is_some_and(|value| path == "os object list" || value[0] != "0")
    {
        println!(
            "UsageError: If you provide the --all option you cannot provide the --limit option"
        );
        return ExitCode::FAILURE;
    }
    if path == "os object list" {
        for (param, wire) in [
            ("namespace", "namespaceName"),
            ("bucket_name", "bucketName"),
        ] {
            if values
                .get(param)
                .is_some_and(|value| value[0].trim().is_empty())
            {
                println!("ValueError: Parameter {wire} cannot be None, whitespace or empty string");
                return ExitCode::FAILURE;
            }
        }
    }
    for &name in &op.nonblank {
        if values
            .get(name)
            .is_some_and(|items| items[0].trim().is_empty())
        {
            let flag = name.replace('_', "-");
            if matches!(
                path.as_str(),
                "bv backup copy"
                    | "bv boot-volume-backup copy"
                    | "generative-ai-data enrichment-jobs cancel"
                    | "iam tag-namespace update"
                    | "model-deployment inference-result predict"
                    | "model-deployment inference-result predict-with-response-stream"
                    | "os object list-object-versions"
                    | "os object reencrypt"
                    | "os object copy"
            ) {
                println!("UsageError: Parameter --{flag} cannot be whitespace or empty string");
                return ExitCode::FAILURE;
            }
            if path.starts_with("rover ") || path.starts_with("iam tag ") {
                eprintln!("UsageError: Parameter --{flag} cannot be whitespace or empty string");
                return ExitCode::FAILURE;
            }
            return parameters::Failure::Usage(format!("Usage: oci {display} [OPTIONS]\n\nError: Parameter --{flag} cannot be whitespace or empty string")).report();
        }
    }
    for &(name, value) in &op.fixed {
        values.insert(name.to_owned(), vec![value.to_owned()]);
    }
    if path == "rover node set-secrets" {
        if let Err(message) = rover::set_secrets::prepare(&mut values) {
            println!("{message}");
            return ExitCode::FAILURE;
        }
    }
    let options = match global_options::resolve(
        invocation.global.into_iter().chain(args).collect(),
        &rc,
        display,
    ) {
        Ok(options) => options,
        Err(code) => return code,
    };
    if !values.contains_key("force") {
        for (fields, message) in &op.confirmation {
            if fields.iter().any(|field| {
                values.get(*field).is_some_and(|v| {
                    op.name != "update_log_analytics_log_group" || !v[0].is_empty()
                })
            }) && !input::confirm(message)
            {
                eprintln!("Abort: ");
                return ExitCode::FAILURE;
            }
        }
    }
    if op.method == "DELETE" {
        let flag = |name: &str| values.get(name).is_some_and(|value| value[0] == "true");
        let empty_bucket = path == "os bucket delete" && flag("empty");
        if flag("dry_run") && !flag("empty") {
            eprintln!("UsageError: The option --dry-run is applicable only when the --empty option is specified");
            return ExitCode::FAILURE;
        }
        // Bucket-empty prompts here when the namespace was supplied,
        // before credentials load. Without one, the reference resolves
        // the namespace first and prompts in the transfer path.
        let namespace_supplied = values
            .get("namespace_name")
            .or_else(|| values.get("namespace"))
            .is_some_and(|value| !value[0].is_empty());
        if !flag("force")
            && !flag("dry_run")
            && (!empty_bucket || namespace_supplied)
            && !input::confirm(if empty_bucket {
                roci_object_storage::transfer::BUCKET_EMPTY_PROMPT
            } else if op.name == "delete_bucket" {
                "Are you sure you want to delete this bucket?"
            } else {
                "Are you sure you want to delete this resource?"
            })
        {
            eprintln!("Abort: ");
            return ExitCode::FAILURE;
        }
        if let Some(message) = log_group_error {
            println!("{message}");
            return ExitCode::FAILURE;
        }
    }
    // One owner per invocation: the executable registers the handler for
    // the resolved leaf and dispatch invokes it at most once.
    let canonical = leaf.expect("resolved leaf");
    let mut registry = roci_cli_engine::dispatch::Registry::new();
    let owner = owner_of(canonical);
    registry
        .register(canonical, owner, handler_for(owner))
        .expect("single handler registration");
    let dispatched = registry.dispatch(
        canonical,
        Invocation {
            op,
            operations: &operations,
            options,
            values: &values,
            display,
            path,
        },
    );
    match dispatched.expect("registered handler") {
        Ok(()) => ExitCode::SUCCESS,
        Err(error)
            if error.is::<roci_session::renew::Declined>() || error.is::<output::SilentError>() =>
        {
            ExitCode::FAILURE
        }
        Err(error) if error.is::<output::StdoutError>() => {
            println!("{}", roci_cli_engine::redact::redact(&error.to_string()));
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("{}", roci_cli_engine::redact::redact(&error.to_string()));
            if error.is::<waiter::Timeout>() {
                ExitCode::from(2)
            } else {
                ExitCode::FAILURE
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    /// Paths the executable handles before dispatch (legacy behavior):
    /// they are never registered and no group claims them.
    const LEGACY_PATHS: [&str; 7] = [
        "profile current",
        "profile diagnose",
        "profile list",
        "setup autocomplete",
        "setup bootstrap",
        "setup config",
        "setup keys",
    ];

    #[test]
    fn every_enabled_operation_has_an_index_entry() {
        let registry = operation::registry();
        for name in registry.keys() {
            assert_eq!(roci_cli_engine::index::lookup(name), Some(*name));
        }
    }

    /// The migrated custom paths with their owning group, reusing each
    /// group's declared command list rather than a second inventory.
    fn migrated() -> Vec<(&'static str, &'static str)> {
        roci_object_storage::COMMANDS
            .iter()
            .map(|path| (*path, "roci-object-storage"))
            .chain(
                roci_database::COMMANDS
                    .iter()
                    .map(|path| (*path, "roci-database")),
            )
            .chain(
                roci_compute::COMMANDS
                    .iter()
                    .map(|path| (*path, "roci-compute")),
            )
            .collect()
    }

    fn group_claims(path: &str) -> Vec<&'static str> {
        [
            ("roci-object-storage", roci_object_storage::owns(path)),
            ("roci-database", roci_database::owns(path)),
            ("roci-compute", roci_compute::owns(path)),
        ]
        .into_iter()
        .filter_map(|(group, claims)| claims.then_some(group))
        .collect()
    }

    #[test]
    fn registered_routes_match_declared_group_ownership() {
        // No pinned leaf is claimed by two groups, so registration
        // order in `owner_of` never silently resolves a conflict.
        for leaf in roci_cli_engine::index::paths() {
            assert!(
                group_claims(leaf).len() <= 1,
                "{leaf} claimed by {:?}",
                group_claims(leaf)
            );
        }
        // The Database predicate claims exactly its declared commands
        // among pinned leaves, and every Object Storage transfer leaf
        // is declared by its group.
        let database_claimed: Vec<_> = roci_cli_engine::index::paths()
            .filter(|leaf| roci_database::owns(leaf))
            .collect();
        assert_eq!(database_claimed, roci_database::COMMANDS);
        for leaf in roci_cli_engine::index::paths()
            .filter(|leaf| roci_object_storage::transfer::is_transfer(leaf))
        {
            assert!(roci_object_storage::COMMANDS.contains(&leaf), "{leaf}");
        }
        // Build the actual registry the way startup does, for every
        // migrated path plus an intentional generated fallback, and
        // cross-check the registered routes and owners.
        assert!(operation::generated("iam availability-domain list").is_some());
        let mut expected = migrated();
        expected.push(("iam availability-domain list", "generated"));
        let mut registry = roci_cli_engine::dispatch::Registry::new();
        for &(path, _) in &expected {
            let owner = owner_of(path);
            registry.register(path, owner, handler_for(owner)).unwrap();
        }
        registry.validate_ownership(&expected).unwrap();
        let mut sorted = expected.clone();
        sorted.sort_unstable();
        assert_eq!(registry.registered(), sorted);
        for &(path, owner) in &migrated() {
            assert_eq!(roci_cli_engine::index::lookup(path), Some(path));
            assert_eq!(group_claims(path), [owner], "{path}");
            assert_eq!(owner_of(path), owner, "{path}");
            assert!(operation::error_only(path).is_none(), "{path}");
            assert!(!LEGACY_PATHS.contains(&path), "{path}");
        }
        // A wrong-group expectation and a missing registration on the
        // actual routes produce precise diagnostics.
        let mut wrong = expected.clone();
        wrong[0].1 = "roci-compute";
        let problems = registry.validate_ownership(&wrong).unwrap_err();
        assert_eq!(
            problems,
            format!(
                "wrong owner for {}: expected roci-compute, registered roci-object-storage",
                wrong[0].0
            )
        );
        let mut partial = roci_cli_engine::dispatch::Registry::new();
        for &(path, _) in expected
            .iter()
            .filter(|(path, _)| *path != "db database list")
        {
            let owner = owner_of(path);
            partial.register(path, owner, handler_for(owner)).unwrap();
        }
        assert_eq!(
            partial.validate_ownership(&expected).unwrap_err(),
            "missing handler registration for db database list: expected owner roci-database"
        );
    }

    #[test]
    fn error_only_and_legacy_paths_stay_outside_dispatch() {
        for path in LEGACY_PATHS {
            assert_eq!(roci_cli_engine::index::lookup(path), Some(path));
            assert!(group_claims(path).is_empty(), "{path}");
            assert!(operation::error_only(path).is_none(), "{path}");
        }
        // Error-only callbacks fail before dispatch; no group owns
        // them and they are not a generated fallback.
        let error_only = "cloud-bridge discovery asset-source create";
        assert!(operation::error_only(error_only).is_some());
        assert!(group_claims(error_only).is_empty());
        assert_eq!(owner_of("iam availability-domain list"), "generated");
    }

    struct Counting(Rc<Cell<usize>>);

    impl roci_cli_engine::dispatch::Handler<&str> for Counting {
        fn handle(&self, _context: &str) -> Result<()> {
            self.0.set(self.0.get() + 1);
            Ok(())
        }
    }

    #[test]
    fn intended_behavior_is_selected_exactly_once() {
        // A supported rc alias resolves to the canonical generated
        // IAM route while keeping the entered spelling for display.
        let home = tempfile::tempdir().unwrap();
        let rc_path = home.path().join("aliases");
        std::fs::write(
            &rc_path,
            "[OCI_CLI_COMMAND_ALIASES]\nls=iam.availability-domain.list\n",
        )
        .unwrap();
        let rc = rc::RcFile::load(Some(rc_path.display().to_string()));
        let (resolved, _) = command::resolve(
            &rc,
            vec!["iam".into(), "availability-domain".into(), "ls".into()],
        );
        assert_eq!(resolved.leaf, Some("iam availability-domain list"));
        assert_eq!(resolved.display, "iam availability-domain ls");
        // Object Storage transfer resolves its operation through the
        // namespace alias, owned by the Object Storage group.
        assert!(roci_object_storage::transfer::is_transfer("os object put"));
        assert_eq!(
            roci_object_storage::transfer::transfer_operation("os object put"),
            "os ns get"
        );
        let routes = [
            ("compute volume-attachment list", "roci-compute"),
            ("os object put", "roci-object-storage"),
            (resolved.leaf.unwrap(), "generated"),
        ];
        let counts: Vec<_> = routes.iter().map(|_| Rc::new(Cell::new(0))).collect();
        let mut registry = roci_cli_engine::dispatch::Registry::new();
        for ((path, owner), calls) in routes.iter().zip(&counts) {
            assert_eq!(owner_of(path), *owner, "{path}");
            registry
                .register(path, owner, Box::new(Counting(calls.clone())))
                .unwrap();
        }
        registry.validate_ownership(&routes).unwrap();
        for (path, _) in routes {
            registry.dispatch(path, "invocation").unwrap().unwrap();
        }
        assert_eq!(
            counts.iter().map(|calls| calls.get()).collect::<Vec<_>>(),
            [1, 1, 1]
        );
        // Re-registering a route under another group is a conflict
        // naming both owners and selects nothing further.
        let duplicate = registry
            .register(
                "compute volume-attachment list",
                "roci-object-storage",
                Box::new(Counting(Rc::new(Cell::new(0)))),
            )
            .unwrap_err();
        assert_eq!(
            duplicate.to_string(),
            "duplicate handler registration for compute volume-attachment list: already owned by roci-compute, cannot also register roci-object-storage"
        );
        assert_eq!(counts[0].get(), 1);
    }
}
