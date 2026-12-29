"""Set release metadata from a pushed version tag in a disposable CI checkout."""
import os
from pathlib import Path
import re
import plistlib

manifest = Path("Cargo.toml")
source = manifest.read_text()
old = re.search(r'^version = "([^"]+)"', source, re.M)[1]
tag = os.environ.get("GITHUB_REF_NAME", "") if os.getenv("GITHUB_REF_TYPE") == "tag" else old
match = re.fullmatch(r"v?((?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*))(?:-([A-Za-z0-9]+(?:[.-][A-Za-z0-9]+)*))?", tag)
if not match:
    raise SystemExit("Expected a version tag like v1.2.3 or v1.2.3-rc.1")
version = tag.removeprefix("v")
manifest.write_text(source.replace(f'version = "{old}"', f'version = "{version}"', 1))
lock = Path("Cargo.lock")
entry = f'name = "rottent"\nversion = "{old}"'
assert lock.read_text().count(entry) == 1
lock.write_text(lock.read_text().replace(entry, f'name = "rottent"\nversion = "{version}"'))
plist = Path("scripts/Info.plist")
info = plistlib.loads(plist.read_bytes())
info.update(CFBundleShortVersionString=match[1], CFBundleVersion=str(int(os.getenv("GITHUB_RUN_NUMBER", "0"))+9))
plist.write_bytes(plistlib.dumps(info))
with open(os.environ["GITHUB_OUTPUT"], "a") as out:
    print("version="+version, file=out)
    print("prerelease="+str(bool(match[2])).lower(), file=out)
