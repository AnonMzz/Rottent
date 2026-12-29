"""Exercise the bundled client against a separate, local-only OpenVPN appliance."""
import base64
import hashlib
import json
import os
from pathlib import Path
import queue
import select
import socket
import subprocess as sp
import sys
import tempfile
import threading
import time
from contextlib import ExitStack

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from guest import assemble, extract, OUT, ROOT, CARGO

DATA = bytes(range(256)) * 4096
PIECE = 16384
SERVER = "10.44.0.1"
APP = ROOT/"dist/Rottent.app/Contents/Resources/Session"


def certs(folder):
    def openssl(*args):
        sp.run(["openssl", *args], cwd=folder, check=True, stderr=sp.DEVNULL)

    openssl("req", "-new", "-nodes", "-x509", "-newkey", "rsa:2048",
            "-days", "1", "-subj", "/CN=Test", "-keyout", "ca.key", "-out", "ca.crt")
    for kind in ("server", "client"):
        openssl("req", "-new", "-nodes", "-newkey", "rsa:2048", "-subj",
                f"/CN={kind}", "-keyout", kind+".key", "-out", kind+".csr")
        (folder/"ext").write_text(f"extendedKeyUsage={kind}Auth\nkeyUsage=digitalSignature,keyEncipherment\nsubjectAltName=IP:10.44.0.1\n")
        openssl("x509", "-req", "-CA", "ca.crt", "-CAkey", "ca.key", "-CAcreateserial",
                "-in", kind+".csr", "-days", "1", "-extfile", "ext", "-out", kind+".crt")
    (folder/"server.conf").write_text("""dev tun
server 10.44.0.0 255.255.255.0
topology subnet
disable-dco
dh none
ca /keys/ca.crt
cert /keys/server.crt
key /keys/server.key
script-security 2
auth-user-pass-verify /auth.sh via-file
""")
    return "".join(f"<{tag}>\n{(folder/file).read_text()}</{tag}>\n"
                   for tag, file in [("ca", "ca.crt"), ("cert", "client.crt"), ("key", "client.key")])


def make_torrent():
    hashes = b"".join(hashlib.sha1(DATA[i:i+PIECE]).digest() for i in range(0, len(DATA), PIECE))
    info = (b"d6:lengthi1048576e4:name8:test.bin12:piece lengthi16384e6:pieces1280:"
            + hashes + b"7:privatei1ee")
    tracker = f"http://{SERVER}:8080/announce".encode()
    torrent = b"d8:announce%d:" % len(tracker) + tracker + b"4:info" + info + b"e"
    return torrent, hashlib.sha1(info).hexdigest()


def bridge(a, b, proto):
    try:
        if proto == "tcp":
            a, b = a.accept()[0], b.accept()[0]
        else:
            hello, server = a.recvfrom(1024)
            assert hello == b"fixture-ready"
        client = None
        while True:
            for src in select.select([a, b], [], [], 30)[0]:
                dst = b if src is a else a
                if proto == "tcp":
                    data = src.recv(65536)
                    if not data:
                        return
                    dst.sendall(data)
                else:
                    data, addr = src.recvfrom(65536)
                    if src is b:
                        client = addr
                    else:
                        server = addr
                    dst.sendto(data, client if src is a else server)
    except (OSError,ValueError):
        return


def check_indexer(proto, send, wait_for):
    for request, path, expected in [
        (1, "indexer/api?t=search&q=demo", {"data": base64.b64encode(b"<rss><channel/></rss>").decode()}),
        (2, "download", {"redirect": "/file.torrent"}),
    ]:
        send(dict(op="fetch", request=request, url=f"http://{SERVER}:8080/{path}", torrent=request == 2))
        fetched = wait_for(lambda e: e["event"] == "fetched")
        assert fetched["request"] == request and fetched["response"] == expected, fetched
    print(proto, "indexer and redirect through VPN verified", flush=True)


