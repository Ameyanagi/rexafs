"""Time fresh, uncached native path output in alternating order on macOS."""

import csv
import datetime
import hashlib
import json
import os
from pathlib import Path
import re
from statistics import median
import subprocess
import sys

if not __debug__:
    raise SystemExit("Run without -O to enable numerical checks.")

here = Path(__file__).resolve().parent
env = dict(os.environ, REFEFF_CACHE="audit", RAYON_NUM_THREADS="10")
manifest = json.loads((here / "path-checksums.json").read_bytes())
versions = ["0.4.0", "0.5.0"]


def compare(dest):
    dest.mkdir()
    records = []
    with (dest / "paths.csv").open("x") as csvfile:
        for case in ["Cu", "ZnSe"]:
            inp = here / (case + ".inp")
            assert hashlib.sha256(inp.read_bytes()).hexdigest() == manifest[case]["input_sha256"]
            for pair in range(1, 7):
                for version in versions if pair % 2 else reversed(versions):
                    name = f"{case}-{pair}-{version}"
                    out = dest / name
                    start = datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds")
                    command = ["/usr/bin/time", "-l", here / ("runner-" + version), inp, out]
                    result = subprocess.run(command, env=env, capture_output=True, cwd=dest, check=True)
                    elapsed, count = result.stdout.decode().split()
                    assert int(count) == 15
                    actual = {f.name: hashlib.sha256(f.read_bytes()).hexdigest()
                              for f in out.glob("feff*.dat")}
                    assert actual == manifest[case]["comparison"][version]
                    assert actual == manifest[case]["comparison"]["0.4.0"]
                    log = result.stderr.decode()
                    (dest / (name + ".log")).write_text(log)
                    wall, user, system = re.search(
                        r"([\d.]+)\s+real\s+([\d.]+)\s+user\s+([\d.]+)\s+sys", log
                    ).groups()
                    data = json.dumps(actual, sort_keys=True, separators=(",", ":")).encode()
                    row = dict(
                        started_utc=start, case=case, engine=version, pair=pair,
                        paths_s=float(elapsed), wall_s=wall, user_s=user, system_s=system,
                        peak_rss_bytes=int(re.search(r"(\d+)\s+maximum resident set size", log)[1]),
                        peak_footprint_bytes=int(re.search(r"(\d+)\s+peak memory footprint", log)[1]),
                        count=int(count), manifest_sha256=hashlib.sha256(data).hexdigest(),
                    )
                    if not records:
                        writer = csv.DictWriter(csvfile, fieldnames=list(row), lineterminator="\n")
                        writer.writeheader()
                    records.append(row)
                    writer.writerow(row)
                    csvfile.flush()
                    print(name, elapsed, flush=True)
            before, after = [
                median(r["paths_s"] for r in records if r["case"] == case and r["engine"] == version)
                for version in versions
            ]
            print(f"{case} {before:.4f} to {after:.4f} seconds ({before/after:.2f}x)", flush=True)


if __name__ == "__main__":
    compare(Path(sys.argv[1]).resolve())
