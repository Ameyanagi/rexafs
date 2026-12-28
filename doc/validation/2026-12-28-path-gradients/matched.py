"""Check gradient and conventional Cu fits made with the same request and seed.

Pass the result files in any order, including the conventional control last
or first. Keep the probe's stderr next to each JSON with the extension .log.
"""

import argparse
import csv
import gzip
import json
import sys
from pathlib import Path

import numpy as np
from high_r import evaluate
from refresh import read_run
from score import score


def conventional(path, cp, trajectory):
    # A target time includes calculator preparation. Keep the original cooling
    # schedule even when comparing with just the first part of an RMC run.
    assert cp["settings"]["moves"]["steps"] == 10000
    assert cp["diagnostics"]["attempts"] == cp["completed"] > 0
    (data,) = cp["problem"]["datasets"]
    moves = []
    best = cp["initial"]["evaluation"]["score"]
    for line in path.with_suffix(".log").read_text().splitlines():
        if line.startswith("move "):
            _, step, t, value, current = line.split()
            assert int(step) == len(moves) + 1
            assert not moves or float(t) > moves[-1][0]
            best = min(best, float(current))
            assert float(value) == best
            moves.append((float(t), best, float(current)))
        elif line.startswith("spectrum "):
            _, step, chi = line.split(maxsplit=2)
            assert int(step) == len(moves)
            measured = sum(score(data, json.loads(chi)))
            np.testing.assert_allclose(measured, best, rtol=2e-11, atol=1e-13)
    assert len(moves) == cp["completed"] and best == cp["best"]["evaluation"]["score"]
    if trajectory:
        with gzip.open(trajectory, "xt", newline="") as f:
            table = csv.writer(f, lineterminator="\n")
            table.writerow(["move", "seconds", "best", "current"])
            table.writerows((i, *v) for i, v in enumerate(moves, start=1))
    return moves


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("files", type=Path, nargs="+")
    p.add_argument(
        "--trajectory", type=Path, help="Write the conventional history as CSV.gz."
    )
    p.add_argument(
        "--rescored",
        type=Path,
        help="Fresh states from rescore in the same file order.",
    )
    a = p.parse_args()
    reference, trace, rows = None, [], []
    states = (
        json.loads(a.rescored.read_bytes()) if a.rescored else [None] * len(a.files)
    )
    for path, state in zip(a.files, states, strict=True):
        record = json.loads(path.read_bytes())
        cp, stats = record["checkpoint"], record["stats"]
        matched = {
            k: cp[k]
            for k in ["calculator", "initial", "problem", "settings", "version"]
        }
        if reference is None:
            reference = matched
        assert reference == matched, path
        assert (
            stats["cache_limit_bytes"] == 512 * 2**20 and stats["budget_evictions"] == 0
        )
        values, _, _, _ = evaluate(path)
        assert values["end"] == 5
        if a.rescored:
            assert state["structures"] == cp["best"]["structures"]
            actual = state["evaluation"]
            expected = cp["best"]["evaluation"]
            np.testing.assert_allclose(
                actual["score"], expected["score"], rtol=0, atol=1e-12
            )
            chi = np.asarray(actual["datasets"][0]["chi"])
            stored = np.asarray(expected["datasets"][0]["chi"])
            np.testing.assert_allclose(chi, stored, rtol=0, atol=1e-12)
            print(path.stem, "max |Δχ|", max(abs(chi - stored)), file=sys.stderr)
        origin, best = [
            np.array(
                [
                    atom["position"]
                    for atom in cp[key]["structures"][0]["configuration"]["atoms"]
                ]
            )
            for key in ["initial", "best"]
        ]
        delta = best - origin
        shift = np.linalg.norm(delta, axis=1)
        limit = cp["settings"]["moves"]["max_displacement"]
        mode, probes, derivatives, checks, included, skipped = (
            "RMC",
            0,
            None,
            None,
            None,
            None,
        )
        if g := cp.get("gradient"):
            mode = g["settings"]["paths"]
            run, stages = read_run(path, record["probe"], mode)
            probes = run["trials"]
            derivatives = run["derivative_s"]
            checks = run["exact_s"]
            included = g["pairs"] + g["multiple_paths"]
            skipped = g.get("skipped_multiple_paths", 0)
            for s in stages:
                print(
                    path.stem, "pass", s["stage"], "score", s["score"], file=sys.stderr
                )
        else:
            assert not trace
            trace = conventional(path, cp, a.trajectory)
        rows.append(
            {
                "seed": cp["settings"]["moves"]["seed"],
                "method": mode,
                "policy": record["probe"],
                "seconds": record["total_seconds"],
                "initial_derivatives": included,
                "skipped": skipped,
                "local_trials": probes,
                "derivatives_s": derivatives,
                "full_checks_s": checks,
                "moves": cp["completed"],
                "score": values["objective"],
                "inner": values["inner"],
                "outer": values["outer"],
                "total": values["total"],
                "beyond": values["beyond"],
                "rms_A": float(np.sqrt(np.mean(shift**2))),
                "at_limit": int(np.count_nonzero(shift >= limit - 1e-9)),
            }
        )
    if trace:
        for row in rows:
            times = [i for i, (t, _, _) in enumerate(trace) if t <= row["seconds"]]
            if times:
                i = times[-1]
                row.update(rmc_attempts=i + 1, rmc_best=trace[i][1])
            else:
                row.update(
                    rmc_attempts=0, rmc_best=reference["initial"]["evaluation"]["score"]
                )
    writer = csv.DictWriter(sys.stdout, rows[0], lineterminator="\n")
    writer.writeheader()
    writer.writerows(rows)


if __name__ == "__main__":
    main()
