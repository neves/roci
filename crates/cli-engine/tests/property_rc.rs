mod support;

use proptest::prelude::*;
use roci_cli_engine::{parameters, rc::RcFile};

const COMMAND: &str = "os bucket list";
// Increasing priority within each scope: alias first, canonical name last.
const KEYS: [&str; 8] = [
    "count",
    "limit",
    "os.count",
    "os.limit",
    "os.bucket.count",
    "os.bucket.limit",
    "os.bucket.list.count",
    "os.bucket.list.limit",
];

fn effective(rc: &RcFile, explicit: bool) -> Option<String> {
    let mut args = vec!["--compartment-id=example".to_owned()];
    if explicit {
        args.push("--limit=99".into());
    }
    parameters::parse(COMMAND, COMMAND, rc, args.into_iter(), false, false)
        .unwrap()
        .remove("limit")
        .map(|v| v[0].clone())
}

#[test]
fn defaults_follow_specificity_then_flag_priority() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("oci_cli_rc");
    let load = |entries: &[usize], extra: bool| {
        let mut text = String::from(
            "[OCI_CLI_PARAM_ALIASES]\n--count=--limit\n[DEFAULT]\nos.namespace=mock\n[TEAM]\n",
        );
        for &i in entries {
            text.push_str(&format!("{}={}\n", KEYS[i], i + 1));
        }
        if extra {
            text.push_str("os.object.list.limit=bad\n[OTHER]\nlimit=bad\n");
        }
        std::fs::write(&path, text).unwrap();
        let mut rc = RcFile::load(Some(path.display().to_string()));
        rc.select(Some("TEAM".into()));
        rc
    };
    // Bias toward absent defaults and ties at every level.
    let cases = (
        prop_oneof![Just(0u8), Just(255), any::<u8>()],
        any::<[u16; 8]>(),
    );
    support::runner("rc", 104)
        .run(&cases, |(mask, order)| {
            let mut entries: Vec<usize> = (0..8).filter(|i| mask & (1 << i) != 0).collect();
            let expected = entries.last().map(|i| (i + 1).to_string());
            prop_assert_eq!(effective(&load(&entries, false), false), expected.clone());
            entries.sort_by_key(|&i| order[i]);
            let rc = load(&entries, true);
            prop_assert_eq!(effective(&rc, false), expected);
            prop_assert_eq!(effective(&rc, true), Some("99".into()));
            if let Some(winner) = entries.iter().copied().max() {
                entries.retain(|&i| i != winner);
                let fallback = entries.iter().max().map(|i| (i + 1).to_string());
                prop_assert_eq!(effective(&load(&entries, true), false), fallback);
            }
            Ok(())
        })
        .unwrap();
}
