"""Recompute the published comparisons with Python 3 and no third-party packages.

Run this script beside the CSV files, optionally passing one section name.
The raw measurements are paired by case or by seed, never by rank.
"""
import argparse
import csv
import math
from pathlib import Path
from statistics import median

HERE = Path(__file__).resolve().parent


def read(name, count):
    with (HERE / (name + ".csv")).open() as f:
        rows = list(csv.DictReader(f))
    if len(rows) != count:
        raise ValueError(f"{name} needs {count} rows")
    return rows


def column(rows, key):
    values = [float(r[key]) for r in rows]
    assert all(math.isfinite(x) for x in values)
    return values


def paired(left, right, field):
    """Return the relative decrease from each baseline to its paired result."""
    a, b = column(left, field), column(right, field)
    assert len(a) == len(b)
    return [100 * (1 - y / x) for x, y in zip(a, b)]


def table(headings, rows, *, blank_after=True):
    print("|", " | ".join(headings), "|")
    print("|---" + "|---:" * (len(headings) - 1) + "|")
    for row in rows:
        print("|", " | ".join(map(str, row)), "|")
    if blank_after:
        print()


def search():
    runs = read("search", 121)
    groups = {}
    for r in runs:
        groups.setdefault(r["method"], []).append(r)
    seeds = list(range(20260918, 20270919, 1000))
    rows = []
    for name, group in groups.items():
        group.sort(key=lambda r: int(r["seed"]))
        assert sorted(int(r["order"]) for r in group) == list(range(1, 12))
        assert [int(r["seed"]) for r in group] == seeds
        scores = [column(group, f"best_{t}s") for t in (5, 10, 20)]
        assert all(a >= b >= c for a, b, c in zip(*scores))
        rows.append([name, *(f"{median(s):.5f}" for s in scores),
                     f"{min(scores[-1]):.5f}–{max(scores[-1]):.5f}",
                     int(median(column(group, "completed")))])
    table(["Method", "5 s", "10 s", "20 s", "Range at 20 s", "Units"],
          sorted(rows, key=lambda row: float(row[3])))
    for old, new in (("genetic", "guided"), ("hybrid", "guided-hybrid"),
                     ("seeded", "guided"), ("local", "guided"),
                     ("seeded-hybrid", "guided-hybrid"), ("local-hybrid", "guided-hybrid"),
                     ("guided", "guided-hybrid"), ("gradient", "corrected"),
                     ("guided", "corrected"), ("guided-hybrid", "corrected")):
        changes = paired(groups[old], groups[new], "best_20s")
        change = median(changes)
        direction = "decrease" if change >= 0 else "increase"
        print(f"{new} vs {old} at 20 s, median {direction} {abs(change):.2f}%, "
              f"lower in {sum(x > 0 for x in changes)} of {len(changes)}, tied in {changes.count(0)}")


def worker():
    for name, n in (("release-target", 8), ("release-transfer", 16)):
        data = read(name, n)
        for target in sorted(set(r["target"] for r in data), key=float, reverse=True):
            pairs = {}
            for r in data:
                if r["target"] == target:
                    key = r["label"].rsplit("-", 1)[0]
                    pairs.setdefault(key, {})[r["starts"]] = r
            assert len(pairs) == 4
            mc, grad = [[p[i] for p in pairs.values()] for i in ("0", "1")]
            assert all(a["seed"] == b["seed"] for a, b in zip(mc, grad))
            hits = [(a, b) for a, b in zip(mc, grad) if a["hit"] == b["hit"] == "True"]
            print(f"Target {target}, {len(hits)} of {len(mc)} pairs both reached the target")
            if len(hits) == len(mc):
                times = [column(side, "worker_s") for side in (mc, grad)]
                ratios = [a / b for a, b in zip(*times)]
                print(f"Median worker times {median(times[0]):.3f} s and {median(times[1]):.3f} s, "
                      f"median ratio {median(ratios):.2f}× ({min(ratios):.2f}–{max(ratios):.2f}×)")
    data = read("release-budget", 6)
    full = {r["label"]: r for r in data}
    assert full["old"]["numerical_sha256"] == full["new"]["numerical_sha256"]
    assert full["gradient"]["attempts"] == "0" and full["continue"]["attempts"] == "10000"
    table(["Run", "Time (s)", "Score", "Peak RSS (MiB)"],
          [[r["label"], f"{float(r['worker_s']):.3f}", f"{float(r['best']):.6f}",
            f"{float(r['peak_rss_bytes']) / 2**20:.1f}"] for r in data])
    runs = read("refine", 36)
    rows = []
    settings = {}
    for starts in ("1", "8"):
        groups = [sorted((r for r in runs if (r["starts"], r["pass_limit"]) == (starts, p)),
                         key=lambda r: r["seed"]) for p in ("0", "4", "32")]
        for group in groups:
            assert len(group) == 6
            assert [r["seed"] for r in group] == [str(20260918 + i * 1000) for i in range(6)]
            settings[starts, group[0]["pass_limit"]] = group
            changes = paired(groups[0], group, "best")
            assert min(changes) >= 0
            rows.append([starts, group[0]["pass_limit"], f"{median(column(group, 'worker_s')):.3f}",
                         f"{median(column(group, 'best')):.6f}", f"{median(changes):.1f}%",
                         sum(x > 0 for x in changes)])
    table(["Starts", "Pass limit", "Time (s)", "Score", "Decrease from 0", "Wins out of 6"], rows)
    for old, new in [(("8", "0"), ("1", "4")), (("1", "4"), ("1", "32"))]:
        for key in ("best", "worker_s"):
            changes = paired(settings[old], settings[new], key)
            delta = median(changes)
            direction = "lower" if delta >= 0 else "higher"
            print(f"Starts and passes {old} to {new}, {key} {abs(delta):.1f}% {direction}, "
                  f"lower on {sum(x > 0 for x in changes)} of {len(changes)} seeds")


