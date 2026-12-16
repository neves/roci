use crate::parameters::Failure;
use serde_json::Value;

pub fn json(name: &str, raw: &str) -> Result<Value, Failure> {
    let file;
    let text = if raw
        .get(..7)
        .is_some_and(|s| s.eq_ignore_ascii_case("file://"))
    {
        let path = crate::config::expand(&raw[7..]).map_err(|e| Failure::Missing(e.to_string()))?;
        file = std::fs::read_to_string(&path).map_err(|_| {
            Failure::Missing(format!(
                "The specified file '{raw}' did not exist  (Resolved to path: '{}')",
                path.display()
            ))
        })?;
        &file
    } else {
        raw
    };
    serde_json::from_str(text).map_err(|_|Failure::Missing(format!("Parameter '{name}' must be in JSON format.\nFor help with formatting JSON input see our documentation here: https://docs.cloud.oracle.com/iaas/Content/API/SDKDocs/cliusing.htm#ManagingCLIInputandOutput")))
}

/// Prompt for a yes/no confirmation on stdin; EOF declines.
pub fn confirm(message: &str) -> bool {
    use std::io::Write;
    loop {
        print!("{message} [y/N]: ");
        let _ = std::io::stdout().flush();
        let mut input = String::new();
        if std::io::stdin().read_line(&mut input).unwrap_or_default() == 0 {
            return false;
        }
        match input.trim().to_ascii_lowercase().as_str() {
            "y" | "yes" => return true,
            "n" | "no" | "" => return false,
            _ => println!("Error: invalid input"),
        }
    }
}

pub fn merge(
    input: &Value,
    params: &[crate::parameters::Param],
    values: &mut crate::parameters::Values,
) {
    let Some(object) = input.as_object() else {
        return;
    };
    for (key, value) in object {
        if value.is_null() {
            continue;
        }
        let name = key.replace(['-', '_'], "").to_ascii_lowercase();
        let Some(param) = params
            .iter()
            .find(|p| p.flags.iter().any(|flag| flag.replace('-', "") == name))
        else {
            continue;
        };
        let as_text = |v: &Value| match v {
            Value::String(s) => s.clone(),
            _ => v.to_string(),
        };
        let items = if param.multiple && value.is_array() {
            value.as_array().unwrap().iter().map(as_text).collect()
        } else {
            vec![as_text(value)]
        };
        values.entry(param.name.clone()).or_insert(items);
    }
}

pub fn prompt_secret(
    terminal: bool,
    input: &mut dyn std::io::BufRead,
    prompt: fn(&'static str) -> std::io::Result<String>,
    message: &'static str,
) -> std::io::Result<String> {
    if terminal {
        return prompt(message);
    }
    eprint!("{message}");
    let mut pin = String::new();
    input.read_line(&mut pin).and_then(|n| {
        if n == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        pin.truncate(pin.trim_end_matches(['\n', '\r']).len());
        Ok(pin)
    })
}

pub fn secret(message: &'static str) -> std::io::Result<String> {
    prompt_secret(
        std::io::IsTerminal::is_terminal(&std::io::stdin()),
        &mut std::io::stdin().lock(),
        rpassword::prompt_password,
        message,
    )
}

pub fn confirmed_secret(message: &'static str) -> std::io::Result<String> {
    let mut prompt = secret;
    confirmed_secret_with(message, &mut prompt)
}

fn confirmed_secret_with(
    message: &'static str,
    prompt: &mut dyn FnMut(&'static str) -> std::io::Result<String>,
) -> std::io::Result<String> {
    loop {
        let first = confirmed_secret_value(message, prompt)?;
        let second = confirmed_secret_value("Repeat for confirmation: ", prompt)?;
        if let Some(secret) = confirmed(first, second) {
            return Ok(secret);
        }
        println!("Error: The two entered values do not match.");
    }
}

fn confirmed_secret_value(
    message: &'static str,
    prompt: &mut dyn FnMut(&'static str) -> std::io::Result<String>,
) -> std::io::Result<String> {
    print!("{message}");
    let _ = std::io::Write::flush(&mut std::io::stdout().lock());
    let result = prompt("");
    println!();
    result
}

fn confirmed(first: String, second: String) -> Option<String> {
    (first == second).then_some(first)
}

/// Prompt callback returning `None` on EOF.
pub type Prompt<'a> = dyn FnMut(&str) -> Option<String> + 'a;

/// Yes/no confirmation through an injectable prompt; EOF aborts.
pub fn confirm_prompt(
    question: &str,
    default: bool,
    prompt: &mut Prompt<'_>,
) -> Result<bool, String> {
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

/// Region selection menu over the pinned catalog; EOF aborts.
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
        if confirm_prompt(&warning, false, prompt)? {
            return Ok(region);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirmed_secret_requires_matching_entries() {
        assert_eq!(
            confirmed("secret".into(), "secret".into()),
            Some("secret".into())
        );
        assert_eq!(confirmed("secret".into(), "different".into()), None);
    }

    #[test]
    fn confirmed_secret_hides_both_values() {
        let mut prompts = Vec::new();
        let mut values = ["secret", "secret"].into_iter();
        let mut prompt = |message| {
            prompts.push(message);
            Ok(values.next().unwrap().into())
        };
        let result = confirmed_secret_with("Enter secret: ", &mut prompt).unwrap();
        assert_eq!(result, "secret");
        assert_eq!(prompts, ["", ""]);
    }

    #[test]
    fn confirmed_secret_propagates_terminal_prompt_errors() {
        let mut first_prompt = |_| Err(std::io::ErrorKind::UnexpectedEof.into());
        let first = confirmed_secret_with("Enter secret: ", &mut first_prompt);
        assert_eq!(first.unwrap_err().kind(), std::io::ErrorKind::UnexpectedEof);

        let mut calls = 0;
        let mut second_prompt = |_| {
            calls += 1;
            if calls == 1 {
                Ok("secret".into())
            } else {
                Err(std::io::ErrorKind::UnexpectedEof.into())
            }
        };
        let second = confirmed_secret_with("Enter secret: ", &mut second_prompt);
        assert_eq!(
            second.unwrap_err().kind(),
            std::io::ErrorKind::UnexpectedEof
        );
    }
}
