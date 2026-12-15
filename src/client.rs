use std::time::{Duration, SystemTime};
use url::Position;

use crate::operation::Operation;
use crate::{config::expand, Result};

#[derive(Default)]
pub struct Options {
    pub auth: Option<String>,
    pub propagation: Option<String>,
    request_id: Option<String>,
    pub pkcs11: crate::pkcs11::Settings,
    output: Option<String>,
    query: Option<String>,
    resolved: Option<std::result::Result<String, String>>,
    raw: bool,
    debug: bool,
    config: Option<String>,
    profile: Option<String>,
    pub(crate) endpoint: Option<String>,
    federation: Option<String>,
    pub(crate) cert_bundle: Option<String>,
    pub(crate) proxy: Option<String>,
    routing: crate::endpoint::Routing,
    explicit_dual_stack: bool,
    purpose: Option<String>,
    pub(crate) region: Option<String>,
    pub(crate) connect: i64,
    pub(crate) read: i64,
    pub no_retry: bool,
    pub max_retries: i64,
}

pub fn truthy(v: &str) -> bool {
    matches!(
        v.to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "y" | "on" | "t"
    )
}
impl Options {
    pub fn apply_defaults(&mut self, rc: &crate::rc::RcFile, path: &str) {
        let default = |name: &str| rc.value(path, &[name.to_owned()]);
        for (slot, key, name) in [
            (&mut self.region, "OCI_CLI_REGION", "region"),
            (&mut self.endpoint, "OCI_CLI_ENDPOINT", "endpoint"),
            (
                &mut self.federation,
                "OCI_CLI_FEDERATION_ENDPOINT",
                "federation-endpoint",
            ),
        ] {
            if slot.is_none() {
                *slot = std::env::var(key)
                    .ok()
                    .or_else(|| default(name).map(str::to_owned));
            }
        }
        for (slot, name, key) in [
            (
                &mut self.routing.dual,
                "enable-dual-stack",
                "OCI_DUAL_STACK_ENDPOINT_ENABLED",
            ),
            (
                &mut self.routing.realm,
                "realm-specific-endpoint",
                "OCI_REALM_SPECIFIC_SERVICE_ENDPOINT_TEMPLATE_ENABLED",
            ),
        ] {
            *slot |= default(name).map(truthy).unwrap_or_else(|| {
                std::env::var(key).is_ok_and(|v| v.eq_ignore_ascii_case("true"))
            });
        }
        if self.proxy.is_none() {
            self.proxy = rc.setting("proxy").map(str::to_owned);
        }
        if self.query.is_none() {
            self.query = default("query").map(str::to_owned);
        }
        self.resolved = self.query.take().map(|expr| rc.query(expr));
        self.raw |= default("raw_output").is_some_and(truthy);
        if self.output.is_none() {
            self.output = default("output").map(str::to_owned);
        }
        self.debug |= default("debug").is_some_and(truthy);
        if self.cert_bundle.is_none() {
            self.cert_bundle = std::env::var("OCI_CLI_CERT_BUNDLE")
                .ok()
                .or_else(|| default("cert-bundle").map(str::to_owned));
        }
        self.no_retry |= default("no_retry").is_some_and(truthy);
    }

    pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Self> {
        let mut opts = Self::default();
        while let Some(flag) = args.next() {
            if flag == "--enable-dual-stack" {
                opts.routing.dual = true;
                opts.explicit_dual_stack = true;
                continue;
            }
            if flag == "--realm-specific-endpoint" {
                opts.routing.realm = true;
                continue;
            }
            if matches!(flag.as_str(), "--debug" | "-d") {
                opts.debug = true;
                continue;
            }
            if flag == "--raw-output" {
                opts.raw = true;
                continue;
            }
            if flag == "--no-retry" {
                opts.no_retry = true;
                continue;
            }
            if matches!(
                flag.as_str(),
                "--connection-timeout" | "--read-timeout" | "--max-retries"
            ) {
                let value = args.next().unwrap_or_default();
                let seconds=value.parse::<i64>().map_err(|_|format!("Usage: oci [OPTIONS] [COMMAND] [ARGS]...\n\nError: Invalid value for '{flag}': '{value}' is not a valid integer."))?;
                match flag.as_str() {
                    "--max-retries" => opts.max_retries = seconds,
                    "--connection-timeout" => opts.connect = seconds,
                    _ => opts.read = seconds,
                }
                continue;
            }
            let slot = match flag.as_str() {
                "--profile" => &mut opts.profile,
                "--opc-request-id" | "--opc-client-request-id" | "--request-id" => {
                    &mut opts.request_id
                }
                "--enable-propagation" => &mut opts.propagation,
                "--auth" => &mut opts.auth,
                "--config-file" => &mut opts.config,
                "--region" => &mut opts.region,
                "--query" => &mut opts.query,
                "--output" => &mut opts.output,
                "--proxy" => &mut opts.proxy,
                "--auth-purpose" => &mut opts.purpose,
                "--cert-bundle" => &mut opts.cert_bundle,
                "--federation-endpoint" => &mut opts.federation,
                "--endpoint" => &mut opts.endpoint,
                _ => return Err(format!("unsupported option {flag}").into()),
            };
            // The global scanner has already validated option arity.
            *slot = args.next();
        }
        if let Some(value) = opts.output.as_deref() {
            if !matches!(value, "json" | "table") {
                return Err(format!("Usage: oci [OPTIONS] [COMMAND] [ARGS]...\n\nError: Invalid value for '--output': '{value}' is not one of 'json', 'table'.").into());
            }
        }
        Ok(opts)
    }
}

