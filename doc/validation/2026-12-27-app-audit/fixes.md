# Follow-up to the application audit

This is a record of unreleased changes following the
[original audit](README.md). Its [probes](probes.md) describe the earlier
behavior. The new regression tests use the corrected APIs and expectations.

## Checks by finding

| Findings | Change and regression check |
| --- | --- |
| 1, 3 | [Fit transforms](../../../crates/rexafs/src/xafs/fitting/transform.rs) infer spacing, account for the first coordinate and include every requested R bin within the supported grid. The 4 Å sine peaks at 3.98835 Å for automatic and explicit 0.025 Å⁻¹ spacing. Trimming the samples below the taper preserves the magnitude of 88.33 Å⁻³. The 8–12 Å interval gives 262 scalar residuals. |
| 2, 17, 21 | [Series tests](../../../crates/rexafs-gui/src/series_fits.rs) cover following each frame’s weight, explicit weights and missing paths. The worker prepares the frozen model once, fits bounded batches and keeps setup errors distinct from user cancellation. |
| 4, 5 | Both array backends use the [same window builder](../../../crates/rexafs/src/xafs/fourier_window.rs). Zero Kaiser–Bessel width selects an inclusive rectangle. [WebAssembly tests](../../../js-rexafs/test/processing.test.mjs) exercise a rejected narrow interval followed by a valid transform. |
| 6 | [Processing tests](../../../crates/rexafs/tests/processing_api.rs) cover method reuse. Imported methods preserve settings and discard calculated arrays. Older populated methods without edge-step provenance re-estimate that step on reuse. Exhaustive Rust literals for PrePostEdge now need edge_step_source. |
| 7, 18 | The [solver](../../../crates/rexafs/src/xafs/fitting/solver.rs) resolves expressions in the returned result and reuses invariant path and transform data. The Cu test gives 1.8 for twice an amplitude of 0.9. Trial residuals are checked against the full calculation. |
| 8, 12 | [Undo tests](../../../crates/rexafs-gui/src/app/shell/journal.rs) cover restoring a Live average with an existing durable identity and retaining the fit entry between edits. |
| 9–11 | [Save and exit decisions](../../../crates/rexafs-gui/src/app/shell/unsaved.rs) compare saved analysis revisions, account for active jobs and capture after path selection. [Updates](../../../crates/rexafs-gui/src/app/shell/updates_view.rs) capture recovery after downloading and recheck before restart. |
| 13 | [Comparison tests](../../../crates/rexafs-gui/src/app/comparison.rs) check deferred loading in Current scope, budget limits and retention of 1,152 traces when browsing cache entries are evicted. The retention test shares a processed fixture across keys. It does not measure peak process memory. |
| 14–16 | The [Live engine](../../../crates/rexafs-gui/src/live.rs) tracks committed rows and pending fits. [Running averages](../../../crates/rexafs-gui/src/live/averages.rs) reuse accumulated signals and rebuild affected groups on replacement. The [monitor](../../../crates/rexafs-gui/src/app/shell/live/monitor.rs) separates displayed curve revisions from changing counts and scopes summaries to the active model. |
| 19 | [Project tests](../../../crates/rexafs-gui/src/project/tests.rs) cover compact storage of repeated fit settings and frozen path files. Catalog paths are expanded during worker-side preparation. |
| 20 | The [browser worker](../../../website/src/browser/analysis.worker.ts) uses a small preview and requests diagnostics separately. The [binding](../../../crates/rexafs-wasm/src/lib.rs) passes selected arrays directly to JavaScript as independent typed arrays. |
| 22–24 | [Plot ranges](../../../crates/rexafs-gui/src/plot_ranges.rs) track live views, the [Live selector](../../../crates/rexafs-gui/src/app/shell/live/ui.rs) follows keyboard focus and [plots](../../../crates/rexafs-gui/src/plotting.rs) distinguish the fitted interval, selected trend point and missing values. |
| 25 | The [source packaging script](../../../scripts/build-python-sdist.py) stages the Python and core crates, keeps citationberg and checks the reduced dependency set against the repository lockfile. Use this script for release archives. Running maturin directly on the entire workspace can retain unused desktop patches and fail locked validation. |
| 26 | The [npm package check](../../../js-rexafs/verify-package.mjs) verifies both generated engines against the recorded inputs. [Tests](../../../js-rexafs/test/package-identity.test.mjs) change each Rust crate and generated output independently. The packed-package check imports both browser and Node entry points. |

## Diagnostic measurements

