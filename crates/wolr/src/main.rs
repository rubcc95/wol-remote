//! `wolr` — Cliente CLI para `wol-remote` (Linux y Windows).

mod qr;

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use console::style;
use indicatif::{ProgressBar, ProgressStyle};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};
use wol_core::config::{build_admin_links, build_invite_links, parse_pairing_input};
use wol_core::{AppConfig, SshKeypair, WgKeypair, WorkerClient};

const PC_ALIAS: &str = "pc-casa";
const SSH_KEY_NAME: &str = "id_ed25519_vegadeo";
const WAKE_POLL_INTERVAL: Duration = Duration::from_secs(3);
const WAKE_TIMEOUT: Duration = Duration::from_secs(180);

/// Cliente CLI ligero para encender, invitar y conectar por SSH a tu PC de casa.
///
/// Ejecutado sin argumentos: enciende el PC si está apagado, prepara SSH si falta
/// y abre `ssh pc-casa` directamente.
#[derive(Debug, Parser)]
#[command(
    name = "wolr",
    version,
    about = "Cliente CLI ligero para wol-remote (Vegadeo Remote)",
    after_help = "Ejemplos:\n  wolr                         Enciende el PC (si hace falta), configura SSH y conecta\n  wolr --login <CLAVE|LINK>    Vincula como admin o invitado\n  wolr --invite                Genera un QR de invitación (solo admin)\n  wolr --admin                 Muestra QR y enlaces de acceso admin\n  wolr --wake                  Envía orden Wake-on-LAN\n  wolr --shutdown              Apaga el PC por SSH (shutdown -t 0)\n  wolr --conf [CODIGO]         Configura WireGuard y SSH\n  wolr --status                Muestra el estado del PC y la Raspberry"
)]
struct Cli {
    /// Vincula/inicia sesión con clave admin, código de invitación o URL
    #[arg(long, value_name = "CLAVE|LINK")]
    login: Option<String>,

    /// URL del Worker (opcional junto a --login)
    #[arg(long = "url", value_name = "WORKER_URL")]
    worker_url: Option<String>,

    /// Genera una invitación de un solo uso y muestra su QR en terminal (solo admin)
    #[arg(long, alias = "invitar")]
    invite: bool,

    /// Muestra QR y enlaces (web y deep link) con acceso de administrador
    #[arg(long, alias = "acceso-admin")]
    admin: bool,

    /// Envía la orden Wake-on-LAN al PC
    #[arg(long, alias = "encender")]
    wake: bool,

    /// Apaga el PC directamente por SSH (`shutdown -t 0`)
    #[arg(long, alias = "apagar")]
    shutdown: bool,

    /// Configura WireGuard, clave SSH y alias `ssh pc-casa`
    #[arg(long, num_args = 0..=1, default_missing_value = "", value_name = "CODIGO")]
    conf: Option<String>,

