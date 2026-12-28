"""Fit Cu particles and Cu/Pd order, then predict an independent observation.

Use Python 3.11+, NumPy, SciPy, ASE and the release examples with --bin. Omit --bin to verify saved
fits and predictions offline. The synthetic draws do not describe a sample.
"""

import argparse
import copy
import csv
import itertools
import json
import os
import subprocess
from pathlib import Path

import numpy as np
from ase.io import read
from verify_models import verify

particles = [
    "Cu13-cuboctahedron",
    "Cu13-icosahedron",
    "Cu19-octahedron",
    "Cu19-double-icosahedron",
]
alloys = ["Cu8Pd24-ordered", "Cu8Pd24-swapped", "Cu8Pd24-random"]
env = dict(os.environ, RAYON_NUM_THREADS="10", REFEFF_CACHE="audit")
if not __debug__:
    raise SystemExit("Keep assertions enabled.")


def generate(folder, binaries, fit_legs):
    """Train two libraries at each synthetic truth, with disjoint seeds."""

    def run(path, program, *args):
        if binaries:
            with path.open("xb") as out, path.with_suffix(".log").open("xb") as err:
                subprocess.run(
                    [binaries.resolve() / program, *map(str, args)],
                    env=env,
                    check=True,
                    timeout=900,
                    stdout=out,
                    stderr=err,
                )
        return json.loads(path.read_bytes())

    def save(path, data):
        if binaries:
            with path.open("x") as out:
                json.dump(data, out, allow_nan=False)
        assert json.loads(path.read_bytes()) == data

    if binaries:
        folder.mkdir()
    clean = {}
    for mode, labels in [("sizes", particles), ("swaps", alloys)]:
        for i, label in enumerate(labels):
            source = run(
                folder / f"{label}.json", "rmc_hypotheses", "--four-legs", mode, label
            )
            assert source["truth"]["label"] == label
            assert (
                source["truth"]["max_legs"] == 4
                and source["truth"]["path_radius"] == 5.6
            )
            jobs = source["hypotheses"]
            assert [h["label"] for h in jobs] == labels
            data = jobs[0]["request"]["problem"]["datasets"][0]["exafs"]
            k2 = np.square(data["k"])
            assert data["kweight"] == 2 and len(k2) == 71
            clean[label] = np.array(data["chi"])
            # The training and test scans have new errors at fixed coordinates.
            rng = np.random.Generator(np.random.PCG64([20261229, len(labels), i]))
            train_a, train_b, test = rng.standard_normal((3, len(k2)))
            for h in jobs:
                req = h["request"]
                prob = req["problem"]
                cfg = prob["structures"][0]["configuration"]
                d = prob["datasets"][0]["exafs"]
                assert d["absorbers"] == [
                    j for j, a in enumerate(cfg["atoms"]) if a["atomic_number"] == 29
                ]
                assert np.array_equal(d["chi"], clean[label])
                assert (
                    req["calculator"]["max_legs"] == req["catalogue"]["max_legs"] == 4
                )
                assert (
                    req["calculator"]["path_radius"]
                    == req["catalogue"]["radius"]
                    == 5.6
                )
                req["calculator"]["max_legs"] = req["catalogue"]["max_legs"] = fit_legs
            if mode == "swaps":
                initial, swapped, random = [
                    h["request"]["problem"]["structures"][0]["configuration"]
                    for h in jobs
                ]
                trial = copy.deepcopy(initial)
                a, b = trial["atoms"][0], trial["atoms"][2]
                a["atomic_number"], b["atomic_number"] = (
                    b["atomic_number"],
                    a["atomic_number"],
                )
                assert swapped == trial
                assert random["cell"] == trial["cell"]
            libraries = []
            for v, seed in enumerate((20260918, 20261918)):
                fit = clean[label] + 0.005 * (train_a, train_b)[v] / k2
                for h in jobs:
                    h["request"]["problem"]["datasets"][0]["exafs"]["chi"] = (
                        fit.tolist()
                    )
                src = folder / f"{label}-train-{v}.json"
                save(src, source)
                result = run(
                    folder / f"{label}-fit-{v}.json",
                    "rmc_ensemble",
                    src,
                    3,
                    seed,
                    0.015,
                    2.1,
                    3.1,
                )
                (lib,) = result["phase_library"]
                assert (
                    result["gradient_paths"] == "SingleAndDouble"
                    and lib["labels"] == labels
                )
                for j, (h, model) in enumerate(
                    zip(result["hypotheses"], lib["structures"])
                ):
                    assert labels[j] == model["label"] == h["label"]
                    state = jobs[j]["request"]["problem"]
                    assert (
                        state["datasets"][0]["exafs"]["absorbers"] == model["absorbers"]
                    )
                    fitted = [s for s in h["starts"] if s.get("state")]
                    if fitted:
                        best = min(
                            fitted, key=lambda s: s["state"]["evaluation"]["score"]
                        )
                        assert best["seed"] == model["seed"] == lib["seeds"][j]
                        state = best["state"]
                        assert (
                            lib["spectra"][j]
                            == state["evaluation"]["datasets"][0]["chi"]
                        )
                    else:
                        assert model["seed"] is None
                    assert (
                        model["configuration"]
                        == state["structures"][0]["configuration"]
                    )
                libraries.append(lib)
            library = folder / f"{label}-frozen.json"
            save(
                library,
                {
                    "phase_library": [libraries[0]],
                    "phase_variants": [
                        {"prior_weight": 1, "phase_library": [libraries[1]]}
                    ],
                },
            )
            # Equal prior mass per size and equal mass per shape within size.
            # In the alloy trial these are three named decorations only.
            obs = {
                key: libraries[0][key] for key in ("absorber_z", "edge", "k", "labels")
            }
            obs.update(
                particle_numbers=mode == "sizes",
                threshold=0.05,
                denominator=1,
                models=[{"phases": [j], "prior_weight": 1} for j in range(len(labels))],
            )
            for scale in (0.005, 0.05):
                obs["noise"] = {"standard_errors": (scale / k2).tolist()}
                obs["chi"] = (clean[label] + scale * test / k2).tolist()
                key = f"{label}-test-{scale}"
                measurement = folder / f"{key}.json"
                save(measurement, obs)
                saved = run(
                    folder / f"{key}-result.json",
                    "rmc_posterior",
                    "--structures",
                    folder / key,
                    library,
                    measurement,
                )
                yield key, obs, libraries, saved, clean[label]
            print(label, "checked", flush=True)

    # Independent check of conversion for a coexisting mixture. Use a frozen
    # library as truth to isolate the conversion from errors in fitted geometry.
    label = particles[0]
    lib_path = folder / f"{label}-frozen.json"
    source = json.loads(lib_path.read_bytes())
    libs = [source["phase_library"][0], source["phase_variants"][0]["phase_library"][0]]
    spectra = np.array(libs[0]["spectra"])
    k2 = np.square(libs[0]["k"])
    noise = 0.05 / k2
    obs = {key: libs[0][key] for key in ("absorber_z", "edge", "k", "labels")}
    both = list(itertools.combinations(range(4), 2))
    obs.update(
        particle_numbers=True,
        threshold=0.05,
        noise={"standard_errors": noise.tolist()},
        models=[{"phases": [i], "prior_weight": 1 / 8} for i in range(4)]
        + [{"phases": list(pair), "prior_weight": 1 / 12} for pair in both],
    )
    z = np.random.Generator(np.random.PCG64(20261229)).standard_normal(len(k2))
    obs["chi"] = ((spectra[0] + spectra[2]) / 2 + noise * z).tolist()
    for denominator in (100, 200, 400):
        obs["denominator"] = denominator
        key = f"mixture-{denominator}"
        measurement = folder / f"{key}.json"
        save(measurement, obs)
        saved = run(
            folder / f"{key}-result.json",
            "rmc_posterior",
            "--structures",
            folder / key,
            lib_path,
            measurement,
        )
        yield key, obs, libs, saved, None


