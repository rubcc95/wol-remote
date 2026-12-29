//! `wolr` — CLI client for `wol-remote` (Linux and Windows).

mod api;
mod config;
mod keys;
mod qr;

use anyhow::{bail, Context, Result};
use api::WorkerClient;
use clap::{Parser, Subcommand};
use config::{build_admin_links, build_invite_links, parse_pairing_input, AppConfig};
use console::style;
use indicatif::{ProgressBar, ProgressStyle};
use keys::{SshKeypair, WgKeypair};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

const PC_ALIAS: &str = "pc-casa";
const SSH_KEY_NAME: &str = "id_ed25519_vegadeo";
const WAKE_POLL_INTERVAL: Duration = Duration::from_secs(3);
const WAKE_TIMEOUT: Duration = Duration::from_secs(180);

/// Lightweight CLI client to wake, invite, and SSH into your home PC.
///
/// Running with no arguments wakes the PC if offline, configures SSH if missing,
/// and opens `ssh pc-casa` directly.
#[derive(Debug, Parser)]
#[command(
    name = "wolr",
    version,
    about = "Lightweight CLI client for wol-remote (Vegadeo Remote)",
    after_help = "Examples:\n  wolr                         Wake PC (if needed), configure SSH, and connect\n  wolr login <URL> <CODE>      Pair with Worker URL and code/key\n  wolr --login <LINK>          Pair with a full pairing link (or --url <URL>)\n  wolr --invite [NAME]         Generate a one-time invite QR (admin only)\n  wolr --admin                 Show admin access QR and links\n  wolr --wake                  Send Wake-on-LAN request\n  wolr --shutdown              Power off PC over SSH (shutdown -t 0)\n  wolr --conf [CODE]           Configure WireGuard and SSH\n  wolr --status                Show PC and Raspberry Pi status\n  wolr --logs [LIMIT]          Show recent audit logs (admin only)"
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

    /// Show QR and links (web and deep link) with admin access
    #[arg(long)]
    admin: bool,

    /// Send Wake-on-LAN request to the PC
    #[arg(long)]
    wake: bool,

    /// Power off the PC directly over SSH (`shutdown -t 0`)
    #[arg(long)]
    shutdown: bool,

    /// Configure WireGuard, SSH key, and `ssh pc-casa` alias
    #[arg(long, num_args = 0..=1, default_missing_value = "", value_name = "CODE")]
    conf: Option<String>,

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
    /// Show QR and links (web and deep link) with admin access
    Admin,
    /// Send Wake-on-LAN request to the PC
    Wake,
    /// Power off the PC directly over SSH (`shutdown -t 0`)
    Shutdown,
    /// Configure WireGuard, SSH key, and `ssh pc-casa` alias
    Conf {
        /// Optional pairing code (required if not admin)
        pairing_code: Option<String>,
    },
    /// Check PC and Raspberry Pi status on the Worker
    Status,
    /// Show recent audit logs (admin only)
    Logs {
        /// Maximum number of log entries to display
        #[arg(default_value_t = 30)]
        limit: u32,
    },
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
    if cli.admin {
        return cmd_admin_access(&cfg);
    }
    if cli.wake {
        return cmd_wake(&cfg);
    }
    if cli.shutdown {
        return cmd_shutdown(&mut cfg, &cfg_path);
    }
    if let Some(ref code) = cli.conf {
        let code_opt = (!code.is_empty()).then_some(code.as_str());
        return cmd_conf(&mut cfg, &cfg_path, code_opt);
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
        Some(Commands::Admin) => cmd_admin_access(&cfg),
        Some(Commands::Wake) => cmd_wake(&cfg),
        Some(Commands::Shutdown) => cmd_shutdown(&mut cfg, &cfg_path),
        Some(Commands::Conf { pairing_code }) => {
            cmd_conf(&mut cfg, &cfg_path, pairing_code.as_deref())
        }
        Some(Commands::Status) => cmd_status(&cfg),
        Some(Commands::Logs { limit }) => cmd_logs(&cfg, limit),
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

fn cmd_shutdown(cfg: &mut AppConfig, cfg_path: &Path) -> Result<()> {
    if !is_ssh_configured_locally(cfg) {
        println!("{} Configuring local SSH environment...", style("➜").cyan());
        cmd_conf(cfg, cfg_path, None)?;
    }
    let sp = make_spinner(&format!("Sending `shutdown -t 0` to {PC_ALIAS} over SSH..."));
    let output = Command::new("ssh")
        .args([PC_ALIAS, "shutdown -t 0"])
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

fn cmd_admin_access(cfg: &AppConfig) -> Result<()> {
    let token = require_token(cfg)?;
    let sp = make_spinner("Verifying admin access...");
    let client = WorkerClient::new(&cfg.worker_url)?;
    let status = client.status(&token)?;
    sp.finish_and_clear();
    if !status.admin {
        bail!("this session does not have admin permissions");
    }

    let (deep_link, web_url) = build_admin_links(&cfg.worker_url, &token);

    print_header("Admin access");
    println!(
        "  {}",
        style("⚠ Contains your master key: do not share it with third parties.").yellow()
    );
    println!();
    let qr_text = qr::render_terminal_qr(&deep_link)?;
    print!("{qr_text}");
    println!();
    info_kv("Android", &style(&deep_link).green().to_string());
    info_kv("Web", &style(&web_url).cyan().to_string());
    info_kv(
        "CLI",
        &style(format!("wolr login {} {token}", cfg.worker_url))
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

fn cmd_conf(cfg: &mut AppConfig, cfg_path: &Path, pairing_code_arg: Option<&str>) -> Result<()> {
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
    Ok(())
}

fn cmd_connect(cfg: &mut AppConfig, cfg_path: &Path) -> Result<()> {
    let token = require_token(cfg)?;
    let client = WorkerClient::new(&cfg.worker_url)?;

    let sp = make_spinner("Checking PC status...");
    let status = client.status(&token)?;
    if !status.pc_online {
        sp.set_message("PC offline — sending Wake-on-LAN order...");
        client.wake(&token)?;

        let started = Instant::now();
        let mut online = false;
        while started.elapsed() < WAKE_TIMEOUT {
            let secs = started.elapsed().as_secs();
            sp.set_message(format!("Waiting for PC to boot... ({secs}s)"));
            thread::sleep(WAKE_POLL_INTERVAL);
            if let Ok(s) = client.status(&token) {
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

    if !is_ssh_configured_locally(cfg) {
        println!("{} Configuring local SSH environment...", style("➜").cyan());
        cmd_conf(cfg, cfg_path, None)?;
    }

    let _ = client.log_ssh(&token, &format!("ssh {PC_ALIAS}"));

    println!(
        "{} Connecting over SSH ({})...",
        style("➜").green(),
        style(PC_ALIAS).bold()
    );
    let status = Command::new("ssh")
        .arg(PC_ALIAS)
        .status()
        .context("failed to run 'ssh' command")?;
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
        assert!(c6.command.is_none() && c6.invite.is_none() && !c6.wake && !c6.status);
    }
}
