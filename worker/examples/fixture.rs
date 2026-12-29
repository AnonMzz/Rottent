// Local integration test only. Serve one synthetic 1 MiB file through an OpenVPN server.
#[path = "../src/relay.rs"]
mod relay;
use std::{
    io::{self, Read, Write},
    net::{TcpListener, TcpStream, UdpSocket},
    thread,
    time::Duration,
};

fn peer(mut client: TcpStream) -> io::Result<()> {
    let mut hello = [0; 68];
    client.read_exact(&mut hello)?;
    hello[20..28].fill(0);
    hello[48..].copy_from_slice(b"-RT0001-123456789012");
    client.write_all(&hello)?;
    // On the second boot the fixture only serves pieces missing on disk.
    let mut available = [0; 8];
    std::fs::File::open("/keys/available")?.read_exact(&mut available)?;
    client.write_all(b"\0\0\0\x09\x05")?;
    client.write_all(&available)?;
    client.write_all(b"\0\0\0\x01\x01")?;
    loop {
        let mut size = [0; 4];
        client.read_exact(&mut size)?;
        let mut msg = vec![0; u32::from_be_bytes(size).min(65536) as usize];
        client.read_exact(&mut msg)?;
        if msg.first() == Some(&6) && msg.len() == 13 {
            let index = u32::from_be_bytes(msg[1..5].try_into().unwrap()) as usize;
            if index >= 64 || available[index / 8] & (0x80 >> (index % 8)) == 0 {
                return Err(io::Error::other("piece unavailable"));
            }
            let count = u32::from_be_bytes(msg[9..].try_into().unwrap()).min(16384);
            thread::sleep(Duration::from_millis(45));
            client.write_all(&(count + 9).to_be_bytes())?;
            client.write_all(&[7])?;
            client.write_all(&msg[1..9])?;
            client.write_all(
                &(0..count)
                    .map(|i| (i as u8).wrapping_add(msg[8]))
                    .collect::<Vec<_>>(),
            )?;
        }
    }
}

fn main() -> io::Result<()> {
    let tracker = TcpListener::bind("10.44.0.1:8080")?;
    let seeder = TcpListener::bind("10.44.0.1:6881")?;
    thread::spawn(move || {
        for mut c in tracker.incoming().flatten() {
            let mut buf = [0; 8192];
            let _ = c.read(&mut buf);
            if buf.starts_with(b"GET /indexer/api?t=search&q=demo ") {
                let _ = c.write_all(b"HTTP/1.0 200 OK\r\n\r\n<rss><channel/></rss>");
                continue;
            }
            if buf.starts_with(b"GET /download ") {
                let _ = c.write_all(b"HTTP/1.0 302 Found\r\nLocation: /file.torrent\r\n\r\n");
                continue;
            }
            let _ = c.write_all(
                b"HTTP/1.0 200 OK\r\n\r\nd8:intervali30e5:peers6:\x0a\x2c\x00\x01\x1a\xe1e",
            );
        }
    });
    thread::spawn(move || {
        for c in seeder.incoming().flatten() {
            thread::spawn(move || {
                let _ = peer(c);
            });
        }
    });
    let channel = relay::host(4101)?;
    if std::env::args().nth(1).as_deref() == Some("tcp") {
        relay::tcp(channel, TcpStream::connect("127.0.0.1:1194")?)
    } else {
        let local = UdpSocket::bind("127.0.0.1:0")?;
        local.connect("127.0.0.1:1194")?;
        relay::udp(channel, local, b"fixture-ready")
    }
}
