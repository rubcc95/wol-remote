//! `wolr` — CLI client for `wol-remote` (Linux and Windows).

mod api;
mod config;
mod daemon;
mod keys;
mod qr;
mod tunnel;

use anyhow::{bail, Context, Result};
use api::WorkerClient;
use clap::{Parser, Subcommand};
use config::{
    build_invite_links, parse_pairing_input, AppConfig, DEFAULT_SERVER_WG_IP, TUNNEL_ALIAS,
};
use console::style;
use indicatif::{ProgressBar, ProgressStyle};
use keys::{SshKeypair, WgKeypair};
use std::env;
use std::fs;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use tunnel::{is_direct_reachable, LocalTunnel, TunnelConfig, DEFAULT_LOCAL_PORT};

const PC_ALIAS: &str = "wolr-pc";
const SSH_KEY_NAME: &str = "id_ed25519_wolr";
const SSH_PORT: u16 = 22;
const DIRECT_PROBE_TIMEOUT: Duration = Duration::from_millis(400);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(45);
const WAKE_POLL_INTERVAL: Duration = Duration::from_secs(3);
const WAKE_TIMEOUT: Duration = Duration::from_secs(180);

/// Lightweight CLI client to wake, invite, and SSH into your home PC.
///
/// Running with no arguments wakes the PC if offline, configures SSH if missing,
/// and opens `ssh wolr-pc` directly.
#[derive(Debug, Parser)]
#[command(
    name = "wolr",
    version,
    about = "Lightweight CLI client for wol-remote (WOL Remote)",
    after_help = "Examples:\n  wolr                         Wake PC (if needed), start background tunnel + SSH + files\n  wolr --files                 Start background tunnel and open remote files (SFTP)\n  wolr --exit                  Disconnect background tunnel (leave PC running)\n  wolr --shutdown              Power off PC over SSH and close background tunnel\n  wolr login <URL> <CODE>      Pair with Worker URL and code/key\n  wolr --login <LINK>          Pair with a full pairing link (or --url <URL>)\n  wolr --invite [NAME]         Generate a one-time invite QR (add --admin for admin role)\n  wolr --wake                  Send Wake-on-LAN request\n  wolr --conf [CODE]           Configure WireGuard and SSH\n  wolr --status                Show PC, Raspberry Pi, and tunnel status\n  wolr --logs [LIMIT]          Show recent audit logs (admin only)"
)]
struct Cli {
    /// Pair/log in with admin key, invite code, or link
    #[arg(long, value_name = "KEY|LINK")]
    login: Option<String>,

    /// Worker URL override (optional with --login)
    #[arg(long = "url", value_name = "WORKER_URL")]
    worker_url: Option<String>,

    /// Generate a one-time invite and render its QR in the terminal (admin only)
    #[arg(long, num_args = 0..=1, default_missing_value = "device", value_name = "NAME")]
    invite: Option<String>,

    /// Grant admin role when used with --invite
    #[arg(long)]
    admin: bool,

    /// Send Wake-on-LAN request to the PC
    #[arg(long)]
    wake: bool,

    /// Power off the PC directly over SSH (`systemctl poweroff`) and stop the tunnel
    #[arg(long)]
    shutdown: bool,

    /// Disconnect the background tunnel without powering off the PC
    #[arg(long)]
    exit: bool,

    /// Configure WireGuard, SSH key, and `ssh wolr-pc` alias
    #[arg(long, num_args = 0..=1, default_missing_value = "", value_name = "CODE")]
    conf: Option<String>,

    /// Start background tunnel and open remote files (SFTP / editors / file manager)
    #[arg(long)]
    files: bool,

    /// Check PC and Raspberry Pi status on the Worker
    #[arg(long)]
    status: bool,

    /// Show recent audit logs (admin only)
    #[arg(long, num_args = 0..=1, default_missing_value = "30", value_name = "LIMIT")]
    logs: Option<u32>,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Pair/log in with Worker URL and invite code, key, or link
    Login {
        /// Worker URL (e.g. https://your-worker.workers.dev)
        worker_url: String,
        /// Master key, invite code, or pairing link
        code: String,
    },
    /// Generate a one-time invite and render its QR in the terminal
    Invite {
        /// Name for the invited device
        #[arg(default_value = "device")]
        name: String,
        /// Grant admin role to this invite
        #[arg(long)]
        admin: bool,
    },
    /// Send Wake-on-LAN request to the PC
    Wake,
    /// Power off the PC directly over SSH (`systemctl poweroff`) and stop the tunnel
    Shutdown,
    /// Disconnect the background tunnel without powering off the PC
    Exit,
    /// Configure WireGuard, SSH key, and `ssh wolr-pc` alias
    Conf {
        /// Optional pairing code (required if not admin)
        pairing_code: Option<String>,
    },
    /// Start background tunnel and open remote files (SFTP / editors / file manager)
    Files,
    /// Check PC and Raspberry Pi status on the Worker
    Status,
    /// Show recent audit logs (admin only)
    Logs {
        /// Maximum number of log entries to display
        #[arg(default_value_t = 30)]
        limit: u32,
    },
    /// Internal background tunnel daemon (spawned automatically by `wolr`)
    #[command(name = "__daemon", hide = true)]
    Daemon,
}

