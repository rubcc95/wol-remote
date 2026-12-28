//! `wolr` — Cliente ligero de terminal para `wol-remote` (Linux y Windows).

mod qr;

use anyhow::{bail, Context, Result};
use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};
use wol_core::config::{build_invite_links, parse_pairing_input};
use wol_core::{AppConfig, SshKeypair, WgKeypair, WorkerClient};

const PC_ALIAS: &str = "pc-casa";
const SSH_KEY_NAME: &str = "id_ed25519_vegadeo";
const WAKE_POLL_INTERVAL: Duration = Duration::from_secs(3);
const WAKE_TIMEOUT: Duration = Duration::from_secs(180);

fn main() {
    if let Err(err) = run() {
        eprintln!("Error: {err:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let cfg_path = AppConfig::default_path();
    let mut cfg = AppConfig::load_from(&cfg_path)?;

    if args.is_empty() {
        return cmd_connect(&mut cfg, &cfg_path);
    }

    match args[0].as_str() {
        "--invite" | "invite" | "--invitar" | "invitar" => cmd_invite(&cfg),
        "--login" | "login" => {
            let input = args
                .get(1)
                .ok_or_else(|| anyhow::anyhow!("uso: wolr --login <CLAVE_O_INVITACION_O_URL> [worker_url]"))?;
            let worker_url_override = args.get(2).map(String::as_str);
            cmd_login(&mut cfg, &cfg_path, input, worker_url_override)
        }
        "--wake" | "wake" | "--encender" | "encender" => cmd_wake(&cfg),
        "--conf" | "conf" => {
            let pairing_code = args.get(1).map(String::as_str);
            cmd_conf(&mut cfg, &cfg_path, pairing_code)
        }
        "--status" | "status" | "--estado" | "estado" => cmd_status(&cfg),
        "--help" | "-h" | "help" => {
            print_help();
            Ok(())
        }
        other => {
            print_help();
            bail!("argumento desconocido: {other}");
        }
    }
}

fn print_help() {
    println!(
        "wolr — cliente CLI minimalista para wol-remote

USO:
  wolr                              Enciende el PC si está apagado, prepara SSH si falta y abre `ssh {PC_ALIAS}`
  wolr --login <CLAVE|LINK> [url]   Vincula/inicia sesión con clave admin, código de invitación o URL
  wolr --invite                     Genera una invitación de un solo uso y muestra su QR en terminal
  wolr --wake                       Envía la orden Wake-on-LAN al PC
  wolr --conf [codigo_vincular]     Configura WireGuard, clave SSH y alias `ssh {PC_ALIAS}`
  wolr --status                     Consulta el estado del PC en el Worker
  wolr --help                       Muestra esta ayuda

ALIAS ACEPTADOS:
  invite / --invitar / invitar
  login
  wake / --encender / encender
  conf
  status / --estado / estado
  -h / help"
    );
}

fn require_token(cfg: &AppConfig) -> Result<String> {
    cfg.token
        .clone()
        .ok_or_else(|| anyhow::anyhow!("no hay sesión iniciada. Ejecuta: wolr --login <CLAVE_O_INVITACION>"))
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

fn cmd_status(cfg: &AppConfig) -> Result<()> {
    let token = require_token(cfg)?;
    let client = WorkerClient::new(&cfg.worker_url)?;
    let e = client.estado(&token)?;
    println!("Worker:     {}", cfg.worker_url);
    println!(
        "PC online:  {}{}",
        if e.pc_online { "sí" } else { "no" },
        e.pc_visto
            .map(|s| format!(" (último latido hace {s} s)"))
            .unwrap_or_default()
    );
    println!(
        "Raspberry:  {}",
        match e.visto {
            Some(s) => format!("activa hace {s} s (orden recogida: {})", if e.recogida { "sí" } else { "no" }),
            None => "sin latido registrado".to_string(),
        }
    );
    println!("Admin:      {}", if e.admin { "sí" } else { "no" });
    if let Some(ip) = e.ip {
        println!("IP casa:    {ip}");
    }
    Ok(())
}

fn cmd_wake(cfg: &AppConfig) -> Result<()> {
    let token = require_token(cfg)?;
    let client = WorkerClient::new(&cfg.worker_url)?;
    client.wake(&token)?;
    println!("Orden de encendido enviada a {}.", cfg.worker_url);
    Ok(())
}

fn cmd_invite(cfg: &AppConfig) -> Result<()> {
    let token = require_token(cfg)?;
    let client = WorkerClient::new(&cfg.worker_url)?;
    let codigo = client.crear_invitacion(&token).context(
        "no se pudo crear la invitación (requiere una clave de administrador)",
    )?;
    let (deep_link, web_url) = build_invite_links(&cfg.worker_url, &codigo);

    let qr_text = qr::render_terminal_qr(&web_url)?;
    print!("{qr_text}");
    println!();
    println!("Web (iOS/navegador): {web_url}");
    println!("Android (deep link): {deep_link}");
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

    let client = WorkerClient::new(&cfg.worker_url)?;

    // 1) Intentar primero como clave/token directo (admin o dispositivo ya vinculado).
    match client.estado(&value) {
        Ok(estado) => {
            cfg.token = Some(value);
            cfg.admin = estado.admin;
            cfg.save_to(cfg_path)?;
            println!(
                "Sesión iniciada ({}) en {}",
                if estado.admin { "admin" } else { "dispositivo" },
                cfg.worker_url
            );
            println!("PC online: {}", if estado.pc_online { "sí" } else { "no" });
            println!("Configuración guardada en {}", cfg_path.display());
            return Ok(());
        }
        Err(token_err) => {
            // 2) Si no es un token válido, intentar canjear como código de invitación de un solo uso.
            match client.canjear_invitacion(&value) {
                Ok(new_token) => {
                    let estado = client.estado(&new_token).ok();
                    let is_admin = estado.as_ref().map(|e| e.admin).unwrap_or(false);
                    cfg.token = Some(new_token);
                    cfg.admin = is_admin;
                    cfg.save_to(cfg_path)?;
                    println!("Invitación canjeada correctamente en {}", cfg.worker_url);
                    println!(
                        "Rol: {} | Config: {}",
                        if is_admin { "admin" } else { "dispositivo" },
                        cfg_path.display()
                    );
                    if let Some(e) = estado {
                        println!("PC online: {}", if e.pc_online { "sí" } else { "no" });
                    }
                    return Ok(());
                }
                Err(invite_err) => {
                    bail!(
                        "no se pudo validar como token ({token_err}) ni canjear como invitación ({invite_err})"
                    );
                }
            }
        }
    }
}

fn cmd_conf(cfg: &mut AppConfig, cfg_path: &Path, pairing_code_arg: Option<&str>) -> Result<()> {
    let token = require_token(cfg)?;
    let client = WorkerClient::new(&cfg.worker_url)?;

    let needs_registration = !cfg.has_tunnel_config() || cfg.ssh_private_openssh.is_none();
    if needs_registration {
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
                    bail!("código de vinculación no válido: '{raw}'");
                }
                if let Some(url) = url_opt {
                    cfg.worker_url = url;
                }
                parsed
            }
            None => client.crear_codigo_vincular(&token).context(
                "no se pudo generar un código de vinculación SSH/WireGuard; si no eres admin, pasa el código: wolr --conf <codigo>",
            )?,
        };

        let wg_pub = cfg.wg_public_b64.as_deref().unwrap().to_string();
        let ssh_pub = cfg.ssh_public_openssh.as_deref().unwrap().to_string();
        let resp = client.canjear_vincular(&codigo, &wg_pub, &ssh_pub, &cfg.device_name)?;

        cfg.wg_ip = Some(resp.ip_wg.clone());
        cfg.server_wg_pub = resp.server_wg_pub;
        cfg.endpoint_ip = resp.endpoint_ip;
        cfg.endpoint_port = resp.endpoint_port;
        cfg.ssh_user = resp.usuario;
        cfg.save_to(cfg_path)?;
        println!("Peer registrado con IP WireGuard {}", resp.ip_wg);
    }

    let summary = cfg.prepare_desktop_env()?;
    println!("{summary}");
    println!("Alias SSH listo: ssh {PC_ALIAS}");
    Ok(())
}

