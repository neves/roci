//! OCI request signing through an explicitly selected PKCS#11 module.
use crate::Result;
use base64::{engine::general_purpose::STANDARD, Engine};
use cryptoki::{
    context::{CInitializeArgs, CInitializeFlags, Pkcs11},
    mechanism::Mechanism,
    object::{Attribute as A, AttributeType, ObjectClass, ObjectHandle},
    session::{Session, UserType},
    types::AuthPin,
};
use md5::{Digest, Md5};
use std::{collections::HashMap, env};
use x509_cert::{
    der::{Decode, Encode},
    Certificate,
};

#[derive(Default)]
pub struct Settings {
    module: Option<String>,
    key_id: Option<String>,
    slot: Option<String>,
    label: Option<String>,
    serial: Option<String>,
    key_override: Option<String>,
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

    fn select(&self) -> Result<Selector> {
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
enum Selector {
    Id(u8),
    Label(String),
}
impl Selector {
    fn attr(&self, private: bool) -> A {
        match self {
            Self::Id(id) => A::Id(vec![*id]),
            Self::Label(name) => A::Label(
                if private {
                    format!("{name} key")
                } else {
                    name.clone()
                }
                .into_bytes(),
            ),
        }
    }
}

pub struct Token {
    session: Session,
    key: ObjectHandle,
}

impl crate::signer::SigningKey for Token {
    fn signature(&self, message: &str) -> Result<String> {
        let mut payload = vec![
            0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02,
            0x01, 0x05, 0x00, 0x04, 0x20,
        ];
        payload.extend_from_slice(
            ring::digest::digest(&ring::digest::SHA256, message.as_bytes()).as_ref(),
        );
        self.session
            .sign(&Mechanism::RsaPkcs, self.key, &payload)
            .map(|s| STANDARD.encode(s))
            .map_err(Into::into)
    }
}

fn fingerprint(der: &[u8]) -> Result<String> {
    Certificate::from_der(der)
        .and_then(|cert| cert.tbs_certificate.subject_public_key_info.to_der())
        .map(|spki| {
            Md5::digest(spki)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<Vec<_>>()
                .join(":")
        })
        .map_err(Into::into)
}

fn locate(session: &Session, class: ObjectClass, attribute: A) -> Result<ObjectHandle> {
    let matches = session
        .find_objects(&[A::Class(class), attribute])
        .map_err(Box::<dyn std::error::Error>::from);
    matches.and_then(|found| match found.as_slice() {
        [key] => Ok(*key),
        _ => Err("The selected PKCS#11 key was not found on the token or is ambiguous.".into()),
    })
}

fn login(settings: &Settings, pin: AuthPin) -> Result<Session> {
    let module = settings
        .module
        .as_deref()
        .ok_or("PKCS#11 module not found. Set OCI_CLI_PKCS11_MODULE_PATH.")?;
    let provider = Pkcs11::new(module)
        .and_then(|p| {
            p.initialize(CInitializeArgs::new(CInitializeFlags::OS_LOCKING_OK))
                .map(|_| p)
        })
        .map_err(|err| format!("Failed to load PKCS#11 module: {err}"))?;
    if settings.label.is_some() && settings.serial.is_some() {
        eprintln!("WARNING: pkcs11_token_label and pkcs11_token_serial cannot both be provided. Using pkcs11_token_label.");
    }
    let slots = provider
        .get_slots_with_token()
        .map_err(Box::<dyn std::error::Error>::from);
    slots.and_then(|slots| {
        let found: Vec<_> = slots
            .into_iter()
            .filter(|slot| {
                provider.get_token_info(*slot).is_ok_and(|info| {
                    info.token_initialized()
                        && match &settings.label {
                            Some(label) => info.label().trim() == label,
                            None => settings
                                .serial
                                .as_ref()
                                .is_none_or(|serial| info.serial_number().trim() == serial),
                        }
                })
            })
            .collect();
        let [slot] = found.as_slice() else {
            return Err("Expected one matching PKCS#11 token.".into());
        };
        provider
            .open_ro_session(*slot)
            .and_then(|session| session.login(UserType::User, Some(&pin)).map(|_| session))
            .map_err(|e| format!("PKCS#11 PIN login failed: {e}").into())
    })
}

fn prompt_pin(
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

fn read_pin(
    card: bool,
    configured: Option<String>,
    prompt: fn(&'static str) -> std::io::Result<String>,
) -> Result<AuthPin> {
    if card {
        if let Some(pin) = configured.filter(|pin| !pin.is_empty()) {
            eprintln!("Using PKCS#11 CARD AUTH PIN from OCI_CLI_PKCS11_PIN. Unset it when it is no longer required.");
            return Ok(AuthPin::new(pin.into()));
        }
        eprintln!("PKCS#11 CARD AUTH PIN is not set in OCI_CLI_PKCS11_PIN. You will be prompted for the PIN for each CLI command. To avoid repeated prompts, set this environment variable for your terminal session and clear it when finished.");
    }
    let pin = prompt("Enter your PKCS#11 PIN: ")
        .map_err(|_| "\nPKCS#11 PIN entry was cancelled. Exiting.")?;
    if pin.is_empty() {
        return Err("PKCS#11 PIN cannot be empty.".into());
    }
    Ok(AuthPin::new(pin.into()))
}

fn cert_id(attrs: &[A]) -> Result<String> {
    match attrs {
        [A::Value(bytes)] => fingerprint(bytes),
        _ => Err("missing certificate value".into()),
    }
}

pub fn open(settings: Settings, values: &HashMap<String, String>) -> Result<(String, Token)> {
    let missing = ["user", "tenancy", "region"]
        .into_iter()
        .filter(|k| values.get(*k).is_none_or(|v| v.trim().is_empty()))
        .collect::<Vec<_>>();
    if !missing.is_empty() {
        return Err(format!(
            "ERROR: Config value(s) '{}' must be specified when using --auth pkcs11.",
            missing.join("', '")
        )
        .into());
    }
    let selector = settings.select()?;
    let pin = read_pin(
        selector == Selector::Id(4),
        env::var("OCI_CLI_PKCS11_PIN").ok(),
        |message| {
            prompt_pin(
                std::io::IsTerminal::is_terminal(&std::io::stdin()),
                &mut std::io::stdin().lock(),
                rpassword::prompt_password,
                message,
            )
        },
    )?;
    let session = login(&settings, pin)?;
    let key = locate(&session, ObjectClass::PRIVATE_KEY, selector.attr(true))?;
    let cert = locate(&session, ObjectClass::CERTIFICATE, selector.attr(false))?;
    let attrs = session
        .get_attributes(cert, &[AttributeType::Value])
        .map_err(Box::<dyn std::error::Error>::from);
    attrs.and_then(|attrs| {
        let id = cert_id(&attrs);
        id.map(|digest| {
            let key_id = settings
                .key_override
                .unwrap_or_else(|| format!("{}/{}/{digest}", values["tenancy"], values["user"]));
            (key_id, Token { session, key })
        })
    })
}

#[test]
fn identifiers_are_single_bytes_and_piv_labels_map_to_slots() {
    for (raw, id) in [("00", 1), ("0x04", 4), ("25", 25)] {
        let settings = Settings {
            key_id: Some(raw.into()),
            ..Default::default()
        };
        assert_eq!(settings.select().unwrap(), Selector::Id(id));
    }
    for raw in ["-1", "256"] {
        assert!(Settings {
            key_id: Some(raw.into()),
            ..Default::default()
        }
        .select()
        .is_err());
    }
    for (label, selector) in [
        ("PIV", Selector::Id(1)),
        ("CARD AUTH", Selector::Id(4)),
        ("example", Selector::Label("example".into())),
    ] {
        assert_eq!(
            Settings {
                slot: Some(label.into()),
                ..Default::default()
            }
            .select()
            .unwrap(),
            selector
        );
    }
    let both = Settings {
        key_id: Some("1".into()),
        slot: Some("9E".into()),
        ..Default::default()
    };
    assert_eq!(both.select().unwrap().attr(true), A::Id(vec![4]));
    let selector = Selector::Label("example".into());
    assert_eq!(selector.attr(true), A::Label(b"example key".to_vec()));
    assert_eq!(selector.attr(false), A::Label(b"example".to_vec()));
    assert!(fingerprint(b"bad").is_err());
}

#[test]
fn prompts_for_non_card_keys_and_missing_or_empty_pins() {
    let typed = |_: &'static str| Ok("typed".to_owned());
    for (terminal, expected) in [(true, "typed"), (false, "pipe")] {
        assert_eq!(
            prompt_pin(terminal, &mut &b"pipe\r\n"[..], typed, "prompt").unwrap(),
            expected
        );
    }
    assert!(prompt_pin(false, &mut std::io::empty(), typed, "prompt").is_err());
    assert!(read_pin(false, Some("ignored".into()), |_| Ok("typed".into())).is_ok());
    assert!(read_pin(true, None, |_| Ok(String::new())).is_err());
    let cancelled = |_: &'static str| Err(std::io::ErrorKind::UnexpectedEof.into());
    assert!(read_pin(true, Some(String::new()), cancelled).is_err());
    assert!(read_pin(true, Some("configured".into()), cancelled).is_ok());
    assert!(cert_id(&[]).is_err());
    assert!(cert_id(&[A::Value(vec![])]).is_err());
}
