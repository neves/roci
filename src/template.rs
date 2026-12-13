use serde_json::Value;
use std::collections::HashMap;

const SERVICES: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/templates.rs"));
type Examples = HashMap<String, HashMap<String, Value>>;

fn load(data: &[u8]) -> Examples {
    let decoded = miniz_oxide::inflate::decompress_to_vec_zlib(data).expect("template archive");
    serde_json::from_slice(&decoded).expect("embedded templates")
}

pub fn render(path: &str, name: &str) -> bool {
    let service = path.split(' ').next().unwrap();
    let i = SERVICES
        .binary_search_by_key(&service, |(name, _)| *name)
        .unwrap();
    let Some(examples) = load(SERVICES[i].1).remove(path) else {
        return false;
    };
    if let Some(example) = examples.get(name) {
        println!("{}", serde_json::to_string_pretty(example).unwrap());
    } else {
        eprintln!("Option {name} is not a recognized complex type, so no example JSON can be produced. Invoke help for this command (--help/-h/-?) to see available documentation on this option");
    }
    true
}

#[test]
fn templates_only_cover_commands_with_json_input() {
    let mut count = 0;
    for (_, bytes) in SERVICES {
        for (path, examples) in load(bytes) {
            assert!(crate::index::lookup(&path).is_some());
            assert!(examples[""].is_object());
            count += 1;
        }
    }
    assert_eq!(count, 9363);
    assert!(!render("profile current", ""));
}
