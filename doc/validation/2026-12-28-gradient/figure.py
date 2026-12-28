"""Write a comparison of checked copper fits to a new PNG with CairoSVG.

Run beside the published CSV files after validating them with summary.py.
The two plots use separate logarithmic axes. Only the first measures time.
"""
import math
from pathlib import Path
from statistics import median
import sys

import cairosvg

from summary import read

ink, grey, line = "#162c3f", "#435b6e", "#d6dfe6"
blue, green = "#2266ae", "#007764"
svg = ['<svg xmlns="http://www.w3.org/2000/svg" width="920" height="855">',
       '<rect width="920" height="855" fill="#fff"/>']


def text(x, y, s, size=15, color=ink, bold=False, anchor="start"):
    weight = "bold" if bold else "normal"
    svg.append(f'<text x="{x}" y="{y}" text-anchor="{anchor}" font-family="Arial" '
               f'font-size="{size}" font-weight="{weight}" fill="{color}">{s}</text>')


def rule(x1, y1, x2, y2, color=line, width=1):
    svg.append(f'<path d="M{x1} {y1} L{x2} {y2}" stroke="{color}" stroke-width="{width}"/>')


def dot(x, y, radius, color, opacity=1):
    svg.append(f'<circle cx="{x}" cy="{y}" r="{radius}" fill="{color}" opacity="{opacity}"/>')


def axis(left, right, top, bottom, bounds, ticks):
    low, high = map(math.log, bounds)

    def place(value):
        assert bounds[0] <= value <= bounds[1]
        return left + (math.log(value) - low) * (right - left) / (high - low)

    for t in ticks:
        rule(place(t), top, place(t), bottom)
        text(place(t), bottom + 17, str(t), 13, grey, anchor="middle")
    return place


text(32, 37, "Copper foil  ·  Time to a checked fit", 24, bold=True)
text(32, 64, "Median desktop worker time in seconds, including preparation and the checkpoint write.", 16, grey)
text(32, 99, "Score target", 14, grey, True)
dot(234, 94, 5, green)
text(247, 99, "Gradient", 14, green, True)
dot(451, 94, 5, blue)
text(464, 99, "RMC", 14, blue, True)
text(888, 99, "Paired speedup", 14, grey, True, "end")
position = axis(175, 731, 112, 228, (0.35, 150), (0.5, 1, 2, 5, 10, 20, 50, 100))
worker = read("release-target", 8) + read("release-transfer", 16)
for i, target in enumerate(sorted({r["target"] for r in worker}, key=float, reverse=True)):
    y = 132 + 39 * i
    pairs = {}
    for row in worker:
        if row["target"] == target:
            assert row["hit"] == "True"
            pairs.setdefault(row["label"].rsplit("-", 1)[0], {})[row["starts"]] = float(row["worker_s"])
    assert len(pairs) == 4
    a, b = [median(p[key] for p in pairs.values()) for key in ("1", "0")]
    ratio = median(p["0"] / p["1"] for p in pairs.values())
    text(32, y + 5, target if i < 2 else "0.076565*", 16)
    rule(position(a), y, position(b), y, "#adc2cc", 2)
    for v, sign, color in ((a, -1, green), (b, 1, blue)):
        dot(position(v), y, 6, color)
        text(position(v) + 11 * sign, y + 5, f"{v:.2f}", 15, color, True, "end" if sign < 0 else "start")
    text(888, y + 5, f"{ratio:.1f}×", 17, ink, True, "end")
text(32, 269, "Four pairs per target. The first two use four seeds. *The final target replays one known trajectory.", 15, grey)
rule(32, 293, 888, 293)
text(32, 330, "Best checked score at 20 seconds", 24, bold=True)
text(32, 357, "Core search with preparation included. Lower scores fit this spectrum better.", 16, grey)
text(32, 387, "Method", 14, grey, True)
text(264, 387, "Range over 11 seeds", 14, grey, True)
text(888, 387, "Median", 14, grey, True, "end")
names = {
    "corrected": "Repeated gradient", "guided": "Guided genetic", "guided-hybrid": "Guided hybrid",
    "gradient": "Independent starts", "local": "Local genetic", "local-hybrid": "Local hybrid",
    "seeded": "Seeded genetic", "seeded-hybrid": "Seeded hybrid", "rmc": "RMC",
    "genetic": "Genetic", "hybrid": "Hybrid",
}
position = axis(248, 759, 400, 746, (0.02, 1.0), (0.02, 0.05, 0.1, 0.2, 0.5, 1))
groups = {}
for run in read("search", 121):
    groups.setdefault(run["method"], []).append(float(run["best_20s"]))
for i, (key, data) in enumerate(sorted(groups.items(), key=lambda kv: median(kv[1]))):
    assert len(data) == 11
    y = 415 + 31.5 * i
    strong = key in ("corrected", "guided", "guided-hybrid")
    color = green if strong else blue
    text(32, y + 5, names[key], 16, color if strong else ink, strong)
    rule(position(min(data)), y, position(max(data)), y, color, 2)
    for j, value in enumerate(data):
        dot(position(value), y + (4 if j % 2 else -4), 2.3, color, 0.5)
    dot(position(median(data)), y, 5.7, color)
    text(888, y + 5, f"{median(data):.5f}", 16, color, True, "end")
text(32, 795, "Green methods update the scattering estimate as the structure improves. Both axes use log scales.", 15, grey)
text(32, 821, "rexafs 0.2.18  /  ReFEFF 0.6.0  /  150 K copper foil  /  Apple M4  /  10 workers", 14, grey)
svg.append("</svg>")
with Path(sys.argv[1]).open("xb") as out:
    cairosvg.svg2png(bytestring="\n".join(svg).encode(), write_to=out, scale=2)
