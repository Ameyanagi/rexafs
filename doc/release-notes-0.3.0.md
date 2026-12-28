# rexafs 0.3.0

## Follow a fit from the first spectrum

Open a processed spectrum, select **Fit → RMC** and choose a structure.
For unpolarized data, start with **Gradient fit** in **3 · Fit settings**.
The [live view](rmc-desktop-workflow.md#following-a-gradient-fit) shows
the measurement immediately. You can follow the calculation of derivatives,
trial moves and the full spectrum. Each point on the progress plot represents
a full check. The fitted curve and energy shift follow the best structure
found so far. Save it directly or choose **Start RMC** to explore additional
structures with reverse Monte Carlo (RMC).

New desktop fits start once and allow up to four further structure passes.
With **ΔE₀ → Refine**, the app estimates the theoretical energy shift in eV
before the first move and checks nearby shifts at each full calculation.
The amplitude factor S₀² stays fixed. Choose **Fixed** to use an independent
calibration. Genetic and hybrid searches still require a fixed shift.

The default **Single + double** setting uses pair distances and bond angles
to propose moves. The [full score](rmc-gradient.md#choose-the-gradient-paths)
includes structural penalties and all selected scattering paths, including
four-leg paths by default. The path radius limits half the length of a
closed path. It is separate from the Fourier distance range used for fitting.

## Inspect the outer peaks and save a structure

In **Results**, compare the residual over the fit range with the residual
in the last 1 Å. The [outer-range view](rmc-desktop-workflow.md#inspecting-the-outer-part-of-the-fit)
shows how much of that error comes from phase differences. Two curves can
look similar in magnitude while their real and imaginary parts differ.
In a [copper example](validation/2026-12-28-path-gradients/README.md#energy-shift-and-phase-error),
refining ΔE₀ from a starting value of +7 eV reduced the 4–5 Å residual
from 23.50% to 9.56% after four passes. With a different starting shift,
the full fit improved while the outer residual increased.

Use **Results → Structure → Save structure…** to save the selected frame.
Extended XYZ retains the periodic cell. Plain XYZ gives the elements and
coordinates. To open the structure in ReShiki, use **3D Studio → Import**.
You can also [measure coordination, distances and angles](rmc-desktop-workflow.md#measuring-coordination-distances-and-angles-in-030)
for a chosen species and cutoff. Compare the results across plausible
starting structures before drawing conclusions about disorder.

The [Rust examples](rmc-gradient.md#inspect-sizes-shapes-and-coordinates)
link proposed sizes, shapes and metal assignments to individual coordinate
files. Their probabilities depend on the supplied candidates, prior weights
and experimental error model. A single optimized structure cannot establish
a particle size distribution.

## Open an older project

The [project format](project-compatibility.md) remains at version 1. Saved
fits without a path setting keep the earlier single-scattering derivatives.
Save a separate copy before making changes if you still need to open the
original in 0.2.18. That version can reject the new gradient report fields.

## Update Rust code

Version 0.3.0 changes the experimental [RMC API](rmc.md). Cargo users
on the 0.2 series can upgrade explicitly. Enable `refeff-runner` for
prepared gradient fitting. Rust keeps ΔE₀ fixed unless you opt into
[`SessionSettings::with_energy_refinement`](rmc-gradient.md#refine-the-energy-shift).

For code that constructs these structs directly or matches all their fields,
update the following sites.

| Type | Change |
| --- | --- |
| [`GradientSettings`](../crates/rexafs/src/xafs/rmc/session/gradient.rs) | The new `paths` field defaults to `GradientPaths::SingleAndDouble`. Set it to `GradientPaths::Single` to reproduce the earlier derivative choice. |
| [`GradientPass` and `GradientReport`](../crates/rexafs/src/xafs/rmc/session/gradient.rs) | Both record `multiple_paths`, `skipped_multiple_paths` and `rejected_scores`. The report also records `energy_updates`. |
| [`GradientFitMetrics`](../crates/rexafs/src/xafs/rmc/session/gradient/statistics.rs) | The optional `delta_e0` holds the corresponding shift in eV. |
| [`PhaseVariantProbability`](../crates/rexafs/src/xafs/rmc/phase_probability.rs) | The new `joint_edge_means` and `model_fit` fields describe each candidate library's contribution and fit diagnostics. |

The [change log](../CHANGELOG.md) also covers the new progress callbacks
and path reuse. See the [qualification record](validation/2026-12-29-release-0.3.0/review.md)
for test coverage and limitations.
