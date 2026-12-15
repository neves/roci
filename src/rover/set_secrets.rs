use crate::parameters::Values;

/// One secret prompt for `rover node set-secrets`, in prompt order.
pub struct Prompt {
    pub name: &'static str,
    pub prompt: &'static str,
    pub empty_error: &'static str,
}

const SUPER_USER: Prompt = Prompt {
    name: "super_user_password",
    prompt: "Enter super_user_password (minimum 8 characters): ",
    empty_error: "UsageError: Super user password cannot be whitespace or empty string",
};
const UNLOCK: Prompt = Prompt {
    name: "unlock_passphrase",
    prompt: "Enter unlock_passphrase (minimum 8 characters): ",
    empty_error: "UsageError: Unlock passphrase cannot be whitespace or empty string",
};

fn selected(values: &Values, name: &str) -> bool {
    values.get(name).is_some_and(|value| value[0] == "true")
}

/// Which secrets to prompt for: the selected flags, or both when neither
/// flag is selected. Super user password always precedes unlock passphrase.
pub fn prompts(values: &Values) -> Vec<&'static Prompt> {
    let super_user = selected(values, SUPER_USER.name);
    let unlock = selected(values, UNLOCK.name);
    let neither = !super_user && !unlock;
    let mut prompts = Vec::new();
    if super_user || neither {
        prompts.push(&SUPER_USER);
    }
    if unlock || neither {
        prompts.push(&UNLOCK);
    }
    prompts
}

/// Prompt for each selected secret and bind it into the update values,
/// replacing the flag marker. Empty input and EOF stop before any update
/// is sent, with the reference diagnostic for the caller to print.
pub fn prepare(values: &mut Values) -> Result<(), String> {
    prepare_with(values, crate::input::confirmed_secret)
}

fn prepare_with(
    values: &mut Values,
    mut prompt: impl FnMut(&'static str) -> std::io::Result<String>,
) -> Result<(), String> {
    for entry in prompts(values) {
        let secret = match prompt(entry.prompt) {
            Ok(secret) if !secret.is_empty() => secret,
            Ok(_) => return Err(entry.empty_error.to_owned()),
            Err(_) => return Err("EOFError: ".to_owned()),
        };
        values.insert(entry.name.into(), vec![secret]);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_values(pairs: &[(&str, &str)]) -> Values {
        pairs
            .iter()
            .map(|(name, value)| (name.to_string(), vec![value.to_string()]))
            .collect()
    }

    fn names(values: &Values) -> Vec<&'static str> {
        prompts(values).iter().map(|prompt| prompt.name).collect()
    }

    #[test]
    fn prompt_selection_covers_each_flag_combination() {
        assert_eq!(
            names(&make_values(&[])),
            ["super_user_password", "unlock_passphrase"]
        );
        assert_eq!(
            names(&make_values(&[("super_user_password", "true")])),
            ["super_user_password"]
        );
        assert_eq!(
            names(&make_values(&[("unlock_passphrase", "true")])),
            ["unlock_passphrase"]
        );
        assert_eq!(
            names(&make_values(&[
                ("super_user_password", "true"),
                ("unlock_passphrase", "true"),
            ])),
            ["super_user_password", "unlock_passphrase"]
        );
    }

    #[test]
    fn secrets_replace_flag_markers_in_prompt_order() {
        let mut values = make_values(&[("unlock_passphrase", "true")]);
        let mut asked = Vec::new();
        prepare_with(&mut values, |prompt| {
            asked.push(prompt);
            Ok("parity-secret".into())
        })
        .unwrap();
        assert_eq!(asked, [UNLOCK.prompt]);
        assert_eq!(values["unlock_passphrase"], ["parity-secret"]);
        assert!(!values.contains_key("super_user_password"));
    }

    #[test]
    fn empty_and_eof_stop_before_binding_the_secret() {
        let mut values = make_values(&[]);
        let error = prepare_with(&mut values, |_| Ok(String::new())).unwrap_err();
        assert_eq!(error, SUPER_USER.empty_error);
        assert!(!values.contains_key("super_user_password"));

        let mut values = make_values(&[("unlock_passphrase", "true")]);
        let error = prepare_with(&mut values, |_| {
            Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof))
        })
        .unwrap_err();
        assert_eq!(error, "EOFError: ");
        assert_eq!(values["unlock_passphrase"], ["true"]);
    }
}
