mod auth;
mod body;
mod client;
mod config;
mod data_flow;
mod data_integration;
mod datetime;
mod download;
mod endpoint;
mod firewall;
mod functions;
mod help;
mod index;
mod input;
mod instance;
mod namespace;
mod object_storage;
mod oke;
mod operation;
mod output;
mod parameters;
mod parser;
mod pkcs11;
mod profile_current;
mod profile_diagnose;
mod profile_list;
mod query;
mod rc;
mod resource;
mod service_error;
mod setup;
mod signer;
mod table;
mod template;
mod transport;
mod update;
mod waiter;

#[cfg(test)]
pub(crate) static PROFILE_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
pub(crate) struct ProfileEnvGuard(Vec<(&'static str, Option<std::ffi::OsString>)>);

#[cfg(test)]
impl ProfileEnvGuard {
    pub(crate) fn new(names: &[&'static str]) -> Self {
        Self(
            names
                .iter()
                .map(|name| (*name, std::env::var_os(name)))
                .collect(),
        )
    }

    pub(crate) fn set(&self, name: &'static str, value: impl AsRef<std::ffi::OsStr>) {
        unsafe { std::env::set_var(name, value) };
    }

    pub(crate) fn remove(&self, name: &'static str) {
        unsafe { std::env::remove_var(name) };
    }
}

#[cfg(test)]
impl Drop for ProfileEnvGuard {
    fn drop(&mut self) {
        for (name, value) in &self.0 {
            if let Some(value) = value {
                unsafe { std::env::set_var(name, value) };
            } else {
                unsafe { std::env::remove_var(name) };
            }
        }
    }
}
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
mod regions;
mod release;
mod renew;
mod request_id;

use std::{env, process::ExitCode};

const REFERENCE_VERSION: &str = "3.98.0";

fn main() -> ExitCode {
    if setup::autocomplete::complete() {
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
        return info.run();
    }
    let mut rc = rc::RcFile::load(invocation.rc_file.clone());
    if let Some(profile) = rc.select(invocation.profile.clone()) {
        invocation.global.extend(["--profile".into(), profile]);
    }
    let mut args = invocation.rest.into_iter().peekable();
    let mut parts = Vec::new();
    let mut spelling = Vec::new();
    while let Some(arg) = args.next_if(|s| !s.starts_with('-')) {
        parts.push(rc.command(&parts.join(" "), &arg));
        spelling.push(arg);
        if index::lookup(&parts.join(" ")).is_some() {
            break;
        }
    }
    let path = parts.join(" ");
    let display = spelling.join(" ");
    let leaf = index::lookup(&path);
    let mut values = parameters::Values::new();
    if let Some(path) = leaf {
        if invocation.template.is_none() {
            let default = |name: &str| rc.value(&display, &[name.to_owned()]);
            invocation.template =
                if default("generate-full-command-json-input").is_some_and(client::truthy) {
                    Some(String::new())
                } else {
                    default("generate-param-json-input").map(str::to_owned)
                };
        }
        if !invocation.help
            && invocation
                .template
                .as_deref()
                .is_some_and(|name| template::render(path, name))
        {
            return ExitCode::SUCCESS;
        }
        values = match parameters::parse(path, &display, &rc, args.by_ref(), invocation.help) {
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
    if invocation.help || (leaf.is_none() && args.peek().is_none()) {
        if let Some(text) = help::lookup(&path) {
            let text = text.replacen(
                &format!("Usage: oci {path}"),
                &format!("Usage: oci {display}"),
                1,
            );
            if !path.is_empty() && leaf.is_none() {
                eprint!("{text}");
                return ExitCode::from(2);
            }
            print!("{text}");
            return ExitCode::SUCCESS;
        }
    }
    // These pinned callbacks fail after option parsing and before authentication.
    let callback_error = include_str!("../data/error-only.tsv")
        .lines()
        .map(|line| line.split_once('\t').expect("error-only route and message"))
        .find_map(|(command, error)| (path == command).then_some(error));
    if let Some(error) = callback_error {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    if path == "profile current" {
        return profile_current::run(&invocation.global, invocation.profile.as_deref());
    }
    if path == "profile list" {
        return profile_list::run(&invocation.global, invocation.profile.as_deref());
    }
    if path == "profile diagnose" {
        return profile_diagnose::run(&invocation.global, invocation.profile.as_deref());
    }
    if path == "setup config" {
        return setup::run(&display, setup::configure());
    }
    if path == "setup keys" {
        return setup::run(&display, setup::keys(&values));
    }
    if path == "setup autocomplete" {
        return setup::run(&display, setup::autocomplete::install());
    }
    if path == "setup bootstrap" {
        return setup::run(
            &display,
            setup::bootstrap::run(&values, invocation.global, &rc, &display),
        );
    }
    let mut operations = operation::registry();
    if let Some(known) = leaf {
        if let Some(op) = operation::generated(known) {
            operations.insert(known, op);
        }
    }
    register_rover_node_read(leaf, &mut operations);
    register_volume_attachment_list(leaf, &mut operations);
    let op = match leaf {
        Some(known) => match operations.get(object_storage::transfer_operation(known)) {
            Some(op) => op,
            None => {
                eprintln!("roci: {known} is not implemented yet");
                return ExitCode::from(3);
            }
        },
        _ => {
            let unknown = parts
                .first()
                .or_else(|| args.peek())
                .expect("empty invocation shows help");
            eprintln!(
                "Usage: oci [OPTIONS] [COMMAND] [ARGS]...\n\nError: No such command '{unknown}'."
            );
            return ExitCode::from(2);
        }
    };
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
    if path == "compute volume-attachment list"
        && !values
            .get("compartment_id")
            .is_some_and(|value| !value[0].is_empty())
        && !values
            .get("instance_id")
            .is_some_and(|value| !value[0].is_empty())
    {
        eprintln!("UsageError: Either --compartment-id or --instance-id has to be provided");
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
    if let Err(message) = functions::prepare(&path, &mut values) {
        println!("{message}");
        return ExitCode::FAILURE;
    }
    if let Err(error) = firewall::prepare(&path, &mut values) {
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
    let log_group_error = if parameters::log_analytics_group_by_id(&path) {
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
        let super_user = values
            .get("super_user_password")
            .is_some_and(|value| value[0] == "true");
        let unlock = values
            .get("unlock_passphrase")
            .is_some_and(|value| value[0] == "true");
        for (enabled, name, prompt, error) in [
            (
                super_user || !super_user && !unlock,
                "super_user_password",
                "Enter super_user_password (minimum 8 characters): ",
                "UsageError: Super user password cannot be whitespace or empty string",
            ),
            (
                unlock || !super_user && !unlock,
                "unlock_passphrase",
                "Enter unlock_passphrase (minimum 8 characters): ",
                "UsageError: Unlock passphrase cannot be whitespace or empty string",
            ),
        ] {
            if !enabled {
                continue;
            }
            let secret = match input::confirmed_secret(prompt) {
                Ok(secret) if !secret.is_empty() => secret,
                Ok(_) => {
                    println!("{error}");
                    return ExitCode::FAILURE;
                }
                Err(_) => {
                    println!("EOFError: ");
                    return ExitCode::FAILURE;
                }
            };
            values.insert(name.into(), vec![secret]);
        }
    }
    let mut options = match client::Options::parse(invocation.global.into_iter().chain(args)) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(2);
        }
    };
    if let Some(value) = options.propagation.as_deref() {
        if !matches!(value, "True" | "False") {
            return parameters::Failure::Usage(format!("Usage: oci [OPTIONS] [COMMAND] [ARGS]...\n\nError: Invalid value for '--enable-propagation': '{value}' is not one of 'True', 'False'.")).report();
        }
    }
    options.apply_defaults(&rc, &display);
    options.auth = match auth::select(options.auth, &rc, &display) {
        Ok(mode) => Some(mode),
        Err(code) => return code,
    };
    if options.auth.as_deref() == Some("pkcs11") {
        options.pkcs11 = crate::pkcs11::Settings::from_rc(&rc);
    }
    if options.no_retry && options.max_retries != 0 {
        print!("Usage: oci [OPTIONS] [COMMAND] [ARGS]...\n\nError: The option --max-retries is not applicable when using the --no-retry flag.\n\nFor OCI CLI commands and parameters suggestion, auto completion and other useful features, try the Interactive mode by typing `oci -i`.\n");
        return ExitCode::from(2);
    }
    if !values.contains_key("force") {
        for (fields, message) in &op.confirmation {
            if fields.iter().any(|field| {
                values.get(*field).is_some_and(|v| {
                    op.name != "update_log_analytics_log_group" || !v[0].is_empty()
                })
            }) && !confirm(message)
            {
                eprintln!("Abort: ");
                return ExitCode::FAILURE;
            }
        }
    }
    if op.method == "DELETE" {
        if values.contains_key("empty") || values.contains_key("parallel_operations_count") {
            eprintln!("roci: bulk bucket deletion is not implemented yet");
            return ExitCode::from(3);
        }
        if values.contains_key("dry_run") {
            eprintln!("UsageError: The option --dry-run is applicable only when the --empty option is specified");
            return ExitCode::FAILURE;
        }
        if !values.contains_key("force")
            && !confirm(if op.name == "delete_bucket" {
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
    match client::execute(op, &operations, options, &values, &display, &path) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) if error.is::<renew::Declined>() || error.is::<output::SilentError>() => {
            ExitCode::FAILURE
        }
        Err(error) if error.is::<output::StdoutError>() => {
            println!("{error}");
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("{error}");
            if error.is::<waiter::Timeout>() {
                ExitCode::from(2)
            } else {
                ExitCode::FAILURE
            }
        }
    }
}

fn register_rover_node_read(
    leaf: Option<&str>,
    operations: &mut std::collections::HashMap<&'static str, operation::Operation>,
) {
    if leaf == Some("rover node add-workload") {
        let operation = operation::generated("rover node show")
            .expect("generated rover node reader is available");
        operations.insert("rover node show", operation);
    }
}

fn register_volume_attachment_list(
    leaf: Option<&str>,
    operations: &mut std::collections::HashMap<&'static str, operation::Operation>,
) {
    if leaf != Some("compute volume-attachment list") {
        return;
    }
    let mut operation = operation::generated("compute volume-attachment attach")
        .expect("generated volume attachment operation is available");
    operation.method = "GET";
    operation.body.clear();
    operation.name = "list_volume_attachments";
    operation.path = "/20160918/volumeAttachments";
    operation.path_params.clear();
    operation.response = operation::Response::Array;
    operation.query = vec![
        ("availabilityDomain", "availability_domain"),
        ("compartmentId", "compartment_id"),
        ("limit", "limit"),
        ("page", "page"),
        ("instanceId", "instance_id"),
        ("volumeId", "volume_id"),
    ];
    operation.headers.clear();
    operation.accept = Some("application/json, application/x-json-stream");
    operation.lookup_compute_instance_compartment = true;
    operation.paginate = true;
    operations.insert("compute volume-attachment list", operation);
    let instance = operation::generated("compute instance get")
        .expect("generated compute instance reader is available");
    operations.insert("compute instance get", instance);
}

#[test]
fn every_enabled_operation_has_an_index_entry() {
    let registry = operation::registry();
    for name in registry.keys() {
        assert_eq!(index::lookup(name), Some(*name));
    }
}

#[test]
fn rover_node_workload_registers_its_generated_reader() {
    let mut operations = operation::registry();
    register_rover_node_read(Some("rover node add-workload"), &mut operations);
    assert_eq!(
        operations.get("rover node show").unwrap().name,
        "get_rover_node"
    );
    let mut unrelated = operation::registry();
    register_rover_node_read(Some("rover node update"), &mut unrelated);
    assert!(!unrelated.contains_key("rover node show"));
}

#[test]
fn volume_attachment_list_registers_its_generated_operations() {
    let mut operations = operation::registry();
    register_volume_attachment_list(Some("compute volume-attachment list"), &mut operations);
    let list = operations.get("compute volume-attachment list").unwrap();
    assert_eq!(list.method, "GET");
    assert_eq!(list.path, "/20160918/volumeAttachments");
    assert_eq!(
        list.accept,
        Some("application/json, application/x-json-stream")
    );
    assert!(list.lookup_compute_instance_compartment);
    assert!(operations.contains_key("compute instance get"));
    register_volume_attachment_list(None, &mut operations);
}

fn confirm(message: &str) -> bool {
    use std::io::Write;
    loop {
        print!("{message} [y/N]: ");
        let _ = std::io::stdout().flush();
        let mut input = String::new();
        if std::io::stdin().read_line(&mut input).unwrap_or_default() == 0 {
            return false;
        }
        match input.trim().to_ascii_lowercase().as_str() {
            "y" | "yes" => return true,
            "n" | "no" | "" => return false,
            _ => println!("Error: invalid input"),
        }
    }
}
