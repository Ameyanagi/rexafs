"""Compare derivative choices with the measured Cu input on macOS.

Pass --binary to measure fresh processes in a new directory. Omit --binary
to check saved records, including the Fourier score and physical constraints.
Use the validation build from controls.py for staged and 99% comparisons.
"""

import argparse
import csv
import json
import math
import re
import statistics
import subprocess
import sys
from pathlib import Path

here = Path(__file__).resolve().parent
sys.path.insert(0, str(here.parent / "2026-12-28-gradient"))
from desktop import env, fixture, seed
from score import verify

# For the "three" control both the forward model and the derivative stop
# at three legs. All other modes always score up to four legs.
modes = {
    "single": ("--single", "Single"),
    "double": ("", "SingleAndDouble"),
    "important": ("--important-paths", "Important"),
    "all": ("--all-paths", "All"),
    "three": ("", "SingleAndDouble"),
    "staged": ("--all-paths", "All"),
    "top99": ("--important-paths", "Important"),
}


def check_csv(path, rows, write):
    if write:
        with path.open("x", newline="") as f:
            writer = csv.DictWriter(f, fieldnames=rows[0], lineterminator="\n")
            writer.writeheader()
            writer.writerows(rows)
    with path.open(newline="") as f:
        saved = list(csv.DictReader(f))
    assert len(saved) == len(rows), path
    for i, (record, row) in enumerate(zip(saved, rows), start=2):
        assert record.keys() == row.keys(), (path, i)
        for key, value in row.items():
            # Python 3.12 changed how sum() accumulates floating-point times.
            # Allow rounding in seconds only. Keep fit records exact.
            if key.endswith("_s") and isinstance(value, float):
                assert math.isclose(float(record[key]), value, rel_tol=1e-12), (
                    path,
                    i,
                    key,
                )
            else:
                assert record[key] == ("" if value is None else str(value)), (
                    path,
                    i,
                    key,
                )


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("out", type=Path)
    p.add_argument("--binary", type=Path)
    p.add_argument("--controls", type=Path)
    p.add_argument("--radius", type=float, choices=[4.0, 5.2], default=4.0)
    p.add_argument("--seeds", type=int, default=6)
    p.add_argument("--passes", nargs="+", type=int, default=[0, 4])
    p.add_argument(
        "--modes",
        nargs="+",
        choices=modes,
        default=["single", "double", "important", "all"],
    )
    args = p.parse_args()
    if args.seeds < 1 or min(args.passes) < 0:
        p.error("Enter at least one seed and nonnegative pass limits.")
    if (
        args.binary
        and not args.controls
        and {"staged", "top99"}.intersection(args.modes)
    ):
        p.error("Supply --controls for staged or top99.")
    if args.binary:
        args.out.mkdir()
    raw = json.loads(fixture.read_bytes())
    spec = raw["request"]
    assert spec["calculator"]["path_radius"] == spec["catalogue"]["radius"] == 4
    assert spec["calculator"]["max_legs"] == spec["catalogue"]["max_legs"] == 4
    assert len(spec["problem"]["datasets"][0]["exafs"]["absorbers"]) == 256
    spec["catalogue"]["radius"] = spec["calculator"]["path_radius"] = args.radius
    wide = args.radius == 5.2
    inputs = {}
    for legs in (4, 3):
        if legs == 3 and "three" not in args.modes:
            continue
        spec["catalogue"]["max_legs"] = spec["calculator"]["max_legs"] = legs
        path = args.out / f"input-{legs}.json"
        if args.binary:
            with path.open("x") as f:
                json.dump(raw, f)
        assert json.loads(path.read_bytes()) == raw
        inputs[legs] = path

    runs, passes = [], []
    initial, first = {}, {}
    for i in range(args.seeds):
        run_seed = seed + i * 1000
        for n, limit in enumerate(args.passes[:: 1 if i % 2 == 0 else -1]):
            order = (
                args.modes[i % len(args.modes) :] + args.modes[: i % len(args.modes)]
            )
            for mode in order if (i + n) % 2 == 0 else reversed(order):
                if mode == "staged" and limit == 0:
                    continue
                flag, recorded = modes[mode]
                legs = 3 if mode == "three" else 4
                name = f"{run_seed}-{mode}-{limit}"
                data, log = (args.out / (name + s) for s in (".json", ".log"))
                if args.binary:
                    exe = args.controls if mode in ("staged", "top99") else args.binary
                    cmd = ["/usr/bin/time", "-l", exe.resolve()]
                    if flag:
                        cmd.append(flag)
                    cmd.extend(
                        [inputs[legs], "16", "0", str(run_seed), "-", str(limit)]
                    )
                    with data.open("xb") as out, log.open("xb") as err:
                        subprocess.run(
                            cmd,
                            stdout=out,
                            stderr=err,
                            env=env,
                            check=True,
                            timeout=2200,
                        )
                result = json.loads(data.read_bytes())
                assert result.get("validation_controls", False) == (
                    mode in ("staged", "top99")
                )
                memory = int(
                    re.search(r"(\d+)\s+maximum resident set size", log.read_text())[1]
                )
                cp = result["checkpoint"]
                assert cp["calculator"].startswith("rexafs-prepared-refeff-0.6.0-v1/")
                assert (
                    cp["completed"] == 0 and cp["settings"]["moves"]["seed"] == run_seed
                )
                assert cp["current"] == cp["best"] and cp["history"] == []
                report = cp["gradient"]
                assert report["settings"].get("paths", "Single") == recorded
                assert report["steps"] == 16 and report["pairs"] == (
                    13824 if wide else 4608
                )
                total = 215040 if wide and legs == 4 else 76800 if wide else 12288
                selected = {
                    "single": 0,
                    "double": 76800,
                    "important": 9216,
                    "all": 215040,
                    "three": 76800,
                    "staged": 0,
                    "top99": 15360,
                }
                expected = (
                    selected[mode]
                    if wide
                    else 0
                    if mode in ("single", "staged")
                    else 12288
                )
                used, omitted = (
                    report.get("multiple_paths", 0),
                    report.get("skipped_multiple_paths", 0),
                )
                assert used == expected, (mode, used, expected)
                assert used + omitted == (total if used else 0)
                assert (
                    initial.setdefault(legs, report["score_before"])
                    == report["score_before"]
                )
                key = (run_seed, "single" if mode == "staged" else mode)
                assert (
                    first.setdefault(key, report["trial_score"])
                    == report["trial_score"]
                )
                assert report.get("refinement", {}).get("pass_limit", 0) == limit
                extra = report.get("refinement", {}).get("passes", [])
                assert len(extra) <= limit
                score = report["score_before"]
                trials = retries = 0
                for step, record in enumerate([report, *extra]):
                    assert score == record["score_before"]
                    trials += record["steps"]
                    rejected = record.get("rejected_scores", [])
                    assert len(rejected) <= 2 and all(x >= score for x in rejected)
                    retries += len(rejected)
                    trial = record["trial_score"]
                    if trial is not None:
                        score = min(score, trial)
                    if mode == "staged" and step:
                        assert record["multiple_paths"] > 0
                    passes.append(
                        {
                            "radius_A": args.radius,
                            "legs": legs,
                            "seed": run_seed,
                            "mode": mode,
                            "limit": limit,
                            "step": step,
                            "trials": record["steps"],
                            "longer": record.get("multiple_paths", 0),
                            "skipped": record.get("skipped_multiple_paths", 0),
                            "retries": len(rejected),
                            "trial": trial,
                            "retained": score,
                        }
                    )
                assert score == cp["best"]["evaluation"]["score"]
                checks = verify(cp)
                stats = result["stats"]
                runs.append(
                    dict(
                        radius_A=args.radius,
                        legs=legs,
                        seed=run_seed,
                        mode=mode,
                        limit=limit,
                        completed=len(extra),
                        trials=trials,
                        retries=retries,
                        pairs=report["pairs"],
                        longer=used,
                        skipped=omitted,
                        setup_s=result["setup_seconds"],
                        fit_s=result["gradient_seconds"],
                        total_s=result["total_seconds"],
                        peak_bytes=memory,
                        exact_paths=stats["exact_paths"],
                        reused=stats["reused_active_paths"],
                        initial=report["score_before"],
                        score=score,
                        **checks,
                    )
                )
                print(
                    name,
                    round(result["total_seconds"], 4),
                    round(score, 10),
                    flush=True,
                )

    check_csv(args.out / "copper.csv", runs, args.binary)
    check_csv(args.out / "passes.csv", passes, args.binary)
    for limit in args.passes:
        for mode in args.modes:
            group = [r for r in runs if r["limit"] == limit and r["mode"] == mode]
            if group:
                print(
                    limit,
                    mode,
                    "medians",
                    {
                        k: statistics.median(r[k] for r in group)
                        for k in ("total_s", "score", "peak_bytes")
                    },
                )


if __name__ == "__main__":
    main()