def check_cloud(downloads, send, wait_for, torrent, digest):
    before = set(downloads.iterdir())
    config = dict(endpoint=f"https://{SERVER}:8443", region="auto", bucket="fixture",
                  access="local-test", secret="test", password="demo", encrypt=True)
    key = "demo/00000001.rottent-aes"

    def run(action, **params):
        send(dict(op="cloud", request=7, task=dict(action=action, config=config, **params)))
        event = wait_for(lambda e: e["event"] == "cloud" and e["finished"])
        assert event["request"] == 7 and not event.get("error"), (action, event)
        return event

    run("put", id=digest, source={"Torrent": base64.b64encode(torrent).decode()}, prefix="demo/")
    assert set(downloads.iterdir()) == before
    obj, = run("list")["objects"]
    assert obj["key"] == key and obj["size"] > len(DATA) and obj["name"] == "test.bin"
    out = downloads/".rottent-test"
    out.mkdir()
    assert run("get", key=key, output=out.name)["name"] == "test.bin"
    assert (out/"data").read_bytes() == DATA
    run("delete", key=key)
    assert not run("list")["objects"]
    mirror = downloads/"Mirror"
    mirror.mkdir()
    run("put", id=digest, source={"Torrent": base64.b64encode(torrent).decode()}, prefix="demo/", mirror=mirror.name)
    assert (mirror/"test.bin").read_bytes() == DATA
    assert run("list")["objects"][0]["key"] == key
    print("S3 over VPN verified: encrypted upload without disk, list, restore, delete and dual destination", flush=True)


