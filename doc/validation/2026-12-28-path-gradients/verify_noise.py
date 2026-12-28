"""Pair the three-leg noise study by input, seed and pass limit.

Run the adjacent 2026-12-28-gradient/refinement.py checker for each folder
first. This comparison never uses independent draws as if they were paired.
"""

import argparse
import csv
import json
from pathlib import Path
from statistics import median


def rows(directory):
    with (directory / "refinement.csv").open(newline="") as file:
        items = list(csv.DictReader(file))
    result = {
        (
            r["label"],
            float(r["noise"]),
            int(r["draw"]),
            int(r["seed"]),
            int(r["limit"]),
        ): r
        for r in items
    }
    assert len(result) == len(items) == 648
    return result


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("single", type=Path)
    p.add_argument("all_paths", type=Path)
    p.add_argument("important", type=Path)
    p.add_argument("--summary", type=Path)
    a = p.parse_args()
    single, full, top = map(rows, (a.single, a.all_paths, a.important))
    assert single.keys() == full.keys() == top.keys()
    levels = [0.0, 0.005, 0.05]
    for label, noise, draw, _, passes in single:
        if passes:
            continue
        path = f"{label}-{levels.index(noise)}-{draw}.json"
        raw = (a.single / path).read_bytes()
        assert (
            raw
            == (a.all_paths / path).read_bytes()
            == (a.important / path).read_bytes()
        )
        assert json.loads(raw)["request"]["calculator"]["max_legs"] == 3
    result = []
    for mode, other in [("all", full), ("important", top)]:
        for noise in levels:
            for limit in (0, 4):
                subset = [k for k in single if k[1] == noise and k[-1] == limit]
                assert len(subset) == (36 if noise == 0 else 144)
                fields = ["fitted", "clean", "distance_rmse_A"]
                if noise:
                    fields.append("validation")
                for field in fields:
                    pairs = [
                        (float(single[k][field]), float(other[k][field]))
                        for k in subset
                    ]
                    assert all(u > 0 and v >= 0 for u, v in pairs)
                    result.append(
                        {
                            "method": mode,
                            "noise": noise,
                            "passes": limit,
                            "metric": field,
                            "n": len(pairs),
                            "improved": sum(v < u for u, v in pairs),
                            "single": median(u for u, _ in pairs),
                            "other": median(v for _, v in pairs),
                            "median_ratio": median(v / u for u, v in pairs),
                        }
                    )
    if a.summary:
        with a.summary.open("x", newline="") as f:
            writer = csv.DictWriter(f, result[0], lineterminator="\n")
            writer.writeheader()
            writer.writerows(result)
    for row in result:
        if row["passes"] and row["metric"] in ("distance_rmse_A", "validation"):
            print(
                row["method"],
                row["noise"],
                row["metric"],
                round(row["median_ratio"], 6),
                row["improved"],
            )


if __name__ == "__main__":
    main()
