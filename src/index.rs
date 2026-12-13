// Fixed-width offsets let dispatch search the embedded UTF-8 paths without
// constructing a command tree or decoding any service metadata.
const PATHS: &str = include_str!(concat!(env!("OUT_DIR"), "/commands"));
const OFFSETS: &[u32] = include!(concat!(env!("OUT_DIR"), "/offsets.rs"));

pub fn lookup(path: &str) -> Option<&'static str> {
    let entry = |pair: &[u32]| &PATHS[pair[0] as usize..pair[1] as usize];
    let mut low = 0;
    let mut high = OFFSETS.len() - 1;
    while low < high {
        let mid = low + (high - low) / 2;
        let current = entry(&OFFSETS[mid..]);
        match current.cmp(path) {
            std::cmp::Ordering::Less => low = mid + 1,
            std::cmp::Ordering::Greater => high = mid,
            std::cmp::Ordering::Equal => return Some(current),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_pinned_command_resolves() {
        let paths = include_str!("../data/commands.txt");
        assert_eq!(paths.lines().count(), 9397);
        for path in paths.lines() {
            assert_eq!(lookup(path), Some(path));
        }
        for partial in ["", "iam", "iam region", "iam region list bogus", "zzz"] {
            assert_eq!(lookup(partial), None);
        }
    }
}
