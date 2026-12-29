// Private virtio streams. The host chooses the single VPN destination, never the guest.
use std::{
    fs::File,
    io,
    net::{TcpListener, UdpSocket},
    os::unix::process::CommandExt,
    process::{Command, Stdio},
    thread,
    time::Duration,
};

#[path = "../relay.rs"]
mod relay;
use relay::host;

fn udp(host: File) -> io::Result<()> {
    let local = UdpSocket::bind("127.0.0.1:11940")?;
    std::fs::write("/run/relay-ready", [])?;
    let mut buffer = [0; 65535];
    let (n, src) = local.recv_from(&mut buffer)?;
    local.connect(src)?;
    relay::udp(host, local, &buffer[..n])
}

fn tcp(host: File) -> io::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:11940")?;
    std::fs::write("/run/relay-ready", [])?;
    let (client, _) = listener.accept()?;
    relay::tcp(host, client)
}

fn main() -> io::Result<()> {
    match std::env::args().nth(1).as_deref() {
        Some("control") => {
            for _ in 0..100 {
                if let Ok(fd) = host(4100) {
                    return Err(Command::new("/bin/bash")
                        .arg("/start.sh")
                        .stdin(Stdio::from(fd.try_clone()?))
                        .stdout(Stdio::from(fd))
                        .exec());
                }
                thread::sleep(Duration::from_millis(50));
            }
            Err(io::Error::other("no control channel"))
        }
        Some("udp") => udp(host(4101)?),
        Some("tcp") => tcp(host(4101)?),
        _ => Err(io::Error::other("invalid channel")),
    }
}
