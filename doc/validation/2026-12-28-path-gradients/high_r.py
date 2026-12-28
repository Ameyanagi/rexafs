"""Compare Cu fits with a common complex-space metric, without R-window taper.

The official loss still uses both windows and its own experimental normalization.
The regional comparison applies just the same k window to every input, keeping
the two edges of the 4–5 Å interval visible. No data are refitted in this check.
"""

import argparse
import csv
import json
import math
import sys
from pathlib import Path

import numpy as np

here = Path(__file__).resolve().parent
sys.path.insert(0, str(here.parent / "2026-12-28-gradient"))
from score import verify, window


def transform(data, chi):
    t, ex = data["objective"]["R"], data["exafs"]
    k = np.array(ex["k"])
    dk, n = t["kstep"], t["nfft"]
    grid = np.arange(round(k[-1] / dk) + 1) * dk
    assert np.all(np.array(ex["sigma"]) == 1.0) and ex["kweight"] == 2
    y = np.interp(grid, k, np.array(chi) * k**2, left=0, right=0)
    w = window(grid, t["kmin"], t["kmax"], t["dk"], t["dk2"])
    r = np.arange(n // 2 + 1) * math.pi / (n * dk)
    return r, np.fft.rfft(y * w, n) * (dk / math.sqrt(math.pi))


def evaluate(path):
    record = json.loads(path.read_bytes())
    cp = record["checkpoint"]
    (data,) = cp["problem"]["datasets"]
    verify(cp)
    r, observed = transform(data, data["exafs"]["chi"])
    state = cp["best"]["evaluation"]
    _, fitted = transform(data, state["datasets"][0]["chi"])
    if (path.parent / "fit-r.csv").is_file():
        with (path.parent / "fit-r.csv").open() as f:
            table = list(csv.DictReader(f))
        for curve, key in [(observed, "experimental"), (fitted, "best")]:
            desktop = [
                complex(float(row[key + "_real"]), float(row[key + "_imag"]))
                for row in table
            ]
            np.testing.assert_allclose(
                curve[: len(desktop)], desktop, atol=2e-12, rtol=0
            )
    g = cp.get("gradient") or {}
    result = {
        "file": path.stem,
        "end": data["objective"]["R"]["rmax"],
        "corrections": len(g.get("refinement", {}).get("passes", [])),
        "objective": state["score"],
        "seconds": record.get("total_seconds"),
    }
    for lo, hi, name in [
        (1.15, 4, "inner"),
        (4, 5, "outer"),
        (1.15, 5, "total"),
        (4, 4.5, "lower"),
        (4.5, 5, "upper"),
        (5, 6, "beyond"),
    ]:
        region = (r >= lo) & (r < hi)
        y, fit = observed[region], fitted[region]
        power = np.vdot(y, y).real
        result[name] = float(np.vdot(fit - y, fit - y).real / power)
        result[name + "_real"] = float(np.sum((fit.real - y.real) ** 2) / power)
        result[name + "_imag"] = float(np.sum((fit.imag - y.imag) ** 2) / power)
        if name in ("lower", "upper"):
            result[name + "_peaks"] = [float(abs(a).max()) for a in [y, fit]]
    return result, r, observed, fitted


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("files", nargs="+", type=Path)
    parser.add_argument("--plot-data", type=Path)
    args = parser.parse_args()
    lines = []
    for path in args.files:
        summary, r, data, fit = evaluate(path)
        print(
            path.name,
            {
                k: round(v, 6) if isinstance(v, float) else v
                for k, v in summary.items()
                if k
                in (
                    "end",
                    "objective",
                    "corrections",
                    "seconds",
                    "inner",
                    "outer",
                    "total",
                    "lower",
                    "upper",
                    "beyond",
                )
            },
        )
        mask = r <= 7

        def xy(a, mask=mask):
            return np.stack([a.real, a.imag], axis=1)[mask].round(10).tolist()

        if not lines:
            export = {"r": r[mask].round(10).tolist(), "data": xy(data), "fits": lines}
        assert xy(data) == export["data"] and np.array_equal(
            r[mask].round(10), export["r"]
        )
        lines.append({"summary": summary, "curve": xy(fit)})
    if args.plot_data:
        with args.plot_data.open("x") as f:
            json.dump(export, f, allow_nan=False, separators=(",", ":"))


if __name__ == "__main__":
    main()
