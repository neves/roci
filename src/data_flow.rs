use crate::parameters::Values;
use serde_json::json;
use std::collections::BTreeMap;

pub fn prepare(values: &mut Values) -> Result<(), String> {
    for (option, open, close) in [
        ("arguments", '[', ']'),
        ("parameters", '[', ']'),
        ("configuration", '{', '}'),
    ] {
        let Some(values) = values.get_mut(option) else {
            continue;
        };
        let input = &values[0];
        if input.is_empty() || (input.starts_with(open) && input.ends_with(close)) {
            continue;
        }
        let assignments = option != "arguments";
        let tokens: Vec<_> = split(input, assignments)
            .into_iter()
            .filter(|token| !token.trim().is_empty())
            .map(|token| {
                let token = if option == "parameters" {
                    token.trim()
                } else {
                    token
                };
                token.trim_matches('\'').trim_matches('"')
            })
            .collect();
        values[0] = if assignments {
            convert_assignments(option, &tokens)?.to_string()
        } else {
            json!(tokens).to_string()
        };
    }
    Ok(())
}

fn split(input: &str, assignments: bool) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut start = 0;
    let mut chars = input.char_indices().peekable();
    // Quoted spans are separate tokens even when adjacent to unquoted text.
    while let Some((index, character)) = chars.next() {
        let end = match character {
            ' ' => index + 1,
            '=' if assignments => index + 1,
            '\'' | '"' => {
                let Some((offset, _)) = input[index + 1..]
                    .char_indices()
                    .take_while(|(_, next)| *next != '\n')
                    .find(|(_, next)| *next == character)
                else {
                    continue;
                };
                index + offset + 2
            }
            _ => continue,
        };
        tokens.push(&input[start..index]);
        tokens.push(&input[index..end]);
        start = end;
        while chars.next_if(|(index, _)| *index < end).is_some() {}
    }
    tokens.push(&input[start..]);
    tokens
}

fn convert_assignments(option: &str, tokens: &[&str]) -> Result<serde_json::Value, String> {
    let (pairs, remainder) = tokens.as_chunks::<3>();
    let parameters = option == "parameters";
    if !remainder.is_empty() || pairs.iter().any(|[_, separator, _]| *separator != "=") {
        let (label, example) = if parameters {
            (
                "Parameters",
                r#"[ { "name": "param_name_1", "value": "value_1"}, { "name": "param_name_2", "value": "value_2"}, ...]"#,
            )
        } else {
            (
                "Configuration",
                r#"{ "param_name_1": "value_1", "param_name_2": "value_2", }, ..."#,
            )
        };
        return Err(format!("Exception: Incorrect '{option}' value, cannot proceed. {label} should be either in a plain text format of 'param_name_1=value_1 param_name_2=value_2 ...' or a json format of '{example}'"));
    }
    Ok(if parameters {
        json!(pairs
            .iter()
            .map(|[name, _, value]| json!({"name": name, "value": value}))
            .collect::<Vec<_>>())
    } else {
        json!(pairs
            .iter()
            .map(|[name, _, value]| (name, value))
            .collect::<BTreeMap<_, _>>())
    })
}