These local checks used the audit machine, an Apple M4 with 32 GiB of memory.
Other compilation jobs were active. The measurements describe these inputs
and builds only. The timings below preceded the [dependency refresh](../../dependencies.md).
They isolate the application changes with the original package versions.

### Fitting

The synthetic Cu test uses feffcu01.dat, 281 samples spaced by 0.05 Å⁻¹,
k = 2–11 Å⁻¹, R = 1–3 Å and weights 1 and 2. The input uses amplitude 0.9,
an energy shift of 1.2 eV and an added dimensionless signal of 0.001 sin(2.5k),
with the factor 2.5 in Å. The trust-region solver starts at 0.95 and 1.0 eV.
For the convention and weighting, see [fitting statistics](../../fitting-statistics.md).

Each time is the median of five fits following a warmup, using Rust 1.98.1
without optimizations. Allocation counts are calls to the system allocator
during the final fit. Fitted parameters, chi-square and covariance agreed at
printed precision for each fit space.

| Fit space | Earlier time | After changes | Earlier allocations | Allocations after changes |
| --- | ---: | ---: | ---: | ---: |
| k | 3.488 s | 0.372 s | 21,219 | 4,907 |
| R | 2.905 s | 0.662 s | 22,407 | 6,345 |
| q | 3.671 s | 0.828 s | 24,189 | 9,055 |

### Browser import

