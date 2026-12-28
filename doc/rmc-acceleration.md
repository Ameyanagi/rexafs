# Prepared ReFEFF paths for RMC

These Rust APIs are introduced in **0.2.10**. Enable `refeff-runner`.
ReFEFF remains the primary scattering calculator. No EVAX source is incorporated.
The existing `RefeffCalculator` remains available for fresh-potential and
pinned-potential pipeline comparisons; its stage and wrapper timings are now
reported by `RefeffCacheStats`.

## What is reused

`PreparedRefeffContext` runs the atomic, potential and phase stages at an explicit
reference absorber. It retains typed phase tensors, radial transition factors,
Legendre normalization and the GENFMT driver setup. Later explicit paths call
the public ReFEFF numerical kernels directly, without rerunning those stages or
creating intermediate files. The source checkout uses the published
[ReFEFF 0.6.0](https://github.com/Ameyanagi/refeff/releases/tag/v0.6.0)
library and 0.5.0 component crates. The optional [gradient fit](rmc-gradient.md)
reuses these contexts for both coordinate derivatives and full-score checks.

The adapter is implemented in
[`prepared.rs`](../crates/rexafs/src/xafs/rmc/prepared.rs). It calls
[`GenfmtOrdinaryPathEvaluator::evaluate`](https://github.com/Ameyanagi/refeff/blob/6b553e8fbd683fd088d6b6572708275c7a01dbef/crates/refeff-core/src/genfmt/evaluator.rs#L185-L221),
the I/O handoff adapters,
`remove_phase_jump`, and `terp1` from [ReFEFF](https://github.com/Ameyanagi/refeff).
The earlier [0.4.0 integration](https://github.com/Ameyanagi/refeff/releases/tag/v0.4.0)
replaced 0.3.0 in September 2026. Each upgrade changes the calculator identity.
The [0.5.0 potential corrections](https://github.com/Ameyanagi/refeff/blob/2ad69cc20bf601a2f51df5722f68beddbf4c1653/README.md#L421-L424)
can change calculated spectra, so exact continuation requires the original
backend. See [opening an older checkpoint](rmc-desktop-workflow.md#opening-an-older-checkpoint).

The adapter implements ordinary EXAFS summation with S₀²=1, no extra Debye–Waller factor,
and no FF2X energy corrections. RMC applies calibrated S₀² and ΔE₀ outside this
adapter. Linear polarization is retained in the prepared context.

`PathCatalogue` enumerates directed closed walks with stable `(atom, image)`
vertices. It includes central-atom revisits and nonconsecutive repeated vertices.
Reverse walks count separately, with degeneracy one. Each is evaluated in
ReFEFF's canonical time direction: averaging two raw directions would differ
numerically from the backend's degeneracy convention. No amplitude screening
is used; prepared calculations require `path_criteria: [0., 0.]` and matching
catalogue/ReFEFF radius and leg limits.

The catalogue reserves paths that might enter the radius after a move. If each
atom can move at most d Å and the path has n legs, its half-length can shorten by
at most n d Å. Enumeration therefore retains the corresponding reference envelope.
Requests outside the declared displacement bound fail explicitly. Limits on
vertices, extensions, paths and contexts prevent unbounded enumeration. The
atom-to-path map identifies which contributions require updating after a move.

The 0.2.18 [periodic image search](../crates/rexafs/src/xafs/rmc/geometry.rs)
can skip a translation direction when the cutoff is safely below half the
[spacing between its lattice planes](../crates/rexafs/src/xafs/structure/lattice.rs).
After recentering the fractional separation, translating by a nonzero integer
along that axis leaves a projection of at least half a plane spacing in Å.
This also holds for skew cells. Near the boundary rexafs keeps the full
search range. The [catalogue](../crates/rexafs/src/xafs/rmc/paths.rs) includes
its existing radius tolerance before applying this test. Each remaining
candidate still undergoes the original Cartesian distance check.

## Default exact caching and experimental representatives

`AccelerationSettings::default()` selects **exact caching**: `ScatteringBasis::Exact`,
a 256 MiB snapshot cache, `adaptive: None` and `moments: None`. Omitted JSON
settings select the same mode. This is the recommended default.
`ScatteringBasis::Exact` reuses unchanged paths and can also reuse a curve
for a changed path when its [scattering inputs match](#determinism-and-resources).
It computes missing curves using the typed kernels.
“Exact” refers to these path evaluations at **fixed reference potentials**; it
does not mean exact electronic physics, infinite scattering order or equality
with the rounded file pipeline.

The **experimental, opt-in** `ScatteringBasis::Frozen` computes immutable representative amplitude/phase
tables from the reference. Equivalent reference geometries share a table, within
one electronic context. Every actual path retains its current half-length in the
`2 k R` phase. This approximation neglects changes in scattering amplitude and
angular dependence while its leg-length and angle guards are satisfied. Exceeding
either guard uses direct typed scattering for that path. These geometric guards
are **not spectral error guarantees**.

Use `compare_reference` to measure absolute and relative χ differences against
direct typed paths at the same potentials and catalogue. Independently compare
to `RefeffCalculator` with fresh potentials to assess the electronic approximation.
The basis never updates from accepted or rejected trials. Its settings and
reference coordinates are part of the calculator identity. Tightening them
changes the model and requires a new run, rather than silently resuming a chain
under a different objective.

Optional `MomentSettings` accelerates sums of length-dependent phases in groups
that share a frozen table. It uses centered moments, a Taylor remainder bound,
a floating accumulation estimate, and direct-sum fallback when tolerance cannot
be met. `PathMomentExpansion::check_direct` measures agreement on an explicit k
grid. Its tolerance concerns the sum of unit phasors, before multiplication by
scattering amplitude. It is separate from the representative-basis error. Requesting
individual path reports uses direct path sums.

## Determinism and resources

`PreparedRefeffCalculator::calculate_batch` uses a bounded Rayon pool and returns
results in request order. Path sums use fixed catalogue/group order. Last-geometry
snapshots may describe a rejected trial; changed-atom comparisons update them
correctly on the next request. Clearing or evicting caches does not change the
chosen model. Serializing these caches is unnecessary for exact session resume.

### Reuse after a move and across absorbing sites in 0.2.18

The [prepared calculator](../crates/rexafs/src/xafs/rmc/accelerated.rs) first
checks the topology and displacement envelope, even when a sum is available.
For a matching k grid it compares atom positions with the selected snapshot.
It marks the union of the affected entries in the
[catalogue's atom index](../crates/rexafs/src/xafs/rmc/paths.rs) and evaluates
each marked path once. If no path contains a moved atom, a direct calculation
can return the previously accumulated χ(k). Individual path reports and moment
calculations still go through their respective reductions. When enabled,
parallel path work uses the same bounded pool as the absorber calculations.

Consecutive requests for the same structure and borrowed configuration
share a validated copy of that geometry. They can also share the list of
moved atoms if their selected snapshots refer to the same earlier geometry.
A worker group admits up to one new geometry or path calculation per worker.
Sites returning a saved sum can join that group, up to 64 requests in total.
The calling thread copies the saved sums. Only sites needing calculations
go to the thread pool.
This limits temporary allocations and how long cache changes wait to take
effect. Results and cache updates still follow request order.

In `ScatteringBasis::Exact`, even two paths at one site can use the same
sampled curve. Sharing between equivalent sites requires shared electronic
inputs. The calculator enables this sharing when all requests in a batch
borrow the same wave-number grid k (in Å⁻¹). The
[curve index](../crates/rexafs/src/xafs/rmc/prepared.rs)
matches the electronic context and ordered potential indices in ReFEFF's
canonical path direction. The leg lengths in bohr and all rotation angles
in radians must agree bit for bit, including the additional rotation for
polarized light. These are the inputs to
[ReFEFF's ordinary path setup](https://github.com/Ameyanagi/refeff/blob/6b553e8fbd683fd088d6b6572708275c7a01dbef/crates/refeff-core/src/genfmt/path.rs#L67-L123).
Each directed path keeps its own index, radius test, reported half-length
in Å and place in the sum. No distance or angle bins enter this comparison.

Workers requesting the same indexed curve can share one calculation. The index
holds at most 16,384 weak references, which do not keep evicted curves alive.
If one snapshot per site exceeds the budget and some snapshots remain,
the next batch can reuse the index on a bit-identical k grid. In 0.2.18
a full index started afresh on the next batch. Clearing the cache drops
the index. The budget counts the geometry, grid, path entries and direct
sum when present. Each distinct sampled array
counts once within a snapshot. If two snapshots share an array, both count
it so either snapshot can be evicted independently. The reported payload can
therefore exceed the physical storage of those arrays. See the
[cache policy](rmc-structural-evolution.md#cache-memory-and-responsive-preparation)
and the [paired Cu measurements](validation/2026-12-28-rmc/README.md).

The [prepared adapter](../crates/rexafs/src/xafs/rmc/prepared.rs) uses the
full energy contour for electronic preparation. For each subsequent path it
keeps the increasing part of the output k grid and at least all main energy
points needed for [path importance](https://github.com/Ameyanagi/refeff/blob/6b553e8fbd683fd088d6b6572708275c7a01dbef/crates/refeff-core/src/genfmt/trace.rs#L3956-L3984).
Later contour points cannot affect that prefix in the pinned implementation.
ReFEFF evaluates [each energy independently](https://github.com/Ameyanagi/refeff/blob/6b553e8fbd683fd088d6b6572708275c7a01dbef/crates/refeff-core/src/genfmt/trace.rs#L850-L973)
and [unwraps phase in increasing index order](https://github.com/Ameyanagi/refeff/blob/6b553e8fbd683fd088d6b6572708275c7a01dbef/crates/refeff-core/src/genfmt/trace.rs#L4140-L4170).
The regression test in the adapter compares sampled values with the full
energy loop, both with and without linear polarization.

`cache_bytes` bounds retained numerical snapshots, not total process memory.
Immutable phase tensors, catalogues, representative tables and transient results
also consume memory. `max_contexts`, `max_total_paths`, catalogue limits, and
`workers` bound these other work dimensions. The calculator checks cancellation
during setup, for each absorber, before changed path calculations and before
returning a cached sum. A single typed kernel cannot be interrupted mid-call.
Per-absorber timeouts also apply. `EvolutionSession` batches independent children
in unchanged RNG order, limiting a transient batch to 32 candidates and roughly
one million χ samples (or one larger candidate). Its crossover, selection and
hypermutation policy remains distinct from Metropolis cooling.

Include preparation when reporting end-to-end RMC performance.

<a id="curve-reuse-and-gradient-fits-in-the-unreleased-build"></a>

### Curve reuse and gradient fits in 0.3.0

The [prepared calculator](../crates/rexafs/src/xafs/rmc/accelerated.rs)
now clears a full curve index before the next worker group, even within
one batch. This lets later groups share newly computed curves. The reset
keeps the allocated index storage and all spectra still owned by snapshots.
The exact matching rules and the order of the path sum stay the same.

During an energy scan, [exact prepared paths](../crates/rexafs/src/xafs/rmc/prepared.rs)
use linear interpolation between native FF2X output samples spaced
0.05 Å⁻¹ apart. The [calibration](../crates/rexafs/src/xafs/rmc/calibration.rs)
keeps the two requested endpoints and every interior native sample when
this uses fewer points. The interpolation weights depend only on the wave
numbers, so the calculator can sum paths, absorbers and mixture components
first and interpolate the result once. This reduces temporary curve storage.
It preserves the support checks, path limits and weights. Rounding can
change the order of nearly tied candidates. A shift change always requires
a full evaluation on its own grid before the session retains it.

During a [gradient check](../crates/rexafs/src/xafs/rmc/session/gradient/starts.rs)
with one dataset, one structure and no saved path snapshots, the
calculator samples the retained shift and the search grid in the same
pass over the absorbers. The retained shift uses its original wave numbers
directly. Other configurations evaluate the scan separately. When the
shift stays fixed, the calculation at the retained shift already supplies
the full score for the trial coordinates.

The optional [gradient fit](rmc-gradient.md) requires exact prepared scattering
and unpolarized data. With [energy refinement](rmc-gradient.md#refine-the-energy-shift),
a change in ΔE₀ requires fresh tables on the new theoretical grid before
the next pass. Independent starts at the same reference share
[radial tables](../crates/rexafs/src/xafs/rmc/accelerated/radial.rs) and
[derivatives](../crates/rexafs/src/xafs/rmc/session/gradient/starts.rs).
New fits add three-leg derivatives to the two-leg model used in 0.2.18.
Each further pass recomputes the selected multiple-scattering derivatives
at its starting structure. Every candidate that reaches a full check uses
all active paths within the configured half-length and leg limits, including
four-leg paths by default.

The [derivative calculation](../crates/rexafs/src/xafs/rmc/accelerated/multiple.rs)
can share evaluations of small coordinate displacements across equivalent
paths. For paths with four or more legs, the [adapter](../crates/rexafs/src/xafs/rmc/prepared.rs)
groups probe coordinates in steps of 2⁻⁴³ bohr (about 6 × 10⁻¹⁴ Å) to
absorb roundoff from periodic translations. It evaluates the first geometry
in each group without rounding. This grouping applies only to derivatives.
The full score and radius test use the original geometry of each path.

Use **Top 95%** to reduce derivative work when **All** is expensive. The
[ranking](../crates/rexafs/src/xafs/rmc/accelerated/multiple/importance.rs)
can read individual spectra from a snapshot matching the absorber, atomic
coordinates and theory grid. Otherwise it calculates the needed path spectra again,
so a small cache may reduce the savings. The ranking estimates distance
sensitivity and can miss angular effects. Compare against **All** on the
same inputs to assess the effect on your fit.

### Transition storage in 0.2.18

For each new path, the [prepared adapter](../crates/rexafs/src/xafs/rmc/prepared.rs)
builds a temporary transition matrix. Two of its axes index the magnetic
quantum number `m`. ReFEFF [orders the path channels](https://github.com/Ameyanagi/refeff/blob/6b553e8fbd683fd088d6b6572708275c7a01dbef/crates/refeff-core/src/genfmt/lambda.rs#L42-L56)
so that [the final contraction](https://github.com/Ameyanagi/refeff/blob/6b553e8fbd683fd088d6b6572708275c7a01dbef/crates/refeff-core/src/genfmt/trace.rs#L506-L514)
reads only the initial group. For this group, the absolute value of `m`
cannot exceed either the initial angular momentum limit or the range of
the [path rotations](https://github.com/Ameyanagi/refeff/blob/6b553e8fbd683fd088d6b6572708275c7a01dbef/crates/refeff-core/src/genfmt/path.rs#L98-L116).
reXAFS uses the smaller limit for storage and keeps the original channel
order, angular momentum and spin settings.

At the Cu K edge this reduces each axis from nine entries to three. With
eight transition indices on each side and 16 bytes per complex number,
the matrix occupies 9 KiB per spin instead of 81 KiB. This is temporary
storage for one calculation. See the [worker measurements](validation/2026-12-28-gradient/README.md)
for the memory use of a whole fit.

The same change avoids requesting nonexistent rotations for some
unpolarized M₄ and M₅ paths. For a four-leg gold example, ReFEFF 0.6.0
supplies rotations through `|m| = 2` and its default transition builder
requests `|m| = 3`. The adapter test
`compact_transition_matrices_match_refeff_centered_slice` uses ReFEFF's
rotation kernel to build a wider reference for that case. It compares
the retained matrix entries and the final amplitude and phase bit for bit
on two- and four-leg paths at K, L₃, M₄ and M₅, with and without linear
polarization. This tests the prepared adapter, with one active spin.

## Validation and reproducible timing

The [ReFEFF 0.5.0 release comparison](validation/2026-12-28-refeff/README.md)
reports setup and search times, CPU time and memory use. It checks all
10,000 copper attempts, the calculator identity and recovery from disk.

[`rmc_path_benchmark.rs`](../crates/rexafs/examples/rmc_path_benchmark.rs) constructs
a 48-atom, 2×2×2 Cu₂O cell, selects a Cu absorber, displaces one neighboring O,
and writes raw spectra, options, timings and error metrics to a new JSON file.
It times setup and updates separately, and compares the frozen basis to direct
typed paths and the pinned-potential pipeline. This benchmark uses no experimental
data and does not measure original EVAX.
[`rmc_transform_benchmark.rs`](../crates/rexafs/examples/rmc_transform_benchmark.rs)
separately measures prepared direct/FFT local maps and controlled moment sums,
with raw errors and setup costs. Its explicit 1e−6 phasor tolerance is a benchmark
choice, not the default 1e−10.

```sh
CARGO_TARGET_DIR=/Users/ryuichi/dev/rexafs/target cargo run --release --locked \
  -p rexafs --features refeff-runner --example rmc_path_benchmark -- NEW_RESULT.json
```

[`rmc_paths.rs`](../crates/rexafs/tests/rmc_paths.rs) checks finite/periodic
identities, paths entering the radius, central revisits, polarized single
scattering, multiple scattering, cache invalidation, fallbacks and moment/direct
report transitions. The prepared module also checks Cu₂O path-family membership
and explicit records against the ReFEFF pipeline.
`path_reports` attaches stable atom/image membership, reference-family labels,
k-weighted importance norms and optional direct-path accuracy to active paths.
These norms describe contributions to the full spectrum. **Top 95%** uses
a separate distance-sensitivity estimate for derivatives only.
`transform_path_fourier` returns complex R and real filtered-q
contributions; `LocalSpectrumTransform::transform` accepts k-weighted path arrays.
Complex contributions add, while their magnitudes do not. Numerical agreement is a
software check; it does not establish physical model adequacy or uniqueness.

## Optimizer, fitting and analysis additions

`SessionSettings` now supports per-element scales/selection weights, fixed group
translations or simultaneous displacements, predetermined cooling, and optional
score/stagnation/acceptance stopping rules. All proposal distributions remain
symmetric in coordinates. Cooling changes the numerical tolerance and is an
optimization policy, not equilibrium sampling at a physical temperature. The
attempt index and diagnostic state are checkpointed; errors commit no move or RNG
state. Default settings preserve the original random-draw sequence.

[`calibrate_dataset`](../crates/rexafs/src/xafs/rmc/calibration.rs) keeps geometry
and mixture fractions fixed. It scans an explicit ΔE₀ grid and solves the
bounded S₀² optimum at each energy. By default, one batch covers the union
of all requested theoretical k points. Exact prepared paths can use fewer
[interpolation knots](#curve-reuse-and-gradient-fits-in-030)
through `ExafsCalculator::calibration_grid`. The result includes the full
candidate trace and calculator identity. `fit_report` reports χ RMSE and a
noise-scaled, k-weighted normalized residual separately from the chosen objective.
These are numerical measures, not reduced chi-square or confidence intervals.

`Objective::LocalSpectrum` adds weighted masks and direct/FFT Morlet or Gaussian
STFT maps. FFT mode requires uniform k with grid-aligned centers; automatic mode
falls back to direct evaluation for irregular/off-grid data. Zero padding prevents
circular wraparound. Both modes use the same trapezoidal quadrature and
unit-norm discrete kernels; tests compare boundary values and masks. The existing
`Objective::Wavelet` convention remains available unchanged.

Structural APIs report unwrapped arithmetic mean-square displacements, their
tensor and optional translation removal; explicit path legs/angles; path-length
histograms; and periodic bond-angle distributions. Optional MSD and path-histogram
restraints are declared priors in objective units. They do not implement EVAX's
median-based historical MSD statistic, INVERT, or a calibrated force field.

Deferred GULP, one-dimensional path refinement, experimental phase/amplitude
overrides and other deferred workflows remain outside this implementation.

## Initialization and trajectory workflows

`seeded_disorder` copies a configuration and adds independent Cartesian uniform
noise with a recorded ChaCha8 seed. It is initialization, not thermal disorder.
`seeded_substitution` selects an exact number of host sites without replacement;
prepare new fixed references and absorber selections after changing chemistry.
`suggested_supercell_repeats` uses interplanar spacings, including triclinic cells.
A repeat-size recommendation is a geometric starting point, not a convergence
claim. `estimate_catalogue_resources` counts actual geometric paths without running
ReFEFF and reports numerical spectrum payload separately from total RAM.

`stream_xyz_spectra` reads one conventional XYZ frame at a time with fixed cell,
species order, mixture fractions and experimental settings. It emits evaluated
states to a callback, supports early completion, and rejects truncated frames,
changed topology, excessively long lines or constraint violations. Extended-XYZ
cell metadata is not interpreted. Coordinates written by `to_xyz` have decimal
rounding; the JSON checkpoint retains the exact state for restart.

## Runnable Rust example

[`rmc_prepared.rs`](../crates/rexafs/examples/rmc_prepared.rs) exercises the APIs
without external data. Its Cu dimer data are synthetic and its calibration uses
the independently known generating geometry. It writes calibration provenance,
optimizer settings, a checkpoint, structural/path reports, a local Fourier map
and streamed trajectory scores to a new directory.

```sh
cargo run --release --locked -p rexafs --features refeff-runner \
  --example rmc_prepared -- NEW_DEMO_DIRECTORY
```

A minimal prepared calculator uses explicit unscreened path settings:

```rust,ignore
let options = RefeffOptions { path_criteria: [0., 0.], ..Default::default() };
let acceleration = AccelerationSettings {
    catalogue: PathCatalogueSettings { displacement: 0.4, ..Default::default() },
    workers: 4,
    ..Default::default() // Exact affected-path updates; no frozen-basis approximation.
};
let mut calculator = PreparedRefeffCalculator::new(options, references, acceleration)?;
let mut session = RmcSession::new(&problem, &settings, &mut calculator)?;
session.run(&mut calculator)?;
```

Use [`rmc_cu2o.rs`](../crates/rexafs/examples/rmc_cu2o.rs) commands `run-prepared`
and `check-prepared` for a local experimental job. The JSON job must explicitly
choose zero path criteria; archived screened calculations are not overwritten.
See the [work record](rmc-implementation-progress.md) for measured validation,
including approximation settings that failed the accuracy target.

## Residual-trend monitoring (0.2.10)

`residual_trend` compares successive nonoverlapping windows of current and best
objective records. Defaults use 500 attempts per window, three stable windows,
a preceding mean baseline and at least 3,000 total attempts. A plateau requires
both best-score improvement ≤1e−5 + 0.005|previous best| and mean-score change
≤1e−5 + 0.01|previous mean| in each recent window. These are explicit numerical
criteria, not statistical convergence or structural uniqueness tests. Missing or
short histories report `InsufficientHistory`; changing scores report `StillChanging`.
A stable but poor local fit can report `ResidualPlateau` and still need model or
optimizer changes. This helper is observational and never stops a session itself.

The Cu₂O example writes `convergence.json`. Its `resume-prepared` command extends
an exact saved chain into a new directory, preserving RNG and original geometry
references; it records prior attempts separately from the new invocation's timing.
Plots now label the attempted-move count instead of claiming a “final fit.”

## Follow-up search and basis APIs

See [hybrid search, adaptive stages and population caching](rmc-search-upgrade.md)
for acceptance feedback, immutable trained basis stages, explicit rescoring,
first-shell fitter integration and the measured population-cache comparison.

## Experimental adaptive audits (0.2.10)

Adaptive training is disabled by default. It is a research option, with no
established overall speedup in the [Cu₂O qualification](rmc-cu2o-adaptive-qualification.md).
Keep exact caching for routine refinement; audit and verify exact final spectra
when explicitly evaluating adaptive mode.

[`AdaptiveBasisController`](../crates/rexafs/src/xafs/rmc/adaptive_control.rs)
adds periodic exact checks in the actual dataset objectives, error-triggered
retraining, transactional optimizer rescoring and exact fallback. Prepared
electronic contexts and catalogues are shared across stages. See the
[audit guide](rmc-adaptive-audits.md) for numerical tolerances, checkpoint
semantics, costs, limitations and a runnable Rust example.
