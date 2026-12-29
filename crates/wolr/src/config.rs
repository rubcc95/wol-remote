use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_WEB_URL: &str = "https://rubcc95.github.io/wol-remote";
pub const DEFAULT_SERVER_WG_IP: &str = "10.10.0.1";
pub const DEFAULT_SSH_USER: &str = "hagans";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub worker_url: String,
    pub token: Option<String>,
    #[serde(default)]
    pub admin: bool,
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
            worker_url: String::new(),
            token: None,
            admin: false,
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
        .unwrap_or_else(|_| "client".to_string())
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
        let raw = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        serde_json::from_str(&raw).with_context(|| format!("parsing {}", path.display()))
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)?;
        fs::write(path, json).with_context(|| format!("writing {}", path.display()))?;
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

    /// Renders `wg0.conf` ready to import into any WireGuard client.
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

    /// Renders the `~/.ssh/config` block for connecting with `ssh pc-casa`.
    pub fn render_ssh_config(&self, identity_path: &str) -> String {
        format!(
            "Host pc-casa\n    HostName {DEFAULT_SERVER_WG_IP}\n    User {}\n    IdentityFile {identity_path}\n",
            self.ssh_user
        )
    }

    /// Prepares the local desktop environment in one step:
    /// saves base config, writes `wg0.conf` if WireGuard data is present,
    /// and writes the SSH key + `Host pc-casa` entry in `~/.ssh/config`.
    pub fn prepare_desktop_env(&self) -> Result<String> {
        let cfg_path = Self::default_path();
        self.save_to(&cfg_path)?;
        let cfg_dir = cfg_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));

        let mut actions = vec![format!("Config: {}", cfg_path.display())];

        if let Some(wg_conf) = self.render_wg_conf() {
            let wg_path = cfg_dir.join("wg0.conf");
            fs::write(&wg_path, wg_conf)
                .with_context(|| format!("writing {}", wg_path.display()))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&wg_path, fs::Permissions::from_mode(0o600));
            }
            actions.push(format!("WireGuard: {}", wg_path.display()));
        }

        if let Some(priv_key) = self.ssh_private_openssh.as_deref() {
            let home = std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(PathBuf::from);
            if let Some(home_dir) = home {
                let ssh_dir = home_dir.join(".ssh");
                fs::create_dir_all(&ssh_dir)?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = fs::set_permissions(&ssh_dir, fs::Permissions::from_mode(0o700));
                }
                let key_path = ssh_dir.join("id_ed25519_vegadeo");
                fs::write(&key_path, priv_key)
                    .with_context(|| format!("writing {}", key_path.display()))?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = fs::set_permissions(&key_path, fs::Permissions::from_mode(0o600));
                }
                if let Some(pub_key) = self.ssh_public_openssh.as_deref() {
                    let pub_path = ssh_dir.join("id_ed25519_vegadeo.pub");
                    let _ = fs::write(&pub_path, pub_key);
                }
                let ssh_cfg_path = ssh_dir.join("config");
                let existing = fs::read_to_string(&ssh_cfg_path).unwrap_or_default();
                if !existing.contains("Host pc-casa") {
                    let mut next = existing;
                    if !next.is_empty() && !next.ends_with('\n') {
                        next.push('\n');
                    }
                    if !next.is_empty() {
                        next.push('\n');
                    }
                    next.push_str(&self.render_ssh_config(&key_path.to_string_lossy()));
                    fs::write(&ssh_cfg_path, next)?;
                }
                actions.push(format!("SSH: {}", key_path.display()));
            }
        }

        Ok(format!("Environment ready.\n{}", actions.join("\n")))
    }
}

/// Builds the pair of invite links: `(android_deep_link, web_url)`.
pub fn build_invite_links(worker_url: &str, code: &str) -> (String, String) {
    let url = worker_url.trim_end_matches('/');
    let enc_url = percent_encode(url);
    let enc_code = percent_encode(code);
    let deep_link = format!("wolremote://pair?url={enc_url}&code={enc_code}");
    let web_url = format!("{DEFAULT_WEB_URL}/#worker={enc_url}&invite={enc_code}");
    (deep_link, web_url)
}

/// Builds the pair of admin access links: `(android_deep_link, web_url)`.
pub fn build_admin_links(worker_url: &str, admin_token: &str) -> (String, String) {
    let url = worker_url.trim_end_matches('/');
    let enc_url = percent_encode(url);
    let enc_token = percent_encode(admin_token);
    let deep_link = format!("wolremote://pair?url={enc_url}&code={enc_token}&admin=1");
    let web_url = format!("{DEFAULT_WEB_URL}/#worker={enc_url}&key={enc_token}");
    (deep_link, web_url)
}

