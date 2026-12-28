---
title: "RMC structure refinement"
description: "Fit atomic coordinates, inspect the spectrum and continue with reverse Monte Carlo or a population search."
audience: user
---

In **rexafs 0.2.18**, choose **Fit → Method → RMC** to fit the positions of
atoms in a structure. Start with a processed spectrum and a periodic model.
For a first try, select **Open Cu example**, then choose **Cu · Copper** in
**1 · Structure**.

| What do you want to do? | Choose in **3 · Fit settings** |
|---|---|
| Check the spectrum before moving any atoms | **Preview initial fit** |
| Improve the starting coordinates quickly | **RMC** and [**Gradient fit**](#try-a-gradient-fit) |
| Explore random moves from the input | **RMC** and **Run RMC →** |
| Compare a population of structures | [**Genetic / EA** or **Hybrid EA–RMC**](#genetic-and-hybrid-search) |

Reverse Monte Carlo (RMC) proposes random moves and checks their spectra
and structural constraints. A gradient fit can move many atoms at once.
Both methods report the same full objective for the selected data and
settings. Lower scores mean a better fit under those assumptions. Many
structures can explain one spectrum.

The desktop uses one processed spectrum and one starting structure.
The [Rust API](/api/rust/rexafs/xafs/rmc/index.html) also supports
weighted structures and joint datasets. Python and TypeScript expose
spectrum processing. Atomic refinement runs in the desktop app or Rust.

## Try a gradient fit

1. Choose **Use structure →** and check the atom count in **2 · Supercell**.
   In **3 · Fit settings**, check the absorber, edge, fit ranges, constraints
   and calibration. Keep **ΔE₀** fixed and use unpolarized scattering.
2. Select **RMC**, **Gradient starts → 1** and **Refinement passes → Off**.
   Choose **Gradient fit**. The app checks the proposed coordinates against
   all configured paths and penalties before it keeps an improvement.
3. In **4 · Results**, compare the experimental and fitted curves.
   The gradient fit ends before the first Monte Carlo move. **Start RMC →**
   continues from the retained structure. **Run RMC →** in **Fit settings**
   begins a separate fit from the input.

For more refinement before RMC, select **4** or **32** additional passes
and run the gradient fit again. Each pass updates the scattering estimate
at the latest improvement, tries up to 64 steps and checks the full score.
The fit stops at the target, at the limit, or when a pass fails to improve
the score. Increasing the limit can fit measurement noise. Compare the
prediction with an independent scan and check the pair distances.

For the [measured copper example](https://github.com/Ameyanagi/rexafs/blob/v0.2.18/doc/validation/2026-12-28-gradient/README.md#how-many-passes-should-i-try),
one start with four passes gave a lower score in less time than eight
starts without extra passes on all six seeds. This comparison used one
spectrum. A different structure can benefit from exploring more starts.

[![Measured copper data, the input model and the retained fit after four passes](/screenshots/0.2.18/refined-results.png)](/screenshots/0.2.18/refined-results.png)

*Packaged 0.2.18 development build on Apple Silicon. The measured 150 K
copper foil example uses 256 sites. The checked score fell from 3.333 to
0.0612 after one start and to 0.0389 after four extra passes. This is a
workflow example. The run has no Monte Carlo history yet.*

Choose **8** or **32** starts to try different starting positions. Additional
passes refine only the best accepted start. The variation between these
starts measures sensitivity to initialization. For measurement uncertainty
use [independent scans](https://github.com/Ameyanagi/rexafs/blob/v0.2.18/doc/rmc-gradient.md#estimate-variability-from-repeated-data).
The export includes the start and pass history in `gradient-fit.json`.
See the [gradient guide](https://github.com/Ameyanagi/rexafs/blob/v0.2.18/doc/rmc-gradient.md)
for the approximation, bounds and stopping rules.

## Prepare the spectrum and structure

1. Import the measurement and inspect its normalization and background
   (AUTOBK) result in **Process**. The RMC input captures the processed spectrum and its preprocessing
   information, including AUTOBK Rbkg. It does not rerun AUTOBK for each move.
2. Select **RMC**, choose a fully occupied periodic structure and press
   **Use structure**. Resolve mixed or partial occupancy before refinement.
3. In **Supercell**, edit repeat counts and inspect the live preview. **Use
   suggested size** accounts for cluster radius and the allowed displacement.
   Larger cells cost more to calculate. Invalid edits preserve the last valid
   preview and block a new run; preview updates do not calculate scattering.
4. Check absorber, edge, cluster/path radii, maximum path legs and constraints.
   Blank absorber indices use all atoms of the selected element. Fixed atom
   indices are zero based. Pair minimum distances accept entries such as
   `Cu-O=1.5, Cu-Cu=2.0`, in Å.
5. In **Fit settings**, inspect calibration, k/R ranges, k weight and the
   attempt budget. Select **Preview initial fit** and compare its curves with
   experiment before choosing **Run RMC**.

New jobs start with 10,000 attempts, automatic moves beginning at 0.05 Å,
numerical Metropolis tolerance 0.001, a 0.2 Å displacement envelope, 1 Å global
minimum distance and atom 0 as an anchor. These are editable starting values,
not a physical model or a convergence guarantee. S₀² stays fixed during RMC;
ΔE₀ can remain fixed or be refined periodically. Calibrate both for the sample.
The Metropolis tolerance controls acceptance of worse trial scores; it is not a
measured thermodynamic temperature. Older saved runs retain their settings.

The signed-release example below uses public room-temperature Cu data,
32 periodic Cu sites, k = 2–12 Å⁻¹ and R = 1.5–3.5 Å. Auto resolves to ten
workers on the capture machine. Its short run tests the workflow; it does not
establish a calibrated structure.

## Fit ranges and the background

The upper right of each RMC page shows the next available action.
**Preview initial fit** checks the input. **Gradient fit** can move atoms.
Inspect the result before you continue or run the full search at once.

New jobs copy the Process › Transform windows, widths and forward sampling as well as k bounds
and weight. Explicit Back FT R bounds are used; otherwise the starting R range
is Rbkg + 0.15 Å to max(4 Å, Rbkg + 1.15 Å). **Use spectrum ranges** copies these
settings again after processing edits. It does not retarget a saved run. ReFEFF
coverage expands for the fit window and ΔE₀, up to the adapter's 30 Å⁻¹ limit,
with actual returned support checked. Missing theory is rejected rather than
extrapolated. The [workflow guide](https://github.com/Ameyanagi/rexafs/blob/v0.2.18/doc/rmc-desktop-workflow.md)
explains these settings.

The default objective minimizes the normalized sum of squared **real and
imaginary R-space residuals**, using the same Fourier mapping as native path
fitting. The magnitude plot is a diagnostic; matching magnitude alone is not
the objective. Configured structural penalties are added separately.

Starting k limits follow the spectrum's Process › Transform settings within valid measured
and calculator support, including the window. Without an explicit Back FT lower
bound, R minimum starts **0.15 Å above the saved AUTOBK Rbkg**. The desktop
rejects R minimum below Rbkg, where background removal can produce artifacts.
**Use spectrum ranges** reapplies the suggested
ranges without changing S₀² or ΔE₀. One integer k weight from 0 through 3 is
supported; automatic noise estimation and multiple k weights are not connected.

The desktop uses **ReFEFF 0.6.0**. With fixed reference electronic
potentials, the worker can reuse an unchanged path even after another atom
moves. In 0.2.18 the gradient uses single scattering from every shell
inside the effective radius. The final check includes all configured paths,
including multiple scattering through four legs when selected. The [method and limitations](https://github.com/Ameyanagi/rexafs/blob/v0.2.18/doc/rmc-gradient.md#how-a-move-is-calculated)
explain which quantities stay fixed. Experimental adaptive scattering is
available separately in Rust.

The desktop allocates a prepared context for every selected absorbing site,
edge and setting. This removes the previous 128-context default limit for larger
cells without discarding absorbers. Independent path-count and memory-related
limits still apply, and larger cells cost more.

New runs also share electronic preparation for identical local inputs after
deterministic ordering of the scatterer rows. All absorbing sites
and their explicit paths are retained. **Run details** shows calculated and shared
electronic contexts. Sorting can change numerical summation and the representative
atom for a potential when nearest sites tie. Old checkpoints retain their original
ordering; restarting a new job opts into the improved preparation. See the
[startup profiling method](https://github.com/Ameyanagi/rexafs/blob/v0.2.18/doc/rmc-startup-profiling.md)
for reproducible timing and numerical-agreement checks.


<span id="cpu-workers-in-the-source-checkout"></span>

## CPU workers

**Fit settings → CPU workers** starts at **Auto** for
new jobs, using available logical CPUs up to 64. Enter a count from 1 to 64 to
override it, or clear the field to restore Auto. Independent absorbers run first.
**Advanced settings → Parallel paths**, enabled for new jobs, uses spare workers
for paths within an absorber. Both levels share one thread pool.

Older projects keep their existing scheduling. **Run details** shows the captured
worker count; saved jobs resume with that count. Changing the form affects a new
run. More workers may use more temporary memory and are not always faster.

<span id="energy-refinement-in-the-source-checkout"></span>

[![Saved RMC cache details showing 32 snapshots, 320 hits, 32 cold misses and no repeat misses](/screenshots/0.2.12/rmc-run-details.jpg)](/screenshots/0.2.12/rmc-run-details.jpg)

*Signed 0.2.12 release: all 32 absorber snapshots were retained, with no repeated
misses or evictions. One electronic preparation was shared with 31 other contexts.
The ten-attempt check used ten workers; its timings are not a performance benchmark.*

## Energy refinement

For ordinary RMC, choose **Fit settings → ΔE₀ → Refine** to update
the theoretical energy shift while keeping S₀² fixed. **Fixed** remains the default,
including for older projects. Use **Fixed** for gradient fitting and population
searches. Set S₀² from an appropriate reference calibration.

A new run searches the starting shift before moving atoms. Further local searches
run every 250 attempts by default. Change the interval and energy bounds under
**Advanced → Energy refinement**. The default bounds are −15 to +15 eV.
When first applying a spectrum's settings, the desktop narrows untouched
defaults if needed to keep the whole window within the calculator's
0–30 Å⁻¹ range. If you edit the bounds later, include the Fourier taper
when checking coverage. The initial search uses 0.5 eV spacing and local
searches use ±1 eV at 0.1 eV spacing. Grid spacing sets the numerical
resolution of the search. Only a full-objective improvement is accepted.

Results show ΔE₀ for the best structure and warn when it reaches a bound. Saved
runs keep each structure's matching shift; exports include these values in
`fit-parameters.json` and the report. Experimental energy alignment and spectrum
preprocessing stay unchanged. This is alternating structural/energy optimization;
a small residual alone does not establish a unique structure.

<span id="calibration-and-local-refinement-in-the-source-checkout"></span>

## Calibration and local refinement

New jobs offer **Auto moves** (starting at 0.05 Å) and **Fixed moves**. Auto adjusts
the width during the early part of the original budget and cools the numerical
tolerance to zero. Existing saved runs keep their settings.

**Estimate calibration…** previews amplitude S₀² and theoretical energy shift
ΔE₀ using the starting structure. Review the bounds and choose **Use calibration**
explicitly; changes to the inputs require a new estimate. A suitable experimental
reference is needed to interpret these correlated parameters physically.

After pausing or finishing, choose **Refine best…** to try local coordinate
improvements. This uses numerical gradients, with full scattering verification
and the original constraints. It preserves the RMC checkpoint. **Refinement**
compares the previous and refined spectra; **Export result…** includes both,
refined XYZ coordinates and a separate JSON audit. A smaller residual does not
establish a unique structure. Local refinement uses numerical derivatives.

## Read the live results

Results show experiment, initial calculation and best calculation in k space,
R magnitude, R real and R imaginary. The best coordinates and curves describe
the same saved state. The current state can be worse than the best because the
Metropolis rule can accept uphill moves. **Hide initial** changes the display
scale without changing the objective.

The statistics separate best score, improvement, acceptance, hard-constraint
rejections and residual diagnosis. During preparation the run bar reports
the current stage, including gradient starts and passes when enabled.
**Run details** includes timing, cache statistics, the calculator version
and saved-input provenance. One long calculation can delay an update or pause.

After a gradient fit, the gradient score records the result before the
first RMC attempt. **Best objective** can fall further as the search runs.
A completed gradient fit by itself has no RMC convergence history.

[![Reopened ten-attempt Cu RMC result with fixed amplitude and energy and convergence not assessed](/screenshots/0.2.12/rmc-results.jpg)](/screenshots/0.2.12/rmc-results.jpg)

*Signed 0.2.12 result reopened from its saved project. This ten-attempt check kept
S₀² = 1 and ΔE₀ = 0 eV fixed. The objective fell from 6.4641 to 5.3341, but amplitude
mismatch remains and convergence is not assessed. It is a software check, not a
calibrated scientific fit. [Capture and input provenance](/licenses/#desktop-0212-release-captures).*

## Pause, save and resume

**Pause** finishes the current move, saves a checkpoint and retains the prepared
calculator for a fast resume. **Stop and save** cancels work and retains the
last complete state. Wait for the paused or stopped status before closing when
the latest state is needed. When a run stops or finishes, messages about the
active run are cleared and the window footer reports the RMC outcome and the
number of completed attempts or generations, replacing any earlier message such
as a path-fit R-factor.

Checkpoints are saved after preparation, approximately every 30 seconds at move
boundaries, and on pause, stop, completion or calculation failure. A sudden exit
can lose moves since the preceding checkpoint. **Recover latest run** opens the
latest recovery file; **Open checkpoint…** selects another. Loading results does
not start calculation automatically. **Resume saved run** restores the saved
inputs, settings and random state and rebuilds the calculator when necessary.

Saving an `.rxs` project embeds the latest complete checkpoint and RMC setup.
Recovery files also remain under `~/.rexafs/rmc/run-*/checkpoint.json`. A project
contains one saved run. Save a separate copy to compare different fits.
For a saved run, set **Cache memory (MiB)** next to **Resume saved run →**
or leave it blank for **Auto**. A change here affects the next start.
Cancelling preparation before a new search begins preserves the previous
result.

When the budget is complete, enter **Additional attempts** for RMC or
**Additional generations** for population searches. Select **Continue
optimization →**. Resuming preserves the accepted structure or population
and the random sequence. It skips completed gradient fits.

Editing preprocessing, changing the active spectrum or editing a new-run draft
does not alter a saved run. Resume uses its original problem, including its
background settings. An input mismatch is shown above the results. To use new
preprocessing, stop the old worker and prepare a new run.

### Open a project from an earlier version

Check **Run details** to see which calculator produced the curves. A saved
fit from ReFEFF 0.4.0 or 0.5.0 still opens for inspection and export. To
resume its trajectory or use **Refine best…**, save a copy and use the
original build. For example, rexafs 0.2.17 used ReFEFF 0.4.0.

Before starting again, export the earlier fit or save a separate project
copy. Choose **Preview new fit** in **Results**. The app recalculates the
original starting structure with the saved inputs and ReFEFF 0.6.0. A
successful preview replaces the active result. The original checkpoint
on disk stays intact. **Cancel preview** restores the earlier result.
Check the initial spectrum before running the new search. See
[opening an older checkpoint](https://github.com/Ameyanagi/rexafs/blob/v0.2.18/doc/rmc-desktop-workflow.md#opening-an-older-checkpoint).

### Export a result

Pause, stop or finish the run and choose **Export result…**. Open
`REPORT.md` for the fit settings, scores, interpretation and links to the
saved files. See `fit-parameters.json` for applied parameters.
`search-history.csv` lists retained attempts for RMC or generations
for population searches. A gradient fit alone has no Monte Carlo attempts.

## Decide whether to continue

The budget is separate from convergence. The desktop's empirical diagnostic
requires at least **3,000 attempts**, compares nonoverlapping **500-attempt
windows**, and needs **three consecutive passing comparisons**:

- Best-score improvement ≤ `1e-5 + 0.005 × |previous best|`.
- Absolute mean-score change ≤ `1e-5 + 0.01 × |previous mean|`.

The result is **Insufficient history**, **Still changing** or **Residual plateau**.
The recent view shows 2,000 attempts; **All retained attempts** shows the retained
history. A plateau does not stop the run automatically or prove a unique,
physically complete structure. Inspect both spectral components, constraints and
structural distributions, and compare independent seeds when drawing conclusions.

The [workflow and implementation record](https://github.com/Ameyanagi/rexafs/blob/v0.2.18/doc/rmc-desktop-workflow.md)
explains persistence, numerical conventions and software checks. Its short Cu₂O
verification run remained **StillChanging**, not converged. The
[Rust guide](https://github.com/Ameyanagi/rexafs/blob/v0.2.18/doc/rmc.md) covers
Spectrum inputs and the broader RMC and evolutionary APIs.

<span id="new-in-the-0212-release-candidate"></span>

<a id="new-in-0212"></a>

## Search settings and diagnostics

These controls were introduced in 0.2.12. Existing checkpoints keep
their saved settings when you edit the form for a new run.

### Cache memory and large path catalogues

Start with **Fit settings → Cache memory (MiB) → Auto**. The desktop estimates
available physical memory, leaves headroom, and reassesses the scattering-cache
budget every two seconds. Enter a fixed MiB value to override it; clear the field
to restore Auto. One MiB is 1,048,576 bytes. The policy applies to new runs and
cold resumes; a paused worker keeps its current policy. It bounds retained
scattering snapshots, not total application memory. Electronic tables, path
catalogues and temporary worker results need additional memory.

Preparation reports path enumeration, electronic preparation and scattering.
**Run details** shows the budget, estimated snapshot requirement, hits, cold and
repeated misses, evictions and oversized snapshots. Cold misses are normal on
first use. Repeated misses mean previously calculated snapshots must be rebuilt.
The warning clears after a budget increase or 30 seconds without another repeated
miss. If a fixed limit is too small, try Auto or a larger limit when memory allows.
Neither a larger cache nor more workers guarantees faster initialization.

**Catalogue path limit** controls a different resource: the total retained
geometric paths. Auto chooses and saves a capacity once when a new run starts;
older runs retain their historical limit. The core API still defaults to one
million paths. Enter 1–100,000,000 to override the desktop capacity. Increasing
cache memory alone cannot clear a path-limit error.

When enumeration exceeds the guard, **Path limit…** opens the relevant settings.
The reported count is a lower bound found before stopping, not the final number
of paths. Increasing capacity leaves the modeled scattering unchanged. Reducing
path radius, maximum legs or absorbing sites changes the calculation. All
selected absorbers remain explicit; the program does not silently sample them.
The memory fractions and path-size allowance are empirical resource policies,
not allocation guarantees. See the
[policy and implementation](https://github.com/Ameyanagi/rexafs/blob/v0.2.18/doc/rmc-structural-evolution.md#cache-memory-and-responsive-preparation).

[![Genetic and hybrid search choices beside Auto memory and catalogue controls](/screenshots/0.2.12/rmc-search-memory.jpg)](/screenshots/0.2.12/rmc-search-memory.jpg)

*Signed 0.2.12 release, full unedited window. The public Cu example uses automatic
cache memory and catalogue capacity. All three search choices are visible; this
run uses ordinary RMC. [Capture provenance](/licenses/#desktop-0212-release-captures).*

### Structural evolution

Choose **Results → Structural evolution**, an element pair and a view:
**Distributions**, **Distance vs step**, **Coordination**, **Mean distance** or
**Variance**. Initial/current/best overlays share the same bins. The heatmap
records actual completed attempts or generations; blank gaps are unsampled,
with no interpolation. Steps are optimization progress, not physical time.

Before a new run, **Structural tracking** sets the radial interval and bins.
Defaults are [0, 8) Å, 160 bins, every 100 RMC attempts and at most 256 history
samples. Population searches sample each generation; completion and checkpoint
boundaries can add samples. A bounded background worker can skip intermediate
updates, and the view reports skipped and removed samples. Old checkpoints do
not acquire invented historical distributions.

For periodic cells, the displayed dimensionless pair distribution is
$g_{AB,i}=H_{AB,i}/(\rho_B V_i)$. Here $H_{AB,i}$ is the number of B neighbors per
selected A absorber in bin $i$, $\rho_B=N_B/V_{\mathrm{cell}}$ is the full-cell
species density in Å⁻³, and $V_i=4\pi(r_{i+1}^3-r_i^3)/3$ is the shell volume
in Å³. This uses center, density and shell normalization; see the
[GROMACS normalization reference](https://manual.gromacs.org/current/onlinehelp/gmx-rdf.html).
rexafs uses full-cell density, excludes the central self image, includes other
periodic images and applies no finite-N correction. Finite clusters have no
assumed bulk density and show **Neighbors per absorber per bin** instead.

Coordination sums raw neighbors over the chosen interval. Mean distance is in Å
and population variance in Å²; empty intervals have no mean or variance.
Select a shell-specific interval before interpreting these as first-shell
quantities. Radii above half the smallest cell-plane spacing repeat cell
correlations; finite-cluster boundaries reduce neighbor counts. These histories
are not an equilibrium ensemble, a uniqueness test or an uncertainty estimate.
The [analysis implementation](https://github.com/Ameyanagi/rexafs/blob/v0.2.18/crates/rexafs/src/xafs/rmc/analysis.rs)
defines the counting conventions.

[![Initial, current and best normalized Cu–Cu pair distributions from the periodic Cu example](/screenshots/0.2.12/structural-overlays.jpg)](/screenshots/0.2.12/structural-overlays.jpg)

[![Cu–Cu distance-versus-attempt heatmap with eleven samples from attempt zero through ten](/screenshots/0.2.12/structural-heatmap.jpg)](/screenshots/0.2.12/structural-heatmap.jpg)

[![Cu–Cu distance variance in square angstroms over ten RMC attempts](/screenshots/0.2.12/structural-variance.jpg)](/screenshots/0.2.12/structural-variance.jpg)

*Full unedited signed 0.2.12 windows, reopened from the same ten-attempt Cu run.
The [0, 3.5) Å interval has 70 bins and is sampled every attempt. Initial fcc Cu
has 12 neighbors at 2.55646 Å; periodic curves use full-cell density and shell
normalization. All eleven samples were retained. The variance describes the
selected distances in Å², not fit uncertainty. These plots do not establish
experimental agreement or convergence.*

**Export result…** includes `structural-evolution.json`, `structural-curves.csv`
and `structural-history.csv`, with pair identities, actual steps, bounds and
units. These retain histograms and moments, not every historical coordinate set.

### Genetic and hybrid search

**Fit settings → Search method** offers **RMC**, **Genetic / EA** and
**Hybrid EA–RMC**. The evolutionary algorithm (EA) uses selection, atom-wise
crossover, mutation and elite survivors. Start with 12 individuals, 50 generations
and two elites. Pure genetic search has no local Metropolis attempts; hybrid
starts with one per nonelite child. These are editable rexafs defaults.

Both population modes require fixed ΔE₀. If you previously selected
**Refine**, choose **Fixed** before starting. The app preserves your
calibration when switching methods. Large populations and local search
budgets can increase the time and memory needed per generation.

With unpolarized data you can turn **Use gradients** on. Try **8** starts
and select **Run EA with gradients →** or **Run hybrid with gradients →**.
The app checks the starts and uses the best improvements to fill the
population. If slots remain, it uses the input and mutations of it.
This starts from the original input even if you just inspected a
standalone gradient fit.

After the first generation is prepared, a new best structure gets another
gradient proposal. Each generation still uses mutations and crossover.
Hybrid mode adds local RMC moves. See the
[population workflow](https://github.com/Ameyanagi/rexafs/blob/v0.2.18/doc/rmc-gradient.md#start-a-genetic-search-with-gradient-fits)
for the exact generation rules and the
[measured comparison](https://github.com/Ameyanagi/rexafs/blob/v0.2.18/doc/validation/2026-12-28-gradient/README.md#which-search-gave-the-lowest-score)
for a copper test at equal elapsed time.

[![The copper hybrid search with eight gradient starts and an eight-member population](/screenshots/0.2.18/hybrid-settings.png)](/screenshots/0.2.18/hybrid-settings.png)

*Packaged 0.2.18 development build. This example uses three generations
to demonstrate the workflow. Increase the budget only after inspecting the
initial population and the improvement at each generation.*

Pause completes a generation. Stop preserves the last committed population.
Checkpoints retain all individuals and the random state. The convergence view
compares population mean and best objective; the single-chain plateau diagnostic
does not apply. Structural Current and Best both show the best member of the
current elitist population, not averaged coordinates. The Initial curve remains
the input structure. See the
[search description and implementation](https://github.com/Ameyanagi/rexafs/blob/v0.2.18/doc/rmc-structural-evolution.md#genetic-and-hybrid-search).
