use std::{
    fs::File,
    io::{self, Read, Write},
    net::{TcpStream, UdpSocket},
    os::fd::FromRawFd,
    process, thread,
};
pub fn host(port: u32) -> io::Result<File> {
    // SAFETY: socket returns a new owned fd. The zeroed sockaddr_vm contains
    // only C integers and padding, and lives through the blocking connect.
    unsafe {
        let fd = libc::socket(libc::AF_VSOCK, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0);
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let channel = File::from_raw_fd(fd);
        let mut addr: libc::sockaddr_vm = std::mem::zeroed();
        addr.svm_family = libc::AF_VSOCK as _;
        addr.svm_cid = libc::VMADDR_CID_HOST;
        addr.svm_port = port;
        if libc::connect(fd, (&raw const addr).cast(), size_of_val(&addr) as _) != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(channel)
    }
}

pub fn udp(mut host: File, local: UdpSocket, first: &[u8]) -> io::Result<()> {
    let mut buffer = [0; 65535];
    let mut reader = host.try_clone()?;
    let listener = local.try_clone()?;
    thread::spawn(move || {
        let mut packet = [0; 65535];
        let mut size = [0; 2];
        while reader.read_exact(&mut size).is_ok() {
            let frame = &mut packet[..u16::from_be_bytes(size) as usize];
            if reader.read_exact(frame).is_err() || listener.send(frame).is_err() {
                break;
            }
        }
        process::exit(1)
    });
    let mut n = first.len();
    buffer[..n].copy_from_slice(first);
    loop {
        host.write_all(&(n as u16).to_be_bytes())?;
        host.write_all(&buffer[..n])?;
        n = local.recv(&mut buffer)?;
    }
}

pub fn tcp(mut host: File, mut client: TcpStream) -> io::Result<()> {
    client.set_nodelay(true)?;
    let mut inbound = host.try_clone()?;
    let mut dest = client.try_clone()?;
    thread::spawn(move || {
        let _ = io::copy(&mut inbound, &mut dest);
        process::exit(1)
    });
    io::copy(&mut client, &mut host)?;
    Ok(())
}
