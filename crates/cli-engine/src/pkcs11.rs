//! PKCS#11 selection settings resolved from environment and rc defaults.
//! Device access stays in the executable; the engine only carries the
//! resolved selection through global options.
use crate::Result;
use std::env;

#[derive(Default)]
pub struct Settings {
    pub module: Option<String>,
    pub key_id: Option<String>,
    pub slot: Option<String>,
    pub label: Option<String>,
    pub serial: Option<String>,
    pub key_override: Option<String>,
}

impl Settings {
    pub fn from_rc(rc: &crate::rc::RcFile) -> Self {
        let get = |name: &str| {
            env::var(format!("OCI_CLI_PKCS11_{}", name.to_ascii_uppercase()))
                .ok()
                .or_else(|| rc.setting(&format!("pkcs11_{name}")).map(str::to_owned))
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
        };
        Self {
            module: get("module_path"),
            key_id: get("key_id"),
            slot: get("slot_label"),
            label: get("token_label"),
            serial: get("token_serial"),
            key_override: get("key_id_override"),
        }
    }

    pub fn select(&self) -> Result<Selector> {
        if let Some(label) = &self.slot {
            if self.key_id.is_some() {
                eprintln!("WARNING: pkcs11_slot_label and pkcs11_key_id cannot both be provided. Using pkcs11_slot_label.");
            }
            return Ok(
                match label.to_ascii_uppercase().replace(['_', '-'], " ").as_str() {
                    "PIV" | "PIV AUTH" | "9A" => Selector::Id(1),
                    "CARD" | "CARD AUTH" | "9E" => Selector::Id(4),
                    _ => Selector::Label(label.clone()),
                },
            );
        }
        let raw = self.key_id.as_deref().unwrap_or("1").to_ascii_lowercase();
        let parsed = match raw.strip_prefix("0x") {
            Some(hex) => u32::from_str_radix(hex, 16),
            None => raw.parse(),
        };
        let id = parsed.map_err(|_| "PKCS#11 key ID must be a non-negative integer")?;
        u8::try_from(id.max(1))
            .map(Selector::Id)
            .map_err(|_| "Unsupported PKCS#11 key ID: object IDs must fit in one byte".into())
    }
}

#[derive(Debug, PartialEq)]
pub enum Selector {
    Id(u8),
    Label(String),
}