def check_files(directory, report, libs, exclusive):
    files = report["structure_files"]
    assert len(files) == sum(len(lib["structures"]) for lib in libs)
    assert len({record["extxyz"] for record in files}) == len(files)
    text = (directory / "REPORT.md").read_text()
    log = (directory.parent / (directory.name + "-result.log")).read_text()
    assert all(s in text and s in log for s in report["warnings"])
    for f in files:
        v, i = f["library"], f["structure"]
        model = libs[v]["structures"][i]
        assert all(f[k] == model[k] for k in ("seed", "label", "absorbers"))
        assert f["extxyz"] in text and f["xyz"] in text
        config = model["configuration"]
        atoms = config["atoms"]
        for fmt in ("extxyz", "xyz"):
            obj = read(directory / f[fmt], format=fmt)
            assert obj.numbers.tolist() == [a["atomic_number"] for a in atoms]
            np.testing.assert_allclose(
                obj.positions,
                [a["position"] for a in atoms],
                rtol=0,
                atol=5.1e-13 if fmt == "xyz" else 0,
            )
            periodic = fmt == "extxyz" and config["cell"] is not None
            assert np.all(obj.pbc == periodic)
            if periodic:
                np.testing.assert_array_equal(obj.cell.array, config["cell"])
        variant = report["variants"][v]
        assert f["library_posterior"] == variant["posterior"]
        assert f["joint_edge_mean"] == variant["joint_edge_means"][i]
        if "particles" in report:
            assert (
                f["joint_particle_mean"]
                == report["particles"]["variant_structure_means"][v][i]
            )
        if exclusive:
            assert f["joint_probability"] == f["joint_edge_mean"]
        else:
            assert "joint_probability" not in f
    return len(files)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--bin", type=Path)
    parser.add_argument(
        "--fit-three",
        action="store_true",
        help="keep four-leg truth but truncate all fitted models to three legs",
    )
    args = parser.parse_args()
    legs = 3 if args.fit_three else 4
    summary, mixture, checked = [], [], 0
    for key, obs, libs, report, clean in generate(args.out, args.bin, legs):
        assert json.loads((args.out / key / "report.json").read_bytes()) == report
        error = verify(key, obs, libs, report)
        checked += check_files(args.out / key, report, libs, clean is not None)
        if clean is None:
            group = report["particles"]["sizes"][0]
            assert group["atoms"] == 13
            truth = (0.5 / 13) / (0.5 / 13 + 0.5 / 19)
            assert abs(truth - 19 / 32) < 1e-14
            mixture.append(
                {
                    "legs": legs,
                    "control": "fixed library conversion",
                    "denominator": obs["denominator"],
                    "truth": truth,
                    "mean": group["mean"],
                    "low": group["quantiles"][0],
                    "high": group["quantiles"][2],
                    "prior": report["particles"]["prior_size_means"][0],
                    "width": group["quantiles"][2] - group["quantiles"][0],
                    "step": report["particles"]["max_number_grid_step"],
                    "error": error,
                }
            )
            print(key, mixture[-1], flush=True)
            continue
        label, scale = key.split("-test-")
        labels = report["labels"]
        means = [c["mean"] for c in report["posterior"]["components"]]
        assert all(0 <= p <= 1 for p in means)
        best = int(np.argmax(means))
        # For the pooled winning label use its most probable geometry.
        # Check that particular prediction, even if another fits better.
        v = int(np.argmax([x["joint_edge_means"][best] for x in report["variants"]]))
        winning = report["variants"][v]["model_fit"]
        (candidate,) = [c for c in winning["candidates"] if c["phase"] == best]
        bad = candidate["p_value"] < 0.001
        assert (winning["best_p_value"] < 0.001) == any(
            s.startswith(f"Library {v} (") and "no adequate exclusive" in s
            for s in report["warnings"]
        )
        j = labels.index(label)
        truth_error = (np.array(libs[v]["spectra"][j]) - clean) / obs["noise"][
            "standard_errors"
        ]
        summary.append(
            {
                "legs": legs,
                "truth": label,
                "noise": float(scale),
                "winner": labels[best],
                "correct": best == j,
                "p_true": means[j],
                "library": v,
                "library_probability": report["variants"][v]["posterior"],
                "joint_probability": report["variants"][v]["joint_edge_means"][best],
                "winner_fit_p": candidate["p_value"],
                "poor_fit": bad,
                "truth_rms_sigma": float(np.mean(truth_error**2) ** 0.5),
                "error": error,
            }
        )
        print(key, labels[best], "poor fit" if bad else "checked", flush=True)
    assert len(summary) == 14 and len(mixture) == 3
    for name, rows in (("models", summary), ("mixture", mixture)):
        path = args.out / (name + ".csv")
        if args.bin:
            with path.open("x", newline="") as f:
                w = csv.DictWriter(f, rows[0], lineterminator="\n")
                w.writeheader()
                w.writerows(rows)
        with path.open(newline="") as f:
            assert list(csv.DictReader(f)) == [
                {k: str(v) for k, v in row.items()} for row in rows
            ]
    print(
        "Seven generated structures, one held-out noise draw per structure,",
        "rescaled at both noise levels. Checked",
        checked,
        "pairs of structure files.",
    )
    for noise in sorted({r["noise"] for r in summary}):
        rows = [r for r in summary if r["noise"] == noise]
        print(
            noise,
            "correct and passes fit check",
            sum(r["correct"] and not r["poor_fit"] for r in rows),
            "correct but poor fit",
            sum(r["correct"] and r["poor_fit"] for r in rows),
            "wrong label",
            sum(not r["correct"] for r in rows),
        )


if __name__ == "__main__":
    main()
