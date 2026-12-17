use std::collections::HashMap;

use roci_command_data::HELP as SERVICES;

fn load(bytes: &[u8]) -> HashMap<String, String> {
    let decoded =
        miniz_oxide::inflate::decompress_to_vec_zlib(bytes).expect("embedded help archive");
    serde_json::from_slice(&decoded).expect("embedded help records")
}

/// The one-paragraph description from a help record: the indented
/// text between the usage line and the options, collapsed to one
/// line. Empty when the record carries no description paragraph.
fn description(help: &str) -> String {
    let mut lines = help.lines();
    // Skip the usage line and the blank line after it.
    let _ = lines.next();
    let mut paragraph = Vec::new();
    for line in lines {
        let line = line.trim();
        if line.is_empty() {
            if paragraph.is_empty() {
                continue;
            }
            break;
        }
        if line == "Options:" {
            break;
        }
        paragraph.push(line);
    }
    paragraph.join(" ")
}

/// Every pinned leaf command with its help description, in
/// canonical-path order. Each service archive is decoded once.
/// Only callers that need the whole catalog (offline command
/// search) pay this; ordinary dispatch keeps using `lookup`.
pub fn descriptions() -> Vec<(&'static str, String)> {
    let mut catalog = Vec::new();
    for (_, bytes) in SERVICES {
        for (path, help) in load(bytes) {
            if let Some(leaf) = crate::index::lookup(&path) {
                catalog.push((leaf, description(&help)));
            }
        }
    }
    catalog.sort_by(|a, b| a.0.cmp(b.0));
    catalog
}

pub fn lookup(path: &str) -> Option<String> {
    if path.is_empty() {
        let data = include_bytes!("../../../data/root.zlib");
        return Some(
            String::from_utf8(miniz_oxide::inflate::decompress_to_vec_zlib(data).unwrap()).unwrap(),
        );
    }
    let service = path.split(' ').next().unwrap();
    let index = SERVICES
        .binary_search_by_key(&service, |(name, _)| *name)
        .ok()?;
    load(SERVICES[index].1).remove(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn help_covers_the_entire_inventory() {
        let mut remaining: std::collections::HashSet<_> =
            include_str!("../../../data/commands.txt").lines().collect();
        for (name, bytes) in SERVICES {
            let records = load(bytes);
            assert!(records.contains_key(*name));
            for (path, help) in records {
                assert!(help.starts_with("Usage: "), "{path}");
                remaining.remove(path.as_str());
            }
        }
        assert!(remaining.is_empty(), "{remaining:?}");
        assert_eq!(lookup("missing service"), None);
        assert_eq!(lookup("iam missing"), None);
        let catalog = descriptions();
        assert_eq!(catalog.len(), 9397);
        assert!(catalog.windows(2).all(|pair| pair[0].0 < pair[1].0));
        let region = catalog
            .iter()
            .find(|(path, _)| *path == "iam region list")
            .unwrap();
        assert!(region.1.contains("Lists all the regions"), "{}", region.1);
        assert_eq!(description("Usage: oci x\n\nOptions:\n  --a"), "");
        assert_eq!(
            description("Usage: oci x\n\n  Does a thing\n  over lines.\n\nOptions:"),
            "Does a thing over lines."
        );
    }
}