def exercise(tmp, proto, server_image, client_image, config, interrupt=False, recovery=False):
    downloads = tmp/"downloads"
    downloads.mkdir(mode=0o700, exist_ok=True)
    with ExitStack() as stack:
        def spawn(name, image, folder, *previous):
            sock = stack.enter_context(socket.socket(socket.AF_INET, socket.SOCK_STREAM if proto == "tcp" else socket.SOCK_DGRAM))
            sock.bind(("127.0.0.1", 0))
            if proto == "tcp":
                sock.listen(1)
            runtime = OUT if name == "TestSession" else APP
            p = sp.Popen([runtime/name, runtime/"Image", image, folder, "127.0.0.1", str(sock.getsockname()[1]), proto, *previous],
                         text=True, stdin=sp.PIPE, stdout=sp.PIPE, env={})
            stack.callback(p.wait)
            stack.callback(p.kill)
            return p, sock

        server, a = spawn("TestSession", server_image, tmp)
        print(proto, file=server.stdin, flush=True)
        if recovery:
            b = stack.enter_context(socket.socket(socket.AF_INET, socket.SOCK_DGRAM))
            b.bind(("127.0.0.1", 0))
            threading.Thread(target=bridge, args=(a, b, proto), daemon=True).start()
            (tmp/"local.ovpn").write_text(f"remote 192.0.2.1 {b.getsockname()[1]} udp\nauth-user-pass\n{config}")
            (tmp/"local.torrent").write_bytes(make_torrent()[0])
            probe = tmp/"probe"
            probe.mkdir()
            for name in ("Image", "RottentSession"):
                (probe/name).symlink_to(APP/name)
            (probe/"guest.gz").symlink_to(client_image)
            sp.run(["cargo", "test", "--locked", "engine::recovery::transfer_survives_tunnel_loss",
                    "--", "--ignored", "--exact"], cwd=ROOT, check=True, timeout=90,
                   env={**os.environ, "ROTTENT_TEST_FIXTURE": str(tmp)})
            assert (tmp/"recovered").exists()
            print("GPUI automatic reconnect, kill switch and final file verified", flush=True)
            return
        # Switch the default directory between the two TCP sessions.
        switched = proto == "tcp" and not interrupt
        if switched:
            (tmp/"new").mkdir()
            client, b = spawn("RottentSession", client_image, tmp/"new", downloads)
        else:
            client, b = spawn("RottentSession", client_image, downloads)
        threading.Thread(target=bridge, args=(a, b, proto), daemon=True).start()
        inbox = queue.Queue()

        def reader():
            for line in client.stdout:
                inbox.put(json.loads(line))
            inbox.put(None)

        threading.Thread(target=reader, daemon=True).start()

        def send(command):
            print(json.dumps(command), file=client.stdin, flush=True)

        def wait_for(pred):
            until = time.time() + 22
            while time.time() < until:
                event = inbox.get(timeout=22)
                assert event and event["event"] != "failed", (event,server.poll(),client.poll())
                if pred(event):
                    return event
                assert event["event"] != "fatal", event
            raise TimeoutError()

        torrent, digest = make_torrent()
        login = base64.b64encode(b"test\nlocal-fixture\n").decode()
        print(proto, base64.b64encode(config.encode()).decode(), login, sep="\n", file=client.stdin, flush=True)
        wait_for(lambda e: e["event"] == "ready")
        check_indexer(proto, send, wait_for)
        print(proto, "OpenVPN ready", flush=True)
        if proto == "udp":
            check_cloud(downloads, send, wait_for, torrent, digest)
        (downloads/"Transfert de test").mkdir(exist_ok=True)
        start = dict(op="start", id=digest, directory="Transfert de test", source={"Torrent": base64.b64encode(torrent).decode()})
        if switched:
            start["volume"] = 1
        send(start)
        wait_for(lambda e: not e["checking"] and 0 < e["done"] < len(DATA))
        if interrupt:
            send(dict(op="quit"))
            client.wait(timeout=6)
            partial = (downloads/"Transfert de test"/"test.bin").read_bytes()
            available = bytearray(b"\xff" * 8)
            for index, offset in enumerate(range(0, len(DATA), PIECE)):
                if partial[offset:offset+PIECE] == DATA[offset:offset+PIECE]:
                    available[index // 8] &= ~(0x80 >> (index % 8))
            saved = 64 - sum(bin(x).count("1") for x in available)
            assert 0 < saved < 64, saved
            (tmp/"available").write_bytes(available)
            print(proto, f"restarting with {saved} local pieces unavailable from the peer", flush=True)
            return
        if proto == "udp":
            send(dict(op="stop", id=digest))
            time.sleep(1)
            send(start)
        wait_for(lambda e: any(p["address"] == SERVER + ":6881" and (p["download"] or 0) > 0
                               and p["received"] > 0 for p in e["peers"]))
        print(proto, "peer address and rate verified", flush=True)
        wait_for(lambda e: e["finished"])
        assert (downloads/"Transfert de test"/"test.bin").read_bytes() == DATA
        if switched:
            assert not (tmp/"new"/"Transfert de test").exists()
        print(proto, "pause and resume verified" if proto == "udp" else "cold restart verified", flush=True)
        if proto == "udp":
            # Exercise loss while a second transfer is actively receiving data.
            for path in (downloads/"Transfert de test").iterdir():
                path.unlink()
            send(start)
            wait_for(lambda e: 0 < e["done"] < len(DATA))
            (downloads/"cut-test").touch()
            wait_for(lambda e: e.get("reason") == "disconnected")
            assert (downloads/"isolation").read_text().strip() == "blocked"
            print("Kill switch verified",flush=True)
        else:
            send(dict(op="quit"))
        client.wait(timeout=6)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as work:
        tmp = Path(work)
        packages = tmp/"packages"
        packages.mkdir()
        extract(packages)
        rd = assemble(packages, (ROOT/"tests/server.sh").read_bytes())
        rd.add("auth.sh", (ROOT/"tests/auth.sh").read_bytes(), 0o100755)
        rd.copy(CARGO/"examples/fixture", "bin/fixture")
        sp.run(["go", "build", "-o", str(tmp/"s3fixture"), str(ROOT/"tests/s3fixture.go")],
               cwd=ROOT/"native/windows", env={**os.environ, "GOOS":"linux", "GOARCH":"arm64", "CGO_ENABLED":"0"}, check=True)
        rd.copy(tmp/"s3fixture", "bin/s3fixture")
        rd.finish(tmp/"server.gz")
        script = (ROOT/"worker/start.sh").read_text()
        probe = (ROOT/"tests/probe.sh").read_text()
        script = script.replace("        engine=$!", "        engine=$!\n" + probe)

        for proto in ["udp", "tcp"]:
            directory = tmp/proto
            directory.mkdir()
            (directory/"available").write_bytes(b"\xff" * 8)
            config = certs(directory)
            if proto == "udp":
                probe_image = assemble(packages, script.encode())
                probe_image.copy(directory/"ca.crt", "etc/ssl/certs/test-ca.crt")
                probe_image.finish(tmp/"probe.gz")
            image = tmp/"probe.gz" if proto == "udp" else APP/"guest.gz"
            if proto == "tcp":
                exercise(directory, proto, tmp/"server.gz", image, config, interrupt=True)
            else:
                exercise(directory, proto, tmp/"server.gz", image, config, recovery=True)
            exercise(directory, proto, tmp/"server.gz", image, config)
