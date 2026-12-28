"""Check a periodic Cu desktop export against ASE and NumPy.

Use Python 3.11+ and pass the directory containing checkpoint.json. The
calculation below uses minimum images within half the cubic cell side.
Distances are in Å, angles are in degrees and variance divides by count.
"""

import argparse
import csv
import json
from pathlib import Path

import numpy as np
from ase.io import read


def records(file):
    with file.open(newline="") as stream:
        return list(csv.DictReader(stream))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument(
        "--cutoff", type=float, help="explore an export without shell tables"
    )
    parser.add_argument("--summary", type=Path)
    args = parser.parse_args()
    directory = args.directory
    cp = json.loads((directory / "checkpoint.json").read_bytes())["checkpoint"]
    shells = {}
    if args.cutoff is None:
        method = json.loads((directory / "shell-method.json").read_bytes())
        cutoff = method["cutoff_angstrom"]
        assert method["center_indices_zero_based"] == list(range(256))
        assert method["center"] == method["neighbor"] == "Cu"
        shells = {
            row["state"].lower(): row
            for row in records(directory / "shell-summary.csv")
        }
        assert set(shells) == {"initial", "best", "current"}
        hist = records(directory / "shell-angles.csv")
    else:
        cutoff = args.cutoff
    assert cp["problem"]["datasets"][0]["exafs"]["absorbers"] == list(range(256))
    curves = records(directory / "structural-curves.csv")
    states = []
    for label in ("initial", "best", "current"):
        config = cp[label]["structures"][0]["configuration"]
        extended = read(directory / (label + ".extxyz"), format="extxyz")
        assert (
            (extended.numbers == 29).all()
            and len(extended) == 256
            and extended.pbc.all()
        )
        x = extended.positions
        np.testing.assert_array_equal(x, [a["position"] for a in config["atoms"]])
        np.testing.assert_array_equal(extended.cell.array, config["cell"])
        cell = extended.cell.array
        side = cell[0, 0]
        np.testing.assert_allclose(cell, side * np.eye(3), atol=1e-12, rtol=0)
        assert 0 < cutoff < side / 2
        if label != "current":
            simple = read(directory / (label + ".xyz"), format="xyz")
            np.testing.assert_array_equal(simple.numbers, extended.numbers)
            np.testing.assert_allclose(simple.positions, x, atol=5.1e-13, rtol=0)
            assert not simple.pbc.any()
        if label == "initial":
            x0 = x
        displacement = x - x0
        displacement -= displacement.mean(axis=0)
        norm = np.linalg.norm(displacement, axis=1)

        delta = x[None, :, :] - x[:, None, :]
        delta -= np.rint(delta / side) @ cell
        distance = np.linalg.norm(delta, axis=2)
        np.fill_diagonal(distance, np.inf)
        pairs = distance[distance < cutoff]
        angles = []
        for coords, d in zip(delta, distance):
            bonds = coords[d < cutoff] / d[d < cutoff, None]
            u, v = np.triu_indices(len(bonds), k=1)
            angles.extend(np.rad2deg(np.arccos((bonds @ bonds.T)[u, v].clip(-1, 1))))
        a = np.array(angles)
        points = [
            row
            for row in curves
            if row["state"] == label and float(row["r_upper_angstrom"]) < side / 2
        ]
        edges = np.array(
            [float(points[0]["r_lower_angstrom"])]
            + [float(row["r_upper_angstrom"]) for row in points]
        )
        counts = np.histogram(distance, edges)[0] / len(x)
        volume = (4 * np.pi / 3) * np.diff(edges**3)
        g = counts / ((len(x) / side**3) * volume)
        np.testing.assert_allclose(
            counts,
            [float(r["neighbors_per_center"]) for r in points],
            rtol=0,
            atol=1e-12,
        )
        np.testing.assert_allclose(
            g, [float(r["g_r_dimensionless"]) for r in points], rtol=1e-12, atol=1e-12
        )

        numbers = {
            "cutoff_angstrom": cutoff,
            "coordination": len(pairs) / len(x),
            "mean_distance_angstrom": pairs.mean(),
            "distance_variance_angstrom2": pairs.var(),
            "angle_count": len(a),
            "mean_angle_deg": a.mean(),
            "angle_variance_deg2": a.var(),
            "rms_displacement_angstrom": np.sqrt(np.mean(norm**2)),
            "max_displacement_angstrom": norm.max(),
        }
        bins = np.histogram(a, np.arange(0, 181, 5))[0]
        if shells:
            for key, value in numbers.items():
                np.testing.assert_allclose(
                    float(shells[label][key]), value, rtol=1e-8, atol=5e-7, err_msg=key
                )
            rows = [r for r in hist if r["state"].lower() == label]
            bins = np.array([int(r["count"]) for r in rows])
            assert len(bins) == 36 and bins.sum() == len(a)
            # An ideal FCC cell has masses exactly on bin boundaries. Different
            # dot-product order may tip an angle into either adjacent bin.
            for i, running in enumerate(np.cumsum(bins)[:-1], 1):
                assert (a < i * 5 - 1e-6).sum() <= running <= (a < i * 5 + 1e-6).sum()
        print(label, {k: round(float(v), 7) for k, v in numbers.items()})
        states.append(
            dict(
                label=label,
                score=cp[label]["evaluation"]["score"],
                **numbers,
                r=((edges[:-1] + edges[1:]) / 2).tolist(),
                g=g.tolist(),
                angles=bins.tolist(),
            )
        )
    if args.summary:
        with args.summary.open("x") as stream:
            json.dump(states, stream, allow_nan=False)


if __name__ == "__main__":
    main()
