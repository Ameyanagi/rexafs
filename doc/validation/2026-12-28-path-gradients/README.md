# Gradient path selection and fits through 5 Å

The unreleased [coordinate fit](../../rmc-gradient.md) uses single and double
scattering to propose moves. Every reported objective evaluates all paths
allowed by the request. The [measured copper foil](../2026-12-27-rmc/README.md#workload-and-reproduction)
at 150 K has a periodic model with 256 Cu sites. This comparison uses
ReFEFF 0.6.0, fixed electronic inputs and unpolarized scattering. Unless
otherwise indicated, each atom can move up to 0.20 Å from its initial
position. The copper fits start from the same undistorted cell.

## What changes at 5 Å

[Input preparation](inputs.py) widens the fit window from 1.15–4 Å to
1.15–5 Å, recalculates the normalization against a zero model, and sets
the path radius independently. The path radius limits half the total
length of a closed scattering path. The horizontal axis of the Fourier
plot is a different quantity. Scattering phase shifts affect the positions
of the peaks. A fit through 5 Å does not imply a 5 Å structural resolution
or determine the true path cutoff.

The [independent check](high_r.py) uses the measured k grid, k² weighting
and the same Kaiser–Bessel window over 2–15 Å⁻¹. Write Y and F for the
complex Fourier transforms of the measurement and calculated spectrum.
For each region [a, b) the reported residual power is

```text
100 × Σ |F − Y|² / Σ |Y|²,    a ≤ R < b.
```

Both real and imaginary parts contribute. The regional calculation omits
the radial taper, so a large mismatch near a window edge stays visible.
A value over 100% means that the residual has more power in that interval
than the measurement. The [optimization objective](../2026-12-28-gradient/score.py)
also applies the R window. The two measures need not rank fits identically.
Neither measures statistical confidence.

For the next table, the path radius was 5.2 Å and the maximum was four legs.
There were 13,824 directed two-leg paths, 76,800 three-leg paths and 138,240
four-leg paths at the initial coordinates. The default differentiated the
first two groups and used all three in the checked score. The path list
can change after a move. Each timing is one release process with a 256 MiB
cache budget on a ten-core Apple M4. The timer includes preparation and
excludes writing the checkpoint.

| Seed | Extra passes tried | Seconds | Objective | 1.15–4 Å | 4–5 Å | 1.15–5 Å |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 20260918 | 0 | 16.2 | 0.185261 | 8.94% | 113.52% | 29.50% |
| 20260918 | 4 | 90.7 | 0.025206 | 1.96% | 8.11% | 3.17% |
| 20261918 | 4 | 94.0 | 0.025744 | 1.87% | 8.80% | 3.23% |
| 20262918 | 4 | 102.7 | 0.025220 | 1.92% | 7.74% | 3.06% |
| 20260918 | 8 of 32 | 217.8 | 0.023001 | 1.79% | 7.50% | 2.91% |

The longer run stopped when the eighth correction failed to improve the
checked objective. With four corrections, 140, 92 and 83 sites respectively
reached the displacement limit. Similar spectral residuals can come from
different structures. Inspect the [shell and coordinate exports](../2026-12-28-structures/README.md)
and test physical constraints before interpreting disorder.

**Sensitivity to the path cutoff.** With seed 20260918 and four passes,
5.6 Å paths gave 27.30% residual power at 4–5 Å in 155.0 seconds. The
electronic cluster radius stayed at 6 Å. A separate run with 6 Å paths
and a 6.4 Å cluster gave 20.18% in 421.5 seconds. The latter changes two
settings. These are local optimization results on one foil. They do not
establish that a shorter cutoff describes the physics better.

## Energy shift and phase error

How can a good magnitude plot hide a large residual? Consider a fit that
holds the theoretical shift ΔE₀ at +7 eV. The objective was 0.022208
while the fourth structure pass was in progress. The displayed 28.51%
referred to the last **completed** calculation in the 4–5 Å band. The
fourth pass improved the objective to 0.019392. Its complex residual was
0.12% at 1.15–4 Å and 23.50% at 4–5 Å. The strong inner peaks carry
much of the measured power over the full range.

Write Δφ for the phase difference between F and Y at each R. The
[desktop calculation](../../../crates/rexafs-gui/src/rmc_fitting/range_residual.rs)
uses the identity

```text
|F − Y|² = (|F| − |Y|)² + 2 |F| |Y| (1 − cos Δφ).
```

After summing and dividing by the measured power at 4–5 Å, the first
term contributed 4.74 percentage points and the phase term contributed
18.76. Phase accounted for 79.8% of the error. A plot of |χ(R)| alone
omits this information. An energy shift changes the theoretical wave
number, so a fixed shift can leave a phase mismatch even when the
first peak is well reproduced.

[![Cu Fourier magnitude, real component, complex residuals and retained energy shift](energy.png)](energy.png)

The [replay](energy.py) starts at +7 eV with S₀² = 1 and changes only
the energy policy or pass limit. It uses a 5.2 Å path radius, up to
four legs for scoring, pair and triangle derivatives, seed 20260918,
a 16-step initial fit and up to 64 trial moves per extra pass. There
are no subsequent Monte Carlo moves. Each row is one release process
on the same ten-core M4 with ten workers and a 256 MiB cache budget.

| ΔE₀ policy | Extra passes tried | Retained ΔE₀ | Objective | 1.15–5 Å | 4–5 Å | 4.5–5 Å | Time | Peak resident memory |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Fixed | 4 | +7.0 eV | 0.019392 | 4.71% | 23.50% | 37.72% | 74.1 s | 478 MiB |
| Refine | 4 | +5.0 eV | 0.010087 | 2.11% | 9.56% | 14.12% | 116.1 s | 791 MiB |
| Refine | 8 | +4.9 eV | 0.007107 | 1.42% | 6.10% | 8.53% | 206.5 s | 830 MiB |

With **Refine**, check 0 used +6.8 eV. The blue circle marks the
four-pass result. In the longer run the upper limit was 32 passes.
The first seven improved the score. The eighth and its shorter retries
failed to improve it, leaving the seventh result in place. The same
energy checks and scores occurred up through pass four in both runs.
The shaded band marks 4.5–5 Å. The final curve still misses part of
the minimum around 4.4 Å. These results alone cannot distinguish a
calibration error from changes in atomic distances.

The [measurements](energy.csv) include a second pair starting at 0 eV.
With four passes, refinement changed the objective from 0.025206 to
0.010034 and the full residual from 3.17% to 2.01%. The 4–5 Å residual
**increased** from 8.11% to 8.98%. The objective weights the full window,
so a single region can get worse. The fixed and refined runs took 78.2 s
and 107.3 s. Compare within each pair. The 0 eV controls use the Python
normalization. The +7 eV cases reproduce the desktop weight, which
differs in the last few digits. This can affect the path through the
optimization. Timings include preparation and exclude writing the result.

The CSV stores residuals and the phase share as fractions. The script
checks the energy history, retained score and input settings, recomputes
the residuals from χ(k) and measures displacements from the starting
coordinates. Omit `--binary` from the command below to audit an existing
output directory. Use a new filename for `--plot` or omit that option.

## Displacement limits

The [nine fits](displacement.csv) use the three seeds above, a 5.2 Å path
radius and four extra passes. Only the seed and the displacement limit
vary. The limit applies to each atom relative to the initial coordinates,
including during refinement. The first atom stays fixed. The table gives
the median of each quantity over the three seeds.

| Limit | Objective | 1.15–5 Å | 4–5 Å | 4.5–5 Å | Sites at limit | Shortest Cu–Cu | Shell variance |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 0.20 Å | 0.025220 | 3.17% | 8.11% | 8.49% | 92 | 2.307 Å | 0.01751 Å² |
| 0.25 Å | 0.017624 | 2.91% | 11.20% | 14.74% | 77 | 2.225 Å | 0.02419 Å² |
| 0.30 Å | 0.015899 | 2.80% | 11.87% | 15.61% | 40 | 1.970 Å | 0.02950 Å² |

At each seed, both larger limits lowered the tapered objective and
increased residual power at 4–5 Å relative to 0.20 Å. The wider bounds
also allowed shorter Cu–Cu distances. These results support keeping the
0.20 Å desktop default for this example. An unbounded fit was not tested.

The [calculation](displacement.py) counts a site within 10⁻⁸ Å of its
limit as capped. It uses the nearest periodic image of each distinct pair
and computes the population variance of distances below 3.1 Å. At 0.30 Å
the set of such pairs changed for two seeds. The CSV reports the number
entering and leaving, raw root mean square shifts over all 256 sites and
residual fractions before multiplication by 100. The 5–6 Å values probe
the same spectrum outside the fit window. They are not independent data.

## Desktop progress through 5 Å

This earlier walkthrough used a fixed shift of 0 eV. Its screenshots
predate the separate full-range and outer residuals and the energy
readout. In the [desktop workflow](../../rmc-desktop-workflow.md#following-a-gradient-fit),
the [measured spectrum](desktop-input.png) appears as soon as the fit
starts. The left plot below records full checks. On the right, the
experimental Fourier magnitude is blue and the best calculation is green.

[![A live fit with three of four extra passes complete](desktop-progress.png)](desktop-progress.png)

At 95 seconds the fourth pass had scanned 199 of 256 absorber sites and
completed 21,504 derivative calculations. At 105 seconds the app was
[checking the full spectrum](desktop-check.png) and had calculated 170
of 256 sites. Both views show check 4 and a best objective of 0.029176.
The new trial did not replace the best curve until check 5 finished.
These screenshots show a desktop walkthrough with other processes running.
Use the matched runs below for timing.

This desktop run used one start, seed 20260918, a 5.2 Å path radius, up
to four legs and a 512 MiB cache. The [saved report](desktop/gradient-fit.json)
contains six full scores. The objective fell from 3.992963 to 0.185261
after the starting fit, then to 0.045608, 0.031709, 0.029176 and 0.025180.
The [best coordinates](desktop/best.extxyz) have 111 sites at the limit.
The [fit in k](desktop/fit-k.csv) and [complex Fourier values](desktop/fit-r.csv)
give residual powers of 3.3265% at 1.15–5 Å and 9.3523% at 4–5 Å.

The earlier desktop build used for comparison shows the same final
residuals in **High R**. It predates the **Gradient progress** tab.

[![Magnitude and complex difference near the upper end of the fit](desktop-high-r.png)](desktop-high-r.png)

Starting again cleared the preview. Cancelling restored the preceding
result. Opening its checkpoint recovered the [six checks](desktop-history.png).
With and without the preview, the same saved desktop input produced
byte-identical exported spectra, gradient reports and best coordinates.
After adding the detailed counters, the complete numerical checkpoint
also matched the run before the preview was added.
The desktop project and the command-line fixture below differ slightly
in processing metadata and numerical normalization. Their trajectories
diverged on the second extra pass. The desktop example is separate from
the matched timing comparison.

## Matched comparison with conventional RMC

[![Cu fit and best objective with elapsed time](copper.png)](copper.png)

| Method | Elapsed time | Best objective | Residual power at 4–5 Å | Sites at limit |
| --- | ---: | ---: | ---: | ---: |
| One gradient start and four corrections | 110.49 s | 0.025206 | 8.11% | 140 |
| Conventional RMC, 10,000 moves | 1,188.34 s | 0.076244 | 15.85% | 0 |

In this [matched pair](matched.csv), conventional RMC reached 0.280499
after 746 moves by the time the gradient fit finished. The
[complete trajectory](moves.csv.gz) contains all 10,000 attempts.
RMC accepted 3,937 moves, including 1,639 uphill. Its final improvement
came at attempt 9,977. The gradient fit used 9.3% of the elapsed time
and finished with a 66.9% lower objective. This compares two fixed budgets.
The chain did not reach the same objective. Its last improvement near
the end of the run warrants longer independent chains for sampling.
The gradient result has more sites at the movement limit and a higher
residual outside the fit at 5–6 Å (68.25% versus 62.50%). Check these
tradeoffs before inferring a physical structure.

The outer band also depends on the interval. Most of the gradient's
advantage came from 4–4.5 Å, where residual power fell from 24.45% to
7.71%. At 4.5–5 Å, conventional RMC was slightly better, 7.74% versus
8.49%. Inspect the complex residual plot before treating the whole outer
band as equally well described.

Recomputing the two best structures after clearing all path snapshots
gave identical χ(k) values at every k point. The electronic reference
remained fixed. In another pair with seed 20261918 the gradient fit took
120.19 seconds and reached 0.025744. The conventional run reached
0.273113 after 775 moves in the same time. That second control stopped
after 1,000 moves.

The [probe](probe.py) logs proposals, derivative construction, full checks
and the best and current objectives after each conventional move. Both
algorithms use a 512 MiB cache to retain all 256 absorber snapshots. This
budget is distinct from total resident memory. The [checker](matched.py)
requires identical measurement, calculator identity, initial state, settings,
seed and checkpoint version. It reconstructs the score from the stored
spectrum every 100 conventional moves and validates the physical limits.
The conventional control uses one atom at a time and the same original
10,000-attempt cooling schedule. It reuses unaffected calculations while
scoring each admissible proposal. It can accept uphill moves. The gradient
method moves several atoms together and retains only improvements after
rechecking the full score.

**Costs on seed 20260918.** The first checked trial and four corrections
took 110.49 seconds. The five full trial calculations took 42.40 seconds
in total, averaging 8.48 seconds. Derivative builds took 60.76 seconds,
including 3.08 seconds for the symmetric starting crystal. The 253 timed
local steps, excluding the initial symmetry perturbation, took 0.386 seconds
in total, with a median of 1.49 ms. These costs apply to this model and
hardware. Dividing the cost of a full check by the cost of a local trial
does not give a speedup for the whole fit. The [pass log](checks.csv)
uses displacements relative to each pass's starting structure. Two allowed
positions can be up to 0.4 Å apart.

**Early recalculation test.** In a separate [paired trial](refresh.csv)
with seed 20261918, only the first three local solves changed. The first
accepted move, 0.04 Å root mean square motion, 0.08 Å maximum motion and
a schedule of 3, 6 and 12 accepted moves all triggered earlier checks.
The ordinary run produced 8.80% residual power at 4–5 Å, compared with
11.98%, 9.54%, 9.29% and 11.35% respectively. Earlier checks reduced
elapsed time on that seed, with differences in the number of full retry
calculations. This one trial does not justify a new automatic threshold.

## Shorter-range and synthetic controls

The [six-seed runs](copper.csv) used the original 4 Å fit and path radii.
With four corrections the median score changed from 0.039065 for pairs
alone to 0.031916 for pairs and triangles. The median times were 2.65 and
9.00 seconds. At the starting crystal all varying multiple-scattering
paths within 4 Å are triangles. The staging control used only pairs for
the first solve and all orders for subsequent passes. It is a validation
experiment, separate from the application choices.

[Noise controls](noise.csv) cover the [six synthetic structures](../2026-12-28-gradient/refinement.md)
with the same three-leg limit, 324 inputs and two pass limits per method.
Here all paths means pairs and triangles. At noise 0.005 in k²χ and four
corrections, the median paired ratio of held-out loss to the single-scattering
baseline was 0.949, with 105 of 144 cases improving. The median ratio for
pair-distance root mean square error was 1.002. At noise 0.05 those ratios
were 0.999 and 1.030. Spectral improvement alone did not establish improved
coordinate accuracy. The repeated draws reuse six geometries.

## Reproduce the comparisons

Use Rust 1.98.1, Python 3.12, NumPy and Matplotlib. The memory recorder in
[compare.py](compare.py) expects macOS `/usr/bin/time -l`. Use an empty
output directory. Set the same Cargo environment used for a normal build.
The [control builds](controls.py) use private source copies and the locked
dependencies. Run a release build first to populate Cargo's offline cache.

```sh
d=doc/validation/2026-12-28-path-gradients
out=$(mktemp -d)
export RAYON_NUM_THREADS=10 REFEFF_CACHE=audit
cargo build --release --locked -p rexafs --features refeff-runner \
  --example rmc_gradient --example rmc_hypotheses
bin="$PWD/target/release/examples"
python3 "$d/inputs.py" "$out/data" --write
python3 "$d/energy.py" "$out/energy" --binary "$bin/rmc_gradient" \
  --plot "$out/energy.png" > "$out/energy.csv"
python3 "$d/probe.py" "$out/probe"
python3 "$d/controls.py" "$out/controls"
python3 "$d/compare.py" "$out/short" --binary "$bin/rmc_gradient" \
  --controls "$out/controls/rmc_controls" --radius 4 --seeds 6 \
  --passes 0 4 --modes single double important all staged
for pass in 0 4 32
do
  "$bin/rmc_gradient" --single-double "$out/data/input-5.2.json" 16 0 \
    20260918 - "$pass" > "$out/fit-$pass.json"
done
python3 "$d/high_r.py" "$out"/fit-*.json
python3 "$d/displacement.py" "$out/bounds" --binary "$bin/rmc_gradient" \
  > "$out/displacement.csv"
for radius in 5.6 6.0
do
  "$bin/rmc_gradient" --single-double "$out/data/input-$radius.json" \
    16 0 20260918 - 4 > "$out/wider-$radius.json"
done
python3 "$d/high_r.py" "$out"/wider-*.json
```

The displacement command runs all nine fits, including the 0.20 Å
four-pass controls with seeds 20261918 and 20262918. To check saved
outputs without refitting, omit `--binary` and supply the same bounds
directory. The following uses the larger cache.

```sh
request="$out/data/matched.json"
probe="$out/probe/rmc_probe"
python3 "$d/refresh.py" "$out/a" --binary "$probe" --input "$request" --modes reference
python3 "$d/refresh.py" "$out/b" --binary "$probe" --input "$request" \
  --seed-index 1 --modes reference every rms peak short
PROBE_MODE=reference "$probe" "$request" 0 10000 20260918 \
  > "$out/rmc.json" 2> "$out/rmc.log"
python3 "$d/matched.py" "$out/a/reference.json" "$out/rmc.json" \
  --trajectory "$out/moves.csv.gz" > "$out/matched.csv"
python3 "$d/high_r.py" "$out/a/reference.json" "$out/rmc.json" \
  --plot-data "$out/spectra.json"
python3 "$d/figure.py" "$out/matched.csv" "$out/moves.csv.gz" \
  "$out/spectra.json" "$out/copper.png"
"$out/controls/rescore" "$request" "$out/a/reference.json" "$out/rmc.json" \
  > "$out/rescored.json"
python3 "$d/matched.py" "$out/a/reference.json" "$out/rmc.json" \
  --rescored "$out/rescored.json"
```

For each [noise comparison](verify_noise.py) use a fresh folder. The
original studies use NumPy 2.0.2. Omit `--binaries` to check saved results.

```sh
old=doc/validation/2026-12-28-gradient/refinement.py
python3 "$old" "$out/single" --binaries "$bin" --paired-single
python3 "$old" "$out/triangles" --binaries "$bin" --all-paths
python3 "$old" "$out/top" --binaries "$bin" --important-paths
python3 "$d/verify_noise.py" "$out/single" "$out/triangles" "$out/top" \
  --summary "$out/noise.csv"
```
