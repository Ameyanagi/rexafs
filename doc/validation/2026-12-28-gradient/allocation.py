"""Compare release workers before and after compact transition matrices.

Supply two binary folders, each containing worker-060, or neither for
offline verification. See desktop.py for the timing and scoring protocol.
"""
import argparse
import csv
from pathlib import Path

from desktop import check, collect, seed


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--before", type=Path)
    parser.add_argument("--after", type=Path)
    args = parser.parse_args()
    if bool(args.before) != bool(args.after):
        parser.error("provide both binary folders or omit both")
    if args.before:
        args.out.mkdir()
    rows = []
    for i in range(4):
        pair = []
        order = ["before", "after"]
        if i % 2:
            order.reverse()
        for variant in order:
            label = f"seed{seed+i}-{variant}"
            task = label, "060", 0, 10_000, 0.1, None
            if args.before:
                collect(args.out, task, getattr(args, variant).resolve())
            row = check(args.out, task)
            assert row["seed"] == seed + i
            pair.append(row)
            print(label, row["worker_s"], row["peak_rss_bytes"], row["peak_footprint_bytes"], flush=True)
        for key in ("attempts", "accepted", "best", "exact_paths", "numerical_sha256"):
            assert pair[0][key] == pair[1][key], (label, key)
        rows.extend(pair)
    saved = args.out / "allocation.csv"
    if args.before:
        with saved.open("x") as f:
            writer = csv.DictWriter(f, fieldnames=list(rows[0]), lineterminator="\n")
            writer.writeheader()
            writer.writerows(rows)
    with saved.open() as f:
        assert list(csv.DictReader(f)) == [
            {k: "" if v is None else str(v) for k, v in row.items()} for row in rows
        ]


if __name__ == "__main__":
    main()
