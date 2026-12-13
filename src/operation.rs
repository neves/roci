use serde::Deserialize;
use std::collections::HashMap;

#[derive(Deserialize)]
pub struct Operation {
    pub service: &'static str,
    pub domain: &'static str,
    pub name: &'static str,
    pub path: &'static str,
    pub query: Vec<(&'static str, &'static str)>,
    pub response: Response,
}

#[derive(Deserialize)]
pub enum Response {
    #[serde(rename = "list[Region]")]
    Regions,
    #[serde(rename = "str")]
    String,
}

impl Response {
    pub fn decode(&self, text: String) -> crate::Result<serde_json::Value> {
        match self {
            Self::Regions => crate::regions::decode(text),
            Self::String => crate::namespace::decode(text),
        }
    }
}

pub fn registry() -> HashMap<&'static str, Operation> {
    serde_json::from_str(include_str!("../data/operations.json"))
        .expect("validated operation metadata")
}
impl Operation {
    pub fn target(&self, args: &crate::parameters::Values) -> String {
        let mut path = self.path.to_owned();
        let mut separator = '?';
        for (key, source) in &self.query {
            if let Some(values) = args.get(*source) {
                path.push(separator);
                separator = '&';
                path.push_str(key);
                path.push('=');
                // Python's quote_plus keeps '~' and escapes '*', unlike form_urlencoded.
                let encoded: String =
                    url::form_urlencoded::byte_serialize(values.join(",").as_bytes()).collect();
                path.push_str(&encoded.replace('*', "%2A").replace("%7E", "~"));
            }
        }
        path
    }
}
