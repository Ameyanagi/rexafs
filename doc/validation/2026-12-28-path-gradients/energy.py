"""Replay Cu energy controls from the repository fixture or audit existing runs.

Supply --binary with a release rmc_gradient executable for a new directory.
Use macOS time -l to record peak resident bytes. Without --binary the script
reads saved results only. Print fractions, rather than percentages, to CSV.
"""

import argparse
import csv
import json
import math
import subprocess
import sys
from pathlib import Path

import numpy as np
from displacement import env, geometry, seed
from high_r import evaluate
from inputs import request

# Run the fixed and refined cases consecutively within each pair.
cases = [
    ("refine", 0, True, 4),
    ("fixed", 0, False, 4),
    ("long7", 7, True, 32),
    ("fixed7", 7, False, 4),
    ("refine7", 7, True, 4),
]
policy = {
    "bounds": [-15.0, 8.0],
    "interval": 250,
    "initial_step": 0.5,
    "radius": 1.0,
    "step": 0.1,
}


def inputs(start, refine):
    data = request(5.2, None)
    q = data["request"]
    (d,) = q["problem"]["datasets"]
    if start == 7:
        # Keep the desktop's measured-signal normalization. A difference in
        # the last digits can change the trajectory of a gradient search.
        assert math.isclose(d["exafs"]["weight"], 0.36699351298791016, rel_tol=1e-14)
        d["exafs"]["weight"] = 0.36699351298791016
        d["exafs"]["delta_e0"] = d["source"]["options"]["delta_e0"] = 7.0
    if refine:
        q["settings"]["energy_refinement"] = policy
    return data


def check(path, template, limit):
    record = json.loads(path.read_bytes())
    cp = record["checkpoint"]
    g = cp["gradient"]
    assert cp["problem"]["structures"] == template["problem"]["structures"]
    (actual,) = cp["problem"]["datasets"]
    (expected,) = template["problem"]["datasets"]
    assert actual["exafs"] == expected["exafs"]
    assert actual["objective"] == expected["objective"]
    assert cp["settings"] == template["settings"]
    assert cp["settings"]["moves"]["seed"] == seed and cp["completed"] == 0
    assert g["settings"]["paths"] == "SingleAndDouble"
    assert g["settings"]["max_steps"] == 16
    assert g["refinement"]["pass_limit"] == limit
    passes = g["refinement"]["passes"]
    updates = g.get("energy_updates", [])
    start = expected["exafs"]["delta_e0"]
    shift = start
    scores = [g["score_before"]]
    for trial in [g, *passes]:
        scores.extend(trial.get("rejected_scores", []))
        if trial.get("trial_score") is not None:
            scores.append(trial["trial_score"])
    assert bool(updates) == ("energy_refinement" in template["settings"])
    if updates:
        assert len(updates) == len(scores)
        best = math.inf
        for u, score in zip(updates, scores, strict=True):
            assert u["before"] == [shift]
            assert u["score_after"] == score <= u["score_before"]
            assert u["calculator"] == cp["calculator"]
            if score < best:
                best = score
                (shift,) = u["after"]
        assert cp["best"]["delta_e0"] == [shift]
    metrics, r, y, fit = evaluate(path)
    assert min(scores) == metrics["objective"]
    outer = (r >= 4) & (r < 5)
    diff = fit[outer] - y[outer]
    amplitude = np.abs(fit[outer]) - np.abs(y[outer])
    phase = 1 - np.sum(amplitude**2) / np.sum(np.abs(diff) ** 2)
    stats = geometry(cp, 0.2)
    result = {
        "start_eV": start,
        "refine": bool(updates),
        "pass_limit": limit,
        "passes": len(passes),
        "full_checks_including_start": len(scores),
        "trials": g["steps"] + sum(p["steps"] for p in passes),
        "absorber_requests": record["stats"]["requests"],
        "best_eV": shift,
        "objective": metrics["objective"],
        "r_1.15_5": metrics["total"],
        "r_1.15_4": metrics["inner"],
        "r_4_5": metrics["outer"],
        "r_4.5_5": metrics["upper"],
        "phase_share_4_5": phase,
        "atoms_at_limit": stats["at_limit"],
        "shortest_pair_A": stats["min_pair_A"],
        "seconds": record["total_seconds"],
    }
    return result, r, y, fit, updates


