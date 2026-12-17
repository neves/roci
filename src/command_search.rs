//! `roci search-commands <query...>`: a local extension command,
//! registered separately from the pinned OCI routes (like
//! `roci doctor`). It searches the embedded pinned command paths
//! and help descriptions offline: no credentials, no network, no
//! files read or written, and no persistent index — the catalog is
//! built from embedded data only when this command runs, so
//! unrelated invocations pay nothing. The name avoids shadowing
//! the pinned upstream `search` service.
//!
//! Ranking is deterministic, with no fuzzy matching: exact path,
//! then path prefix, then every query term matching a path word
//! (or word prefix), then every term inside the path, then every
//! term inside the description, then terms split across path and
//! description. Ties break by canonical path. At most
//! 20 matches are shown.
//!
//! Exit status: 0 when matches are listed, 1 when nothing
//! matches, 2 for usage errors (including an empty query).

use std::{io::Write, process::ExitCode};

const MAX_RESULTS: usize = 20;

const USAGE: &str = "\
Usage: roci search-commands <query...>

Search the pinned Oracle OCI CLI command paths and help
descriptions offline, for example `roci search-commands region
list` or `roci search-commands availability domain`. Matching
is case-insensitive and every query term must match; ranking is
exact path, path prefix, path terms, then description terms,
with canonical-path order breaking ties. At most 20 matches are
shown. No credentials or network access are needed and no files
are read or written. This is a roci extension; the pinned
upstream `search` service is unchanged.

Exit status: 0 = matches listed, 1 = no matches, 2 = usage error.
";

/// Lowercase, treat `-` and `_` as word separators, collapse
/// whitespace. Applied to queries, paths and descriptions alike.
fn normalize(text: &str) -> String {
    let lowered = text.to_lowercase();
    let mut words = Vec::new();
    for word in lowered.split(|c: char| c.is_whitespace() || c == '-' || c == '_') {
        if !word.is_empty() {
            words.push(word);
        }
    }
    words.join(" ")
}

/// Rank category for one catalog entry, lower is better, or
/// `None` when some query term matches nowhere.
fn rank(path: &str, description: &str, query: &str, terms: &[&str]) -> Option<u8> {
    let normalized_path = normalize(path);
    if normalized_path == query {
        return Some(0);
    }
    if normalized_path.starts_with(query) {
        return Some(1);
    }
    let words: Vec<&str> = normalized_path.split(' ').collect();
    let mut word_match = true;
    for term in terms {
        let mut found = false;
        for word in &words {
            if word.starts_with(term) {
                found = true;
            }
        }
        if !found {
            word_match = false;
        }
    }
    if word_match {
        return Some(2);
    }
    let mut path_match = true;
    for term in terms {
        if !normalized_path.contains(term) {
            path_match = false;
        }
    }
    if path_match {
        return Some(3);
    }
    let normalized_description = normalize(description);
    let mut description_match = true;
    let mut mixed_match = true;
    for term in terms {
        if !normalized_description.contains(term) {
            description_match = false;
            if !normalized_path.contains(term) {
                mixed_match = false;
            }
        }
    }
    if description_match {
        return Some(4);
    }
    if mixed_match {
        return Some(5);
    }
    None
}

/// All matches for `query` in the catalog, best first, ties by
/// canonical path. The catalog is `(path, description)` pairs.
fn search<'a>(catalog: &'a [(&'a str, String)], query: &str) -> Vec<(&'a str, &'a str)> {
    let query = normalize(query);
    let mut terms = Vec::new();
    for term in query.split(' ') {
        if !term.is_empty() {
            terms.push(term);
        }
    }
    if terms.is_empty() {
        return Vec::new();
    }
    let mut matches: Vec<(u8, &'a str, &'a str)> = Vec::new();
    for (path, description) in catalog {
        if let Some(rank) = rank(path, description, &query, &terms) {
            matches.push((rank, path, description.as_str()));
        }
    }
    matches.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));
    let mut results = Vec::new();
    for (_, path, description) in matches {
        results.push((path, description));
    }
    results
}

