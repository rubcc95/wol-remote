//! Cliente SSH interactivo (PTY) basado en `russh`, conectado a `TerminalScreen` (`vt100`).
//! Activar con `--features ssh`.

use crate::terminal::TerminalScreen;
use anyhow::{bail, Context, Result};
use russh::client::{self, Handle, Msg};
use russh::keys::{decode_secret_key, PrivateKeyWithHashAlg};
use russh::{Channel, ChannelMsg};
use std::sync::{Arc, Mutex};

struct ClientHandler;

impl client::Handler for ClientHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        _server_public_key: &russh::keys::PublicKey,
    ) -> std::result::Result<bool, Self::Error> {
        // El túnel WireGuard ya autentica el extremo servidor (10.10.0.1).
        Ok(true)
    }
}

pub struct SshSession {
    channel: Channel<Msg>,
    _handle: Handle<ClientHandler>,
    pub screen: Arc<Mutex<TerminalScreen>>,
}

impl SshSession {
    pub async fn connect(
        host: &str,
        port: u16,
        user: &str,
        private_openssh: &str,
        rows: u16,
        cols: u16,
    ) -> Result<Self> {
        let config = Arc::new(client::Config::default());
        let mut handle = client::connect(config, (host, port), ClientHandler)
            .await
            .with_context(|| format!("no se pudo conectar por SSH a {host}:{port}"))?;

        let key = decode_secret_key(private_openssh, None)
            .context("clave privada SSH Ed25519 no válida")?;
        let auth = handle
            .authenticate_publickey(
                user,
                PrivateKeyWithHashAlg::new(Arc::new(key), handle.best_supported_rsa_hash().await?.flatten()),
            )
            .await
            .context("fallo en la autenticación SSH")?;
        if !auth.success() {
            bail!("el servidor SSH rechazó la clave pública para {user}");
        }

        let channel = handle
            .channel_open_session()
            .await
            .context("no se pudo abrir el canal SSH")?;
        channel
            .request_pty(false, "xterm-256color", cols as u32, rows as u32, 0, 0, &[])
            .await
            .context("no se pudo solicitar PTY")?;
        channel
            .request_shell(false)
            .await
            .context("no se pudo abrir shell remota")?;

        Ok(Self {
            channel,
            _handle: handle,
            screen: Arc::new(Mutex::new(TerminalScreen::new(rows, cols))),
        })
    }

    pub async fn send(&self, data: &[u8]) -> Result<()> {
        self.channel
            .data(data)
            .await
            .context("error enviando datos al PTY SSH")
    }

    pub async fn resize(&self, rows: u16, cols: u16) -> Result<()> {
        if let Ok(mut s) = self.screen.lock() {
            s.resize(rows, cols);
        }
        self.channel
            .window_change(cols as u32, rows as u32, 0, 0)
            .await
            .context("error redimensionando PTY")
    }

    /// Lee un evento del canal SSH y lo procesa en el buffer VT100.
    /// Devuelve `false` cuando la sesión termina.
    pub async fn poll(&mut self) -> bool {
        match self.channel.wait().await {
            Some(ChannelMsg::Data { data }) => {
                if let Ok(mut s) = self.screen.lock() {
                    s.process(&data);
                }
                true
            }
            Some(ChannelMsg::ExtendedData { data, .. }) => {
                if let Ok(mut s) = self.screen.lock() {
                    s.process(&data);
                }
                true
            }
            Some(ChannelMsg::Close) | Some(ChannelMsg::Eof) | None => false,
            _ => true,
        }
    }

    /// Ejecuta un comando puntual por SSH (por ejemplo `shutdown -t 0`) y cierra el canal.
    pub async fn exec_command(
        host: &str,
        port: u16,
        user: &str,
        private_openssh: &str,
        command: &str,
    ) -> Result<()> {
        let config = Arc::new(client::Config::default());
        let mut handle = client::connect(config, (host, port), ClientHandler)
            .await
            .with_context(|| format!("no se pudo conectar por SSH a {host}:{port}"))?;

        let key = decode_secret_key(private_openssh, None)
            .context("clave privada SSH Ed25519 no válida")?;
        let auth = handle
            .authenticate_publickey(
                user,
                PrivateKeyWithHashAlg::new(Arc::new(key), handle.best_supported_rsa_hash().await?.flatten()),
            )
            .await
            .context("fallo en la autenticación SSH")?;
        if !auth.success() {
            bail!("el servidor SSH rechazó la clave pública para {user}");
        }

        let channel = handle
            .channel_open_session()
            .await
            .context("no se pudo abrir el canal SSH")?;
        channel
            .exec(true, command)
            .await
            .with_context(|| format!("error ejecutando '{command}' por SSH"))?;
        let _ = channel.eof().await;
        let _ = channel.close().await;
        Ok(())
    }
}