pub fn execute<'a>(
    mut op: &'a Operation,
    reads: &'a std::collections::HashMap<&str, Operation>,
    opts: Options,
    args: &crate::parameters::Values,
    command: &str,
    canonical: &str,
) -> Result<()> {
    if opts.debug {
        eprintln!(
            "DEBUG: oci {} on {} {}",
            crate::REFERENCE_VERSION,
            std::env::consts::OS,
            std::env::consts::ARCH
        );
    }
    if opts.max_retries < 0 {
        return Err(
            "ValueError: The max number of attempts must be >= 1, with 1 indicating no retries"
                .into(),
        );
    }
    let format = crate::output::Format {
        table: opts.output.as_deref() == Some("table"),
        query: opts.resolved,
        raw: opts.raw,
    };
    let object_versions = op.service == "object_storage" && op.name == "list_object_versions";
    let object_names = op.service == "object_storage" && op.name == "list_objects";
    let object_listing = object_versions || object_names;
    let object_restore = op.service == "object_storage" && op.name == "restore_objects";
    let object_reencrypt = op.service == "object_storage" && op.name == "reencrypt_object";
    let object_copy = op.service == "object_storage" && op.name == "copy_object";
    let database_list = op.database_list;
    let log_group_by_id = matches!(
        op.name,
        "change_log_analytics_log_group_compartment"
            | "delete_log_analytics_log_group"
            | "get_log_analytics_log_group"
            | "update_log_analytics_log_group"
    );
    let stdout_errors = op.stdout_errors;
    let mut pre_request_stdout = op.pre_request_stdout.or_else(|| {
        op.pre_request_stdout_if_empty
            .filter(|(name, _)| args.get(*name).is_none_or(|values| values[0].is_empty()))
            .map(|(_, message)| message)
    });
    if op.lookup_rover_node {
        pre_request_stdout = None;
    }
    if object_copy
        && !args.contains_key("destination_region")
        && args.contains_key("namespace_name")
        && args.contains_key("destination_namespace")
    {
        return Err(crate::output::StdoutError("KeyError: 'config'".into()).into());
    }
    let object_metadata = matches!(
        op.response,
        crate::operation::Response::ObjectHead | crate::operation::Response::ObjectRestoreStatus
    );
    let stream_listing = object_names
        && args
            .get("stream_output")
            .is_some_and(|value| value[0] == "true");
    let all = args.get("all_pages").is_some_and(|v| v[0] == "true");
    let number = |key: &str| args.get(key).map(|v| v[0].parse::<i64>().unwrap());
    let limit = number("limit");
    let total = if object_listing {
        (!all).then_some(limit.unwrap_or(100))
    } else {
        limit
    };
    if all && total.is_some() {
        return Err(
            "UsageError: If you provide the --all option you cannot provide the --limit option"
                .into(),
        );
    }
    let size = number("page_size")
        .filter(|n| *n != 0)
        .or(object_listing.then_some(100));
    let object_request_id =
        (object_listing || object_metadata || object_restore || object_reencrypt || object_copy)
            .then(|| {
                opts.request_id
                    .clone()
                    .filter(|id| !id.is_empty())
                    .unwrap_or_else(crate::request_id::fresh)
            });
    let customer_key = if matches!(
        op.response,
        crate::operation::Response::Stream | crate::operation::Response::ObjectHead
    ) {
        args.get("encryption_key_file")
            .map(|values| crate::download::CustomerKey::load(&values[0]))
            .transpose()?
    } else {
        None
    };
    let mut params = args.clone();
    for (name, value) in &op.defaults {
        params
            .entry((*name).into())
            .or_insert_with(|| vec![(*value).into()]);
    }
    let mut copy_encryption = crate::object_storage::CopyEncryption::default();
    if object_copy {
        params
            .entry("destination_object_name".into())
            .or_insert_with(|| args["source_object_name"].clone());
    }
    // Retain the exact bytes for signing and retries, including non-UTF-8 input.
    let mut body = if op.lookup_rover_node {
        None
    } else if object_copy {
        if [
            "namespace_name",
            "destination_namespace",
            "destination_region",
        ]
        .iter()
        .all(|name| params.contains_key(*name))
        {
            copy_encryption = crate::object_storage::CopyEncryption::load(&params)?;
            crate::body::serialize(op, &params)?.map(String::into_bytes)
        } else {
            None
        }
    } else if op.name == "write_sandbox_file" && args.contains_key("file") {
        Some(args["file"][0].as_bytes().to_vec())
    } else if let Some(source) = op.upload {
        let path = &args[source][0];
        Some(if path == "-" && !op.file_only {
            use std::io::Read;
            let mut bytes = Vec::new();
            std::io::stdin().read_to_end(&mut bytes).map(|_| bytes)
        } else {
            std::fs::read(path)
        }?)
    } else {
        crate::body::serialize(op, &params)?.map(String::into_bytes)
    };

    let copy_backup = matches!(op.name, "copy_volume_backup" | "copy_boot_volume_backup");
    let destination = if copy_backup {
        let region = args["destination_region"][0].as_str();
        crate::endpoint::origin(op.domain, region)?;
        Some(region)
    } else {
        None
    };
    let prediction = op.service == "model_deployment"
        && matches!(op.name, "predict" | "predict_with_response_stream");
    let callback_id = if copy_backup || prediction || op.name == "cancel_enrichment_job" {
        opts.request_id
            .as_deref()
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
    } else {
        None
    };
    let deleting = op.delete_poll.is_some();
    let work = op.work_poll.is_some();
    let poll_error = op.work_error.or(op.resource_error);
    let state_field = op.state_field.unwrap_or("lifecycle-state");
    let mut waiter: Option<crate::waiter::Waiter> = None;
    let mut original_metadata = None;
    let timeouts = durations(opts.connect, opts.read)?;
    // Metadata and credential exchange requests never go through a service proxy.
    let agent = crate::transport::builder(timeouts, opts.cert_bundle.clone())?.build();
    let mut resolved_region = None;
    let principal_auth = matches!(
        opts.auth.as_deref(),
        Some(
            "instance_principal"
                | "instance_obo_user"
                | "resource_principal"
                | "oke_workload_identity"
        )
    );
    let delegation = if opts.auth.as_deref() == Some("instance_obo_user") {
        Some(crate::auth::delegation(
            opts.config.clone(),
            opts.profile.clone(),
        )?)
    } else {
        None
    };
    let delegated = delegation.as_ref().map(|token| token.trim());
    let acquire = || {
        if opts.auth.as_deref() == Some("oke_workload_identity") {
            crate::oke::acquire()
        } else if opts.auth.as_deref() == Some("resource_principal") {
            crate::resource::acquire(&agent, opts.federation.clone())
        } else {
            crate::instance::acquire(
                &agent,
                opts.federation.clone(),
                opts.purpose.as_deref().filter(|_| delegated.is_none()),
            )
        }
    };
    let namespace = args
        .get("namespace_name")
        .or_else(|| args.get("namespace"))
        .and_then(|values| values.first())
        .map(String::as_str)
        .filter(|name| !name.is_empty() || !crate::object_storage::is_transfer(canonical));
    let function_mutation = op.service == "functions_management"
        && matches!(op.name, "update_function" | "delete_function");
    let mut invoke_cache = if function_mutation {
        crate::functions::EndpointCache::new(
            opts.config.as_deref(),
            serde_json::json!({
                "auth": opts.auth.as_deref().unwrap_or("api_key"),
                "enable_dual_stack": if opts.explicit_dual_stack { "True" } else { "" },
                "endpoint": opts.endpoint.as_deref().unwrap_or_default(),
                "function_id": args["function_id"][0],
                "profile": opts.profile.as_deref().unwrap_or("DEFAULT"),
                "region": opts.region.as_deref().unwrap_or_default(),
            }),
        )
    } else {
        None
    };
    let cache_defaults;
    let (mut url, mut key_id, mut key): (_, _, Box<dyn crate::signer::SigningKey>) =
        if principal_auth {
            let principal = acquire()?;
            let origin = match opts.endpoint {
                Some(origin) => origin,
                None => {
                    let region = opts.region.as_deref().unwrap_or(&principal.region);
                    resolved_region = Some(region.to_owned());
                    opts.routing
                        .service(op.service, op.domain, region, namespace)?
                }
            };
            cache_defaults = (Some(principal.region), None);
            (
                crate::endpoint::endpoint(&origin, "/")?,
                principal.key_id,
                Box::new(principal.key),
            )
        } else {
            let (config_path, values) = crate::config::load(
                opts.config,
                opts.profile.clone(),
                opts.region.is_some(),
                opts.auth.as_deref() == Some("pkcs11"),
            )?;
            cache_defaults = (
                values.get("region").cloned(),
                values.get("endpoint").cloned(),
            );
            let pkcs11 = if opts.auth.as_deref() == Some("pkcs11") {
                Some(crate::pkcs11::open(opts.pkcs11, &values)?)
            } else {
                None
            };
            let field = |key: &str| {
                values
                    .get(key)
                    .map(String::as_str)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| format!("missing config value {key}"))
            };
            let origin = match opts.endpoint {
                Some(origin) => origin,
                None => {
                    let region = opts.region.clone();
                    let region = match region.as_deref() {
                        Some(r) => r,
                        None => field("region")?,
                    };
                    resolved_region = Some(region.to_owned());
                    opts.routing
                        .service(op.service, op.domain, region, namespace)?
                }
            };
            let url = crate::endpoint::endpoint(&origin, "/")?;
            if let Some((id, token)) = pkcs11 {
                (url, id, Box::new(token))
            } else {
                let key_id = if opts.auth.as_deref() == Some("security_token") {
                    let Some(id) = crate::auth::session(&values)? else {
                        return crate::renew::run(
                            &config_path,
                            opts.profile.as_deref().unwrap_or("DEFAULT"),
                            opts.region.as_deref(),
                            values.contains_key("pass_phrase"),
                        );
                    };
                    id
                } else {
                    format!(
                        "{}/{}/{}",
                        field("tenancy")?,
                        field("user")?,
                        field("fingerprint")?
                    )
                };
                let pass = values.get("pass_phrase").map(String::as_str);
                let key = match values.get("key_content").filter(|text| !text.is_empty()) {
                    Some(text) => crate::signer::parse(text, pass)?,
                    None => crate::signer::load(expand(field("key_file")?)?, pass)?,
                };
                (url, key_id, Box::new(key))
            }
        };
    if log_group_by_id && !args.contains_key("log_group_id") {
        return Err(crate::output::StdoutError(
            "ValueError: Parameter logAnalyticsLogGroupId cannot be None, whitespace or empty string"
                .into(),
        )
        .into());
    }
    if op.lookup_db_home && args["database_id"][0].trim().is_empty() {
        return Err(crate::output::StdoutError(
            "ValueError: Parameter databaseId cannot be None, whitespace or empty string".into(),
        )
        .into());
    }
    let default_copy_region = object_copy
        .then(|| opts.region.clone().or_else(|| cache_defaults.0.clone()))
        .flatten();
    if let Some(cache) = &mut invoke_cache {
        cache.apply_defaults(cache_defaults.0, cache_defaults.1);
    }
    let service = match opts.proxy {
        Some(proxy) => crate::transport::proxied(timeouts, opts.cert_bundle, &proxy)?,
        None => agent.clone(),
    };
    let propagated = crate::request_id::propagated(opts.propagation.as_deref(), opts.request_id);
    if let Some(kind) = crate::object_storage::TransferKind::from_command(canonical) {
        let mut client = crate::object_storage::TransferClient {
            agent: service,
            url,
            signer: std::sync::Mutex::new((key_id, key)),
            refresh: principal_auth
                .then_some(&acquire as &(dyn Fn() -> Result<crate::instance::Identity> + Sync)),
            delegated,
            request_id: propagated.as_deref(),
            debug: opts.debug,
            retry_limit: if opts.no_retry {
                0
            } else if opts.max_retries == 0 {
                8
            } else {
                opts.max_retries
            },
        };
        return crate::object_storage::transfer(
            &mut client,
            kind,
            command,
            args,
            &format,
            resolved_region.as_deref(),
            opts.routing,
        );
    }
    let object = matches!(op.response, crate::operation::Response::Stream);
    let stream = object || matches!(op.response, crate::operation::Response::Download);
    let mut object_probe = object;
    if object_listing {
        params.entry("fields".into()).or_insert_with(|| {
            vec!["name,size,etag,md5,timeCreated,timeModified,storageTier,archivalState".into()]
        });
    }
    if object_names && params.get("start").is_some_and(|value| value[0].is_empty()) {
        params.remove("start");
    }
    let operation = op;
    let mut database_listing_databases = false;
    let mut database_home_ids = std::collections::VecDeque::new();
    let mut database_rows = Vec::new();
    let mut database_filters = std::collections::HashMap::new();
    if database_list {
        for name in ["display_name", "lifecycle_state", "sort_by", "sort_order"] {
            if let Some(value) = params.remove(name) {
                database_filters.insert(name, value);
            }
        }
        params.remove("limit");
        params.remove("page");
        op = &reads["db db-home list"];
    }
    let source_namespace = if op.service == "object_storage" && namespace.is_none() {
        op.path_params
            .iter()
            .find_map(|(wire, parameter)| (*wire == "namespaceName").then_some(*parameter))
    } else {
        None
    };
    let destination_namespace = (object_copy && !params.contains_key("destination_namespace"))
        .then_some("destination_namespace");
    let mut namespace_parameters: std::collections::VecDeque<_> =
        [source_namespace, destination_namespace]
            .into_iter()
            .flatten()
            .collect();
    if !namespace_parameters.is_empty() {
        op = &reads["os ns get"];
    }
    let mut lookup_db_home = op.lookup_db_home;
    if lookup_db_home {
        op = &reads["db database get"];
    }
    let mut lookup_instance_compartment = op.lookup_compute_instance_compartment
        && !params
            .get("compartment_id")
            .is_some_and(|value| !value[0].is_empty());
    if lookup_instance_compartment {
        op = &reads["compute instance get"];
    }
    let mut lookup_rover_node = op.lookup_rover_node;
    if lookup_rover_node {
        op = &reads["rover node show"];
    }
    // The request target uses the remote name, while the upload reads the original path.
    if let Some(name) = params.remove("upload_name") {
        params.insert("file".into(), name);
    }

    let mut rows = Vec::new();
    let mut prefixes = Vec::new();
    let mut streamed_items = false;
    let mut seen = std::collections::HashSet::new();
    loop {
        let namespace_parameter = namespace_parameters.front().copied();
        let lookup_namespace = namespace_parameter.is_some();
        let copying = object_copy && op.name == "copy_object";
        if copying && body.is_none() {
            if !params.contains_key("destination_region") {
                let region = default_copy_region
                    .as_ref()
                    .ok_or_else(|| crate::output::StdoutError("KeyError: 'region'".into()))?;
                params.insert("destination_region".into(), vec![region.clone()]);
            }
            copy_encryption = crate::object_storage::CopyEncryption::load(&params)?;
            body = crate::body::serialize(op, &params)?.map(String::into_bytes);
        }
        let head = object_probe && !lookup_namespace;
        if !database_list && !lookup_instance_compartment {
            if let Some(limit) = total
                .map(|n| n - rows.len() as i64)
                .map(|n| n.min(size.unwrap_or(i64::MAX)))
                .or(if all { size } else { None })
            {
                params.insert("limit".into(), vec![limit.to_string()]);
            }
        }
        let content_type = op
            .headers
            .iter()
            .find(|(key, _)| *key == "content-type")
            .and_then(|(_, source)| params.get(*source))
            .map_or("application/json", |values| values[0].as_str());
        let method = if head { "HEAD" } else { op.method };
        let target = if lookup_namespace {
            op.target(&crate::parameters::Values::new())
        } else {
            op.target(&params)
        };
        crate::endpoint::set_target(&mut url, &target);
        if let Some(message) = pre_request_stdout.take() {
            println!("{message}");
        }
        let host = &url[Position::BeforeHost..Position::AfterPort];
        let start = std::time::Instant::now();
        let limit = if opts.no_retry {
            1
        } else if opts.max_retries == 0 {
            8
        } else {
            opts.max_retries
        };
        let mut attempt = 0;
        let mut refreshed = false;
        let response = loop {
            attempt += 1;
            // Paths, queries, headers and bodies can contain credentials.
            if opts.debug {
                eprintln!(
                    "DEBUG: {method} {} (attempt {attempt})",
                    &url[..Position::AfterPort]
                );
            }
            let date = httpdate::fmt_http_date(SystemTime::now());
            let (auth, digest) = crate::signer::sign_request(
                key.as_ref(),
                &key_id,
                crate::signer::Request {
                    date: &date,
                    host: Some(host),
                    delegated,
                    target: &url[Position::BeforePath..],
                    method,
                    content_type,
                    body: if lookup_namespace {
                        None
                    } else {
                        body.as_deref()
                    },
                },
            )?;
            let request_id = callback_id
                .as_ref()
                .filter(|_| waiter.is_none())
                .or(propagated.as_ref())
                .cloned()
                .unwrap_or_else(crate::request_id::fresh);
            let mut request = service
                .request(method, url.as_str())
                .set("date", &date)
                .set("opc-request-id", &request_id)
                .set("authorization", &auth)
                .set("accept", op.accept.unwrap_or("application/json"))
                .set("content-type", content_type);
            if let Some(id) = object_request_id
                .as_ref()
                .filter(|_| !lookup_namespace && (!object_copy || copying))
            {
                request = request.set("opc-client-request-id", id);
            }
            if let Some(token) = delegated {
                request = request.set("opc-obo-token", token);
            }
            if let Some(key) = customer_key.as_ref().filter(|_| !lookup_namespace) {
                request = key.apply(request);
            }
            if copying {
                request = copy_encryption.apply(request);
            }
            for &(header, source) in &op.headers {
                if head && header == "range" {
                    continue;
                }
                if let Some(items) = args.get(source) {
                    request = request.set(header, &items[0]);
                }
            }
            if !opts.no_retry {
                request = request.set("opc-client-retries", "true");
            }
            let response = match digest {
                Some(hash) => request
                    .set("x-content-sha256", &hash)
                    .send_bytes(body.as_ref().unwrap()),
                None => request.call(),
            };
            let response = match response {
                Ok(response) if object_metadata && method == "HEAD" && response.status() == 304 => {
                    Err(ureq::Error::Status(304, response))
                }
                response => response,
            };
            match response {
                Ok(response) => {
                    if opts.debug {
                        eprintln!("DEBUG: HTTP {}", response.status());
                    }
                    break response;
                }
                Err(error) => {
                    if principal_auth && !refreshed && matches!(error, ureq::Error::Status(401, _))
                    {
                        let principal = acquire()?;
                        key = Box::new(principal.key);
                        key_id = principal.key_id;
                        refreshed = true;
                        attempt -= 1;
                        continue;
                    }
                    if deleting && waiter.is_some() && matches!(error, ureq::Error::Status(404, _))
                    {
                        return Ok(());
                    }
                    let (transient, err) = crate::service_error::format_error(
                        error,
                        method,
                        op.service,
                        if head { "head_object" } else { op.name },
                        &request_id,
                    );
                    if (op.method != "GET" && !object_metadata)
                        || !transient
                        || !can_retry(attempt, limit, start.elapsed())
                    {
                        if let Some(parameter) = namespace_parameter
                            .filter(|parameter| *parameter != "destination_namespace")
                        {
                            return Err(crate::namespace::lookup_error(command, parameter).into());
                        }
                        let err = if object_metadata
                            || object_restore
                            || object_reencrypt
                            || object_copy
                            || log_group_by_id
                            || stdout_errors
                        {
                            crate::output::StdoutError(err.to_string()).into()
                        } else {
                            err
                        };
                        if deleting {
                            return Err(err);
                        }
                        if let Some(wait) = &mut waiter {
                            let subject = if work { "work request" } else { "resource" };
                            eprintln!("Encountered error while waiting for {subject} to enter the specified state. Outputting last known resource state");
                            return crate::output::write_with_metadata(
                                &mut std::io::stdout().lock(),
                                wait.original.take(),
                                None,
                                original_metadata
                                    .take()
                                    .unwrap_or_else(|| serde_json::json!({})),
                                &format,
                            )
                            .and(Err(err));
                        }
                        return Err(err);
                    }
                    let random = uuid::Uuid::new_v4();
                    let jitter = f64::from(random.as_bytes()[0]) / 255.0;
                    std::thread::sleep(backoff(attempt, jitter));
                }
            }
        };
        if !(response.status() == 200
            || ((object_restore || object_reencrypt || object_copy || op.render_response_headers)
                && (200..300).contains(&response.status()))
            || (response.status() == 204
                && (method == "DELETE"
                    || matches!(op.response, crate::operation::Response::Empty)))
            || (stream && !head && response.status() == 206))
        {
            return Err(format!("unexpected HTTP status {}", response.status()).into());
        }
        if object_reencrypt && !lookup_namespace {
            return crate::output::write_envelope(
                &mut std::io::stdout().lock(),
                crate::output::display_headers(&response),
                &format,
            );
        }
        if object_restore && !lookup_namespace && response.status() == 200 {
            eprintln!(
                "This object will be available for download in about 1 hour. Use 'oci os object restore-status -ns {} -bn {} --name {}' command to check the status.",
                params["namespace"][0], params["bucket_name"][0], params["name"][0]
            );
            return Ok(());
        }
        if head {
            object_probe = false;
            continue;
        }
        if method == "HEAD" {
            if matches!(op.response, crate::operation::Response::ObjectRestoreStatus) {
                let status = crate::object_storage::restore_status(
                    response.header("archival-state"),
                    response.header("time-of-archival"),
                    &params,
                    chrono::DateTime::from(SystemTime::now()),
                )?;
                eprintln!("{status}");
                return Ok(());
            }
            if matches!(op.response, crate::operation::Response::ObjectHead) {
                return crate::output::write_envelope(
                    &mut std::io::stdout().lock(),
                    crate::object_storage::head_metadata(&response),
                    &format,
                );
            }
            let mut metadata = serde_json::json!({});
            if let Some(etag) = response.header("etag") {
                metadata["etag"] = etag.into();
            }
            return crate::output::write_envelope(&mut std::io::stdout().lock(), metadata, &format);
        }
        if stream && !lookup_namespace {
            let file = &args["file"][0];
            if file != "-" {
                if object {
                    eprintln!("Downloading object");
                }
                let expected = response
                    .header("content-length")
                    .and_then(|n| n.parse().ok());
                if prediction && expected.is_some_and(|length| length > 0) {
                    println!("Downloading file");
                }
                return crate::download::save(
                    &mut response.into_reader(),
                    std::path::Path::new(file),
                    expected,
                )
                .map_err(Into::into);
            }
            return std::io::copy(&mut response.into_reader(), &mut std::io::stdout().lock())
                .map(|_| ())
                .map_err(Into::into);
        }
        let mut response_metadata = (object_copy || op.render_response_headers)
            .then(|| crate::output::display_headers(&response));
        let work_id = response.header("opc-work-request-id").map(str::to_owned);
        let next = response
            .header("opc-next-page")
            .filter(|token| !object_versions || !token.is_empty())
            .map(str::to_owned);
        let mut data = read_body(response.into_reader()).and_then(|text| op.decode(text))?;
        if lookup_instance_compartment {
            set_instance_compartment(&mut params, &data);
            lookup_instance_compartment = false;
            op = operation;
            continue;
        }
        if database_list && !database_listing_databases {
            database_home_ids.extend(
                data.as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|home| home["id"].as_str().map(str::to_owned)),
            );
            if let Some(token) = next {
                params.insert("page".into(), vec![token]);
                continue;
            }
            database_listing_databases = true;
            if total.is_some_and(|limit| limit <= 0) || database_home_ids.is_empty() {
                return crate::output::write(
                    &mut std::io::stdout().lock(),
                    serde_json::Value::Array(Vec::new()),
                    None,
                    &format,
                );
            }
            for (name, values) in &database_filters {
                let target = if *name == "display_name" {
                    "db_name"
                } else {
                    name
                };
                params.insert(target.into(), values.clone());
            }
            params.remove("page");
            let home = database_home_ids
                .pop_front()
                .expect("nonempty database home list");
            params.insert("db_home_id".into(), vec![home]);
            op = operation;
            continue;
        }
        if database_list && database_listing_databases {
            database_rows.extend(data.as_array().into_iter().flatten().cloned());
            if let Some(limit) = total {
                database_rows.truncate(limit.max(0) as usize);
                if database_rows.len() >= limit.max(0) as usize {
                    return crate::output::write(
                        &mut std::io::stdout().lock(),
                        serde_json::Value::Array(database_rows),
                        None,
                        &format,
                    );
                }
            }
            params.remove("page");
            if let Some(home) = database_home_ids.pop_front() {
                params.insert("db_home_id".into(), vec![home]);
                continue;
            }
            return crate::output::write(
                &mut std::io::stdout().lock(),
                serde_json::Value::Array(database_rows),
                None,
                &format,
            );
        }
        if lookup_db_home {
            let db_home = data["db-home-id"].as_str().ok_or_else(|| {
                crate::output::StdoutError(
                    "ValueError: Parameter dbHomeId cannot be None, whitespace or empty string"
                        .into(),
                )
            })?;
            params.remove("database_id");
            params.insert("db_home_id".into(), vec![db_home.into()]);
            if let Some(blank) = ["db_home_id", "patch_id", "patch_history_entry_id"]
                .into_iter()
                .find(|name| {
                    params
                        .get(*name)
                        .is_some_and(|values| values[0].trim().is_empty())
                })
            {
                return Err(crate::output::StdoutError(format!(
                    "UsageError: Parameter --{} cannot be whitespace or empty string",
                    blank.replace('_', "-")
                ))
                .into());
            }
            lookup_db_home = false;
            op = operation;
            continue;
        }
        if lookup_rover_node {
            let compartment_id = data["compartment-id"].as_str().ok_or_else(|| {
                crate::output::StdoutError(
                    "ValueError: Parameter compartmentId cannot be None, whitespace or empty string"
                        .into(),
                )
            })?;
            let Some(bucket_name) = args.get("bucket_name").map(|value| value[0].as_str()) else {
                return Err(crate::output::StdoutError(
                    "UsageError: Parameter bucket-name cannot be whitespace or empty string".into(),
                )
                .into());
            };
            if bucket_name.trim().is_empty() {
                return Err(crate::output::StdoutError(
                    "UsageError: Parameter bucket-name cannot be whitespace or empty string".into(),
                )
                .into());
            }
            let mut workload = serde_json::json!({
                "workloadType": "BUCKET",
                "id": bucket_name,
                "name": bucket_name,
                "compartmentId": compartment_id,
                "prefix": args.get("prefix").map(|v| v[0].clone()),
                "rangeStart": args.get("range_start").map(|v| v[0].clone()),
                "rangeEnd": args.get("range_end").map(|v| v[0].clone()),
            });
            let mut workloads = vec![workload.take()];
            if let Some(existing) = data["node-workloads"].as_array() {
                for existing in existing {
                    let mut model = serde_json::Map::new();
                    for field in [
                        "name",
                        "compartmentId",
                        "id",
                        "size",
                        "objectCount",
                        "prefix",
                        "rangeStart",
                        "rangeEnd",
                        "workloadType",
                        "workRequestId",
                    ] {
                        if let Some(value) = existing.get(field).filter(|value| !value.is_null()) {
                            model.insert(field.into(), value.clone());
                        }
                    }
                    workloads.push(model.into());
                }
            }
            params.insert(
                "node_workloads".into(),
                vec![serde_json::Value::Array(workloads).to_string()],
            );
            params.remove("type");
            body = Some(serialize_rover_workloads(operation, &params));
            pre_request_stdout = operation
                .pre_request_stdout_if_empty
                .map(|(_, message)| message);
            lookup_rover_node = false;
            op = operation;
            continue;
        }
        if let Some(parameter) = namespace_parameters.pop_front() {
            let Some(namespace) = data.as_str().filter(|namespace| !namespace.is_empty()) else {
                return Err(crate::namespace::missing_namespace(command, parameter).into());
            };
            params.insert(parameter.into(), vec![namespace.to_owned()]);
            if namespace_parameters.is_empty() {
                op = operation;
                let source = if parameter == "destination_namespace" {
                    &params["namespace_name"][0]
                } else {
                    namespace
                };
                url = crate::endpoint::for_namespace(
                    url,
                    op.domain,
                    resolved_region.as_deref(),
                    opts.routing,
                    source,
                );
            }
            continue;
        }
        let next = if object_names {
            data["next-start-with"]
                .as_str()
                .filter(|cursor| !cursor.is_empty())
                .map(str::to_owned)
        } else {
            next
        };
        if matches!(
            op.name,
            "get_rover_node_certificate" | "get_rover_cluster_certificate"
        ) {
            // The CLI concatenates the field name and value without a separator.
            let certificate = data["certificate"].as_str().unwrap_or("None");
            return std::fs::write(
                &args["output_file_path"][0],
                format!("certificate{certificate}"),
            )
            .map_err(Into::into);
        }
        if let Some(states) = args.get("wait_for_state") {
            if op.unavailable_waiter {
                eprintln!("Unable to wait for the work request to enter the specified state");
            } else if let Some(wait) = &mut waiter {
                let key = if deleting {
                    "lifecycleState"
                } else {
                    state_field
                };
                if !states.iter().any(|s| data[key] == *s) {
                    if wait.pause() {
                        continue;
                    }
                    if deleting {
                        return Err(crate::waiter::Timeout::Deletion.into());
                    }
                    return crate::output::write_with_metadata(
                        &mut std::io::stdout().lock(),
                        wait.original.take(),
                        None,
                        original_metadata
                            .take()
                            .unwrap_or_else(|| serde_json::json!({})),
                        &format,
                    )
                    .and(Err(if work {
                        crate::waiter::Timeout::Work
                    } else {
                        crate::waiter::Timeout::Resource
                    }
                    .into()));
                }
                if deleting {
                    return Ok(());
                }
            } else {
                if let Some(poll) = op.work_poll.as_deref() {
                    let Some(id) = work_id else {
                        println!("Encountered error while waiting for work request to enter the specified state. Outputting last known resource state");
                        return crate::output::write_with_metadata(
                            &mut std::io::stdout().lock(),
                            data,
                            None,
                            response_metadata
                                .take()
                                .unwrap_or_else(|| serde_json::json!({})),
                            &format,
                        );
                    };
                    url = crate::endpoint::for_poll(
                        url,
                        poll.domain,
                        resolved_region.as_deref(),
                        opts.routing,
                        poll.service,
                    );
                    params.insert("work_request_id".into(), vec![id]);
                    op = poll;
                } else if let Some(poll) = op.delete_poll.as_deref() {
                    op = poll;
                } else if let Some(poll) = op
                    .resource_poll
                    .as_deref()
                    .filter(|poll| poll.path_params == op.path_params)
                {
                    // Some getters use all of the original path parameters.
                    op = poll;
                } else {
                    let Some(id) = data["id"].as_str() else {
                        return Err("missing resource ID for waiter".into());
                    };
                    if let Some(poll) = op.resource_poll.as_deref() {
                        // Copies use the returned ID in the destination region. An explicit
                        // endpoint, if supplied, remains in effect for both requests.
                        if copy_backup {
                            url = crate::endpoint::for_poll(
                                url,
                                poll.domain,
                                resolved_region.as_deref().and(destination),
                                opts.routing,
                                poll.service,
                            );
                        }
                        params.insert("resource_id".into(), vec![id.to_owned()]);
                        op = poll;
                    } else {
                        params.insert("drg_id".into(), vec![id.to_owned()]);
                        op = &reads["network drg get"];
                    }
                }
                let mut pending = crate::waiter::Waiter::begin(
                    states,
                    work,
                    data,
                    number("max_wait_seconds"),
                    number("wait_interval_seconds"),
                );
                if let Some(error) = poll_error {
                    let subject = if work { "work request" } else { "resource" };
                    eprintln!("Encountered error while waiting for {subject} to enter the specified state. Outputting last known resource state");
                    return crate::output::write(
                        &mut std::io::stdout().lock(),
                        pending.original.take(),
                        None,
                        &format,
                    )
                    .and(Err(error.into()));
                }
                waiter = Some(pending);
                original_metadata = response_metadata.take();
                body = None;
                continue;
            }
        }
        if !op.paginate && !matches!(op.response, crate::operation::Response::Buckets) {
            let result = crate::output::write_with_metadata(
                &mut std::io::stdout().lock(),
                data,
                None,
                response_metadata.unwrap_or_else(|| serde_json::json!({})),
                &format,
            );
            if let Some(cache) = invoke_cache.filter(|_| result.is_ok()) {
                cache.invalidate();
            }
            return result;
        }
        if object_listing {
            if let Some(page) = data["prefixes"].as_array_mut() {
                for prefix in std::mem::take(page) {
                    if !prefixes.contains(&prefix) {
                        prefixes.push(prefix);
                    }
                }
            }
        }
        if stream_listing {
            crate::output::stream_object_page(
                &mut std::io::stdout().lock(),
                data["items"].take(),
                data["next-start-with"].is_null(),
                &mut streamed_items,
            )?;
            if next.is_some() && total.is_some_and(|limit| limit != 0) {
                return Err(crate::output::StdoutError(
                    "UnboundLocalError: cannot access local variable 'objects' where it is not associated with a value".into(),
                ).into());
            }
        }
        let collection = matches!(op.response, crate::operation::Response::Collection);
        let values = if collection {
            &mut data["items"]
        } else {
            &mut data
        };
        if let Some(items) = values.as_array_mut() {
            rows.append(items);
        }
        if let Some(limit) = total.filter(|_| !object_listing) {
            rows.truncate(limit.max(0) as usize);
        }
        if all || total.is_some_and(|limit| limit > rows.len() as i64) {
            if let Some(token) = next {
                if !seen.insert(token.clone()) {
                    return Err("repeated pagination token".into());
                }
                let cursor = if object_names { "start" } else { "page" };
                params.insert(cursor.into(), vec![token]);
                continue;
            }
        }
        if stream_listing {
            return crate::output::finish_object_stream(&mut std::io::stdout().lock(), &prefixes);
        }
        if object_listing {
            let mut metadata = serde_json::json!({"prefixes": prefixes});
            let next = if object_names {
                if let Some(cursor) = next {
                    metadata["next-start-with"] = cursor.into();
                }
                None
            } else {
                next
            };
            return crate::output::write_with_metadata(
                &mut std::io::stdout().lock(),
                rows.into(),
                next,
                metadata,
                &format,
            );
        }
        if !rows.is_empty() || values.is_array() {
            *values = rows.into();
        }
        return crate::output::write(&mut std::io::stdout().lock(), data, next, &format);
    }
}

