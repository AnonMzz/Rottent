"""Install a local release ZIP in a disposable tree. No GitHub or user profile."""
import hashlib
import json
import os
import shutil
from pathlib import Path
import subprocess as sp
import sys
import tempfile
import time
import zipfile


def check(archive):
    windows = sys.platform == "win32"
    suffix = "Windows-x64" if windows else "macOS-arm64"
    version = archive.name.removeprefix("Rottent-").removesuffix(f"-{suffix}.zip")
    assert archive.name == f"Rottent-{version}-{suffix}.zip"
    with archive.open("rb") as stream:
        h = hashlib.sha256()
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            h.update(block)
        digest = h.hexdigest()
    with tempfile.TemporaryDirectory() as work:
        home = Path(work).resolve()
        state = home / "settings"
        state.mkdir()
        (state / "lock").touch()
        outcome = state / "update-result.json"
        root = home / ("Portable" if windows else "Rottent.app")
        exe = root / ("Rottent.exe" if windows else "Contents/MacOS/Rottent")
        helper = "RottentUpdater.exe" if windows else "Contents/Resources/Session/RottentUpdater"
        exe.parent.mkdir(parents=True)
        exe.write_bytes(b"previous")
        old_helper = root / helper
        old_helper.parent.mkdir(parents=True, exist_ok=True)
        old_helper.write_bytes(b"old helper")
        if windows:
            (root / "RottentSession.exe").write_bytes(b"old session")
            (root / "VideoLAN").mkdir()
            (root / "VideoLAN/old").touch()
        personal = (root if windows else home) / "keep.txt"
        personal.write_text("untouched")
        worker = state / ("update-agent.exe" if windows else "update-agent")
        with zipfile.ZipFile(archive) as release:
            worker.write_bytes(release.read(("Rottent/" if windows else "Rottent.app/") + helper))
        worker.chmod(0o700)
        env = {**os.environ, "HOME": str(home), "CFFIXED_USER_HOME": str(home),
               "USERPROFILE": str(home), "LOCALAPPDATA": str(home / "AppData/Local")}

        def install(wanted, checksum, expected):
            outcome.write_text("{}")
            with sp.Popen([sys.executable, "-c", "import sys; sys.stdin.read()"], stdin=sp.PIPE) as parent:
                req = dict(pid=parent.pid, exe=str(exe), archive=str(archive), version=wanted, sha256=checksum)
                with sp.Popen([worker], cwd=state, env=env, stdin=sp.PIPE) as proc:
                    proc.stdin.write(json.dumps(req).encode())
                    proc.stdin.close()
                    time.sleep(.4)
                    assert proc.poll() is None and exe.read_bytes() == b"previous"
                    parent.stdin.close()
                    parent.wait(timeout=10)
                    assert proc.wait(timeout=100) == 0
            result = json.loads(outcome.read_text())
            print(wanted, result, flush=True)
            assert result["status"] == expected
            assert personal.read_text() == "untouched"
            assert not list((root if windows else home).glob(".rottent-update-*"))
            if expected != "installed":
                assert exe.read_bytes() == b"previous" and old_helper.read_bytes() == b"old helper"
                if windows:
                    assert (root / "VideoLAN/old").exists()
                    assert (root / "RottentSession.exe").read_bytes() == b"old session"

        install(version, "0" * 64, "damaged")
        # A healthy EXE reporting a different version must be rolled back too.
        install("999.999.999", digest, "restored")
        install(version, digest, "installed")
        assert exe.stat().st_size > 1000000
        assert not list(home.rglob("library.json"))
        if windows:
            check_windows_exit(exe, archive, home, env, digest)
        else:
            sp.run(["/usr/bin/codesign", "--verify", "--deep", "--strict", root], check=True)


def check_windows_exit(exe, archive, home, env, digest):
    # Exercise WM_CLOSE with the real desktop process. The version mismatch
    # makes the newly installed application reject the probe and roll back.
    store = home / "AppData/Local/Rottent"
    store.mkdir(parents=True, exist_ok=True)
    package = home / "Rottent-999.999.999-Windows-x64.zip"
    shutil.copyfile(archive, package)
    prefs = {"archive": ["999.999.999", str(package)], "digest": digest}
    library = {"items": [], "legacy_checked": True, "updates": prefs}
    (store / "library.json").write_text(json.dumps(library), encoding="utf-8")
    with sp.Popen([exe], cwd=home, env=env) as app:
        try:
            for _ in range(80):
                if (store / "lock").exists():
                    break
                time.sleep(.25)
            assert (store / "lock").exists() and app.poll() is None
            close = f"$p = Get-Process -Id {app.pid}; " + (
                "for ($i=0; $i -lt 100; $i++) { $p.Refresh(); "
                "if ($p.MainWindowHandle -ne 0) { Start-Sleep -Seconds 2; "
                "if ($p.CloseMainWindow()) { exit 0 } }; Start-Sleep -Milliseconds 150 }; exit 1"
            )
            sp.run(["pwsh", "-NoProfile", "-NonInteractive", "-Command", close], check=True, timeout=30)
            assert app.wait(timeout=20) == 0
        finally:
            if app.poll() is None:
                app.kill()
    saved = json.loads((store / "library.json").read_bytes())["updates"]
    assert saved["automatic"] is True and saved["install_on_quit"] is True
    print("Automatic download and installation enabled by default", flush=True)
    report = store / "update-result.json"
    for _ in range(360):
        if report.exists() and json.loads(report.read_bytes()).get("status") == "restored":
            print("Windows close button triggered verified rollback", flush=True)
            return
        time.sleep(.25)
    raise RuntimeError(report.read_text() if report.exists() else "missing shutdown report")


if __name__ == "__main__":
    check(Path(sys.argv[1]).absolute())
