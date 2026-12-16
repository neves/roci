//! Temporary execution adapter: service preflight and response decisions
//! stay with their current owners while the shared request path runs in
//! the CLI engine. Object Storage hooks delegate to
//! `roci-object-storage` (tickets 08-10). Each remaining hook is retired
//! as its command group migrates (tickets 11-15); when the last hook
//! moves, this file goes away.

use roci_cli_engine::client::{
    CopyStart, ExecutionHooks, Identity, ListingAdvance, NamespaceBind, RoverAdvance, RoverEvent,
    TransferContext, VnicsAdvance,
};
use roci_cli_engine::operation::Operation;
use roci_cli_engine::parameters::Values;

use crate::Result;

struct Hooks;

impl ExecutionHooks for Hooks {
    type Copy = roci_object_storage::copy::Copy;
    type Listing = roci_database::listing::Listing;
    type Preflight = roci_database::patch::Preflight;
    type Cache = crate::functions::EndpointCache;
    type Vnics = roci_compute::ListVnics;
    type Rover = crate::rover::add_workload::AddWorkload;

    fn is_copy(&self, op: &Operation) -> bool {
        roci_object_storage::copy::Copy::is_copy(op)
    }
    fn validate_copy(&self, op: &Operation, args: &Values) -> Result<()> {
        roci_object_storage::copy::Copy::validate(op, args).map_err(Into::into)
    }
    fn copy_start(
        &self,
        op: &Operation,
        args: &Values,
        params: &mut Values,
    ) -> CopyStart<Self::Copy> {
        roci_object_storage::copy::Copy::start(op, args, params)
    }
    fn copy_set_default_region(&self, copy: &mut Self::Copy, region: Option<String>) {
        copy.set_default_region(region);
    }
    fn copy_finish(
        &self,
        copy: &mut Self::Copy,
        op: &Operation,
        params: &mut Values,
    ) -> Result<Option<Vec<u8>>> {
        copy.finish(op, params)
    }
    fn copy_apply_encryption(&self, copy: &Self::Copy, request: ureq::Request) -> ureq::Request {
        copy.apply_encryption(request)
    }
    fn namespace_parameters(
        &self,
        op: &Operation,
        namespace: Option<&str>,
        copy: bool,
        params: &Values,
    ) -> std::collections::VecDeque<&'static str> {
        roci_object_storage::copy::namespace_parameters(op, namespace, copy, params)
    }
    fn bind_namespace(
        &self,
        params: &mut Values,
        queue: &mut std::collections::VecDeque<&'static str>,
        data: &serde_json::Value,
        command: &str,
    ) -> Result<NamespaceBind> {
        roci_object_storage::copy::bind_namespace(params, queue, data, command)
            .map(|bind| match bind {
                roci_object_storage::copy::Bind::Pending => NamespaceBind::Pending,
                roci_object_storage::copy::Bind::Resolved(source) => {
                    NamespaceBind::Resolved(source)
                }
            })
            .map_err(Into::into)
    }
    fn is_transfer(&self, canonical: &str, args: &Values) -> bool {
        roci_object_storage::transfer::is_transfer(canonical)
            || roci_object_storage::transfer::is_bucket_empty(canonical, args)
    }
    fn transfer(&self, context: TransferContext<'_>) -> Result<()> {
        let mut client = roci_object_storage::transfer::TransferClient {
            agent: context.agent,
            url: context.url,
            signer: std::sync::Mutex::new(context.signer),
            refresh: context.refresh,
            delegated: context.delegated,
            request_id: context.request_id,
            debug: context.debug,
            retry_limit: context.retry_limit,
            retry_mutations: false,
        };
        let kind = roci_object_storage::transfer::kind_for(context.canonical, context.args)
            .expect("engine only calls transfer for transfer commands");
        roci_object_storage::transfer::transfer(
            &mut client,
            kind,
            context.command,
            context.args,
            context.format,
            context.region,
            context.routing,
        )
    }
    fn restore_status(
        &self,
        state: Option<&str>,
        time_of_archival: Option<&str>,
        args: &Values,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Result<String> {
        roci_object_storage::restore_status(state, time_of_archival, args, now).map_err(Into::into)
    }
    fn head_metadata(&self, response: &ureq::Response) -> serde_json::Value {
        roci_object_storage::head_metadata(response)
    }
    fn listing_start(
        &self,
        enabled: bool,
        params: &mut Values,
        total: Option<i64>,
    ) -> Option<Self::Listing> {
        roci_database::listing::Listing::start(enabled, params, total)
    }
    fn listing_advance(
        &self,
        listing: &mut Self::Listing,
        params: &mut Values,
        data: &serde_json::Value,
        next: Option<String>,
    ) -> ListingAdvance {
        match listing.advance(params, data, next) {
            roci_database::listing::Advance::Homes => ListingAdvance::Homes,
            roci_database::listing::Advance::Databases => ListingAdvance::Databases,
            roci_database::listing::Advance::Done(rows) => ListingAdvance::Done(rows),
        }
    }
    fn patch_validate(&self, op: &Operation, args: &Values) -> Result<()> {
        roci_database::patch::Preflight::validate(op, args).map_err(Into::into)
    }
    fn patch_start<'a>(
        &self,
        op: &Operation,
        reads: &'a std::collections::HashMap<&str, Operation>,
    ) -> Option<(Self::Preflight, &'a Operation)> {
        roci_database::patch::Preflight::start(op, reads)
    }
    fn patch_apply(
        &self,
        preflight: &Self::Preflight,
        params: &mut Values,
        data: &serde_json::Value,
    ) -> Result<()> {
        preflight.apply(params, data).map_err(Into::into)
    }
    fn instance_lookup<'a>(
        &self,
        canonical: &str,
        params: &Values,
        reads: &'a std::collections::HashMap<&str, Operation>,
    ) -> Option<&'a Operation> {
        roci_compute::instance_lookup(canonical, params, reads)
    }
    fn set_instance_compartment(&self, params: &mut Values, data: &serde_json::Value) {
        roci_compute::set_instance_compartment(params, data);
    }
    fn vnics_start(&self, canonical: &str, params: &Values) -> Option<Self::Vnics> {
        roci_compute::vnics_start(canonical, params)
    }
    fn vnics_attachments(
        &self,
        state: &mut Self::Vnics,
        rows: Vec<serde_json::Value>,
        next: Option<String>,
    ) -> Result<VnicsAdvance> {
        state.attachments(rows, next).map_err(Into::into)
    }
    fn vnics_fetched(
        &self,
        state: &mut Self::Vnics,
        data: serde_json::Value,
    ) -> Result<VnicsAdvance> {
        state.fetched(data).map_err(Into::into)
    }
    fn vnics_not_found(&self, state: &mut Self::Vnics) -> Result<VnicsAdvance> {
        state.not_found().map_err(Into::into)
    }
    fn rover_start(&self, op: &Operation, args: &Values) -> Option<(Self::Rover, Operation)> {
        crate::rover::add_workload::start(op, args)
    }
    fn rover_advance(&self, state: &mut Self::Rover, event: RoverEvent) -> Result<RoverAdvance> {
        state.advance(event, &mut crate::rover::add_workload::confirm)
    }
    fn cache_new(&self, config: Option<&str>, scope: serde_json::Value) -> Option<Self::Cache> {
        crate::functions::EndpointCache::new(config, scope)
    }
    fn cache_apply_defaults(
        &self,
        cache: &mut Self::Cache,
        region: Option<String>,
        endpoint: Option<String>,
    ) {
        cache.apply_defaults(region, endpoint);
    }
    fn cache_invalidate(&self, cache: Self::Cache) {
        cache.invalidate();
    }
    fn acquire(
        &self,
        agent: &ureq::Agent,
        auth: Option<&str>,
        federation: Option<String>,
        purpose: Option<&str>,
    ) -> Result<Identity> {
        if auth == Some("oke_workload_identity") {
            crate::oke::acquire()
        } else if auth == Some("resource_principal") {
            crate::resource::acquire(agent, federation)
        } else {
            crate::instance::acquire(agent, federation, purpose)
        }
    }
    fn pkcs11_open(
        &self,
        settings: roci_cli_engine::pkcs11::Settings,
        values: &std::collections::HashMap<String, String>,
    ) -> Result<(String, Box<dyn roci_cli_engine::signer::SigningKey>)> {
        crate::pkcs11::open(settings, values).map(|(id, token)| {
            (
                id,
                Box::new(token) as Box<dyn roci_cli_engine::signer::SigningKey>,
            )
        })
    }
    fn renew(
        &self,
        config_path: &std::path::Path,
        profile: &str,
        region: Option<&str>,
        has_pass_phrase: bool,
    ) -> Result<()> {
        roci_session::renew::run(config_path, profile, region, has_pass_phrase)
    }
}

pub fn execute(
    op: &Operation,
    reads: &std::collections::HashMap<&str, Operation>,
    opts: roci_cli_engine::global_options::Options,
    args: &Values,
    command: &str,
    canonical: &str,
) -> Result<()> {
    roci_cli_engine::client::execute(op, reads, opts, args, command, canonical, &Hooks)
}
