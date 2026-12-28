# rexafs 0.3.0 qualification

The [release notes](../../release-notes-0.3.0.md) describe the workflow
and Rust migration. [PR 250](https://github.com/Ameyanagi/rexafs/pull/250)
contains the changes to the experimental reverse Monte Carlo (RMC)
implementation. The minor version changes because existing Rust code that
lists every field of one of five public structs must be updated.

## Scientific checks

- The [path comparison](../2026-12-28-path-gradients/README.md) uses
  measured copper at 150 K and simulated observations. It separates the
  paths used for derivatives from the paths used to accept a proposed
  structure. The [energy controls](../2026-12-28-path-gradients/README.md#energy-shift-and-phase-error)
  compare a fixed theoretical shift with shifts fitted at each full check.
  A better global score can coincide with a higher residual in the last 1 Å.
- The [structure checks](../2026-12-28-structures/README.md) compare the
  exported coordinates and shell measurements with independent calculations.
  The copper example checks a periodic cell in ReShiki. The tests of size,
  shape and metal assignments use simulated data and specified candidate
  sets. They do not establish the size distribution of the copper sample.

These measurements and screenshots come from the development work.
The timings describe those inputs and that machine. They are separate
from the checks of the release packages.

## Source checks on Apple Silicon

The following checks used the 0.3.0 workspace with Rust 1.98.1.

| Check | Result |
| --- | --- |
| `cargo test --locked --release -p rexafs --lib` | 304 passed. |
| `cargo test --locked --release -p rexafs --lib --features refeff-runner rmc` | 115 passed, including earlier path defaults and energy updates after rejected moves. |
| `cargo test --locked --release -p rexafs-gui --no-default-features --features refeff-runner,feff10-runner` | 960 passed and 13 were ignored. The fixture writer was also run explicitly. |
| [Project checks](../../../scripts/check-compatibility-fixtures.py) | All 60 retained files matched their checksums. The project tests loaded, saved and reopened the valid samples, including the 25 release pairs. |
| [Rust reference generation](../../../website/scripts/build-rust-reference.mjs) | Both channels built. The development reference checks for missing API descriptions and broken Rust links. All eight website generator tests passed. |

The [fixture manifest](../../../crates/rexafs-gui/tests/fixtures/projects/manifest.json)
adds linked and embedded samples written by 0.3.0. Both record the new
gradient path choice and four further structure passes. All six paths in
each new header resolve within the fixture directory. The 0.2.18 samples
retain paths into the original build directory. Their round-trip test
checks saved state and does not establish that their linked inputs are
available in a fresh checkout. Earlier samples and checksums are unchanged.

The [gradient settings test](../../../crates/rexafs/src/xafs/rmc/session/gradient/tests.rs)
checks that settings without a path choice retain the earlier radial
model. The [desktop worker tests](../../../crates/rexafs-gui/src/rmc_fitting.rs)
cover project export, reopening and continuation from a gradient fit.
This is backward reading of earlier files. The 0.2.18 reader can reject
the additional report fields written by 0.3.0.

## Distribution

The [release procedure](../../releasing.md) requires a separate build of
the immutable tag. The source checks alone do not certify a signed desktop
download, a registry package or the installed updater.