fn set_instance_compartment(params: &mut crate::parameters::Values, data: &serde_json::Value) {
    if let Some(compartment_id) = data["compartment-id"].as_str() {
        params.insert("compartment_id".into(), vec![compartment_id.to_owned()]);
    }
}

fn serialize_rover_workloads(operation: &Operation, params: &crate::parameters::Values) -> Vec<u8> {
    crate::body::serialize(operation, params)
        .expect("constructed Rover workload JSON is valid")
        .expect("Rover workload operation has a request body")
        .into_bytes()
}

fn read_body(mut input: impl std::io::Read) -> Result<String> {
    let mut text = String::new();
    input.read_to_string(&mut text)?;
    Ok(text)
}

pub(crate) fn durations(connect: i64, read: i64) -> Result<(Duration, Duration)> {
    if connect < 0 || read < 0 {
        let display = |v: i64, default: &str| {
            if v == 0 {
                default.to_owned()
            } else {
                v.to_string()
            }
        };
        return Err(format!("ValueError: Invalid timeout ({}, {}). Pass a (connect, read) timeout tuple, or a single float to set both timeouts to the same value",display(connect,"10.0"),display(read,"60.0")).into());
    }
    let seconds = |v: i64, default| Duration::from_secs(if v == 0 { default } else { v as u64 });
    Ok((seconds(connect, 10), seconds(read, 60)))
}

