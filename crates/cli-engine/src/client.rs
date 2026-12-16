mod attempt;

pub use attempt::{backoff, can_retry};

use std::time::{Duration, SystemTime};

use crate::global_options::Options;
use crate::operation::Operation;
use crate::{config::expand, Result};

/// A principal identity acquired by the caller (instance, resource, or
/// OKE federation stays outside the engine).
pub struct Identity {
    pub region: String,
    pub key_id: String,
    pub key: ring::signature::RsaKeyPair,
}

/// Outcome of binding a resolved namespace during copy preparation.
pub enum NamespaceBind {
    Pending,
    Resolved(String),
}

/// Outcome of advancing a caller-owned listing state machine.
pub enum ListingAdvance {
    Homes,
    Databases,
    Done(serde_json::Value),
}

/// Outcome of advancing the Compute `list-vnics` follow-up: read the
/// next VNIC, or render the collected VNICs with the attachment
/// listing's next-page token. A message is reported on stderr first.
#[derive(Debug)]
pub enum VnicsAdvance {
    Fetch {
        message: Option<String>,
        vnic_id: String,
    },
    Done {
        message: Option<String>,
        data: serde_json::Value,
        next: Option<String>,
    },
}

/// Context handed to the caller-owned transfer implementation.
pub struct TransferContext<'a> {
    pub agent: ureq::Agent,
    pub url: url::Url,
    pub signer: (String, Box<dyn crate::signer::SigningKey>),
    pub refresh: Option<&'a (dyn Fn() -> Result<Identity> + Sync)>,
    pub delegated: Option<&'a str>,
    pub request_id: Option<&'a str>,
    pub debug: bool,
    pub retry_limit: i64,
    pub command: &'a str,
    pub canonical: &'a str,
    pub args: &'a crate::parameters::Values,
    pub format: &'a crate::output::Format,
    pub region: Option<&'a str>,
    pub routing: crate::endpoint::Routing,
}

/// Service preflight and response decisions that stay with callers while
/// the shared request path runs in the engine. Implementations are the
/// temporary adapter in the executable; each hook is retired as its
/// command group migrates (tickets 08-15).
/// Copy preparation result: caller state plus the prepared body.
pub type CopyStart<C> = Result<Option<(C, Option<Vec<u8>>)>>;

pub trait ExecutionHooks: Sync {
    type Copy;
    type Listing;
    type Preflight;
    type Cache;
    type Vnics;

