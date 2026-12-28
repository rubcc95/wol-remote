//! Cliente multiplataforma `wol-remote` (CLI + flujo de vinculación deep-link + boringtun + vt100).

use anyhow::{bail, Result};
use std::env;
use wol_core::config::parse_pairing_input;
use wol_core::{AppConfig, SshKeypair, TunnelSession, WgKeypair, WorkerClient};

fn main() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    #[cfg(feature = "rune-ui")]
    if args.is_empty() {
        wol_app::ui::start();
        return Ok(());
    }
    let cmd = args.first().map(String::as_str).unwrap_or("ayuda");
    let cfg_path = AppConfig::default_path();
    let mut cfg = AppConfig::load_from(&cfg_path)?;

    match cmd {
        "estado" => {
            let token = require_token(&cfg)?;
            let client = WorkerClient::new(&cfg.worker_url)?;
            let e = client.estado(&token)?;
            println!("Worker: {}", cfg.worker_url);
            println!("Escuchando: {:?} s (orden recogida: {})", e.visto, e.recogida);
            println!("PC online (servidor): {} ({:?} s)", e.pc_online, e.pc_visto);
            println!("Admin: {}", e.admin);
            if let Some(ip) = e.ip {
                println!("IP casa: {ip}");
            }
        }
        "wake" | "encender" => {
            let token = require_token(&cfg)?;
            let client = WorkerClient::new(&cfg.worker_url)?;
            client.wake(&token)?;
            println!("Orden de encendido enviada.");
        }
        "login" => {
            let token = args
                .get(1)
                .ok_or_else(|| anyhow::anyhow!("uso: wol-app login <CLAVE_O_TOKEN> [url]"))?;
            cfg.token = Some(token.clone());
            if let Some(url) = args.get(2) {
                cfg.worker_url = url.clone();
            }
            cfg.save_to(&cfg_path)?;
            println!("Configuración guardada en {}", cfg_path.display());
        }
        "invitar" => {
            let token = require_token(&cfg)?;
            let client = WorkerClient::new(&cfg.worker_url)?;
            let codigo = client.crear_invitacion(&token)?;
            let base = cfg.worker_url.trim_end_matches('/');
            println!("Web:       {base}/#invitar={codigo}");
            println!("Deep link: wolremote://vincular?url={base}&codigo={codigo}");
        }
        "invitar-ssh" => {
            let token = require_token(&cfg)?;
            let client = WorkerClient::new(&cfg.worker_url)?;
            let codigo = client.crear_codigo_vincular(&token)?;
            let base = cfg.worker_url.trim_end_matches('/');
            println!("Script:    curl -fsSL {base}/vincular.sh | bash -s -- {codigo}");
            println!("Deep link: wolremote://vincular?url={base}&codigo={codigo}");
        }
        "vincular" => {
            let raw_input = args
                .get(1)
                .ok_or_else(|| anyhow::anyhow!("uso: wol-app vincular <CODIGO_O_DEEP_LINK> [nombre]"))?;
            let (url_opt, codigo) = parse_pairing_input(raw_input);
            if codigo.is_empty() {
                bail!("no se encontró un código válido en '{raw_input}'");
            }
            if let Some(url) = url_opt {
                cfg.worker_url = url;
            }
            let nombre = args
                .get(2)
                .cloned()
                .unwrap_or_else(|| cfg.device_name.clone());

            let wg = WgKeypair::generate();
            let ssh = SshKeypair::generate(&format!("wol-remote-{nombre}"))?;
            let client = WorkerClient::new(&cfg.worker_url)?;
            let resp = client.canjear_vincular(&codigo, &wg.public_b64, &ssh.public_openssh, &nombre)?;

            cfg.device_name = nombre;
            cfg.wg_private_b64 = Some(wg.private_b64);
            cfg.wg_public_b64 = Some(wg.public_b64);
            cfg.wg_ip = Some(resp.ip_wg.clone());
            cfg.server_wg_pub = resp.server_wg_pub;
            cfg.endpoint_ip = resp.endpoint_ip;
            cfg.endpoint_port = resp.endpoint_port;
            cfg.ssh_user = resp.usuario;
            cfg.ssh_private_openssh = Some(ssh.private_openssh);
            cfg.ssh_public_openssh = Some(ssh.public_openssh);
            cfg.save_to(&cfg_path)?;

            println!("Vinculado correctamente con IP WireGuard {}", resp.ip_wg);
            println!("Guardado en {}", cfg_path.display());
            if let Some(conf) = cfg.render_wg_conf() {
                let wg_path = cfg_path.parent().unwrap().join("wg0.conf");
                std::fs::write(&wg_path, conf)?;
                println!("Perfil WireGuard escrito en {}", wg_path.display());
            }
        }
        "wg-conf" => match cfg.render_wg_conf() {
            Some(conf) => print!("{conf}"),
            None => bail!("este dispositivo aún no está vinculado por WireGuard"),
        },
        "test-tunnel" => {
            let priv_k = cfg
                .wg_private_b64
                .as_deref()
                .ok_or_else(|| anyhow::anyhow!("falta wg_private_b64 en la config"))?;
            let srv_pub = cfg
                .server_wg_pub
                .as_deref()
                .ok_or_else(|| anyhow::anyhow!("falta server_wg_pub en la config"))?;
            let mut sess = TunnelSession::new(priv_k, srv_pub)?;
            let pkt = sess
                .initiate_handshake()
                .ok_or_else(|| anyhow::anyhow!("boringtun no generó paquete de handshake"))?;
            println!("Handshake WireGuard generado con boringtun: {} bytes", pkt.len());
        }
        _ => {
            println!("wol-app — cliente multiplataforma wol-remote (boringtun + vt100)");
            println!("Comandos:");
            println!("  login <CLAVE> [url]                Guarda la clave y URL del Worker");
            println!("  estado                             Consulta estado (PC online, admin, IP)");
            println!("  wake                               Envía orden de encendido");
            println!("  invitar                            Genera enlace web y deep link (admin)");
            println!("  invitar-ssh                        Genera comando SSH/WG y deep link (admin)");
            println!("  vincular <CODIGO|LINK> [nombre]    Canjea código generando claves WG+SSH locales");
            println!("  wg-conf                            Muestra el perfil wg0.conf");
            println!("  test-tunnel                        Prueba el handshake userspace con boringtun");
        }
    }

    Ok(())
}

fn require_token(cfg: &AppConfig) -> Result<String> {
    cfg.token
        .clone()
        .ok_or_else(|| anyhow::anyhow!("no hay clave guardada. Ejecuta: wol-app login <CLAVE>"))
}
