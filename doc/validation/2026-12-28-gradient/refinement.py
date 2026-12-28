"""Check extra gradient passes on independent noise draws for each fixed structure.

Use NumPy 2.0.2 and the release examples rmc_hypotheses and rmc_gradient.
Run with --binaries to create the experiment or omit it for offline verification.
The optimizer sees only the training spectrum. Noise-free rows are controls,
so validation equals training loss there. Each motif has a single true geometry.

The later --all-paths, --important-paths and --paired-single experiments use the same inputs
and seeds, with separate directories for zero and four passes. Omitting them
reproduces the original 0.2.18 study, including the 32-pass runs.
"""
import argparse
import copy
import csv
import json
import math
from pathlib import Path
import subprocess

import numpy as np

from depth import distances
from desktop import env, seed


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--binaries", type=Path)
    methods = parser.add_mutually_exclusive_group()
    methods.add_argument("--all-paths", action="store_true")
    methods.add_argument("--important-paths", action="store_true")
    methods.add_argument("--paired-single", action="store_true")
    args = parser.parse_args()
    path_mode = "Important" if args.important_paths else "All" if args.all_paths else "Single"
    modes = (0, 4) if path_mode != "Single" or args.paired_single else (0, 4, 32)
    flags = ["--single"] if args.paired_single else []
    if path_mode != "Single":
        flags = [f"--{path_mode.lower()}-paths"]
    if args.binaries:
        args.out.mkdir()

    def run(out, program, *argv):
        if args.binaries:
            with out.open("xb") as f, out.with_suffix(".log").open("xb") as log:
                subprocess.run([args.binaries.resolve() / program, *map(str, argv)],
                               timeout=360, check=True, stdout=f, stderr=log, env=env)
        return json.loads(out.read_bytes())

    rows = []
    labels = ["Cu8Pd24-ordered", "Cu8Pd24-random", "Cu13-cuboctahedron",
              "Cu13-icosahedron", "Cu19-octahedron", "Cu19-double-icosahedron"]
    for i, label in enumerate(labels):
        mode = "alloy" if label.startswith("Cu8") else "sizes"
        source = run(args.out / f"{label}.json", "rmc_hypotheses", mode, label)
        assert source["truth"]["label"] == label
        truth = distances(source["truth"]["configuration"])
        chosen, = [h for h in source["hypotheses"] if h["label"] == label]
        data, = chosen["request"]["problem"]["datasets"]
        d = data["exafs"]
        k2 = np.square(d["k"])
        assert data["objective"] == "K" and d["kweight"] == 2 and d["weight"] == 1
        assert d["sigma"] == [1.] * len(k2) and k2.shape == (71,)
        clean = np.array(d["chi"])
        for level, noise in enumerate((0., 0.005, 0.05)):
            for draw in range(6 if level == 0 else 24):
                fit_seed = seed + draw * 1000
                rng = np.random.Generator(np.random.PCG64([20261228, i, level, draw]))
                fit, test = clean + noise * rng.standard_normal((2, len(k2))) / k2
                case = copy.deepcopy(chosen)
                case["request"]["problem"]["datasets"][0]["exafs"]["chi"] = fit.tolist()
                stem = args.out / f"{label}-{level}-{draw}"
                request = stem.with_suffix(".json")
                if args.binaries:
                    with request.open("x") as f:
                        json.dump(case, f)
                assert json.loads(request.read_bytes()) == case
                previous = None
                for limit in modes:
                    result = run(args.out / f"{stem.name}-{limit}.json",
                                 "rmc_gradient", *flags, request, 16, 0, fit_seed, "-", limit)
                    cp = result["checkpoint"]
                    assert cp["calculator"].startswith("rexafs-prepared-refeff-0.6.0-v1/")
                    settings = cp["settings"]["moves"]
                    assert settings["seed"] == fit_seed and cp["completed"] == 0
                    assert cp["history"] == [] and cp["current"] == cp["best"]
                    report = cp["gradient"]
                    assert report["settings"].get("paths", "Single") == path_mode
                    assert report["settings"]["jitter"] == 0.003
                    assert report["settings"]["max_steps"] == 16
                    record = report.pop("refinement", None)
                    assert (record is not None) == (limit > 0)
                    checks = record["passes"] if record else []
                    for item in [report, *checks]:
                        retries = item.get("rejected_scores", [])
                        assert len(retries) <= 2 and all(
                            s >= item["score_before"] and math.isfinite(s) for s in retries
                        )
                        if retries:
                            assert path_mode != "Single"
                            assert item.get("multiple_paths", 0) + item.get("skipped_multiple_paths", 0) > 0
                            assert item["trial_score"] is not None
                    if record:
                        assert record["pass_limit"] == limit and len(checks) <= limit
                    if previous is not None:
                        start, prefix = previous
                        assert report == start and checks[:len(prefix)] == prefix
                    previous = (report, checks)
                    score = report["score_before"]
                    improving = report["outcome"] == "Accepted"
                    if improving:
                        score = report["trial_score"]
                    for check in checks:
                        assert improving and score == check["score_before"] and 0 <= check["steps"] <= 64
                        trial = check["trial_score"]
                        improving = trial is not None and trial < score
                        if improving:
                            score = trial
                    assert len(checks) == limit or not improving
                    best = cp["best"]
                    assert score == best["evaluation"]["score"] and best["penalty"] == 0
                    phi = np.array(best["evaluation"]["datasets"][0]["chi"])

                    def loss(observation):
                        return float(np.mean(np.square(k2 * (phi - observation))))

                    assert math.isclose(score, loss(fit), rel_tol=2e-11, abs_tol=1e-14)
                    geometry = best["structures"][0]["configuration"]
                    origin = case["request"]["problem"]["structures"][0]["configuration"]
                    assert geometry["cell"] == origin["cell"]
                    assert [a["atomic_number"] for a in geometry["atoms"]] == [
                        a["atomic_number"] for a in origin["atoms"]]
                    shift = np.array([a["position"] for a in geometry["atoms"]]) - np.array(
                        [a["position"] for a in origin["atoms"]])
                    assert np.linalg.norm(shift, axis=1).max() <= settings["max_displacement"] + 1e-12
                    fitted = distances(geometry)
                    assert fitted.min() >= settings["min_distance"] - 1e-12
                    rows.append(dict(label=label, noise=noise, draw=draw, seed=fit_seed,
                                     limit=limit, passes=len(checks),
                                     zero_step=sum(p["steps"] == 0 for p in checks),
                                     trials=report["steps"] +
                                     sum(p["steps"] for p in checks), fitted=score,
                                     validation=loss(test), clean=loss(clean),
                                     distance_rmse_A=float(np.sqrt(np.mean((fitted - truth) ** 2))),
                                     max_shift_A=float(np.linalg.norm(shift, axis=1).max())))
        print(label, "verified", flush=True)
    path = args.out / "refinement.csv"
    if args.binaries:
        with path.open("x") as f:
            writer = csv.DictWriter(f, fieldnames=list(rows[0]), lineterminator="\n")
            writer.writeheader()
            writer.writerows(rows)
    with path.open() as f:
        assert len(rows) == 324 * len(modes)
        assert list(csv.DictReader(f)) == [{k: str(v) for k, v in row.items()} for row in rows]


if __name__ == "__main__":
    main()