fn cmd_connect(cfg: &mut AppConfig, cfg_path: &Path) -> Result<()> {
    let token = require_token(cfg)?;
    let client = WorkerClient::new(&cfg.worker_url)?;

    let estado = client.estado(&token)?;
    if !estado.pc_online {
        println!("PC apagado. Enviando orden Wake-on-LAN...");
        client.wake(&token)?;
        print!("Esperando a que el PC arranque");
        let _ = io::stdout().flush();

        let started = Instant::now();
        let mut online = false;
        while started.elapsed() < WAKE_TIMEOUT {
            thread::sleep(WAKE_POLL_INTERVAL);
            match client.estado(&token) {
                Ok(e) if e.pc_online => {
                    online = true;
                    break;
                }
                Ok(_) | Err(_) => {
                    print!(".");
                    let _ = io::stdout().flush();
                }
            }
        }
        println!();
        if !online {
            bail!(
                "el PC no respondió después de {} s. Comprueba con: wolr --status",
                WAKE_TIMEOUT.as_secs()
            );
        }
        println!("PC en línea ({} s).", started.elapsed().as_secs());
    }

    if !is_ssh_configured_locally(cfg) {
        println!("Configurando entorno SSH local...");
        cmd_conf(cfg, cfg_path, None)?;
    }

    println!("Conectando por SSH ({PC_ALIAS})...");
    let status = Command::new("ssh")
        .arg(PC_ALIAS)
        .status()
        .context("no se pudo ejecutar el comando 'ssh'")?;
    if !status.success() {
        let code = status.code().unwrap_or(1);
        std::process::exit(code);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_not_configured_without_keys() {
        let cfg = AppConfig::default();
        assert!(!is_ssh_configured_locally(&cfg));
    }
}
