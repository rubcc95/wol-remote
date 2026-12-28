//! Shared core logic for `wol-remote`:
//! - Worker API client (`api`)
//! - WireGuard (x25519) and SSH (ed25519) key generation (`keys`)
//! - Persistent configuration and `wg0.conf` / `~/.ssh/config` rendering (`config`)
//! - Userspace WireGuard tunnel via `boringtun` (`tunnel`)
//! - ANSI/VT100 terminal screen buffer (`terminal`)

pub mod api;
pub mod config;
pub mod keys;
#[cfg(feature = "ssh")]
pub mod ssh;
pub mod terminal;
pub mod tunnel;

pub use api::{IpResp, LogEntry, PairingRedeemResp, RedeemInviteResp, StatusResp, WorkerClient};
pub use config::AppConfig;
pub use keys::{SshKeypair, WgKeypair};
pub use terminal::TerminalScreen;
pub use tunnel::{TunnelSession, TunnelStats};
