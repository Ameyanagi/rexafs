# Inspect and reopen fitted structures

Use the [desktop workflow](../../rmc-desktop-workflow.md) for a measured
fit. The separate [candidate comparison](../../rmc-gradient.md#inspect-sizes-shapes-and-coordinates)
uses the Rust examples and synthetic observations. It requires a set of
candidate structures and a noise model.

## Measured copper at 150 K

The saved [copper structure](copper-best.extxyz) comes from a 256-site
periodic cell with a 14.46152 Å side. The fit used the 1.15–4 Å interval,
5.2 Å path radius, four-leg scoring, single and double scattering in the
gradient, and seed 20260918. This export check used the shorter Fourier
interval. The [separate 5 Å benchmark](../2026-12-28-path-gradients/README.md)
compares fit quality with time under controlled conditions.

1. Open **RMC → Results → Structure**. Compare **Initial**, **Best** and
   **Current** after pausing or finishing the run. **Best** minimizes the
   recorded objective. **Current** holds the configuration for continuing
   the chain. An accepted uphill move can separate them.
2. Select **Save structure…** and keep the `.extxyz` extension. Use
   `.xyz` for programs that read only the species and Cartesian coordinates.
3. In ReShiki 0.18.0, open **3D Studio → Import** and select the Extended
   XYZ file. The inspector shows 256 copper atoms and a cubic periodic cell
   with side 14.462 Å after rounding. The general Open command leads to the
   drawing workflow.
4. In reXAFS, choose **Shell and angles**, select Cu–Cu–Cu and measure
   with a 3.1 Å upper cutoff. Use **Export result…** for both the structures
   and the shell tables. The [checker](verify_copper.py) reads the coordinates
   independently with [ASE](https://docs.ase-lib.org/ase/io/formatoptions.html#extxyz).
   It reconstructs the periodic distances, coordination, angle bins, radial
   distribution and displacement from the original positions.

[![Save the selected structure](save-structure.png)](save-structure.png)

[![The exported Cu cell in ReShiki 3D Studio](reshiki-cell.png)](reshiki-cell.png)

The same frame is available as [plain XYZ](copper-best.xyz). Use the
Extended XYZ file above for periodic measurements. The export includes
the [selection and units](shell-method.json), [shell summary](shell-summary.csv)
and [binned angles](shell-angles.csv).

[![Shell measurements for Cu neighbors within 3.1 Å](shell-angles.png)](shell-angles.png)

All three frames have 12 neighbors per absorber in this shell. There are
256 × 12 × 11 / 2 = 16,896 unordered pairs of neighbor directions. Each
angle is measured at the central absorber, with each pair counted once.
Values below use the complete set of centers. The displacement is the
root mean square over all atoms after subtracting the mean translation.
The summary also reports the largest shift after this subtraction.
It can exceed 0.20 Å because the fit applies the limit before centering.

| Frame | Objective | Mean distance (Å) | Distance variance (Å²) | Mean angle (°) | Displacement (Å) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Initial | 3.434485 | 2.556460 | 0 | 98.182 | 0 |
| Best | 0.032244 | 2.561969 | 0.017365 | 97.609 | 0.154349 |
| Current | 0.055364 | 2.561726 | 0.013282 | 97.615 | 0.145315 |

The initial gradient fit remained the best over 10,000 further moves.
The current configuration had a higher objective and a narrower shell.
The run still showed changes in its residual trend. These values summarize
individual configurations. They do not separate static and thermal disorder
or establish uncertainties for the material. See the
[discussion of EXAFS distance distributions](https://journals.iucr.org/s/issues/2015/05/00/hf5286/index.html).

## Candidate models on simulated observations

[Generate and check the examples](models.py) with two finite Cu₁₃ motifs,
two finite Cu₁₉ motifs and three periodic Cu₈Pd₂₄ decorations. The swap
exchanges one Cu site with a neighboring Pd site. The alloy calculations
recompute the absorber indices and electronic inputs. Periodic atom counts
describe a cell, so particle-number estimates are disabled for these alloys.

Each [generating structure](../../../crates/rexafs/examples/rmc_hypotheses.rs)
has one synthetic spectrum at 71 wave numbers from 3 to 10 Å⁻¹. We fitted
two libraries to independent training draws with a Gaussian standard
deviation of 0.005 Å⁻² in k²χ. Each candidate used three starts. We froze
the spectra and coordinates before evaluating a separate noise draw at
two scales, 0.005 and 0.05 Å⁻². The scales are paired and the structures
share a displacement seed. All forward calculations used a 5.6 Å path
radius and up to four legs. The local derivatives used pairs and triangles.

The model priors give equal weight to the labels within each task and
equal weight to the two libraries. The winning label pools both libraries.
Its displayed geometry is the file with the larger joint probability for
that label. Check the absolute fit of that file as well as the relative
weights. A chi-square upper tail below 0.001 flags a poor fit under the
assumed errors. A model can rank first by a wide margin and still fail
this test. The [independent calculation](verify_models.py) enumerates the
allocation grid with NumPy and checks the tails with SciPy.

The generating label ranked first in all 14 comparisons. At 0.005 Å⁻²
**all seven winning geometries failed the absolute fit check**. At
0.05 Å⁻² the four finite particles and the random alloy passed this check.
The ordered and swapped alloys failed. These paired examples cannot
establish a recovery rate or identify a unique geometry. For example, the
two fitted Cu₁₃ icosahedra received about 59% and 41% of the posterior
probability at the higher noise level.

The files below come directly from the higher-noise reports. Library and
structure indices start at zero. The joint probability refers to that
library and label together. Coordinates are in Å. Use Extended XYZ to
retain the alloy's periodic cell.

| Held-out case | Library | Structure | Joint probability | Fit p-value | Coordinates |
| --- | ---: | ---: | ---: | ---: | --- |
| `Cu13-icosahedron-test-0.05` | 1 | 1 | 58.67% | 0.966 | [XYZ](Cu13-icosahedron.xyz) · [Extended XYZ](Cu13-icosahedron.extxyz) |
| `Cu19-octahedron-test-0.05` | 0 | 2 | 98.84% | 0.0873 | [XYZ](Cu19-octahedron.xyz) · [Extended XYZ](Cu19-octahedron.extxyz) |
| `Cu8Pd24-swapped-test-0.05` **Poor fit in both libraries** | 0 | 1 | ≈100% | 3.27 × 10⁻⁶⁴ | [XYZ](Cu8Pd24-swapped-poor-fit.xyz) · [Extended XYZ](Cu8Pd24-swapped-poor-fit.extxyz) |

Opening the first Extended XYZ file in ReShiki 3D Studio gave a 13-atom
finite cluster. The displayed bonds reflect the editor's bonding rules.

[![Cu₁₃ candidate in ReShiki 3D Studio](reshiki-particle.png)](reshiki-particle.png)

In [models.csv](models.csv), `legs` is the maximum number of path legs,
`noise` is the standard deviation in k²χ and `correct` compares `winner`
with `truth`. The unitless probabilities `p_true`, `library_probability`
and `joint_probability` refer to the generating label, selected library
and selected geometry, respectively. The `poor_fit` flag uses
`winner_fit_p` with 71 degrees of freedom.
Very small tails can round to zero. For the generating label in
the selected library, `truth_rms_sigma` measures the root mean square
difference from the noise-free spectrum in units of the observation error.
In both CSVs, `error` is the largest absolute difference in probabilities
or fractions from the independent calculation. It was below 7 × 10⁻¹⁵.

### Particle-number conversion control

We mixed equal shares of the normalized Cu edge from the Cu₁₃ cuboctahedron
and Cu₁₉ octahedron in library 0 trained on the cuboctahedral example.
We added Gaussian noise of 0.05 Å⁻² in k²χ. With equal edge step per atom,
50% of the edge corresponds to (1/13) / (1/13 + 1/19) = 19/32 = 59.375%
of the particles being Cu₁₃. Both fractions are dimensionless.

The prior assigned half its mass to the four single structures and half
to the six pairs, equally within each group. Each pair had uniform mass
over its positive edge allocations. We [converted each allocation](../../rmc-gradient.md#inspect-sizes-shapes-and-coordinates)
before averaging, including absence and pooling shapes within each size.
At all three grid resolutions the posterior means for Cu₁₃ were 51.84%
of the edge and 61.09% of the particles. With 400 edge units, the central
95% posterior interval by number was 53.96–68.00%. This interval depends
on the frozen spectra, priors and assumed noise. The control provides no
estimate for a measured sample.

In [mixture.csv](mixture.csv), `denominator` gives the number of edge
units. The Cu₁₃ number fractions `truth`, `prior` and `mean` are the input,
prior mean and posterior mean. The `low` and `high` columns give the 2.5%
and 97.5% quantiles. Their difference is `width`. The largest possible
change by number for a one-unit edge transfer (`step`) fell from 1.45 to
0.365 percentage points as the denominator rose from 100 to 400.

## Reproduction

Use Python 3.12 with ASE, NumPy and SciPy. The first command takes the
folder written by **Export result…**, including the measured shell. The
remaining commands create new synthetic inputs and check the output.
Use a fresh directory for each run. Omit `--bin` to check an existing run.

```sh
d=doc/validation/2026-12-28-structures
python3 "$d/verify_copper.py" "$exported_folder"
cargo build --locked --release -p rexafs --features refeff-runner \
  --example rmc_hypotheses --example rmc_ensemble --example rmc_posterior
out=$(mktemp -d)
python3 "$d/models.py" "$out/models" --bin "$PWD/target/release/examples"
python3 "$d/models.py" "$out/models"
```
