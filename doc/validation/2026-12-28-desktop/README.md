# Desktop workflow evidence · 28 December 2026

These full-window captures show a release build of the unreleased macOS
desktop at [3bb04413](https://github.com/Ameyanagi/rexafs/commit/3bb04413607fa65b8cfd67d459609a875f9a5afa).
The test used a separate profile and local copies of the copper examples.
Select a screenshot to inspect the original 2880 × 1864 view.

## Start or reopen an analysis

The [start screen](../../../crates/rexafs-gui/src/app/shell/path_routing.rs)
offers a measured copper spectrum and a series of 50 simulated spectra.
**Reopen** names the last project. We used it to load the eight-frame
test below.

[![Start an analysis with Import spectra, Open project, Reopen Series.rxs and two copper examples.](start-analysis.png)](start-analysis.png)

## Review a series

The [replay](../2026-12-27-app-audit/fixes.md#integration-checks) contains
six copies of a [prepared copper foil reference](../../../crates/rexafs/tests/fixtures/analysis/cu-mixtures/standards/cufoil_abs.xdi)
and two deliberately incomplete files. The [fixture notes](../../../crates/rexafs/tests/fixtures/analysis/cu-mixtures/README.md)
describe its preparation and attribution. The upper plot compares the
reference and fit for frame 1. The lower plot shows the fitted copper–copper
distance in ångströms. Gaps at frames 3 and 6 match the warning icons in
the group list.

The [Series view](../../../crates/rexafs-gui/src/app/shell/series/fits.rs)
reports two affected frames. **Next issue** selects frame 3 and then
offers frame 6. The footer counts three error events because the same
missing file header was reported twice for frame 6.

[![Six of eight frames converged. Frame 1 is selected and Next issue points to frame 3.](series-fit.png)](series-fit.png)

## Resume a copper fit

The [reverse Monte Carlo workflow](../../rmc-desktop-workflow.md) opens
this saved fit with no imported groups. It uses the bundled
[150 K copper foil spectrum](../../../crates/rexafs/tests/testfiles/xraylarch_d867/xafsdata/cu_150k.xmu).
We hid the empty group list.
The plots compare the measurements with the initial and best calculations
after 224 attempted moves. The objective fell from 3.3329459 to 1.4359638.
The app requires more attempts before it assesses convergence.

[![The saved 224-attempt copper fit shows two comparison plots, a 27 MiB cache and Resume saved run.](rmc-results.png)](rmc-results.png)

### Correct an invalid cache setting

Entering `２７ MiB` includes the unit in the numeric field. The [restart controls](../../../crates/rexafs-gui/src/app/shell/rmc.rs)
disable **Resume saved run** and offer **Restore previous value** and
**Use Auto**. Full-width digits alone, such as `２７`, are valid.

[![The field requests a number or Auto. Resume is disabled while the unit is in the input.](rmc-input.png)](rmc-input.png)

### Inspect the restored setting

**Restore previous value** returned the field to 27 and enabled Resume
without starting a calculation. **Run details** records the last session.
The cache held 250 snapshots for 256 prepared contexts. Despite 268 repeat
site misses, the calculator reused 2,121,001 active paths and calculated
33,185 paths directly. These counts describe [different levels of reuse](../../rmc-acceleration.md#determinism-and-resources).

[![Run details shows a 27 MiB cache, a 28 MiB estimate for all sites and 98.5% active path reuse.](rmc-cache.png)](rmc-cache.png)

The [restart checks](../2026-12-28-rmc/README.md#desktop-recovery) compare
the complete numerical checkpoints. The [release benchmark](../2026-12-28-rmc/README.md#full-10000-attempt-check)
used a separate 10,000-attempt run with a 256 MiB cache.
