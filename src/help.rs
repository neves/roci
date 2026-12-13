use std::collections::HashMap;

const SERVICES: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/help.rs"));

fn load(bytes: &[u8]) -> HashMap<String, String> {
    let decoded =
        miniz_oxide::inflate::decompress_to_vec_zlib(bytes).expect("embedded help archive");
    serde_json::from_slice(&decoded).expect("embedded help records")
}

pub fn lookup(path: &str) -> Option<String> {
    if path.is_empty() {
        let data = include_bytes!("../data/root.zlib");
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
            include_str!("../data/commands.txt").lines().collect();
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
    }
}
