---
title: "Fit your first coordination shell"
description: "Build and inspect a one-shell Cu EXAFS model."
audience: user
---

Continue the [Cu processing walkthrough](/docs/getting-started/first-analysis/)
with a one-shell model. For your own samples, choose appropriate ranges and
constraints; this example does not establish a unique structural interpretation.

## 1. Choose a structure and calculate paths

Open **Fit**. In the **Method** menu, choose **Path fitting**. Open
**Structure → Curated**, select **Cu / Copper**, then **Use structure →**.
In **Calculate**, select Cu as absorber, the K edge, an 8 Å radius
and **ReFEFF**. Choose **Calculate paths** and wait for completion.

The 0.2.18 desktop offers ReFEFF 0.6.0 and FEFF10. See the
[Windows ARM64 requirement](/docs/getting-started/install/#arm64-availability).
Record the engine and version with your calculation.


[![Full structure and calculation setup for the built-in Cu model](/screenshots/0.2.11/structure.jpg)](/screenshots/0.2.11/structure.jpg)

*Cu scattering setup. Full window, rexafs 0.2.11 on macOS; select to enlarge.*


## 2. Select a model

If an older project shows **FEFF files missing** in **Paths**,
[recover the calculation](/docs/desktop/structures/#recover-a-missing-calculation)
before fitting.

Choose **First shell** in Paths, then **Set up model →**. The Cu example selects
the first Cu–Cu single-scattering path. The calculated reference distance and path
degeneracy describe the reference structure, not fitted results.


[![Full Paths stage with first-shell Cu scattering selected](/screenshots/0.2.11/paths.jpg)](/screenshots/0.2.11/paths.jpg)

*First-shell Cu path. Full window, rexafs 0.2.11 on macOS; select to enlarge.*


Inspect the model's amplitude, energy shift, distance change and disorder
parameters. Their meanings and units are described in
[structures and paths](/docs/desktop/structures/). Keep the initial template for
this example. In **Fit ranges**, inspect $k=2$–12 Å⁻¹ and $R=1$–3 Å. The transform
weight is 2. The fit is in R space; the visible k-space curves can extend beyond
the selected fitting range.


[![Full model view with k and R fitting limits](/screenshots/0.2.11/fit-ranges.jpg)](/screenshots/0.2.11/fit-ranges.jpg)

*R-space fit limits. Full window, rexafs 0.2.11 on macOS; select to enlarge.*

<a id="fit-windows-in-the-development-build"></a>

### Fit windows

From 0.2.15, new FEFF models follow the window family and both window
parameters from **Process → Transform**. This choice is separate from following
the processing k-weight. With Process defaults, the k window is Kaiser–Bessel
with dk = 1 and an automatic second parameter. The fit keeps its own k and R
limits; following a window does not copy the processing transform's range. For
a joint fit or an independent batch, each spectrum uses its own effective
processing settings, including file overrides.

Choose a custom fit window to enter the k-window family and its low- and high-k
parameters. An automatic second parameter uses the first. The parameter meaning
depends on the family: Hanning uses taper widths in Å⁻¹, while Kaiser–Bessel
also uses the first value to control shape. See
[window conventions](/docs/science/processing/#4-transform-from-k-to-r).
The R filter is a separate fit setting, initially Hanning with dR = 0 Å and an
automatic second parameter. A k-space residual omits both windows; R- and
q-space residuals use them.

Projects created before these controls keep the historical custom fit window:
Kaiser–Bessel with dk = 4 and an automatic second parameter. Select following
explicitly to change that behavior. New history entries save the effective
windows for every dataset. Reports use those saved values; older history without
a recorded transform identifies its reconstructed historical defaults.


## 3. Run and inspect

Choose **Run fit**. In Results, inspect the measured/model curves, residuals,
parameter uncertainties, correlations where reported, and physical path distances.
A variable that is the whole expression of one path-parameter column is labelled
with that parameter's symbol and unit, for example `dr_1` appears as
"ΔR (Å) · Cu–Cu 2.553 Å" with the variable name beside it. The path is named by its
absorber–scatterer chain and FEFF half path length R_eff (the reference geometry,
not the fitted distance). Shared variables such as S₀² and ΔE₀ carry no path, and
variables used only inside expressions keep the name you typed. Copied Markdown
reports keep the variable names. A small R-factor and a converged optimizer do not establish that the model is unique
or physically complete.


[![Full Cu first-shell fit result with curves, residuals, parameters and statistics](/screenshots/0.2.11/fit-result.jpg)](/screenshots/0.2.11/fit-result.jpg)

*ReFEFF first-shell fit; higher shells lie outside the selected R range. Full window, rexafs 0.2.11 on macOS; select to enlarge.*


The screenshot's noise scale is 1. Its uncertainties therefore depend on that
scale and the local covariance approximation; they are not a full experimental
error budget. Without **ε from noise**, Results shows reduced χ² as
**n/a (noise not estimated)**, because the statistic needs a measurement-noise
estimate to mean anything. Read [fitting statistics](/docs/science/fitting-statistics/) before
interpreting the reported standard errors.

Save the project to retain the model/history, and use
[publication exports](/docs/desktop/publication/) to preserve data and methods.
For shared variables across spectra, continue with
[multiple-spectrum fitting](/docs/desktop/multiple-spectra/).


## RMC fitting mode

Version 0.2.10 adds **Fit mode: RMC** at the upper right of Fitting (labelled
**Method: RMC** in current releases).
Choose a structure, edit its supercell with a live 3D preview, inspect the initial exact ReFEFF
calculation and run coordinate refinement against the processed spectrum.
The initial objective is R real plus imaginary, with R minimum at or above
the saved AUTOBK Rbkg. Adaptive scattering remains experimental and is not
exposed by these controls.

Results show the initial and best curves, coordinates, residual history and
calculation statistics. **Pause** saves the current state and keeps the
calculator ready to resume. **Stop and save** ends the worker. Wait for
confirmation before closing. An unexpected exit can lose moves since the
last checkpoint.

**Recover latest run** opens the latest saved checkpoint. Resume uses
the saved inputs and random-number state. If the engine has changed,
you can still inspect and export the result. Use the original application
build to continue the same run.

The desktop supports one spectrum and one structure. Its search methods
include **RMC**, **Genetic / EA** and **Hybrid EA–RMC**. Reaching a step
limit does not establish convergence. Inspect the residual trend for a
single RMC run or the population history for a genetic or hybrid search.
Follow the [RMC workflow](/docs/desktop/rmc/) for setup, saved preprocessing,
resume and convergence diagnostics.

The builder updates after a short typing delay without running scattering.
Invalid edits keep the last valid preview and block a new calculation. Suggested
cell size uses the cluster radius and displacement margin; starting fit ranges
respect measured k coverage and begin 0.15 Å above the spectrum's saved Rbkg.
These are editable starting values, not a claim of structural convergence.
