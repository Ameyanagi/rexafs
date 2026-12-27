"""Compare two compiled RMC probes on macOS and write measurements as CSV."""

import argparse
import csv
from hashlib import sha256
import json
from pathlib import Path
import re
from statistics import median
import subprocess
import sys


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("revised", type=Path)
    parser.add_argument("checkpoint", type=Path)
    args = parser.parse_args()
    builds = [("before", args.before.resolve()), ("revised", args.revised.resolve())]
    writer = None
    for budget, attempts, pairs in [(256, 48, 8), (38, 3, 4)]:
        expected = None
        totals = {name: [] for name, _ in builds}
        for pair in range(1, pairs + 1):
            for name, program in builds if pair % 2 else reversed(builds):
                result = subprocess.run(
                    [
                        "/usr/bin/time", "-l", program, args.checkpoint,
                        str(attempts), str(budget),
                    ],
                    text=True,
                    capture_output=True,
                )
                if result.returncode:
                    raise SystemExit(result.stderr)
                run = json.loads(result.stdout)
                state = json.dumps(run["checkpoint"], sort_keys=True, separators=(",", ":"))
                if expected is None:
                    expected = state
                elif state != expected:
                    raise ValueError(f"Different checkpoint in {name}, pair {pair}, {budget} MiB")
                rss = re.search(r"(\d+)\s+maximum resident set size", result.stderr)
                footprint = re.search(r"(\d+)\s+peak memory footprint", result.stderr)
                if not rss or not footprint:
                    raise ValueError("Expected macOS memory counters from /usr/bin/time -l")
                stats = run["stats"]
                row = {
                    "binary": name,
                    "pair": pair,
                    "cache_mib": budget,
                    "attempts": attempts,
                    "setup_s": run["setup_seconds"],
                    "moves_s": run["search_seconds"],
                    "rss_bytes": int(rss[1]),
                    "footprint_bytes": int(footprint[1]),
                    "cache_bytes": stats["cached_bytes"],
                    "setup_exact": run["prepared"]["exact_paths"],
                    "exact": stats["exact_paths"],
                    "hits": stats["snapshot_hits"],
                    "repeat": stats["repeat_misses"],
                    "evictions": stats["budget_evictions"],
                    "checkpoint_sha256": sha256(state.encode()).hexdigest(),
                }
                if writer is None:
                    writer = csv.DictWriter(sys.stdout, fieldnames=list(row), lineterminator="\n")
                    writer.writeheader()
                writer.writerow(row)
                sys.stdout.flush()
                totals[name].append(row["setup_s"] + row["moves_s"])
        before, revised = map(median, totals.values())
        print(
            f"{budget} MiB, {attempts} attempts, median setup plus search "
            f"{before:.4f} s to {revised:.4f} s ({before / revised:.2f}×)",
            file=sys.stderr,
        )


if __name__ == "__main__":
    main()
