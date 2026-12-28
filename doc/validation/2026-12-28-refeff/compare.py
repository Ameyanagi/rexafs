"""Compare the two optimized, versioned Cu replays with macOS time -l.

Run after building each revision with build.sh and copying input.json beside
this file. Each output folder must be new. Run without Python optimizations.
"""
import argparse
import csv
import datetime
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
from statistics import median

if not __debug__:
    raise SystemExit("Run without -O to enable numerical checks.")

here = Path(__file__).resolve().parent
env = dict(os.environ, REFEFF_CACHE="audit", RAYON_NUM_THREADS="10")
versions = ["0.4.0", "0.5.0"]
original = json.loads((here / "input.json").read_bytes())["request"]
assert original["settings"]["moves"]["steps"] == original["settings"]["history_capacity"] == 10000
assert original["workers"] == 10 and original["parallel_paths"]


def digest(value):
    data = json.dumps(value, separators=(",", ":"), sort_keys=True, allow_nan=False)
    return hashlib.sha256(data.encode()).hexdigest()


def run(output, attempts, pair, version):
    key = f"{attempts}-{pair}-{version}"
    binary = here / ("replay-" + version)
    args = ["/usr/bin/time", "-l", binary, here / "input.json", str(attempts), "256"]
    start = datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds")
    print(f"{start}  {key}", flush=True)
    proc = subprocess.run(args, cwd=output, env=env, capture_output=True, check=True)
    log = proc.stderr.decode()
    (output / (key + ".log")).write_text(log)
    result = json.loads(proc.stdout)
    cp = result["checkpoint"]
    st = result["stats"]
    assert len(cp) == 14
    assert cp["calculator"].startswith(f"rexafs-prepared-refeff-{version}-v1/")
    assert cp["completed"] == len(cp["history"]) == attempts
    assert cp["diagnostics"]["accepted"] == sum(h["accepted"] for h in cp["history"])
    assert all(h["step"] == i for i, h in enumerate(cp["history"], 1))
    assert st["cached_bytes"] <= st["cache_limit_bytes"] == 256 * 1024 * 1024
    assert st["basis_paths"] == 0
    if attempts == 10000:
        assert cp["diagnostics"]["accepted"] == 4036
        assert cp["best"]["evaluation"]["score"] == 0.0765648737567
        assert digest(cp) == {
            "0.4.0": "deb286963b3bd6b9fb1d23f8d66ef61a52def9da62f171d8ff04dc4790e5c151",
            "0.5.0": "9d101f62f3a4b4187adc6b53a045005fc6073cb49de2e371fecbbd15ff0ea251",
        }[version]
        (output / (key + ".json")).write_bytes(proc.stdout)
    wall, user, system = re.search(r"([\d.]+)\s+real\s+([\d.]+)\s+user\s+([\d.]+)\s+sys", log).groups()
    row = dict(
        started_utc=start, engine=version, pair=pair, attempts=attempts,
        setup_s=result["setup_seconds"], search_s=result["search_seconds"],
        wall_s=wall, user_s=user, system_s=system,
        peak_rss_bytes=int(re.search(r"(\d+)\s+maximum resident set size", log)[1]),
        peak_footprint_bytes=int(re.search(r"(\d+)\s+peak memory footprint", log)[1]),
        cached_bytes=st["cached_bytes"], exact_paths=st["exact_paths"],
        accepted=cp["diagnostics"]["accepted"], best_score=cp["best"]["evaluation"]["score"],
        checkpoint_sha256=digest(cp),
        numerical_sha256=digest({k: v for k, v in cp.items() if k != "calculator"}),
        settings_digest=cp["calculator"].split("/")[1],
    )
    print(f'  {float(wall):.3f}s elapsed, {float(user)+float(system):.2f}s CPU, '
          f'{row["peak_rss_bytes"]/2**20:.1f} MiB RSS', flush=True)
    return row


def compare(output, schedule):
    output.mkdir()
    rows = []
    with (output / "timings.csv").open("x") as csvfile:
        for attempts, repetitions in schedule:
            for i in range(1, repetitions + 1):
                for version in versions if i % 2 else versions[::-1]:
                    row = run(output, attempts, i, version)
                    if not rows:
                        writer = csv.DictWriter(csvfile, fieldnames=list(row), lineterminator="\n")
                        writer.writeheader()
                    for other in rows:
                        if other["attempts"] == attempts:
                            for key in ["numerical_sha256", "settings_digest", "exact_paths", "cached_bytes"]:
                                assert other[key] == row[key], (attempts, key)
                    rows.append(row)
                    writer.writerow(row)
                    csvfile.flush()
            totals = [
                median(r["setup_s"] + r["search_s"] for r in rows
                       if r["attempts"] == attempts and r["engine"] == version)
                for version in versions
            ]
            print(f"{attempts} moves. Setup and search {totals[0]:.4f}s to {totals[1]:.4f}s "
                  f"({totals[0]/totals[1]:.2f}x)", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="New output directory")
    parser.add_argument("--smoke", action="store_true", help="Check one 48-attempt pair")
    args = parser.parse_args()
    compare(args.output.resolve(), [(48, 1)] if args.smoke else [(48, 6), (200, 4), (10000, 1)])