/// One display line: path plus a cleaned, bounded description.
fn display(path: &str, description: &str) -> String {
    // Drop markdown link targets, keep their text; the trailing
    // command-reference link is noise in a result list.
    let mut cleaned = String::new();
    let mut rest = description;
    while let Some((before, after_open)) = rest.split_once('[') {
        cleaned.push_str(before);
        if let Some((text, after_close)) = after_open.split_once("](") {
            if let Some((_, tail)) = after_close.split_once(')') {
                if text != "Command Reference" {
                    cleaned.push_str(text);
                }
                rest = tail;
            } else {
                cleaned.push('[');
                cleaned.push_str(after_open);
                rest = "";
            }
        } else {
            cleaned.push('[');
            cleaned.push_str(after_open);
            rest = "";
        }
    }
    cleaned.push_str(rest);
    let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut line = String::from("  ");
    line.push_str(path);
    if !cleaned.is_empty() {
        line.push_str(" — ");
        if cleaned.chars().count() > 100 {
            let truncated: String = cleaned.chars().take(97).collect();
            line.push_str(truncated.trim_end());
            line.push_str("...");
        } else {
            line.push_str(&cleaned);
        }
    }
    line
}

fn render(query: &str, matches: &[(&str, &str)]) -> String {
    let mut out = matches.len().to_string();
    out.push_str(if matches.len() == 1 {
        " command matches '"
    } else {
        " commands match '"
    });
    out.push_str(query);
    out.push_str("':\n");
    for (path, description) in matches.iter().take(MAX_RESULTS) {
        out.push_str(&display(path, description));
        out.push('\n');
    }
    if matches.len() > MAX_RESULTS {
        out.push_str("Showing first ");
        out.push_str(&MAX_RESULTS.to_string());
        out.push_str(" of ");
        out.push_str(&matches.len().to_string());
        out.push_str("; add terms to narrow the search.\n");
    }
    out
}

/// Entry point from the executable. `args` are the words after
/// `search-commands`; global options were already extracted.
pub fn run(args: &[String], help: bool) -> ExitCode {
    run_to(args, help, &mut std::io::stdout().lock())
}

