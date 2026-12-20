use super::{sync, Format, Values};
use crate::transfer::tests::client;
use proptest::prelude::*;
use proptest::test_runner::{Config, FileFailurePersistence, RngAlgorithm, RngSeed, TestRunner};
use serde_json::json;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::Duration,
};
use tiny_http::{Response, Server};

fn snapshot(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut entries = BTreeMap::new();
    for item in fs::read_dir(root).unwrap() {
        let path = item.unwrap().path();
        if path.is_dir() {
            entries.extend(snapshot(&path));
            entries.insert(path, None);
        } else {
            entries.insert(path.clone(), Some(fs::read(path).unwrap()));
        }
    }
    entries
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Scenario {
    Install,
    Replace,
    Truncated,
    Conflict,
    Outside,
    Dry,
}

#[test]
fn property_download_changes_only_the_completed_target() {
    use Scenario::*;
    let file = std::env::temp_dir().join("roci-property-download.regressions");
    let path = Box::leak(file.to_string_lossy().into_owned().into_boxed_str());
    let mut runner = TestRunner::new(Config {
        cases: 64,
        max_local_rejects: 1024,
        max_global_rejects: 256,
        max_flat_map_regens: 1024,
        failure_persistence: Some(Box::new(FileFailurePersistence::Direct(path))),
        test_name: Some("property_download"),
        max_shrink_time: 5000,
        max_shrink_iters: 1024,
        max_default_size_range: 100,
        verbose: 0,
        rng_algorithm: RngAlgorithm::ChaCha,
        rng_seed: RngSeed::Fixed(105),
        ..Config::default()
    });
    let cases = (
        prop::sample::select(vec![Install, Replace, Truncated, Conflict, Outside, Dry]),
        1usize..4,
        "[a-z]{1,8}",
        prop::collection::vec(any::<u8>(), 1..65),
    );
    let seen = std::cell::Cell::new(0u8);
    runner.run(&cases, |(scenario, depth, leaf, bytes)| {
        seen.set(seen.get() | (1 << scenario as u8));
        let home = tempfile::tempdir().unwrap();
        let dest = home.path().join("dest");
        let name = if scenario == Outside { "../sibling".into() } else {
            format!("{}file-{leaf}", "sub/".repeat(depth))
        };
        let target = dest.join(&name);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(home.path().join("sibling"), b"unchanged").unwrap();
        fs::write(dest.join("keep"), b"local").unwrap();
        match scenario {
            Replace | Truncated | Dry => fs::write(&target, b"previous").unwrap(),
            Conflict => fs::create_dir(&target).unwrap(),
            _ => {}
        }
        let mut expected = snapshot(home.path());
        if matches!(scenario, Install | Replace) {
            expected.insert(target, Some(bytes.clone()));
        }
        let server = Server::http("127.0.0.1:0").unwrap();
        let client = client(format!("http://{}",server.server_addr()).parse().unwrap());
        let listing = json!({"objects":[{"name":name, "size":bytes.len()}]}).to_string();
        let args = Values::from([
            ("dest_dir".into(), vec![dest.display().to_string()]),
            ("dry_run".into(), vec![(scenario == Dry).to_string()]),
        ]);
        // A null query keeps generated summaries out of the test process stdout.
        let format = Format { query: Some(Ok("missing".into())), ..Format::default() };
        let result = std::thread::scope(|scope| {
            let worker = scope.spawn(|| sync(&client, "/n/store/b/demo", &args, &format).map_err(|e| e.is::<roci_cli_engine::output::SilentError>()));
            let receive = || server.recv_timeout(Duration::from_secs(3)).unwrap().unwrap();
            let list = receive();
            assert_eq!(list.url(), "/n/store/b/demo/o?limit=1000&fields=name%2Csize%2CtimeModified%2CarchivalState");
            list.respond(Response::from_string(listing)).unwrap();
            if matches!(scenario, Install | Replace | Truncated) {
                let get = receive();
                assert_eq!(get.url(), format!("/n/store/b/demo/o/{}",name.replace('/', "%2F")));
                let len = bytes.len() - usize::from(scenario == Truncated);
                get.respond(Response::from_data(&bytes[..len])).unwrap();
            }
            let result = worker.join().unwrap();
            assert!(server.try_recv().unwrap().is_none());
            result
        });
        let success = matches!(scenario, Install | Replace | Dry);
        prop_assert_eq!(result, if success { Ok(()) } else { Err(true) });
        prop_assert_eq!(snapshot(home.path()), expected);
        Ok(())
    }).unwrap();
    assert_eq!(seen.get(), 0b111111);
}
