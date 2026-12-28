use crate::keys::WgKeypair;
use anyhow::Result;
use boringtun::noise::{Tunn, TunnResult};

const MAX_PACKET_SIZE: usize = 2048;

#[derive(Debug, Clone, Default)]
pub struct TunnelStats {
    pub bytes_tx: u64,
    pub bytes_rx: u64,
    pub handshakes: u64,
}

/// Sesión WireGuard en userspace basada en `boringtun::noise::Tunn`.
///
/// Sirve tanto para escritorio como para Android `VpnService` (puente JNI/Kotlin):
/// - `encapsulate_ip(packet)` transforma un paquete IP saliente del TUN en datagrama UDP WireGuard.
/// - `decapsulate_udp(packet)` transforma un datagrama UDP entrante en paquete IP para el TUN
///   (o en respuesta de handshake que debe reenviarse por UDP).
pub struct TunnelSession {
    tunn: Tunn,
    pub stats: TunnelStats,
}

pub enum DecapAction {
    Nothing,
    WriteToNetwork(Vec<u8>),
    WriteToTunnel(Vec<u8>),
}

impl TunnelSession {
    pub fn new(client_priv_b64: &str, server_pub_b64: &str) -> Result<Self> {
        let priv_key = WgKeypair::decode_secret(client_priv_b64)?;
        let pub_key = WgKeypair::decode_public(server_pub_b64)?;
        let tunn = Tunn::new(priv_key, pub_key, None, Some(25), 0, None);
        Ok(Self {
            tunn,
            stats: TunnelStats::default(),
        })
    }

    pub fn initiate_handshake(&mut self) -> Option<Vec<u8>> {
        let mut dst = vec![0u8; MAX_PACKET_SIZE];
        match self.tunn.format_handshake_initiation(&mut dst, false) {
            TunnResult::WriteToNetwork(data) => {
                self.stats.handshakes += 1;
                Some(data.to_vec())
            }
            _ => None,
        }
    }

    pub fn encapsulate_ip(&mut self, ip_packet: &[u8]) -> Option<Vec<u8>> {
        let mut dst = vec![0u8; MAX_PACKET_SIZE];
        match self.tunn.encapsulate(ip_packet, &mut dst) {
            TunnResult::WriteToNetwork(data) => {
                self.stats.bytes_tx += data.len() as u64;
                Some(data.to_vec())
            }
            _ => None,
        }
    }

    pub fn decapsulate_udp(&mut self, udp_packet: &[u8]) -> DecapAction {
        let mut dst = vec![0u8; MAX_PACKET_SIZE];
        match self.tunn.decapsulate(None, udp_packet, &mut dst) {
            TunnResult::WriteToNetwork(data) => {
                self.stats.bytes_tx += data.len() as u64;
                DecapAction::WriteToNetwork(data.to_vec())
            }
            TunnResult::WriteToTunnelV4(data, _) | TunnResult::WriteToTunnelV6(data, _) => {
                self.stats.bytes_rx += data.len() as u64;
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boringtun_session_creates_handshake_initiation() {
        let client = WgKeypair::generate();
        let server = WgKeypair::generate();
        let mut sess = TunnelSession::new(&client.private_b64, &server.public_b64).unwrap();
        let packet = sess.initiate_handshake().expect("expected handshake packet");
        assert!(!packet.is_empty());
        assert_eq!(sess.stats.handshakes, 1);
    }
}
