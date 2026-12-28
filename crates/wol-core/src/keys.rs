use anyhow::{Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use boringtun::x25519::{PublicKey, StaticSecret};
use rand::rngs::OsRng;
use ssh_key::{Algorithm, LineEnding, PrivateKey};

#[derive(Debug, Clone)]
pub struct WgKeypair {
    pub private_b64: String,
    pub public_b64: String,
}

#[derive(Debug, Clone)]
pub struct SshKeypair {
    pub private_openssh: String,
    pub public_openssh: String,
}

impl WgKeypair {
    pub fn generate() -> Self {
        let secret = StaticSecret::random_from_rng(OsRng);
        let public = PublicKey::from(&secret);
        Self {
            private_b64: STANDARD.encode(secret.to_bytes()),
            public_b64: STANDARD.encode(public.as_bytes()),
        }
    }

    pub fn decode_secret(private_b64: &str) -> Result<StaticSecret> {
        let bytes = STANDARD
            .decode(private_b64.trim())
            .context("clave privada WireGuard en base64 no válida")?;
        let arr: [u8; 32] = bytes
            .try_into()
            .map_err(|_| anyhow::anyhow!("la clave WireGuard debe tener 32 bytes"))?;
        Ok(StaticSecret::from(arr))
    }

    pub fn decode_public(public_b64: &str) -> Result<PublicKey> {
        let bytes = STANDARD
            .decode(public_b64.trim())
            .context("clave pública WireGuard en base64 no válida")?;
        let arr: [u8; 32] = bytes
            .try_into()
            .map_err(|_| anyhow::anyhow!("la clave pública WireGuard debe tener 32 bytes"))?;
        Ok(PublicKey::from(arr))
    }
}

impl SshKeypair {
    pub fn generate(comment: &str) -> Result<Self> {
        let key = PrivateKey::random(&mut OsRng, Algorithm::Ed25519)
            .context("error generando clave SSH Ed25519")?;
        let mut pub_key = key.public_key().clone();
        pub_key.set_comment(comment.to_string());
        let private_openssh = key
            .to_openssh(LineEnding::LF)
            .context("error serializando clave privada SSH")?
            .to_string();
        let public_openssh = pub_key
            .to_openssh()
            .context("error serializando clave pública SSH")?;
        Ok(Self {
            private_openssh,
            public_openssh,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wg_keypair_has_valid_base64_length() {
        let kp = WgKeypair::generate();
        assert_eq!(kp.private_b64.len(), 44);
        assert_eq!(kp.public_b64.len(), 44);
        assert!(WgKeypair::decode_secret(&kp.private_b64).is_ok());
        assert!(WgKeypair::decode_public(&kp.public_b64).is_ok());
    }

    #[test]
    fn ssh_keypair_generates_ed25519() {
        let kp = SshKeypair::generate("test-device").unwrap();
        assert!(kp.public_openssh.starts_with("ssh-ed25519 "));
        assert!(kp.private_openssh.contains("OPENSSH PRIVATE KEY"));
    }
}
