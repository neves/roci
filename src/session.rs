//! Interactive session authentication using the pinned CLI's region catalog.

pub mod login;
pub mod store;

pub use roci_oci_core::session::session_key;

type Prompt<'a> = dyn FnMut(&str) -> Option<String> + 'a;

pub fn confirm(question: &str, default: bool, prompt: &mut Prompt<'_>) -> Result<bool, String> {
    let mut prefix = "";
    let choices = if default { "Y/n" } else { "y/N" };
    loop {
        let input = prompt(&format!("{prefix}{question} [{choices}]: ")).ok_or("Abort: ")?;
        match input.trim().to_ascii_lowercase().as_str() {
            "" => return Ok(default),
            "y" | "yes" => return Ok(true),
            "n" | "no" => return Ok(false),
            _ => prefix = "Error: invalid input\n",
        }
    }
}

/// A refusal cancels the operation. EOF aborts without selecting a region.
pub fn reauthenticate_region(
    explicit: Option<&str>,
    prompt: &mut Prompt<'_>,
) -> Result<Option<String>, String> {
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
) -> Result<String, String> {
    let mut regions: Vec<_> = roci_oci_core::regions::canonical_names().collect();
    regions.sort_unstable();
    let numbered = regions
        .iter()
        .enumerate()
        .map(|(n, r)| format!("{}: {r}", n + 1))
        .collect::<Vec<_>>();
    let rows = numbered
        .chunks(5)
        .map(|chunk| chunk.join(", "))
        .collect::<Vec<_>>()
        .join(",\n");
    let question = format!("Enter a region by index or name(e.g.\n{rows}): ");
    loop {
        let region = prompt(&question).ok_or("Abort: ")?;
        if region.is_empty() {
            continue;
        }
        if let Some(n) = region
            .parse::<usize>()
            .ok()
            .and_then(|n| n.checked_sub(1))
            .and_then(|n| regions.get(n))
        {
            return Ok((*n).to_owned());
        }
        let lower = region.to_ascii_lowercase();
        if regions.contains(&lower.as_str()) || external(&lower) {
            return Ok(region);
        }
        let warning=format!("Unrecognized region: {region}. Please enter a number between 1 to {}, or valid regions can be found here: https://docs.cloud.oracle.com/Content/General/Concepts/regions.htm\nContinue with unrecognized region? (Enter 'n' to re-enter region)",regions.len());
        if confirm(&warning, false, prompt)? {
            return Ok(region);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn select(answers: &[&str]) -> (Result<Option<String>, String>, String) {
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
