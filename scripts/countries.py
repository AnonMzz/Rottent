"""Pack the upstream IPv4 ranges for offline lookup. Run only at development time."""
import csv
import hashlib
from pathlib import Path
import struct
from urllib.request import urlopen

BASE = "https://github.com/sapics/ip-location-db/releases/download"
NAME = "user-country-ipv4-num.csv"
data = urlopen(f"{BASE}/latest/{NAME}", timeout=60).read()
digest = hashlib.sha256(data).hexdigest()
expected = urlopen(f"{BASE}/checksum/{NAME}.sha256", timeout=30).read().decode().split()[0]
if digest != expected:
    raise SystemExit("Incorrect checksum")
out = bytearray()
previous = -1
for start, end, country in csv.reader(data.decode("ascii").splitlines()):
    if not previous < int(start) <= int(end) or len(country) != 2 or not country.isupper():
        raise SystemExit("Invalid range")
    out.extend(struct.pack(">II2s", int(start), int(end), country.encode("ascii")))
    previous = int(end)
if len(out) < 1_000_000:
    raise SystemExit("Incomplete table")
folder = Path(__file__).resolve().parents[1] / "data"
(folder/"ipv4.bin").write_bytes(out)
(folder/"source.sha256").write_text(f"{digest}  {NAME}\n")
