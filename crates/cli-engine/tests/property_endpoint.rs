mod support;

use proptest::prelude::*;
use roci_cli_engine::endpoint::{for_namespace, for_poll, origin, Routing};
use url::Url;

const STORAGE: &str = "objectstorage.{region}.{domain}";
const POLL: &str = "iaas.{region}.{domain}";

#[test]
fn service_hosts_follow_region_and_client_capabilities() {
    // Independent host suffixes for public, government and dedicated realms.
    let regions = prop::sample::select(vec![
        ("iad", "us-ashburn-1", "oraclecloud.com"),
        ("ltn", "uk-gov-london-1", "oraclegovcloud.uk"),
        ("ahu", "me-abudhabi-3", "oraclecloud26.com"),
    ]);
    let cases = (regions, any::<bool>(), any::<bool>(), "[a-z][a-z0-9]{0,11}");
    support::runner("endpoint", 107)
        .run(&cases, |((alias, region, domain), dual, realm, ns)| {
            let routing = Routing { dual, realm };
            let current = Url::parse("https://database.example/").unwrap();
            let expected = format!("https://identity.{region}.oci.{domain}");
            let suffix = match (realm && alias == "iad", dual) {
                (true, true) => format!("{ns}.objectstorage.{region}.ds.oci.customer-oci.com"),
                (true, false) => format!("{ns}.objectstorage.{region}.oci.customer-oci.com"),
                (false, true) => format!("objectstorage.{region}.ds.oci.{domain}"),
                (false, false) => format!("objectstorage.{region}.{domain}"),
            };
            for spelling in [alias.to_uppercase(), region.to_owned()] {
                prop_assert_eq!(
                    origin("identity.{region}.oci.{domain}", &spelling).unwrap(),
                    expected.as_str()
                );
                let storage =
                    for_namespace(current.clone(), STORAGE, Some(&spelling), routing, &ns);
                prop_assert_eq!(storage.as_str(), format!("https://{suffix}/"));
                // work_request shares the iaas prefix but has no dual-stack template.
                let poll = for_poll(
                    current.clone(),
                    POLL,
                    Some(&spelling),
                    routing,
                    "work_request",
                );
                prop_assert_eq!(poll.as_str(), format!("https://iaas.{region}.{domain}/"));
            }
            let invalid = format!("{alias}/{ns}");
            prop_assert_eq!(
                origin(STORAGE, &invalid).unwrap_err().to_string(),
                "invalid region"
            );
            Ok(())
        })
        .unwrap();
}

#[test]
fn explicit_loopback_endpoint_survives_polling_and_discovery() {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let endpoint = Url::parse(&format!("http://{}/override", server.server_addr())).unwrap();
    let routing = Routing {
        realm: true,
        dual: true,
    };
    let poll = for_poll(endpoint.clone(), POLL, None, routing, "work_request");
    assert_eq!(poll, endpoint);
    let discovered = for_namespace(poll, STORAGE, None, routing, "demo");
    assert_eq!(discovered, endpoint);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let request = server
                .recv_timeout(std::time::Duration::from_secs(3))
                .unwrap()
                .unwrap();
            assert_eq!(request.url(), "/override");
            request.respond(tiny_http::Response::empty(204)).unwrap();
        });
        let response = ureq::get(discovered.as_str())
            .timeout(std::time::Duration::from_secs(3))
            .call()
            .unwrap();
        assert_eq!(response.status(), 204);
    });
}