pub(crate) fn can_retry(attempt: i64, limit: i64, elapsed: Duration) -> bool {
    attempt < limit && elapsed < Duration::from_secs(600)
}

pub(crate) fn backoff(attempt: i64, jitter: f64) -> Duration {
    Duration::from_secs_f64((2f64.powi((attempt - 1).min(5) as i32) + jitter).min(30.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_combined_global_options_and_validates_values() {
        fn parse(args: &str) -> Result<Options> {
            Options::parse(args.split_whitespace().map(str::to_owned))
        }
        let opts=parse("--profile demo --opc-request-id id --enable-propagation True --auth instance_principal --config-file config --region iad --query data --output table --proxy http://localhost --auth-purpose SERVICE --cert-bundle ca --federation-endpoint auth --endpoint service --raw-output --no-retry --debug --realm-specific-endpoint --enable-dual-stack --connection-timeout 2 --read-timeout 3 --max-retries 4").unwrap();
        assert_eq!((opts.connect, opts.read, opts.max_retries), (2, 3, 4));
        assert!(opts.debug && opts.raw && opts.no_retry && opts.routing.realm && opts.routing.dual);
        assert_eq!(opts.purpose.as_deref(), Some("SERVICE"));
        assert_eq!(opts.endpoint.as_deref(), Some("service"));
        assert_eq!(opts.profile.as_deref(), Some("demo"));
        assert!(parse("").unwrap().output.is_none());
        assert!(parse("--output wrong").is_err());
        assert!(parse("--read-timeout wrong").is_err());
        let error = parse("--unknown").err().unwrap();
        assert_eq!(error.to_string(), "unsupported option --unknown");
    }
    #[test]
    fn retry_caps_and_jitter() {
        assert!(can_retry(7, 8, Duration::ZERO));
        assert!(!can_retry(8, 8, Duration::ZERO));
        assert!(!can_retry(1, 8, Duration::from_secs(600)));
        assert_eq!(backoff(1, 0.5), Duration::from_millis(1500));
        assert_eq!(backoff(3, 0.25), Duration::from_millis(4250));
        assert_eq!(backoff(8, 1.0), Duration::from_secs(30));
    }
    #[test]
    fn failed_reads_are_propagated() {
        assert!(read_body(&b"\xff"[..]).is_err());
        assert_eq!(read_body(&b"hello"[..]).unwrap(), "hello");
    }

    #[test]
    fn instance_lookup_carries_compartment_into_list_request() {
        let mut params = crate::parameters::Values::new();
        set_instance_compartment(
            &mut params,
            &serde_json::json!({"compartment-id": "compartment-1"}),
        );
        assert_eq!(params["compartment_id"], ["compartment-1"]);
        set_instance_compartment(&mut params, &serde_json::json!({}));
        assert_eq!(params["compartment_id"], ["compartment-1"]);
    }

    #[test]
    fn rover_workloads_serialize_into_the_generated_request_body() {
        let operation = crate::operation::generated("rover node add-workload").unwrap();
        let mut params = crate::parameters::Values::new();
        params.insert("node_id".into(), vec!["node-1".into()]);
        params.insert(
            "node_workloads".into(),
            vec![r#"[{"workloadType":"BUCKET","id":"bucket-1"}]"#.into()],
        );
        let body = serialize_rover_workloads(&operation, &params);
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["nodeWorkloads"][0]["id"], "bucket-1");
    }
}
