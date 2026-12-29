//! Userspace WireGuard + TCP relay for `wolr` using `wol-tunnel` (`boringtun`) and `smoltcp`.
//!
//! Opens an encrypted WireGuard tunnel directly over UDP without creating an OS TUN interface,
//! requiring zero root/Administrator privileges and no external WireGuard installation.

use anyhow::{bail, Context, Result};
use smoltcp::iface::{Config as IfaceConfig, Interface, SocketHandle, SocketSet};
use smoltcp::phy::{self, Device, DeviceCapabilities, Medium};
use smoltcp::socket::tcp::{self, State as TcpState};
use smoltcp::time::Instant as SmolInstant;
use smoltcp::wire::{IpAddress, IpCidr};
use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use wol_tunnel::{DecapAction, TunnelSession};

const TUNNEL_MTU: usize = 1280;
const TCP_BUF_SIZE: usize = 65536;
const UDP_BUF_SIZE: usize = 2048;
const MAX_CONCURRENT_RELAYS: usize = 32;
const TIMER_INTERVAL: Duration = Duration::from_millis(250);
const HANDSHAKE_RETRY_INTERVAL: Duration = Duration::from_secs(5);

pub const DEFAULT_LOCAL_PORT: u16 = 51822;

#[derive(Debug, Clone)]
pub struct TunnelConfig {
    pub client_priv_b64: String,
    pub client_wg_ip: Ipv4Addr,
    pub server_pub_b64: String,
    pub endpoint: SocketAddr,
    pub remote_ip: Ipv4Addr,
    pub remote_port: u16,
    pub preferred_local_port: Option<u16>,
    pub handshake_timeout: Duration,
}

/// Active userspace WireGuard tunnel forwarding a local `127.0.0.1:<port>` TCP listener
/// to `remote_ip:remote_port` inside the WireGuard network. Stops cleanly on drop.
pub struct LocalTunnel {
    local_port: u16,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl LocalTunnel {
    pub fn start(cfg: TunnelConfig) -> Result<Self> {
        let listener = match cfg.preferred_local_port {
            Some(port) => TcpListener::bind(("127.0.0.1", port))
                .or_else(|_| TcpListener::bind("127.0.0.1:0")),
            None => TcpListener::bind("127.0.0.1:0"),
        }
        .context("failed to bind local TCP listener for WireGuard relay")?;
        let local_port = listener
            .local_addr()
            .context("failed to inspect local relay address")?
            .port();
        listener
            .set_nonblocking(true)
            .context("failed to set local relay listener non-blocking")?;

        let bind_addr = if cfg.endpoint.is_ipv6() {
            "[::]:0"
        } else {
            "0.0.0.0:0"
        };
        let udp = UdpSocket::bind(bind_addr).context("failed to bind local UDP socket")?;
        udp.connect(cfg.endpoint)
            .with_context(|| format!("failed to connect UDP socket to {}", cfg.endpoint))?;
        udp.set_nonblocking(true)
            .context("failed to set UDP socket non-blocking")?;

        let session = TunnelSession::new(&cfg.client_priv_b64, &cfg.server_pub_b64)?;

        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<()>>(1);

        let handle = thread::Builder::new()
            .name("wolr-wg-tunnel".to_string())
            .spawn(move || run_tunnel_loop(cfg, listener, udp, session, stop_bg, ready_tx))
            .context("failed to spawn WireGuard tunnel thread")?;

        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                local_port,
                stop,
                handle: Some(handle),
            }),
            Ok(Err(e)) => {
                stop.store(true, Ordering::Relaxed);
                let _ = handle.join();
                Err(e)
            }
            Err(_) => {
                stop.store(true, Ordering::Relaxed);
                let _ = handle.join();
                bail!("WireGuard tunnel thread exited unexpectedly")
            }
        }
    }

    pub fn local_port(&self) -> u16 {
        self.local_port
    }
}

