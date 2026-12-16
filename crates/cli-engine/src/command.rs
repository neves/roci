use std::iter::Peekable;
use std::vec::IntoIter;

use crate::rc::RcFile;

/// A command line resolved against rc aliases: the canonical command path
/// used for dispatch alongside the spelling the caller actually entered,
/// which help, errors, and rc defaults are keyed by.
pub struct Resolved {
    /// Canonical command words, after alias substitution.
    pub parts: Vec<String>,
    /// Canonical path (`parts` joined), empty for the root invocation.
    pub path: String,
    /// The entered spelling, before alias substitution.
    pub display: String,
    /// The canonical leaf command, when the path names one.
    pub leaf: Option<&'static str>,
}

/// Resolve leading command words through rc aliases, stopping at the first
/// leaf command or option. The remaining arguments are returned untouched so
/// leaf parsing, help, and template handling keep their relative order.
pub fn resolve(rc: &RcFile, rest: Vec<String>) -> (Resolved, Peekable<IntoIter<String>>) {
    let mut args = rest.into_iter().peekable();
    let mut parts = Vec::new();
    let mut spelling = Vec::new();
    while let Some(arg) = args.next_if(|s| !s.starts_with('-')) {
        parts.push(rc.command(&parts.join(" "), &arg));
        spelling.push(arg);
        if crate::index::lookup(&parts.join(" ")).is_some() {
            break;
        }
    }
    let path = parts.join(" ");
    let leaf = crate::index::lookup(&path);
    (
        Resolved {
            parts,
            path,
            display: spelling.join(" "),
            leaf,
        },
        args,
    )
}

/// Help text for the resolved command, with the entered spelling in the
/// usage line, and whether it is a diagnostic (stderr, exit 2) rather than
/// requested help (stdout, exit 0).
pub struct Help {
    pub text: String,
    pub error: bool,
}

impl Resolved {
    /// The rc template default for this command, keyed by entered spelling:
    /// a full-command template when enabled, else a named parameter template.
    pub fn template_default(&self, rc: &RcFile) -> Option<String> {
        let default = |name: &str| rc.value(&self.display, &[name.to_owned()]);
        if default("generate-full-command-json-input").is_some_and(crate::global_options::truthy) {
            Some(String::new())
        } else {
            default("generate-param-json-input").map(str::to_owned)
        }
    }

    pub fn help(&self) -> Option<Help> {
        let text = crate::help::lookup(&self.path)?;
        Some(Help {
            text: text.replacen(
                &format!("Usage: oci {}", self.path),
                &format!("Usage: oci {}", self.display),
                1,
            ),
            error: !self.path.is_empty() && self.leaf.is_none(),
        })
    }

    /// The word to blame in an unknown-command diagnostic: the first entered
    /// word, or the next argument when no command words were entered.
    pub fn unknown<'a>(&'a self, next: Option<&'a String>) -> &'a str {
        self.parts
            .first()
            .map(String::as_str)
            .or_else(|| next.map(String::as_str))
            .expect("empty invocation shows help")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rc_with_aliases() -> (tempfile::TempDir, RcFile) {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("aliases");
        std::fs::write(
            &path,
            "[OCI_CLI_COMMAND_ALIASES]\nls=list\nrg=iam.region\nget=list\n",
        )
        .unwrap();
        let rc = RcFile::load(Some(path.display().to_string()));
        (home, rc)
    }

    #[test]
    fn group_and_leaf_aliases_keep_the_entered_spelling() {
        let (_home, rc) = rc_with_aliases();
        let (resolved, mut rest) = resolve(
            &rc,
            vec!["iam".into(), "rg".into(), "ls".into(), "--limit".into()],
        );
        assert_eq!(resolved.path, "iam region list");
        assert_eq!(resolved.display, "iam rg ls");
        assert_eq!(resolved.leaf, Some("iam region list"));
        assert_eq!(rest.next().as_deref(), Some("--limit"));
        let help = resolved.help().unwrap();
        assert!(!help.error);
        assert!(help.text.contains("Usage: oci iam rg ls"));
    }

    #[test]
    fn real_commands_win_over_aliases_and_groups_are_diagnostics() {
        let (_home, rc) = rc_with_aliases();
        let (resolved, _) = resolve(&rc, vec!["os".into(), "ns".into(), "get".into()]);
        assert_eq!(resolved.path, "os ns get");
        assert_eq!(resolved.leaf, Some("os ns get"));

        let (group, _) = resolve(&rc, vec!["iam".into(), "region".into()]);
        assert_eq!(group.leaf, None);
        assert!(group.help().unwrap().error);

        let (root, _) = resolve(&rc, Vec::new());
        assert_eq!(root.path, "");
        assert!(!root.help().unwrap().error);

        let (unknown, mut rest) = resolve(&rc, vec!["bogus".into()]);
        assert_eq!(unknown.unknown(rest.peek()), "bogus");
    }
}
