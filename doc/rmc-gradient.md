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
Leave **Refinement passes** off for a quick first fit. Choose **4** for
a short [refinement](#refine-the-best-start) or **32** for a longer one.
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

## Refine the best start

For one structure and spectrum, you can spend more time on the best
accepted start before any RMC moves. Additional starts explore different
initial coordinates. Extra passes all work on the same structure. Each
pass updates the estimate of higher-order scattering at the last checked
coordinates and tries up to 64 radial steps without random perturbations.
It uses the [same correction as the genetic search](#start-a-genetic-search-with-gradient-fits)
and the original displacement limits. The app keeps a proposal only if
it satisfies the constraints and strictly lowers the full score, including
any structural penalties.

The desktop default is **Off**. A setting of **4** or **32** sets a maximum.
No pass runs if no start improves the input or if the target is already met.
Refinement stops at the first pass without an improvement, at the target or
at the pass limit. Each start and each pass has its own calculation timeout.
The desktop reports completed starts and passes while it works. An error
or cancellation before completion discards the entire new initialization,
including any successful earlier passes.

Start with four passes if you want to improve the spectral fit. In the
[copper foil comparison](validation/2026-12-28-gradient/README.md#how-many-passes-should-i-try),
one start with four passes took less time and gave a lower score than
eight starts without passes on all six seeds. Other structures and
measurements can give different results. Inspect the changes in
distances as well as the curve. In the
[simulated structures](validation/2026-12-28-gradient/README.md#do-further-passes-recover-the-structure),
a lower spectral error sometimes accompanied larger errors in pair
distances, even without measurement noise. Extra passes can also fit
noise in the input. Compare with an independent scan before using a
lower score to support a structural interpretation.

In Rust, replace the initializer in the previous example with

```rust
let report = session.initialize_refined_gradient(
    &GradientSettings::default(), &mut calculator, 1, None, 4,
)?;
println!("Best checked score {}", report.best_score());
```

The last three arguments give the number of starts, optional shell limits
in Å for statistics across starts, and a positive pass limit. Passing
shell limits also records measurements for a single start. In the
[report](../crates/rexafs/src/xafs/rmc/session/gradient.rs) and exported
`gradient-fit.json`, `trial_score` and the ensemble statistics describe the
starting fits **before** refinement. The `refinement.passes` array records
the score before each pass, its trial count and the checked candidate score
when a candidate reached full evaluation. A rejected candidate can score
worse than its starting point. Use `best_score()` or the saved best state
to read the retained result. The spread across starts cannot quantify
uncertainty in the refined structure.

## Start a genetic search with gradient fits

For one unpolarized spectrum, one structure and fixed ΔE₀, you can use
several checked fits as parents. In **3 · Fit settings**, select
**Genetic / EA** or **Hybrid EA–RMC**, then set **Use gradients** to **On**.
Try **8** starts. Select **Run EA with gradients →** or
**Run hybrid with gradients →**. The app builds the population and begins
the requested generations in one run. To inspect a single fit first, use
**RMC → Gradient fit**. Starting a new population uses the original input.

The [evolutionary algorithm](rmc.md#evolutionary-search) ranks improved
structures by their checked score, including restraints and all path orders.
It keeps up to the population size, breaking ties by the earlier seed. If
space remains it includes the original structure, then independent mutations
of that structure. A checked start can still lose to one of those mutations.
Generation zero contains the full population. The hybrid mode also runs
local Monte Carlo moves on each new nonelite child. These moves count
separately from generations and gradient trials.

The [desktop](../crates/rexafs-gui/src/rmc_fitting/search.rs) also guides
each generation. It preserves the highest-ranked members, called elites,
and fills the other slots as follows. These are reXAFS design choices.

1. One child starts at the best structure. The [radial search](../crates/rexafs/src/xafs/rmc/session/gradient/starts.rs)
   makes up to 64 gradient trials without another random perturbation.
   It keeps the **original** displacement limits and tests every hard
   constraint again. A trial enters the population only when it improves
   the full objective. Otherwise this slot keeps the previous best
   nonelite before any local RMC moves.
2. If another slot is available, one child uses ordinary selection,
   crossover and mutation. This can combine many sites from two parents.
3. Other children each start from an elite, cycling through the elites in
   score order. Each can mutate one uniformly chosen movable atom at a
   quarter of the usual step size. For `M` movable atoms and ordinary
   per-atom mutation probability `p`, the chance of a mutation is
   `1 − (1 − p)^M`, the chance of at least one success in `M` independent
   trials. This limits disruption of an already good structure. It can
   reduce exploration, particularly in small populations.

The first child uses a fresh estimate of the scattering missing from the
radial model. Let `F(x)` denote the full prediction at the best coordinates
`x`, `S(x)` the single-scattering prediction and `y` the observation,
all in the same weighted fitting space. During this generation the gradient
search compares `S(z)` at trial positions `z` with `y − F(x) + S(x)`.
This holds the omitted contribution `F(x) − S(x)` fixed at the latest
best structure. If that structure lies outside the common radial
displacement bound, the update is skipped. A drop in the approximate
loss alone never qualifies the trial. An unchanged elite would produce
exactly the same update. After a failed trial the algorithm uses the
mutation and crossover rules for all children until the best score
improves. This behavior survives saving and resuming a fit.
In Rust, `step_with_elite_mutations` runs these same mutation and
crossover rules without trying further gradients.

**Continue optimization** restores the saved population and random stream.
A cold resume rebuilds the radial tables once and skips the initial fits.
The tables stay in memory during the search, in addition to the scattering
cache. The export includes `gradient-fit.json` for the starts and, when
available, `gradient-updates.json` for the retained generation checks.
Each entry lists the previous best score and any full candidate score
before local moves. A missing score means no admissible candidate went
to the full calculation. Leave **Use gradients** off for ordinary EA.

In Rust 0.2.18, pass a fresh session to
[`EvolutionSession::new_with_gradient`](../crates/rexafs/src/xafs/rmc/evolution.rs).
This example limits the initial population to eight individuals. Each start
uses the same inputs and displacement limits as the baseline.

```rust
use rexafs::rmc::{EvolutionSession, EvolutionSettings, GradientSettings, RmcSession};

let baseline = RmcSession::new(&problem, &settings, &mut calculator)?;
let evolution = EvolutionSettings { population: 8, ..Default::default() };
let gradient = GradientSettings { jitter: 0.015, ..Default::default() };
let mut search = EvolutionSession::new_with_gradient(
    &baseline, &evolution, &gradient, 8, None, &mut calculator,
)?;
while search.step_with_gradient(&mut calculator)?.is_some() {}
println!("Best checked score {}", search.best().evaluation.score);
```

Use `search.run(&mut calculator)?` or `search.step(&mut calculator)?` for
ordinary generations after gradient initialization. On resume choose
the same stepping method to reproduce the trajectory.

To compare methods on the same saved input, run the
[search benchmark](../crates/rexafs/examples/rmc_search_benchmark.rs) in a
fresh process for each method and seed. Replace `gradient` with `genetic`,
`seeded`, `local`, `guided`, `hybrid`, `seeded-hybrid`, `local-hybrid`,
`guided-hybrid`, `corrected`
or `rmc`. The [comparison protocol](validation/2026-12-28-gradient/README.md#equal-time-search)
distinguishes initialization from ongoing guidance. The last argument gives the
time budget in seconds. It includes preparation. The trace records the
elapsed time and best checked score after preparation and each completed
start, population, generation or RMC attempt. An unfinished generation
receives no credit. A smaller score means a better fit to this objective.
The score alone does not establish a unique structure.

```sh
cargo run --release --locked -p rexafs --features refeff-runner \
  --example rmc_search_benchmark -- doc/validation/2026-12-28-refeff/input.json \
  gradient 20260918 20 > gradient-search.json
```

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
target/release/examples/rmc_gradient "$input" 16 0 20260918 - 4 > copper-refined.json
```

The arguments after the input give the initial gradient trial budget, the
subsequent RMC attempt budget, the seed, an optional target and an optional
refinement pass limit. A zero budget skips that stage. The third run uses
`-` to leave the request's target unchanged. This fixture has no target,
so the run allows up to four extra passes after a single start. The value
0.08 applies to this example's weighting and fit window.
Check that the first two runs reached the target before comparing their
`total_seconds`.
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
of 4/7. Omitted components receive exactly zero within a model. You can
change the model weights. Within each model, reXAFS fixes a uniform prior
over all positive grid allocations summing to one. If you expect a trace
phase, that prior can put little mass near the small contribution you
expect. A low `p_present` alone cannot establish absence. Inspect the
upper confidence bound and the residual check before excluding a trace
contribution. For mutually exclusive
particle sizes and shapes, supply only single-index models. To give two
sizes equal prior mass, divide each size's weight among its shapes. Sum
the posterior model probabilities across shapes for each discrete size.

### Check grid resolution before varying the priors

**A coarse grid can give almost zero probability to a real contribution.**
For example, a `denominator` of 400 gives steps of 0.25 percentage points.
The grid skips every positive fraction below that first step, even when
measurement precision would resolve it.

Read `posterior.max_whitened_grid_step`. It measures how far the prediction
moves when one grid unit transfers between phases allowed in the same
mixture. Let `D` be the denominator and `sᵢ` and `sⱼ` the pure spectra of
two such phases, whitened using the measurement covariance as described
below. Their distance per step is `‖sᵢ − sⱼ‖₂ / D`, the
[Mahalanobis distance](https://docs.scipy.org/doc/scipy/reference/generated/scipy.spatial.distance.mahalanobis.html)
between the predictions in units of the noise standard deviation along
that direction. The [grid calculation](../crates/rexafs/src/xafs/rmc/phase_probability.rs)
reports the largest value across eligible pairs, or zero for singleton
models alone. When the distance exceeds one, the example prints a warning
to standard error. This cutoff is a reXAFS diagnostic. Even a smaller step
does not establish convergence.
Increase `D` until probabilities and interval endpoints stabilize, then
repeat with plausible model weights and alternative structures.

The combined grid is limited to two million allocations. With all 15
nonempty subsets of four phases and one library, each allocation distributes `D` integer
units among four phases including zeros. The
[number of allocations](https://discrete.openmathbooks.org/dmoi3/sec_stars-and-bars.html)
is the binomial coefficient `C(D + 3, 3)`. The largest permitted denominator
is 226 (1,975,354 allocations). At 227 there are 2,001,460. If the cap
prevents convergence, report the limitation and avoid interpreting these
discrete probabilities as evidence for continuous concentrations.

### Allow for several plausible structures

One library gives one predicted spectrum per phase. If, for example, two
disorder models give different predictions for those same phases, specify
both libraries before measuring the independent sample. Each allocation
uses **one complete library**. Mixing columns from the two alternatives
would allow phases to coexist that were meant to represent competing
descriptions of the same material.

Use `PhaseEvidence::compare_variants(&alternatives)` in Rust. For the
[command-line example](../crates/rexafs/examples/rmc_posterior.rs), keep
the baseline `phase_library` and add `phase_variants`. The following
commands combine two files from `rmc_mixture` with equal prior weight.
Use the same phase order, element, edge, k grid, normalization and dataset
index in both files. The measurement, covariance and phase priors are
shared across all alternatives.

```sh
python3 - <<'PY'
import json
from pathlib import Path

def library(path):
    return json.loads(Path(path).read_text())["phase_library"]

source = {
    "phase_library": library("reference.json"),
    "phase_variants": [
        {"prior_weight": 1.0, "phase_library": library("alternative.json")}
    ],
}
Path("libraries.json").write_text(json.dumps(source))
PY
"$bin/rmc_posterior" libraries.json observation.json 0 > posterior.json
```

The baseline has weight one. A positive `prior_weight` of two makes an
alternative twice as probable as the baseline before the measurement.
Split a fixed weight among near-duplicate libraries to avoid giving one
structural assumption extra influence. The two-million allocation limit
applies to the sum over libraries.

Following [Bayesian model averaging, equations 1–3](https://sites.stat.washington.edu/www/research/online/hoeting1999.pdf),
the [implementation](../crates/rexafs/src/xafs/rmc/phase_probability.rs)
integrates the full Gaussian likelihood over allocations and phase sets.
It retains the residual outside each library's fitted subspace because
that residual can differ between libraries. It pools probability masses,
including those at zero, **before** computing quantiles. Averaging interval
endpoints or using only the best fit in each library would give different
answers.

With alternatives, `posterior` summarizes the pooled distribution.
`variants` lists the baseline first and gives each library's prior,
posterior, best grid misfit, grid resolution and `confidence` checks.
Use `confidence_union` for the per-phase measurement bounds described below.
The single-library output keeps its original `confidence` field.

### Interpret the probabilities

In `posterior.components`, compare `prior_present` and `p_present` before
interpreting a detection. If every model includes a phase, its probability
of inclusion is one by construction. A `threshold` of 0.05 asks how likely
the contribution is to reach 5% of this edge. Read that probability from
`p_at_least_threshold`. For a threshold at or below one grid step it is
the same as presence. A posterior probability of 95% does not imply a 5%
false-positive rate on repeated measurements of samples without that phase.
A normalized edge contribution is generally different from a sample mass or
volume fraction.

The `mean` and the 2.5%, 50% and 97.5% `quantiles` include the probability
of absence. Each pair of endpoints encloses at least 95% of its component's
posterior mass on this discrete grid. A zero median can coexist with a
nonzero upper endpoint. This interval can miss a fixed true fraction more
often than 5% in repeated measurements, especially near zero. For error bars
with a repeated-measurement interpretation, inspect `confidence` as well.
The [simulated measurements](validation/2026-12-28-gradient/README.md#synthetic-measurement-controls)
test both summaries with known fractions, a mismatched library and
underestimated measurement errors.

### Check the error bars

The [Rust comparison](../crates/rexafs/src/xafs/rmc/phase_probability.rs)
returns two summaries from one measurement. Use `PhaseEvidence::compare()`
for both, or `posterior()` for just the Bayesian result. The example writes
both to JSON. `confidence.intervals` gives lower and upper bounds in label
order for continuous nonnegative edge contributions summing to one.
Every supplied spectrum is allowed, regardless of the model priors or grid.
Under the fixed library and known Gaussian covariance assumptions, the
intervals cover **all** true contributions simultaneously in at least 95%
of repeated measurements. They can be wider than the Bayesian intervals.
The two summaries answer different questions and need not overlap.

**Withhold concentrations if the fit is grossly inconsistent with the
data.** The example writes warnings to standard error and retains both
summaries in JSON for diagnosis. Inspect both checks in `confidence`.

- If `admits_unit_sum` is false, the bounds are incompatible with a mixture.
  A null entry means that an interval missed the physical range entirely.
  Check calibration, scale, phase choice and the error estimates. Even
  a correctly specified experiment can occasionally fail this check.
- Inspect `residual_p_value` even if the bounds admit a mixture. This is
  the probability under the assumed model of a discrepancy at least as
  large as observed **outside** the span of the spectral differences.
  The example flags values below 0.001 as a reXAFS warning for gross
  misfit. Extremely small values can round to zero. A null value means
  no residual degrees of freedom remain for the check.

Passing both checks cannot rule out bias along a phase difference. If
the true spectrum of pure A equals 90% of library A plus 10% of library B,
the fit can confidently report a spurious 10% B with no systematic
residual. [Compare plausible libraries](#allow-for-several-plausible-structures)
chosen independently. For each phase, `confidence_union` merges overlapping
intervals from **every** library, including low-probability alternatives,
and leaves gaps intact. An empty list means none supplied a physical
interval for that phase. Values in different phases can come from different
libraries. Check each library separately before interpreting a whole
mixture. The union contains the correct library's bounds if at least one
prespecified library predicts the true mean at the true contributions.
That assumption and the correct noise model are needed for the coverage
guarantee. Never select the narrowest interval after seeing the observation.

For measurement error bars, report the simultaneous `confidence.intervals`.
If an interval includes zero, quote its upper endpoint as an upper limit
and leave presence unresolved. Record the library and calibration, the
source of the covariance of the mean, scan count, preprocessing and any
correlation assumptions. Report Bayesian probabilities separately with
the model sets and weights, uniform allocation prior, denominator, grid
sensitivity and reporting threshold.

### How the checks work

The [bounds calculation](../crates/rexafs/src/xafs/rmc/phase_probability/confidence.rs)
is a reXAFS construction. Subtract the first spectrum, whiten by the supplied
standard errors or the lower Cholesky factor of the covariance, then center
the columns and measurement on the mean candidate spectrum. With these
dimensionless quantities write `y = S f + e`. The vector `y` has one entry
per measured k value, `S` has one column per pure phase, `f` contains the
edge fractions, and the noise vector `e` has independent standard normal
entries. For the singular value pseudoinverse `A` of `S`,

```text
f − A y = (I − A S) f − A e.
```

Here `I` is the phase identity matrix. The first term lies between the
minimum and maximum of each row of `I − A S`, since `f` forms a weighted
average. This accounts for unresolved components even when spectra are
identical. Each noise term has standard deviation equal to the Euclidean
length of its row of `A`. For `p` phases multiply those lengths by the
[standard normal quantile](https://www.itl.nist.gov/div898/handbook/eda/section3/eda3671.htm)
at `1 − 0.05/(2p)`. Add the row extrema to `A y`, expand both ends by those
noise margins and intersect with [0, 1]. The
[Bonferroni inequality](https://www.itl.nist.gov/div898/handbook/prc/section4/prc473.htm)
bounds the chance of any missed phase interval by 5% without assuming the
estimated fractions are independent. The Gaussian quantile here assumes a
known covariance. Estimating it from a few scans adds uncertainty.

Projecting the whitened measurement orthogonally to the retained spectral
differences removes their fitted contribution. Under the model, the
remaining independent standard normal coordinates number `residual_df`,
the observation count minus the retained rank. Their squared sum
`residual_chi_square` has a
[chi-square distribution](https://www.itl.nist.gov/div898/handbook/eda/section3/eda3666.htm).
The [residual check](../crates/rexafs/src/xafs/rmc/phase_probability/confidence.rs)
evaluates its upper tail directly as the normalized upper incomplete gamma
function `Q(residual_df / 2, residual_chi_square / 2)` using the
[special values](https://dlmf.nist.gov/8.4) and
[recurrence](https://dlmf.nist.gov/8.8.E6) from the NIST Digital Library
of Mathematical Functions. This checks the whole library independently
of the grid and priors. Do not apply this reference distribution to the
best discrete model's `min_chi_square`.

**Check reliability on controls.** The calculation assumes fixed structures,
calibration, Gaussian errors and the stated candidates and priors. It does
not propagate uncertainty in those assumptions. Inspect `mean_chi` and
`min_chi_square` for systematic misfit. Compare against known mixtures,
including absent phases and small contributions near the reporting threshold.
Check interval coverage on independent repeats and test alternative structural
models. A high probability can identify the least inaccurate member of a poor
library. Do not claim experimental precision from this interval alone.
