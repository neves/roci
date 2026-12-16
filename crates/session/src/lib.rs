//! Session commands: browser login, credential persistence and
//! reauthentication, independently buildable and testable. Depends on
//! the CLI engine and OCI core, never on sibling groups. The
//! executable re-exports this crate as `roci::session` for existing
//! library callers.

pub mod login;
pub mod renew;
pub mod store;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub use roci_oci_core::session::session_key;

pub use roci_cli_engine::input::Prompt;

pub fn confirm(
    question: &str,
    default: bool,
    prompt: &mut Prompt<'_>,
) -> std::result::Result<bool, String> {
    roci_cli_engine::input::confirm_prompt(question, default, prompt)
}

/// A refusal cancels the operation. EOF aborts without selecting a region.
pub fn reauthenticate_region(
    explicit: Option<&str>,
    prompt: &mut Prompt<'_>,
) -> std::result::Result<Option<String>, String> {
    if !confirm(
        "Do you want to re-authenticate your CLI session profile?",
        true,
        prompt,
    )? {
        return Ok(None);
    }
    if let Some(region) = explicit {
        return Ok(Some(region.into()));
    }
    prompt_region(prompt, |_| false).map(Some)
}

pub fn prompt_region(
    prompt: &mut Prompt<'_>,
    external: impl Fn(&str) -> bool,
) -> std::result::Result<String, String> {
    roci_cli_engine::input::prompt_region(prompt, external)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn select(answers: &[&str]) -> (std::result::Result<Option<String>, String>, String) {
        let mut lines = answers.iter();
        let mut text = String::new();
        let result = reauthenticate_region(None, &mut |prompt| {
            text.push_str(prompt);
            lines.next().map(|v| v.to_string())
        });
        (result, text)
    }
    #[test]
    fn expired_prompt_accepts_decline_and_retries_invalid_answers() {
        assert_eq!(select(&[]).0.unwrap_err(), "Abort: ");
        let (decision, text) = select(&["invalid", "NO"]);
        assert_eq!(decision.unwrap(), None);
        assert!(text.contains("Error: invalid input\nDo you want"));
        assert_eq!(select(&["yes"]).0.unwrap_err(), "Abort: ");
        assert_eq!(
            select(&["", "1"]).0.unwrap().as_deref(),
            Some("af-casablanca-1")
        );
        assert_eq!(
            select(&["y", "us-ashburn-1"]).0.unwrap().as_deref(),
            Some("us-ashburn-1")
        );
        assert_eq!(
            select(&["y", "", "86", "", "85"]).0.unwrap().as_deref(),
            Some("us-thames-1")
        );
        assert_eq!(select(&["y", "unknown"]).0.unwrap_err(), "Abort: ");
        assert_eq!(
            select(&["y", "unknown", "y"]).0.unwrap().as_deref(),
            Some("unknown")
        );
        let result = reauthenticate_region(Some("iad"), &mut |_| Some("yes".into())).unwrap();
        assert_eq!(result.as_deref(), Some("iad"));
    }

    #[test]
    fn prompt_region_menu_external_and_declined_unknown() {
        let mut answers = ["", "external-1"].iter();
        let mut text = String::new();
        let region = prompt_region(
            &mut |prompt| {
                text.push_str(prompt);
                answers.next().map(|v| v.to_string())
            },
            |region| region == "external-1",
        )
        .unwrap();
        assert_eq!(region, "external-1");
        // Sorted canonical names, one-based, five per row.
        assert!(text.contains("Enter a region by index or name(e.g.\n1: af-casablanca-1, 2: "));
        assert_eq!(text.matches("Enter a region").count(), 2);

        let mut answers = ["unknown", "n", "2"].iter();
        let region =
            prompt_region(&mut |_| answers.next().map(|v| v.to_string()), |_| false).unwrap();
        assert_eq!(region, "af-johannesburg-1");
    }
}
