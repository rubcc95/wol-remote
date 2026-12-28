//! Interactive SSH client (PTY) powered by `russh`, connected to `TerminalScreen` (`vt100`).
//! Enable with `--features ssh`.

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
        // The WireGuard tunnel already authenticates the server endpoint (10.10.0.1).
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
            .with_context(|| format!("failed to connect over SSH to {host}:{port}"))?;

        let key = decode_secret_key(private_openssh, None)
            .context("invalid Ed25519 SSH private key")?;
        let auth = handle
            .authenticate_publickey(
                user,
                PrivateKeyWithHashAlg::new(Arc::new(key), handle.best_supported_rsa_hash().await?.flatten()),
            )
            .await
            .context("SSH authentication failed")?;
        if !auth.success() {
            bail!("SSH server rejected public key for {user}");
        }

        let channel = handle
            .channel_open_session()
            .await
            .context("failed to open SSH channel")?;
        channel
            .request_pty(false, "xterm-256color", cols as u32, rows as u32, 0, 0, &[])
            .await
            .context("failed to request PTY")?;
        channel
            .request_shell(false)
            .await
            .context("failed to open remote shell")?;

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
            .context("error sending data to SSH PTY")
    }

    pub async fn resize(&self, rows: u16, cols: u16) -> Result<()> {
        if let Ok(mut s) = self.screen.lock() {
            s.resize(rows, cols);
        }
        self.channel
            .window_change(cols as u32, rows as u32, 0, 0)
            .await
            .context("error resizing PTY")
    }

    /// Reads one event from the SSH channel and processes it into the VT100 buffer.
    /// Returns `false` when the session ends.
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

    /// Runs a single command over SSH (for example `shutdown -t 0`) and closes the channel.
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
            .with_context(|| format!("failed to connect over SSH to {host}:{port}"))?;

        let key = decode_secret_key(private_openssh, None)
            .context("invalid Ed25519 SSH private key")?;
        let auth = handle
            .authenticate_publickey(
                user,
                PrivateKeyWithHashAlg::new(Arc::new(key), handle.best_supported_rsa_hash().await?.flatten()),
            )
            .await
            .context("SSH authentication failed")?;
        if !auth.success() {
            bail!("SSH server rejected public key for {user}");
        }

        let channel = handle
            .channel_open_session()
            .await
            .context("failed to open SSH channel")?;
        channel
            .exec(true, command)
            .await
            .with_context(|| format!("error executing '{command}' over SSH"))?;
        let _ = channel.eof().await;
        let _ = channel.close().await;
        Ok(())
    }
}