def figure(path, runs):
    import matplotlib

    matplotlib.use("Agg")
    import matplotlib.pyplot as plt

    fig, axes = plt.subplots(2, 2, figsize=(11.4, 7.4), layout="constrained")
    fig.suptitle(
        "Cu foil at 150 K   /   Starting ΔE₀ of +7.00 eV", fontsize=16, weight="bold"
    )
    names = ("fixed7", "refine7", "long7")
    labels = ("Fixed · 4 passes", "Refined · 4 passes", "Refined · 8 passes")
    colors = ("#b55515", "#3065b5", "#007e6a")
    _, r, y, _, _ = runs["fixed7"]
    for ax, fn, name in zip(
        axes[0], (np.abs, np.real), ("Magnitude", "Real component"), strict=True
    ):
        ax.plot(r, fn(y), color="#253247", lw=2.0, label="Measured")
        for key, label, color, style in zip(
            names, labels, colors, ("--", ":", "-"), strict=True
        ):
            ax.plot(r, fn(runs[key][3]), label=label, color=color, ls=style, lw=1.9)
        ax.set_xlim(3.87, 5.08)
        ax.set_ylim((-2.3, 2.35) if name == "Real component" else (0.0, 2.72))
        ax.set_xlabel("R (Å)")
        ax.set_title(name, loc="left", weight="bold")
        ax.axvspan(4.5, 5, color="#9eaec5", alpha=0.12)
    axes[0, 0].legend(frameon=False, ncol=2, fontsize=9, loc="upper left")
    ax = axes[1, 0]
    x = np.arange(3)
    for i, (key, color) in enumerate(zip(names, colors, strict=True)):
        height = [100 * runs[key][0][k] for k in ("r_1.15_5", "r_4_5", "r_4.5_5")]
        bars = ax.bar(x + (i - 1) * 0.25, height, width=0.23, color=color)
        ax.bar_label(bars, fmt="%.1f", fontsize=9, padding=3)
    ax.set_xticks(x, ["1.15–5 Å", "4–5 Å", "4.5–5 Å"])
    ax.set_ylim(0, 43)
    ax.set_title("Complex residual power (%)", loc="left", weight="bold")
    ax = axes[1, 1]
    u = runs["long7"][4]
    best = np.minimum.accumulate([a["score_after"] for a in u])
    kept = [x["after"][0] for i, x in enumerate(u) if i == 0 or best[i] < best[i - 1]]
    ax.plot(range(len(kept)), kept, color=colors[2], marker="o", markersize=5, lw=2)
    ax.scatter(
        [len(runs["refine7"][4]) - 1],
        [runs["refine7"][0]["best_eV"]],
        s=85,
        edgecolors=colors[1],
        facecolors="none",
        linewidth=1.8,
        zorder=5,
    )
    ax.set_xticks(range(len(kept)))
    ax.set_xlabel("Accepted structure updates after calibration")
    ax.set_ylabel("ΔE₀ (eV)")
    ax.set_title("Retained energy shift", loc="left", weight="bold")
    for ax in axes.flat:
        ax.spines[["top", "right"]].set_visible(False)
        ax.grid(axis="y", alpha=0.22)
        ax.set_axisbelow(True)
    with path.open("xb") as output:
        fig.savefig(output, format="png", dpi=165)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--plot", type=Path)
    args = parser.parse_args()
    if args.binary:
        args.directory.mkdir()
    runs = {}
    for name, start, refine, passes in cases:
        data = inputs(start, refine)
        source = args.directory / f"{name}.json"
        result = args.directory / f"{name}-result.json"
        log = args.directory / f"{name}-run.log"
        if args.binary:
            with source.open("x") as f:
                json.dump(data, f, allow_nan=False)
            with result.open("xb") as out, log.open("xb") as err:
                subprocess.run(
                    [
                        "/usr/bin/time",
                        "-l",
                        args.binary.resolve(),
                        "--single-double",
                        source,
                        "16",
                        "0",
                        str(seed),
                        "-",
                        str(passes),
                    ],
                    env=env,
                    stdout=out,
                    stderr=err,
                    check=True,
                )
        assert json.loads(source.read_bytes()) == data
        runs[name] = check(result, data["request"], passes)
        row = runs[name][0]
        row["peak_resident_bytes"] = next(
            int(line.split()[0])
            for line in log.read_text().splitlines()
            if "maximum resident set size" in line
        )
    for _, r, y, _, _ in runs.values():
        np.testing.assert_array_equal(r, runs["fixed"][1])
        np.testing.assert_array_equal(y, runs["fixed"][2])
    short = runs["refine7"][4]
    assert runs["long7"][4][: len(short)] == short
    if args.plot:
        figure(args.plot, runs)
    writer = csv.DictWriter(
        sys.stdout, ["case", *runs["fixed"][0]], lineterminator="\n"
    )
    writer.writeheader()
    for name, (row, *_) in runs.items():
        writer.writerow({"case": name, **row})


if __name__ == "__main__":
    main()
