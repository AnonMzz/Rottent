"""Exercise the bundled client against a separate, local-only OpenVPN appliance."""
import base64
import hashlib
import http.server
import json
import os
from pathlib import Path
import queue
import select
import socket
import ssl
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
        (folder/"ext").write_text(f"extendedKeyUsage={kind}Auth\nkeyUsage=digitalSignature,keyEncipherment\nsubjectAltName=IP:10.44.0.1,IP:127.0.0.1\n")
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


def make_torrent(name=b"test.bin"):
    hashes = b"".join(hashlib.sha1(DATA[i:i+PIECE]).digest() for i in range(0, len(DATA), PIECE))
    info = (b"d6:lengthi1048576e4:name%d:%s12:piece lengthi16384e6:pieces1280:" % (len(name), name)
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
    prefix = "Rottent/0123456789abcdef0123456789abcdef/"
    key = prefix + "00000001.rottent-aes"

    def run(action, endpoint=config["endpoint"], disk_full=False, **params):
        task = dict(action=action, config=dict(config, endpoint=endpoint), **params)
        send(dict(op="cloud", request=7, task=task))
        samples = []
        def terminal(e):
            if e["event"] != "cloud":
                return False
            if e.get("finished"):
                return True
            samples.append(e)
            return False
        event = wait_for(terminal)
        if disk_full:
            assert event["reason"] == "disk_full" and "Disque plein" in event["error"], event
            return event
        assert event["request"] == 7 and not event.get("error"), (action, event)
        if action == "put":
            assert samples[0].get("files") == ["test.bin"], samples[0]
            assert any(0 < s["done"] < s["total"] and s["download"] > 0 for s in samples), samples
            assert any(s.get("eta_seconds", 0) > 0 for s in samples), samples
            assert any(s["upload"] > 0 and s["confirmed"] == s["total"] for s in samples), samples
            peers = [p for s in samples for p in s.get("peers", [])]
            assert any(p["address"] == "10.44.0.1:6881" and p["received"] > 0
                       and (p.get("download") or 0) > 0 for p in peers), peers
            assert not any(p.get("upload") for p in peers), peers
        return event

    def check_video(endpoint):
        send(dict(op="cloud", request=77, task=dict(action="video", config=dict(config, endpoint=endpoint), key=key)))
        def frame():
            return wait_for(lambda e: e.get("request") == 77)
        opened = frame()
        assert opened.get("total") == len(DATA), opened
        assert 0 < opened["preloaded"] < 100 and not opened.get("preload_limited"), opened
        # No decoder request yet. The encrypted object must finish loading on its own.
        assert frame()["preloaded"] == 100
        for offset in (len(DATA) - 73, 0, 71511):
            send(dict(op="video_read", request=77, offset=offset, cache_only=offset != 0))
            block = frame()
            assert block["offset"] == offset and base64.b64decode(block["video"]) == DATA[offset:(256<<10) if offset==0 else len(DATA)]
        send(dict(op="cancel_cloud", request=77))
        stopped = frame()
        assert stopped["finished"] and stopped["cancelled"] and not stopped.get("error"), stopped

    # Only the host can reach this loopback address. The VPN's HTTPS
    # fixture rejects writes and can read the resulting test ciphertext.
    def upload(index, parallel=1, **params):
        objects = []
        video_ranges = []
        barrier = threading.Barrier(parallel, timeout=14)
        paths = {f"/fixture/job-{n}/00000001.rottent-aes" for n in range(parallel)}

        class Direct(http.server.BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def do_HEAD(self):
                assert self.path == "/fixture/" + key
                assert self.headers["Authorization"].startswith("AWS4-HMAC-SHA256 ")
                self.send_response(200)
                self.send_header("Content-Length", str(len(objects[0])))
                self.send_header("ETag", '"fixture"')
                self.send_header("Last-Modified", self.date_time_string())
                self.end_headers()

            def do_GET(self):
                assert self.path == "/fixture/" + key
                assert self.headers["Authorization"].startswith("AWS4-HMAC-SHA256 ")
                assert self.headers["If-Match"] == '"fixture"'
                start, end = map(int, self.headers["Range"].removeprefix("bytes=").split("-"))
                data = objects[0]
                assert 0 <= start <= end < len(data)
                video_ranges.append((start, end))
                if start == 0:
                    assert end + 1 <= (384 << 10)
                self.send_response(206)
                self.send_header("Content-Range", f"bytes {start}-{end}/{len(data)}")
                self.send_header("Content-Length", str(end-start+1))
                self.send_header("ETag", '"fixture"')
                self.send_header("Last-Modified", self.date_time_string())
                self.end_headers()
                self.wfile.write(data[start:end+1])

            def do_PUT(self):
                if parallel == 1:
                    assert self.path == "/fixture/" + key
                else:
                    paths.remove(self.path)
                assert self.headers["Authorization"].startswith("AWS4-HMAC-SHA256 ")
                size = int(self.headers["Content-Length"])
                assert len(DATA) < size <= 2 << 20
                body = self.rfile.read(size)
                assert len(body) == size and body.startswith(b"ROTAES02") and b"test.bin" not in body
                objects.append(body)
                # Hold each PUT open until every torrent has reached the bucket.
                barrier.wait()
                self.send_response(200)
                self.send_header("ETag", '"fixture"')
                self.end_headers()

        directory = downloads.parent
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.load_cert_chain(directory/"server.crt", directory/"server.key")
        with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Direct) as server:
            server.socket = context.wrap_socket(server.socket, server_side=True)
            threading.Thread(target=server.serve_forever, daemon=True).start()
            try:
                if parallel > 1:
                    pending = set()
                    for n in range(parallel):
                        data, job_id = make_torrent(f"file-{n}.bin".encode())
                        cfg = dict(config, endpoint=f"https://127.0.0.1:{server.server_port}")
                        task = dict(action="put", config=cfg, id=job_id, prefix=f"job-{n}/",
                                    source={"Torrent": base64.b64encode(data).decode()})
                        send(dict(op="cloud", request=100+n, task=task))
                        pending.add(100+n)
                    while pending:
                        result = wait_for(lambda e: e.get("request") in pending and e.get("finished"))
                        assert not result.get("error"), result
                        pending.remove(result["request"])
                    assert not paths and len(objects) == parallel
                    print(f"{parallel} concurrent encrypted S3 uploads verified", flush=True)
                    return
                run("put", endpoint=f"https://127.0.0.1:{server.server_port}", id=digest,
                    source={"Torrent": base64.b64encode(torrent).decode()}, prefix=prefix, **params)
                if index == 1:
                    check_video(f"https://127.0.0.1:{server.server_port}")
                    assert video_ranges == [(0, (384 << 10)-1), (384 << 10, len(objects[0])-1)], video_ranges
            finally:
                server.shutdown()
        body, = objects
        (directory/f"direct-{index}").write_bytes(body)

    upload(0, parallel=5)
    upload(1)
    assert set(downloads.iterdir()) == before
    obj, = run("list")["objects"]
    assert obj["key"] == key and obj["size"] > len(DATA) and obj["name"] == "test.bin"
    assert set(downloads.iterdir()) == before
    print("Encrypted video preload, cached seeks and cancellation verified outside VPN", flush=True)
    if (downloads/"disk-test").is_dir():
        run("get", key=key, output=".rottent-disk-test", disk_full=True)
        run("put", endpoint="https://127.0.0.1:1", id=digest, mirror="mirror-test", disk_full=True,
            source={"Torrent": base64.b64encode(torrent).decode()}, prefix="demo/")
        print("Disk full verified during encrypted S3 restore and local mirror", flush=True)
    out = downloads/".rottent-test"
    out.mkdir()
    assert run("get", key=key, output=out.name)["name"] == "test.bin"
    assert (out/"data").read_bytes() == DATA
    run("delete", key=key)
    assert not run("list")["objects"]
    mirror = downloads/"Mirror"
    mirror.mkdir()
    upload(2, mirror=mirror.name)
    assert (mirror/"test.bin").read_bytes() == DATA
    assert run("list")["objects"][0]["key"] == key
    run("purge", prefix=prefix, files=[""], completed=1)
    assert not run("list")["objects"] and (mirror/"test.bin").read_bytes() == DATA
    send(dict(op="release", id=digest))
    assert wait_for(lambda e: e.get("event") == "released")["id"] == digest
    print("Verified removal of encrypted S3 copy only and release acknowledgement", flush=True)
    print("Direct HTTPS upload verified (S3 only and dual), VPN list, restore, delete and peer verified", flush=True)


def exercise(tmp, proto, server_image, client_image, config, interrupt=False, recovery=False):
    downloads = tmp/"downloads"
    downloads.mkdir(mode=0o700, exist_ok=True)
    if proto == "udp" and not recovery:
        (downloads/"disk-test").mkdir()
        (downloads/"mirror-test").mkdir()
        (downloads/".rottent-disk-test").mkdir()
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
                assert event, (event,server.poll(),client.poll())
                if pred(event):
                    return event
                assert event["event"] not in ("failed", "fatal"), event
            raise TimeoutError()

        torrent, digest = make_torrent()
        login = base64.b64encode(b"test\nlocal-fixture\n").decode()
        print(proto, base64.b64encode(config.encode()).decode(), login, sep="\n", file=client.stdin, flush=True)
        wait_for(lambda e: e["event"] == "ready")
        check_indexer(proto, send, wait_for)
        print(proto, "OpenVPN ready", flush=True)
        start = dict(op="start", id=digest, directory="Transfert de test", source={"Torrent": base64.b64encode(torrent).decode()})
        if proto == "udp":
            send(dict(start, directory="disk-test"))
            failed = wait_for(lambda e: e["event"] == "failed" or e.get("finished"))
            assert failed == dict(event="failed", id=digest, reason="disk_full"), failed
            print("Local torrent disk full verified", flush=True)
            check_cloud(downloads, send, wait_for, torrent, digest)
        (downloads/"Transfert de test").mkdir(exist_ok=True)
        if switched:
            start["volume"] = 1
        if proto == "udp":
            send(dict(op="limits", download=65536, upload=16384, no_upload=True))
        send(start)
        wait_for(lambda e: not e["checking"] and 0 < e["done"] < len(DATA))
        if proto == "udp":
            started = time.monotonic()
            limited = wait_for(lambda e: time.monotonic() - started > 2.2)
            assert limited["done"] < 512 * 1024 and limited["upload"] == 0, limited
            send(dict(op="limits", download=0, upload=0, no_upload=True))
            print("BitTorrent receive cap and disabled peer upload verified", flush=True)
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
            # Cut the tunnel during a cloud-only torrent, before its single
            # PUT can start. The authorized upload path cannot serve peers.
            task = dict(action="put", id=digest, source=start["source"], prefix="demo/",
                        config=dict(endpoint="https://127.0.0.1:1", region="auto",
                                    bucket="fixture", access="test", secret="test"))
            send(dict(op="cloud", request=8, task=task))
            wait_for(lambda e: e["event"] == "cloud" and 0 < e.get("done", 0) < len(DATA))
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
