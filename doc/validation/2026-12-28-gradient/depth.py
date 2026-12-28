"""Check the effect of the gradient trial limit, independently of elapsed time.

Run with --binaries pointing to a release build of rmc_hypotheses and
rmc_gradient. Omit it to verify the saved runs. Use python3 without -O.
"""
import argparse
import csv
import json
from pathlib import Path
import subprocess

import numpy as np

from desktop import env, fixture
from score import verify


def distances(configuration):
    """All labelled pair distances in Å, with minimum images in cubic cells."""
    positions = np.array([a["position"] for a in configuration["atoms"]])
    i, j = np.triu_indices(len(positions), k=1)
    delta = positions[i] - positions[j]
    if configuration.get("cell") is not None:
        cell = np.array(configuration["cell"])
        np.testing.assert_array_equal(cell, np.diag(cell.diagonal()))
        delta -= np.rint(delta / cell.diagonal()) * cell.diagonal()
    return np.linalg.norm(delta, axis=1)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--binaries", type=Path)
    args = parser.parse_args()
    if args.binaries:
        args.out.mkdir()

    def read(file, *command):
        if args.binaries:
            with file.open("xb") as f, file.with_suffix(".log").open("xb") as err:
                subprocess.run([args.binaries / command[0], *command[1:]], env=env,
                               stdout=f, stderr=err, timeout=300, check=True)
        return json.loads(file.read_bytes())

    rows = []
    labels = ["Cu-foil", "Cu8Pd24-ordered", "Cu8Pd24-random", "Cu13-cuboctahedron",
              "Cu13-icosahedron", "Cu19-octahedron", "Cu19-double-icosahedron"]
    for label in labels:
        request = fixture
        truth = None
        if label != "Cu-foil":
            mode = "alloy" if label.startswith("Cu8") else "sizes"
            data = read(args.out / f"{label}.json", "rmc_hypotheses", mode, label)
            assert data["truth"]["label"] == label
            truth = distances(data["truth"]["configuration"])
            chosen, = [h for h in data["hypotheses"] if h["label"] == label]
            request = args.out / f"{label}-request.json"
            if args.binaries:
                request.write_text(json.dumps(chosen))
            assert json.loads(request.read_bytes()) == chosen
        for block in range(6):
            seed = 20260918 + 1000 * block
            for cap in (16, 64, 128, 256):
                run = read(args.out / f"{label}-{seed}-{cap}.json",
                           "rmc_gradient", request, str(cap), "0", str(seed))
                cp = run["checkpoint"]
                g = cp["gradient"]
                assert cp["settings"]["moves"]["seed"] == seed and cp["completed"] == 0
                assert g["settings"]["max_steps"] == cap and g["settings"]["jitter"] == 0.003
                assert g["steps"] <= cap
                best = cp["best"]["evaluation"]["score"]
                assert best <= g["score_before"]
                pair_errors = {}
                if truth is None:
                    verify(cp)
                else:
                    for point in ("initial", "best"):
                        model = cp[point]["structures"][0]["configuration"]
                        diff = distances(model) - truth
                        pair_errors[point + "_distance_rmse_A"] = float(np.sqrt(np.mean(diff**2)))
                rows.append(dict(label=label, seed=seed, cap=cap, steps=g["steps"],
                                 outcome=g["outcome"], initial=g["score_before"],
                                 proxy=g["proxy_loss"], checked=best, **pair_errors))
        print(label, "checked", flush=True)
    path = args.out / "depth.csv"
    if args.binaries:
        with path.open("x") as f:
            writer = csv.DictWriter(f, fieldnames=list(rows[-1]), lineterminator="\n")
            writer.writeheader()
            writer.writerows(rows)
    with path.open() as f:
        reader = csv.DictReader(f)
        fields = reader.fieldnames
        assert list(reader) == [{k: str(row[k]) if row.get(k) is not None else "" for k in fields}
                                for row in rows]


if __name__ == "__main__":
    main()
