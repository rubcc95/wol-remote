//! Interfaz gráfica nativa **Vegadeo Remote** con Rune (`anomalyco/rune`).
//!
//! Vistas:
//! 1. Sin vincular: campo de código / deep link `wolremote://vincular?...` / clave maestra.
//! 2. Panel principal: botón circular **Encender**, estado de escucha y PC servidor,
//!    y botones solo para admin (**Vincular por SSH**, **Crear invitación**).
//! 3. Terminal: emulador VT100 cuando el PC está online en modo servidor,
//!    con barra de teclas rápidas para Android y botón **Abrir en terminal** en escritorio.

use rune::tok::{self, motion, type_};
use rune::{App, AppSpec, Cx, El, TextEdit, col, el, row, text, text_input};
use wol_core::config::parse_pairing_input;
use wol_core::{AppConfig, SshKeypair, TerminalScreen, WgKeypair, WorkerClient};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pantalla {
    Vincular,
    Panel,
    Terminal,
}

pub struct State {
    cfg: AppConfig,
    pantalla: Pantalla,
    admin: bool,
    escuchando: bool,
    pc_online: bool,
    mensaje: String,
    resultado_titulo: String,
    resultado_texto: String,
    input_codigo: TextEdit,
    input_cmd: TextEdit,
    terminal: TerminalScreen,
    ctrl_activo: bool,
}