impl Drop for LocalTunnel {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Checks if a TCP endpoint is already directly reachable (e.g. via an existing OS `wg0` tunnel).
pub fn is_direct_reachable(addr: SocketAddr, timeout: Duration) -> bool {
    TcpStream::connect_timeout(&addr, timeout).is_ok()
}

struct WgDevice {
    rx_queue: VecDeque<Vec<u8>>,
    tx_queue: VecDeque<Vec<u8>>,
}

impl WgDevice {
    fn new() -> Self {
        Self {
            rx_queue: VecDeque::new(),
            tx_queue: VecDeque::new(),
        }
    }
}

struct WgRxToken {
    packet: Vec<u8>,
}

impl phy::RxToken for WgRxToken {
    fn consume<R, F>(self, f: F) -> R
    where
        F: FnOnce(&[u8]) -> R,
    {
        f(&self.packet)
    }
}

struct WgTxToken<'a> {
    tx_queue: &'a mut VecDeque<Vec<u8>>,
}

impl<'a> phy::TxToken for WgTxToken<'a> {
    fn consume<R, F>(self, len: usize, f: F) -> R
    where
        F: FnOnce(&mut [u8]) -> R,
    {
        let mut buf = vec![0u8; len];
        let result = f(&mut buf);
        self.tx_queue.push_back(buf);
        result
    }
}

impl Device for WgDevice {
    type RxToken<'a> = WgRxToken where Self: 'a;
    type TxToken<'a> = WgTxToken<'a> where Self: 'a;

    fn receive(&mut self, _timestamp: SmolInstant) -> Option<(Self::RxToken<'_>, Self::TxToken<'_>)> {
        let packet = self.rx_queue.pop_front()?;
        Some((
            WgRxToken { packet },
            WgTxToken {
                tx_queue: &mut self.tx_queue,
            },
        ))
    }

    fn transmit(&mut self, _timestamp: SmolInstant) -> Option<Self::TxToken<'_>> {
        Some(WgTxToken {
            tx_queue: &mut self.tx_queue,
        })
    }

    fn capabilities(&self) -> DeviceCapabilities {
        let mut caps = DeviceCapabilities::default();
        caps.medium = Medium::Ip;
        caps.max_transmission_unit = TUNNEL_MTU;
        caps
    }
}

