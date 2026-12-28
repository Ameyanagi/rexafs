"""Independently check the measured Cu fixture in complex radial space.

Uses NumPy's I0 and forward transform. This checks the stored spectra against
the observed spectrum, independently of the optimizer and the Rust transform.
It does not infer whether the fitted coordinates are physically unique.
"""
from pathlib import Path
import json
import math
import numpy as np


def window(grid, lo, hi, width, right):
    step = grid[1]
    low = grid[max(0, math.floor((lo - width / 2) / step + 1e-4))]
    high = grid[min(len(grid) - 1, math.floor((hi + (right or width) / 2) / step + 1e-4))]
    x = (2 * grid - high - low) / (high - low)
    return (np.i0(width * np.sqrt(np.maximum(0, 1 - x * x))) - 1) / (np.i0(width) - 1)


def score(data, model):
    d, t = data["exafs"], data["objective"]["R"]
    assert t["window"] == t["rwindow"] == "KaiserBessel" and t["fitspace"] == "R"
    k = np.array(d["k"])
    dk, n = t["kstep"], t["nfft"]
    grid = np.arange(round(k[-1] / dk) + 1) * dk
    samples = (model - np.array(d["chi"])) * k ** d["kweight"] / d["sigma"]
    residual = np.interp(grid, k, samples, left=0, right=0)
    w = window(grid, t["kmin"], t["kmax"], t["dk"], t["dk2"])
    r = np.arange(n // 2 + 1) * (math.pi / (n * dk))
    transformed = np.fft.rfft(residual * w, n) * (dk / math.sqrt(math.pi))
    transformed *= window(r, t["rmin"], t["rmax"], t["dr"], t["dr2"])
    mask = (r >= t["rmin"]) & (r <= t["rmax"])
    real = float(d["weight"] * np.mean(transformed[mask].real ** 2))
    imag = float(d["weight"] * np.mean(transformed[mask].imag ** 2))
    return real, imag


def verify(cp):
    (dataset,) = cp["problem"]["datasets"]
    for which in ("initial", "current", "best"):
        state = cp[which]
        (spectrum,) = state["evaluation"]["datasets"]
        real, imag = score(dataset, spectrum["chi"])
        recorded = state["evaluation"]["score"]
        assert state["penalty"] == 0
        assert math.isclose(real + imag, recorded, rel_tol=2e-11, abs_tol=1e-13), (
            which, real + imag, recorded
        )
    origin = np.array([a["position"] for a in cp["problem"]["structures"][0]["configuration"]["atoms"]])
    atoms = np.array([a["position"] for a in cp["best"]["structures"][0]["configuration"]["atoms"]])
    assert np.array_equal(origin[0], atoms[0]) and origin.shape == atoms.shape == (256, 3)
    shifts = np.linalg.norm(atoms - origin, axis=1)
    assert shifts.max() <= cp["settings"]["moves"]["max_displacement"] + 1e-12
    cell = np.array(cp["problem"]["structures"][0]["configuration"]["cell"])
    assert np.allclose(cell, np.diag(cell.diagonal()), rtol=0, atol=1e-12)
    delta = atoms[:, None] - atoms[None, :]
    delta -= np.rint(delta / cell.diagonal()) * cell.diagonal()
    a, b = np.triu_indices(len(atoms), k=1)
    shortest = np.linalg.norm(delta[a, b], axis=1).min()
    assert shortest >= cp["settings"]["moves"]["min_distance"] - 1e-12
    return dict(real=real, imag=imag, max_shift_A=float(shifts.max()), min_pair_A=float(shortest))


if __name__ == "__main__":
    import sys
    if not __debug__:
        raise SystemExit("Run without -O")
    for file in map(Path, sys.argv[1:]):
        cp = json.loads(file.read_bytes())["checkpoint"]
        print(file.name, cp["best"]["evaluation"]["score"], verify(cp))