impl Default for State {
    fn default() -> Self {
        let cfg = AppConfig::load_from(&AppConfig::default_path()).unwrap_or_default();
        let vinculado = cfg.token.is_some();
        let mut terminal = TerminalScreen::new(24, 80);
        terminal.process(b"Vegadeo Remote - listo.\r\n");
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
            mensaje: String::new(),
            resultado_titulo: String::new(),
            resultado_texto: String::new(),
            input_codigo: TextEdit::new(""),
            input_cmd: TextEdit::new(""),
            terminal,
            ctrl_activo: false,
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
                    self.mensaje = "PC en línea (modo servidor).".to_string();
                    self.pantalla = Pantalla::Terminal;
                } else if e.recogida {
                    self.mensaje = "El PC está encendiendo.".to_string();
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

    fn vincular(&mut self) {
        let raw = self.input_codigo.text.trim().to_string();
        if raw.is_empty() {
            self.mensaje = "Introduce un código, deep link o clave.".to_string();
            return;
        }
        let (url_opt, codigo) = parse_pairing_input(&raw);
        if let Some(url) = url_opt {
            self.cfg.worker_url = url;
        }

        // Intento 1: canje como invitación de un solo uso de Vegadeo Remote (WG + SSH).
        let wg = WgKeypair::generate();
        let ssh = match SshKeypair::generate(&format!("vegadeo-{}", self.cfg.device_name)) {
            Ok(k) => k,
            Err(e) => {
                self.mensaje = format!("Error generando clave SSH: {e}");
                return;
            }
        };
        if let Ok(client) = WorkerClient::new(&self.cfg.worker_url) {
            if let Ok(resp) =
                client.canjear_vincular(&codigo, &wg.public_b64, &ssh.public_openssh, &self.cfg.device_name)
            {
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

        // Intento 2: guardar directamente como clave maestra o token de dispositivo.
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
                let base = self.cfg.worker_url.trim_end_matches('/');
                self.resultado_titulo = "Enlace de un solo uso (solo encender):".to_string();
                self.resultado_texto = format!("wolremote://vincular?url={base}&codigo={codigo}");
            }
            Err(err) => self.mensaje = format!("Error invitando: {err}"),
        }
    }

    fn crear_vincular_ssh(&mut self) {
        let Some(token) = self.cfg.token.clone() else {
            return;
        };
        match WorkerClient::new(&self.cfg.worker_url).and_then(|c| c.crear_codigo_vincular(&token)) {
            Ok(codigo) => {
                let base = self.cfg.worker_url.trim_end_matches('/');
                self.resultado_titulo = "Deep link / comando SSH+WG (un solo uso):".to_string();
                self.resultado_texto = format!("curl -fsSL {base}/vincular.sh | bash -s -- {codigo}");
            }
            Err(err) => self.mensaje = format!("Error generando código SSH: {err}"),
        }
    }

    fn enviar_comando(&mut self) {
        let mut cmd = self.input_cmd.text.to_string();
        if self.ctrl_activo && cmd.len() == 1 {
            let ch = cmd.as_bytes()[0].to_ascii_lowercase();
            if (b'a'..=b'z').contains(&ch) {
                let ctrl = ch - b'a' + 1;
                self.terminal.process(&[ctrl]);
            }
            self.ctrl_activo = false;
            self.input_cmd = TextEdit::new("");
            return;
        }
        cmd.push_str("\r\n");
        self.terminal.process(cmd.as_bytes());
        self.input_cmd = TextEdit::new("");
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
                .placeholder("Código, deep link o clave maestra", t.text_secondary)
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
            let mut root = col()
                .center()
                .gap(16.0)
                .child(text("Vegadeo Remote").font(type_::TITLE).color(t.text))
                .child(
                    el()
                        .key("encender")
                        .size(180.0, 180.0)
                        .radius(90.0)
                        .center()
                        .fill(t.card)
                        .motion(motion::SNAPPY)
                        .on_press(|st: &mut State| st.encender())
                        .child(text("Encender").font(type_::TITLE).color(tok::accent(0, dark))),
                )
                .child(text(&s.mensaje).font(type_::BODY).color(t.text))
                .child(
                    text(if s.escuchando {
                        "Escuchando"
                    } else {
                        "Sin conexión"
                    })
                    .font(type_::BODY)
                    .color(t.text_secondary),
                )
                .child(boton_secundario("Actualizar estado", dark, |st| {
                    st.actualizar_estado()
                }));

            if s.admin {
                root = root.child(
                    row()
                        .gap(10.0)
                        .child(boton_secundario("Vincular por SSH", dark, |st| {
                            st.crear_vincular_ssh()
                        }))
                        .child(boton_secundario("Crear invitación", dark, |st| {
                            st.crear_invitacion()
                        })),
                );
            }
            if !s.resultado_texto.is_empty() {
                root = root
                    .child(text(&s.resultado_titulo).font(type_::BODY).color(t.text_secondary))
                    .child(text(&s.resultado_texto).font(type_::BODY).color(t.text));
            }
            root
        }
        Pantalla::Terminal => {
            let mut screen_col = col().w_full().gap(2.0).padding(10.0).radius(10.0).fill(t.card);
            for line in s.terminal.lines().into_iter().take(20) {
                screen_col = screen_col.child(text(line).font(type_::BODY).color(t.text));
            }
            let cmd_field = text_input(&s.input_cmd, type_::BODY)
                .key("cmd")
                .label("Comando")
                .placeholder("Escribe un comando…", t.text_secondary)
                .color(t.text)
                .w_full()
                .h(44.0)
                .padding(10.0)
                .radius(8.0)
                .fill(t.card)
                .on_edit(|st: &mut State| &mut st.input_cmd);

            let barra_movil = row()
                .gap(8.0)
                .child(boton_secundario("Ctrl", dark, |st| {
                    st.ctrl_activo = !st.ctrl_activo
                }))
                .child(boton_secundario("Esc", dark, |st| {
                    st.terminal.process(b"\x1b")
                }))
                .child(boton_secundario("Tab", dark, |st| {
                    st.terminal.process(b"\t")
                }))
                .child(boton_secundario("↑", dark, |st| {
                    st.terminal.process(b"\x1b[A")
                }))
                .child(boton_secundario("↓", dark, |st| {
                    st.terminal.process(b"\x1b[B")
                }));

            col()
                .w_full()
                .gap(10.0)
                .child(
                    row()
                        .gap(10.0)
                        .child(text("PC en línea — Terminal").font(type_::TITLE).color(t.text))
                        .child(boton_secundario("Panel", dark, |st| {
                            st.pantalla = Pantalla::Panel
                        })),
                )
                .child(screen_col)
                .child(barra_movil)
                .child(
                    row()
                        .gap(8.0)
                        .child(cmd_field)
                        .child(boton_secundario("Enviar", dark, |st| st.enviar_comando())),
                )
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
        (360.0, 800.0),
        State::default,
        view,
    ))
    .run();
}

#[cfg(target_os = "android")]
rune::android_main!(start);
