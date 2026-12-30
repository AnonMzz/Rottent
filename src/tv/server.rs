// One HTTPS request per connection. Only the paired TV gets access to the
// media endpoints. All file selection and operations stay in the desktop app.
use super::{Identity, Request, Response};
use anyhow::{Result, ensure};
use rustls::{
    ServerConfig, ServerConnection, StreamOwned,
    pki_types::{CertificateDer, PrivatePkcs8KeyDer},
};
use std::{
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

pub struct Listener {
    stopped: Arc<AtomicBool>,
    advert: Option<Child>,
    pub port: u16,
    pub address: Ipv4Addr,
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        if let Some(mut advert) = self.advert.take() {
            let _ = advert.kill();
            let _ = advert.wait();
        }
    }
}

// Advertise the service on Bonjour, but accept only directly connected
// private IPv4 networks on Ethernet/Wi-Fi. Exclude tunnel interfaces.
fn lans() -> Vec<(Ipv4Addr, u32)> {
    let mut list = std::ptr::null_mut();
    let mut out = vec![];
    // SAFETY: the OS owns this linked list until freeifaddrs. Only access
    // non-null addresses belonging to IPv4 interfaces during that interval.
    unsafe {
        if libc::getifaddrs(&mut list) != 0 {
            return out;
        }
        let mut cur = list;
        while let Some(it) = cur.as_ref() {
            cur = it.ifa_next;
            if it.ifa_addr.is_null()
                || it.ifa_netmask.is_null()
                || (*it.ifa_addr).sa_family as i32 != libc::AF_INET
                || it.ifa_flags & libc::IFF_UP as u32 == 0
                || !std::ffi::CStr::from_ptr(it.ifa_name)
                    .to_bytes()
                    .starts_with(b"en")
            {
                continue;
            }
            let ip = |addr: *mut libc::sockaddr| {
                u32::from_be((*addr.cast::<libc::sockaddr_in>()).sin_addr.s_addr)
            };
            let host = Ipv4Addr::from(ip(it.ifa_addr));
            let mask = ip(it.ifa_netmask);
            if (host.is_private() || host.is_link_local()) && mask != 0 {
                out.push((host, mask))
            }
        }
        libc::freeifaddrs(list);
    }
    out
}

fn allowed(local: SocketAddr, peer: SocketAddr, networks: &[(Ipv4Addr, u32)]) -> bool {
    let (SocketAddr::V4(local), SocketAddr::V4(peer)) = (local, peer) else {
        return false;
    };
    if local.ip().is_loopback() {
        return peer.ip().is_loopback();
    }
    networks.iter().any(|(host, mask)| {
        host == local.ip()
            && (peer.ip().is_private() || peer.ip().is_link_local())
            && (u32::from(*host) ^ u32::from(*peer.ip())) & mask == 0
    })
}

