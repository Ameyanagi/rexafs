# Fit atomic coordinates with a gradient

This guide covers version 0.2.18. **Gradient fit** runs one or several
starts on the desktop. The native Rust examples also compare competing
structures, resample data and estimate mixture fractions.

Use **Gradient fit** to find a starting structure quickly. It can also give
you a checked fit by itself. Use [reverse Monte Carlo (RMC)](rmc.md) when
you want to explore other structures. A small spectral error alone cannot
identify the atomic coordinates uniquely.

## Run a fit

In the [desktop workflow](rmc-desktop-workflow.md), choose **RMC** with
unpolarized scattering and fixed ΔE₀, the theoretical energy shift in eV.
Set physically reasonable displacement limits and pair distances. In
**3 · Fit settings**, choose **Gradient starts** and select **Gradient fit**.
Use one start for the quickest result. With 8 or 32, the desktop perturbs
the same input independently for each seed. The per-axis standard deviation
is 0.003 Å for one start and 0.015 Å for several, subject to the displacement
cap below. The first start uses the RMC seed and each subsequent seed adds
one. The calculator reuses its fixed electronic inputs and radial tables.
Inspect the scores and structure in **Results**. Choose **Start RMC** to
continue if desired.
Saving the project preserves the outcome. Exporting the result includes
`gradient-fit.json`. When several starts ran, the file contains their
scores and structural measurements for all improved fits, the selected
seed, and pointwise mean and standard deviation of χ. Only the best
improved coordinates are kept. If every start fails to improve the full
score, the reference is kept. Choose the structural tracking interval
to cover the shell of interest before starting. A wide interval combines
several shells. The standard deviation across starts measures sensitivity
to initialization. Use [paired spectra](#estimate-variability-from-repeated-data)
to investigate sensitivity to noise.

In Rust, enable `refeff-runner` and use the exact
[prepared calculator](rmc-acceleration.md) without a basis approximation,
moment expansion or adaptive search. Call the
[initializer](../crates/rexafs/src/xafs/rmc/session/gradient.rs) once on a
fresh session, before any move or change of settings.

```rust
use rexafs::rmc::{GradientSettings, RmcSession};

let mut session = RmcSession::new(&problem, &settings, &mut calculator)?;
let report = session.initialize_gradient(&GradientSettings::default(), &mut calculator)?;
let checked = session.best().evaluation.score;
println!("{:?}  {} → {checked}", report.outcome, report.score_before);
// Optional continuation with the same calculator and the original RMC seed.
session.run(&mut calculator)?;
```

For a single structure and spectrum, replace `initialize_gradient` above
with `session.initialize_gradient_ensemble(&settings, &mut calculator, 32,
Some([2.1, 3.1]))?`, where `settings` is a `GradientSettings` with positive
`jitter`. The shell endpoints are in Å. Each seed receives its own timeout.
The session commits the winning structure only after the last start finishes.
Cancellation leaves the original session unchanged.

The result starts at **zero Monte Carlo attempts**. The original geometry
remains the reference for displacement limits. A successful fit updates
the current and best states and the starting trajectory frame. It consumes
no RMC random numbers and adds no Metropolis acceptance events. Ordinary
RMC skips the gradient search unless you explicitly request it.

## How a move is calculated

An extended X-ray absorption fine structure (EXAFS) spectrum depends on
the paths taken by a photoelectron. The simplest path goes to a neighbor
and back. For the scattering theory, see Rehr and Albers,
[Reviews of Modern Physics 72, 621 (2000)](https://doi.org/10.1103/RevModPhys.72.621).
The approximation and acceptance rule below are choices made by rexafs.

1. **Calculate the initial spectrum.** Let `F(x₀)` be the prepared prediction
   at the original coordinates `x₀`, with all configured path orders included.
   The [radial table builder](../crates/rexafs/src/xafs/rmc/accelerated/radial.rs)
   samples the two-leg response with the same electronic inputs. Tables are
   shared within a dataset for matching electronic environments and
   scatterer elements. A pair can enter the cutoff as the atoms move.
2. **Compare changes in single scattering.** For measured data `y` and
   two-leg prediction `S(x)`, the search uses the residual
   `e(x) = P[F(x₀) − y + S(x) − S(x₀)]`. The higher orders keep their
   initial values. The [linear projection P](../crates/rexafs/src/xafs/rmc/objective.rs)
   applies noise scaling, k weighting, the selected transform, the fit
   window and the dataset normalization. Complex values contribute real and
   imaginary components. Concatenate the projected residuals for a joint fit.
   The search minimizes their squared length `L = e · e`.
3. **Differentiate the radial response.** Let `d = xⱼ + b − xᵢ` join absorber
   `i` to scatterer `j`, including the periodic image translation `b` in
   ångströms (Å). Let `r = |d|` and let `f(r)` be that pair's projected
   spectrum. Its contribution to `∂L/∂xⱼ` is `2w [e · f′(r)] d/r`. The
   absorber gets the opposite contribution. The weight `w` includes S₀²,
   the structure fraction and the reciprocal absorber count. ReFEFF
   [differentiates a four-point cubic interpolant](https://docs.rs/refeff/0.6.0/refeff/exafs_gradient/struct.SingleScatteringModel.html#method.loss_gradient)
   in double precision. The gradient has units of loss per Å. A histogram
   lets pairs reuse the same dot products. One pass gives derivatives for
   all atoms without displacing each coordinate separately.
4. **Propose and check a structure.** Move participating atoms together.
   ReFEFF uses the most recent five valid changes in coordinates and
   gradients to estimate curvature with [limited-memory BFGS](https://doi.org/10.1007/BF01589116).
   A step pointing outwards slows as a site approaches its displacement limit.
   Keep fixed atoms, mixture fractions, electronic inputs and energy shifts
   unchanged. If the final approximate loss improves, check the hard
   constraints and recalculate the entire candidate with the original path
   orders and structural penalties. Only a lower **total** score replaces
   the original state. The gradient excludes the derivatives of higher
   orders, changes to electronic inputs and structural penalties.

## Settings and interpretation

With one start the desktop uses the defaults from
[`GradientSettings`](../crates/rexafs/src/xafs/rmc/session/gradient.rs).
With 8 or 32 starts it changes `jitter` to 0.015 Å. The summary includes
only starts that improved the full score.

| Rust setting | Default | Effect |
| --- | ---: | --- |
| `max_steps` | 16 | Counts all trial structures, including the optional symmetry trial and rejected updates. |
| `step_size` | 0.048 Å | Limits the largest initial atomic step. Curvature updates can move twice this far. Smaller steps can help if many trials are rejected. |
| `jitter` | 0.003 Å | Standard deviation of the initial uniform shift per coordinate before limiting its half-width to one quarter of the displacement bound. Set to zero to disable it. |
| `radial_step` | 0.002 Å | Maximum table spacing. Halve it to test interpolation sensitivity. Finer grids require more setup time and memory. |
| `max_table_bytes` | 256 MiB | Limits projected table rows. The rest of the calculator needs additional memory. |

A symmetric crystal can have zero gradient. A small perturbation uses a
separate random stream from the session seed. The search can start even from
an uphill perturbation, but its final loss must beat the unperturbed start.
Every participating site uses the tightest displacement bound across the
catalogue and movable sites. With one start the shortest calculation timeout
covers setup and fitting together. With several starts, setup and each start
have separate timeouts. The total can exceed one timeout.

An existing target score can stop the approximate search early, using the
initial penalty to estimate the remaining spectral error. Only the full
score establishes whether the session met its target. In the report,
`proxy_loss` excludes penalties. Compare `score_before` with `trial_score`.
Both include structural energies and can be negative with an attractive
Lennard–Jones term. A missing trial score means the search stopped before
a full candidate calculation. Only `Accepted` changes the coordinates.

Check the pair distribution, displacement limits, other seeds and a held-out
spectral range. The derivative applies locally within a fixed interpolation
stencil and path list. A neighbor crossing a hard cutoff can cause a jump.
Prefer a radius in a shell gap and check the result at a second radius.
The fit gives neither a distribution of structures nor parameter uncertainties.

## Repeat a copper comparison

Build the [example](../crates/rexafs/examples/rmc_gradient.rs) once. These
commands start fresh processes with the same [copper input](validation/2026-12-28-refeff/input.json),
seed and target. They save timing, calculator statistics and the full
checkpoint. Choose unused output filenames.

```sh
cargo build --release --locked -p rexafs --features refeff-runner --example rmc_gradient
input=doc/validation/2026-12-28-refeff/input.json
target/release/examples/rmc_gradient "$input" 16 0 20260918 0.08 > copper-gradient.json
target/release/examples/rmc_gradient "$input" 0 10000 20260918 0.08 > copper-rmc.json
```

The numeric arguments are the gradient trial budget, the subsequent RMC
attempt budget, the seed and an optional target. A zero budget skips that
stage. The value 0.08 applies to this example's weighting and fit window.
Check that both runs reached the target before comparing `total_seconds`.
This timer includes calculator preparation, the initial score, any radial
tables, the search and its final check. It excludes file input and saving
the checkpoint. Step counts alone do not measure elapsed time.

## Vary the starting coordinates

One structure and one observation define a single fitting problem. Try
several initial perturbations to see how strongly the answer depends on the
starting point. The following commands run from the repository root.

```sh
cargo build --release --locked -p rexafs --features refeff-runner \
  --example rmc_ensemble --example rmc_hypotheses --example rmc_mixture \
  --example rmc_posterior
bin=target/release/examples
input=doc/validation/2026-12-28-refeff/input.json
"$bin/rmc_ensemble" "$input" 32 20261001 0.015 2.1 3.1 > starts.json
```

Here 32 seeds start at 20261001. Before the displacement cap, the uniform
perturbation has standard deviation 0.015 Å per axis. The last two arguments
select neighbors at distances from 2.1 Å inclusive to 3.1 Å exclusive.
Omit both to skip shell statistics. Use a shell appropriate to your sample.
Every seed uses the original reference. The
[prepared search](../crates/rexafs/src/xafs/rmc/session/gradient/starts.rs)
shares the path catalogue, electronic inputs and radial tables. Its calculator
may cache calculations. A second seed never starts at the preceding fit.

```rust
use rexafs::rmc::{gradient_statistics, GradientSettings};

let settings = GradientSettings { jitter: 0.015, ..Default::default() };
let mut search = session.prepare_gradient(&settings, &mut calculator)?;
let mut starts = Vec::new();
for seed in 20261001..20261033 {
    starts.push(search.fit(seed)?);
}
let results = gradient_statistics(session.problem(), &starts, Some([2.1, 3.1]))?;
```

The [summaries](../crates/rexafs/src/xafs/rmc/session/gradient/statistics.rs)
give each **accepted** fit equal weight. Check attempted, skipped and accepted
counts and the individual outcomes before interpreting an average. A missing
summary means no usable values. The root-mean-square displacement includes
fixed sites and uses unwrapped coordinates relative to the input. The
coordination number counts all selected neighbors per absorber, including
periodic images. The mean distance in Å and the within-structure distance
variance in Å² use all included pairs. An empty shell has zero coordination
and no distance moments. The across-fit standard deviation divides by the
number of fits and measures sensitivity to the starting positions. Its value
of zero for one fit carries no evidence of precision. The same convention
applies at every k point in `chi_mean` and `chi_std_dev`.

## Compare discrete sizes, shapes and alloy order

Keep atom count, elemental identities and boundary conditions fixed within
a gradient fit. Move between them by supplying a list of candidate structures.
Start with connected clusters, appropriate stoichiometry and plausible bond
lengths. Set minimum separations and small displacement bounds. Inspect the
final neighbor counts and the fraction of sites at those bounds. A surface
site can have fewer neighbors than a bulk site. A structure with good
spectral agreement still needs a physical check.

```sh
"$bin/rmc_hypotheses" alloy > alloy.json
"$bin/rmc_hypotheses" alloy Cu8Pd24-random > random-control.json
"$bin/rmc_ensemble" alloy.json 32 20261001 0.015 2.1 3.1 > order.json
"$bin/rmc_hypotheses" sizes Cu19-octahedron > particles.json
"$bin/rmc_ensemble" particles.json 32 20261001 0.015 2.1 3.1 > sizes.json
```

The [generator](../crates/rexafs/examples/rmc_hypotheses.rs) compares
ordered and randomly occupied Cu₈Pd₂₄ cells. Use `Cu8Pd24-random` as
a control to check whether the comparison always favors an ordered cell.
In `sizes` it offers a
cuboctahedron and an icosahedron with 13 Cu atoms, plus an octahedron and
a double icosahedron with 19 Cu atoms. `nanoparticle` gives just the two
face-centered cubic cuts. The optional label in `sizes` selects the structure
used to generate synthetic data. Try each label in turn. The generated
particle is slightly displaced from the ideal reference. These unrelaxed
test geometries provide controlled examples. They make no claim about the
lowest energy structure. In particular, pentagon diagonals lie near the
4.1 Å cutoff. Check another radius when testing the influence of longer paths.

For your own [comparison](../crates/rexafs/examples/rmc_ensemble.rs), supply
a JSON object with `mode` set to `alloy` or `nanoparticle` and `hypotheses`
set to an array of objects containing unique `label` values and a `request`
each. A request contains one structure and one dataset. Use identical data,
calibration, calculation and fitting settings. Select every absorber of the
same element, allow all sites to move and avoid restraints tied to atom
indices. The same index can mean different sites in different structures.
Alloy comparisons require the same atomic proportions. Particles require
finite structures without a periodic cell. Each candidate gets its own
electronic inputs. Its spectrum averages over the selected absorbers.

The gradient cannot change atom labels or count. For unknown chemical
ordering, test multiple decorations at fixed composition, including swaps
of unlike atoms. Prepare the scattering model again for each decoration.
Check other edges or independent structural information where available.
The measured coordination is an average over absorbing sites. Several
sizes, shapes and mixtures can yield similar averages. See the
[nanoparticle size analysis](https://doi.org/10.1149/2.0281815jes) and
[comparison with microscopy and diffraction](https://doi.org/10.1103/PhysRevB.76.104110).

## Estimate variability from repeated data

The [paired comparison](../crates/rexafs/examples/rmc_input/uncertainty.rs)
separates sensitivity to data from the spread among starting positions.
Keep the same list of seeds for every repetition and every hypothesis.
For each pair, fit the first spectrum. Choose the lowest checked training
score, including any structural penalty, among all starts and the unmodified
reference. Score its predicted χ against the second spectrum without
changing any parameter. This validation score uses the spectral objective
alone. It never enters a gradient step. A larger model's extra freedom
can improve its training fit without improving its prediction.

For repeated measurements, split independently acquired scans into two
disjoint groups before inspecting the fit. Align and process them consistently.
Choose calibration, noise scales, normalization, weights, fitting windows
and stopping criteria using the training data or independent information.
A normalization estimated from pooled scans can leak validation information.
Write `scans.json` with arrays `k` in Å⁻¹, `train` and `validation`. Each
group is a list of at least two complete, dimensionless, unweighted χ(k)
arrays on the exact input grid. Use more scans when possible. The
[helper](../scripts/rmc-replicates.py) draws whole scans with replacement
within each group and averages the original number of scans in that group.
It rejects exact copies of the same scan across groups. Check acquisition
identifiers yourself because preprocessing can mask a duplicated scan.
This choice keeps correlations between k points in a scan. It assumes
independent, exchangeable scans within a group. Drift, beam damage or
shared processing errors can invalidate that assumption. See Efron's
[bootstrap method](https://doi.org/10.1214/aos/1176344552). The split,
refit and validation procedure here is specific to rexafs.

```sh
python3 scripts/rmc-replicates.py particles.json --scans scans.json \
  --pairs 200 --seed 20261228 > pairs.json
"$bin/rmc_ensemble" particles.json 4 20261001 0.015 2.1 3.1 pairs.json > errors.json
```

For a synthetic exercise, replace `--scans scans.json` with `--sigma 0.0015`.
This adds independent Gaussian noise of the given standard deviation to
unweighted χ at every point in both spectra. Use a noise-free reference,
since both draws inherit any noise already present. The scale is illustrative.
It does not use the fit weights as estimated noise. For correlated simulations
or a full preprocessing bootstrap, supply your own `pairs.json` with `k`
and a `pairs` array. Each element has two complete χ arrays named `train`
and `validation`. Start with 200 pairs, then increase the count and change
the random seed to check stability of the tails.

For one dataset, `PreparedGradient::set_observation` replaces only the
unweighted χ on the existing grid. It updates the reference score and
projected residual for the next starts. The original session is unchanged.
All repetitions for a given hypothesis share the same electronic inputs,
reference calculation and radial tables. The calculator statistics include
all repetitions. Each entry in `hypotheses` reports `setup_seconds` for
preparation, `fit_seconds` for the original starts and `paired_seconds` for
the paired repetitions. Their sum is `total_seconds`.

In `uncertainty`, read `size_wins` and `size_ties` for whole atom counts.
The lowest validation score wins. Equal scores across shapes at a single
size give that size one win. A tie spanning sizes remains unresolved.
`wins` for each individual hypothesis counts unique wins only. Compare
equally broad sets of candidate shapes per size. More alternatives can give
a size more chances to win. These frequencies describe selection under
the supplied data and candidate list. They do not measure a physical size
distribution or posterior probability.

For each candidate the error bars `p025` and `p975` are the 2.5th and
97.5th empirical percentiles, with `median` at 50%. Each uses the first
observed value whose cumulative fraction reaches the requested percentile.
Distances use Å and variances use Å². Check `count` for missing shell
measurements and `reference_retained` for fits that kept the input.
`validation_minus_first` is the paired score difference from the first
listed candidate. Values below zero favor the candidate in that comparison.
An interval spanning zero means that the ranking can change. With few
independent scans, unknown calibration, omitted phases or systematic errors,
these ranges can substantially understate uncertainty.

## Fit phases contributing to one edge

```sh
"$bin/rmc_mixture" --demo 32 20261001 0.015 > mixture.json
"$bin/rmc_mixture" --demo 32 20261001 0.015 12 > alternating.json
```

The [mixture example](../crates/rexafs/examples/rmc_mixture.rs) simulates
Cu metal, cuprite (Cu₂O) and tenorite (CuO) with known Cu K-edge contributions
of 0.50, 0.30 and 0.20. Substitute a saved request for `--demo` to supply
two or more structures and datasets on a common element and edge. Set
`absorbers_by_structure` for each dataset. Use zero starts for a
fixed-geometry fit alone. In the demo, `truth.recovery_at_generating_geometry`
is a separate check starting from equal fractions at the known coordinates.
The fits start from ideal crystals and do not use the control's answers.

At fixed calibration, [`fit_phase_fractions`](../crates/rexafs/src/xafs/rmc/session/gradient/fractions.rs)
combines the cached absorber-averaged χ of each phase with nonnegative
weights summing to one. It minimizes the same projected spectral objective
using [bounded least squares](../crates/rexafs/src/xafs/analysis/lcf.rs).
It rejects linearly dependent phase differences. Very similar spectra can
still make estimates sensitive to noise. The coordinate trials hold the
current weights fixed. If one initial weight is zero, the example gives
all phases equal weight for the first coordinate fit so that all can move.
It refits the weights of each accepted structure and retains a cycle only
if the joint score strictly improves on the previous best, including the
original fixed-geometry fit. The optional last argument limits the cycles
per start (default one). Each additional cycle uses the updated weights
and repeats the coordinate search from the same reference with the same
seed. This keeps displacement bounds and electronic inputs fixed.
An unchanged or worse score ends that start, as does reaching the target.
Inspect `cycles` for all attempted scores and `refit` for the best retained
result. The fraction statistics include only starts with an improvement.
They describe variation between starts and can miss structural bias.

The coefficients describe contributions to the measured absorption edge.
Converting them to mass, volume or particle number fractions requires
additional information about composition and normalization.

## Estimate phase probabilities and intervals

Use [Bayesian model averaging](https://sites.stat.washington.edu/www/research/online/hoeting1999.pdf)
to compare fixed predictions with an independent measurement. The
[reXAFS calculation](../crates/rexafs/src/xafs/rmc/phase_probability.rs)
uses the likelihood of the measured χ, with its uncertainty, and an explicit
prior on each set of phases. ReFEFF supplies the scattering predictions.
Neither optimization scores nor the frequency of convergence across
random starts can replace the likelihood.

1. Freeze the structural candidates before looking at the independent data.
   In `rmc_mixture` the `phase_library` array has one entry per dataset.
   It contains the individual spectra from the geometry with the lowest
   checked score after fitting fractions, including the initial geometry.
   `rmc_ensemble` exports the best checked spectrum for each hypothesis,
   retaining its reference if no start improved. Each spectrum includes
   S₀² once. The mixture fractions are applied only during inference.
2. Supply `observation.json` with `labels`, `absorber_z`, `edge` and `k`
   matching the library entry in order, `chi` for the independent measurement,
   `noise`, `models`, `denominator` and `threshold`. Use the same normalization,
   energy calibration and unweighted k grid. Estimate the errors of the
   **mean spectrum** after preprocessing. Use `{"standard_errors":[...]}`
   only for independent k points. Otherwise use `{"covariance":[[...],...]}`
   with a symmetric positive-definite covariance matrix in that k order.
   Interpolation and background subtraction can correlate neighboring
   points. If there are too few repeats to estimate the covariance, use
   an independently validated noise model or collect more scans. Never
   count χ(k) and its Fourier transform as independent observations.
3. Run the [comparison](../crates/rexafs/examples/rmc_posterior.rs) with
   the zero-based library index. The index is optional for a single dataset.

```sh
"$bin/rmc_posterior" alternating.json observation.json 0 > posterior.json
```

For Cu, Cu₂O and CuO in that order, an example `models` array is

```json
[
  {"phases":[0],"prior_weight":1},
  {"phases":[1],"prior_weight":1},
  {"phases":[2],"prior_weight":1},
  {"phases":[0,1],"prior_weight":1},
  {"phases":[0,2],"prior_weight":1},
  {"phases":[1,2],"prior_weight":1},
  {"phases":[0,1,2],"prior_weight":1}
]
```

These equal model weights give each phase a prior inclusion probability
of 4/7. Omitted components receive exactly zero. A model splits its own
prior mass equally among positive grid allocations summing to one.
A `denominator` of 400 gives steps of 0.25 percentage points. Increase it
and repeat until the reported quantities stabilize. Try plausible changes
to the priors and candidate structures too. For mutually exclusive particle
sizes and shapes, supply only single-index models. To give two sizes equal
prior mass, divide each size's weight among its shapes. Sum the posterior
probabilities across shapes for each discrete size.

For each component read `p_present`, `p_at_least_threshold`, `mean` and
`quantiles`. A `threshold` of 0.05 asks how likely the contribution is
to reach 5% of this edge. The 2.5%, 50% and 97.5% quantiles include the
probability of absence. They give a median and a conditional 95% credible
interval. A zero median can coexist with a nonzero upper endpoint.

**Check reliability on controls.** The calculation assumes fixed structures,
calibration, Gaussian errors and the stated candidates and priors. It does
not propagate uncertainty in those assumptions. Inspect `mean_chi` and
`min_chi_square` for systematic misfit. Compare against known mixtures,
including absent phases and small contributions near the reporting threshold.
Check interval coverage on independent repeats and test alternative structural
models. A high probability can identify the least inaccurate member of a poor
library. Do not claim experimental precision from this interval alone.
