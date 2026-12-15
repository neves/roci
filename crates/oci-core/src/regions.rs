//! Pinned region catalog and service-origin expansion.
//!
//! The catalog rows are the existing pinned data file, referenced at
//! compile time; they are not copied or regenerated here.
const REGIONS: &str = include_str!("../../../data/regions.txt");

/// Strict catalog lookup: resolve an alias or canonical name (already
/// ASCII-lowercased by the caller) to its canonical name and domain.
/// Returns `None` for regions absent from the catalog; no fallback is
/// applied here.
pub fn lookup(region: &str) -> Option<(&'static str, &'static str)> {
    REGIONS.lines().find_map(|line| {
        let (alias, rest) = line.split_once(' ').unwrap();
        let (name, domain) = rest.split_once(' ').unwrap();
        (region == alias || region == name).then_some((name, domain))
    })
}

/// Canonical region names in catalog order.
pub fn canonical_names() -> impl Iterator<Item = &'static str> {
    REGIONS
        .lines()
        .map(|line| line.split_once(' ').unwrap().1.split_once(' ').unwrap().0)
}

/// Expand a service template (`{region}` / `{domain}` placeholders) for a
/// region alias, canonical name, or syntactically valid unknown region
/// (which falls back to `oraclecloud.com`).
pub fn origin(template: &str, region: &str) -> Result<String, String> {
    let region = region.to_ascii_lowercase();
    if region.is_empty()
        || !region
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err("invalid region".into());
    }
    let expand = |name: &str, domain: &str| {
        format!(
            "https://{}",
            template
                .replace("{region}", name)
                .replace("{domain}", domain)
        )
    };
    match lookup(&region) {
        Some((name, domain)) => Ok(expand(name, domain)),
        None => Ok(expand(&region, "oraclecloud.com")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strict_lookup_resolves_alias_and_name_without_fallback() {
        assert_eq!(lookup("ams"), Some(("eu-amsterdam-1", "oraclecloud.com")));
        assert_eq!(
            lookup("eu-amsterdam-1"),
            Some(("eu-amsterdam-1", "oraclecloud.com"))
        );
        assert_eq!(lookup("ahu"), Some(("me-abudhabi-3", "oraclecloud26.com")));
        assert_eq!(lookup("zz-new-1"), None);
        assert_eq!(lookup("AMS"), None);
    }

    #[test]
    fn origin_expands_both_placeholders_and_falls_back_for_unknowns() {
        assert_eq!(
            origin("identity.{region}.oci.{domain}", "AMS").unwrap(),
            "https://identity.eu-amsterdam-1.oci.oraclecloud.com"
        );
        assert_eq!(
            origin("identity.{region}.{domain}", "ahu").unwrap(),
            "https://identity.me-abudhabi-3.oraclecloud26.com"
        );
        assert_eq!(
            origin("identity.{region}.{domain}", "zz-new-1").unwrap(),
            "https://identity.zz-new-1.oraclecloud.com"
        );
        assert_eq!(
            origin("identity.{region}.{domain}", ""),
            Err("invalid region".into())
        );
        assert_eq!(
            origin("identity.{region}.{domain}", "bad/path"),
            Err("invalid region".into())
        );
        assert_eq!(
            origin("identity.{region}.{domain}", "bad.region"),
            Err("invalid region".into())
        );
    }

    #[test]
    fn every_alias_and_name_resolve_to_the_same_pair() {
        assert_eq!(REGIONS.lines().count(), 85);
        assert_eq!(canonical_names().count(), 85);
        for line in REGIONS.lines() {
            let cols: Vec<_> = line.split_whitespace().collect();
            assert_eq!(lookup(cols[0]), Some((cols[1], cols[2])));
            assert_eq!(lookup(cols[1]), Some((cols[1], cols[2])));
            assert_eq!(
                origin("identity.{region}.{domain}", cols[0]).unwrap(),
                origin("identity.{region}.{domain}", cols[1]).unwrap()
            );
        }
    }
}
