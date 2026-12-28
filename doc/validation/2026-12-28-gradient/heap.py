"""Measure allocator and resident memory at worker progress events on macOS.

The optional binary is the separate instrumented worker, compiled in a disposable
copy. This experiment measures heap behavior. It contributes no timing ratios.
"""
from pathlib import Path
import argparse
import csv
import json
import re
import subprocess

from desktop import digest, env, fixture, reference, seed
from score import verify

fields = ("run", "parallel_paths", "attempt", "elapsed_s", "cache", "blocks",
          "in_use", "reserved", "max_size_in_use", "resident", "peak_resident", "footprint")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--binary", type=Path)
    args = parser.parse_args()
    if args.binary:
        args.out.mkdir()
    rows = []
    for i, flag in enumerate(("on", "off", "off", "on"), 1):
        stem = f"{i}-{flag}"
        directory = args.out / stem
        saved = directory / "run.json"
        if args.binary:
            directory.mkdir()
            command = ["/usr/bin/time", "-l", args.binary.resolve(), fixture, saved.resolve(),
                       "0", "10000", "-", "-"]
            with (directory / "out.json").open("xb") as out, (directory / "memory.log").open("xb") as err:
                subprocess.run(command, check=True, timeout=900, stdout=out, stderr=err,
                               env=dict(env, REXAFS_PROBE_PATHS=flag, REXAFS_REPLAY_SEED=str(seed)),
                               cwd=directory)
        run = json.loads(saved.read_bytes())
        cp = run["checkpoint"]
        assert run["request"]["workers"] == 10
        assert run["request"]["parallel_paths"] == (flag == "on")
        assert cp["calculator"].startswith("rexafs-prepared-refeff-0.6.0-v1/")
        assert digest({k: v for k, v in cp.items() if k != "calculator"}) == reference
        verify(cp)
        log = (directory / "memory.log").read_text()
        samples = []
        for line in log.splitlines():
            if line.startswith("memory,"):
                _, step, seconds, *values = line.split(",")
                row = [i, flag, int(step), float(seconds), *map(int, values)]
                assert len(row) == len(fields)
                samples.append(dict(zip(fields, row)))
        assert len(samples) >= 18 and samples[-1]["attempt"] == 10_000
        assert samples[-1]["cache"] == run["progress"]["cache"]["bytes"]
        assert all(a["attempt"] <= b["attempt"] for a, b in zip(samples, samples[1:]))
        rows.extend(samples)
        print(stem, "n", len(samples), "peaks MiB",
              {f: round(max(r[f] for r in samples) / 2**20, 1)
               for f in ("cache", "in_use", "reserved", "resident", "peak_resident", "footprint")},
              "process peak",
              round(int(re.search(r"(\d+)\s+maximum resident set size", log)[1]) / 2**20, 1),
              flush=True)
    path = args.out / "heap.csv"
    if args.binary:
        with path.open("x") as f:
            writer = csv.DictWriter(f, fieldnames=fields, lineterminator="\n")
            writer.writeheader()
            writer.writerows(rows)
    with path.open() as f:
        assert list(csv.DictReader(f)) == [{k: str(v) for k, v in row.items()} for row in rows]


if __name__ == "__main__":
    main()