fn run_to(args: &[String], help: bool, out: &mut dyn Write) -> ExitCode {
    if help {
        print!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    if args.is_empty() || args.iter().any(|arg| arg.starts_with('-')) {
        eprint!("{USAGE}");
        return ExitCode::from(2);
    }
    let query = args.join(" ");
    if normalize(&query).is_empty() {
        eprint!("{USAGE}");
        return ExitCode::from(2);
    }
    let catalog = roci_cli_engine::help::descriptions();
    let matches = search(&catalog, &query);
    if matches.is_empty() {
        eprintln!("roci search-commands: no commands match '{query}'.");
        return ExitCode::FAILURE;
    }
    match out
        .write_all(render(&query, &matches).as_bytes())
        .and_then(|()| out.flush())
    {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("roci search-commands: could not write results: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> Vec<(&'static str, String)> {
        let mut catalog = Vec::new();
        let region = "Lists regions. [Command Reference](x)";
        catalog.push(("iam region list", region.into()));
        catalog.push(("iam region get", "Gets a region.".into()));
        catalog.push(("compute instance list", "Lists instances.".into()));
        catalog.push(("os bucket list", "Lists containers in a namespace.".into()));
        catalog.push(("network vcn create", "Creates a virtual network.".into()));
        catalog
    }

    fn paths<'a>(matches: Vec<(&'a str, &'a str)>) -> Vec<&'a str> {
        matches.into_iter().map(|(path, _)| path).collect()
    }

    #[test]
    fn ranking_is_exact_prefix_path_then_description() {
        let catalog = catalog();
        // Exact path beats prefix and term matches.
        assert_eq!(
            paths(search(&catalog, "iam region list")).first().copied(),
            Some("iam region list")
        );
        // Mixed case and hyphen/space equivalence.
        assert_eq!(
            paths(search(&catalog, "IAM Region-List")).first().copied(),
            Some("iam region list")
        );
        // Prefix: both iam region leaves, canonical order.
        assert_eq!(
            paths(search(&catalog, "iam region")),
            ["iam region get", "iam region list"]
        );
        // Path terms in any order beat description matches.
        assert_eq!(paths(search(&catalog, "list region")), ["iam region list"]);
        // Description-only match.
        assert_eq!(
            paths(search(&catalog, "virtual network")),
            ["network vcn create"]
        );
        // Terms split across path and description.
        assert_eq!(
            paths(search(&catalog, "bucket namespace")),
            ["os bucket list"]
        );
        // Substring path terms (not word prefixes).
        assert_eq!(paths(search(&catalog, "egion ist")), ["iam region list"]);
        // Ambiguous term: every list leaf, canonical order, stable.
        let ambiguous = paths(search(&catalog, "list"));
        assert_eq!(
            ambiguous,
            ["compute instance list", "iam region list", "os bucket list"]
        );
        assert_eq!(ambiguous, paths(search(&catalog, "list")));
        // Underscores separate words like hyphens and spaces.
        assert_eq!(
            paths(search(&catalog, "iam_region_list")).first().copied(),
            Some("iam region list")
        );
        // No match and empty query.
        assert!(search(&catalog, "frobnicate").is_empty());
        assert!(search(&catalog, "  ").is_empty());
        assert!(search(&catalog, "").is_empty());
    }

    #[test]
    fn rendering_bounds_results_and_cleans_descriptions() {
        let mut catalog: Vec<(&str, String)> = Vec::new();
        for i in 0..30 {
            let path = Box::leak(format!("svc thing-{i} list").into_boxed_str());
            catalog.push((path, "Lists things.".to_owned()));
        }
        let matches = search(&catalog, "list");
        assert_eq!(matches.len(), 30);
        let rendered = render("list", &matches);
        assert!(rendered.starts_with("30 commands match 'list':\n"));
        assert_eq!(rendered.matches("svc thing-").count(), MAX_RESULTS);
        assert!(rendered.contains("Showing first 20 of 30"));
        assert_eq!(render("list", &matches), rendered);
        let single = render("iam region list", &[("iam region list", "Lists regions.")]);
        assert!(single.starts_with("1 command matches 'iam region list':\n"));
        assert_eq!(
            display("iam region list", "Lists regions. [Command Reference](x)"),
            "  iam region list — Lists regions."
        );
        assert_eq!(display("iam region list", ""), "  iam region list");
        // Malformed markdown is shown as-is, never dropped.
        assert_eq!(
            display("a b c", "See [the guide for details."),
            "  a b c — See [the guide for details."
        );
        assert_eq!(
            display("a b c", "See [the guide](https://example.invalid"),
            "  a b c — See [the guide](https://example.invalid"
        );
        assert_eq!(
            display("a b c", "See [the guide](https://example.invalid)."),
            "  a b c — See the guide."
        );
        let long = "word ".repeat(40);
        assert!(display("a b c", &long).ends_with("..."));
    }

    #[test]
    fn entry_point_statuses_and_write_failure() {
        struct FailingWriter;
        impl Write for FailingWriter {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Err(std::io::Error::other("flush failed"))
            }
        }
        // The executable entry point itself, not only run_to.
        assert_eq!(run(&[], true), ExitCode::SUCCESS);
        let args = |words: &[&str]| words.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        assert_eq!(
            run_to(&args(&[]), false, &mut Vec::new()),
            ExitCode::from(2)
        );
        assert_eq!(
            run_to(&args(&["--bogus"]), false, &mut Vec::new()),
            ExitCode::from(2)
        );
        assert_eq!(
            run_to(&args(&[" "]), false, &mut Vec::new()),
            ExitCode::from(2)
        );
        assert_eq!(
            run_to(&args(&["frobnicate-zzz"]), false, &mut Vec::new()),
            ExitCode::FAILURE
        );
        assert_eq!(
            run_to(&args(&["iam", "region", "list"]), false, &mut FailingWriter),
            ExitCode::FAILURE
        );
        let mut out = Vec::new();
        assert_eq!(
            run_to(&args(&["iam", "region", "list"]), false, &mut out),
            ExitCode::SUCCESS
        );
        assert!(String::from_utf8(out).unwrap().contains("iam region list"));
    }
}
