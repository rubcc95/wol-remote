use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_WORKER_URL: &str = "https://wol.rubcc95.workers.dev";
pub const DEFAULT_SERVER_WG_IP: &str = "10.10.0.1";
pub const DEFAULT_SSH_USER: &str = "hagans";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub worker_url: String,
    pub token: Option<String>,
    pub device_name: String,
    pub wg_private_b64: Option<String>,
    pub wg_public_b64: Option<String>,
    pub wg_ip: Option<String>,
    pub server_wg_pub: Option<String>,
    pub endpoint_ip: Option<String>,
    pub endpoint_port: u16,
    pub ssh_user: String,
    pub ssh_private_openssh: Option<String>,
    pub ssh_public_openssh: Option<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            worker_url: DEFAULT_WORKER_URL.to_string(),
            token: None,
            device_name: default_hostname(),
            wg_private_b64: None,
            wg_public_b64: None,
            wg_ip: None,
            server_wg_pub: None,
            endpoint_ip: None,
            endpoint_port: 51820,
            ssh_user: DEFAULT_SSH_USER.to_string(),
            ssh_private_openssh: None,
            ssh_public_openssh: None,
        }
    }
}

fn default_hostname() -> String {
    std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .unwrap_or_else(|_| "cliente".to_string())
}

impl AppConfig {
    pub fn default_path() -> PathBuf {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("APPDATA").map(PathBuf::from))
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("wol-remote").join("app.json")
    }

    pub fn load_from(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(path).with_context(|| format!("leyendo {}", path.display()))?;
        serde_json::from_str(&raw).with_context(|| format!("parseando {}", path.display()))
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)?;
        fs::write(path, json).with_context(|| format!("escribiendo {}", path.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }

    pub fn has_tunnel_config(&self) -> bool {
        self.wg_private_b64.is_some()
            && self.wg_ip.is_some()
            && self.server_wg_pub.is_some()
            && self.endpoint_ip.is_some()
    }

    /// Genera el archivo `wg0.conf` listo para importar en cualquier cliente WireGuard.
    pub fn render_wg_conf(&self) -> Option<String> {
        let priv_key = self.wg_private_b64.as_deref()?;
        let ip = self.wg_ip.as_deref()?;
        let srv_pub = self.server_wg_pub.as_deref()?;
        let ep_ip = self.endpoint_ip.as_deref()?;
        Some(format!(
            "[Interface]\nPrivateKey = {priv_key}\nAddress = {ip}/32\n\n[Peer]\nPublicKey = {srv_pub}\nEndpoint = {ep_ip}:{}\nAllowedIPs = 10.10.0.0/24\nPersistentKeepalive = 25\n",
            self.endpoint_port
        ))
    }

    /// Genera el bloque `~/.ssh/config` para entrar con `ssh pc-casa`.
    pub fn render_ssh_config(&self, identity_path: &str) -> String {
        format!(
            "Host pc-casa\n    HostName {DEFAULT_SERVER_WG_IP}\n    User {}\n    IdentityFile {identity_path}\n",
            self.ssh_user
        )
    }
}


/// Extrae `(url_opcional, codigo)` desde:
/// - un código corto suelto (`abc123...`)
/// - un enlace web (`https://wol.rubcc95.workers.dev/#invitar=abc123...`)
/// - un deep link (`wolremote://vincular?url=https://...&codigo=abc123...`)
pub fn parse_pairing_input(input: &str) -> (Option<String>, String) {
    let s = input.trim();
    if let Some(rest) = s.strip_prefix("wolremote://") {
        let query = rest.split_once('?').map(|(_, q)| q).unwrap_or("");
        let mut url = None;
        let mut codigo = None;
        for pair in query.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                match k {
                    "url" if !v.is_empty() => url = Some(percent_decode(v)),
                    "codigo" if !v.is_empty() => codigo = Some(percent_decode(v)),
                    _ => {}
                }
            }
        }
        return (url, codigo.unwrap_or_default());
    }
    if let Some((base, frag)) = s.split_once('#') {
        if let Some(cod) = frag.strip_prefix("invitar=") {
            let base_opt = if base.trim().is_empty() {
                None
            } else {
                Some(base.trim_end_matches('/').to_string())
            };
            return (base_opt, percent_decode(cod));
        }
    }
    (None, s.to_string())
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((h << 4) | l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_deep_link_pairing() {
        let (url, cod) = parse_pairing_input(
            "wolremote://vincular?url=https%3A%2F%2Fwol.example.workers.dev&codigo=abc_123",
        );
        assert_eq!(url.as_deref(), Some("https://wol.example.workers.dev"));
        assert_eq!(cod, "abc_123");
    }

    #[test]
    fn parses_web_invite_and_raw_code() {
        let (url, cod) = parse_pairing_input("https://wol.rubcc95.workers.dev/#invitar=xyz");
        assert_eq!(url.as_deref(), Some("https://wol.rubcc95.workers.dev"));
        assert_eq!(cod, "xyz");

        let (url2, cod2) = parse_pairing_input("solo-codigo");
        assert_eq!(url2, None);
        assert_eq!(cod2, "solo-codigo");
    }
}
