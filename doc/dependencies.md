# Rust dependency update record

The workspace and release CI use [Rust 1.98.1](../rust-toolchain.toml).
The December 27, 2026 refresh used Cargo's Rust-compatible resolution and
retained the shared Zed revision. See the [manifest](../Cargo.toml) and
[lockfile](../Cargo.lock) for package requirements and resolved versions.

## ReFEFF update on 28 December 2026

The native `refeff-runner` feature uses the published
[ReFEFF 0.6.0](https://github.com/Ameyanagi/refeff/releases/tag/v0.6.0)
library with the `exafs` feature and 0.5.0 component crates. On Apple Silicon,
[ReFEFF's linear algebra library](https://github.com/Ameyanagi/refeff/blob/6b553e8fbd683fd088d6b6572708275c7a01dbef/crates/refeff-linalg/Cargo.toml#L29-L34)
links Apple Accelerate. The optional ReFEFF GPU solver stays disabled.
The [browser integration](webassembly.md#refeff-060-integration) verifies the
separate 0.6.0 WebAssembly archive. [Gradient fitting](rmc-gradient.md) uses
the 0.6.0 native API and is available in Rust and the desktop application.

When updating the native pin, keep [`REFEFF_VERSION`](../crates/rexafs/src/xafs/rmc/mod.rs)
and the [benchmark component version](../crates/rexafs/examples/rmc_benchmark.rs)
in sync with Cargo. Run `python scripts/check-release-version.py` to check
that the core crate inherits the exact workspace pin, the labels match and
the lockfile contains one version of each of the five ReFEFF packages.
Rust CI and the release-version pre-commit hook run the same check.
Supplying a release tag also checks that Cargo resolved all five packages
from crates.io. Local overrides remain available for untagged experiments.
Check [saved fit compatibility](rmc-desktop-workflow.md#opening-an-older-checkpoint)
before changing calculator identities.

The exact `=0.6.0` requirement selects the public Rust package. Its
[manifest](https://docs.rs/crate/refeff/0.6.0/source/Cargo.toml) allows
compatible updates of the component crates. An application that embeds
rexafs resolves those dependencies in its own lockfile. Keep that file
and build with `cargo build --locked` to repeat the resolution. A direct
dependency that requires a different 0.6.x release can conflict with the
exact pin. Review and update the requirements together in that case.

## Compatibility constraints

| Dependency | Selected line | Reason |
|---|---|---|
| nalgebra | 0.34.2 | Levenberg–Marquardt 0.15 exposes nalgebra 0.34 types. |
| nalgebra-apex | 0.35.0 | Apex Solver 1.7 exposes nalgebra 0.35 types. The [solver adapter](../crates/rexafs/src/xafs/fitting/solver.rs) keeps these types separate. |
| approx | 0.5.1 | The matrix and array implementations in nalgebra 0.34 and ndarray 0.17 use the 0.5 traits. |
| rusqlite | 0.44 | The active Apex IO 0.7 features no longer require a second SQLite binding. The core and desktop use the same bundled SQLite library. |
| faer | 0.24 | Matches the Apex Solver factor and Jacobian interface. |
| GPUI and gpui_platform | Shared Zed revision 3060e417 | The desktop uses the matching platform entry point and macOS font-kit feature. |
| ruviz and ruviz-gpui | 0.15.2 | The 0.16 GPUI adapter requires GPUI 0.3 and Rust 1.100. |
| hdf5-pure | 0.47.0 | Version 0.48 exposes large detector arrays in mixed BLISS groups and changes partial-read warnings. The BM16 file exceeds the 256 MiB decoded-data budget with that version. |
| walkdir | 3.0 | Version 3.1 requires libc 0.2.190 or later. The 0.15 GPUI adapter requires an earlier libc. |
| windows | 0.62 | AccessKit's Windows adapter exposes window handles from this version. |
| time | 0.3.55 | The [desktop timestamp adapter](../crates/rexafs-gui/src/timestamp.rs) preserves UTC text, fractional precision and offset-aware input when replacing direct chrono use. |
| zbus | 5.19.0 with a local patch | The Linux desktop stack still requires 5.x. The [backport record](../vendor/zbus/SECURITY-PROVENANCE.md) documents the upstream D-Bus header fix, tests and removal criteria. The [Python source archive](../scripts/build-python-sdist.py) omits this desktop-only patch. |

On Apple Silicon, the [Cargo configuration](../.cargo/config.toml) selects
Apple Clang for aws-lc-sys. This native dependency of ureq requires the Apple
SDK and the ARM features provided by the platform compiler. The setting is
scoped to this package and target so the Fortran compiler remains independent.

The [Python bindings](../py-rexafs/Cargo.toml) use PyO3 and rust-numpy 0.30.
The [Python runtime lock](../uv.lock) selects NumPy by interpreter version.
The [fixture generator](../crates/rexafs/tests/pythonscript/uv.lock) has a
separate environment. Updating its packages leaves the recorded measurements,
reference arrays and historical benchmark versions unchanged.

The [release workflow](../.github/workflows/release-build.yml) uses maturin
1.17.1 for wheels and source archives. The [macOS installer](../scripts/macos_installer.py)
uses [dmgbuild 2.0](../scripts/macos-installer-requirements.txt) with the default
compression level for UDZO images. The tool no longer accepts a custom level.

The [website](../website/package.json) uses Astro 7.5 and requires Node 22.23.4
or newer. Its checker accepts TypeScript 5 or 6. The [JavaScript package](../js-rexafs/package.json)
tests TypeScript 7 declarations alongside the TypeScript 6 editor API.
The website and npm workflows use wasm-pack 0.15.2 and resolve the matching
wasm-bindgen CLI from the workspace lockfile.

## Post-0.2.12 source update — 21 September 2026

The dependency PR review combines `rand 0.10.2` and `rand_chacha 0.10.0`.
Upgrading either alone mixes incompatible random-number traits. RMC imports now
use `RngExt`, following the [Rand migration guide](https://rust-random.github.io/book/update-0.10.html).
The engine retains explicit `rand_chacha::ChaCha8Rng` with `serde`, including
the saved seed, stream and word position; checkpoint formats are unchanged.

A [retained reference](../crates/rexafs/tests/fixtures/rmc_rng/README.md), generated
with the released 0.2.12 dependency versions (`rand 0.9.5`, `rand_chacha 0.9.0`),
checks seed expansion, deserialization, cloned streams, integer/float/Boolean
draws, shuffling and final serialized state. The four-seed reference and the
existing RMC/EA session tests passed with the paired upgrade. This tests software
continuation, not the physical accuracy or convergence of an RMC fit.

The same review selects [hdf5-pure 0.46.1](https://github.com/CramBL/hdf5-pure/releases/tag/v0.46.1)
and [ureq 3.4.2](https://github.com/algesten/ureq/blob/3.4.2/CHANGELOG.md), with
`ureq-proto 0.6.4` in the lockfile. Full platform/package CI qualifies the combined
change. These are source updates for the next release; published 0.2.12 artifacts
and their immutable tag retain their original dependencies.

Dependabot groups the two RNG packages so future updates can be qualified
together. Its Python scan excludes only `scripts/cu-mixtures-requirements.txt`:
that is the historical experiment environment, and `generate-cu-mixtures.py`
explicitly requires rexafs 0.2.8. Updating that pin alone would break reproduction.
Other Python dependencies remain in scope. See the
[Dependabot options](https://docs.github.com/en/code-security/reference/supply-chain-security/dependabot-options-reference)
and [experiment record](validation/2026-09-16-cu-mixtures/README.md).

## Original September 6 update

The release uses **Rust 1.98.1**, the latest stable verified on 2026-09-06 with
`rustup check` and the [Rust release announcements](https://blog.rust-lang.org/).
`rust-toolchain.toml` pins that verified toolchain; update it together with release
CI when adopting a newer stable. Nightly is not required.

Direct dependencies were checked against the crates.io API on that date and
updated across the Rust workspace, including the Python and Wasm binding crates.
The workspace lockfile records the resulting transitive versions. Unused
`serde_arrow` was removed instead of retaining an unused Arrow dependency tree.


## Published XrayDB dependency

The desktop uses [`xraydb` 0.4.1](https://crates.io/crates/xraydb), the published
library from [`Ameyanagi/xraydb-rs`](https://github.com/Ameyanagi/xraydb-rs).
This is the latest stable crates.io release verified on 2026-09-06. Cargo resolves
both `xraydb` and `xraydb-data` from crates.io; there is no local fork or path patch.
The unused local `xraydb-rs/` scaffold has been removed.

`SpectrumInterest` uses its embedded reference database to identify likely
absorption edges from E₀ when XDI metadata is absent. Explicit element/edge
metadata takes priority, and a database estimate never changes an existing model.
The desktop regression suite checks Cu/Ni edge identification, metadata priority
and invalid-energy handling. The crate is MIT OR Apache-2.0 licensed and is covered
by the release dependency inventory and license gate.

## Spline and license changes

`rusty-fitpack` was removed. Spline coefficients now use a direct QR solve with
the existing nalgebra dependency, with local evaluation and basis derivatives.
No replacement spline crate is needed. AUTOBK's direct optimizer is unchanged.
The Apache-licensed GPUI sum_tree component is patched to use tracing directly,
removing its GPL tracing wrappers. Details and the enforced non-GPL license policy
are in the [distribution notices](distribution-notices.md).

## Verification policy

Run core tests, the simple API tests, clippy, documentation builds, optional
feature checks, Python wheel installation, Wasm runtime tests and desktop builds.
Version resolution alone is not evidence of a working release. Record final
results and remaining platform qualification in [the release runbook](releasing.md).

## FEFF10 array-header correction — 19 September 2026

The 0.2.11 release candidate selects
[FEFF10 0.2.4](https://github.com/Ameyanagi/feff10-rs/releases/tag/v0.2.4).
Its native Fortran build initializes the format label and selector in all five
numeric-array writers. This corrects intermittent `gg.bin` parsing failures;
rebuilding the Rust wrapper with a 0.2.3 archive does not repair that archive.
The Windows helper is pinned to the matching 0.2.4 executable and verified
runtime DLLs. The original September 7 dependency selection is retained below.

All six upstream native builds and clean-runner smoke tests passed. All 18
downloaded release assets matched their manifest and GitHub digests. Rexafs's
package check also requires valid generated array headers. See the
[qualification record](validation/2026-09-19-release-0.2.11/review.md) for
downstream checks and publication status.

## Embedded FEFF engines — 7 September 2026

The September 7 dependency update selected [ReFEFF 0.3.0](https://github.com/Ameyanagi/refeff/releases/tag/v0.3.0)
(component crates 0.2.0) and [feff10 0.2.3](https://github.com/Ameyanagi/feff10-rs/releases/tag/v0.2.3),
verified against crates.io and upstream releases. Both use workspace dependency
requirements, and Cargo.lock records the exact registry artifacts. FEFF10 is the
existing Fortran-backed Rust wrapper shown as “FEFF-RS / FEFF10” in the GUI.

Published Mac Stable and Nightly apps include both engines. Select **Fit → Calculate → engine**
to run either on the same structure/input; ReFEFF is the default. Every calculation
gets a separate workspace and adds a source, whose label includes its engine.
The saved project retains each source's input and engine marker. Calculating a
second source preserves existing path edits; enable only the intended source's
paths when comparing fits, since enabling both adds both sets to the model.

The extracted package and copied installer app run `--self-check-feff`, checking
both engines against the analytical first-shell geometry of fcc Cu and finite,
nonzero amplitudes. FEFF10 is forced into worker mode in this check, exercising
re-execution before app initialization. The desktop regression suite additionally
compares Cu/Ni foil fits from identical inputs with both engines.

The published 0.2.4 Windows preview includes ReFEFF only: its GUI uses MSVC,
while the upstream FEFF10 archive targets MinGW. The current checkout runs
FEFF10 through a separate helper process; see the
[Windows development guide](desktop-development.md#windows). Windows/Linux preview publication began
with 0.1.3; the [release runbook](releasing.md#published-releases) links the
qualification records and installation guidance. Rust consumers can opt
into either backend; Python and Wasm packages keep their existing analysis APIs.

For a single-engine comparison, select that source in **Paths**, choose the desired
preset (for example **First shell**), then click **Deselect other sources**. This
retains the other calculations and their parameter edits for later comparison.

PR #39's isolated nalgebra 0.35 update is incompatible with the published
`levenberg-marquardt 0.15.0` (its manifest requires nalgebra 0.34). Dependabot
excludes only the 0.35 line until a compatible solver release can be upgraded
with it; 0.34 patch updates remain enabled. Upstream master has migrated to
0.35, but that unpublished change cannot be used by a registry release of rexafs.
