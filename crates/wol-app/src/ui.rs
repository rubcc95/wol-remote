//! Interfaz gráfica nativa **Vegadeo Remote** con Rune (`anomalyco/rune`).
//!
//! - Linux y Windows: sin terminal. Botón de un clic **Preparar entorno**, botón **Encender**,
//!   y (si eres admin) **Crear invitación** mostrando QR en pantalla + guardar QR en PNG +
//!   ambos enlaces (deep link para Android y URL web para iOS/navegador).
//! - Android: botón **Encender**, y (si eres admin) **Crear invitación** mostrando QR en pantalla
//!   + ambos enlaces (deep link y URL web).

use crate::qr;
use rune::tok::{self, motion, type_};
use rune::{col, el, row, text, text_input, App, AppSpec, Color, Cx, El, TextEdit};
use wol_core::config::{build_invite_links, parse_pairing_input};
use wol_core::{AppConfig, SshKeypair, WgKeypair, WorkerClient};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pantalla {
    Vincular,
    Panel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QrTarget {
    WebUrl,
    DeepLink,
}

pub struct State {
    cfg: AppConfig,
    pantalla: Pantalla,
    admin: bool,
    escuchando: bool,
    pc_online: bool,
    tunnel_prepared: bool,
    mensaje: String,
    input_codigo: TextEdit,
    invite_deep_link: String,
    invite_web_url: String,
    qr_target: QrTarget,
    qr_matrix: Vec<Vec<bool>>,
}

impl Default for State {
    fn default() -> Self {
        let cfg = AppConfig::load_from(&AppConfig::default_path()).unwrap_or_default();
        let vinculado = cfg.token.is_some();
        Self {
            cfg,
            pantalla: if vinculado {
                Pantalla::Panel
            } else {
                Pantalla::Vincular
            },
            admin: false,
            escuchando: false,
            pc_online: false,
            tunnel_prepared: false,
            mensaje: String::new(),
            input_codigo: TextEdit::new(""),
            invite_deep_link: String::new(),
            invite_web_url: String::new(),
            qr_target: QrTarget::WebUrl,
            qr_matrix: Vec::new(),
        }
    }
}

impl State {
    fn actualizar_estado(&mut self) {
        let Some(token) = self.cfg.token.clone() else {
            return;
        };
        match WorkerClient::new(&self.cfg.worker_url).and_then(|c| c.estado(&token)) {
            Ok(e) => {
                self.escuchando = e.visto.map(|v| v <= 90).unwrap_or(false);
                self.pc_online = e.pc_online;
                self.admin = e.admin;
                if e.pc_online {
                    self.mensaje = "PC en línea.".to_string();
                    #[cfg(not(target_os = "android"))]
                    if !self.tunnel_prepared {
                        if let Ok(res) = self.cfg.prepare_desktop_env() {
                            self.tunnel_prepared = true;
                            self.mensaje = format!("PC en línea.\n{res}");
                        }
                    }
                } else if e.recogida {
                    self.mensaje = "El PC está encendiendo.".to_string();
                } else if self.escuchando {
                    self.mensaje = "Listo para encender.".to_string();
                }
            }
            Err(err) => {
                self.mensaje = format!("Sin conexión: {err}");
            }
        }
    }

    fn encender(&mut self) {
        let Some(token) = self.cfg.token.clone() else {
            return;
        };
        match WorkerClient::new(&self.cfg.worker_url).and_then(|c| c.wake(&token)) {
            Ok(()) => {
                self.mensaje = "Orden enviada. Esperando respuesta…".to_string();
            }
            Err(err) => {
                self.mensaje = format!("Error al encender: {err}");
            }
        }
    }

    fn apagar(&mut self) {
        #[cfg(feature = "ssh")]
        if let Some(priv_key) = self.cfg.ssh_private_openssh.clone() {
            let user = self.cfg.ssh_user.clone();
            let host = wol_core::config::DEFAULT_SERVER_WG_IP.to_string();
            let res = tokio::runtime::Runtime::new()
                .map_err(anyhow::Error::from)
                .and_then(|rt| {
                    rt.block_on(wol_core::ssh::SshSession::exec_command(
                        &host,
                        22,
                        &user,
                        &priv_key,
                        "shutdown -t 0",
                    ))
                });
            match res {
                Ok(()) => {
                    self.mensaje = "Comando enviado por SSH: shutdown -t 0".to_string();
                }
                Err(err) => {
                    self.mensaje = format!("Error apagando por SSH: {err}");
                }
            }
            return;
        }

        #[cfg(not(target_os = "android"))]
        {
            let target = format!("{}@{}", self.cfg.ssh_user, wol_core::config::DEFAULT_SERVER_WG_IP);
            match std::process::Command::new("ssh")
                .args([target.as_str(), "shutdown -t 0"])
                .status()
            {
                Ok(st) if st.success() => {
                    self.mensaje = "Comando enviado por SSH: shutdown -t 0".to_string();
                }
                Ok(st) => {
                    self.mensaje = format!("ssh terminó con estado {st}");
                }
                Err(err) => {
                    self.mensaje = format!("Error ejecutando ssh: {err}");
                }
            }
            return;
        }

        #[cfg(target_os = "android")]
        {
            self.mensaje = "Falta la clave SSH para apagar el PC.".to_string();
        }
    }

    fn vincular(&mut self) {
        let raw = self.input_codigo.text.trim().to_string();
        if raw.is_empty() {
            self.mensaje = "Introduce un código, enlace o clave.".to_string();
            return;
        }
        let (url_opt, codigo) = parse_pairing_input(&raw);
        if let Some(url) = url_opt {
            self.cfg.worker_url = url;
        }

        // Intento 1: canje como invitación web/móvil de un solo uso (/canjear).
        if let Ok(client) = WorkerClient::new(&self.cfg.worker_url) {
            if let Ok(clave) = client.canjear_invitacion(&codigo) {
                self.cfg.token = Some(clave);
                let _ = self.cfg.save_to(&AppConfig::default_path());
                self.mensaje = "Dispositivo vinculado.".to_string();
                self.pantalla = Pantalla::Panel;
                self.actualizar_estado();
                return;
            }
        }

        // Intento 2: canje como invitación de un solo uso de Vegadeo Remote (WG + SSH).
        let wg = WgKeypair::generate();
        let ssh = match SshKeypair::generate(&format!("vegadeo-{}", self.cfg.device_name)) {
            Ok(k) => k,
            Err(e) => {
                self.mensaje = format!("Error generando clave SSH: {e}");
                return;
            }
        };
        if let Ok(client) = WorkerClient::new(&self.cfg.worker_url) {
            if let Ok(resp) = client.canjear_vincular(
                &codigo,
                &wg.public_b64,
                &ssh.public_openssh,
                &self.cfg.device_name,
            ) {
                self.cfg.wg_private_b64 = Some(wg.private_b64);
                self.cfg.wg_public_b64 = Some(wg.public_b64);
                self.cfg.wg_ip = Some(resp.ip_wg.clone());
                self.cfg.server_wg_pub = resp.server_wg_pub;
                self.cfg.endpoint_ip = resp.endpoint_ip;
                self.cfg.endpoint_port = resp.endpoint_port;
                self.cfg.ssh_user = resp.usuario;
                self.cfg.ssh_private_openssh = Some(ssh.private_openssh);
                self.cfg.ssh_public_openssh = Some(ssh.public_openssh);
                let _ = self.cfg.save_to(&AppConfig::default_path());
                self.mensaje = format!("Vinculado por WireGuard ({}).", resp.ip_wg);
                self.pantalla = Pantalla::Panel;
                return;
            }
        }

        // Intento 3: guardar directamente como clave maestra o token de dispositivo.
        self.cfg.token = Some(codigo);
        let _ = self.cfg.save_to(&AppConfig::default_path());
        self.pantalla = Pantalla::Panel;
        self.actualizar_estado();
    }

    fn crear_invitacion(&mut self) {
        let Some(token) = self.cfg.token.clone() else {
            return;
        };
        match WorkerClient::new(&self.cfg.worker_url).and_then(|c| c.crear_invitacion(&token)) {
            Ok(codigo) => {
                let (deep_link, web_url) = build_invite_links(&self.cfg.worker_url, &codigo);
                self.invite_deep_link = deep_link;
                self.invite_web_url = web_url;
                self.qr_target = QrTarget::WebUrl;
                self.regenerar_qr();
                self.mensaje = "Invitación creada (un solo uso).".to_string();
            }
            Err(err) => self.mensaje = format!("Error invitando: {err}"),
        }
    }

    fn alternar_qr(&mut self) {
        self.qr_target = match self.qr_target {
            QrTarget::WebUrl => QrTarget::DeepLink,
            QrTarget::DeepLink => QrTarget::WebUrl,
        };
        self.regenerar_qr();
    }

    fn qr_payload(&self) -> &str {
        match self.qr_target {
            QrTarget::WebUrl => &self.invite_web_url,
            QrTarget::DeepLink => &self.invite_deep_link,
        }
    }

    fn regenerar_qr(&mut self) {
        let payload = self.qr_payload();
        if payload.is_empty() {
            self.qr_matrix.clear();
            return;
        }
        match qr::build_qr_matrix(payload) {
            Ok(matrix) => self.qr_matrix = matrix,
            Err(err) => {
                self.qr_matrix.clear();
                self.mensaje = format!("Error generando QR: {err}");
            }
        }
    }

    fn guardar_qr(&mut self) {
        let payload = self.qr_payload().to_string();
        if payload.is_empty() {
            return;
        }
        let filename = match self.qr_target {
            QrTarget::WebUrl => "vegadeo-invitacion-web.png",
            QrTarget::DeepLink => "vegadeo-invitacion-deeplink.png",
        };
        match qr::save_qr_png(&payload, filename) {
            Ok(path) => {
                self.mensaje = format!("QR guardado en {}", path.display());
            }
            Err(err) => {
                self.mensaje = format!("Error guardando QR: {err}");
            }
        }
    }
}

fn boton_secundario(label: &'static str, dark: bool, on_click: fn(&mut State)) -> El {
    let t = tok::theme(dark);
    el()
        .padding(12.0)
        .radius(10.0)
        .fill(t.card)
        .motion(motion::SNAPPY)
        .on_press(on_click)
        .child(text(label).font(type_::BODY).color(t.text))
}

fn render_qr_widget(matrix: &[Vec<bool>]) -> El {
    let n = matrix.len();
    if n == 0 {
        return el();
    }
    let module_px = (220.0 / n as f32).clamp(3.0, 6.0);
    let black = Color {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 1.0,
    };
    let white = Color {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: 1.0,
    };

    let mut grid = col().padding(12.0).radius(12.0).fill(white);
    for row_bits in matrix {
        let mut r = row();
        for &dark in row_bits {
            r = r.child(
                el().size(module_px, module_px)
                    .fill(if dark { black } else { white }),
            );
        }
        grid = grid.child(r);
    }
    grid
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let dark = cx.system_dark();
    let t = tok::theme(dark);
    let [top, right, bottom, left] = cx.safe_area();
    let bottom_pad = bottom.max(cx.keyboard_inset());

    let body = match s.pantalla {
        Pantalla::Vincular => {
            let field = text_input(&s.input_codigo, type_::BODY)
                .key("codigo")
                .label("Código o clave")
                .placeholder("Código, enlace o clave maestra", t.text_secondary)
                .color(t.text)
                .w_full()
                .h(48.0)
                .padding(12.0)
                .radius(10.0)
                .fill(t.card)
                .on_edit(|st: &mut State| &mut st.input_codigo);
            col()
                .gap(16.0)
                .child(text("Vegadeo Remote").font(type_::TITLE).color(t.text))
                .child(
                    text("Pega el código de vinculación, el enlace o tu clave.")
                        .font(type_::BODY)
                        .color(t.text_secondary),
                )
                .child(field)
                .child(
                    el()
                        .padding(14.0)
                        .radius(10.0)
                        .fill(tok::accent(0, dark))
                        .on_press(|st: &mut State| st.vincular())
                        .child(text("Vincular").font(type_::BODY).color(t.bg)),
                )
                .child(text(&s.mensaje).font(type_::BODY).color(t.text_secondary))
        }
        Pantalla::Panel => {
            let red = Color {
                r: 0.90,
                g: 0.33,
                b: 0.33,
                a: 1.0,
            };
            let power_btn = if s.pc_online {
                el().key("apagar")
                    .size(170.0, 170.0)
                    .radius(85.0)
                    .center()
                    .fill(t.card)
                    .motion(motion::SNAPPY)
                    .on_press(|st: &mut State| st.apagar())
                    .child(text("Apagar").font(type_::TITLE).color(red))
            } else {
                el().key("encender")
                    .size(170.0, 170.0)
                    .radius(85.0)
                    .center()
                    .fill(t.card)
                    .motion(motion::SNAPPY)
                    .on_press(|st: &mut State| st.encender())
                    .child(
                        text("Encender")
                            .font(type_::TITLE)
                            .color(tok::accent(0, dark)),
                    )
            };

            let mut root = col()
                .center()
                .gap(14.0)
                .child(text("Vegadeo Remote").font(type_::TITLE).color(t.text))
                .child(power_btn)
                .child(text(&s.mensaje).font(type_::BODY).color(t.text))
                .child(
                    text(if s.pc_online {
                        "PC en línea"
                    } else if s.escuchando {
                        "Escuchando"
                    } else {
                        "Sin conexión"
                    })
                    .font(type_::BODY)
                    .color(t.text_secondary),
                );

            let acciones = row().gap(10.0).child(boton_secundario(
                "Actualizar estado",
                dark,
                |st| st.actualizar_estado(),
            ));

            root = root.child(acciones);

            if s.admin {
                root = root.child(boton_secundario("Crear invitación", dark, |st| {
                    st.crear_invitacion()
                }));
            }

            if !s.invite_web_url.is_empty() {
                let qr_label = match s.qr_target {
                    QrTarget::WebUrl => "QR: URL Web (iOS / navegador)",
                    QrTarget::DeepLink => "QR: Deep link (Android)",
                };
                let inv = col()
                    .center()
                    .gap(10.0)
                    .padding(14.0)
                    .radius(12.0)
                    .fill(t.card)
                    .child(text(qr_label).font(type_::BODY).color(t.text_secondary))
                    .child(render_qr_widget(&s.qr_matrix))
                    .child(
                        row()
                            .gap(10.0)
                            .child(boton_secundario("Cambiar QR", dark, |st| st.alternar_qr()))
                            .child(boton_secundario("Guardar QR (PNG)", dark, |st| {
                                st.guardar_qr()
                            })),
                    )
                    .child(
                        text("Deep link (Android):")
                            .font(type_::BODY)
                            .color(t.text_secondary),
                    )
                    .child(
                        text(&s.invite_deep_link)
                            .font(type_::BODY)
                            .color(t.text),
                    )
                    .child(
                        text("URL web (iOS / navegador):")
                            .font(type_::BODY)
                            .color(t.text_secondary),
                    )
                    .child(text(&s.invite_web_url).font(type_::BODY).color(t.text));
                root = root.child(inv);
            }
            root
        }
    };

    col()
        .w_full()
        .h_full()
        .pt(16.0 + top)
        .pr(16.0 + right)
        .pb(16.0 + bottom_pad)
        .pl(16.0 + left)
        .fill(t.bg)
        .child(body)
}

pub fn start() {
    App::new(AppSpec::new(
        "Vegadeo Remote",
        (420.0, 820.0),
        State::default,
        view,
    ))
    .run();
}

#[cfg(target_os = "android")]
rune::android_main!(start);