def allocation():
    runs = read("allocation", 8)
    before, after = [sorted((r for r in runs if r["label"].endswith(label)), key=lambda r: r["seed"])
                     for label in ("before", "after")]
    assert len(before) == len(after) == 4
    assert all(a["seed"] == b["seed"] and a["numerical_sha256"] == b["numerical_sha256"]
               for a, b in zip(before, after))
    for key, scale in (("worker_s", 1), ("peak_rss_bytes", 2**20), ("peak_footprint_bytes", 2**20)):
        for name, group in (("before", before), ("after", after)):
            v = [x / scale for x in column(group, key)]
            print(f"{name} {key.removesuffix('_bytes')}, median {median(v):.2f}, "
                  f"range {min(v):.2f}–{max(v):.2f}" + (" MiB" if scale > 1 else " s"))
        print(f"Paired decrease {median(paired(before, after, key)):.1f}%")


def refinement():
    runs = read("refinement", 972)
    print("""# How additional gradient passes affect six simulated structures

Each row compares fits to the same training data with the same starting
seed. See the [experimental design](README.md#do-further-passes-recover-the-structure)
and [all 972 results](refinement.csv). There is one true geometry per row
label. Variations between draws measure the effect of initialization and,
in the noisy cases, measurement noise for that geometry.

The columns **0**, **4** and **32** give the median error for each limit
on additional passes. A run can stop earlier. **Δ4** and **Δ32** give
the median of the individual differences from zero extra passes. A
negative difference means lower error. **Wins** counts strict decreases
from that same baseline. Ties earn no credit.

- `fitted`, `validation` and `clean` give the mean squared difference in
  k²χ between the prediction and the training measurement, an independent
  noise realization, and the noiseless signal respectively. With wavenumber
  k in Å⁻¹ and dimensionless χ the squared differences are in Å⁻⁴.
- `distance_rmse_A` is the root mean square error of labelled atom-pair
  distances in Å. The [calculation](depth.py) uses the nearest periodic
  image for the cubic alloy cells. The particles have no periodic images.

Run `python3 summary.py refinement` in this folder to reproduce this page.
""")
    zero = int(sum(column(runs, "zero_step")))
    passes = int(sum(column(runs, "passes")))
    print(f"The runs recorded {passes:,} passes in total, including {zero} with no radial trials.\n")
    levels = (0., 0.005, 0.05)
    for noise in levels:
        rows = []
        continuation = []
        if noise:
            print(f"## Noise standard deviation of {noise} Å⁻² in k²χ\n")
            print("Each comparison uses 24 pairs of training and validation draws per structure.\n")
        else:
            print("## Noise-free control\n")
            print("Each comparison uses six starting seeds per structure. The training,\n"
                  "validation and clean signals coincide, so only one spectral error appears.\n")
        for label in dict.fromkeys(r["label"] for r in runs):
            groups = [sorted((r for r in runs if r["label"] == label and float(r["noise"]) == noise
                              and int(r["limit"]) == limit), key=lambda r: int(r["draw"]))
                      for limit in (0, 4, 32)]
            for group in groups:
                assert [int(r["draw"]) for r in group] == list(range(24 if noise else 6))
                assert all(r["seed"] == b["seed"] for r, b in zip(group, groups[0]))
                if not noise:
                    assert all(r["validation"] == r["clean"] and
                               math.isclose(float(r["validation"]), float(r["fitted"]),
                                            rel_tol=2e-11, abs_tol=1e-14) for r in group)
            within = [label]
            for key in ("fitted", "validation", "clean", "distance_rmse_A"):
                if not noise and key in ("validation", "clean"):
                    continue
                values = [column(g, key) for g in groups]
                if key == "fitted":
                    assert all(a >= b >= c for a, b, c in zip(*values))
                if noise:
                    changes = [b - a for a, b in zip(values[1], values[2])]
                    within.append(" / ".join(map(str, (sum(x < 0 for x in changes),
                                                       changes.count(0), sum(x > 0 for x in changes)))))
                # A negative difference means smaller error after refinement.
                differences = [[x - base for x, base in zip(v, values[0])] for v in values[1:]]
                rows.append([label, f"`{key}`", *(f"{median(v):.5g}" for v in values),
                             *(f"{median(d):+.4g}" for d in differences),
                             *(sum(x < 0 for x in d) for d in differences)])
            continuation.append(within)
        table(["Structure", "Error", "0", "4", "32", "Δ4", "Δ32", "Wins 4", "Wins 32"], rows)
        if noise:
            print("### What changed when the pass limit increased from 4 to 32?\n")
            print("Each cell counts **lower / equal / higher** errors in 24 matched draws.\n"
                  "An early stop can give identical results at both limits.\n")
            table(["Structure", "Training", "Validation", "Noiseless signal", "Pair distances"],
                  continuation, blank_after=noise != levels[-1])


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run with assertions enabled.")
    sections = {f.__name__: f for f in (search, worker, allocation, refinement)}
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("section", nargs="?", choices=sections)
    args = parser.parse_args()
    for show in ([sections[args.section]] if args.section else sections.values()):
        show()
