//! Cross-platform background tunnel daemon management for `wolr`.
//!
//! Keeps the userspace WireGuard tunnel alive in the background even after the user
//! closes their SSH terminal, until explicitly stopped with `wolr exit` or `wolr shutdown`.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use crate::config::AppConfig;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonState {
    pub pid: u32,
    pub local_port: u16,
    pub control_port: u16,
    pub sftp_url: String,
    pub ssh_user: String,
    pub client_wg_ip: String,
    pub remote_ip: String,
}

pub fn state_path() -> PathBuf {
    AppConfig::default_path()
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("tunnel.json")
}

pub fn error_path() -> PathBuf {
    AppConfig::default_path()
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("tunnel.err")
}

impl DaemonState {
    pub fn load() -> Option<Self> {
        let raw = fs::read_to_string(state_path()).ok()?;
        serde_json::from_str(&raw).ok()
    }

    pub fn save(&self) -> Result<()> {
        let path = state_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)?;
        fs::write(&path, json).with_context(|| format!("writing {}", path.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }

    pub fn remove_files() {
        let _ = fs::remove_file(state_path());
    }
}

pub fn write_startup_error(msg: &str) {
    let path = error_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(path, msg);
}

pub fn clear_startup_error() {
    let _ = fs::remove_file(error_path());
}

pub fn read_startup_error() -> Option<String> {
    fs::read_to_string(error_path())
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn send_control_cmd(control_port: u16, cmd: &str, timeout: Duration) -> Option<String> {
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], control_port));
    let mut stream = TcpStream::connect_timeout(&addr, timeout).ok()?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    writeln!(stream, "{cmd}").ok()?;
    let _ = stream.flush();
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    Some(line.trim().to_string())
}

/// Returns the active `DaemonState` if a background tunnel daemon is alive and responsive.
/// Automatically cleans up stale `tunnel.json` files if the daemon is gone.
pub fn active_daemon() -> Option<DaemonState> {
    let state = DaemonState::load()?;
    if send_control_cmd(state.control_port, "PING", Duration::from_millis(300)).as_deref()
        == Some("PONG")
    {
        Some(state)
    } else {
        DaemonState::remove_files();
        None
    }
}

/// Stops the running background tunnel daemon cleanly (if any). Returns `true` if one was stopped.
pub fn stop_daemon() -> bool {
    let Some(state) = DaemonState::load() else {
        return false;
    };
    let stopped = send_control_cmd(state.control_port, "STOP", Duration::from_secs(3)).is_some();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if send_control_cmd(state.control_port, "PING", Duration::from_millis(150)).is_none() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    DaemonState::remove_files();
    stopped
}

/// Spawns `wolr __daemon` detached from the current terminal and waits until the WireGuard
/// handshake completes and the control socket responds to `PING`.
pub fn spawn_daemon(timeout: Duration) -> Result<DaemonState> {
    if let Some(existing) = active_daemon() {
        return Ok(existing);
    }
    clear_startup_error();
    DaemonState::remove_files();

    let exe = std::env::current_exe().context("failed to locate wolr executable")?;
    let mut cmd = Command::new(exe);
    cmd.arg("__daemon")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x00000008;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NO_WINDOW);
    }

    let mut child = cmd
        .spawn()
        .context("failed to spawn background wolr tunnel daemon")?;

    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Some(state) = active_daemon() {
            return Ok(state);
        }
        if let Some(err) = read_startup_error() {
            clear_startup_error();
            bail!("{err}");
        }
        if let Ok(Some(status)) = child.try_wait() {
            if let Some(err) = read_startup_error() {
                clear_startup_error();
                bail!("{err}");
            }
            bail!("background tunnel exited early (status: {status})");
        }
        thread::sleep(Duration::from_millis(100));
    }

    let _ = child.kill();
    bail!(
        "timed out after {}s waiting for background tunnel",
        timeout.as_secs()
    )
}

/// Runs the control loop inside `wolr __daemon` until a `STOP` command is received.
pub fn run_control_loop(control_listener: TcpListener, stop: Arc<AtomicBool>) {
    let _ = control_listener.set_nonblocking(true);
    while !stop.load(Ordering::Relaxed) {
        match control_listener.accept() {
            Ok((mut stream, _)) => {
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
                let mut line = String::new();
                let mut reader = BufReader::new(&stream);
                if reader.read_line(&mut line).is_ok() {
                    match line.trim() {
                        "PING" => {
                            let _ = writeln!(stream, "PONG");
                            let _ = stream.flush();
                        }
                        "STOP" => {
                            let _ = writeln!(stream, "OK");
                            let _ = stream.flush();
                            stop.store(true, Ordering::Relaxed);
                            break;
                        }
                        _ => {}
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(50));
            }
            Err(_) => {
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
}
