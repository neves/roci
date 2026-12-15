//! Ephemeral RSA session keys for setup, browser login and principal
//! exchanges. Only the public half ever leaves the process.

pub fn session_key(bits: usize) -> Result<rsa::RsaPrivateKey, String> {
    use rand::{
        rngs::{OsRng, StdRng},
        SeedableRng,
    };

    // Seed fallibly before RSA uses the infallible RngCore methods.
    let mut rng = StdRng::from_rng(OsRng).map_err(|_| "session key generation failed")?;
    rsa::RsaPrivateKey::new(&mut rng, bits).map_err(|_| "session key generation failed".into())
}

#[cfg(test)]
mod tests {
    use super::session_key;
    use rsa::traits::PublicKeyParts;

    #[test]
    fn generates_fresh_keys_of_the_requested_size() {
        let first = session_key(2048).unwrap();
        assert_eq!(first.n().to_bytes_be().len(), 256);
        let second = session_key(2048).unwrap();
        assert_ne!(first.n(), second.n());
    }

    #[test]
    fn invalid_tiny_size_uses_the_exact_error() {
        assert_eq!(session_key(4).unwrap_err(), "session key generation failed");
    }
}