    /// Consulta el estado del PC y de la Raspberry en el Worker
    #[arg(long, alias = "estado")]
    status: bool,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Vincula/inicia sesión con clave admin, código de invitación o URL
    Login {
        /// Clave maestra, código de invitación o enlace
        input: String,
        /// URL alternativa del Worker
        worker_url: Option<String>,
    },
    /// Genera una invitación de un solo uso y muestra su QR en terminal
    #[command(alias = "invitar")]
    Invite,
    /// Muestra QR y enlaces (web y deep link) con acceso de administrador
    #[command(alias = "acceso-admin")]
    Admin,
    /// Envía la orden Wake-on-LAN al PC
    #[command(alias = "encender")]
    Wake,
    /// Apaga el PC directamente por SSH (`shutdown -t 0`)
    #[command(alias = "apagar")]
    Shutdown,
    /// Configura WireGuard, clave SSH y alias `ssh pc-casa`
    Conf {
        /// Código de vinculación opcional (si no eres admin)
        pairing_code: Option<String>,
    },
    /// Consulta el estado del PC y de la Raspberry en el Worker
    #[command(alias = "estado")]
    Status,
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
    if cli.invite {
        return cmd_invite(&cfg);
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

    match cli.command {
        Some(Commands::Login { input, worker_url }) => {
            cmd_login(&mut cfg, &cfg_path, &input, worker_url.as_deref())
        }
        Some(Commands::Invite) => cmd_invite(&cfg),
        Some(Commands::Admin) => cmd_admin_access(&cfg),
        Some(Commands::Wake) => cmd_wake(&cfg),
        Some(Commands::Shutdown) => cmd_shutdown(&mut cfg, &cfg_path),
        Some(Commands::Conf { pairing_code }) => {
            cmd_conf(&mut cfg, &cfg_path, pairing_code.as_deref())
        }
        Some(Commands::Status) => cmd_status(&cfg),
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
        anyhow::anyhow!("no hay sesión iniciada. Ejecuta: wolr --login <CLAVE|LINK>")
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
            style(format!("(último latido hace {s} s)")).dim()
        ),
        None => base,
    }
}

fn cmd_status(cfg: &AppConfig) -> Result<()> {
    let token = require_token(cfg)?;
    let sp = make_spinner("Consultando estado en el Worker...");
    let client = WorkerClient::new(&cfg.worker_url)?;
    let e = client.estado(&token)?;
    sp.finish_and_clear();

    print_header("Estado");
    info_kv("Worker", &cfg.worker_url);
    info_kv("PC", &fmt_pc_status(e.pc_online, e.pc_visto));
    let pi_str = match e.visto {
        Some(s) => format!(
            "{} {}",
            style("● activa").green(),
            style(format!(
                "(hace {s} s · orden recogida: {})",
                if e.recogida { "sí" } else { "no" }
            ))
            .dim()
        ),
        None => style("○ sin latido registrado").yellow().to_string(),
    };
    info_kv("Raspberry", &pi_str);
    let role = if e.admin {
        style("admin").cyan().to_string()
    } else {
        "dispositivo".to_string()
    };
    info_kv("Rol", &role);
    if let Some(ip) = e.ip {
        info_kv("IP casa", &ip);
    }
    Ok(())
}

fn cmd_wake(cfg: &AppConfig) -> Result<()> {
    let token = require_token(cfg)?;
    let sp = make_spinner("Enviando orden Wake-on-LAN...");
    let client = WorkerClient::new(&cfg.worker_url)?;
    client.wake(&token)?;
    sp.finish_and_clear();
    ok_badge(&format!("Orden de encendido enviada a {}", cfg.worker_url));
    Ok(())
}

fn cmd_shutdown(cfg: &mut AppConfig, cfg_path: &Path) -> Result<()> {
    if !is_ssh_configured_locally(cfg) {
        println!("{} Configurando entorno SSH local...", style("➜").cyan());
        cmd_conf(cfg, cfg_path, None)?;
    }
    let sp = make_spinner(&format!("Enviando `shutdown -t 0` a {PC_ALIAS} por SSH..."));
    let output = Command::new("ssh")
        .args([PC_ALIAS, "shutdown -t 0"])
        .output()
        .context("no se pudo ejecutar el comando 'ssh'")?;
    sp.finish_and_clear();
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let msg = stderr.trim();
        if msg.is_empty() {
            bail!("el comando SSH de apagado falló (código {:?})", output.status.code());
        }
        bail!("el comando SSH de apagado falló: {msg}");
    }
    ok_badge(&format!("Orden de apagado enviada por SSH a {PC_ALIAS}"));
    Ok(())
}

