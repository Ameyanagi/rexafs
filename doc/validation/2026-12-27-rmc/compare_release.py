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
    schedule = parser.add_mutually_exclusive_group()
    schedule.add_argument(
        "--extended", action="store_true",
        help="Also test 200 moves, lower cache limits and process CPU time.",
    )
    schedule.add_argument(
        "--full-run", action="store_true",
        help="Compare one 10,000-attempt Cu run per build with a 256 MiB cache.",
    )
    args = parser.parse_args()
    builds = [("before", args.before.resolve()), ("revised", args.revised.resolve())]
    writer = None
    cases = [(256, 48, 8), (38, 3, 4)]
    if args.full_run:
        cases = [(256, 10_000, 1)]
    elif args.extended:
        cases.extend([(256, 200, 4), (38, 48, 4), (20, 3, 4)])
    expected = {}
    for budget, attempts, pairs in cases:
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
                checkpoint = run["checkpoint"]
                if checkpoint["completed"] != attempts:
                    raise ValueError(f"{name} did not complete {attempts} attempts")
                state = json.dumps(
                    checkpoint, sort_keys=True, separators=(",", ":"), allow_nan=False
                )
                if state != expected.setdefault(attempts, state):
                    raise ValueError(
                        f"Different checkpoint in {name}, pair {pair}, "
                        f"{attempts} attempts, {budget} MiB"
                    )
                rss = re.search(r"(\d+)\s+maximum resident set size", result.stderr)
                footprint = re.search(r"(\d+)\s+peak memory footprint", result.stderr)
                if not rss or not footprint:
                    raise ValueError("Expected macOS memory counters from /usr/bin/time -l")
                stats = run["stats"]
                if stats["cached_bytes"] > budget * 1024**2:
                    raise ValueError(f"{name} exceeded the {budget} MiB snapshot budget")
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
                if args.extended or args.full_run:
                    cpu = re.search(r"([\d.]+)\s+user\s+([\d.]+)\s+sys", result.stderr)
                    if not cpu:
                        raise ValueError("Expected CPU times from /usr/bin/time -l")
                    row["user_s"], row["system_s"] = cpu.groups()
                    row["retained_sites"] = stats["cached_snapshots"]
                    row["estimated_bytes"] = stats["minimum_cache_bytes"]
                if args.full_run:
                    history = checkpoint["history"]
                    if len(history) != attempts or any(
                        item["step"] != step for step, item in enumerate(history, 1)
                    ):
                        raise ValueError(f"{name} did not retain the full attempt history")
                    row["accepted"] = checkpoint["diagnostics"]["accepted"]
                    row["best_objective"] = checkpoint["best"]["evaluation"]["score"]
                if writer is None:
                    writer = csv.DictWriter(sys.stdout, fieldnames=list(row), lineterminator="\n")
                    writer.writeheader()
                writer.writerow(row)
                sys.stdout.flush()
                totals[name].append(row["setup_s"] + row["moves_s"])
        before, revised = map(median, totals.values())
        measure = "median setup plus search" if pairs > 1 else "setup plus search"
        print(
            f"{budget} MiB, {attempts} attempts, {measure} "
            f"{before:.4f} s to {revised:.4f} s ({before / revised:.2f}×)",
            file=sys.stderr,
        )


if __name__ == "__main__":
    main()
