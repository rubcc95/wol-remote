//! Shared userspace WireGuard session backed by `boringtun::noise::Tunn`.
//!
//! Used by both `wol-vpn-jni` (Android `VpnService`) and `wolr` (desktop CLI).

use anyhow::{Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use boringtun::noise::{Tunn, TunnResult};
use boringtun::x25519::{PublicKey, StaticSecret};

const MAX_PACKET_SIZE: usize = 2048;

/// Userspace WireGuard session backed by `boringtun::noise::Tunn`.
pub struct TunnelSession {
    tunn: Tunn,
}

pub enum DecapAction {
    Nothing,
    WriteToNetwork(Vec<u8>),
    WriteToTunnel(Vec<u8>),
}

fn decode_key_32(b64: &str, label: &str) -> Result<[u8; 32]> {
    let bytes = STANDARD
        .decode(b64.trim())
        .with_context(|| format!("invalid base64 WireGuard {label} key"))?;
    bytes
        .try_into()
        .map_err(|_| anyhow::anyhow!("WireGuard {label} key must be 32 bytes"))
}

impl TunnelSession {
    pub fn new(client_priv_b64: &str, server_pub_b64: &str) -> Result<Self> {
        let priv_key = StaticSecret::from(decode_key_32(client_priv_b64, "private")?);
        let pub_key = PublicKey::from(decode_key_32(server_pub_b64, "public")?);
        let tunn = Tunn::new(priv_key, pub_key, None, Some(25), 0, None);
        Ok(Self { tunn })
    }

    pub fn initiate_handshake(&mut self) -> Option<Vec<u8>> {
        let mut dst = vec![0u8; MAX_PACKET_SIZE];
        match self.tunn.format_handshake_initiation(&mut dst, false) {
            TunnResult::WriteToNetwork(data) => Some(data.to_vec()),
            _ => None,
        }
    }

    pub fn encapsulate_ip(&mut self, ip_packet: &[u8]) -> Option<Vec<u8>> {
        let mut dst = vec![0u8; MAX_PACKET_SIZE];
        match self.tunn.encapsulate(ip_packet, &mut dst) {
            TunnResult::WriteToNetwork(data) => Some(data.to_vec()),
            _ => None,
        }
    }

    pub fn decapsulate_udp(&mut self, udp_packet: &[u8]) -> DecapAction {
        let mut dst = vec![0u8; MAX_PACKET_SIZE];
        match self.tunn.decapsulate(None, udp_packet, &mut dst) {
            TunnResult::WriteToNetwork(data) => DecapAction::WriteToNetwork(data.to_vec()),
            TunnResult::WriteToTunnelV4(data, _) | TunnResult::WriteToTunnelV6(data, _) => {
                DecapAction::WriteToTunnel(data.to_vec())
            }
            _ => DecapAction::Nothing,
        }
    }

    pub fn update_timers(&mut self) -> Option<Vec<u8>> {
        let mut dst = vec![0u8; MAX_PACKET_SIZE];
        match self.tunn.update_timers(&mut dst) {
            TunnResult::WriteToNetwork(data) => Some(data.to_vec()),
            _ => None,
        }
    }

    /// Returns true once a WireGuard handshake has completed in this session.
    pub fn has_handshake(&self) -> bool {
        self.tunn.time_since_last_handshake().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::rngs::OsRng;

    #[test]
    fn creates_handshake_initiation() {
        let c_priv = StaticSecret::random_from_rng(OsRng);
        let s_priv = StaticSecret::random_from_rng(OsRng);
        let s_pub = PublicKey::from(&s_priv);

        let mut sess = TunnelSession::new(
            &STANDARD.encode(c_priv.to_bytes()),
            &STANDARD.encode(s_pub.as_bytes()),
        )
        .unwrap();
        let pkt = sess.initiate_handshake().expect("expected handshake packet");
        assert!(!pkt.is_empty());
        assert!(!sess.has_handshake());
    }

    #[test]
    fn completes_handshake_between_two_sessions() {
        let c_priv = StaticSecret::random_from_rng(OsRng);
        let c_pub = PublicKey::from(&c_priv);
        let s_priv = StaticSecret::random_from_rng(OsRng);
        let s_pub = PublicKey::from(&s_priv);

        let mut client = TunnelSession::new(
            &STANDARD.encode(c_priv.to_bytes()),
            &STANDARD.encode(s_pub.as_bytes()),
        )
        .unwrap();
        let mut server = TunnelSession::new(
            &STANDARD.encode(s_priv.to_bytes()),
            &STANDARD.encode(c_pub.as_bytes()),
        )
        .unwrap();

        let init = client.initiate_handshake().expect("init");
        let resp = match server.decapsulate_udp(&init) {
            DecapAction::WriteToNetwork(b) => b,
            _ => panic!("expected handshake response"),
        };
        assert!(matches!(
            client.decapsulate_udp(&resp),
            DecapAction::WriteToNetwork(_) | DecapAction::Nothing
        ));
        assert!(client.has_handshake());
    }
}
