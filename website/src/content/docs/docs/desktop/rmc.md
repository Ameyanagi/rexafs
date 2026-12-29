---
title: "RMC structure refinement"
description: "Fit atomic coordinates, inspect the spectrum and continue with reverse Monte Carlo or a population search."
audience: user
---

In **rexafs 0.3.0**, choose **Fit → Method → RMC** to fit the positions of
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
   In **3 · Fit settings**, select **RMC** and use unpolarized scattering.
   Check the absorber, edge, fit ranges, constraints and calibration.
2. For a first fit, keep the new desktop defaults of **Gradient paths → Single + double**,
   **Gradient starts → 1**, **Structure passes → 4** and **ΔE₀ → Refine**.
   If you know the theoretical energy shift, enter it in **Fit ΔE₀ (eV)**
   and choose [**Fixed**](#energy-refinement).
3. Choose **Gradient fit**. In **4 · Results**, compare the measured spectrum
   with the best calculation. Each proposed structure must satisfy the
   constraints and lower the full score, including structural penalties,
   before the app keeps it.
4. You can [export this fit](#export-a-result) with zero Monte Carlo attempts.
   To explore random moves from the retained structure and shift, choose
   **Start RMC →** in **Fit plots**. **Run RMC →** in **Fit settings** starts
   a new run from the input structure.

### Follow the full checks

The measured Fourier magnitude appears first. Check 0 scores the starting
structure after any initial energy calibration. The run bar then counts
**Derivatives** (how the signal changes as atoms move), **Trial moves**
using that estimate and absorber sites during a **Full check**. Only full
checks add scores to the plot. A shorter retry can add another check in
the same pass. The spectrum and shift stay with the best score even when
the latest score is worse.

[![Live copper fit showing the fall in objective through check 4 and the measured and fitted Fourier magnitudes](/screenshots/0.3.0/desktop-progress.png)](/screenshots/0.3.0/desktop-progress.png)

*In this [development build](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/doc/validation/2026-12-28-path-gradients/README.md#desktop-progress-through-5-å),
the fourth extra pass is calculating derivatives. The 11.29% residual
covers only 4–5 Å. This example held ΔE₀ at 0 eV and predates the separate
[residuals](#check-the-outer-fit) and energy readout in 0.3.0.
[Capture details](/licenses/#desktop-030-captures).*

**Cancel gradient fit** discards the preview and restores the previous
saved result, if any. Before starting RMC, use **Results → Gradient progress**
to review a completed fit, including one reopened from a checkpoint.
The live plot covers all starts. The saved plot shows the selected start
and extra passes, or the first start if none improved the score.
Once Monte Carlo moves begin, use **Convergence** to follow the chain.

### Choose the gradient paths

Use **Gradient paths** to choose which scattering paths guide changes
to the coordinates. Keep the same input, seed and scoring limits when
comparing these choices.

| Choice | How it guides a move |
|---|---|
| **Single + double** | The default uses distances from two-leg paths and adds sensitivity to bond angles through three-leg triangles. |
| **Single** | Use distances alone, as in 0.2.18. Longer paths stay fixed during each approximate search. |
| **Top 95%** | Keep all pairs and select longer paths per absorber to cover 95% of estimated distance sensitivity, including ties. This can miss angular effects. |
| **All** | Use every varying path within the limits. Expect more work per pass, especially for large radii. |

Every full check still scores all configured paths. **Path radius R_eff (Å)**
limits half the total length of a closed path and defaults to 4 Å.
**Maximum path legs** defaults to **4**. Reducing it to **3** removes
four-leg paths even from the score. At **2**, only single scattering is
available, whatever gradient option you choose. See the
[path calculations and limits](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/doc/rmc-gradient.md#choose-the-gradient-paths).

### Choose starts and structure passes

Choose **8** or **32** starts to try different small perturbations of the
same input. Their spread measures sensitivity to initialization. To assess
measurement uncertainty, use [independent scans](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/doc/rmc-gradient.md#estimate-variability-from-repeated-data).

Extra **Structure passes** refine only the best accepted start. Choose **Off**
for a quick fit or allow up to **4** or **32** extra passes. Each pass
updates the scattering estimate and tries up to 64 approximate steps.
The fit stops at the target, at the limit or when a pass fails to improve
the full score. Increasing the limit can fit noise. Check the pair distances
and compare the prediction with another scan.

In a [0.2.18 copper comparison](https://github.com/Ameyanagi/rexafs/blob/v0.2.18/doc/validation/2026-12-28-gradient/README.md#how-many-passes-should-i-try),
one start with four passes gave a lower score in less time than eight
starts without extra passes on all six seeds. This comparison used one
spectrum and the earlier **Single** model.

## Prepare the spectrum and structure

1. Import the measurement and inspect its normalization and background
   (AUTOBK) result in **Process**. The RMC input captures the processed spectrum and its preprocessing
   information, including AUTOBK Rbkg. It does not rerun AUTOBK for each move.
2. Select **RMC**, choose a fully occupied periodic structure and press
   **Use structure**. Resolve mixed or partial occupancy before refinement.
3. In **Supercell**, edit repeat counts and inspect the live preview. **Use
   suggested size** accounts for cluster radius and the allowed displacement.
   Larger cells cost more to calculate. Invalid edits preserve the last valid
   preview and block a new run. Preview updates do not calculate scattering.
4. Check absorber, edge, cluster/path radii, maximum path legs and constraints.
   Blank absorber indices use all atoms of the selected element. Fixed atom
   indices are zero based. Pair minimum distances accept entries such as
   `Cu-O=1.5, Cu-Cu=2.0`, in Å.
5. In **Fit settings**, inspect calibration, k/R ranges, k weight and the
   attempt budget. Select **Preview initial fit** to compare the initial
   curves with experiment. Choose **Start optimization** to continue from
   the preview, or return to **Fit settings** to revise the inputs.

New jobs start with 10,000 attempts, automatic moves beginning at 0.05 Å,
numerical Metropolis tolerance 0.001, a 0.2 Å displacement envelope, 1 Å global
minimum distance and atom 0 as an anchor. These are editable starting values,
so check that the distances and constraints suit your sample. The Metropolis
tolerance controls acceptance of worse trial scores. It has no direct
interpretation as a thermodynamic temperature. Older runs retain their settings.

The signed 0.2.12 example below uses public room-temperature Cu data,
32 periodic Cu sites, k = 2–12 Å⁻¹ and R = 1.5–3.5 Å. Auto resolves to ten
workers on the capture machine. Its short run illustrates the workflow.

## Fit ranges and the background

The upper right of each RMC page shows the next available action.
**Preview initial fit** checks the input. **Gradient fit** can move atoms.
Inspect the result before you continue or run the full search at once.

New jobs copy the spectrum’s **Process → Transform** windows, widths,
sampling, wave number (k) bounds and weight. Choose one integer k weight
from 0 through 3. The desktop uses explicit **Back FT** distance (R) bounds
when available. Otherwise the interval starts **0.15 Å above the saved
AUTOBK background cutoff (Rbkg)** and ends at the larger of 4 Å and
Rbkg + 1.15 Å. R minimum must be at least Rbkg because background removal
can introduce artifacts at shorter distances.

After processing edits, choose **Use spectrum ranges** to copy the settings
again. This preserves S₀², ΔE₀ and any saved run. The desktop extends
theory coverage for the fit window and shift up to 30 Å⁻¹ and rejects
missing values. See the [workflow guide](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/doc/rmc-desktop-workflow.md)
for the limits.

The objective includes the normalized sum of squared **real and imaginary
R-space residuals** and any structural penalties. A match in Fourier
magnitude alone can hide [phase differences](#check-the-outer-fit).

The desktop uses **ReFEFF 0.6.0**. With fixed reference electronic
potentials, the worker can reuse an unchanged path even after another atom
moves. The [method and limitations](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/doc/rmc-gradient.md#how-a-move-is-calculated)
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
[startup profiling method](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/doc/rmc-startup-profiling.md)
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

New desktop RMC fits use **Fit settings → ΔE₀ → Refine**. Enter the
initial theoretical energy shift in **Fit ΔE₀ (eV)**. Choose **Fixed** to
hold a known shift throughout the run. Either choice keeps the amplitude
factor S₀² fixed, so set it from a suitable reference. These controls leave
the measured energy alignment and preprocessing unchanged.

With **Refine**, a new fit searches for a shift on the input structure.
The next checks depend on how you proceed.

- **Gradient fit** holds ΔE₀ steady during approximate moves. Each full
  check, including a shorter retry, searches nearby shifts. The app keeps
  a structure and its matching shift together only if the full score falls.
  This applies even with **Structure passes → Off**.
- **Start RMC →** continues from that pair. **Run RMC →** starts with a
  fresh input calibration. During Monte Carlo sampling, the app checks
  ΔE₀ every 250 attempts by default, including rejected attempts. Change
  **RMC interval (attempts)** in **Advanced settings → Energy refinement**.
- **Genetic / EA** and **Hybrid EA–RMC** automatically use **Fixed**.
  Switching back to **RMC** restores your choice.

Check the bounds in **Advanced settings**. Before a spectrum supplies
its transform settings, new drafts use −15 to +8 eV. On first applying
the spectrum, the app sets untouched bounds within −15 to +15 eV so
the shifted wave numbers stay within 0–30 Å⁻¹, including the Fourier
taper and interpolation margin. Review the bounds again if you edit the
fit window. If the maximum shift requires more low-k coverage, lower
that bound or raise **k min**. The [initial scan](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/doc/rmc-gradient.md#refine-the-energy-shift)
uses 0.5 eV steps, then searches within ±1 eV of the best shift in
0.1 eV steps. Later checks use the local grid. These steps set numerical
resolution. A result at a bound warrants checking your calibration.

**Results** shows the best structure’s shift. The export records the
initial and best shifts, fixed S₀² and refinement settings in
`fit-parameters.json`.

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
and the original constraints. It holds the calibration fixed and leaves
the RMC checkpoint intact. **Refinement** compares the previous and
refined spectra. **Export result…** includes both, the refined coordinates
and a separate `local-refinement.json` record.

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

### Check the outer fit

Use **Fit plots → High R** to check the far end of the fitted interval.
The left plot compares Fourier magnitudes. The right shows the magnitude
of the complex difference. If the peaks look alike but the difference is
large, choose **R real + imaginary** to inspect the phase mismatch.

- **Fit range residual** covers the whole fitted interval.
- **Outer 1 Å residual** covers its last ångström when the interval is
  wider than 1 Å. For a 1.15–5 Å fit, this means 4–5 Å. The outer error
  can rise even as the full-range error falls.
- The **phase share** is the fraction of that outer squared error that
  would disappear if the phases matched while both magnitudes stayed
  fixed. The share is undefined for a perfect match and cannot identify
  the physical cause of a mismatch.

Both [residual percentages](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/crates/rexafs-gui/src/rmc_fitting/range_residual.rs)
divide the sum of squared real and imaginary differences by the measured
power in the same interval and multiply by 100. In `fit-r.csv`, include the
lower endpoint and exclude the upper one. Weak measured signals can make
a ratio noisy or unavailable. The objective separately applies the R window,
normalization and structural penalties.

To extend the fit through 5 Å, set **R max** to 5 Å and review
[**Path radius**](#choose-the-gradient-paths). Increasing the path radius
alone leaves the fit interval unchanged. If many atoms reach **Maximum
displacement (Å)**, check short distances and repeat the fit with other
seeds before relaxing the limit. In a [copper example](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/doc/validation/2026-12-28-path-gradients/README.md#displacement-limits),
larger displacements lowered the objective but worsened agreement at 4–5 Å.

#### Why do similar peaks give a large residual?

In a [150 K copper fit](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/doc/validation/2026-12-28-path-gradients/README.md#energy-shift-and-phase-error),
the fixed shift gave a 23.50% residual at 4–5 Å. The magnitudes accounted
for 4.74 percentage points. The phase difference accounted for the other
18.76. Switch to **R real + imaginary** to see what the magnitude plot
leaves out.

These fits started at +7 eV with one 256-atom cell, a 5.2 Å path radius,
up to four legs in the score and no subsequent Monte Carlo moves.

| Energy setting | Extra passes tried | Best ΔE₀ | 1.15–5 Å | 4–5 Å |
|---|---:|---:|---:|---:|
| Fixed | 4 | +7.0 eV | 4.71% | 23.50% |
| Refine | 4 | +5.0 eV | 2.11% | 9.56% |
| Refine | 8 | +4.9 eV | 1.42% | 6.10% |

The last fit allowed 32 passes. It stopped when pass eight and its
shorter retries failed to improve the score, keeping pass seven.
Check both intervals on your own data. In a separate pair starting at
0 eV, refinement improved the full residual but increased the outer
residual from 8.11% to 8.98%.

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

Saved fits keep their path, pass and energy choices. Projects without a
gradient path choice retain **Single**. Missing extra passes default to
**Off**, and a missing energy refinement choice defaults to **Fixed**.
To try the new defaults, save a copy, select [the 0.3.0 settings](#try-a-gradient-fit)
and start a new fit. Resuming continues the saved calculation.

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
[opening an older checkpoint](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/doc/rmc-desktop-workflow.md#opening-an-older-checkpoint).

### Measure a shell and its bond angles

After pausing or finishing, open **Results → Shell and angles**.
Select the neighbor element. The middle atom in **Cu–O–Cu**, for example,
is the absorbing oxygen, and both neighbors must be copper. Set **Neighbor
cutoff** in Å and choose **Measure shell**. For a first shell, check the
first minimum after the first distance peak. If the app suggests a cutoff
from a gap in the best structure’s histogram, check that it isolates the
neighbors you want.
Only distances strictly below the cutoff count. Changing it leaves the fit
and scattering paths unchanged.

Compare coordination (neighbors per absorber) with the mean distance in Å
and population variance in Å² across all included distances. Each pair of
neighbors contributes one angle at the absorber, grouped in 5° bins.
Root mean square displacement covers all atoms relative to the input after
subtracting their mean translation. The fit applies its displacement limit
to each atom before this subtraction.

[![Cu–Cu–Cu angle distributions and shell measurements for the initial, best and current structures at a 3.1 Å cutoff](/screenshots/0.3.0/shell-angles.png)](/screenshots/0.3.0/shell-angles.png)

*This [development build](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/doc/validation/2026-12-28-structures/README.md#measured-copper-at-150-k)
shows a separate 150 K copper fit over 1.15–4 Å. All three structures
average 12 neighbors per absorber, but their distance variances and
angle distributions differ. [Capture details](/licenses/#desktop-030-captures).*

A single fitted structure cannot separate [thermal motion from static
disorder](https://journals.iucr.org/s/issues/2015/05/00/hf5286/index.html).
The [shell calculation](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/crates/rexafs-gui/src/rmc_fitting/shell.rs)
uses the saved coordinates. Measure again after changing the element or
cutoff. With a current measurement, **Export result…** includes
`shell-summary.csv`, `shell-angles.csv` and `shell-method.json`.

### Save a structure

Pause or finish the run and choose **Results → Structure**. Compare
**Initial** with **Best**, the structure with the lowest objective.
For an RMC chain, **Current** shows where sampling resumes. A separately
refined fit adds **Refined**. Choose a frame and click **Save structure…**.

Keep the default Extended XYZ (`.extxyz`) to preserve the periodic cell,
atom order and Cartesian coordinates in Å. Unwrapped positions can lie
outside the cell. Plain `.xyz` omits the cell. In **ReShiki 0.18.0**, use
**3D Studio → Import** and check the atom count and cell in the inspector.
The general Open command can lead to a drawing instead. See the
[verified copper import](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/doc/validation/2026-12-28-structures/README.md#measured-copper-at-150-k).

### Export a result

Pause, stop or finish the run and choose **Export result…**. Open
`REPORT.md` for the fit settings, scores, interpretation and links to the
saved files. See `fit-parameters.json` for applied parameters.
`search-history.csv` lists retained attempts for RMC or generations
for population searches. A gradient fit alone has no Monte Carlo attempts.
See `gradient-fit.json` for gradient settings, starts and passes when used.
The export includes `initial.extxyz` and `best.extxyz`, plus `current.extxyz`
for a single chain and `refined.extxyz` for a separate local refinement.
Use `checkpoint.json` to resume in the original build.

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

The [workflow and implementation record](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/doc/rmc-desktop-workflow.md)
explains persistence, numerical conventions and software checks. Its short Cu₂O
verification run remained **StillChanging**, not converged. The
[Rust guide](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/doc/rmc.md) covers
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
[policy and implementation](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/doc/rmc-structural-evolution.md#cache-memory-and-responsive-preparation).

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
The [analysis implementation](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/crates/rexafs/src/xafs/rmc/analysis.rs)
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

Both population modes hold ΔE₀ fixed automatically. Check the value in
**Fit ΔE₀ (eV)** before starting. Returning to RMC restores your earlier
energy refinement choice. Large populations and local search
budgets can increase the time and memory needed per generation.

With unpolarized data you can turn **Use gradients** on. Try **8** starts
and select **Run EA with gradients →** or **Run hybrid with gradients →**.
The app checks the starts and uses the best improvements to fill the
population. If slots remain, it uses the input and mutations of it.
This starts from the original input even if you just inspected a
standalone gradient fit.

The same **Gradient paths** choice guides the starting fits and later
proposals from each new best structure. Only a standalone gradient
fit uses **Structure passes**. Each generation still uses mutations and crossover.
Hybrid mode adds local RMC moves. See the
[population workflow](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/doc/rmc-gradient.md#start-a-genetic-search-with-gradient-fits)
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
[search description and implementation](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/doc/rmc-structural-evolution.md#genetic-and-hybrid-search).