fn main() {
    if let Err(err) = run() {
        eprintln!("{} {err:#}", style("✗ Error:").red().bold().for_stderr());
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    let cfg_path = AppConfig::default_path();
    let mut cfg = AppConfig::load_from(&cfg_path)?;

    if let Some(ref input) = cli.login {
        return cmd_login(&mut cfg, &cfg_path, input, cli.worker_url.as_deref());
    }
    if let Some(ref name) = cli.invite {
        return cmd_invite(&cfg, name, cli.admin);
    }
    if cli.wake {
        return cmd_wake(&cfg);
    }
    if cli.shutdown {
        return cmd_shutdown(&mut cfg, &cfg_path);
    }
    if cli.exit {
        return cmd_exit();
    }
    if let Some(ref code) = cli.conf {
        let code_opt = (!code.is_empty()).then_some(code.as_str());
        return cmd_conf(&mut cfg, &cfg_path, code_opt).map(|_| ());
    }
    if cli.files {
        return cmd_files(&mut cfg, &cfg_path);
    }
    if cli.status {
        return cmd_status(&cfg);
    }
    if let Some(limit) = cli.logs {
        return cmd_logs(&cfg, limit);
    }

    match cli.command {
        Some(Commands::Login { worker_url, code }) => {
            cmd_login(&mut cfg, &cfg_path, &code, Some(worker_url.as_str()))
        }
        Some(Commands::Invite { name, admin }) => cmd_invite(&cfg, &name, admin),
        Some(Commands::Wake) => cmd_wake(&cfg),
        Some(Commands::Shutdown) => cmd_shutdown(&mut cfg, &cfg_path),
        Some(Commands::Exit) => cmd_exit(),
        Some(Commands::Conf { pairing_code }) => {
            cmd_conf(&mut cfg, &cfg_path, pairing_code.as_deref()).map(|_| ())
        }
        Some(Commands::Files) => cmd_files(&mut cfg, &cfg_path),
        Some(Commands::Status) => cmd_status(&cfg),
        Some(Commands::Logs { limit }) => cmd_logs(&cfg, limit),
        Some(Commands::Daemon) => cmd_daemon(&mut cfg, &cfg_path),
        None => cmd_connect(&mut cfg, &cfg_path),
    }
}

fn make_spinner(msg: &str) -> ProgressBar {
    let pb = ProgressBar::new_spinner();
    let style = ProgressStyle::with_template("{spinner:.cyan} {msg}")
        .unwrap_or_else(|_| ProgressStyle::default_spinner())
        .tick_strings(&["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏", "✓"]);
    pb.set_style(style);
    pb.set_message(msg.to_string());
    pb.enable_steady_tick(Duration::from_millis(80));
    pb
}

fn print_header(title: &str) {
    println!(
        "{} {}",
        style("◆ wolr").cyan().bold(),
        style(format!("— {title}")).dim()
    );
}

fn ok_badge(msg: &str) {
    println!("{} {msg}", style("✓").green().bold());
}

fn info_kv(label: &str, value: &str) {
    println!("  {} {}", style(format!("{label:<12}")).dim(), value);
}

fn require_token(cfg: &AppConfig) -> Result<String> {
    cfg.token.clone().ok_or_else(|| {
        anyhow::anyhow!("not logged in. Run: wolr login <WORKER_URL> <CODE>")
    })
}

fn home_dir() -> Option<PathBuf> {
    env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

fn is_ssh_configured_locally(cfg: &AppConfig) -> bool {
    if !cfg.has_tunnel_config() || cfg.ssh_private_openssh.is_none() {
        return false;
    }
    let Some(home) = home_dir() else {
        return false;
    };
    let ssh_dir = home.join(".ssh");
    let key_exists = ssh_dir.join(SSH_KEY_NAME).is_file();
    let has_alias = fs::read_to_string(ssh_dir.join("config"))
        .map(|s| s.contains(&format!("Host {PC_ALIAS}")))
        .unwrap_or(false);
    key_exists && has_alias
}

fn fmt_pc_status(online: bool, last_seen: Option<u64>) -> String {
    let base = if online {
        style("● online").green().bold().to_string()
    } else {
        style("○ offline").yellow().to_string()
    };
    match last_seen {
        Some(s) => format!(
            "{base} {}",
            style(format!("(last heartbeat {s}s ago)")).dim()
        ),
        None => base,
    }
}

fn cmd_status(cfg: &AppConfig) -> Result<()> {
    let token = require_token(cfg)?;
    let sp = make_spinner("Checking status on Worker...");
    let client = WorkerClient::new(&cfg.worker_url)?;
    let s = client.status(&token)?;
    sp.finish_and_clear();

    print_header("Status");
    info_kv("Worker", &cfg.worker_url);
    info_kv("PC", &fmt_pc_status(s.pc_online, s.pc_seen));
    let pi_str = match s.seen {
        Some(secs) => format!(
            "{} {}",
            style("● active").green(),
            style(format!(
                "({secs}s ago · order picked up: {})",
                if s.picked_up { "yes" } else { "no" }
            ))
            .dim()
        ),
        None => style("○ no heartbeat yet").yellow().to_string(),
    };
    info_kv("Raspberry", &pi_str);
    let role = if s.admin {
        style("admin").cyan().to_string()
    } else {
        "device".to_string()
    };
    info_kv("Role", &role);
    if let Some(ip) = s.ip {
        info_kv("Home IP", &ip);
    }
    let tunnel_str = match daemon::active_daemon() {
        Some(d) => format!(
            "{} {}",
            style("● active").green().bold(),
            style(format!("(background · port {} · {})", d.local_port, d.sftp_url)).dim()
        ),
        None => style("○ stopped").dim().to_string(),
    };
    info_kv("Tunnel", &tunnel_str);
    Ok(())
}

fn cmd_logs(cfg: &AppConfig, limit: u32) -> Result<()> {
    let token = require_token(cfg)?;
    let sp = make_spinner("Fetching logs...");
    let client = WorkerClient::new(&cfg.worker_url)?;
    let entries = client.logs(&token, limit)?;
    sp.finish_and_clear();

    print_header("Audit Logs");
    if entries.is_empty() {
        println!("  {}", style("No entries yet.").dim());
        return Ok(());
    }
    for e in entries {
        let who = e.device_name.as_deref().unwrap_or("-");
        let detail = e.detail.as_deref().unwrap_or("");
        println!(
            "  {} {} {} {}",
            style(format!("#{}", e.id)).dim(),
            style(&e.event).cyan(),
            who,
            style(detail).dim()
        );
    }
    Ok(())
}

fn cmd_wake(cfg: &AppConfig) -> Result<()> {
    let token = require_token(cfg)?;
    let sp = make_spinner("Sending Wake-on-LAN order...");
    let client = WorkerClient::new(&cfg.worker_url)?;
    client.wake(&token)?;
    sp.finish_and_clear();
    ok_badge(&format!("Wake order sent to {}", cfg.worker_url));
    Ok(())
}

fn refresh_endpoint_ip(cfg: &mut AppConfig, cfg_path: &Path, client: &WorkerClient, token: &str) {
    if let Ok(resp) = client.ip(token) {
        if let Some(ip) = resp.ip.filter(|s| !s.trim().is_empty()) {
            if cfg.endpoint_ip.as_deref() != Some(ip.as_str()) {
                cfg.endpoint_ip = Some(ip);
                let _ = cfg.save_to(cfg_path);
            }
        }
    }
}

struct TransportInfo {
    ssh_args: Vec<String>,
    sftp_url: String,
    sftp_direct_url: String,
    ssh_hint: String,
    #[allow(dead_code)]
    local_port: Option<u16>,
    background_daemon: bool,
}

/// Optional GVFS mount guard (Linux desktops with `gio`). Unmounts cleanly on drop.
struct SftpMountGuard {
    #[cfg(target_os = "linux")]
    url: Option<String>,
}

impl SftpMountGuard {
    #[cfg(target_os = "linux")]
    fn mount_async(url: &str) -> Self {
        let url_owned = url.to_string();
        let url_bg = url_owned.clone();
        thread::spawn(move || {
            let _ = Command::new("gio")
                .args(["mount", &url_bg])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        });
        Self {
            url: Some(url_owned),
        }
    }

    #[cfg(not(target_os = "linux"))]
    fn mount_async(_url: &str) -> Self {
        Self {}
    }
}

impl Drop for SftpMountGuard {
    fn drop(&mut self) {
        #[cfg(target_os = "linux")]
        if let Some(ref url) = self.url {
            let _ = Command::new("gio")
                .args(["mount", "-u", url])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

fn open_in_file_manager(sftp_url: &str) -> bool {
    #[cfg(target_os = "linux")]
    {
        return Command::new("xdg-open")
            .arg(sftp_url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok();
    }
    #[cfg(target_os = "macos")]
    {
        return Command::new("open")
            .arg(sftp_url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok();
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = sftp_url;
        false
    }
}

fn build_local_ssh_args(port: u16, ssh_user: &str) -> Result<Vec<String>> {
    let key_path = home_dir()
        .context("could not locate HOME/USERPROFILE")?
        .join(".ssh")
        .join(SSH_KEY_NAME);
    Ok(vec![
        "-o".to_string(),
        format!("Port={port}"),
        "-o".to_string(),
        format!("HostKeyAlias={PC_ALIAS}"),
        "-o".to_string(),
        "StrictHostKeyChecking=accept-new".to_string(),
        "-o".to_string(),
        "ConnectTimeout=15".to_string(),
        "-o".to_string(),
        "ServerAliveInterval=15".to_string(),
        "-o".to_string(),
        "ServerAliveCountMax=3".to_string(),
        "-i".to_string(),
        key_path.to_string_lossy().to_string(),
        format!("{ssh_user}@127.0.0.1"),
    ])
}

fn build_direct_ssh_args() -> Vec<String> {
    vec![
        "-o".to_string(),
        "ConnectTimeout=15".to_string(),
        "-o".to_string(),
        "ServerAliveInterval=15".to_string(),
        "-o".to_string(),
        "ServerAliveCountMax=3".to_string(),
        PC_ALIAS.to_string(),
    ]
}

fn transport_from_daemon(d: &daemon::DaemonState) -> Result<TransportInfo> {
    let ssh_args = build_local_ssh_args(d.local_port, &d.ssh_user)?;
    let sftp_direct_url = format!("sftp://{}@127.0.0.1:{}/", d.ssh_user, d.local_port);
    Ok(TransportInfo {
        ssh_args,
        sftp_url: d.sftp_url.clone(),
        sftp_direct_url,
        ssh_hint: format!("ssh {TUNNEL_ALIAS}"),
        local_port: Some(d.local_port),
        background_daemon: true,
    })
}

fn print_remote_access_info(info: &TransportInfo, ssh_user: &str) {
    if info.sftp_url == info.sftp_direct_url {
        info_kv("Files (SFTP)", &style(&info.sftp_url).cyan().to_string());
    } else {
        info_kv(
            "Files (SFTP)",
            &format!(
                "{} {}",
                style(&info.sftp_url).cyan(),
                style(format!("({})", info.sftp_direct_url)).dim()
            ),
        );
    }
    info_kv(
        "SSH / IDE",
        &format!(
            "{} {}",
            style(&info.ssh_hint).cyan(),
            style("(extra terminals, VS Code, Zed, scp)").dim()
        ),
    );
    #[cfg(windows)]
    if let Some(port) = info.local_port {
        info_kv(
            "Explorer",
            &format!(
                "{} {}",
                style(format!(r"\\sshfs.k\{ssh_user}@127.0.0.1!{port}")).cyan(),
                style("(with SSHFS-Win, or use WinSCP / FileZilla)").dim()
            ),
        );
    }
    #[cfg(not(windows))]
    let _ = ssh_user;
    if info.background_daemon {
        info_kv(
            "Disconnect",
            &style("type 'exit' (or wolr exit) · close terminal window to keep tunnel open")
                .dim()
                .to_string(),
        );
    }
}

fn build_tunnel_config(cfg: &AppConfig, preferred_local_port: Option<u16>) -> Result<TunnelConfig> {
    let remote_ip: Ipv4Addr = DEFAULT_SERVER_WG_IP
        .parse()
        .context("invalid server WireGuard IP")?;
    let client_priv = cfg
        .wg_private_b64
        .clone()
        .context("missing WireGuard private key; run: wolr --conf")?;
    let client_wg_ip: Ipv4Addr = cfg
        .wg_ip
        .as_deref()
        .context("missing WireGuard IP; run: wolr --conf")?
        .parse()
        .context("invalid WireGuard IP in config")?;
    let server_pub = cfg
        .server_wg_pub
        .clone()
        .context("missing server WireGuard public key; run: wolr --conf")?;
    let endpoint_ip: IpAddr = cfg
        .endpoint_ip
        .as_deref()
        .context("missing server public IP; ensure PC heartbeat is running")?
        .trim()
        .parse()
        .context("invalid server endpoint IP in config")?;
    let endpoint = SocketAddr::new(endpoint_ip, cfg.endpoint_port);

    Ok(TunnelConfig {
        client_priv_b64: client_priv,
        client_wg_ip,
        server_pub_b64: server_pub,
        endpoint,
        remote_ip,
        remote_port: SSH_PORT,
        preferred_local_port,
        handshake_timeout: HANDSHAKE_TIMEOUT,
    })
}

/// Ensures a transport is ready, preferring an already-running background daemon,
/// then a direct OS WireGuard route, otherwise starting the background tunnel daemon.
fn ensure_background_transport(
    cfg: &mut AppConfig,
    cfg_path: &Path,
    client: &WorkerClient,
    token: &str,
    freshly_registered: bool,
) -> Result<TransportInfo> {
    if let Some(d) = daemon::active_daemon() {
        ok_badge(&format!(
            "Reusing active WireGuard tunnel ({} → {} · local port {})",
            d.client_wg_ip, d.remote_ip, d.local_port
        ));
        return transport_from_daemon(&d);
    }

    let remote_ip: Ipv4Addr = DEFAULT_SERVER_WG_IP
        .parse()
        .context("invalid server WireGuard IP")?;
    if is_direct_reachable(SocketAddr::from((remote_ip, SSH_PORT)), DIRECT_PROBE_TIMEOUT) {
        return Ok(TransportInfo {
            ssh_args: build_direct_ssh_args(),
            sftp_url: format!("sftp://{PC_ALIAS}/"),
            sftp_direct_url: format!("sftp://{}@{remote_ip}/", cfg.ssh_user),
            ssh_hint: format!("ssh {PC_ALIAS}"),
            local_port: None,
            background_daemon: false,
        });
    }

    refresh_endpoint_ip(cfg, cfg_path, client, token);
    let _ = build_tunnel_config(cfg, Some(DEFAULT_LOCAL_PORT))?;

    let msg = if freshly_registered {
        "Starting background WireGuard tunnel (waiting for server peer sync)..."
    } else {
        "Starting background WireGuard tunnel..."
    };
    let sp = make_spinner(msg);
    let d = daemon::spawn_daemon(HANDSHAKE_TIMEOUT + Duration::from_secs(5))
        .inspect_err(|_| sp.finish_and_clear())?;
    sp.finish_and_clear();
    ok_badge(&format!(
        "WireGuard tunnel active in background ({} → {} · local port {})",
        d.client_wg_ip, d.remote_ip, d.local_port
    ));
    transport_from_daemon(&d)
}

fn cmd_daemon(cfg: &mut AppConfig, cfg_path: &Path) -> Result<()> {
    let run_result = (|| -> Result<()> {
        if let Some(token) = cfg.token.clone() {
            if let Ok(client) = WorkerClient::new(&cfg.worker_url) {
                refresh_endpoint_ip(cfg, cfg_path, &client, &token);
            }
        }
        let tcfg = build_tunnel_config(cfg, Some(DEFAULT_LOCAL_PORT))?;
        let client_wg_ip = tcfg.client_wg_ip.to_string();
        let remote_ip = tcfg.remote_ip.to_string();
        let tunnel = LocalTunnel::start(tcfg)?;
        let port = tunnel.local_port();

        let _ = cfg.ensure_tunnel_ssh_alias(port);
        let sftp_url = format!("sftp://{TUNNEL_ALIAS}/");

        let control_listener = TcpListener::bind("127.0.0.1:0")
            .context("failed to bind daemon control socket")?;
        let control_port = control_listener.local_addr()?.port();

        let state = daemon::DaemonState {
            pid: std::process::id(),
            local_port: port,
            control_port,
            sftp_url: sftp_url.clone(),
            ssh_user: cfg.ssh_user.clone(),
            client_wg_ip,
            remote_ip,
        };
        state.save()?;

        let _mount_guard = SftpMountGuard::mount_async(&sftp_url);
        let stop = Arc::new(AtomicBool::new(false));
        daemon::run_control_loop(control_listener, stop);

        drop(_mount_guard);
        drop(tunnel);
        daemon::DaemonState::remove_files();
        Ok(())
    })();

    if let Err(ref err) = run_result {
        daemon::write_startup_error(&format!("{err:#}"));
    }
    run_result
}

fn cmd_exit() -> Result<()> {
    if daemon::stop_daemon() {
        ok_badge("Background tunnel disconnected (remote PC left running)");
    } else {
        println!(
            "{} No active background tunnel.",
            style("○").dim()
        );
    }
    Ok(())
}

fn cmd_shutdown(cfg: &mut AppConfig, cfg_path: &Path) -> Result<()> {
    let token = require_token(cfg)?;
    let client = WorkerClient::new(&cfg.worker_url)?;
    if !is_ssh_configured_locally(cfg) {
        println!("{} Configuring local SSH environment...", style("➜").cyan());
        let _ = cmd_conf(cfg, cfg_path, None)?;
    }

    let mut _temp_tunnel: Option<LocalTunnel> = None;
    let mut ssh_args = if let Some(d) = daemon::active_daemon() {
        build_local_ssh_args(d.local_port, &d.ssh_user)?
    } else {
        let remote_ip: Ipv4Addr = DEFAULT_SERVER_WG_IP
            .parse()
            .context("invalid server WireGuard IP")?;
        if is_direct_reachable(SocketAddr::from((remote_ip, SSH_PORT)), DIRECT_PROBE_TIMEOUT) {
            build_direct_ssh_args()
        } else {
            refresh_endpoint_ip(cfg, cfg_path, &client, &token);
            let tcfg = build_tunnel_config(cfg, None)?;
            let sp = make_spinner("Starting WireGuard tunnel for shutdown...");
            let t = LocalTunnel::start(tcfg).inspect_err(|_| sp.finish_and_clear())?;
            sp.finish_and_clear();
            let port = t.local_port();
            _temp_tunnel = Some(t);
            build_local_ssh_args(port, &cfg.ssh_user)?
        }
    };
    ssh_args.push("systemctl poweroff".to_string());

    let sp = make_spinner(&format!("Sending `systemctl poweroff` to {PC_ALIAS} over SSH..."));
    let output = Command::new("ssh")
        .args(&ssh_args)
        .output()
        .context("failed to run 'ssh' command")?;
    sp.finish_and_clear();
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let msg = stderr.trim();
        if msg.is_empty() {
            bail!("SSH shutdown command failed (code {:?})", output.status.code());
        }
        bail!("SSH shutdown command failed: {msg}");
    }
    ok_badge(&format!("Shutdown command sent over SSH to {PC_ALIAS}"));
    if daemon::stop_daemon() {
        ok_badge("Background tunnel closed");
    }
    Ok(())
}

fn cmd_invite(cfg: &AppConfig, name: &str, is_admin: bool) -> Result<()> {
    let token = require_token(cfg)?;
    let sp = make_spinner("Generating invite code...");
    let client = WorkerClient::new(&cfg.worker_url)?;
    let code = client
        .create_invite(&token, name, is_admin)
        .context("failed to create invite (requires admin key)")?;
    sp.finish_and_clear();

    let (deep_link, web_url) = build_invite_links(&cfg.worker_url, &code);

    print_header("One-time invite");
    println!();
    let qr_text = qr::render_terminal_qr(&deep_link)?;
    print!("{qr_text}");
    println!();
    info_kv("Name", name);
    info_kv("Role", if is_admin { "admin" } else { "device" });
    info_kv("Android", &style(&deep_link).green().to_string());
    info_kv("Web", &style(&web_url).cyan().to_string());
    info_kv(
        "CLI",
        &style(format!("wolr login {} {code}", cfg.worker_url))
            .magenta()
            .to_string(),
    );
    Ok(())
}

fn cmd_login(
    cfg: &mut AppConfig,
    cfg_path: &Path,
    raw_input: &str,
    worker_url_override: Option<&str>,
) -> Result<()> {
    let (url_opt, value) = parse_pairing_input(raw_input);
    if value.is_empty() {
        bail!("no valid code or key found in '{raw_input}'");
    }
    if let Some(url) = url_opt {
        cfg.worker_url = url;
    }
    if let Some(url) = worker_url_override {
        cfg.worker_url = url.trim().trim_end_matches('/').to_string();
    }
    if cfg.worker_url.trim().is_empty() {
        bail!("missing Worker URL. Run: wolr login <WORKER_URL> <CODE>");
    }

    let sp = make_spinner("Validating credentials...");
    let client = WorkerClient::new(&cfg.worker_url)?;

    match client.status(&value) {
        Ok(status) => {
            cfg.token = Some(value);
            cfg.admin = status.admin;
            if let Some(name) = status.name {
                cfg.device_name = name;
            }
            cfg.save_to(cfg_path)?;
            sp.finish_and_clear();
            ok_badge(&format!(
                "Logged in as {}",
                if status.admin { "admin" } else { "device" }
            ));
            info_kv("Worker", &cfg.worker_url);
            info_kv("PC", &fmt_pc_status(status.pc_online, status.pc_seen));
            info_kv("Config", &cfg_path.display().to_string());
            Ok(())
        }
        Err(token_err) => match client.redeem_invite(&value) {
            Ok(redeemed) => {
                let status = client.status(&redeemed.token).ok();
                let is_admin = status.as_ref().map(|s| s.admin).unwrap_or(redeemed.admin);
                cfg.token = Some(redeemed.token);
                cfg.admin = is_admin;
                if let Some(name) = redeemed.name {
                    cfg.device_name = name;
                }
                cfg.save_to(cfg_path)?;
                sp.finish_and_clear();
                ok_badge("Invite redeemed successfully");
                info_kv("Worker", &cfg.worker_url);
                info_kv("Role", if is_admin { "admin" } else { "device" });
                if let Some(s) = status {
                    info_kv("PC", &fmt_pc_status(s.pc_online, s.pc_seen));
                }
                info_kv("Config", &cfg_path.display().to_string());
                Ok(())
            }
            Err(invite_err) => {
                sp.finish_and_clear();
                bail!(
                    "failed to validate as token ({token_err}) or redeem as invite ({invite_err})"
                );
            }
        },
    }
}

fn cmd_conf(cfg: &mut AppConfig, cfg_path: &Path, pairing_code_arg: Option<&str>) -> Result<bool> {
    let token = require_token(cfg)?;
    let client = WorkerClient::new(&cfg.worker_url)?;

    let needs_registration = !cfg.has_tunnel_config() || cfg.ssh_private_openssh.is_none();
    if needs_registration {
        let sp = make_spinner("Generating keys and registering WireGuard/SSH peer...");
        if cfg.wg_private_b64.is_none() || cfg.wg_public_b64.is_none() {
            let wg = WgKeypair::generate();
            cfg.wg_private_b64 = Some(wg.private_b64);
            cfg.wg_public_b64 = Some(wg.public_b64);
        }
        if cfg.ssh_private_openssh.is_none() || cfg.ssh_public_openssh.is_none() {
            let ssh = SshKeypair::generate(&format!("wolr-{}", cfg.device_name))?;
            cfg.ssh_private_openssh = Some(ssh.private_openssh);
            cfg.ssh_public_openssh = Some(ssh.public_openssh);
        }

        let code = match pairing_code_arg {
            Some(raw) => {
                let (url_opt, parsed) = parse_pairing_input(raw);
                if parsed.is_empty() {
                    sp.finish_and_clear();
                    bail!("invalid pairing code: '{raw}'");
                }
                if let Some(url) = url_opt {
                    cfg.worker_url = url;
                }
                parsed
            }
            None => client.create_pairing_code(&token).inspect_err(|_| {
                sp.finish_and_clear();
            }).context(
                "failed to create pairing code; if not admin, pass one: wolr --conf <code>",
            )?,
        };

        let wg_pub = cfg.wg_public_b64.as_deref().unwrap().to_string();
        let ssh_pub = cfg.ssh_public_openssh.as_deref().unwrap().to_string();
        let resp = client
            .redeem_pairing(&code, &wg_pub, &ssh_pub, &cfg.device_name)
            .inspect_err(|_| sp.finish_and_clear())?;

        cfg.wg_ip = Some(resp.wg_ip.clone());
        cfg.server_wg_pub = resp.server_wg_pub;
        cfg.endpoint_ip = resp.endpoint_ip;
        cfg.endpoint_port = resp.endpoint_port;
        cfg.ssh_user = resp.user;
        cfg.save_to(cfg_path)?;
        sp.finish_and_clear();
        ok_badge(&format!("Peer registered with WireGuard IP {}", resp.wg_ip));
    }

    let summary = cfg.prepare_desktop_env()?;
    ok_badge(&summary);
    info_kv("SSH alias", &style(format!("ssh {PC_ALIAS}")).cyan().to_string());
    Ok(needs_registration)
}

fn ensure_pc_online_and_configured(
    cfg: &mut AppConfig,
    cfg_path: &Path,
    client: &WorkerClient,
    token: &str,
) -> Result<bool> {
    let sp = make_spinner("Checking PC status...");
    let status = client.status(token)?;
    if !status.pc_online {
        sp.set_message("PC offline — sending Wake-on-LAN order...");
        client.wake(token)?;

        let started = Instant::now();
        let mut online = false;
        while started.elapsed() < WAKE_TIMEOUT {
            let secs = started.elapsed().as_secs();
            sp.set_message(format!("Waiting for PC to boot... ({secs}s)"));
            thread::sleep(WAKE_POLL_INTERVAL);
            if let Ok(s) = client.status(token) {
                if s.pc_online {
                    online = true;
                    break;
                }
            }
        }
        sp.finish_and_clear();
        if !online {
            bail!(
                "PC did not respond after {}s. Check with: wolr --status",
                WAKE_TIMEOUT.as_secs()
            );
        }
        ok_badge(&format!("PC online ({}s)", started.elapsed().as_secs()));
    } else {
        sp.finish_and_clear();
    }

    let mut freshly_registered = false;
    if !is_ssh_configured_locally(cfg) {
        println!("{} Configuring local SSH environment...", style("➜").cyan());
        freshly_registered = cmd_conf(cfg, cfg_path, None)?;
    }
    Ok(freshly_registered)
}

fn cmd_files(cfg: &mut AppConfig, cfg_path: &Path) -> Result<()> {
    let token = require_token(cfg)?;
    let client = WorkerClient::new(&cfg.worker_url)?;
    let freshly_registered = if daemon::active_daemon().is_some() {
        false
    } else {
        ensure_pc_online_and_configured(cfg, cfg_path, &client, &token)?
    };

    let info = ensure_background_transport(cfg, cfg_path, &client, &token, freshly_registered)?;
    let _ = client.log_ssh(&token, "files");

    print_remote_access_info(&info, &cfg.ssh_user);
    if open_in_file_manager(&info.sftp_url) {
        ok_badge("Opened remote PC in your file manager");
    }
    Ok(())
}

fn cmd_connect(cfg: &mut AppConfig, cfg_path: &Path) -> Result<()> {
    let token = require_token(cfg)?;
    let client = WorkerClient::new(&cfg.worker_url)?;
    let freshly_registered = if daemon::active_daemon().is_some() {
        false
    } else {
        ensure_pc_online_and_configured(cfg, cfg_path, &client, &token)?
    };

    let info = ensure_background_transport(cfg, cfg_path, &client, &token, freshly_registered)?;
    let _ = client.log_ssh(&token, &format!("ssh {PC_ALIAS}"));

    print_remote_access_info(&info, &cfg.ssh_user);

    println!(
        "{} Connecting over SSH ({})...",
        style("➜").green(),
        style(PC_ALIAS).bold()
    );
    let status = Command::new("ssh")
        .args(&info.ssh_args)
        .status()
        .context("failed to run 'ssh' command")?;

    // Explicit `exit` / Ctrl+D in the remote shell returns a normal exit code (not killed by
    // SIGHUP/terminal close and not SSH transport error 255): tear down the background tunnel.
    let exited_voluntarily = status.code().is_some_and(|code| code != 255);
    if exited_voluntarily && info.background_daemon && daemon::stop_daemon() {
        ok_badge("Background tunnel disconnected (remote PC left running)");
    }

    if !status.success() {
        std::process::exit(status.code().unwrap_or(1));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn ssh_not_configured_without_keys() {
        let cfg = AppConfig::default();
        assert!(!is_ssh_configured_locally(&cfg));
    }

    #[test]
    fn parses_flags_and_subcommands() {
        let c1 = Cli::try_parse_from(["wolr", "--invite"]).unwrap();
        assert_eq!(c1.invite.as_deref(), Some("device"));

        let c2 = Cli::try_parse_from(["wolr", "--login", "abc123"]).unwrap();
        assert_eq!(c2.login.as_deref(), Some("abc123"));

        let c3 = Cli::try_parse_from(["wolr", "wake"]).unwrap();
        assert!(matches!(c3.command, Some(Commands::Wake)));

        let c4 = Cli::try_parse_from(["wolr", "--conf"]).unwrap();
        assert_eq!(c4.conf.as_deref(), Some(""));

        let c5 = Cli::try_parse_from(["wolr", "--conf", "cod99"]).unwrap();
        assert_eq!(c5.conf.as_deref(), Some("cod99"));

        let c6 = Cli::try_parse_from(["wolr"]).unwrap();
        assert!(
            c6.command.is_none()
                && c6.invite.is_none()
                && !c6.wake
                && !c6.status
                && !c6.files
                && !c6.exit
        );

        let c7 = Cli::try_parse_from(["wolr", "--files"]).unwrap();
        assert!(c7.files);

        let c8 = Cli::try_parse_from(["wolr", "files"]).unwrap();
        assert!(matches!(c8.command, Some(Commands::Files)));

        let c9 = Cli::try_parse_from(["wolr", "--exit"]).unwrap();
        assert!(c9.exit);

        let c10 = Cli::try_parse_from(["wolr", "exit"]).unwrap();
        assert!(matches!(c10.command, Some(Commands::Exit)));
    }
}
