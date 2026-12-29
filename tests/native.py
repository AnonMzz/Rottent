"""Run the portable Windows session sources against our isolated OpenVPN test peer."""
import base64
import json
import queue
import socket
import secrets
import os
import subprocess as sp
import tempfile
import threading
import time
from contextlib import ExitStack
from pathlib import Path
from tunnel import ROOT, OUT, CARGO, DATA, certs, make_torrent, bridge, assemble, extract, check_indexer


def exercise(tmp, image, helper, proto, cut=False):
    directory = tmp/(proto + ("-cut" if cut else ""))
    directory.mkdir()
    (directory/"available").write_bytes(b"\xff" * 8)
    config = certs(directory)
    lines = ["-----BEGIN OpenVPN Static key V1-----", *[secrets.token_hex(16) for _ in range(16)],
             "-----END OpenVPN Static key V1-----"]
    key = "\n".join(lines) + "\n"
    (directory/"channel.key").write_text(key)
    with (directory/"server.conf").open("a") as server:
        server.write("tls-crypt /keys/channel.key\nkeepalive 1 5\n")
    config += "<tls-crypt>\n" + key + "</tls-crypt>\n"
    downloads = directory/"files"
    downloads.mkdir()
    with ExitStack() as stack:
        def endpoint():
            sock = stack.enter_context(socket.socket(socket.AF_INET, socket.SOCK_STREAM if proto == "tcp" else socket.SOCK_DGRAM))
            sock.bind(("127.0.0.1", 0))
            if proto == "tcp":
                sock.listen(1)
            return sock

        def start(args):
            proc = sp.Popen(args, text=True, stdin=sp.PIPE, stdout=sp.PIPE, env={})
            stack.callback(proc.wait)
            stack.callback(proc.kill)
            return proc

        a, b = endpoint(), endpoint()
        server = start([OUT/"TestSession", OUT/"Image", image, directory, "127.0.0.1", str(a.getsockname()[1]), proto])
        print(proto, file=server.stdin, flush=True)
        first = directory/"new" if proto == "tcp" else downloads
        first.mkdir(exist_ok=True)
        previous = [downloads] if proto == "tcp" else []
        client = start([helper, first, "127.0.0.1", str(b.getsockname()[1]), proto, *previous])
        threading.Thread(target=bridge, args=(a, b, proto), daemon=True).start()
        inbox = queue.Queue()

        def reader():
            for line in client.stdout:
                inbox.put(json.loads(line))
            inbox.put(None)

        threading.Thread(target=reader, daemon=True).start()

        def send(**command):
            print(json.dumps(command), file=client.stdin, flush=True)

        def wait_for(pred):
            until = time.time() + 35
            while time.time() < until:
                event = inbox.get(timeout=35)
                assert event and event["event"] not in ("failed", "fatal"), (event,server.poll(),client.poll())
                if pred(event):
                    return event
            raise TimeoutError()

        torrent, digest = make_torrent()
        login = base64.b64encode(b"test\nlocal-fixture\n").decode()
        print(proto, base64.b64encode(config.encode()).decode(), login, sep="\n", file=client.stdin, flush=True)
        wait_for(lambda e: e["event"] == "ready")
        check_indexer(proto, lambda command: send(**command), wait_for)
        print(proto, "native tunnel ready")
        (downloads/"Transfert de test").mkdir(exist_ok=True)
        cmd = dict(op="start", id=digest, directory="Transfert de test", source={"Torrent": base64.b64encode(torrent).decode()})
        if previous:
            cmd["volume"] = 1
        if not cut:
            send(op="limits", download=65536, upload=16384, no_upload=True)
        send(**cmd)
        wait_for(lambda e: 0 < e["done"] < len(DATA))
        if not cut:
            started = time.monotonic()
            limited = wait_for(lambda e: time.monotonic() - started > 2.2)
            assert limited["done"] < 512 * 1024 and limited["upload"] == 0, limited
            send(op="limits", download=0, upload=0, no_upload=False)
            print("Native receive cap and upload toggle verified")
        if cut:
            server.kill()
            server.wait()
            until = time.time() + 22
            while time.time() < until:
                event = inbox.get(timeout=22)
                assert event and not event.get("finished"), event
                if event.get("event") == "fatal":
                    assert event["reason"] == "disconnected", event
                    client.wait(timeout=5)
                    print(proto, "native tunnel loss detected, transfer stopped")
                    return
            raise TimeoutError("transfer did not stop after tunnel loss")
        send(op="stop", id=digest)
        time.sleep(0.5)
        send(**cmd)
        wait_for(lambda e: any(p["address"] == "10.44.0.1:6881" and p["received"] > 0 for p in e["peers"]))
        wait_for(lambda e: e["finished"])
        assert (downloads/"Transfert de test"/"test.bin").read_bytes() == DATA
        send(op="quit")
        client.wait(timeout=12)
        print(proto, "native transfer, pause and resume verified")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as work:
        tmp = Path(work)
        helper = tmp/"session"
        sp.run(["go", "build", "-tags=disable_libutp,nosqlite", "-o", helper, "."],
               cwd=ROOT/"native/windows", check=True, env={**os.environ, "CGO_ENABLED":"0"})
        packages = tmp/"packages"
        packages.mkdir()
        extract(packages)
        rd = assemble(packages, (ROOT/"tests/server.sh").read_bytes())
        rd.add("auth.sh", (ROOT/"tests/auth.sh").read_bytes(), 0o100755)
        rd.copy(CARGO/"examples/fixture", "bin/fixture")
        rd.finish(tmp/"server.gz")
        for proto in ["udp", "tcp"]:
            exercise(tmp, tmp/"server.gz", helper, proto)
            exercise(tmp, tmp/"server.gz", helper, proto, cut=True)
