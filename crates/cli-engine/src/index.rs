use roci_command_data::{COMMAND_OFFSETS as OFFSETS, COMMAND_PATHS as PATHS};

// Fixed-width offsets let dispatch search the embedded UTF-8 paths without
// constructing a command tree or decoding any service metadata.
pub fn lookup(path: &str) -> Option<&'static str> {
    position(path).map(|index| &PATHS[OFFSETS[index] as usize..OFFSETS[index + 1] as usize])
}

/// Index of a leaf in pinned inventory (`data/commands.txt`) order,
/// for data keyed by that order such as the compatibility snapshot.
pub fn position(path: &str) -> Option<usize> {
    let entry = |pair: &[u32]| &PATHS[pair[0] as usize..pair[1] as usize];
    let mut low = 0;
    let mut high = OFFSETS.len() - 1;
    while low < high {
        let mid = low + (high - low) / 2;
        let current = entry(&OFFSETS[mid..]);
        match current.cmp(path) {
            std::cmp::Ordering::Less => low = mid + 1,
            std::cmp::Ordering::Greater => high = mid,
            std::cmp::Ordering::Equal => return Some(mid),
        }
    }
    None
}

/// Every pinned leaf command path, in inventory order. Iterating
/// the embedded offsets constructs no index and decodes no service
/// metadata, so unrelated invocations pay nothing for search.
pub fn paths() -> impl Iterator<Item = &'static str> {
    OFFSETS
        .windows(2)
        .map(|pair| &PATHS[pair[0] as usize..pair[1] as usize])
}

/// Distinct child command words under a group path (empty for the root),
/// in inventory order.
pub fn children(prefix: &str) -> Vec<&'static str> {
    let mut children: Vec<&'static str> = Vec::new();
    for pair in OFFSETS.windows(2) {
        let path = &PATHS[pair[0] as usize..pair[1] as usize];
        let rest = if prefix.is_empty() {
            Some(path)
        } else {
            path.strip_prefix(prefix)
                .and_then(|rest| rest.strip_prefix(' '))
        };
        if let Some(rest) = rest {
            let child = rest.split(' ').next().unwrap();
            if children.last() != Some(&child) {
                children.push(child);
            }
        }
    }
    children
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_pinned_command_resolves() {
        let inventory = include_str!("../../../data/commands.txt");
        assert_eq!(inventory.lines().count(), 9397);
        for (index, path) in inventory.lines().enumerate() {
            assert_eq!(lookup(path), Some(path));
            assert_eq!(position(path), Some(index));
        }
        assert_eq!(position("iam region"), None);
        for partial in ["", "iam", "iam region", "iam region list bogus", "zzz"] {
            assert_eq!(lookup(partial), None);
        }
        assert!(children("").contains(&"iam"));
        assert!(children("iam region").contains(&"list"));
        assert!(children("iam region list").is_empty());
        assert!(children("bogus").is_empty());
        let all: Vec<_> = paths().collect();
        assert_eq!(all.len(), 9397);
        assert_eq!(
            all.first().copied(),
            Some("access-governance-cp governance-instance change-compartment")
        );
        assert!(all.windows(2).all(|pair| pair[0] < pair[1]));
    }
}
