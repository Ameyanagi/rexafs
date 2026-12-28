"""Compare checked objectives by elapsed time in independent release processes.

Use macOS, Python 3 and NumPy. Run with --binary to start a new experiment.
Omit it to verify the saved runs again. Each method occupies each position
once. All eleven share one experimental request and eleven starting seeds.
"""
import argparse
import csv
import hashlib
import json
from pathlib import Path
import re
import subprocess

from desktop import capture_load, env, fixture
from score import verify


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--binary", type=Path)
    args = parser.parse_args()
    if args.binary:
        args.out.mkdir()
        digest = hashlib.sha256(args.binary.read_bytes()).hexdigest()
        (args.out / "binary.sha256").write_text(digest + "\n")
    request = json.loads(fixture.read_bytes())["request"]
    methods = ["gradient", "genetic", "seeded", "local", "guided", "rmc", "hybrid",
               "seeded-hybrid", "local-hybrid", "guided-hybrid", "corrected"]
    rows = []
    for i in range(len(methods)):
        seed = 20260918 + 1000 * i
        initial = None
        seed_scores = []
        single_scores = []
        for j, method in enumerate(methods[i:] + methods[:i]):
            path = args.out / f"{seed}-{method}.json"
            log = path.with_suffix(".log")
            if args.binary:
                cmd = ["/usr/bin/time", "-l", args.binary.resolve(), fixture, method, str(seed), "20"]
                with path.with_suffix(".load").open("x") as load:
                    load.writelines(capture_load())
                with path.open("xb") as out, log.open("xb") as err:
                    subprocess.run(cmd, env=env, stdout=out, stderr=err, check=True, timeout=300)
                with path.with_suffix(".load").open("a") as load:
                    load.writelines(capture_load())
            run = json.loads(path.read_bytes())
            assert run["seed"] == seed and run["method"] == method and run["budget_s"] == 20.
            assert not run["stalled"] or method == "corrected"
            assert run["stalled"] or run["elapsed_s"] >= run["budget_s"], "a search reached its cap before the deadline"
            if initial is None:
                initial = run["initial"]
            assert initial == run["initial"]
            curve = run["trace"]
            assert all(t1 <= t2 and a >= b for (t1, a), (t2, b) in zip(curve, curve[1:]))
            assert 0 < curve[0][0] and curve[-1][0] <= 20.
            assert curve[0][1] == initial["evaluation"]["score"]
            assert curve[-1][1] == run["best"]["evaluation"]["score"]
            geometry = verify(dict(problem=request["problem"], settings=request["settings"],
                                   initial=initial, current=run["best"], best=run["best"]))
            if method == "gradient" and len(curve) > 8:
                seed_scores.append(curve[8][1])
                single_scores.append(curve[1][1])
            if method == "corrected":
                single_scores.append(run["best_start"])
            if method in ("seeded", "seeded-hybrid", "local", "local-hybrid", "guided", "guided-hybrid"):
                seed_scores.append(run["best_start"])
                if len(curve) > 1:
                    assert curve[1][1] <= run["best_start"]
            evolution = run["evolution"]
            assert run["guided"] == (method in ("guided", "guided-hybrid", "corrected"))
            if evolution:
                dims = (2, 1) if method == "corrected" else (8, 2)
                assert (evolution["population"], evolution["elite"]) == dims
                assert evolution["local_steps"] == int("hybrid" in method)
            stats = log.read_text()
            result = dict(seed=seed, order=j + 1, method=method, preparation_s=curve[0][0],
                          population_s=curve[1][0] if evolution and len(curve) > 1 else None,
                          population_score=curve[1][1] if evolution and len(curve) > 1 else None,
                          completed=max(0, len(curve) - 1 - int(bool(evolution))),
                          last_s=curve[-1][0], elapsed_s=run["elapsed_s"],
                          stalled=run["stalled"], retained_updates=run["retained_updates"],
                          budget_evictions=run["stats"]["budget_evictions"],
                          best_start=run["best_start"],
                          peak_rss_bytes=int(re.search(r"(\d+)\s+maximum resident set size", stats)[1]),
                          peak_footprint_bytes=int(re.search(r"(\d+)\s+peak memory footprint", stats)[1]),
                          **geometry)
            for budget in (5, 10, 20):
                result[f"best_{budget}s"] = min((s for t, s in curve if t <= budget), default=None)
            rows.append(result)
            print(seed, method, result["completed"], curve[-1][1], flush=True)
        assert len(single_scores) == 2 and len(set(single_scores)) == 1
        assert len(seed_scores) == 7 and len(set(seed_scores)) == 1, "checked starting scores differ"
    csv_path = args.out / "search.csv"
    if not csv_path.exists():
        with csv_path.open("x") as out:
            writer = csv.DictWriter(out, fieldnames=list(rows[0]), lineterminator="\n")
            writer.writeheader()
            writer.writerows(rows)
    else:
        with csv_path.open() as saved:
            assert list(csv.DictReader(saved)) == [
                {k: "" if v is None else str(v) for k, v in row.items()} for row in rows
            ]


if __name__ == "__main__":
    main()