fn cmd_invite(cfg: &AppConfig) -> Result<()> {
    let token = require_token(cfg)?;
    let sp = make_spinner("Generando código de invitación...");
    let client = WorkerClient::new(&cfg.worker_url)?;
    let codigo = client
        .crear_invitacion(&token)
        .context("no se pudo crear la invitación (requiere clave de administrador)")?;
    sp.finish_and_clear();

    let (deep_link, web_url) = build_invite_links(&cfg.worker_url, &codigo);

    print_header("Invitación de un solo uso");
    println!();
    let qr_text = qr::render_terminal_qr(&deep_link)?;
    print!("{qr_text}");
    println!();
    info_kv("Web (iOS)", &style(&web_url).cyan().to_string());
    info_kv("Android", &style(&deep_link).green().to_string());
    Ok(())
}

fn cmd_admin_access(cfg: &AppConfig) -> Result<()> {
    let token = require_token(cfg)?;
    let sp = make_spinner("Verificando acceso de administrador...");
    let client = WorkerClient::new(&cfg.worker_url)?;
    let estado = client.estado(&token)?;
    sp.finish_and_clear();
    if !estado.admin {
        bail!("esta sesión no tiene permisos de administrador");
    }

    let (deep_link, web_url) = build_admin_links(&token);

    print_header("Acceso de administrador");
    println!(
        "  {}",
        style("⚠ Contiene tu clave maestra: no lo compartas con terceros.").yellow()
    );
    println!();
    let qr_text = qr::render_terminal_qr(&deep_link)?;
    print!("{qr_text}");
    println!();
    info_kv("Web (iOS)", &style(&web_url).cyan().to_string());
    info_kv("Android", &style(&deep_link).green().to_string());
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
        bail!("no se encontró un código o clave válida en '{raw_input}'");
    }
    if let Some(url) = url_opt {
        cfg.worker_url = url;
    }
    if let Some(url) = worker_url_override {
        cfg.worker_url = url.trim_end_matches('/').to_string();
    }

    let sp = make_spinner("Validando credenciales...");
    let client = WorkerClient::new(&cfg.worker_url)?;

    match client.estado(&value) {
        Ok(estado) => {
            cfg.token = Some(value);
            cfg.admin = estado.admin;
            cfg.save_to(cfg_path)?;
            sp.finish_and_clear();
            ok_badge(&format!(
                "Sesión iniciada como {}",
                if estado.admin { "admin" } else { "dispositivo" }
            ));
            info_kv("Worker", &cfg.worker_url);
            info_kv("PC", &fmt_pc_status(estado.pc_online, estado.pc_visto));
            info_kv("Config", &cfg_path.display().to_string());
            Ok(())
        }
        Err(token_err) => match client.canjear_invitacion(&value) {
            Ok(new_token) => {
                let estado = client.estado(&new_token).ok();
                let is_admin = estado.as_ref().map(|e| e.admin).unwrap_or(false);
                cfg.token = Some(new_token);
                cfg.admin = is_admin;
                cfg.save_to(cfg_path)?;
                sp.finish_and_clear();
                ok_badge("Invitación canjeada correctamente");
                info_kv("Worker", &cfg.worker_url);
                info_kv("Rol", if is_admin { "admin" } else { "dispositivo" });
                if let Some(e) = estado {
                    info_kv("PC", &fmt_pc_status(e.pc_online, e.pc_visto));
                }
                info_kv("Config", &cfg_path.display().to_string());
                Ok(())
            }
            Err(invite_err) => {
                sp.finish_and_clear();
                bail!(
                    "no se pudo validar como token ({token_err}) ni canjear como invitación ({invite_err})"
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
        let sp = make_spinner("Generando claves y registrando peer WireGuard/SSH...");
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

        let codigo = match pairing_code_arg {
            Some(raw) => {
                let (url_opt, parsed) = parse_pairing_input(raw);
                if parsed.is_empty() {
                    sp.finish_and_clear();
                    bail!("código de vinculación no válido: '{raw}'");
                }
                if let Some(url) = url_opt {
                    cfg.worker_url = url;
                }
                parsed
            }
            None => client.crear_codigo_vincular(&token).inspect_err(|_| {
                sp.finish_and_clear();
            }).context(
                "no se pudo generar código de vinculación; si no eres admin, pasa el código: wolr --conf <codigo>",
            )?,
        };

        let wg_pub = cfg.wg_public_b64.as_deref().unwrap().to_string();
        let ssh_pub = cfg.ssh_public_openssh.as_deref().unwrap().to_string();
        let resp = client
            .canjear_vincular(&codigo, &wg_pub, &ssh_pub, &cfg.device_name)
            .inspect_err(|_| sp.finish_and_clear())?;

        cfg.wg_ip = Some(resp.ip_wg.clone());
        cfg.server_wg_pub = resp.server_wg_pub;
        cfg.endpoint_ip = resp.endpoint_ip;
        cfg.endpoint_port = resp.endpoint_port;
        cfg.ssh_user = resp.usuario;
        cfg.save_to(cfg_path)?;
        sp.finish_and_clear();
        ok_badge(&format!("Peer registrado con IP WireGuard {}", resp.ip_wg));
    }

    let summary = cfg.prepare_desktop_env()?;
    ok_badge(&summary);
    info_kv("Alias SSH", &style(format!("ssh {PC_ALIAS}")).cyan().to_string());
    Ok(())
}

fn cmd_connect(cfg: &mut AppConfig, cfg_path: &Path) -> Result<()> {
    let token = require_token(cfg)?;
    let client = WorkerClient::new(&cfg.worker_url)?;

    let sp = make_spinner("Comprobando estado del PC...");
    let estado = client.estado(&token)?;
    if !estado.pc_online {
        sp.set_message("PC apagado — enviando orden Wake-on-LAN...");
        client.wake(&token)?;

        let started = Instant::now();
        let mut online = false;
        while started.elapsed() < WAKE_TIMEOUT {
            let secs = started.elapsed().as_secs();
            sp.set_message(format!("Esperando a que el PC arranque... ({secs} s)"));
            thread::sleep(WAKE_POLL_INTERVAL);
            if let Ok(e) = client.estado(&token) {
                if e.pc_online {
                    online = true;
                    break;
                }
            }
        }
        sp.finish_and_clear();
        if !online {
            bail!(
                "el PC no respondió después de {} s. Comprueba con: wolr --status",
                WAKE_TIMEOUT.as_secs()
            );
        }
        ok_badge(&format!("PC en línea ({} s)", started.elapsed().as_secs()));
    } else {
        sp.finish_and_clear();
    }

    if !is_ssh_configured_locally(cfg) {
        println!("{} Configurando entorno SSH local...", style("➜").cyan());
        cmd_conf(cfg, cfg_path, None)?;
    }

    println!(
        "{} Conectando por SSH ({})...",
        style("➜").green(),
        style(PC_ALIAS).bold()
    );
    let status = Command::new("ssh")
        .arg(PC_ALIAS)
        .status()
        .context("no se pudo ejecutar el comando 'ssh'")?;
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
        assert!(c1.invite);

        let c2 = Cli::try_parse_from(["wolr", "--login", "abc123"]).unwrap();
        assert_eq!(c2.login.as_deref(), Some("abc123"));

        let c3 = Cli::try_parse_from(["wolr", "wake"]).unwrap();
        assert!(matches!(c3.command, Some(Commands::Wake)));

        let c4 = Cli::try_parse_from(["wolr", "--conf"]).unwrap();
        assert_eq!(c4.conf.as_deref(), Some(""));

        let c5 = Cli::try_parse_from(["wolr", "--conf", "cod99"]).unwrap();
        assert_eq!(c5.conf.as_deref(), Some("cod99"));

        let c6 = Cli::try_parse_from(["wolr"]).unwrap();
        assert!(c6.command.is_none() && !c6.invite && !c6.wake && !c6.status);
    }
}
