"""Check the synthetic structure reports against direct Gaussian likelihoods.

The fixed spectra and the held-out observation share a k grid. Each χ value
has a known independent standard error. The two libraries have equal prior
probability. See crates/rexafs/src/xafs/rmc/phase_probability.rs and its
particles and confidence modules for the quantities under test.
"""

from itertools import combinations

import numpy as np
from scipy.stats import chi2


def verify(key, obs, libs, report):
    """Assert agreement and return the largest absolute probability or fraction error."""
    d = obs["denominator"]
    phases = [m["phases"] for m in obs["models"]]
    pairs = [p for p in phases if len(p) == 2]
    spectra = np.array([lib["spectra"] for lib in libs])
    assert len(libs) == 2 and all(1 <= len(p) <= 2 for p in phases), key
    n = len(obs["labels"])
    prior = np.array([m["prior_weight"] for m in obs["models"]], dtype=float)
    prior /= prior.sum()

    # Split d edge units at internal cuts. Pure endpoints belong exclusively
    # to singleton models. Each model distributes its mass uniformly.
    rows, owner = [], []
    for j, indices in enumerate(phases):
        for cuts in combinations(range(1, d), len(indices) - 1):
            row = np.zeros(n, dtype=int)
            row[indices] = np.diff((0, *cuts, d))
            rows.append(row)
            owner.append(j)
    units, owner = np.array(rows), np.array(owner)
    assert len(np.unique(units, axis=0)) == len(rows), key
    edge = units / d
    counts = np.bincount(owner)
    base = (prior / counts)[owner]
    sigma = np.array(obs["noise"]["standard_errors"])
    predictions = edge @ spectra
    scores = np.sum(((predictions - obs["chi"]) / sigma) ** 2, axis=2)
    joint = base * np.exp(-0.5 * (scores - scores.min()))
    joint /= joint.sum()
    mass = joint.sum(axis=0)
    errors = []

    def check(actual, expected, *, rtol=0.0, atol=1e-10):
        assert np.shape(actual) == np.shape(expected), key
        np.testing.assert_allclose(
            actual, expected, rtol=rtol, atol=atol, equal_nan=False, err_msg=key
        )
        if rtol == 0.0:
            errors.append(float(np.max(np.abs(np.asarray(actual) - expected))))

    def marginals(items, fractions):
        # Pool all libraries and include absent structures at zero. Quantiles
        # are the first observed values reaching each cumulative probability.
        for item, x in zip(items, fractions.T, strict=True):
            check(item["prior_present"], base[x > 0].sum())
            check(item["p_present"], mass[x > 0].sum())
            check(item["p_at_least_threshold"], mass[x >= obs["threshold"]].sum())
            check(item["mean"], mass @ x)
            order = np.argsort(x)
            cdf = np.cumsum(mass[order])
            check(
                item["quantiles"],
                x[order[np.searchsorted(cdf, [0.025, 0.5, 0.975])]],
                atol=1e-14,
            )

    post = report["posterior"]
    assert post["grid_count"] == scores.size, key
    check(post["min_chi_square"], scores.min(), rtol=1e-11)
    check(
        post["mean_chi"],
        np.einsum("va,vak->k", joint, predictions),
        rtol=1e-11,
        atol=1e-13,
    )
    marginals(post["components"], edge)
    assert [m["phases"] for m in post["models"]] == phases, key
    for j, model in enumerate(post["models"]):
        assert model["grid_count"] == 2 * counts[j], key
        check(model["prior"], prior[j])
        check(model["posterior"], mass[owner == j].sum())
        check(model["min_chi_square"], scores[:, owner == j].min(), rtol=1e-11)

    steps = []
    for v, (variant, library) in enumerate(
        zip(report["variants"], spectra, strict=True)
    ):
        check(variant["prior"], 0.5)
        check(variant["posterior"], joint[v].sum())
        check(variant["joint_edge_means"], joint[v] @ edge)
        check(variant["min_chi_square"], scores[v].min(), rtol=1e-11)
        steps.append(
            max(
                (
                    np.linalg.norm((library[i] - library[j]) / sigma) / d
                    for i, j in pairs
                ),
                default=0.0,
            )
        )
        check(variant["max_whitened_grid_step"], steps[-1], rtol=1e-11)
        fit = variant["model_fit"]
        assert fit["df"] == len(sigma), key
        # Recompute the conservative test with each allowed model's own
        # rounding bound. This study has only one- and two-phase models.
        test = min(
            max(
                0.0,
                scores[v, owner == j].min() ** 0.5
                - (np.linalg.norm((library[p[0]] - library[p[-1]]) / sigma) / d),
            )
            ** 2
            for j, p in enumerate(phases)
        )
        check(fit["test_chi_square"], test, rtol=1e-11)
        check(fit["best_p_value"], chi2.sf(test, len(sigma)), rtol=1e-9, atol=1e-300)
        if pairs:
            assert not fit["candidates"], key
            continue
        # No parameter is fitted to this scan, so each k point contributes
        # one degree of freedom to the chi-square statistic.
        # https://www.itl.nist.gov/div898/handbook/eda/section3/eda3666.htm
        candidates = fit["candidates"]
        assert [[c["phase"]] for c in candidates] == phases, key
        tails = chi2.sf(scores[v], len(sigma))
        check([c["chi_square"] for c in candidates], scores[v], rtol=1e-11)
        check([c["p_value"] for c in candidates], tails, rtol=1e-9, atol=1e-300)
        check(fit["best_p_value"], tails.max(), rtol=1e-9, atol=1e-300)
    check(post["max_whitened_grid_step"], max(steps), rtol=1e-11)

    if obs["particle_numbers"]:
        particles = report["particles"]
        atoms = np.array(
            [len(s["configuration"]["atoms"]) for s in libs[0]["structures"]]
        )
        assert particles["atoms_per_structure"] == atoms.tolist(), key
        # All atoms contribute equally. Scale units / atoms to exact integers
        # before dividing so a number fraction at the threshold is included.
        amounts = units * (np.lcm.reduce(atoms) // atoms)
        total = amounts.sum(axis=1, keepdims=True)
        numbers = amounts / total
        sizes = np.unique(atoms)
        pooled = (amounts @ (atoms[:, None] == sizes)) / total
        assert [s["atoms"] for s in particles["sizes"]] == sizes.tolist(), key
        marginals(particles["structures"], numbers)
        marginals(particles["sizes"], pooled)
        check(particles["prior_structure_means"], base @ numbers)
        check(particles["prior_size_means"], base @ pooled)
        check(particles["variant_structure_means"], joint @ numbers)
        # For a pair, scan every adjacent edge transfer including endpoints.
        steps = [0.0]
        x = np.arange(d + 1)
        for i, j in pairs:
            fraction = (x * atoms[j]) / (x * atoms[j] + (d - x) * atoms[i])
            steps.append(np.diff(fraction).max())
        check(particles["max_number_grid_step"], max(steps), rtol=1e-12, atol=1e-15)
    else:
        assert "particles" not in report, key
    return max(errors)
