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
    /// Entered command words, aligned with `parts`.
    spelling: Vec<String>,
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
            spelling,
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

    /// Diagnostic for an unknown command or group option, with whether
    /// it belongs on stdout. The reference blames the first word that
    /// does not name a child of the longest known group prefix, suggests
    /// a close child when one exists, and prints group diagnostics on
    /// stdout with the interactive-mode tip; root diagnostics go to
    /// stderr without the tip. `None` when the invocation names a leaf
    /// or a bare group (which shows its help instead).
    pub fn unknown_diagnostic(&self, next: Option<&String>) -> Option<(String, bool)> {
        if self.leaf.is_some() {
            return None;
        }
        let mut prefix = 0;
        for end in 1..=self.parts.len() {
            let path = self.parts[..end].join(" ");
            if crate::help::lookup(&path).is_none() || crate::index::lookup(&path).is_some() {
                break;
            }
            prefix = end;
        }
        let entered = if prefix < self.parts.len() {
            self.spelling[prefix].clone()
        } else {
            next?.clone()
        };
        let canonical = self.parts[..prefix].join(" ");
        if prefix == 0 {
            // The reference loads only the first service named anywhere
            // in argv, so root suggestions cover the built-in commands,
            // the eagerly loaded iam service, and that one service.
            let loaded = self
                .parts
                .iter()
                .skip(1)
                .find(|word| crate::index::children("").contains(&word.as_str()));
            let candidates = ["iam", "profile", "raw-request", "session", "setup"]
                .into_iter()
                .chain(loaded.map(String::as_str));
            let suggestion = crate::parameters::suggest_word(&entered, candidates)
                .map(|name| format!(" Did you mean '{name}'?"))
                .unwrap_or_default();
            return Some((
                format!(
                    "Usage: oci [OPTIONS] [COMMAND] [ARGS]...\n\nError: No such command '{entered}'.{suggestion}"
                ),
                false,
            ));
        }
        let usage = format!(
            "Usage: oci {} [OPTIONS] COMMAND [ARGS]...",
            self.spelling[..prefix].join(" ")
        );
        let error = if prefix == self.parts.len() {
            let option = entered.split('=').next().unwrap();
            format!("No such option '{option}'.")
        } else {
            let suggestion = crate::parameters::suggest_word(
                &entered,
                crate::index::children(&canonical).into_iter(),
            )
            .map(|name| format!(" Did you mean '{name}'?"))
            .unwrap_or_default();
            format!("No such command '{entered}'.{suggestion}")
        };
        Some((
            format!("{usage}\n\nError: {error}\n\n{}", crate::parameters::TIP),
            true,
        ))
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
        let (message, stdout) = unknown.unknown_diagnostic(rest.peek()).unwrap();
        assert!(!stdout);
        assert!(message.contains("No such command 'bogus'."), "{message}");
    }
    #[test]
    fn unknown_commands_blame_the_first_unknown_word() {
        let (_home, rc) = rc_with_aliases();
        let diagnostic = |words: &[&str]| {
            let (resolved, mut rest) =
                resolve(&rc, words.iter().map(|word| word.to_string()).collect());
            resolved.unknown_diagnostic(rest.peek())
        };
        let (message, stdout) = diagnostic(&["iam", "region", "lst"]).unwrap();
        assert!(stdout);
        assert_eq!(
            message,
            "Usage: oci iam region [OPTIONS] COMMAND [ARGS]...\n\nError: No such command 'lst'. Did you mean 'list'?\n\nFor OCI CLI commands and parameters suggestion, auto completion and other useful features, try the Interactive mode by typing `oci -i`."
        );
        let (message, stdout) = diagnostic(&["iam", "bogus-resource", "list"]).unwrap();
        assert!(stdout);
        assert!(
            message.starts_with("Usage: oci iam [OPTIONS] COMMAND"),
            "{message}"
        );
        assert!(
            message.contains("No such command 'bogus-resource'."),
            "{message}"
        );
        let (message, stdout) = diagnostic(&["ian", "region", "list"]).unwrap();
        assert!(!stdout);
        assert!(
            message.contains("No such command 'ian'. Did you mean 'iam'?"),
            "{message}"
        );
        let (message, stdout) = diagnostic(&["iam", "region", "--bogus-option"]).unwrap();
        assert!(stdout);
        assert!(
            message.contains("No such option '--bogus-option'."),
            "{message}"
        );
        let (message, _) = diagnostic(&["bogus-service", "list"]).unwrap();
        assert!(!message.contains("Did you mean"), "{message}");
        let (message, _) = diagnostic(&["comput", "compute"]).unwrap();
        assert!(message.contains("Did you mean 'compute'?"), "{message}");
        let (unknown, _) = resolve(&rc, vec!["bogus".into()]);
        assert!(unknown.help().is_none());
        assert!(diagnostic(&["iam", "region"]).is_none());
        assert!(diagnostic(&["iam", "region", "list"]).is_none());
        assert!(diagnostic(&[]).is_none());
    }
}