fn drain_udp(udp: &UdpSocket, session: &mut TunnelSession, rx_queue: Option<&mut VecDeque<Vec<u8>>>) -> bool {
    let mut buf = [0u8; UDP_BUF_SIZE];
    let mut had_activity = false;
    let mut rx_queue = rx_queue;
    loop {
        match udp.recv(&mut buf) {
            Ok(n) if n > 0 => {
                had_activity = true;
                match session.decapsulate_udp(&buf[..n]) {
                    DecapAction::WriteToNetwork(out) => {
                        let _ = udp.send(&out);
                    }
                    DecapAction::WriteToTunnel(ip_pkt) => {
                        if let Some(q) = rx_queue.as_deref_mut() {
                            q.push_back(ip_pkt);
                        }
                    }
                    DecapAction::Nothing => {}
                }
            }
            Ok(_) => break,
            Err(e) if e.kind() == ErrorKind::WouldBlock => break,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    had_activity
}

fn drain_tx(udp: &UdpSocket, session: &mut TunnelSession, tx_queue: &mut VecDeque<Vec<u8>>) -> bool {
    let mut sent = false;
    while let Some(ip_pkt) = tx_queue.pop_front() {
        if let Some(enc) = session.encapsulate_ip(&ip_pkt) {
            let _ = udp.send(&enc);
            sent = true;
        }
    }
    sent
}

struct ActiveRelay {
    handle: SocketHandle,
    stream: TcpStream,
    to_remote: Vec<u8>,
    to_remote_off: usize,
    to_local: Vec<u8>,
    to_local_off: usize,
    local_eof: bool,
    remote_eof_sent: bool,
}

impl ActiveRelay {
    fn new(handle: SocketHandle, stream: TcpStream) -> Self {
        Self {
            handle,
            stream,
            to_remote: Vec::new(),
            to_remote_off: 0,
            to_local: Vec::new(),
            to_local_off: 0,
            local_eof: false,
            remote_eof_sent: false,
        }
    }

    fn flush_to_local(&mut self) -> Result<bool, std::io::Error> {
        let mut activity = false;
        while self.to_local_off < self.to_local.len() {
            match self.stream.write(&self.to_local[self.to_local_off..]) {
                Ok(0) => {
                    return Err(std::io::Error::new(
                        ErrorKind::WriteZero,
                        "local stream closed",
                    ));
                }
                Ok(n) => {
                    self.to_local_off += n;
                    activity = true;
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        if self.to_local_off >= self.to_local.len() {
            self.to_local.clear();
            self.to_local_off = 0;
        }
        Ok(activity)
    }

    fn has_pending_local(&self) -> bool {
        self.to_local_off < self.to_local.len()
    }
}

fn run_tunnel_loop(
    cfg: TunnelConfig,
    listener: TcpListener,
    udp: UdpSocket,
    mut session: TunnelSession,
    stop: Arc<AtomicBool>,
    ready_tx: mpsc::SyncSender<Result<()>>,
) {
    let start = Instant::now();
    let mut last_timer = Instant::now();
    let mut last_retry = Instant::now();

    if let Some(pkt) = session.initiate_handshake() {
        let _ = udp.send(&pkt);
    }

    while !session.has_handshake() {
        if stop.load(Ordering::Relaxed) {
            let _ = ready_tx.send(Err(anyhow::anyhow!("tunnel cancelled")));
            return;
        }
        if start.elapsed() >= cfg.handshake_timeout {
            let _ = ready_tx.send(Err(anyhow::anyhow!(
                "WireGuard handshake timed out after {}s (endpoint {})",
                cfg.handshake_timeout.as_secs(),
                cfg.endpoint
            )));
            return;
        }

        drain_udp(&udp, &mut session, None);

        if last_timer.elapsed() >= TIMER_INTERVAL {
            last_timer = Instant::now();
            if let Some(pkt) = session.update_timers() {
                let _ = udp.send(&pkt);
            }
        }
        if last_retry.elapsed() >= HANDSHAKE_RETRY_INTERVAL {
            last_retry = Instant::now();
            if let Some(pkt) = session.initiate_handshake() {
                let _ = udp.send(&pkt);
            }
        }
        thread::sleep(Duration::from_millis(10));
    }

    let _ = ready_tx.send(Ok(()));

    let mut device = WgDevice::new();
    let mut iface_cfg = IfaceConfig::new(smoltcp::wire::HardwareAddress::Ip);
    iface_cfg.random_seed = rand::random();
    let mut iface = Interface::new(
        iface_cfg,
        &mut device,
        SmolInstant::from_millis(start.elapsed().as_millis() as i64),
    );
    iface.update_ip_addrs(|addrs| {
        let _ = addrs.push(IpCidr::new(IpAddress::Ipv4(cfg.client_wg_ip), 32));
    });
    let _ = iface.routes_mut().add_default_ipv4_route(cfg.remote_ip);

    let mut sockets = SocketSet::new(vec![]);
    let mut next_ephemeral: u16 = 40000 + (rand::random::<u16>() % 10000);
    let mut relays: Vec<ActiveRelay> = Vec::new();
    let mut read_buf = [0u8; 16384];

    while !stop.load(Ordering::Relaxed) {
        let mut activity = drain_udp(&udp, &mut session, Some(&mut device.rx_queue));

        let now_ms = start.elapsed().as_millis() as i64;
        let smol_now = SmolInstant::from_millis(now_ms);
        iface.poll(smol_now, &mut device, &mut sockets);

        while relays.len() < MAX_CONCURRENT_RELAYS {
            match listener.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(true);
                    let _ = stream.set_nodelay(true);
                    let tcp_rx = tcp::SocketBuffer::new(vec![0u8; TCP_BUF_SIZE]);
                    let tcp_tx = tcp::SocketBuffer::new(vec![0u8; TCP_BUF_SIZE]);
                    let handle = sockets.add(tcp::Socket::new(tcp_rx, tcp_tx));
                    let local_port = next_ephemeral;
                    next_ephemeral = if next_ephemeral >= 60000 {
                        40000
                    } else {
                        next_ephemeral + 1
                    };
                    let connected = {
                        let sock = sockets.get_mut::<tcp::Socket>(handle);
                        sock.connect(
                            iface.context(),
                            (cfg.remote_ip, cfg.remote_port),
                            local_port,
                        )
                        .is_ok()
                    };
                    if connected {
                        relays.push(ActiveRelay::new(handle, stream));
                        activity = true;
                    } else {
                        sockets.remove(handle);
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }

        let mut idx = 0;
        while idx < relays.len() {
            let relay = &mut relays[idx];
            let sock = sockets.get_mut::<tcp::Socket>(relay.handle);
            let mut close_relay = false;

            // Local TCP -> WireGuard TCP
            if relay.to_remote_off >= relay.to_remote.len() && !relay.local_eof {
                relay.to_remote.clear();
                relay.to_remote_off = 0;
                match relay.stream.read(&mut read_buf) {
                    Ok(0) => {
                        relay.local_eof = true;
                        sock.close();
                        activity = true;
                    }
                    Ok(n) => {
                        relay.to_remote.extend_from_slice(&read_buf[..n]);
                        activity = true;
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                    Err(e) if e.kind() == ErrorKind::Interrupted => {}
                    Err(_) => {
                        sock.abort();
                        close_relay = true;
                    }
                }
            }
            if relay.to_remote_off < relay.to_remote.len() && sock.can_send() {
                if let Ok(n) = sock.send_slice(&relay.to_remote[relay.to_remote_off..]) {
                    if n > 0 {
                        relay.to_remote_off += n;
                        activity = true;
                    }
                }
                if relay.to_remote_off >= relay.to_remote.len() {
                    relay.to_remote.clear();
                    relay.to_remote_off = 0;
                }
            }

            // WireGuard TCP -> Local TCP
            if !relay.has_pending_local() && sock.can_recv() {
                let mut copied = Vec::new();
                let _ = sock.recv(|data| {
                    copied.extend_from_slice(data);
                    (data.len(), ())
                });
                if !copied.is_empty() {
                    relay.to_local = copied;
                    relay.to_local_off = 0;
                    activity = true;
                }
            }
            match relay.flush_to_local() {
                Ok(did) => activity |= did,
                Err(_) => {
                    sock.abort();
                    close_relay = true;
                }
            }

            let state = sock.state();
            if state == TcpState::CloseWait && !relay.has_pending_local() && !relay.remote_eof_sent {
                let _ = relay.stream.shutdown(Shutdown::Write);
                relay.remote_eof_sent = true;
                sock.close();
                activity = true;
            }
            if matches!(state, TcpState::Closed | TcpState::TimeWait) && !relay.has_pending_local()
            {
                close_relay = true;
            }

            if close_relay {
                let relay = relays.swap_remove(idx);
                let _ = relay.stream.shutdown(Shutdown::Both);
                sockets.remove(relay.handle);
            } else {
                idx += 1;
            }
        }

        let now_ms = start.elapsed().as_millis() as i64;
        iface.poll(SmolInstant::from_millis(now_ms), &mut device, &mut sockets);
        activity |= drain_tx(&udp, &mut session, &mut device.tx_queue);

        if last_timer.elapsed() >= TIMER_INTERVAL {
            last_timer = Instant::now();
            if let Some(pkt) = session.update_timers() {
                let _ = udp.send(&pkt);
            }
        }

        if !activity {
            thread::sleep(Duration::from_millis(2));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use rand::rngs::OsRng;
    use x25519_dalek::{PublicKey, StaticSecret};

    /// Spins up a mock WireGuard + smoltcp TCP echo server over localhost UDP and verifies
    /// end-to-end encrypted TCP streaming through `LocalTunnel`.
    #[test]
    fn relays_tcp_over_encrypted_wireguard_tunnel() {
        let c_priv = StaticSecret::random_from_rng(OsRng);
        let c_pub = PublicKey::from(&c_priv);
        let s_priv = StaticSecret::random_from_rng(OsRng);
        let s_pub = PublicKey::from(&s_priv);

        let srv_udp = UdpSocket::bind("127.0.0.1:0").unwrap();
        let srv_addr = srv_udp.local_addr().unwrap();
        srv_udp.set_nonblocking(true).unwrap();

        let mut srv_session = TunnelSession::new(
            &STANDARD.encode(s_priv.to_bytes()),
            &STANDARD.encode(c_pub.as_bytes()),
        )
        .unwrap();

        let stop_srv = Arc::new(AtomicBool::new(false));
        let stop_srv_bg = Arc::clone(&stop_srv);
        let server_ip = Ipv4Addr::new(10, 10, 0, 1);
        let client_ip = Ipv4Addr::new(10, 10, 0, 5);
        let echo_port = 2222u16;

        let srv_handle = thread::spawn(move || {
            let start = Instant::now();
            let mut dev = WgDevice::new();
            let mut icfg = IfaceConfig::new(smoltcp::wire::HardwareAddress::Ip);
            icfg.random_seed = 42;
            let mut iface = Interface::new(icfg, &mut dev, SmolInstant::from_millis(0));
            iface.update_ip_addrs(|addrs| {
                let _ = addrs.push(IpCidr::new(IpAddress::Ipv4(server_ip), 32));
            });
            let _ = iface.routes_mut().add_default_ipv4_route(client_ip);
            let mut sockets = SocketSet::new(vec![]);
            let h = sockets.add(tcp::Socket::new(
                tcp::SocketBuffer::new(vec![0u8; TCP_BUF_SIZE]),
                tcp::SocketBuffer::new(vec![0u8; TCP_BUF_SIZE]),
            ));
            sockets.get_mut::<tcp::Socket>(h).listen(echo_port).unwrap();

            let mut peer_addr: Option<SocketAddr> = None;
            let mut buf = [0u8; UDP_BUF_SIZE];
            while !stop_srv_bg.load(Ordering::Relaxed) {
                while let Ok((n, src)) = srv_udp.recv_from(&mut buf) {
                    peer_addr = Some(src);
                    match srv_session.decapsulate_udp(&buf[..n]) {
                        DecapAction::WriteToNetwork(out) => {
                            let _ = srv_udp.send_to(&out, src);
                        }
                        DecapAction::WriteToTunnel(ip_pkt) => dev.rx_queue.push_back(ip_pkt),
                        DecapAction::Nothing => {}
                    }
                }
                let now = SmolInstant::from_millis(start.elapsed().as_millis() as i64);
                iface.poll(now, &mut dev, &mut sockets);
                let sock = sockets.get_mut::<tcp::Socket>(h);
                if sock.can_recv() && sock.can_send() {
                    let mut data = Vec::new();
                    let _ = sock.recv(|b| {
                        data.extend_from_slice(b);
                        (b.len(), ())
                    });
                    if !data.is_empty() {
                        let _ = sock.send_slice(&data);
                    }
                }
                iface.poll(now, &mut dev, &mut sockets);
                if let Some(addr) = peer_addr {
                    while let Some(ip_pkt) = dev.tx_queue.pop_front() {
                        if let Some(enc) = srv_session.encapsulate_ip(&ip_pkt) {
                            let _ = srv_udp.send_to(&enc, addr);
                        }
                    }
                }
                thread::sleep(Duration::from_millis(2));
            }
        });

        let tunnel = LocalTunnel::start(TunnelConfig {
            client_priv_b64: STANDARD.encode(c_priv.to_bytes()),
            client_wg_ip: client_ip,
            server_pub_b64: STANDARD.encode(s_pub.as_bytes()),
            endpoint: srv_addr,
            remote_ip: server_ip,
            remote_port: echo_port,
            preferred_local_port: None,
            handshake_timeout: Duration::from_secs(5),
        })
        .expect("tunnel should establish handshake");

        let mut stream =
            TcpStream::connect(("127.0.0.1", tunnel.local_port())).expect("local connect");
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let payload = b"hello through boringtun + smoltcp!";
        stream.write_all(payload).unwrap();

        let mut got = vec![0u8; payload.len()];
        stream.read_exact(&mut got).unwrap();
        assert_eq!(got, payload);

        drop(stream);
        drop(tunnel);
        stop_srv.store(true, Ordering::Relaxed);
        srv_handle.join().unwrap();
    }

    /// Verifies that multiple simultaneous TCP connections (e.g. interactive SSH + SFTP file
    /// manager) can stream data concurrently through the same `LocalTunnel`.
    #[test]
    fn relays_multiple_concurrent_tcp_connections() {
        let c_priv = StaticSecret::random_from_rng(OsRng);
        let c_pub = PublicKey::from(&c_priv);
        let s_priv = StaticSecret::random_from_rng(OsRng);
        let s_pub = PublicKey::from(&s_priv);

        let srv_udp = UdpSocket::bind("127.0.0.1:0").unwrap();
        let srv_addr = srv_udp.local_addr().unwrap();
        srv_udp.set_nonblocking(true).unwrap();

        let mut srv_session = TunnelSession::new(
            &STANDARD.encode(s_priv.to_bytes()),
            &STANDARD.encode(c_pub.as_bytes()),
        )
        .unwrap();

        let stop_srv = Arc::new(AtomicBool::new(false));
        let stop_srv_bg = Arc::clone(&stop_srv);
        let server_ip = Ipv4Addr::new(10, 10, 0, 1);
        let client_ip = Ipv4Addr::new(10, 10, 0, 6);
        let echo_port = 2223u16;

        let srv_handle = thread::spawn(move || {
            let start = Instant::now();
            let mut dev = WgDevice::new();
            let mut icfg = IfaceConfig::new(smoltcp::wire::HardwareAddress::Ip);
            icfg.random_seed = 99;
            let mut iface = Interface::new(icfg, &mut dev, SmolInstant::from_millis(0));
            iface.update_ip_addrs(|addrs| {
                let _ = addrs.push(IpCidr::new(IpAddress::Ipv4(server_ip), 32));
            });
            let _ = iface.routes_mut().add_default_ipv4_route(client_ip);
            let mut sockets = SocketSet::new(vec![]);
            let mut handles = Vec::new();
            for _ in 0..2 {
                let h = sockets.add(tcp::Socket::new(
                    tcp::SocketBuffer::new(vec![0u8; TCP_BUF_SIZE]),
                    tcp::SocketBuffer::new(vec![0u8; TCP_BUF_SIZE]),
                ));
                sockets.get_mut::<tcp::Socket>(h).listen(echo_port).unwrap();
                handles.push(h);
            }

            let mut peer_addr: Option<SocketAddr> = None;
            let mut buf = [0u8; UDP_BUF_SIZE];
            while !stop_srv_bg.load(Ordering::Relaxed) {
                while let Ok((n, src)) = srv_udp.recv_from(&mut buf) {
                    peer_addr = Some(src);
                    match srv_session.decapsulate_udp(&buf[..n]) {
                        DecapAction::WriteToNetwork(out) => {
                            let _ = srv_udp.send_to(&out, src);
                        }
                        DecapAction::WriteToTunnel(ip_pkt) => dev.rx_queue.push_back(ip_pkt),
                        DecapAction::Nothing => {}
                    }
                }
                let now = SmolInstant::from_millis(start.elapsed().as_millis() as i64);
                iface.poll(now, &mut dev, &mut sockets);
                for &h in &handles {
                    let sock = sockets.get_mut::<tcp::Socket>(h);
                    if sock.can_recv() && sock.can_send() {
                        let mut data = Vec::new();
                        let _ = sock.recv(|b| {
                            data.extend_from_slice(b);
                            (b.len(), ())
                        });
                        if !data.is_empty() {
                            let _ = sock.send_slice(&data);
                        }
                    }
                }
                iface.poll(now, &mut dev, &mut sockets);
                if let Some(addr) = peer_addr {
                    while let Some(ip_pkt) = dev.tx_queue.pop_front() {
                        if let Some(enc) = srv_session.encapsulate_ip(&ip_pkt) {
                            let _ = srv_udp.send_to(&enc, addr);
                        }
                    }
                }
                thread::sleep(Duration::from_millis(2));
            }
        });

        let tunnel = LocalTunnel::start(TunnelConfig {
            client_priv_b64: STANDARD.encode(c_priv.to_bytes()),
            client_wg_ip: client_ip,
            server_pub_b64: STANDARD.encode(s_pub.as_bytes()),
            endpoint: srv_addr,
            remote_ip: server_ip,
            remote_port: echo_port,
            preferred_local_port: None,
            handshake_timeout: Duration::from_secs(5),
        })
        .expect("tunnel should establish handshake");

        let mut s1 = TcpStream::connect(("127.0.0.1", tunnel.local_port())).expect("connect 1");
        let mut s2 = TcpStream::connect(("127.0.0.1", tunnel.local_port())).expect("connect 2");
        s1.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        s2.set_read_timeout(Some(Duration::from_secs(3))).unwrap();

        let p1 = b"ssh-terminal-stream";
        let p2 = b"sftp-file-manager-stream";
        s1.write_all(p1).unwrap();
        s2.write_all(p2).unwrap();

        let mut g1 = vec![0u8; p1.len()];
        let mut g2 = vec![0u8; p2.len()];
        s1.read_exact(&mut g1).unwrap();
        s2.read_exact(&mut g2).unwrap();
        assert_eq!(g1, p1);
        assert_eq!(g2, p2);

        drop(s1);
        drop(s2);
        drop(tunnel);
        stop_srv.store(true, Ordering::Relaxed);
        srv_handle.join().unwrap();
    }
}
