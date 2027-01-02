"""Smoke-test a manual release in a temporary home with a legacy queue."""
import hashlib
import json
import os
from pathlib import Path
import plistlib
import subprocess as sp
import sys
import tempfile
import time
import zipfile


def close_window(app, exe):
    if sys.platform == "win32":
        close = f"$p = Get-Process -Id {app.pid}; " + (
            "for ($i=0; $i -lt 100; $i++) { $p.Refresh(); "
            "if ($p.MainWindowHandle -ne 0) { Start-Sleep -Seconds 2; "
            "if ($p.CloseMainWindow()) { exit 0 } }; Start-Sleep -Milliseconds 150 }; exit 1"
        )
        sp.run(["pwsh", "-NoProfile", "-NonInteractive", "-Command", close], check=True, timeout=30)
    else:
        time.sleep(2)
        close = """
import AppKit
guard let pid = Int32(CommandLine.arguments[1]),
      let app = NSRunningApplication(processIdentifier: pid),
      app.executableURL?.resolvingSymlinksInPath().path == URL(fileURLWithPath: CommandLine.arguments[2]).resolvingSymlinksInPath().path
else { exit(2) }
exit(app.terminate() ? 0 : 1)
"""
        sp.run(["swift", "-e", close, str(app.pid), exe], check=True, timeout=90)


def check(archive):
    windows = sys.platform == "win32"
    platform = "Windows-x64" if windows else "macOS-arm64"
    assert archive.name.endswith(f"-manual-{platform}.zip")
    with tempfile.TemporaryDirectory() as work:
        home = Path(work).resolve()
        with zipfile.ZipFile(archive) as release:
            assert not any("rottentupdater" in f.lower() for f in release.namelist())
            if windows:
                release.extractall(home)
                exe = home / "Rottent/Rottent.exe"
            else:
                sp.run(["ditto", "-x", "-k", archive, home], check=True)
                exe = home / "Rottent.app/Contents/MacOS/Rottent"
                info = plistlib.loads((exe.parents[1] / "Info.plist").read_bytes())
                assert any("org.bittorrent.torrent" in doc["LSItemContentTypes"]
                           for doc in info["CFBundleDocumentTypes"])
        store = home / ("AppData/Local/Rottent" if windows else "Library/Application Support/Rottent")
        store.mkdir(parents=True)
        package = home / f"Rottent-999.999.999-{platform}.zip"
        payload = b"old download"
        package.write_bytes(payload)
        key = "a" * 40
        item = dict(id=key, name="Example", source={"Magnet": "magnet:?xt=urn:btih:" + key},
                    paused=True, finished=False, done=123, total=1000)
        prefs = dict(automatic=True, install_on_quit=True, archive=["999.999.999", str(package)],
                     digest=hashlib.sha256(payload).hexdigest())
        library = store / "library.json"
        library.write_text(json.dumps(dict(items=[item], legacy_checked=True, updates=prefs)), encoding="utf-8")
        env = {**os.environ, "HOME": str(home), "CFFIXED_USER_HOME": str(home),
               "USERPROFILE": str(home), "LOCALAPPDATA": str(home / "AppData/Local")}
        torrent = home / "Démo 1.TORRENT"
        torrent.write_bytes(b"d4:infod6:lengthi1e4:name8:demo.bin12:piece lengthi16384e6:pieces20:12345678901234567890ee")
        with sp.Popen([exe, torrent], cwd=home, env=env) as app:
            try:
                for _ in range(80):
                    if (store / "lock").exists() or app.poll() is not None:
                        break
                    time.sleep(.25)
                assert (store / "lock").exists() and app.poll() is None
                close_window(app, exe)
                assert app.wait(timeout=20) == 0
            finally:
                if app.poll() is None:
                    app.kill()
        saved = json.loads(library.read_bytes())
        assert "updates" not in saved and len(saved["items"]) == 2
        imported, transfer = saved["items"]
        assert imported["name"] == "demo.bin" and "Torrent" in imported["source"]
        assert transfer["id"] == key and transfer["done"] == 123 and transfer["paused"]
        assert package.read_bytes() == payload
        assert not (store / "update-result.json").exists() and not list(store.glob("update-agent*"))
        print("Portable package verified, torrent imported, previous transfer preserved, pending installation ignored")


if __name__ == "__main__":
    check(Path(sys.argv[1]).absolute())
