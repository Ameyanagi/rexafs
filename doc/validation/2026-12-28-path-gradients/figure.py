"""Draw the matched Cu comparison from checked CSVs and high_r.py --plot-data."""

import argparse
import csv
import gzip
import json
from pathlib import Path

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt
import numpy as np


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("table", type=Path)
    parser.add_argument("trajectory", type=Path)
    parser.add_argument("spectra", type=Path)
    parser.add_argument("figure", type=Path)
    args = parser.parse_args()
    with args.table.open() as f:
        records = {row["method"]: row for row in csv.DictReader(f)}
    gradient, rmc = records["SingleAndDouble"], records["RMC"]
    assert gradient["seed"] == rmc["seed"]
    with gzip.open(args.trajectory, "rt") as f:
        moves = np.loadtxt(f, delimiter=",", skiprows=1)
    x, y = moves[:, 1], moves[:, 2]
    assert len(x) == int(rmc["moves"]) and y[-1] == float(rmc["score"])
    seconds, score = float(gradient["seconds"]), float(gradient["score"])
    i = np.searchsorted(x, seconds, side="right") - 1
    assert i + 1 == int(gradient["rmc_attempts"]) and y[i] == float(
        gradient["rmc_best"]
    )
    data = json.loads(args.spectra.read_bytes())
    r = np.array(data["r"])
    observed = np.array(data["data"])
    series = [
        next(
            s for s in data["fits"] if s["summary"]["objective"] == float(row["score"])
        )
        for row in [rmc, gradient]
    ]

    ink, muted, orange, blue = "#162e44", "#4e6575", "#ba4d16", "#007977"
    plt.rcParams.update(
        {
            "font.size": 11,
            "text.color": ink,
            "axes.labelcolor": muted,
            "xtick.color": muted,
            "ytick.color": muted,
            "axes.spines.top": False,
            "axes.spines.right": False,
            "axes.edgecolor": "#c7d4db",
            "axes.titleweight": "bold",
            "axes.titlecolor": ink,
        }
    )
    fig = plt.figure(figsize=(13, 7.3))
    grid = fig.add_gridspec(
        2,
        2,
        width_ratios=[1, 1.18],
        hspace=0.5,
        wspace=0.23,
        left=0.075,
        right=0.967,
        bottom=0.2,
        top=0.78,
    )
    timer = fig.add_subplot(grid[:, 0])
    signal = fig.add_subplot(grid[0, 1])
    error = fig.add_subplot(grid[1, 1])
    fig.text(0.045, 0.925, "Fitting copper through 5 Å", fontsize=21, fontweight="bold")
    fig.text(
        0.045,
        0.874,
        "Cu K edge  ·  150 K  ·  256 sites  ·  "
        "Same starting crystal and seed  ·  Four-leg scoring through 5.2 Å effective radius",
        fontsize=12,
        color=muted,
    )
    timer.set_title("Best checked objective", loc="left", pad=12)
    timer.set_yscale("log")
    timer.step(x / 60, y, where="post", color=orange, lw=2.2)
    timer.set_xlabel("Elapsed time (minutes, including setup)")
    timer.grid(axis="y", color="#e2e9ed")
    timer.set_xlim(0, x[-1] / 60 * 1.045)
    timer.set_ylim(min(score, y[-1]) * 0.65, y[0] * 1.35)
    timer.axvline(seconds / 60, ls=":", lw=1, color=muted)
    for time, value, text, color, offset, align in [
        (x[i], y[i], f"RMC at {seconds:.0f} s  ·  {y[i]:.4f}", orange, (9, 12), "left"),
        (
            x[-1],
            y[-1],
            f"RMC at {len(x):,} moves  ·  {y[-1]:.4f}",
            orange,
            (-6, -18),
            "right",
        ),
        (
            seconds,
            score,
            f"Gradient at {seconds:.0f} s  ·  {score:.4f}",
            blue,
            (9, -4),
            "left",
        ),
    ]:
        timer.scatter(time / 60, value, color=color, s=48, zorder=3)
        timer.annotate(
            text,
            (time / 60, value),
            xytext=offset,
            textcoords="offset points",
            ha=align,
            color=color,
            weight="bold",
            fontsize=10,
        )
    signal.set_title("Fourier magnitude  ·  |FT[k²χ]| (Å⁻³)", loc="left", pad=12)
    error.set_title("Complex residual magnitude (Å⁻³)", loc="left", pad=10)
    for ax in (signal, error):
        ax.axvspan(4, 5, color="#e6f2f1")
        ax.set_xlim(3.55, 5.22)
        ax.set_xticks([3.6, 4, 4.5, 5, 5.2])
        ax.set_ylim(bottom=0)
        ax.grid(axis="y", color="#e2e9ed")
    signal.plot(r, np.linalg.norm(observed, axis=1), c=ink, lw=2.4, label="Measured")
    for record, label, color, style in zip(
        series, ["RMC", "Gradient"], [orange, blue], ["--", "-"]
    ):
        fitted = np.array(record["curve"])
        signal.plot(
            r, np.linalg.norm(fitted, axis=1), c=color, lw=2, ls=style, label=label
        )
        error.plot(
            r, np.linalg.norm(fitted - observed, axis=1), c=color, lw=2, ls=style
        )
    for ax in (signal, error):
        indices = (r >= 3.55) & (r <= 5.22)
        ax.set_ylim(0, max(max(line.get_ydata()[indices]) for line in ax.lines) * 1.32)
    signal.legend(
        loc="upper right", frameon=False, ncol=3, fontsize=9, columnspacing=1.4
    )
    error.set_xlabel("Fourier distance R (Å)")
    fig.text(
        0.045,
        0.071,
        f"4–5 Å residual power    RMC  {float(rmc['outer']):.2%}     "
        f"Gradient  {float(gradient['outer']):.2%}",
        weight="bold",
        fontsize=12,
    )
    fig.text(
        0.045,
        0.03,
        "The regional comparison omits the radial taper. The objective includes it. "
        "A lower objective alone does not establish a unique structure.",
        color=muted,
        fontsize=10,
    )
    with args.figure.open("xb") as f:
        fig.savefig(f, dpi=150, format="png")


if __name__ == "__main__":
    main()
