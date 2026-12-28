"""Check the release phase comparator against repeated synthetic Cu measurements.

Pass paths to the release rmc_posterior binary, rmc_mixture --demo 0 output
and an unused output directory. Requires NumPy. The two libraries and all
hypotheses are chosen before generating data. Each draw is reused across
conditions so differences in coverage are paired.
"""
import argparse
import csv
from hashlib import sha256
import itertools
import json
import math
from pathlib import Path
from statistics import NormalDist
import subprocess
import tempfile

import numpy as np


def wilson(count, n):
    """95% interval for one simulated coverage rate, independent draws per row.

    See https://www.itl.nist.gov/div898/handbook/prc/section2/prc241.htm.
    """
    z = NormalDist().inv_cdf(0.975)
    center = count + z**2 / 2
    radius = z * math.sqrt(count * (1 - count/n) + z**2 / 4)
    return (center - radius) / (n + z**2), (center + radius) / (n + z**2)


def write_json(path, data):
    encoded = json.dumps(data, allow_nan=False, separators=(",", ":")).encode()
    path.write_bytes(encoded)
    return sha256(encoded).hexdigest()


def check_evidence(report, libraries, observation):
    """Direct AR(1) likelihood with positive supports counted on a triangular lattice."""
    d = observation["denominator"]
    a, b = np.tril_indices(d + 1)
    units = np.array([b, a - b, d - a]).T
    size = np.count_nonzero(units, axis=1)
    count = np.choose(size - 1, [1., d - 1., (d - 1.) * (d - 2.) / 2])
    # Equal mass for each of seven supports and both libraries. Directly
    # whiten each full residual using conditional Gaussian innovations.
    logs = []
    for library in libraries:
        spectrum = np.array(library["spectra"])
        logp = []
        for i in range(0, len(units), 4096):
            w = units[i:i + 4096] / d
            delta = (np.einsum("ij,jk->ik", w, spectrum) - observation["chi"]) / 0.0015
            delta[:, 1:] = (delta[:, 1:] - 0.5 * delta[:, :-1]) / math.sqrt(0.75)
            logp.append(-0.5 * np.sum(delta**2, axis=1))
        logs.append(np.concatenate(logp) - np.log(count))
    mass = np.exp(logs - np.max(logs))
    mass /= mass.sum()
    errors = []
    for weight, variant in zip(mass.sum(axis=1), report["variants"]):
        errors.append(abs(weight - variant["posterior"]))
    for j, component in enumerate(report["posterior"]["components"]):
        histogram = np.bincount(units[:, j], weights=mass.sum(axis=0))
        p = np.arange(d + 1) / d
        quantiles = np.searchsorted(np.cumsum(histogram), [0.025, 0.5, 0.975]) / d
        np.testing.assert_allclose(quantiles, component["quantiles"], rtol=0., atol=1e-14)
        errors.extend([abs(histogram[1:].sum() - component["p_present"]),
                       abs(histogram[p >= 0.05].sum() - component["p_at_least_threshold"]),
                       abs(np.sum(histogram * p) - component["mean"])])
    assert max(errors) < 1e-10, max(errors)
    return max(errors)


