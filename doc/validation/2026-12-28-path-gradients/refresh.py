"""Compare the first three refresh decisions with four full correction passes.

Use a fresh output directory for every policy order. With no --binary,
recompute the summaries from the saved logs, checking each full score.
"""

import argparse
import json
import statistics as stats
import subprocess
import sys
from pathlib import Path

from compare import check_csv
from high_r import evaluate

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "2026-12-28-gradient"))
from desktop import env, seed

policies = ["reference", "every", "peak", "rms", "short"]


def read_run(data, mode, paths="SingleAndDouble"):
    d = json.loads(data.read_bytes())
    assert d["probe"] == mode
    cp = d["checkpoint"]
    assert cp["completed"] == 0
    g = cp["gradient"]
    assert g["settings"]["paths"] == paths
    assert g["pairs"] == 13824
    assert g["multiple_paths"] + g.get("skipped_multiple_paths", 0) == 215040
    if paths == "SingleAndDouble":
        assert g["multiple_paths"] == 76800
    if paths == "All":
        assert all(
            p.get("skipped_multiple_paths", 0) == 0
            for p in [g, *g["refinement"]["passes"]]
        )
    assert g["refinement"]["pass_limit"] == 4
    passes = [g, *g["refinement"]["passes"]]
    logs = [s.split() for s in data.with_suffix(".log").read_text().splitlines()]
    exact = [(float(t), float(s)) for key, t, s in (r for r in logs if r[0] == "exact")]
    jacobians = [float(r[1]) for r in logs if r[0] == "jacobian"]
    assert len(jacobians) == len(passes)
    steps = [[] for _ in passes]
    for r in logs:
        if r[0] == "fast":
            steps[int(r[1])].append(tuple(map(float, r[2:])))
    assert sum(map(len, steps)) + 1 == sum(p["steps"] for p in passes)
    assert d["stats"]["requests"] == 256 * (1 + len(exact))
    score = g["score_before"]
    j = 0
    per_pass = []
    for i, (p, moves) in enumerate(zip(passes, steps)):
        assert p["score_before"] == score
        if i < 3 and mode != "reference":

            def stop(m, i=i):
                _, peak, rms, _, accepted = m
                if not accepted:
                    return False
                return {
                    "every": True,
                    "peak": peak >= 0.08,
                    "rms": rms >= 0.04,
                    "short": accepted >= [3, 6, 12][i],
                }[mode]

            assert not any(map(stop, moves[:-1]))
        timings = []
        for value in p.get("rejected_scores", []) + (
            [p["trial_score"]] if p.get("trial_score") is not None else []
        ):
            dt, check = exact[j]
            assert check == value
            timings.append(dt)
            j += 1
        score = min(score, p.get("trial_score") or score)
        per_pass.append(
            {
                "run": data.stem,
                "stage": i,
                "trials": len(moves),
                "full_checks": len(timings),
                "full_s": sum(timings),
                "derivative_s": jacobians[i],
                "trial_s": sum(t[0] for t in moves),
                "max_shift_A": moves[-1][1] if moves else 0.0,
                "rms_shift_A": moves[-1][2] if moves else 0.0,
                "proxy": moves[-1][3] if moves else None,
                "score": score,
            }
        )
    assert j == len(exact) and score == cp["best"]["evaluation"]["score"]
    summary, _, _, _ = evaluate(data)
    trial = [t[0] for stage in steps for t in stage]
    timing = [t for t, _ in exact]
    seconds = d["total_seconds"]
    accounted = sum(timing) + sum(jacobians) + sum(trial) + d["setup_seconds"]
    assert 0 <= seconds - accounted < 0.1 * seconds
    return {
        "policy": mode,
        "seed": cp["settings"]["moves"]["seed"],
        "rounds": len(passes),
        "trials": len(trial),
        "checks": len(timing),
        "total_s": seconds,
        "setup_s": d["setup_seconds"],
        "fast_mean_s": stats.mean(trial),
        "fast_median_s": stats.median(trial),
        "exact_mean_s": stats.mean(timing),
        "exact_median_s": stats.median(timing),
        "derivative_mean_s": stats.mean(jacobians),
        "fast_s": sum(trial),
        "exact_s": sum(timing),
        "derivative_s": sum(jacobians),
        "score": score,
        "inner": summary["inner"],
        "outer": summary["outer"],
        "combined": summary["total"],
    }, per_pass


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--input", type=Path)
    parser.add_argument("--seed-index", type=int, default=0)
    parser.add_argument("--modes", nargs="+", choices=policies, default=policies)
    a = parser.parse_args()
    if a.binary:
        if not a.input:
            parser.error("supply a 5 Å fit with 5.2 Å paths")
        a.out.mkdir()
        with (a.out / "input.json").open("xb") as f:
            f.write(a.input.read_bytes())
    source = a.out / "input.json"
    q = json.loads(source.read_bytes())["request"]
    assert q["catalogue"]["radius"] == q["calculator"]["path_radius"] == 5.2
    assert q["calculator"]["max_legs"] == q["catalogue"]["max_legs"] == 4
    assert q["problem"]["datasets"][0]["objective"]["R"]["rmax"] == 5.0
    runs, stages = [], []
    for mode in a.modes:
        file = a.out / f"{mode}.json"
        chosen = seed + 1000 * a.seed_index
        if a.binary:
            with file.open("xb") as out, file.with_suffix(".log").open("xb") as err:
                subprocess.run(
                    [a.binary.resolve(), source, "16", "0", str(chosen), "-", "4"],
                    check=True,
                    env=dict(env, PROBE_MODE=mode),
                    stdout=out,
                    stderr=err,
                    timeout=900,
                )
        run, passes = read_run(file, mode)
        assert run["seed"] == chosen
        runs.append(run)
        stages.extend(passes)
        print(
            {k: round(v, 6) if isinstance(v, float) else v for k, v in run.items()},
            flush=True,
        )
    check_csv(a.out / "runs.csv", runs, a.binary)
    check_csv(a.out / "passes.csv", stages, a.binary)


if __name__ == "__main__":
    main()
