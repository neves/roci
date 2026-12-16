//! Bulk Object Storage adapter: bulk-delete, bulk-delete-versions,
//! bulk-upload, bulk-download and sync stay in the executable until
//! ticket 10 moves them into `roci-object-storage`. Uploads, multipart
//! and the transfer client already live in that crate (ticket 09); this
//! adapter only dispatches the bulk leaves through its namespace
//! resolution and shared transfer behavior. Ticket 10 deletes this file.

mod bulk;

use crate::output::Format;
use crate::parameters::Values;
use crate::Result;
use roci_object_storage::transfer::TransferClient;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum BulkKind {
    BulkDelete,
    BulkDeleteVersions,
    BulkUpload,
    BulkDownload,
    Sync,
}

impl BulkKind {
    pub(crate) fn from_command(command: &str) -> Option<Self> {
        match command {
            "os object bulk-delete" => Some(Self::BulkDelete),
            "os object bulk-delete-versions" => Some(Self::BulkDeleteVersions),
            "os object bulk-upload" => Some(Self::BulkUpload),
            "os object bulk-download" => Some(Self::BulkDownload),
            "os object sync" => Some(Self::Sync),
            _ => None,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn transfer_bulk(
    client: &mut TransferClient<'_>,
    kind: BulkKind,
    command: &str,
    args: &Values,
    format: &Format,
    region: Option<&str>,
    routing: crate::endpoint::Routing,
) -> Result<()> {
    let bucket =
        roci_object_storage::transfer::resolve_bucket(client, command, args, region, routing)?;
    match kind {
        BulkKind::BulkDelete => bulk::delete(client, &bucket, args, format, false),
        BulkKind::BulkDeleteVersions => bulk::delete(client, &bucket, args, format, true),
        BulkKind::BulkUpload => bulk::upload(client, &bucket, args, format),
        BulkKind::BulkDownload => bulk::download(client, &bucket, args, format),
        BulkKind::Sync => bulk::sync(client, &bucket, args, format),
    }
}

/// Transfer client for bulk unit tests; the crate's own test helper is
/// not visible across the boundary. Retired with this adapter in
/// ticket 10.
#[cfg(test)]
pub(crate) fn test_client(url: url::Url) -> TransferClient<'static> {
    struct TestKey;
    impl crate::signer::SigningKey for TestKey {
        fn signature(&self, _: &str) -> Result<String> {
            Ok("test-signature".into())
        }
    }
    TransferClient {
        agent: ureq::AgentBuilder::new()
            .timeout(std::time::Duration::from_secs(2))
            .build(),
        url,
        signer: std::sync::Mutex::new(("old-key".into(), Box::new(TestKey))),
        refresh: None,
        delegated: None,
        request_id: None,
        debug: false,
        retry_limit: 0,
    }
}
