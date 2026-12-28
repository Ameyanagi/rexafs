# rexafs 0.2.18 qualification

The [release notes](../../release-notes-0.2.18.md) describe the user-facing
changes. This record distinguishes local development checks from validation
of the tagged artifacts.

## Changes to review

- The [application audit](../2026-12-27-app-audit/fixes.md) and
  [desktop evidence](../2026-12-28-desktop/README.md) cover processing,
  fitting, navigation, numeric entry and dependency updates in
  [PR 245](https://github.com/Ameyanagi/rexafs/pull/245).
- The [intermediate native replay](../2026-12-28-refeff/README.md) covers
  the ReFEFF 0.5.0 integration. Both the desktop and the browser
  scattering preview now use 0.6.0.
- The [gradient validation](../2026-12-28-gradient/README.md) separates
  experimental fit benchmarks from measurements simulated to test the
  statistical assumptions.

## Native dependencies

The [workspace](../../../Cargo.toml) pins the native EXAFS calculation
to [ReFEFF 0.6.0](https://github.com/Ameyanagi/refeff/releases/tag/v0.6.0).
The published wrapper and its four numerical and input crates identify
[`6b553e8f`](https://github.com/Ameyanagi/refeff/commit/6b553e8fbd683fd088d6b6572708275c7a01dbef)
as their source. The component versions differ from the wrapper version.
We checked the five crate archives against the registry index checksums
and compared every packaged file under `src/` with the tagged source.
All 681 files matched. See the [resolved dependencies](../../../Cargo.lock).

| Package | Registry version | Source files |
|---|---:|---:|
| refeff | 0.6.0 | 1 |
| refeff-core | 0.5.0 | 368 |
| refeff-io | 0.5.0 | 243 |
| refeff-linalg | 0.5.0 | 11 |
| refeff-engine | 0.5.0 | 58 |

## Project compatibility

The 0.2.18 desktop writer generated a
[linked and embedded pair](../../../crates/rexafs-gui/tests/fixtures/projects/README.md)
using project format 1. The fixture check verified all 58 stored samples.
The release-mode desktop test
`every_release_fixture_loads_saves_and_reopens_without_losing_state`
passed on Apple Silicon. Older files and their checksums are unchanged.
The project format and the scattering calculator's identity have different
roles. A project saved with an older calculator can be inspected and
exported. Continuing an existing trajectory requires its original
calculator. See [opening an older checkpoint](../../rmc-desktop-workflow.md#opening-an-older-checkpoint).

## Review and measurement scope

The independent reviews covered cancellation before the first checkpoint,
score continuity across restart, hard constraints, signed structural energies,
the role of priors and the difference between posterior and confidence
intervals. The [desktop walkthrough](../2026-12-28-gradient/README.md#desktop-walkthrough)
checks actual packaged windows and exported data. Those local builds carry
test bundle identities so that they keep their own projects and recovery
files. These checks do not qualify an installer or its signing identity.

## Local checks

The Apple Silicon tests used the native application sources at
[`fa5026b9`](https://github.com/Ameyanagi/rexafs/commit/fa5026b964a23098e71cfb603eea09f6a0b209d9).
The test groups overlap. The counts describe each invocation separately.

| Scope | Passed | Ignored |
|---|---:|---:|
| Core crate with default features, including documentation tests | 541 | 3 |
| Release build with `refeff-runner`, library, RMC tests and selected examples | 433 | 0 |
| Release build with both native runners, `feff10_s02k_parity`, `refeff_runner` and `rmc_refeff` | 14 | 0 |
| Release build with `ndarray-compat`, library and two Fourier transform test suites | 308 | 0 |
| Release build of the desktop binary's test suite | 945 | 13 |

The default build and the ReFEFF build passed Clippy with warnings denied.
The local Mac package passed the copper spectrum processing check and the
first-shell calculations with ReFEFF and FEFF10. The workspace dependency
check passed the advisory and license rules with all features enabled.
Cargo Deny reported a missing license expression in the manifest of
`gpui_util` 0.1.0.

The optional array backend exposed a compiler warning in
[`range_adjustments`](../../../crates/rexafs/src/xafs/xasspectrum.rs).
After [moving the buffer into the branch that uses it](https://github.com/Ameyanagi/rexafs/commit/4a23fa54f7d19361609f3535b88daa7b7c5a3791),
both release-mode library suites passed without that warning. The 298
legacy backend tests check that normalization reports no range changes.
The 336 tests with ReFEFF include a new check that the default backend
reports a shortened fit window only after calculation. This change leaves
the RMC worker and gradient benchmarks unchanged.

Cargo packaged the core crate from
[`a62447bc`](https://github.com/Ameyanagi/rexafs/commit/a62447bc4bff8401cd3a5b1d54ef65e770b321c8)
and built the extracted source. The archive contained 476 files, including
the gradient and phase examples. The normalized manifest pins ReFEFF
to 0.6.0. This check precedes the tagged build used for publication.

Maturin 1.17.1 built a local Apple Silicon wheel for the CPython stable
application binary interface starting at Python 3.10. We installed it
in an isolated Python 3.12.15 environment. With NumPy 1.26.0 and again
with 2.5.5 the [wheel check](../../../scripts/check-python-wheels.py)
verified the installed bytes and the [Python suite](../../../py-rexafs/tests)
passed 39 tests and 41 subtests. The [Pyright check](../../../js-rexafs/test/python-editor.mjs)
also verified completion, signature defaults and hover text.

After updating the API version labels, we rebuilt the wheel from the
sources in [`c9eff886`](https://github.com/Ameyanagi/rexafs/commit/c9eff8869cac7902cf6b443a897bb6276011f621).
The installed wheel passed the same tests with NumPy 2.5.5, including
editor checks. We checked the runtime help for `XrayFFTF.dk` and
`XrayFFTR.dr` against the new labels.

## Browser checks

The [release manifest](../../../website/src/data/refeff-release.json) pins
the WebAssembly archive, extracted module and accompanying notices.
The archive version is 0.6.0. Its command-line component reports 0.5.0.
The [reference record](../../../website/tests/fixtures/refeff-0.6.0/provenance.json)
identifies the serial native executable, input and comparison rule.
The historical ZnSe example includes a krypton scatterer. It serves as
a software regression check.

The [scattering test](../../../website/tests/browser/scattering.spec.ts)
compared all 4,010 numbers in the two files downloaded from Chromium
with a separate native run. For each native value `x`, the absolute
difference had to be at most `5e-8 + 5e-5 × abs(x)` in that column's
units. All values passed. The largest difference used 41.9% of its
allowance. Of the 1,604 numbers in `chi.dat`, 246 differed from native.
Of the 2,406 in `xmu.dat`, 933 differed. The two files matched the
Node.js WebAssembly outputs byte for byte. See the [desktop result](scattering-desktop.png)
and [narrow layout](scattering-mobile.png).

The [input test](../../../website/tests/browser/browser-app.spec.ts)
selected two matching HDF5 channels and tried to replace them with
incompatible arrays. Processing stayed disabled until the tester restored
the applied selection. The [restored scan](dataset-selection.png)
contained 601 samples. The downloaded provenance recorded both selected
dataset paths and their energy and signal assignments. The narrow
screenshots use a 390 × 844 CSS pixel Chromium viewport on a Mac.

Both the site root and the `/rexafs` deployment passed the type checks,
23 site tests and 25 browser tests. The API generators passed eight tests
and rebuilt both reference channels. The source Rust API passed with
missing documentation and broken internal links treated as errors.
The citation index includes the gradient guide and phase averaging source.
Separately, the JavaScript package passed 41 tests and a consumer
installed and exercised the locally packed 0.2.18 tarball.

After regenerating the versioned reference pages we ran the generator
tests, Rust reference build, JavaScript package suite and the full
`/rexafs` site checks again. All passed. The browser scattering output
files `chi.dat` and `xmu.dat` matched the WebAssembly command-line run
byte for byte.

## Documentation corrections

The following differences surfaced while checking examples, version labels
and links against the implementation and earlier release tags.

- The [library overview](../../../crates/rexafs/README.md) described
  evolutionary controls as Rust-only. The desktop has genetic and hybrid
  modes. The [desktop](../../rmc-desktop-workflow.md) and [Rust](../../rmc.md)
  guides now distinguish the 0.2.11 search controls from the optional
  gradients in 0.2.18. The [spectrum input](../../rmc-spectrum-input.md) and
  [experimental basis audits](../../rmc-adaptive-audits.md) were present in
  0.2.10.
- The [acceleration guide](../../rmc-acceleration.md) named an older GENFMT
  function. The [prepared calculator](../../../crates/rexafs/src/xafs/rmc/prepared.rs)
  uses `GenfmtOrdinaryPathEvaluator`. The [runner guide](../../../crates/rexafs/doc/feff-fitting-mvp.md)
  and [dependency notes](../../dependencies.md) now distinguish the
  ReFEFF 0.6.0 wrapper from its 0.5.0 components.
- The [measurement reader](../../measurement-reader.md) shipped in 0.2.6.
  The desktop added multi-file review in 0.2.8, cross-scan selection in
  0.2.9 and skipping pending files in 0.2.11. We corrected the guide's
  links and the older [settings migration](../../migration.md) labels.
- Several guides still called shipped behavior unreleased. These included
  [MBACK](../../mback-normalization.md) and its editable edge estimate,
  [Series and Live](../../series.md), [processing range feedback](../../processing-theory.md),
  [cluster radius](../../structure-depth-view.md), [composed figures](../../publication-export.md)
  and [FEFF data in linked projects](../../project-compatibility.md).
  We preserved the build identities in historical validation records.
- The 0.2.18 editor help now identifies the new zero-width Kaiser–Bessel
  behavior, fit grid defaults, dependent parameters, normalization provenance
  and measurement inspection methods by version. The [fitting](../../fitting-statistics.md),
  [Live](../../live-acquisition.md), [Series](../../series-fitting.md) and
  project guides similarly identify the changes in 0.2.18.
- The [documentation index](../../README.md) previously described its
  inventory as exhaustive despite missing entries. It now explains the
  inventory's role in website maintenance. At source qualification the
  website still named 0.2.16 as stable, while the latest GitHub release was
  0.2.17. Stable links and package references follow artifact verification.

## Release and publication

[PR 246](https://github.com/Ameyanagi/rexafs/pull/246) prepared the release on
`dev`. [PR 247](https://github.com/Ameyanagi/rexafs/pull/247) promoted the
same tree to `main`. The annotated tag [v0.2.18](https://github.com/Ameyanagi/rexafs/releases/tag/v0.2.18)
identifies [commit `34553faaec814f565bf7b58aa4aee216cec8090b`](https://github.com/Ameyanagi/rexafs/commit/34553faaec814f565bf7b58aa4aee216cec8090b).
GitHub published the stable release on 28 December 2026 at 14:56:44 UTC.

The [release workflow](../../releasing.md) produced these records.

| Stage | Evidence |
|---|---|
| [Tagged build](https://github.com/Ameyanagi/rexafs/actions/runs/52309876178) | All 30 jobs passed. The build manifest identifies the unsigned Mac archive, Windows and Linux artifacts and six registry packages. |
| [Mac signing and notarization](https://github.com/Ameyanagi/rexafs/actions/runs/52318718376) | The signing record identifies the tagged build and input archive. The signed DMG and ZIP have separate distribution checksums. |
| [Release draft](https://github.com/Ameyanagi/rexafs/actions/runs/52318721992) | The 22 public downloads matched the final file set, including the distribution manifest. |
| Registry publication | The [crates.io](https://github.com/Ameyanagi/rexafs/actions/runs/52319071133), [PyPI](https://github.com/Ameyanagi/rexafs/actions/runs/52319076001) and [npm](https://github.com/Ameyanagi/rexafs/actions/runs/52319081791) downloads matched the tagged build. |

See the [published artifact inventory](published-artifacts.md) for exact
checksums, signing and platform checks. The [consumer checks](published-consumers.md)
cover the released Rust, Python and JavaScript packages on Apple Silicon.
