use anyhow::{Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use rand::rngs::OsRng;
use ssh_key::{Algorithm, LineEnding, PrivateKey};
use x25519_dalek::{PublicKey, StaticSecret};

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
}

impl SshKeypair {
    pub fn generate(comment: &str) -> Result<Self> {
        let key = PrivateKey::random(&mut OsRng, Algorithm::Ed25519)
            .context("failed to generate Ed25519 SSH key")?;
        let mut pub_key = key.public_key().clone();
        pub_key.set_comment(comment.to_string());
        let private_openssh = key
            .to_openssh(LineEnding::LF)
            .context("failed to serialize SSH private key")?
            .to_string();
        let public_openssh = pub_key
            .to_openssh()
            .context("failed to serialize SSH public key")?;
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
    }

    #[test]
    fn ssh_keypair_generates_ed25519() {
        let kp = SshKeypair::generate("test-device").unwrap();
        assert!(kp.public_openssh.starts_with("ssh-ed25519 "));
        assert!(kp.private_openssh.contains("OPENSSH PRIVATE KEY"));
    }
}
