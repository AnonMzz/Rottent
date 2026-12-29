"""Pack the IPv4 network owners for the app. No runtime IP lookup service."""
import csv
import hashlib
import io
from pathlib import Path
import struct
import subprocess

BASE = "https://github.com/sapics/ip-location-db/releases/download"
NAME = "origin-asn-ipv4-num.csv"
folder = Path(__file__).resolve().parents[1] / "data"


def download(path):
    return subprocess.check_output(["curl", "--fail", "--silent", "--show-error",
                                    "--location", "--max-time", "120", f"{BASE}/{path}"])


data = download(f"latest/{NAME}")
digest = hashlib.sha256(data).hexdigest()
if digest != download(f"checksum/{NAME}.sha256").decode().split()[0]:
    raise SystemExit("Incorrect checksum")

ranges, names = bytearray(), bytearray()
offsets = {}
previous = -1
for start, end, asn, name in csv.reader(io.StringIO(data.decode("utf8"))):
    start, end, asn = int(start), int(end), int(asn)
    if not previous < start <= end:
        raise SystemExit("Invalid range")
    previous = end
    name = " ".join(name.split()).encode()
    if (asn, name) not in offsets:
        offsets[asn, name] = len(names)
        names.extend(struct.pack(">IH", asn, len(name)))
        names.extend(name)
    ranges.extend(struct.pack(">III", start, end, offsets[asn, name]))

if len(ranges) < 1_000_000 or len(offsets) < 10_000:
    raise SystemExit("Incomplete table")
(folder/"networks.bin").write_bytes(ranges)
(folder/"operators.bin").write_bytes(names)
(folder/"networks.sha256").write_text(f"{digest}  {NAME}\n")
print(f"{len(ranges)//12} ranges, {len(offsets)} operators")