/// Extracts `(optional_url, code)` from:
/// - a raw short code (`abc123...`)
/// - a web URL (`https://rubcc95.github.io/wol-remote/?worker=...#invite=abc123...`)
/// - a deep link (`wolremote://pair?url=...&code=abc123...`)
///
/// Also accepts legacy Spanish query/fragment names (`#invitar=`, `?codigo=`).
pub fn parse_pairing_input(input: &str) -> (Option<String>, String) {
    let s = input.trim();
    if let Some(rest) = s.strip_prefix("wolremote://") {
        let query = rest.split_once('?').map(|(_, q)| q).unwrap_or("");
        let mut url = None;
        let mut code = None;
        for pair in query.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                match k {
                    "url" if !v.is_empty() => url = Some(percent_decode(v)),
                    "code" | "codigo" if !v.is_empty() => code = Some(percent_decode(v)),
                    _ => {}
                }
            }
        }
        return (url, code.unwrap_or_default());
    }
    if let Some((base, frag)) = s.split_once('#') {
        let (path_part, query_part) = base.split_once('?').unwrap_or((base, ""));
        let mut query_worker = None;
        for pair in query_part.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                if (k == "worker" || k == "url") && !v.is_empty() {
                    query_worker = Some(percent_decode(v).trim_end_matches('/').to_string());
                }
            }
        }
        let mut frag_worker = None;
        let mut frag_code = None;
        if frag.contains('=') {
            for pair in frag.split('&') {
                if let Some((k, v)) = pair.split_once('=') {
                    match k {
                        "worker" | "url" if !v.is_empty() => {
                            frag_worker = Some(percent_decode(v).trim_end_matches('/').to_string());
                        }
                        "invite" | "invitar" | "key" | "token" | "code" | "codigo"
                            if !v.is_empty() =>
                        {
                            frag_code = Some(percent_decode(v));
                        }
                        _ => {}
                    }
                }
            }
        }
        let base_opt = frag_worker.or(query_worker).or_else(|| {
            if path_part.trim().is_empty() || path_part.contains("github.io") {
                None
            } else {
                Some(path_part.trim_end_matches('/').to_string())
            }
        });
        if let Some(cod) = frag_code {
            return (base_opt, cod);
        }
        if !frag.trim().is_empty() {
            return (base_opt, percent_decode(frag.trim()));
        }
    }
    (None, s.to_string())
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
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
            "wolremote://pair?url=https%3A%2F%2Fwol.example.workers.dev&code=abc_123",
        );
        assert_eq!(url.as_deref(), Some("https://wol.example.workers.dev"));
        assert_eq!(cod, "abc_123");
    }

    #[test]
    fn parses_web_invite_and_raw_code() {
        let (url, cod) = parse_pairing_input("https://wol.rubcc95.workers.dev/#invite=xyz");
        assert_eq!(url.as_deref(), Some("https://wol.rubcc95.workers.dev"));
        assert_eq!(cod, "xyz");

        let (url_gh, cod_gh) = parse_pairing_input("https://rubcc95.github.io/wol-remote/#invite=abc");
        assert_eq!(url_gh, None);
        assert_eq!(cod_gh, "abc");

        let (url_ghw, cod_ghw) = parse_pairing_input(
            "https://rubcc95.github.io/wol-remote/?worker=https%3A%2F%2Fother.workers.dev#invite=abc",
        );
        assert_eq!(url_ghw.as_deref(), Some("https://other.workers.dev"));
        assert_eq!(cod_ghw, "abc");

        let (url_gh2, cod_gh2) = parse_pairing_input("https://rubcc95.github.io/wol-remote/#raw123");
        assert_eq!(url_gh2, None);
        assert_eq!(cod_gh2, "raw123");

        let (url2, cod2) = parse_pairing_input("raw-code");
        assert_eq!(url2, None);
        assert_eq!(cod2, "raw-code");
    }

    #[test]
    fn builds_dual_invite_links() {
        let (deep, web) = build_invite_links("https://wol.rubcc95.workers.dev/", "tok99");
        assert_eq!(
            deep,
            "wolremote://pair?url=https%3A%2F%2Fwol.rubcc95.workers.dev&code=tok99"
        );
        assert_eq!(
            web,
            "https://rubcc95.github.io/wol-remote/#worker=https%3A%2F%2Fwol.rubcc95.workers.dev&invite=tok99"
        );

        let (adm_deep, adm_web) = build_admin_links("https://wol.rubcc95.workers.dev/", "master123");
        assert_eq!(
            adm_deep,
            "wolremote://pair?url=https%3A%2F%2Fwol.rubcc95.workers.dev&code=master123&admin=1"
        );
        assert_eq!(
            adm_web,
            "https://rubcc95.github.io/wol-remote/#worker=https%3A%2F%2Fwol.rubcc95.workers.dev&key=master123"
        );
    }
}
