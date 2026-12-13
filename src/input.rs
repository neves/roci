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
