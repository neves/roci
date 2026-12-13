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