def summarize(row, report, actual, diagnostics):
    posterior = report["posterior"]
    c = posterior["components"][2]
    lo, _, hi = c["quantiles"]
    intervals = (report["confidence_union"] if "variants" in report else
                 [[] if bounds is None else [bounds] for bounds in report["confidence"]["intervals"]])
    assert abs(sum(item["mean"] for item in posterior["components"]) - 1.) < 1e-10
    assert abs(sum(model["posterior"] for model in posterior["models"]) - 1.) < 1e-10
    assert 0. <= c["p_at_least_threshold"] <= c["p_present"] <= 1.
    assert all(x["rank"] == 2 and x["residual_df"] == 89 for x in diagnostics)
    assert len(intervals) == len(actual) == 3
    covers = [
        any(a <= f <= b for a, b in ranges)
        for f, ranges in zip(actual, intervals)
    ]
    return dict(
        **row,
        truth=actual[2],
        mean=c["mean"],
        lo=lo, hi=hi, credible=int(lo <= actual[2] <= hi),
        p_present=c["p_present"],
        p_ge_05=c["p_at_least_threshold"],
        reported=int(c["p_present"] >= 0.95),
        reported_ge_05=int(c["p_at_least_threshold"] >= 0.95),
        ranges=json.dumps(intervals[2]),
        span=sum(b - a for a, b in intervals[2]) if intervals[2] else None,
        confidence=int(covers[2]),
        joint=int(all(covers)),
        admits_unit_sum=int(any(x["admits_unit_sum"] for x in diagnostics)),
        empty=int(not intervals[2]),
        coarse=int(posterior["max_whitened_grid_step"] > 1.),
        grid_step=posterior["max_whitened_grid_step"],
        flagged=int(all(x["residual_p_value"] < 0.001 for x in diagnostics)),
        lack_of_fit=min(x["residual_chi_square"] for x in diagnostics),
        min_chi_square=posterior["min_chi_square"],
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("demo", type=Path)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--draws", type=int, default=500)
    parser.add_argument("--denominator", type=int, default=400)
    args = parser.parse_args()
    if not __debug__ or args.draws < 1 or args.denominator < 3:
        parser.error("enable assertions, use at least one draw and a denominator of at least three")
    demo = json.loads(args.demo.read_bytes())
    assert demo["truth"]["synthetic"] and not demo["starts"]
    truth, = demo["truth"]["phase_library"]
    fixed, = demo["phase_library"]
    assert truth["labels"] == ["cu", "cu2o_cuprite", "cuo_tenorite"]
    template = {key: truth[key] for key in ("k", "labels", "edge", "absorber_z")}
    assert all(fixed[key] == value for key, value in template.items())
    spectra = np.array(truth["spectra"])
    assert spectra.shape == (3, 91)
    np.testing.assert_allclose(
        demo["truth"]["fractions"] @ spectra,
        demo["truth"]["generated_chi"], rtol=0., atol=1e-13,
    )
    models = [
        {"phases": subset, "prior_weight": 1.}
        for size in (1, 2, 3)
        for subset in itertools.combinations(range(3), size)
    ]
    args.directory.mkdir()
    libraries = {}
    for name, data in [("generating", truth), ("ideal", fixed)]:
        path = args.directory / (name + ".json")
        libraries[name] = path, write_json(path, {"phase_library": [data]})
    path = args.directory / "combined.json"
    libraries["combined"] = path, write_json(path, {
        "phase_library": [truth], "phase_variants": [{"prior_weight": 1., "phase_library": [fixed]}],
    })
    rng = np.random.default_rng(20261228)
    grid = np.arange(spectra.shape[1])
    covariance = 0.0015**2 * 0.5 ** np.abs(grid[:, None] - grid[None, :])
    # Construct the stationary Gaussian series directly, then check it
    # against Cholesky whitening using the same independent normal draws.
    normals = rng.standard_normal((args.draws, len(grid)))
    errors = 0.0015 * normals
    for k in range(1, len(grid)):
        errors[:, k] = 0.5 * errors[:, k - 1] + math.sqrt(0.75) * errors[:, k]
    cholesky_errors = np.einsum("ij,kj->ik", normals, np.linalg.cholesky(covariance))
    np.testing.assert_allclose(errors, cholesky_errors, rtol=1e-12, atol=1e-16)
    assert np.isfinite(errors).all()
    noise = {scale: {"covariance": (covariance * scale**2).tolist()} for scale in (1., 0.5)}
    rows, checks = [], []
    # Use integer ratios for the true fractions. Include an off-grid
    # value just below 5% for the default denominator of 400.
    with tempfile.TemporaryDirectory() as folder:
        measurement = Path(folder) / "observation.json"
        for permille in (0, 10, 25, 49, 50, 200):
            actual = np.array([700 - permille, 300, permille]) / 1000
            conditions = [("generating", 1.), ("ideal", 1.), ("combined", 1.)]
            if permille in (0, 200):
                conditions.append(("generating", 0.5))
            for draw, chi in enumerate(actual @ spectra + errors):
                for name, scale in conditions:
                    library, digest = libraries[name]
                    obs = dict(**template, chi=chi.tolist(), noise=noise[scale],
                               denominator=args.denominator, threshold=0.05, models=models)
                    observation_hash = write_json(measurement, obs)
                    run = subprocess.run([args.binary, library, measurement], capture_output=True)
                    if run.returncode:
                        raise RuntimeError(run.stderr.decode())
                    report = json.loads(run.stdout)
                    assert (b"One grid step" in run.stderr) == (report["posterior"]["max_whitened_grid_step"] > 1.)
                    if name == "combined":
                        diagnostics = [v["confidence"] for v in report["variants"]]
                        assert len(diagnostics) == 2
                        assert all(all(a <= b for a, b in ranges) for ranges in report["confidence_union"])
                        if draw in (0, args.draws // 2, args.draws - 1):
                            error = check_evidence(report, (truth, fixed), obs)
                            checks.append([permille, draw, error])
                    else:
                        diagnostics = [report["confidence"]]
                    assert run.stderr.count(b"no physical mixture") == sum(not x["admits_unit_sum"] for x in diagnostics)
                    assert run.stderr.count(b"residual outside") == sum(x["residual_p_value"] < 0.001 for x in diagnostics)
                    assert report["library_sha256"] == digest
                    assert report["observation_sha256"] == observation_hash
                    assert report["posterior"]["grid_count"] == len(diagnostics) * (args.denominator + 1) * (args.denominator + 2) // 2
                    row = dict(draw=draw, library=name, sigma_factor=scale)
                    rows.append(summarize(row, report, actual, diagnostics))
            print(f"Completed {args.draws} draws with {permille / 10:g}% CuO", flush=True)
    with (args.directory / "direct.csv").open("x") as out:
        writer = csv.writer(out, lineterminator="\n")
        writer.writerow(["CuO_permille", "draw", "maximum_absolute_difference"])
        writer.writerows(checks)
    with (args.directory / "draws.csv").open("x") as out:
        writer = csv.DictWriter(out, fieldnames=list(rows[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)
    grouped = {}
    for row in rows:
        key = row["truth"], row["library"], row["sigma_factor"]
        grouped.setdefault(key, []).append(row)
    with (args.directory / "summary.csv").open("x") as out:
        counts = ("credible", "confidence", "joint", "admits_unit_sum", "empty", "reported",
                  "reported_ge_05", "flagged", "coarse")
        averages = ("mean", "p_present", "p_ge_05", "lack_of_fit", "grid_step")
        result = csv.writer(out, lineterminator="\n")
        result.writerow(["truth", "library", "sigma_factor", "draws", *counts,
                         "joint_lower", "joint_upper", "bias", "credible_width",
                         "confidence_width_nonempty", *averages])
        for key, group in grouped.items():
            sums = [sum(r[k] for r in group) for k in counts]
            values = [np.mean([r[k] for r in group]) for k in averages]
            width = np.mean([r["hi"] - r["lo"] for r in group])
            spans = [r["span"] for r in group if r["span"] is not None]
            joint = sum(r["joint"] for r in group)
            n = len(group)
            numbers = [*wilson(joint, n), values[0] - key[0], width,
                       np.mean(spans) if spans else None, *values]
            result.writerow([*key, n, *sums, *("" if v is None else f"{v:.8g}" for v in numbers)])
            if key[1] in ("generating", "combined") and key[2] == 1.:
                # Predefined regression guard, four binomial standard deviations
                # below 95%. Deliberate model misspecifications are stress tests.
                assert joint >= 0.95 * n - 4 * math.sqrt(n * 0.95 * 0.05), key


if __name__ == "__main__":
    main()
