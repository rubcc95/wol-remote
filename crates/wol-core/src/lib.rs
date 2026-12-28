//! Lógica compartida para `wol-remote`:
//! - Cliente del Worker (`api`)
//! - Generación de claves WireGuard (x25519) y SSH (ed25519) (`keys`)
//! - Configuración persistente y generación de `wg0.conf` / `~/.ssh/config` (`config`)
//! - Túnel WireGuard en userspace con `boringtun` (`tunnel`)
//! - Emulador/grid de terminal ANSI/VT100 (`terminal`)

pub mod api;
pub mod config;
pub mod keys;
#[cfg(feature = "ssh")]
pub mod ssh;
pub mod terminal;
pub mod tunnel;

pub use api::{EstadoResp, IpResp, VincularCanjeResp, WorkerClient};
pub use config::AppConfig;
pub use keys::{SshKeypair, WgKeypair};
pub use terminal::TerminalScreen;
pub use tunnel::{TunnelSession, TunnelStats};
