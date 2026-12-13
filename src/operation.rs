use serde::Deserialize;
use std::collections::HashMap;

#[derive(Deserialize)]
pub struct Operation {
    pub service: &'static str,
    pub domain: &'static str,
    pub name: &'static str,
    pub path: &'static str,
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
