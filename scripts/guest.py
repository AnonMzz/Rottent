"""Build the private ARM64 kernel and initramfs from pinned Alpine packages."""
import gzip
import hashlib
import io
import os
from pathlib import Path
import stat
import struct
import subprocess
import tempfile
import zlib

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "target/native"
CARGO = OUT / "cargo/aarch64-unknown-linux-musl/release"
REPO = "https://dl-cdn.alpinelinux.org/alpine/v3.25/main/aarch64"
OUT.mkdir(exist_ok=True, parents=True)


def extract(dest):
    for line in (ROOT / "native/alpine.sha256").read_text().splitlines():
        digest, name = line.split()
        pkg = OUT / name
        if not pkg.exists():
            subprocess.run(["curl", "-fsSL", "--retry", "3", f"{REPO}/{name}", "-o", pkg], check=True)
        if hashlib.sha256(pkg.read_bytes()).hexdigest() != digest:
            raise ValueError(f"Incorrect SHA-256 for {name}")
        subprocess.run(["tar", "-xf", pkg, "-C", dest, "--exclude=.*"], check=True)


class Ramdisk:
    def __init__(self):
        self.data = io.BytesIO()
        self.entries = set()

    def add(self, name, data=b"", mode=0o100644):
        if name in self.entries:
            return
        if "/" in name:
            self.add(name.rsplit("/", 1)[0], mode=0o40755)
        self.entries.add(name)
        values = [len(self.entries), mode, 0, 0, 1, 0, len(data), 0, 0, 0, 0, len(name)+1, 0]
        self.data.write(b"070701" + "".join(f"{n:08x}" for n in values).encode())
        for chunk in (name.encode()+b"\0", data):
            self.data.write(chunk)
            self.data.write(b"\0" * (-self.data.tell() % 4))

    def copy(self, path, name):
        if path.is_symlink():
            self.add(name, os.readlink(path).encode(), stat.S_IFLNK | 0o777)
        elif path.is_file():
            self.add(name, path.read_bytes(), path.stat().st_mode)

    def finish(self, path):
        self.add("TRAILER!!!", mode=0)
        path.write_bytes(gzip.compress(self.data.getvalue(), compresslevel=3, mtime=0))


def assemble(packages, startup=None):
    image = (packages/"boot/vmlinuz-virt").read_bytes()
    offset = struct.unpack_from("<I", image, 8)[0]
    kernel = zlib.decompress(image[offset:], wbits=31)
    assert kernel[56:60] == b"ARM\x64"
    (OUT/"Image").write_bytes(kernel)
    rd = Ramdisk()
    for name in "sys proc dev run tmp downloads usr/bin".split():
        rd.add(name, mode=0o40755)
    for pattern in ("lib/*.so*", "usr/lib/*.so*", "etc/ssl/certs/ca-certificates.crt",
                    "sbin/ip", "usr/sbin/nft", "usr/sbin/openvpn", "bin/busybox", "bin/bash", "bin/setpriv"):
        for path in packages.glob(pattern):
            rd.copy(path, path.relative_to(packages).as_posix())
    rd.add("etc/resolv.conf", b"nameserver 1.1.1.1\n")
    rd.add("etc/hosts", b"127.0.0.1 localhost\n")
    rd.add("etc/passwd", b"root:x:0:0:root:/run:/bin/sh\n")
    rd.add("etc/group", b"root:x:0:\n")
    modules = ["rng-core", "virtio-rng", "virtio_balloon", "fuse", "virtiofs", "vsock",
               "vmw_vsock_virtio_transport_common", "vmw_vsock_virtio_transport", "tun", "nf_tables"]
    for i, module in enumerate(modules):
        path = next(packages.glob(f"lib/modules/**/{module}.ko.gz"))
        rd.add(f"modules/{i:02}-{module}.ko", gzip.decompress(path.read_bytes()))
    for exe in ["channel", "rottent-engine"]:
        rd.copy(CARGO/exe, "bin/"+exe)
    rd.copy(OUT/"rottent-cloud", "bin/rottent-cloud")
    rd.add("init", (ROOT/"native/init").read_bytes(), 0o100755)
    rd.add("start.sh", startup or (ROOT/"worker/start.sh").read_bytes(), 0o100755)
    return rd


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(dir=OUT) as work:
        extract(work)
        assemble(Path(work)).finish(OUT/"guest.gz")
