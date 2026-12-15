use std::{
    io::{self, Read},
    path::Path,
};
use tempfile::NamedTempFile;

pub fn save(reader: &mut dyn Read, destination: &Path, expected: Option<u64>) -> io::Result<()> {
    let dir = destination.parent().unwrap_or(Path::new("."));
    let mut temp = NamedTempFile::new_in(dir)?;
    let received = io::copy(reader, &mut temp)?;
    if expected.is_some_and(|size| size != received) {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "incomplete download",
        ));
    }
    temp.persist(destination).map(|_| ()).map_err(|e| e.error)
}

#[derive(Clone)]
pub struct CustomerKey {
    encoded: zeroize::Zeroizing<String>,
    checksum: String,
}

impl CustomerKey {
    fn read(path: &str) -> crate::Result<zeroize::Zeroizing<String>> {
        let encoded = if path == "-" {
            std::io::read_to_string(std::io::stdin())
        } else {
            std::fs::read_to_string(path)
        };
        encoded.map(zeroize::Zeroizing::new).map_err(Into::into)
    }

    fn from_decoded(encoded: zeroize::Zeroizing<String>, bytes: &[u8]) -> Self {
        use base64::{engine::general_purpose::STANDARD, Engine};
        use ring::digest::{digest, SHA256};
        let checksum = STANDARD.encode(digest(&SHA256, bytes));
        Self { encoded, checksum }
    }

    pub fn load(path: &str) -> crate::Result<Self> {
        use base64::{engine::general_purpose::STANDARD, Engine};
        use zeroize::Zeroizing;
        let encoded = Self::read(path)?;
        let bytes = Zeroizing::new(
            STANDARD
                .decode(encoded.trim())
                .map_err(|_| "invalid base64 customer encryption key")?,
        );
        Ok(Self::from_decoded(encoded, &bytes))
    }

    pub fn load_compatible(path: &str) -> crate::Result<Self> {
        Self::read(path).and_then(Self::decode_reencrypt)
    }

    fn decode_reencrypt(encoded: zeroize::Zeroizing<String>) -> crate::Result<Self> {
        use crate::output::StdoutError;
        use base64::{
            alphabet, engine::general_purpose::GeneralPurpose, engine::GeneralPurposeConfig, Engine,
        };
        use zeroize::Zeroizing;
        if !encoded.is_ascii() {
            return Err(StdoutError(
                "ValueError: string argument should contain only ASCII characters".into(),
            )
            .into());
        }
        // The Python CLI ignores non-base64 characters and stops at complete padding.
        let mut digits = Zeroizing::new(Vec::new());
        let mut padding = 0;
        for byte in encoded.bytes() {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/') {
                digits.push(byte);
                padding = 0;
            } else if byte == b'=' && digits.len() % 4 >= 2 {
                padding += 1;
                if digits.len() % 4 + padding == 4 {
                    break;
                }
            }
        }
        let remainder = digits.len() % 4;
        if remainder == 1 {
            return Err(StdoutError(format!(
                "Error: Invalid base64-encoded string: number of data characters ({}) cannot be 1 more than a multiple of 4",
                digits.len()
            )).into());
        }
        if remainder != 0 && remainder + padding < 4 {
            return Err(StdoutError("Error: Incorrect padding".into()).into());
        }
        let decoder = GeneralPurpose::new(
            &alphabet::STANDARD,
            GeneralPurposeConfig::new()
                .with_decode_padding_mode(base64::engine::DecodePaddingMode::RequireNone)
                .with_decode_allow_trailing_bits(true),
        );
        let bytes = Zeroizing::new(
            decoder
                .decode(digits.as_slice())
                .expect("validated base64 digits"),
        );
        Ok(Self::from_decoded(encoded, &bytes))
    }

    pub fn details(&self) -> serde_json::Value {
        serde_json::json!({
            "algorithm": "AES256",
            "key": self.encoded.trim(),
            "keySha256": self.checksum,
        })
    }

    pub fn apply_source(&self, request: ureq::Request) -> ureq::Request {
        request
            .set("opc-source-sse-customer-algorithm", "AES256")
            .set("opc-source-sse-customer-key", self.encoded.trim())
            .set("opc-source-sse-customer-key-sha256", &self.checksum)
    }

    pub fn apply(&self, request: ureq::Request) -> ureq::Request {
        request
            .set("opc-sse-customer-algorithm", "AES256")
            .set("opc-sse-customer-key", self.encoded.trim())
            .set("opc-sse-customer-key-sha256", &self.checksum)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    struct Interrupted;
    impl Read for Interrupted {
        fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("connection reset"))
        }
    }
    #[test]
    fn incomplete_transfers_leave_the_original_file_intact() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("object");
        std::fs::write(&path, b"original").unwrap();
        assert!(save(&mut Interrupted, &path, None).is_err());
        assert!(save(&mut &b"part"[..], &path, Some(100)).is_err());
        assert!(save(&mut &b"data"[..], &dir.path().join("missing/file"), None).is_err());
        let folder = dir.path().join("folder");
        std::fs::create_dir(&folder).unwrap();
        assert!(save(&mut &b"data"[..], &folder, None).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
        save(&mut &b"new"[..], &path, Some(3)).unwrap();
        assert_eq!(std::fs::read(path).unwrap(), b"new");
    }
}