    fn is_copy(&self, op: &Operation) -> bool;
    fn validate_copy(&self, op: &Operation, args: &crate::parameters::Values) -> Result<()>;
    fn copy_start(
        &self,
        op: &Operation,
        args: &crate::parameters::Values,
        params: &mut crate::parameters::Values,
    ) -> CopyStart<Self::Copy>;
    fn copy_set_default_region(&self, copy: &mut Self::Copy, region: Option<String>);
    fn copy_finish(
        &self,
        copy: &mut Self::Copy,
        op: &Operation,
        params: &mut crate::parameters::Values,
    ) -> Result<Option<Vec<u8>>>;
    fn copy_apply_encryption(&self, copy: &Self::Copy, request: ureq::Request) -> ureq::Request;
    fn namespace_parameters(
        &self,
        op: &Operation,
        namespace: Option<&str>,
        copy: bool,
        params: &crate::parameters::Values,
    ) -> std::collections::VecDeque<&'static str>;
    fn bind_namespace(
        &self,
        params: &mut crate::parameters::Values,
        queue: &mut std::collections::VecDeque<&'static str>,
        data: &serde_json::Value,
        command: &str,
    ) -> Result<NamespaceBind>;
    fn is_transfer(&self, canonical: &str) -> bool;
    fn transfer(&self, context: TransferContext<'_>) -> Result<()>;
    fn restore_status(
        &self,
        state: Option<&str>,
        time_of_archival: Option<&str>,
        args: &crate::parameters::Values,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Result<String>;
    fn head_metadata(&self, response: &ureq::Response) -> serde_json::Value;

    fn listing_start(
        &self,
        enabled: bool,
        params: &mut crate::parameters::Values,
        total: Option<i64>,
    ) -> Option<Self::Listing>;
    fn listing_advance(
        &self,
        listing: &mut Self::Listing,
        params: &mut crate::parameters::Values,
        data: &serde_json::Value,
        next: Option<String>,
    ) -> ListingAdvance;
    fn patch_validate(&self, op: &Operation, args: &crate::parameters::Values) -> Result<()>;
    fn patch_start<'a>(
        &self,
        op: &Operation,
        reads: &'a std::collections::HashMap<&str, Operation>,
    ) -> Option<(Self::Preflight, &'a Operation)>;
    fn patch_apply(
        &self,
        preflight: &Self::Preflight,
        params: &mut crate::parameters::Values,
        data: &serde_json::Value,
    ) -> Result<()>;

    fn instance_lookup<'a>(
        &self,
        canonical: &str,
        params: &crate::parameters::Values,
        reads: &'a std::collections::HashMap<&str, Operation>,
    ) -> Option<&'a Operation>;
    fn set_instance_compartment(
        &self,
        params: &mut crate::parameters::Values,
        data: &serde_json::Value,
    );
    fn vnics_start(
        &self,
        canonical: &str,
        params: &crate::parameters::Values,
    ) -> Option<Self::Vnics>;
    fn vnics_attachments(
        &self,
        state: &mut Self::Vnics,
        rows: Vec<serde_json::Value>,
        next: Option<String>,
    ) -> Result<VnicsAdvance>;
    fn vnics_fetched(
        &self,
        state: &mut Self::Vnics,
        data: serde_json::Value,
    ) -> Result<VnicsAdvance>;
    fn vnics_not_found(&self, state: &mut Self::Vnics) -> Result<VnicsAdvance>;
    fn rover_node_lookup(&self, op: &Operation) -> Option<Operation>;
    fn rover_update_body(
        &self,
        operation: &Operation,
        args: &crate::parameters::Values,
        params: &mut crate::parameters::Values,
        data: &serde_json::Value,
    ) -> Result<Vec<u8>>;

    fn cache_new(&self, config: Option<&str>, scope: serde_json::Value) -> Option<Self::Cache>;
    fn cache_apply_defaults(
        &self,
        cache: &mut Self::Cache,
        region: Option<String>,
        endpoint: Option<String>,
    );
    fn cache_invalidate(&self, cache: Self::Cache);

    fn acquire(
        &self,
        agent: &ureq::Agent,
        auth: Option<&str>,
        federation: Option<String>,
        purpose: Option<&str>,
    ) -> Result<Identity>;
    fn pkcs11_open(
        &self,
        settings: crate::pkcs11::Settings,
        values: &std::collections::HashMap<String, String>,
    ) -> Result<(String, Box<dyn crate::signer::SigningKey>)>;
    fn renew(
        &self,
        config_path: &std::path::Path,
        profile: &str,
        region: Option<&str>,
        has_pass_phrase: bool,
    ) -> Result<()>;
}

pub fn execute<H: ExecutionHooks>(
    op: &Operation,
    reads: &std::collections::HashMap<&str, Operation>,
    opts: Options,
    args: &crate::parameters::Values,
    command: &str,
    canonical: &str,
    hooks: &H,
) -> Result<()> {
    let mut op = op;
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
    let object_copy = hooks.is_copy(op);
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
    hooks.validate_copy(op, args)?;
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
    // The pinned callbacks reject `--all` with a truthy `--limit`;
    // `--limit 0` is sent as the page size instead.
    if all && limit.is_some_and(|limit| limit != 0) {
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
    let (mut copy, copy_body) = match hooks.copy_start(op, args, &mut params)? {
        Some((copy, body)) => (Some(copy), body),
        None => (None, None),
    };
    // Retain the exact bytes for signing and retries, including non-UTF-8 input.
    let mut body = if op.lookup_rover_node {
        None
    } else if object_copy {
        copy_body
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
    let waiter_kind = crate::waiter::Kind::of(op);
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
        hooks.acquire(
            &agent,
            opts.auth.as_deref(),
            opts.federation.clone(),
            opts.purpose.as_deref().filter(|_| delegated.is_none()),
        )
    };
    let namespace = args
        .get("namespace_name")
        .or_else(|| args.get("namespace"))
        .and_then(|values| values.first())
        .map(String::as_str)
        .filter(|name| !name.is_empty() || !hooks.is_transfer(canonical));
    let function_mutation = op.service == "functions_management"
        && matches!(op.name, "update_function" | "delete_function");
    let mut invoke_cache = if function_mutation {
        hooks.cache_new(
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
    let (mut url, mut signer) = if principal_auth {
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
            attempt::Signer {
                key_id: principal.key_id,
                key: Box::new(principal.key),
            },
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
            Some(hooks.pkcs11_open(opts.pkcs11, &values)?)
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
            (
                url,
                attempt::Signer {
                    key_id: id,
                    key: token,
                },
            )
        } else {
            let key_id = if opts.auth.as_deref() == Some("security_token") {
                let Some(id) = crate::auth::session(&values)? else {
                    return hooks.renew(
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
            (
                url,
                attempt::Signer {
                    key_id,
                    key: Box::new(key),
                },
            )
        }
    };
    if log_group_by_id && !args.contains_key("log_group_id") {
        return Err(crate::output::StdoutError(
            "ValueError: Parameter logAnalyticsLogGroupId cannot be None, whitespace or empty string"
                .into(),
        )
        .into());
    }
    hooks.patch_validate(op, args)?;
    if let Some(copy) = &mut copy {
        hooks.copy_set_default_region(
            copy,
            opts.region.clone().or_else(|| cache_defaults.0.clone()),
        );
    }
    if let Some(cache) = &mut invoke_cache {
        hooks.cache_apply_defaults(cache, cache_defaults.0, cache_defaults.1);
    }
    let service = match opts.proxy {
        Some(proxy) => crate::transport::proxied(timeouts, opts.cert_bundle, &proxy)?,
        None => agent.clone(),
    };
    let propagated = crate::request_id::propagated(opts.propagation.as_deref(), opts.request_id);
    if hooks.is_transfer(canonical) {
        return hooks.transfer(TransferContext {
            agent: service,
            url,
            signer: (signer.key_id, signer.key),
            refresh: principal_auth.then_some(&acquire as &(dyn Fn() -> Result<Identity> + Sync)),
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
            command,
            canonical,
            args,
            format: &format,
            region: resolved_region.as_deref(),
            routing: opts.routing,
        });
    }
    let sender = attempt::Sender::new(
        service,
        opts.debug,
        opts.no_retry,
        opts.max_retries,
        principal_auth,
    );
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
    let mut database_listing = hooks.listing_start(database_list, &mut params, total);
    if database_listing.is_some() {
        op = &reads["db db-home list"];
    }
    let mut namespace_parameters = hooks.namespace_parameters(op, namespace, object_copy, &params);
    if !namespace_parameters.is_empty() {
        op = &reads["os ns get"];
    }
    let mut patch_preflight = None;
    if let Some((preflight, lookup)) = hooks.patch_start(op, reads) {
        patch_preflight = Some(preflight);
        op = lookup;
    }
    let mut lookup_instance_compartment = false;
    if let Some(lookup) = hooks.instance_lookup(canonical, &params, reads) {
        op = lookup;
        lookup_instance_compartment = true;
    }
    let mut vnics = hooks.vnics_start(canonical, &params);
    let mut fetching_vnic = false;
    let rover_node_read = hooks.rover_node_lookup(op);
    let mut lookup_rover_node = rover_node_read.is_some();
    if let Some(lookup) = &rover_node_read {
        op = lookup;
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
        let mut active_copy = copy.as_mut().filter(|_| op.name == "copy_object");
        if let Some(copy) = &mut active_copy {
            if body.is_none() {
                body = hooks.copy_finish(copy, op, &mut params)?;
            }
        }
        let head = object_probe && !lookup_namespace;
        if !database_list && !lookup_instance_compartment && !fetching_vnic {
            // `--all` pages at `--page-size`, falling back to a
            // provided `--limit 0`; otherwise fetch up to the limit.
            let page_limit = if all {
                size.or(limit)
            } else {
                total
                    .map(|n| n - rows.len() as i64)
                    .map(|n| n.min(size.unwrap_or(i64::MAX)))
            };
            if let Some(limit) = page_limit {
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
        let headers: Vec<(&str, &str)> = op
            .headers
            .iter()
            .filter(|(header, _)| !(head && *header == "range"))
            .filter_map(|(header, source)| {
                args.get(*source).map(|items| (*header, items[0].as_str()))
            })
            .collect();
        let decorate = |mut request: ureq::Request| {
            if let Some(key) = customer_key.as_ref().filter(|_| !lookup_namespace) {
                request = key.apply(request);
            }
            if let Some(copy) = &active_copy {
                request = hooks.copy_apply_encryption(copy, request);
            }
            request
        };
        let refresh = || {
            let principal = acquire()?;
            Ok(attempt::Signer {
                key_id: principal.key_id,
                key: Box::new(principal.key),
            })
        };
        let response = match sender.send(
            &attempt::Request {
                method,
                url: &url,
                accept: op.accept.unwrap_or("application/json"),
                content_type,
                body: body.as_deref(),
                sign_body: !lookup_namespace,
                delegated,
                fixed_request_id: callback_id
                    .as_deref()
                    .filter(|_| waiter.is_none())
                    .or(propagated.as_deref()),
                client_request_id: object_request_id
                    .as_deref()
                    .filter(|_| !lookup_namespace && (!object_copy || active_copy.is_some())),
                headers,
                decorate: &decorate,
                service: op.service,
                operation: if head { "head_object" } else { op.name },
                retryable: op.method == "GET" || object_metadata,
                not_modified_is_error: object_metadata && method == "HEAD",
                accept_not_found: fetching_vnic
                    || waiter
                        .as_ref()
                        .is_some_and(|wait| wait.accepts_not_found(404)),
            },
            &mut signer,
            &refresh,
        )? {
            attempt::Outcome::Response(response) => *response,
            attempt::Outcome::AcceptedNotFound => {
                if !fetching_vnic {
                    return Ok(());
                }
                let step = hooks.vnics_not_found(vnics.as_mut().expect("VNIC follow-up state"))?;
                if let Some(result) = vnics_step(
                    step,
                    &mut op,
                    &mut params,
                    &mut fetching_vnic,
                    reads,
                    &format,
                ) {
                    return result;
                }
                continue;
            }
            attempt::Outcome::Failed(err) => {
                if let Some(parameter) =
                    namespace_parameter.filter(|parameter| *parameter != "destination_namespace")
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
                if waiter_kind == crate::waiter::Kind::Deletion {
                    return Err(err);
                }
                if let Some(wait) = &mut waiter {
                    return wait
                        .report_error(original_metadata.take(), &format)
                        .and(Err(err));
                }
                return Err(err);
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
                let status = hooks.restore_status(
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
                    hooks.head_metadata(&response),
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
            hooks.set_instance_compartment(&mut params, &data);
            lookup_instance_compartment = false;
            op = operation;
            continue;
        }
        if fetching_vnic {
            let step = hooks.vnics_fetched(vnics.as_mut().expect("VNIC follow-up state"), data)?;
            if let Some(result) = vnics_step(
                step,
                &mut op,
                &mut params,
                &mut fetching_vnic,
                reads,
                &format,
            ) {
                return result;
            }
            continue;
        }
        if let Some(listing) = &mut database_listing {
            match hooks.listing_advance(listing, &mut params, &data, next) {
                ListingAdvance::Homes => continue,
                ListingAdvance::Databases => {
                    op = operation;
                    continue;
                }
                ListingAdvance::Done(rows) => {
                    return crate::output::write(
                        &mut std::io::stdout().lock(),
                        rows,
                        None,
                        &format,
                    );
                }
            }
        }
        if let Some(preflight) = patch_preflight.take() {
            hooks.patch_apply(&preflight, &mut params, &data)?;
            op = operation;
            continue;
        }
        if lookup_rover_node {
            body = Some(hooks.rover_update_body(operation, args, &mut params, &data)?);
            pre_request_stdout = operation
                .pre_request_stdout_if_empty
                .map(|(_, message)| message);
            lookup_rover_node = false;
            op = operation;
            continue;
        }
        if !namespace_parameters.is_empty() {
            match hooks.bind_namespace(&mut params, &mut namespace_parameters, &data, command)? {
                NamespaceBind::Pending => {}
                NamespaceBind::Resolved(source) => {
                    op = operation;
                    url = crate::endpoint::for_namespace(
                        url,
                        op.domain,
                        resolved_region.as_deref(),
                        opts.routing,
                        &source,
                    );
                }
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
                match wait.observe(&data) {
                    crate::waiter::Observation::Again => continue,
                    crate::waiter::Observation::TimedOut => {
                        if wait.kind() == crate::waiter::Kind::Deletion {
                            return Err(wait.timeout_error().into());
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
                        .and(Err(wait.timeout_error().into()));
                    }
                    crate::waiter::Observation::Reached => {
                        if wait.kind() == crate::waiter::Kind::Deletion {
                            return Ok(());
                        }
                    }
                }
            } else {
                let plan = match crate::waiter::plan(op, &data, work_id) {
                    Ok(plan) => plan,
                    Err(crate::waiter::Missing::WorkRequestId) => {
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
                    }
                    Err(crate::waiter::Missing::ResourceId) => {
                        return Err("missing resource ID for waiter".into());
                    }
                };
                if let Some(poll) = plan.operation {
                    if waiter_kind == crate::waiter::Kind::WorkRequest {
                        url = crate::endpoint::for_poll(
                            url,
                            poll.domain,
                            resolved_region.as_deref(),
                            opts.routing,
                            poll.service,
                        );
                    } else if plan.destination_poll && copy_backup {
                        // Copies use the returned ID in the destination region. An explicit
                        // endpoint, if supplied, remains in effect for both requests.
                        url = crate::endpoint::for_poll(
                            url,
                            poll.domain,
                            resolved_region.as_deref().and(destination),
                            opts.routing,
                            poll.service,
                        );
                    }
                    op = poll;
                } else {
                    op = &reads["network drg get"];
                }
                if let Some((name, id)) = plan.parameter {
                    params.insert(name.into(), vec![id]);
                }
                let mut pending = crate::waiter::Waiter::begin(
                    states,
                    waiter_kind,
                    state_field,
                    data,
                    number("max_wait_seconds"),
                    number("wait_interval_seconds"),
                );
                if let Some(error) = poll_error {
                    eprintln!("Encountered error while waiting for {} to enter the specified state. Outputting last known resource state", waiter_kind.subject());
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
                hooks.cache_invalidate(cache);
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
        if let Some(limit) = total.filter(|_| !object_listing && !all) {
            // The pinned up-to-limit helper slices `rows[:limit]`, so a
            // negative limit drops rows from the end.
            let keep = if limit < 0 {
                rows.len().saturating_sub(limit.unsigned_abs() as usize)
            } else {
                limit as usize
            };
            rows.truncate(keep);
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
        if let Some(state) = vnics.as_mut() {
            let step = hooks.vnics_attachments(state, std::mem::take(&mut rows), next)?;
            if let Some(result) = vnics_step(
                step,
                &mut op,
                &mut params,
                &mut fetching_vnic,
                reads,
                &format,
            ) {
                return result;
            }
            continue;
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

/// Apply one `list-vnics` follow-up step: fetch the next VNIC, or
/// render the collected VNICs and finish.
fn vnics_step<'a>(
    step: VnicsAdvance,
    op: &mut &'a Operation,
    params: &mut crate::parameters::Values,
    fetching_vnic: &mut bool,
    reads: &'a std::collections::HashMap<&str, Operation>,
    format: &crate::output::Format,
) -> Option<Result<()>> {
    match step {
        VnicsAdvance::Fetch { message, vnic_id } => {
            if let Some(message) = message {
                eprintln!("{message}");
            }
            params.insert("vnic_id".into(), vec![vnic_id]);
            *op = &reads["network vnic get"];
            *fetching_vnic = true;
            None
        }
        VnicsAdvance::Done {
            message,
            data,
            next,
        } => {
            if let Some(message) = message {
                eprintln!("{message}");
            }
            Some(crate::output::write(
                &mut std::io::stdout().lock(),
                data,
                next,
                format,
            ))
        }
    }
}

fn read_body(mut input: impl std::io::Read) -> Result<String> {
    let mut text = String::new();
    input.read_to_string(&mut text)?;
    Ok(text)
}

pub fn durations(connect: i64, read: i64) -> Result<(Duration, Duration)> {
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_reads_are_propagated() {
        assert!(read_body(&b"\xff"[..]).is_err());
        assert_eq!(read_body(&b"hello"[..]).unwrap(), "hello");
    }
}
