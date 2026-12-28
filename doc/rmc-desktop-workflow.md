# Desktop RMC workflow

## Preview, run and recover a fit

For a first coordinate fit in the **0.3.0 desktop**, choose **RMC** with
unpolarized scattering. In **3 · Fit settings**, select **Gradient fit**.
New fits use **Single + double**, **1** start, up to **4** extra passes
and **ΔE₀ → Refine**. For a quick fit, turn **Structure passes** off.
If you already know the theoretical energy shift, choose **Fixed**.
The [live view](#following-a-gradient-fit) opens automatically.

The default fit uses pair distances and bond angles to propose new atomic
positions. It keeps a proposal only when the full EXAFS score, including
any structural penalties, improves. Keep **Maximum path legs** at **4** to
include four-leg paths in that score. **Path radius R_eff (Å)** limits half
the total length of a closed path and defaults to **4 Å**. Reducing the leg
limit to **3** removes four-leg paths from the score. At **2**, only single
scattering remains.

Use [**Gradient paths**](../crates/rexafs-gui/src/app/shell/rmc.rs) to change
which paths guide the proposed moves while keeping the scoring limits fixed.

| Choice | When to use it |
| --- | --- |
| **Single + double** | Start here. Two-leg paths give distance information. Three-leg paths also respond to changes in bond angles. |
| **Top 95%** | Try this when differentiating all longer paths is too expensive. It keeps all pairs and selects longer paths per absorber until they cover 95% of estimated distance sensitivity, including ties. The estimate can miss angular effects and gives no accuracy guarantee. |
| **All** | Check how the result changes when every varying path within the limits contributes derivatives. Large radii and high leg limits can make this slow. |
| **Single** | Use the low-cost, distance-only proposals from 0.2.18. Higher orders stay fixed during each local search. |

Older [projects](../crates/rexafs-gui/src/rmc_fitting.rs) and
[gradient checkpoints](../crates/rexafs/src/xafs/rmc/session/gradient.rs)
without a path choice retain **Single**. To compare choices, start a new fit
from the same input and seed. Resuming continues the saved run.

Choose **32** under **Structure passes** for a longer search.
Each pass starts from the best checked structure and its matching ΔE₀.
The app stops early when a pass fails to improve the full score. **Results**
shows the original and checked scores. Zero attempts means that no Monte Carlo
moves have run. Choose **Start RMC** only if you want to continue.
**Export result…** includes `gradient-fit.json` with the settings, proposal
counts and outcome. Statistics across starts precede the extra passes.
The [gradient guide](rmc-gradient.md) explains the path counts, trial limits
and full-score checks.

To explore several structures together, select **Genetic / EA** or
**Hybrid EA–RMC** and turn **Use gradients** on. Choose **8** starts for
a first comparison. The [combined search](rmc-gradient.md#start-a-genetic-search-with-gradient-fits)
uses the same **Gradient paths** choice for the starting fits and for
updates from each new best structure.
**Moves per child** sets the number of local RMC attempts
in hybrid mode. **Cancel resume** keeps the previous fit and the requested
number of extra generations. Once the run bar
shows **Stop and save**, the app can save the new progress.

1. Open a processed spectrum and choose **Fit → Method → RMC**. For a first
   run, try **Open Cu example** and select **Cu · Copper** in **1 · Structure**.
   Choose **Use structure →** and check the repeat counts and total atoms in
   **2 · Supercell**. Larger cells introduce more absorbing sites and paths.
2. In **3 · Fit settings**, check the k and R intervals, the absorbing sites and
   the calibration. Leave **Cache memory (MiB)** on **Auto** to adjust the
   budget to available memory. Select **Preview initial fit** to check the
   calculated curves before committing to a long search. **Run RMC →** starts
   both stages if you already know the settings.
3. The run bar shows preparation progress. **Cancel preview** stops this work.
   Once the initial fit is saved, inspect the experiment and calculation in
   **4 · Results**. Identical initial and best curves appear only once.
   **Start optimization** reuses the prepared calculator. Use **3 · Fit
   settings** to change the draft for a new calculation.
4. During optimization, check completed attempts or generations and the rate
   since the latest start or resume. **Pause** saves the current state at a
   step boundary and keeps the calculator ready. **Resume** continues in
   memory. **Stop and save** ends the worker. A completed budget alone cannot
   establish convergence. Inspect the trend and structural diagnostics.

If a cache warning appears, you can keep the fit running. Open **Run details**
and compare **Active path reuse** with **Exact path calculations**. A site
miss means the calculator could not use a saved snapshot for that absorber.
It can still reuse [matching individual paths](rmc-acceleration.md#determinism-and-resources).
To keep a snapshot for every absorber, use the **One snapshot per absorber**
estimate as a starting point if memory permits. The estimate rounds up to
whole MiB and excludes [other application memory](rmc-structural-evolution.md#cache-memory-and-responsive-preparation).
For a saved run, the **last session** heading identifies the cache statistics
recorded in the checkpoint. Changing a limit takes effect on the next start.
The total active time includes earlier sessions and excludes pauses.

To return after closing the app, choose **Open checkpoint…** for a specific
`checkpoint.json` or **Recover latest run** for the latest recovery file.
Both controls are available on every RMC step while idle. The checkpoint
includes the spectrum, model, settings and random sequence. With the original
build, you can resume with no groups open. A project that contains just the
saved RMC run opens directly in **Fit → Results**. To change the scattering
cache before resuming, enter a limit in **Cache memory (MiB)** next to
**Resume saved run →** or clear the field for **Auto**. You can do this
without choosing a structure again.
The [numeric fields](../crates/rexafs-gui/src/widgets/numeric_field.rs)
accept full-width digits such as `２７` and the minus sign `−` used on plots.
Enter the number alone, without the unit or thousands separators. If the
text is invalid, correct it or choose **Restore previous value**. The
resume button becomes available when the displayed settings are valid.
**Run details** describes the last session until the next one starts.

Once a run reaches its limit, enter how many more steps to run in
**Additional attempts** or, for a population search, **Additional generations**.
Choose **Continue optimization →**. The increase must be positive and the
new total must be at most 1,000,000,000. For example, adding two attempts
after two completed attempts gives four in total. The
[continuation logic](../crates/rexafs-gui/src/rmc_fitting.rs) keeps the
saved model, random sequence and cooling schedule.

If the active spectrum differs, **Resume saved run →** still uses the saved
inputs. **Run RMC →** uses the current draft.

Checkpoints are saved after preparation, about every 30 seconds at step
boundaries, on pause and when stopping or finishing. The desktop streams the
JSON to a temporary file and replaces the previous file after flushing and
syncing the new one. Both reading and writing have a 512 MiB limit. A failed
write does not turn unsaved progress into a resumable result. Canceling a cold
resume leaves the saved state available. Canceling a fresh run before the
initial evaluation produces no new checkpoint.

Pause, stop or finish and select **Export result…**. Start with `REPORT.md` for
scores, fit ranges, calibration, trend interpretation and links to the files.
The applied parameters are in `fit-parameters.json`. A separate calibration
preview is included only when its ReFEFF version and original or applied
inputs match the saved run. Older previews may lack a record of the applied inputs.
`search-history.csv` contains the retained portion of the search.

- RMC rows give the attempt number, current, best and trial objective values,
  acceptance and hard-constraint rejection. A blank trial value means no score
  was recorded. Acceptance describes the proposed move. The current and best
  values include any subsequent energy refinement.
- Population rows give the generation, best and mean objective, positional
  diversity in Å and local move counts. A historical record can lack a mean.
  Use the population history to interpret these runs. The single-chain
  residual plateau test applies only to RMC.

The [worker and exporter](../crates/rexafs-gui/src/rmc_fitting.rs) and
[desktop controls](../crates/rexafs-gui/src/app/shell/rmc.rs) implement these
steps. The [Cu desktop checks](validation/2026-12-27-rmc/README.md) cover
recovery and export. The [paired release runs](validation/2026-12-28-rmc/README.md)
measure setup, coordinate moves and memory use on the same example.

### Following a gradient fit

In version 0.3.0, **Gradient fit** opens **4 · Results** immediately.
The experimental Fourier magnitude appears while the app calculates the
input structure. The run bar highlights the current operation. Watch its
counts to see what is happening between changes to the fit plot.

| Operation | What to watch |
| --- | --- |
| **Input spectrum** | The app builds paths and electronic tables, then calculates the absorber spectra. With **Refine**, the app scans, narrows and verifies the initial ΔE₀. Check 0 is the verified starting score. |
| **Derivatives** | The app builds distance tables, ranks paths if requested, and calculates how the signal changes with position. The site count tracks scanning. Several paths can share a derivative, so calculations can continue after the last site is scanned. |
| **Trial moves** | The counter shows proposed moves and how many lowered the estimated loss. The trial limit is a maximum. These moves still need a full check. |
| **Full check** | The app assembles the spectrum for every absorber and includes the configured paths and structural penalties. With **Refine**, the app checks nearby shifts and verifies any change on its own grid. A shorter retry resets the site counter. |

The progress bar applies to the current operation. It appears when the
amount of work or the trial limit is known. Derivative calculations show
a count because their total depends on which geometries can be reused.
Each extra pass can repeat the last three operations. Starts that share
the same derivatives skip the repeated calculation.

The [progress plot](../crates/rexafs-gui/src/app/shell/rmc/gradient_view.rs)
tracks the lowest objective so far. Separate points mark trials that did
not improve it. The vertical axis switches to a logarithmic scale when all
scores are positive and span more than a factor of ten. The spectrum and
R residuals always describe the structure with the best objective.
**Fixed ΔE₀** means every pass holds the input shift constant.
**Refined ΔE₀** shows the shift retained with the best structure.
These values can stay fixed while the latest score changes. A structure
pass can require several checks. The quick approximate steps between
checks do not produce points.

**Fit range residual** covers the whole selected interval.
**Outer 1 Å residual** covers just its last ångström. The two values
can move in opposite directions. The line below the cards explains
how much of the outer error comes from phase differences that the
magnitude plot hides. See the [copper example](validation/2026-12-28-path-gradients/README.md#energy-shift-and-phase-error).

**Cancel gradient fit** discards the preview and restores the last saved
run, if any. After a fit finishes, use **Results → Gradient progress** to
review it, even after opening its checkpoint. With multiple starts, the
saved plot shows the selected start and any extra passes. If none improved
the starting score it shows the first start. The live plot covers all starts.

A finished gradient fit is a complete result. **Fit plots** shows the
fit-range residual and **Run details** indicates that RMC has not started.
The exported report separates gradient work from Monte Carlo attempts.
For optional sampling, choose **Fit plots → Start RMC**. After moves
begin, use **Convergence** to follow the chain.
See the [desktop copper example](validation/2026-12-28-path-gradients/README.md#desktop-progress-through-5-å).

### Inspecting the outer part of the fit

See the [measured Cu comparison](validation/2026-12-28-path-gradients/README.md)
for the effect of adding passes and changing the path radius.

In version 0.3.0, choose **Fit plots → High R** to inspect the
last ångström of the fitted interval. Compare the Fourier magnitudes on
the left and the magnitude of the complex difference on the right. A phase
error can leave the first plot almost unchanged. Use **R real + imaginary**
to see both components. The view includes adjacent context. To fit through
5 Å, set **R max** to 5 Å in the fit settings. **Path radius** instead
limits half the length of a closed scattering path. A longer path cutoff
alone never extends the fitted data window.

The [comparison](../crates/rexafs-gui/src/rmc_fitting/range_residual.rs)
reports 100 times the sum of squared real and imaginary differences divided
by the sum of squared measured real and imaginary components. Use the
`fit-r.csv` rows inside each interval, including its lower endpoint and
excluding its upper one. The second percentage covers the final 1 Å when
the window is wider than 1 Å. Very weak or missing measured power can make
this ratio unavailable or sensitive to noise. This diagnostic uses the same
k window and weight as the plots. The objective separately applies its R
window, normalization and any structural penalties.

For measured and fitted complex values Y and F, the squared error splits
into the squared magnitude difference `(|F| − |Y|)²` and the phase term
`2 |F| |Y| (1 − cos(Δφ))`, where Δφ is their phase difference in radians.
The phase share divides the summed phase term by the total squared error
in the outer interval. It describes what fraction of that error would be
removed by aligning phases at the current magnitudes. It is undefined for
a perfect fit and does not identify the physical cause of the mismatch.

**Maximum displacement (Å)** limits each atom's distance from its own
original position across the entire run. The desktop default is 0.20 Å.
**Starting move size (Å)** sets the initial scale for a single Monte Carlo
proposal and defaults to 0.05 Å. If many atoms reach the limit, inspect
the shortest pair distances and repeat the fit with several seeds before
relaxing it. In the [copper comparison](validation/2026-12-28-path-gradients/README.md#displacement-limits),
larger limits improved the objective but worsened the fit at 4–5 Å.

<a id="measuring-coordination-distances-and-angles-unreleased"></a>

### Measuring coordination, distances and angles in 0.3.0

The [structure walkthrough](validation/2026-12-28-structures/README.md)
checks the exported coordinates against the shell tables.

Pause or finish a fit. Under **Shell and angles**, choose the neighbor
element and enter an upper distance in Å. In a Cu–O–Cu triplet, O is the
absorber. Both neighbors must be Cu. **Measure shell** counts neighbors at
distances below the cutoff for each selected absorber. The suggested cutoff,
when shown, is the midpoint of the first gap of at least two empty bins and
0.15 Å in the best histogram starting at zero. Check the gap against the
structure. The choice does not modify scattering or the fit window.

The [measurement](../crates/rexafs-gui/src/rmc_fitting/shell.rs) averages
coordination over absorbers. Mean and population variance pool included
distances. Each pair of neighbors supplies one angle, binned every 5°
including 180° in the last bin. The root mean square displacement uses all
atoms in input order after removing mean translation. This differs from
the displacement limit, which applies to individual unwrapped coordinates
before removing translation. A large number of sites at the limit warrants
checking other constraints and starting structures.

A distance distribution in one fitted configuration combines sources of
disorder. It cannot separate thermal motion and static variation by itself.
See [Fornasini and Grisenti](https://journals.iucr.org/s/issues/2015/05/00/hf5286/index.html)
for the interpretation of EXAFS disorder. While the measured pair and cutoff
are current, **Export result…** includes `shell-summary.csv`, `shell-angles.csv`
and `shell-method.json`. Measure again after changing the cutoff or pair.

### Opening the exported structures

To export one structure in 0.3.0, pause or finish the run, open
**Results → Structure**, choose a frame and click **Save structure…**.
The default `.extxyz` preserves coordinates and any periodic cell. For
coordinates alone, choose `.xyz`. In ReShiki use **3D Studio → Import**
and choose the Extended XYZ file. The general file opener can start a
drawing instead. Verify the element count and cell in the 3D inspector.

In the full export, open `best.extxyz` in a viewer that reads Extended
XYZ. Compare it with `initial.extxyz` to see how the lowest-scoring structure
differs from the input. For a single RMC chain, `current.extxyz` shows where
sampling resumes. An accepted uphill move can leave that structure with a
higher score than the best one. Population runs have no single current
structure. If you export a separate **Refine best…** result, compare
`refined.extxyz` with `best.extxyz`. The checkpoint stays unchanged.

The [Extended XYZ writer](../crates/rexafs/src/xafs/rmc/geometry.rs) preserves
atom order, element symbols and full-precision Cartesian positions in Å.
Unwrapped positions can lie outside the cell. For periodic structures,
`Lattice` lists the three Cartesian components of each cell vector in turn
(a, b, c) in Å, and `pbc="T T T"` marks all three directions as periodic.
See [ASE’s Extended XYZ format](https://docs.ase-lib.org/ase/io/formatoptions.html#extxyz)
and [OVITO’s XYZ reader](https://www.ovito.org/docs/current/reference/file_formats/input/xyz.html#extended-xyz-format).
Finite clusters omit `Lattice` and use `pbc="F F F"`, following the
[libAtoms Extended XYZ specification](https://github.com/libAtoms/extxyz).

The plain `.xyz` files omit the cell. The configuration JSON files retain it.
To resume a fit, open `checkpoint.json` in the original app build.

### Opening an older checkpoint

Open the checkpoint or its project to inspect the original curves and history.
**Run details** shows the ReFEFF version used to calculate the fit.
**Export result…** keeps that version in the report and the full calculator
identity in the checkpoint. To continue that sequence or run
**Refine best…**, use the app build that created the checkpoint.
For example, [rexafs 0.2.17](https://github.com/Ameyanagi/rexafs/releases/tag/v0.2.17)
shipped with [ReFEFF 0.4.0](https://github.com/Ameyanagi/rexafs/blob/v0.2.17/Cargo.lock#L7177-L7178).
The checkpoint records the calculator identity. It cannot identify the
exact desktop build. Resume also [checks the recalculated states](rmc.md#checkpoints-failures-and-analysis),
so use the original platform and build when available.

Save a copy before using an older desktop version. In the
[copper replay](validation/2026-12-28-refeff/README.md), version 0.2.17
preserved the numerical edge step but omitted the newer
[record of how it was chosen](../crates/rexafs/src/xafs/normalization.rs).

If the checkpoint used ReFEFF 0.4.0 or 0.5.0, **Preview new fit** in **Results**
recalculates the original starting structure with 0.6.0. It reuses the saved
scientific inputs, including the spectrum, seed and applied calibration.
Choose **Cache memory (MiB)** next to the button or leave it blank for
**Auto**. This changes the memory budget for the new session. The new
fit starts at zero and pauses after preparation. Check the new curves before
selecting **Start optimization**. **Fit settings** shows an older calibration
estimate, its engine version and any bound warning for reference. To use a
new estimate, run **Estimate calibration…** again. Builds without ReFEFF
can display saved estimates and export saved fits.

The [desktop](../crates/rexafs-gui/src/app/shell/rmc.rs) creates a separate
recovery file. The original checkpoint on disk stays intact. A successful
preview replaces the active result in the workspace. If the only copy of the
old run is embedded in a project, export that result before saving over the
project. **Cancel preview** restores the previous result on screen. If the
worker already wrote a checkpoint before the preview appeared, the app
keeps it as `cancelled-preview.json` in its own recovery folder.
**Recover latest run** skips that file. After the preview appears, **Stop
and save** keeps the new checkpoint available for recovery.

## Historical desktop workflow

For the 0.2.12 adaptive cache, Structural evolution view, and genetic/hybrid
controls, see [the follow-up guide](rmc-structural-evolution.md). The versioned
sections below describe their original 0.2.11 behavior.

## Setup and range corrections in 0.2.11

The next action stays at the upper right, matching ordinary path fitting:
**Use structure →**, **Next: fit settings →**, **Run RMC →**, then **Edit settings →**.
**Preview initial fit** sits beside Run RMC. Validation messages remain beside
these actions, above the scrollable controls; advancing does not require scrolling
to a footer. Run controls still prevent duplicate jobs and reject invalid inputs.

Version 0.2.11 copies the spectrum's forward Transform k bounds, k weight,
window, `dk`/`dk high`, FFT length and spacing when initializing RMC or choosing
**Use spectrum ranges**. Explicit Back FT R bounds, window and widths are copied
as well. Without explicit R bounds, RMC starts at Rbkg + 0.15 Å and ends at
max(4 Å, Rbkg + 1.15 Å). The forward **R max out** is a plotting extent, not a fit
bound. RMC still rejects R minimum below Rbkg and R maximum above its supported
10 Å output extent. Fit transforms retain the native fitting convention of a
uniform grid starting at zero; the processing plot's Input/Larch grid selector
does not select a different RMC objective.

The copied bounds remain editable. This action copies settings once; subsequent
processing edits require **Use spectrum ranges** again. It never changes fixed
S₀² or ΔE₀, and saved/running jobs retain their original transform and inputs.
Historical projects keep their original fit-window defaults until explicitly
reset. k bounds are clipped to measured support; they are no longer shortened to
fit the default ReFEFF calculation extent.

ReFEFF calculation coverage expands to include the measured Fourier taper and
the theoretical wave numbers needed after ΔE₀. The required upper bound is
rounded upward to a whole Å⁻¹, with a minimum of the configured calculator limit.
The rexafs adapter allows at most 30 Å⁻¹ and also checks the actual returned
scattering tables. It never extrapolates missing theory. The previous desktop
used a fixed 16 Å⁻¹ calculation limit and the fitting default `dk = 4` instead of
the spectrum's window; this could reject or shorten otherwise usable ranges.

Desktop preparation now reserves a context for every distinct combination of
structure, absorbing atom, edge and ReFEFF settings. All selected absorbers are
still averaged; none are silently sampled. This fixes the previous 128-context
ceiling for a 256-absorber cell. The one-million-path catalogue budget, per-site
search limits and 256 MiB numerical cache budget remain in force. The cache
budget does not bound total process memory: phase tensors and catalogues also
consume memory. Resource errors identify the required count and relevant limit.
Core API callers can set `AccelerationSettings.max_contexts` explicitly; its
default remains 128.

New desktop jobs also reuse electronic setup for matching local inputs. Scatterer
rows are sorted at the existing twelve-decimal FEFF input precision, retaining the
absorber first. Only complete, identical input cards and options share immutable
potentials and phase tables. Each absorber keeps its own atom identities, path
catalogue and coordinate updates. Different orientations, species, edges and
polarizations remain distinct; no approximate geometry matching or site sampling
is introduced. Larger disordered inputs may offer little reuse.

Rust callers enable this with `AccelerationSettings { reuse_electronic_inputs:
true, ..Default::default() }`. The core default remains false for historical
checkpoint compatibility. New desktop requests record true; old saved requests
keep false, their original ordering and the original 128-context minimum. Sorting
can change numerical summation and which atom represents a potential when nearest
sites tie. Bitwise agreement with the old ordering is not guaranteed; the selected
mode is part of calculator identity. Do not switch it during resume. **Run details**
reports the number of electronic preparations and shared contexts. See the
[startup profiling method](rmc-startup-profiling.md) for reproducible timing and
spectral-agreement checks; startup speed does not establish fit convergence.

These corrections were introduced in 0.2.11. Implementation:
[`Draft::use_spectrum_ranges`, `Request::new` and the worker settings](../crates/rexafs-gui/src/rmc_fitting.rs),
with [core resource checks](../crates/rexafs/src/xafs/rmc/accelerated.rs).

## CPU controls (0.2.11)

**Fit settings → CPU workers** selects the total thread budget. New drafts use
**Auto**, which detects available logical CPUs up to 64. Enter 1–64 to override
it, or clear the field to return to Auto. The adjacent label shows available CPUs.
Parallel execution first distributes absorbing sites. **Advanced settings →
Parallel paths** lets spare workers evaluate paths within an absorber, using the
same bounded pool. It is enabled for new drafts and also benefits single-site jobs.

Older drafts keep one worker and their historical path scheduling until explicitly
changed. Existing saved/running jobs retain their captured settings. **Run details**
shows the actual saved worker count, path fallback and backend preparation threads.
Checkpoint and exported job settings retain these choices; form edits apply to a
new run. Backend electronic preparation remains serial across contexts, and the
backend's internal thread setting remains one by default. See the
[core parallelism guide](rmc.md#unreleased-absorber-first-cpu-parallelism) for the
scope, deterministic reductions and resource limits.

<a id="unreleased-fitting-controls"></a>

## Fitting controls (0.2.11)

New jobs start with **Auto moves** and a 0.05 Å Cartesian move width. The width
adapts within 0.1–2 times its starting value, freezes after 80% of the original
attempt budget, and the numerical Metropolis tolerance cools linearly to zero.
**Fixed moves** retains manual control. Existing checkpoints and older saved
drafts keep their historical policy. These are starting heuristics, not an
optimal step size for every material. Continuing a run does not restart cooling.

**Estimate calibration…** searches theoretical ΔE₀ and bounded S₀² with the
starting geometry held fixed. Inspect the estimate and any bound warning, then
choose **Use calibration** explicitly. Changed inputs invalidate the preview.
**Advanced settings** exposes the search interval and amplitude bounds
(default 0.5…1.2). A poor structural reference can bias either value.
S₀² remains fixed. ΔE₀ stays fixed unless refinement is selected.

In the 0.2.18 desktop, the first spectrum in a new fit sets the
initial calibration and refinement intervals. The [desktop](../crates/rexafs-gui/src/rmc_fitting.rs)
starts at −15…+15 eV, moving the endpoints inward in 0.5 eV steps so that
the [shifted wave numbers](rmc.md#geometry-data-and-weighted-structures)
stay within 0…30 Å⁻¹. It includes the Fourier taper and one sample of
interpolation margin at each end. For the bundled Cu example with a
2…15 Å⁻¹ fit range, a 1 Å⁻¹ taper and 0.05 Å⁻¹ sampling, the first sample
is 1.45 Å⁻¹. The scan ends at +8 eV because +8.5 eV would require a negative
squared wave number. The current scan appears next to **Estimate calibration…**.
This is a numerical limit. Review it against your reference spectrum.
Changing the fit window later leaves the search bounds unchanged. If a
saved or edited scan exceeds the available range, adjust its bounds in
**Advanced settings** or revise the fit window before estimating again.
New drafts use a 1 Å⁻¹ taper and an upper limit of +8 eV for both searches
until a spectrum supplies its transform settings. A calibration preview
can be reused after switching search modes if its scientific inputs and
the electronic support needed for its scan are unchanged.

New desktop RMC drafts select **ΔE₀ → Refine**. **Fit ΔE₀** supplies
the initial theoretical shift in eV. **Fixed** holds that value throughout
the fit. Saved choices are preserved, and older projects without a choice
open with **Fixed**. Both settings keep S₀² fixed. The measured spectrum's
energy alignment and normalization E₀ are unchanged.

- **Gradient fit** calibrates the input once, then [refines ΔE₀ locally](rmc-gradient.md#refine-the-energy-shift)
  at every full check, including a shorter retry. The shift stays fixed during
  the fast coordinate trials. Turning off extra passes still checks the
  starting proposal. A rejected structure leaves the previous shift in place.
- **Run RMC** calibrates the input on a new run. After a gradient fit,
  **Start RMC** continues from the retained structure and shift. The
  **RMC interval** in **Advanced → Energy refinement** controls subsequent
  updates, initially every 250 attempts including rejections.
- **Genetic / EA** and **Hybrid EA–RMC** use **Fixed**. Returning to RMC
  restores your preference.

The [energy search](../crates/rexafs/src/xafs/rmc/energy_refinement.rs)
uses a 0.5 eV grid across the inclusive bounds, then searches within
±1 eV of the best shift in 0.1 eV steps. Later checks use the local grid.
The spacing controls numerical resolution. Bounds must preserve the
full Fourier taper. Check a result at a bound against your calibration.

Results display the best structure's matching ΔE₀ and fixed S₀², with a warning if
the shift touches a bound. Only decreases verified by the full objective are kept.
Each state, energy-update record and sampled trajectory retains its own shifts;
failed searches leave the checkpoint and random sequence unchanged. **Export
result…** includes `fit-parameters.json` with initial/best shifts, fixed amplitudes
and the refinement policy, matching the exported curves and structures. Full
checkpoints preserve all current/best values for exact continuation.

After pausing or finishing, **Refine best…** performs a bounded local search using
numerical coordinate derivatives of the full configured scattering calculator.
Reference electronic potentials, calibration and mixture fractions remain fixed.
All trials obey the original displacement and distance constraints; only fully
verified decreases are accepted. Defaults are three passes, 0.001 Å derivative
probes, at most 0.02 Å trial moves and 5,000 geometry evaluations. This work can
be cancelled and does not change the RMC checkpoint or its random sequence.
**Refinement** compares experiment, the previous best and the refined result.
**Export result…** adds `local-refinement.json`, `refined.xyz` and
`refined-fit-k.csv` alongside the original run. The JSON retains the constraints,
calibration, preprocessing, coordinates, arrays and accepted-step history.

Local descent is not proof of structural uniqueness or convergence. The
[refinement design and Rust API](rmc-refinement-plan.md) explain the policy,
scientific assumptions and validation. Local refinement uses numerical derivatives
and requires no automatic-differentiation toolchain.

## Released workflow

The first desktop implementation adds **Fit mode: Path fitting / RMC** at the
upper right of Fitting (renamed **Method** after 0.2.11). It supports one processed spectrum and one explicit
periodic structure. The numerical engine is the existing `RmcSession`; ordinary
path fitting remains the default for older projects. This workflow is introduced in 0.2.10; it is absent from 0.2.9.

## Prepare and run

1. Import and process a spectrum through Background. RMC captures the processed
   `Spectrum` with `RmcDataset::from_spectrum`, including its preprocessing state,
   source identity and the desktop processing recipe. It does not run AUTOBK again.
2. Open Fitting, select **RMC**, choose a structure from the existing library or
   structure import tools, and press **Use structure**.
3. In **Supercell**, edit the supercell repeat counts. The 3D preview rebuilds in a
   background task after a 150 ms typing delay, without scattering calculations.
   Obsolete preview tasks cannot overwrite newer input. Invalid edits retain the
   last valid preview and block preparation/run. **Use suggested size** derives
   repeat counts from twice the cluster radius plus displacement margin. The core
   rejects allocations above 10,000 atoms. The preview shows coordinates, atom/
   absorber counts and periodic cell dimensions. Atom indices are
   zero based; fixed atom `0` is the default anchor. Blank absorber indices select
   every atom of the chosen element. Mixed/partial occupancy requires an explicit
   fully occupied realization and is rejected by the core.
4. Check cluster/path radii, maximum path legs, displacement envelope and minimum
   atom distance. Exact cached ReFEFF uses zero amplitude cutoffs and a fixed
   reference electronic potential. A changed geometry receives exact typed-path
   calculations within that reference model. Adaptive approximation is experimental
   and is not exposed by these desktop controls.
5. In **Fit settings**, inspect S₀², fit ΔE₀, k/R ranges, integer k weight, move size,
   numerical Metropolis tolerance, seed and attempt budget. Pair constraints use
   entries such as `Cu-O=1.5, Cu-Cu=2.0`, in Å. **Preview initial fit** to inspect
   its curves before starting moves, or select **Run RMC** directly.

On first entering RMC with a processed spectrum, starting fit ranges copy its
Transform settings, including explicit Back FT bounds, as described above.
Without an explicit lower R bound, R minimum starts at saved Rbkg + 0.15 Å.
**Use spectrum ranges** copies these settings again without changing S₀² or ΔE₀.
The numbered pages guide Structure → Supercell → Fit settings → Results.
The Supercell page offers **Next: fit settings** at the upper right; Fit settings
keeps preview/run actions above its scrolling form. Advanced controls are
collapsed initially. Field-specific input errors and missing prerequisites appear
next to the run actions. Structure choices support keyboard activation and expose
their material names to assistive technology.

New 0.2.11 jobs use 10,000 attempts, Auto moves starting at 0.05 Å, numerical
tolerance 0.001, a 0.2 Å displacement envelope, a 1 Å minimum distance and a fixed
anchor at atom 0. These are starting values; calibration, constraints, cell size
and convergence need sample-specific assessment. Larger suggested cells can
substantially increase computation cost. Historically, 0.2.10 started with fixed
0.03 Å moves and placed run actions below the form. Older saved runs retain their
captured move policy.

The initial desktop objective is the native R-space **real plus imaginary**
residual, normalized by experimental power, with any configured structural penalty
added separately. The k/R magnitude plots are diagnostics. R minimum must be at
least the saved AUTOBK Rbkg: the adapter rejects an incompatible range rather than
quietly changing it. One integer k weight from 0 through 3 is supported. Automatic
noise estimation and multiple k weights are not connected here. S₀² remains
fixed. ΔE₀ stays fixed during each coordinate move and can be updated between
moves when **Refine** is selected; each saved state's value matches its curves.

## Live results, pause and recovery

Run opens Results. A dedicated background thread owns the calculator and optimizer.
The UI checks its bounded event queue every 250 ms; completed-state updates are
produced approximately every 500 ms. A single long scattering evaluation can delay
an update. Results include experimental/initial/best curves in k, R magnitude,
R real and R imaginary; the best configuration and its cell; current/best objective
history; acceptance, hard-constraint rejections, elapsed time and active-path reuse.
The default plot view shows k and R magnitude at full panel height. A second
view shows R real and imaginary, and an optional grid shows all four plots.
A labelled color legend identifies experimental, initial and best traces.
**Hide initial** rescales the view for comparing experiment with the best fit;
this changes only the display. Ordinary live updates preserve manual zoom/pan.
**Run details** holds timing, cache definitions, objective components and recovery
provenance. Compact cards keep best objective, improvement and convergence visible.
The live bar separates preparation, running, pausing and stopping, shows progress
through the attempt budget, and disables duplicate pending control actions.
Unchanged best curves reuse their existing plots while the residual history updates;
this avoids repeating Fourier transforms for every rejected move.
Best curves and coordinates come from the same saved state. Metropolis may accept
a worse current state, so the final current state is not necessarily the best fit.

**Pause** finishes the current move, saves a checkpoint, and retains the prepared
calculator for a fast warm resume. **Stop and save** requests calculator
cancellation and saves the last complete transactional state. A kernel that does
not inspect cancellation immediately may delay stopping. Wait for the stopped or
paused state before closing the application if the latest state is important.
When the run stops or finishes, messages that applied only to the active run (for
example, a request to stop it before starting another) are cleared, and the
window footer reports the RMC outcome and completed attempts or generations
instead of an earlier, unrelated message such as a path-fit R-factor.

Checkpoints are written atomically after preparation, about every 30 seconds at
move boundaries, and on pause, stop, budget completion or a calculation failure.
They live in `~/.rexafs/rmc/run-*/checkpoint.json` and contain current, initial and
best states, RNG state, frozen inputs and settings. An unexpected application exit
can lose work since the last completed checkpoint. **Recover latest run** discovers
the newest recovery file; **Open checkpoint…** selects a particular run. Opening
loads results without automatically launching a calculation. **Resume saved run**
rebuilds the same exact calculator and resumes its saved sequence and unfinished
budget. Completing the budget exposes an explicit **Additional attempts** field
(default 10,000) and **Continue optimization**. This field changes only the total
attempt limit; it does not reuse edits made to a new-run draft.

Changing the active spectrum, processing or draft settings does not retarget a
saved/running job. Resume always uses the saved problem. Stop the existing worker
before starting a new problem or a path fit. An input mismatch is shown above the
results. Paused workers still own their calculator and must be stopped before a
second fitting job starts.

Saving an `.rxs` project embeds the latest completed checkpoint with the RMC draft
and selected mode. This first implementation retains one run in the project;
recovery files remain independently available. Large trajectory collections and
linked checkpoint archives are later work. Existing project size limits apply.

## What convergence means

The desktop calls the shared `residual_trend` diagnostic. It requires at least
3,000 attempts, compares nonoverlapping 500-attempt windows and requires three
consecutive passing comparisons. For each comparison:

- Best-score improvement must be at most `1e-5 + 0.005 × |previous best|`.
- Absolute mean-score change must be at most `1e-5 + 0.01 × |previous mean|`.

The display distinguishes insufficient history, still changing and residual
plateau. Its default recent-trend plot shows the latest four diagnostic windows
(2,000 attempts), so a large early improvement does not hide later changes.
**All retained attempts** shows the available history, up to 10,000 records.
Changing this view does not change the convergence calculation. This is an empirical numerical criterion, not proof of a unique or
physically complete structure. It does not automatically stop this desktop run.
Reaching the attempt limit is reported separately. Short software checks are not
final scientific refinements. History retains the most recent 10,000 attempts.

Elapsed time includes setup and active execution but excludes time paused; the
reported seconds per attempt is inclusive and is not an isolated scattering
benchmark. Cache reuse is `reused active paths / (reused active paths + exact path
calculations)` for the current calculator, which resets after a cold resume.

## Export and Transform wavelets

Pause or finish before **Export result…**. A new result folder contains the full
checkpoint, initial/best XYZ, configuration JSON preserving periodic cells,
experimental/initial/best k and R CSV files, convergence settings/report and a
Markdown summary. Ordinary XYZ alone does not preserve a periodic cell.

Wavelet display is under **Process → Wavelet** (**Transform → Wavelet** in
0.2.14 and earlier). After integration with the
current `dev` branch, the desktop uses its retained Cauchy-wavelet workspace,
including linked plots, region measurements and saved map history; see
[Wavelet analysis](wavelet-analysis.md). This display does not change the RMC
objective. The RMC-compatible Morlet and Gaussian STFT implementation remains in
`rexafs::transform::LocalSpectrumTransform`, with direct and FFT evaluation.
These are distinct wavelet conventions; no numerical equivalence is implied.
The earlier Morlet desktop preview is superseded by the Cauchy workspace.

## Scope and implementation in 0.2.11

Hybrid EA–RMC, multiple weighted structures, joint datasets, automatic copying of
path-fit calibration, advanced proposal/annealing controls, structural distributions
and path-report inspection remain desktop follow-up work. The underlying Rust
engine already supports many of these. Do not read the two-option desktop selector
as implying an EA calculation.

Implementation and regression evidence are in:

- [Desktop adapter and worker](../crates/rexafs-gui/src/rmc_fitting.rs).
- [RMC workspace](../crates/rexafs-gui/src/app/shell/rmc.rs).
- [Wavelet view adapter](../crates/rexafs-gui/src/app/shell/wavelet.rs).
- [Shared transform](../crates/rexafs/src/xafs/transform/local_spectrum.rs).
- [Transform compatibility tests](../crates/rexafs/tests/rmc_transforms.rs).
- [Original plan and later slices](rmc-desktop-workflow-plan.md).

Automated worker tests use a synthetic Cu–O dimer to verify frozen Spectrum
inputs, prepare/pause, exact cold continuation against an uninterrupted native
session, project round trips, invalid checkpoint rejection, live progress, stop
recovery and exports. This is software verification, not a Cu₂O fit-quality claim.

## Local verification, 18 September 2026

- Default core suite: 405 passed, 3 ignored; strict core Clippy passed.
- Desktop release suite: 562 passed, 6 ignored, including live worker/stop,
  exact continuation, Spectrum snapshots, default ranges and bounded Cu₂O
  supercell previews.
- Stable and Next Rust API references regenerated successfully.
- Desktop compilation without optional calculation backends also passed.
- A release desktop build was launched with a copy of `Cu oxides.prj`.
- The computer-use connector was unavailable. Native macOS accessibility and
  window capture were used instead for the desktop interaction review; see the
  updated verification record below.

The desktop guide, project defaults and live builder are development work;
no new converged Cu₂O refinement is claimed by these software checks.

### Issues found during the native interaction review

The review found two scientific display/setup issues in the initial desktop
implementation. Selecting a full `dk` margin requested unnecessary low-k points
below the valid threshold for a positive ΔE₀. The desktop now selects the native
window support (`dk/2` on each side) plus one interpolation point, and validates
the shifted grid before enabling a run. A larger shift produces an actionable
minimum-k message rather than failing after submission. The starting fit-range
suggestions retain their conservative full-width margin.

R-space plots and CSV exports now call
`rexafs::rmc::transform_spectrum_fourier`, which shares the RMC objective
interpolation and the existing fitting transform. k weighting occurs before
interpolation, exactly as in the objective. This corrects the original direct
transform call for a selected grid beginning above zero; the corresponding path
Fourier helper also uses this mapping. A regression compares the displayed
complex residual against the objective on an offset, irregular grid for all
four supported k weights. The numerical optimizer and historical checkpoints
are unchanged; corrected displays can differ from earlier desktop previews.

The periodic viewer now frames the entire unit-cell box, clips drawing to its
viewport, removes absorber-centred cluster guides, and provides a reset action
and an atom legend. These changes affect presentation only.

### Native Cu₂O workflow qualification

The release app was driven through macOS accessibility using a copy of the
`cu2o_abs` group from `Cu oxides.prj`. Real window captures are available in the
[desktop gallery](https://cu2o-rmc-results.ameyanagi.chatgpt.site/desktop.html).
The interaction review covered structure selection, live 48/162-atom previews,
Rbkg validation, initial preparation, budget continuation, live k/R/complex plots,
pause at 1,023 attempts, warm resume, stop at 1,476, recovery in a fresh app,
and cold continuation. It also checked the 1,280 × 800 light-theme layout.

The verification run was stopped and saved at **5,396 / 10,100 attempts**, with
best objective **0.03488986888294703** and diagnosis **StillChanging**. Its newest
500-attempt window improved the best residual by about 6.02%, so it does not meet
the plateau criterion. A fresh app recovered the same state; native result export
and a project save with embedded source data both succeeded. The saved project
and export contain the same complete checkpoint.

This run used a 2 × 2 × 2 Cu₂O cell (48 atoms, 32 Cu absorbers), exact cached
ReFEFF, k = 4.0–10.4 Å⁻¹, R = 1.15–4.0 Å, k weight 2 and the native Kaiser–Bessel
window with dk = 4.0 Å⁻¹. S₀² = 0.9840213777547031 and
ΔE₀ = 8.762386660183811 eV were fixed during moves. Its objective/window differ
from the archived scientific comparison, so the scores are not directly
comparable. This is a native workflow qualification, not a converged refinement.

### Integration with current dev

Before merging PR 89, the branch was integrated with PR 88. Its retained Cauchy
wavelet workspace, fluorescence/normalization tools and Live acquisition remain
available. The earlier standalone Morlet desktop adapter was removed; its shared
Rust numerical API is unchanged. Numeric fields retain both live-preview events
and the newer precision-preserving display formatting. The native screenshots
above document the pre-integration RMC review; automated checks also cover the
combined branch.

## Interpreting an improving but poor fit

The percentage reduction compares the current best objective with the initial
objective; it is not the percentage of the experimental signal explained. A very
poor initial model can improve by 99% and still have a large residual. Inspect
the best objective, complex-R curves and residual trend together. The desktop
now labels this metric **Reduction from initial**.

The setup and result views flag an R fit upper bound beyond the scattering-path
radius. Review the path catalogue before interpreting outer-shell discrepancies.
Fourier R includes scattering phase shifts and is not an exact bond distance, so
absence of this message does not establish adequate model coverage. Increasing
the path radius can substantially increase calculation cost.

With **Fixed**, S₀² and theoretical ΔE₀ remain constant during coordinate
fitting. With **Refine**, only ΔE₀ can change alongside the structure.
Check both against an appropriate reference or a justified path fit before
interpreting the result. The core calibration workflows are described in
[the search guide](rmc-search-upgrade.md#four-parameter-first-shell-calibration).
A completed attempt budget or numerical plateau does not establish physical
accuracy or a unique structure. These messages are display changes; existing
runs retain their captured settings and numerical objective.
