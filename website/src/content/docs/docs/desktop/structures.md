---
title: "Structures and scattering paths"
description: "Choose structures, inspect an absorber and build a FEFF path model."
audience: user
---

A structure supplies the reference geometry for scattering calculations;
measured EXAFS supplies the observations used in fitting. Follow the **Fit**
stages: **Structure → Calculate → Paths → Model → Results**.

## Find a structure

**Since 0.2.10:** choose the database from the source menu at the top of the
Structure library. All five sources remain accessible in a narrow panel.

COD searches return up to 200 usable structures. A bare element such as `Cu`
matches compounds containing that element; use a formula such as `CuO` or a
COD ID to narrow the results. The client first retrieves IDs, then
loads metadata in small batches, so broad searches do not download every
matching record at once. This uses COD's documented
[ID-list and ID-query endpoints](https://wiki.crystallography.net/RESTful_API/).

Choose an offline **Curated** example, import CIF/XYZ, or search Materials
Project, AMCSD or COD. Connectivity, downloaded catalogs and credentials depend
on the source.
Materials Project credentials belong to computer settings, not the saved project.
Retain the structure's database identifier and attribution.

Select the absorber and edge, then check the lattice, coordination and occupancy
against your sample. The 3D inspection center can differ from the calculation
absorber; selecting an atom in the view does not change the calculation.

The desktop starts with an 8 Å cluster radius and accepts 2–12 Å. For periodic
CIF structures, it uses the majority species at a partially occupied site and
excludes hydrogen from the calculation cluster. These defaults do not simulate
a distribution of disordered or vacant sites. The separate display controls can
show a different neighborhood; confirm the calculated cluster before fitting.
See the [desktop cluster
construction](https://github.com/Ameyanagi/rexafs/blob/v0.2.4/crates/rexafs-gui/src/app/shell/structure_view.rs#L1088).

## Calculate and select paths

Choose the engine and cluster radius, then **Calculate paths**. The 0.2.18
desktop offers ReFEFF 0.6.0 and FEFF10. See the
[Windows ARM64 requirement](/docs/getting-started/install/#arm64-availability).
Record the engine and settings in your methods.

In Paths, use **First shell**, **To fit R max** or the importance filter as a
starting selection, then inspect individual paths. Single and multiple scattering
can contribute in the same R region. A large path count does not justify a large
number of independently fitted variables.

The **Importance ≥ 10 %** shortcut selects paths whose estimated amplitude is
at least 10% of the largest estimate in the collection. Importance comes from
the mean estimated amplitude over 3–12 Å⁻¹, scaled to 0–100. It is a path-selection
heuristic, not a fitted fraction, probability or statistical significance.
**To fit R max** includes paths with reference half-length up to the fit's R
maximum plus 0.3 Å; that margin is a UI choice, not a phase correction. Presets
apply to the visible calculation source and preserve selections from other
sources.
See the [path presets](https://github.com/Ameyanagi/rexafs/blob/v0.2.4/crates/rexafs-gui/src/app/shell/path_picker.rs#L60).

[![Full path selection view showing Cu geometry and shell-grouped scattering paths](/screenshots/0.2.11/paths.jpg)](/screenshots/0.2.11/paths.jpg)

*First-shell path selection. Full window, rexafs 0.2.11 on macOS; select to enlarge.*

### Recover a missing calculation

Since 0.2.17, **Fit → Paths** lists each calculation as a source. **FEFF
files missing** means rexafs cannot read one or more of that source's files.
This can happen after moving a linked project saved by an older release.
**Run fit** stays unavailable until you resolve the missing files, including
for a joint fit.

1. Select **Recalculate** on the affected source. If rexafs can read that
   source's `feff.inp`, it runs the input again. Otherwise, choose the structure
   in **Structure**, check the calculation settings and select **Calculate paths**.
2. Check the source list. rexafs reconnects the existing paths when every
   missing filename is present and the reference geometry agrees with the fit
   history, where recorded. It checks the half path length, degeneracy and
   number of legs. Parameter expressions, fit variables and joint assignments
   follow the restored paths.
3. If the calculation appears as a new source, review the differences before
   selecting replacement paths. To remove an obsolete source, choose **×**
   and confirm. This also removes its paths and any variables that the
   remaining model no longer uses.

See the [path controls](https://github.com/Ameyanagi/rexafs/blob/v0.2.18/crates/rexafs-gui/src/app/shell/path_picker.rs)
and [project storage options](/docs/desktop/projects/#raw-data-paths-or-embedded-originals).

## Path parameters

A model adds the selected path contributions,

$$\chi_{\mathrm{model}}(k)=\sum_{j=1}^{P}\chi_j(k;\boldsymbol\theta_j).$$

Here $P$ is the number of paths, $k$ is wave number in Å⁻¹, and
$\boldsymbol\theta_j$ contains the adjustable parameters for path $j$. Each
$\chi_j$ and their sum are dimensionless before k weighting. The contributions
include scattering amplitudes and phases from the chosen engine. The theory is
reviewed by [Rehr and Albers (2000)](https://doi.org/10.1103/RevModPhys.72.621).

| Parameter | Meaning | Units |
|---|---|---|
| $S_0^2$ | Amplitude reduction factor | Dimensionless |
| $\Delta E_0$ | Energy shift in the path model | eV |
| $\Delta R$ | Change from the path's reference half-length | Å |
| $\sigma^2$ | Mean-square relative displacement / disorder term | Å² |
| Path degeneracy | Number of equivalent paths in the reference calculation | Dimensionless |

For a single-scattering pair, the reported physical distance is
$R=R_{\mathrm{eff}}+\Delta R$, where $R_{\mathrm{eff}}$ is the reference path
half-length. A multiple-scattering half-length is not a single interatomic bond.
Expressions can share variables or constrain them across paths; use the full
covariance when propagating uncertainty through an expression. See
[fitting statistics](/docs/science/fitting-statistics/).

## Parameter templates

Inspect the Model template's values, bounds and expressions before fitting;
check that its constraints suit your material.

| Desktop choice | Parameters it creates or preserves |
|---|---|
| **Share by shell** (default) | One distance change and disorder variable per selected single-scattering shell; amplitude and energy shift are shared within each structure. |
| **Separate by path** | Each selected path has its own distance/disorder pair; amplitude and energy shift remain shared within each structure. This increases the number of fitted variables. |
| **Nearest shell** | Only the nearest selected shell's distance/disorder pair varies. Other paths use $\Delta R=0$ Å and $\sigma^2=0.003$ Å². The nearest selected shell need not be the first shell in the complete structure. |
| **Custom expressions** | Preserve the current model and edit the path expressions. Reusing a variable name shares that parameter. |

For **Share by shell**, a multiple-scattering path's distance change is the mean
of the shell distance-change variables associated with its recognized scatterers.
Its disorder term uses the outermost recognized shell's variable, rather than
the largest fitted disorder value. These are rexafs starting constraints; they
are not a physical derivation of correlated multiple-scattering motion. Examine
the generated expressions and replace them when your model needs different
constraints. **Apply template (replaces edits)** can overwrite manual model edits.
See the [desktop template chooser](https://github.com/Ameyanagi/rexafs/blob/v0.2.4/crates/rexafs-gui/src/app/shell/fit.rs#L650)
and [template implementation](https://github.com/Ameyanagi/rexafs/blob/v0.2.4/crates/rexafs/src/xafs/fitting/template.rs).

## Inspect the structure

**Structure display** contains atom/bond styles, absorber highlighting and view
effects. Center focus and depth cue help expose the neighborhood. Slice/depth
controls change what is visible; they do not remove atoms from the calculation.
A display bond is a geometric heuristic, not a bond-order measurement.

**From 0.2.15:** in Structure, **Structure display → Cluster radius** shares
Calculate's radius measured from the absorber in Å. Its default remains 8 Å and
its accepted range remains finite 2–12 Å. Committing zero or another invalid
value restores the last valid preview radius and shows an explanation, leaving
the preview and control available for the next edit. **Clear radius** separately
controls display fading. See the
[radius validation and candidate builder](https://github.com/Ameyanagi/rexafs/blob/v0.2.15/crates/rexafs-gui/src/app/shell/structure_view.rs).

Follow the [first-fit tutorial](/docs/desktop/fitting/) for a worked Cu example.