impl Listener {
    pub(super) fn start(
        identity: &Identity,
        tx: mpsc::Sender<Request>,
        local_only: bool,
    ) -> Result<Self> {
        // Keep the same ring provider as the rest of the desktop.
        #[allow(deprecated)]
        let tls =
            ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                .with_safe_default_protocol_versions()?
                .with_no_client_auth()
                .with_single_cert(
                    vec![CertificateDer::from(identity.cert.clone())],
                    PrivatePkcs8KeyDer::from(identity.key.to_vec()).into(),
                )?;
        let tls = Arc::new(tls);
        let networks = lans();
        let address = networks.first().map_or(Ipv4Addr::LOCALHOST, |n| n.0);
        let listener = TcpListener::bind((
            if local_only {
                Ipv4Addr::LOCALHOST
            } else {
                Ipv4Addr::UNSPECIFIED
            },
            0,
        ))?;
        let port = listener.local_addr()?.port();
        listener.set_nonblocking(true)?;
        let stopped = Arc::new(AtomicBool::new(false));
        let running = stopped.clone();
        let advert = if local_only {
            None
        } else {
            Command::new("/usr/bin/dns-sd")
                .args([
                    "-R",
                    "Rottent",
                    "_rottent._tcp",
                    "local.",
                    &port.to_string(),
                    "v=1",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .ok()
        };
        thread::spawn(move || {
            let slots = Arc::new(());
            while !running.load(Ordering::Acquire) {
                let Ok((socket, peer)) = listener.accept() else {
                    thread::sleep(Duration::from_millis(8));
                    continue;
                };
                if Arc::strong_count(&slots) > 10
                    || !socket
                        .local_addr()
                        .is_ok_and(|local| allowed(local, peer, &networks))
                {
                    continue;
                }
                let (guard, tls, tx, stopped) =
                    (slots.clone(), tls.clone(), tx.clone(), running.clone());
                thread::spawn(move || {
                    let _guard = guard;
                    if let Err(_err) = serve(socket, tls, tx, &stopped) {
                        #[cfg(test)]
                        eprintln!("tv: {_err}");
                    }
                });
            }
        });
        Ok(Self {
            stopped,
            advert,
            port,
            address,
        })
    }
}

fn serve(
    socket: TcpStream,
    tls: Arc<ServerConfig>,
    tx: mpsc::Sender<Request>,
    stopped: &AtomicBool,
) -> Result<()> {
    // Darwin inherits O_NONBLOCK from the listening socket. Each TLS
    // worker uses blocking I/O with bounded read and write timeouts.
    socket.set_nonblocking(false)?;
    socket.set_nodelay(true)?;
    socket.set_read_timeout(Some(Duration::from_secs(5)))?;
    socket.set_write_timeout(Some(Duration::from_secs(8)))?;
    let mut conn = StreamOwned::new(ServerConnection::new(tls)?, socket);
    let mut buf = [0; 8192];
    let mut used = 0;
    let start = Instant::now();
    loop {
        ensure!(start.elapsed().as_secs() < 8 && used < buf.len());
        let n = conn.read(&mut buf[used..])?;
        ensure!(n > 0);
        used += n;
        if buf[..used].windows(4).any(|s| s == b"\r\n\r\n") {
            break;
        }
    }
    let mut headers = [httparse::EMPTY_HEADER; 32];
    let mut req = httparse::Request::new(&mut headers);
    ensure!(req.parse(&buf[..used])?.is_complete());
    let path = req.path.unwrap_or("");
    let post = path == "/pair" || path.starts_with("/open/") || path.starts_with("/close/");
    ensure!(req.method == Some(if post { "POST" } else { "GET" }) && path.len() <= 200);
    let token = req
        .headers
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case("authorization"))
        .and_then(|h| std::str::from_utf8(h.value).ok())
        .and_then(|h| h.strip_prefix("Bearer "))
        .unwrap_or("");
    let (reply, rx) = mpsc::channel();
    tx.send(Request {
        path: path.to_owned(),
        token: token.to_owned(),
        reply,
    })
    .map_err(|_| anyhow::anyhow!("Arrêt"))?;
    let Response(status, body) = rx.recv_timeout(Duration::from_secs(185))?;
    ensure!(!stopped.load(Ordering::Acquire));
    let mime = if path.starts_with("/read/") {
        "application/octet-stream"
    } else {
        "application/json"
    };
    write!(
        conn,
        "HTTP/1.1 {status} Response\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n",
        body.len()
    )?;
    conn.write_all(&body)?;
    conn.conn.send_close_notify();
    conn.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restrict_to_interface_and_subnet() {
        let networks = [("192.168.10.2".parse().unwrap(), 0xffffff00)];
        let test = |local: &str, peer: &str| {
            allowed(local.parse().unwrap(), peer.parse().unwrap(), &networks)
        };
        assert!(test("192.168.10.2:1", "192.168.10.60:2"));
        assert!(!test("192.168.10.2:1", "192.168.11.60:2"));
        assert!(!test("10.0.0.1:1", "192.168.10.60:2"));
        assert!(!test("192.168.10.2:1", "8.8.8.8:2"));
    }
}
