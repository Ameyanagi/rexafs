"""Compare two compiled release_fit probes from the repository root."""

import argparse
import json
import math
from pathlib import Path
from statistics import median, quantiles
import subprocess


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("candidate", type=Path)
    args = parser.parse_args()
    builds = [args.baseline.resolve(), args.candidate.resolve()]
    samples = [{space: [] for space in "KRQ"} for _ in builds]
    results = [{}, {}]
    for round_index in range(12):
        for index in (0, 1) if round_index % 2 == 0 else (1, 0):
            lines = subprocess.check_output([builds[index]], text=True)
            for line in lines.splitlines():
                space, ns, amplitude, shift, chi_square, covariance = line.split(" ", 5)
                samples[index][space].append(int(ns) / 1e6)
                values = [float(amplitude), float(shift), float(chi_square)]
                values.extend(value for row in json.loads(covariance) for value in row)
                if len(values) != 7 or not all(map(math.isfinite, values)):
                    raise ValueError(f"Invalid {space} result from {builds[index]}")
                if results[index].setdefault(space, values) != values:
                    raise ValueError(f"Inconsistent {space} result from {builds[index]}")

    for space in "KRQ":
        for name, sample in zip(("baseline", "candidate"), samples):
            times = sample[space]
            if len(times) != 60:
                raise ValueError(f"Expected 60 {space} fits from {name}")
            low, _, high = quantiles(times, n=4, method="inclusive")
            print(f"{space} {name} median {median(times):.4f} ms, IQR {low:.4f}–{high:.4f} ms")
        print(f"Speedup {median(samples[0][space]) / median(samples[1][space]):.3f}×")
        print("Changes in amplitude, shift, chi-square and covariance (row order)")
        print([b - a for a, b in zip(results[0][space], results[1][space])])


if __name__ == "__main__":
    main()