The [100,000-row probe](probes.md#javascript-and-webassembly) used the rebuilt
release WebAssembly under Node 24.22.1. In alternating fresh processes, read
either the full document or the preview after parsing the same eight columns.
The preview kept all eight columns, the original row count and three samples
per column. Heap changes are differences between consecutive snapshots.
They exclude parsing, rendering and any later garbage collection.

| Operation | Elapsed milliseconds in three runs | JavaScript heap increase |
| --- | --- | ---: |
| Full document | 79.56, 77.11, 80.81 | 6,577,168 bytes |
| Preview | 1.38, 1.01, 1.38 | 181,264 bytes |

### Series execution and retained projects

The [Cu timing probe](../../../crates/rexafs-gui/src/series_fits.rs) ran the
same prepared input with eight distinct frame identities. The serial run took
9.08 s and the two-frame batches took 4.03 s. Both returned the same frame
order and R factors. These times exclude model preparation.

The [large project test](../../../crates/rexafs-gui/src/series_measurements/tests.rs)
reused a 256-point synthetic spectrum to calculate 100,000 distinct measurement
rows. This isolates retained results from file parsing. A second
[storage test](../../../crates/rexafs-gui/src/project/tests.rs) saved two
cancelled 10,000-row fit runs sharing one 1 MiB path file. Cancelled rows do
not measure the cost of storing successful fit arrays. Each test ran in a
separate process. Maximum resident memory includes the test harness.

| Input | Project bytes | Save time | Reopen time | Maximum resident bytes |
| --- | ---: | ---: | ---: | ---: |
| 100,000 measurements | 84,535,807 | 10.83 s | 10.88 s | 361,955,328 |
| Two cancelled fit runs | 12,030,196 | 1.89 s | 1.39 s | 91,373,568 |

### Dependency checks

The [fixture generator](../../../crates/rexafs/tests/pythonscript/generate_test.py)
ran in a temporary copy with XrayLarch 2026.3.1. All three FEFF output tables
matched the retained 280-row arrays exactly. The repository fixtures were
left unchanged.

A separate Rust probe compared rand 0.9.5 with 0.10.5 and rand_chacha 0.9.0
with 0.10.1. For ChaCha8 seeds 0, 1, 42, 82 and 123456789 it sampled an index
from 0 through i and a unit-interval f64 for each i from 0 through 9,999.
After iteration 345 it restored the new generator from the old generator's
JSON state. All samples and subsequent shuffles of 150 integers matched.
This checks the draw patterns used in the [RMC implementation](../../../crates/rexafs/src/xafs/rmc/).

The [citationberg patch](../../../vendor/citationberg/SECURITY-PROVENANCE.md)
was tested in isolation with quick-xml 0.41.0 and 0.43.0 using the same
[CSL styles](https://github.com/citation-style-language/styles/tree/f4756f3aa53ec2dbeff347834fa05ba7050df1a3)
and [locales](https://github.com/citation-style-language/locales/tree/3d449eb4123edceeb380795f1e6137e6026801da).
Eight upstream unit tests passed on each version. The upstream all-styles
test stops at the first file that exceeds the existing 4,096-event limit.
A separate pass continued after each error and round-tripped each accepted
style through CBOR, a binary serialization format. Both versions accepted
2,738 of 2,873 top-level styles and reported identical failures. The event
limit excluded 133 styles and the parser rejected the page variant in two.
The dependency refresh leaves the limit in place.

The [HDF5 reader](../../../crates/rexafs/src/xafs/io/reader/hdf5.rs) retains
its 256 MiB decoded-data limit. With hdf5-pure 0.48.0, groups that mix named
links and detector arrays became readable. In the [BM16 test](../../../crates/rexafs/tests/measurement_fixtures/reference.rs)
that exposed 32 additional 4,001 × 4,096 detector arrays. Just these arrays
would require 4,195,352,576 bytes as f64 values. The BM23 example also lost
four partial-read warnings. Version 0.47.0 passed the original assertions
for all 222 measurements. No reference file or memory limit was changed.

## Verification on the original checkout

These results apply to the local Apple Silicon checkout with Rust 1.98.1.

| Check | Result |
| --- | --- |
| Locked core tests including documentation | 486 passed, 3 ignored |
| Locked desktop tests with four test threads | 703 passed, 11 ignored |
| Additional ndarray compatibility checks during the upgrade | 30 passed |
| Installed Python 3.12 wheel rebuilt offline from the source archive | 38 tests and 41 subtests passed with NumPy 2.5.5. Editor checks passed. |
| JavaScript and TypeScript | 41 passed. The installed tarball passed the browser and Node entry point checks. |
| Website | 23 tests and 8 generator tests passed. Astro reported no diagnostics. Both Rust reference versions built. |
| Release and dependency checks | 107 helper tests and 10 sum_tree tests passed. The license check passed with a missing license field warning for gpui_util. |

Formatting, strict core Clippy across all targets and the Git whitespace check
passed. Three reverse Monte Carlo worker tests exceeded their 60-second timeouts
when run concurrently without optimization. The [test profile](../../../.cargo/config.toml)
now optimizes the ReFEFF engine, core and linear algebra crates. All three passed
in the parallel desktop suite with the original timeouts.

The [installer script](../../../scripts/macos_installer.py) created a temporary
disk image with a synthetic app bundle. The image passed checksum verification
and mounted read-only. The app identity, license notices, build metadata,
installation instructions and Applications link were checked before ejection.
This check did not exercise signing, notarization or a real installation.

The save, restart, focus and accessibility checks exercised application logic.
Interactive dialogs, actual restart, VoiceOver speech, live instruments and
Windows and Linux builds remain unverified. See the [project guide](../../project-compatibility.md)
for the limits of quit prompts. Previous fit results remain unchanged.
See the [audit checklist](README.md#what-to-check-in-existing-work) for cases
worth recalculating. Rust callers that construct exhaustive struct literals
need to supply `TransformOutput.kstep` and `PrePostEdge.edge_step_source`.

## Integration with the 0.2.17 development branch

The original audit used an unreleased 0.2.12 checkout. Development continued
on a separate branch. The follow-up was applied to `674b63e8` on `dev`,
preserving its embedded-by-default Save dialog, linked-project FEFF recovery,
macOS Finder integration and publication composer. The tests in the previous
section describe the earlier checkout.

### Desktop workflows

- The [start screen](../../../crates/rexafs-gui/src/app/shell/path_routing.rs)
  distinguishes a single copper spectrum from a series of 50 simulated spectra.
  **Reopen** uses the same validation as the command palette and shows the last
  project name when one is available.
- [Series fits](../../../crates/rexafs-gui/src/app/shell/series/fits.rs) show
  setup progress, completed frame counts and pending or missing results.
  **Next issue** visits failed, unavailable and unconverged frames in order,
  wrapping to the start. Deliberately skipped frames are excluded. Navigation
  reuses the index for the selected finished run.
- The [Live monitor](../../../crates/rexafs-gui/src/app/shell/live/monitor.rs)
  distinguishes a held scan from the latest scan, counts newer arrivals and
  identifies revisions of a held running average. Empty channels clear the
  previous plot. The monitor retains at most five scan references for display
  and formats at most 20 messages when the issue list is expanded.
- [Live setup](../../../crates/rexafs-gui/src/app/shell/live.rs) suggests the
  selected scan’s extension when it belongs to the proposed folder. The
  first setup preserves the previous `*.qd` fallback. Reopening the panel
  keeps the user's edits.

### Release fit timing

The [release probe](release_fit.rs) uses the same synthetic copper fit
described [above](#fitting). It times one complete call to
`feffit_joint_with_options`, including preparation, optimization, covariance
and result construction. The input construction, printing, desktop rendering
and file loading are outside the timer. Each build used its own locked
dependencies, including Apex Solver 1.5 on `674b63e8` and 1.7 on this branch.

On an Apple M4 with 32 GiB of memory, macOS 27.0.1 and Rust 1.98.1, the
[comparison](compare_release.py) alternated which executable ran first for
12 rounds. Each process performed one warmup and five timed fits per space.
The table gives the median and the middle 50% of 60 wall times per cell in
milliseconds. Speedup divides the baseline median by the new median.
Other work ran on the machine, so absolute times vary.

| Fit space | dev, ms (middle 50%) | Updated, ms (middle 50%) | Speedup |
| --- | ---: | ---: | ---: |
| k | 48.99 (46.65–60.21) | 3.30 (2.58–4.06) | 14.84× |
| R | 72.78 (66.23–86.42) | 4.22 (3.58–5.08) | 17.24× |
| q | 9.29 (8.24–10.61) | 6.03 (4.76–6.92) | 1.54× |

A second run of the same comparison measured 18.06×, 20.13× and 1.87×
respectively. The table keeps the first complete 60-sample run.

The [solver](../../../crates/rexafs/src/xafs/fitting/solver.rs) prepares
path interpolation, weights and transform windows once. A rejected trust-region
step leaves the parameters unchanged. Each spectrum can reuse its most recent
residual vector and Jacobian (the derivatives of residuals with respect to
parameters) at exactly the same parameter values. This cache holds at most
64 KiB of numeric data per spectrum. Larger linearizations bypass it.

In a separate diagnostic run, both solvers converged. The iteration counts
changed from 33 to 33 in k, 51 to 35 in R and 4 to 38 in q. Before the last
cache change, the development candidate took 12.69 ms in q, compared with
9.62 ms on dev in that 30-sample comparison. Reusing the linearization kept
the candidate's amplitude, energy shift, chi-square and four covariance entries
identical. Across the two final builds, the largest absolute differences were
3.5 × 10⁻¹¹ in amplitude, 3.1 × 10⁻⁸ eV in shift, 5.7 × 10⁻¹² in chi-square
and 3.5 × 10⁻⁹ eV² in shift variance. This single case does not establish
equivalence for other datasets or an application-wide speedup.

To reproduce on Apple Silicon, set `probe` to the absolute path of
[release_fit.rs](release_fit.rs) from this branch. Run the following in
each checkout with `output` set to a different absolute executable path.
The commands assume the default workspace target directory.

```sh
cargo build --locked --release -p rexafs --lib
rustc -C linker=clang --edition=2021 -O "$probe" \
  --extern rexafs=target/release/librexafs.rlib \
  -L dependency=target/release/deps -o "$output"
```

From this branch's root, use the same FEFF input file for both executables.

```sh
python3 doc/validation/2026-12-27-app-audit/compare_release.py "$baseline" "$candidate"
```

### Integration checks

- The locked core suite passed 506 tests including documentation, with three
  ignored. After adding the linearization cache, all 258 library tests and
  25 FEFF parity and processing integration tests passed.
- The final desktop suite passed 916 tests with 13 ignored. A separate native
  test-profile run on macOS used a temporary project with six copies of a
  [copper foil spectrum](../../../crates/rexafs/tests/fixtures/analysis/cu-mixtures/standards/cufoil_abs.xdi)
  and two deliberately incomplete files. Reopen restored eight groups. The
  saved one-path model converged on all six valid frames. Clicking **Next issue**
  selected frame 3 and pressing Return selected frame 6. The two plots and
  caption fit at normal and enlarged window sizes. Canceling the close prompt
  kept the review in place. Saving through that prompt and reopening the
  new project restored the groups, fit results and issue navigation without
  refitting. Live preview enabled **Start acquisition** with the
  suggested `*.xdi` filter.
- The installed Python 3.12 wheel built from the source archive passed 39 tests,
  41 subtests and editor checks. The JavaScript package passed 41 tests and a
  packed installation check. The built website passed 23 tests.
- Formatting, whitespace, 114 release helper tests and the offline Cargo
  license check passed. Cargo reported a missing license field for `gpui_util`.
  Live hardware, VoiceOver speech, actual update restart and Windows and Linux
  desktop behavior remain unverified.

### RMC follow-up

The [separate Cu replay](../2026-12-27-rmc/README.md) measures the release
reverse Monte Carlo engine against this integration at `bf0e0de6`. It includes
paired timings, the retained memory budget, comparison of complete numerical
checkpoints and a desktop restart from 48 to 66 attempts. The path-fit timing
above uses a different workload and baseline.
