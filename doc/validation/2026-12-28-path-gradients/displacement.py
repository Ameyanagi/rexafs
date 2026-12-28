"""Compare three Cu movement limits at matched seeds and write CSV to stdout.

Supply --binary for fresh runs in a new directory. Omit it to verify saved
runs. Optional --baseline takes the three existing 0.20 Å results in seed order.
Shifts use all 256 sites, including the fixed origin. Count a site as capped
within 1e-8 Å of its limit. Report population variance over pairs below 3.1 Å.
The 5–6 Å band is an outside-window diagnostic on the same spectrum.
"""

import argparse
import csv
import json
import subprocess
import sys
from pathlib import Path

import numpy as np
from high_r import evaluate
from inputs import request

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "2026-12-28-gradient"))
from desktop import env, seed


def geometry(cp, limit):
    # The Cu cell is cubic. Count each minimum-image pair once. The shell
    # variance describes this configuration, including any static disorder.
    start, best = [
        cp[key]["structures"][0]["configuration"] for key in ("initial", "best")
    ]
    cell = np.array(start["cell"])
    assert best["cell"] == start["cell"] and np.min(cell.diagonal()) > 2 * 3.1
    origin, xyz = [np.array([a["position"] for a in c["atoms"]]) for c in (start, best)]
    shifts = np.linalg.norm(xyz - origin, axis=1)
    i, j = np.triu_indices(len(xyz), k=1)

    def separations(points):
        delta = points[i] - points[j]
        delta -= np.rint(delta @ np.linalg.inv(cell)) @ cell
        return np.linalg.norm(delta, axis=1)

    distances = separations(xyz)
    before, after = separations(origin) < 3.1, distances < 3.1
    shell = distances[after]
    return {
        "at_limit": int(np.count_nonzero(shifts >= limit - 1e-8)),
        "max_shift_A": shifts.max(),
        "rms_shift_A": np.sqrt(np.mean(shifts**2)),
        "min_pair_A": distances.min(),
        "shell_pairs_lt_3.1_A": len(shell),
        "shell_pairs_entered": np.count_nonzero(after & ~before),
        "shell_pairs_left": np.count_nonzero(before & ~after),
        "shell_mean_A": shell.mean(),
        "shell_variance_A2": shell.var(),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--baseline", nargs=3, type=Path)
    args = parser.parse_args()
    if args.binary:
        args.directory.mkdir()
    initial = None
    rows = []
    for i in range(3):
        run_seed = seed + 1000 * i
        for cap in (20, 25, 30):
            raw = request(5.2, None)
            q = raw["request"]
            limit = cap / 100
            q["settings"]["moves"]["max_displacement"] = limit
            q["catalogue"]["displacement"] = limit
            if cap == 20 and args.baseline:
                path = args.baseline[i]
            else:
                source = args.directory / f"input-{cap}.json"
                path = args.directory / f"cu52-{cap}-{run_seed}.json"
                if args.binary and i == 0:
                    with source.open("x") as f:
                        json.dump(raw, f, allow_nan=False)
                assert json.loads(source.read_bytes()) == raw
                if args.binary:
                    cmd = [args.binary, "--single-double", source]
                    cmd.extend(["16", "0", str(run_seed), "-", "4"])
                    log_path = path.with_suffix(".log")
                    with path.open("x") as out, log_path.open("x") as log:
                        subprocess.run(cmd, stdout=out, stderr=log, env=env, check=True)

            record = json.loads(path.read_bytes())
            cp, stats = record["checkpoint"], record["stats"]
            assert stats["basis_paths"] == 0 and stats["gradient_starts"] == 1
            q["settings"]["moves"]["seed"] = run_seed
            assert cp["settings"] == q["settings"] and cp["problem"] == q["problem"]
            g = cp["gradient"]
            assert cp["completed"] == 0 and g["refinement"]["pass_limit"] == 4
            if initial is None:
                initial = cp["initial"], g["settings"]
                assert g["settings"]["paths"] == "SingleAndDouble"
                assert g["settings"]["max_steps"] == 16
            assert initial == (cp["initial"], g["settings"])
            summary, *_ = evaluate(path)
            rows.append(
                {
                    "seed": run_seed,
                    "limit_A": limit,
                    "passes": summary["corrections"],
                    "objective": summary["objective"],
                    "residual_1.15_4_A_fraction": summary["inner"],
                    "residual_4_5_A_fraction": summary["outer"],
                    "residual_4.5_5_A_fraction": summary["upper"],
                    "residual_1.15_5_A_fraction": summary["total"],
                    "residual_5_6_A_fraction": summary["beyond"],
                    **geometry(cp, limit),
                }
            )
    writer = csv.DictWriter(sys.stdout, rows[0], lineterminator="\n")
    writer.writeheader()
    writer.writerows(rows)


if __name__ == "__main__":
    main()
