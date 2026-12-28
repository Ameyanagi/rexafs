#!/usr/bin/env python3
"""Write paired spectra for the optional data-sensitivity mode of rmc_ensemble.

Resample *whole* scans within separate training and validation groups, or
simulate independent Gaussian noise on an illustrative spectrum. The arrays
contain unweighted, dimensionless chi on a common k grid in inverse angstroms.
See doc/rmc-gradient.md for the required inputs and interpretation.
"""
import argparse
import json
import math
import random
import statistics
import sys
from pathlib import Path


def resample(scans, rng):
    """Draw the original number of scans with replacement and average them."""
    selected = rng.choices(scans, k=len(scans))
    return [statistics.fmean(column) for column in zip(*selected)]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input", type=Path, help="RMC input or hypothesis manifest")
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--scans", type=Path, help="JSON with k, train and validation arrays")
    source.add_argument("--sigma", type=float, help="toy Gaussian noise SD in unweighted chi")
    parser.add_argument("--pairs", type=int, default=200)
    parser.add_argument("--seed", type=int, default=20261228)
    args = parser.parse_args()
    if args.pairs < 2:
        parser.error("choose at least two pairs")
    data = json.loads(args.input.read_bytes())
    request = data["request"] if "request" in data else data["hypotheses"][0]["request"]
    spectrum = request["problem"]["datasets"][0]["exafs"]
    k = spectrum["k"]
    rng = random.Random(args.seed)
    groups = ("train", "validation")
    if args.scans is not None:
        scans = json.loads(args.scans.read_bytes())
        if scans["k"] != k:
            parser.error("use the same k grid for the scans and model")
        for group in groups:
            if len(scans[group]) < 2 or any(
                len(row) != len(k) or not all(map(math.isfinite, row)) for row in scans[group]
            ):
                parser.error(f"{group} needs at least two complete finite spectra")
        training = set(map(tuple, scans["train"]))
        if not training.isdisjoint(map(tuple, scans["validation"])):
            parser.error("training and validation groups share an identical source scan")
        pairs = [
            {group: resample(scans[group], rng) for group in groups}
            for _ in range(args.pairs)
        ]
    else:
        if not (math.isfinite(args.sigma) and args.sigma > 0):
            parser.error("sigma must be finite and positive")
        pairs = [
            {group: [rng.gauss(y, args.sigma) for y in spectrum["chi"]] for group in groups}
            for _ in range(args.pairs)
        ]
    json.dump({"k": k, "pairs": pairs}, sys.stdout, allow_nan=False, separators=(",", ":"))


if __name__ == "__main__":
    main()
