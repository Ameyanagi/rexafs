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

## Copper replay from the packaged crate

We unpacked the Rust crate from the [tagged build](https://github.com/Ameyanagi/rexafs/actions/runs/52397955089)
outside the source checkout and built its `rmc_gradient` example with
Rust 1.98.1. In all five fits, the 17 fields that describe the settings
and results exactly matched the
[reference CSV](../2026-12-28-path-gradients/energy.csv). The residuals
in that file are fractions of measured power. The [comparison](../2026-12-28-path-gradients/README.md#energy-shift-and-phase-error)
explains the intervals, settings and differences in normalization.

The [replay](../2026-12-28-path-gradients/energy.py) checks the energy
shift at every full calculation, including rejected trials. We also
compared the saved pass records for the two refined fits starting at
+7 eV. The first four matched exactly. After eight passes the best retained
shift was +4.9 eV and the residual at 4–5 Å was 6.10%. In the separate
0 eV pair the outer residual rose despite the lower full-range error.
All five fits ended before any Monte Carlo moves.

Only elapsed time and peak resident memory differed. Each row represents
one process on a ten-core Apple M4 with ten workers and NumPy 2.5.5.

| Case in the reference file | Time (s) | Peak resident memory (MiB) |
| --- | ---: | ---: |
| `fixed` | 68.6 | 481.5 |
| `refine` | 105.9 | 793.6 |
| `fixed7` | 77.0 | 480.2 |
| `refine7` | 120.3 | 790.5 |
| `long7` | 201.6 | 798.9 |

To repeat the test on macOS, run these commands from the tagged repository
with Python 3 and NumPy. Set `crate` to the absolute path of the verified
`rexafs-0.3.0.crate` file. The script uses macOS `time -l` to measure
resident memory in bytes. One MiB equals 1,048,576 bytes.

```sh
work=$(mktemp -d)
tar -xzf "$crate" -C "$work"
cargo build --release --locked --features refeff-runner --example rmc_gradient \
  --manifest-path "$work/rexafs-0.3.0/Cargo.toml" --target-dir "$work/target"
python3 -B doc/validation/2026-12-28-path-gradients/energy.py "$work/energy" \
  --binary "$work/target/release/examples/rmc_gradient" > "$work/energy.csv"
```

## Library packages from the tag

The [tagged build](https://github.com/Ameyanagi/rexafs/actions/runs/52397955089)
produced the package files for the following checks. We compared their
contents with the Git objects in `v0.3.0`.

| Package | Files checked against the tag |
| --- | --- |
| Rust crate | All 325 files under `src`, `examples` and `data` matched. |
| Python source distribution | All 309 files under the Rust core's `src` and `data` and the binding's `src` and `python` matched. |
| Python wheels | Each contained the same four Python source and type declaration files. The Windows files use CRLF line endings. The parsed code matched on all three platforms. |
| npm archive | All 13 top-level JavaScript and TypeScript files matched. |

On Apple Silicon, we installed the same Mac wheel in ten fresh environments.
The [wheel check](../../../scripts/check-python-wheels.py) verified the
installed bytes each time. All 15 [API tests](../../../py-rexafs/tests/test_api.py)
passed in each environment. The last column shows the versions the
resolver selected without an explicit NumPy version constraint.

| CPython | Minimum NumPy tested | Resolved NumPy |
| --- | --- | --- |
| 3.10.20 | 1.23.0 | 2.2.6 |
| 3.11.17 | 1.23.4 | 2.4.6 |
| 3.12.15 | 1.26.0 | 2.6.0 |
| 3.13.17 | 2.1.0 | 2.6.0 |
| 3.14.9 | 2.3.3 | 2.6.0 |

## Release and publication

[PR 250](https://github.com/Ameyanagi/rexafs/pull/250) merged into `dev`.
[PR 251](https://github.com/Ameyanagi/rexafs/pull/251) promoted the prepared
release to `main`. The annotated tag [v0.3.0](https://github.com/Ameyanagi/rexafs/releases/tag/v0.3.0) points to
[commit `9dad38840d944036c59207ba215927c47eb57736`](https://github.com/Ameyanagi/rexafs/commit/9dad38840d944036c59207ba215927c47eb57736).
GitHub published the release on 28 December 2026 at 23:32:55 UTC.

| Stage | Verification |
| --- | --- |
| [Tagged build](https://github.com/Ameyanagi/rexafs/actions/runs/52397955089) | All 30 jobs passed. We checked the build identity and all 30 files in its manifest. |
| [Apple signing and notarization](https://github.com/Ameyanagi/rexafs/actions/runs/52406602254) | The signed ZIP and DMG recorded the expected tag, source build and signing run. The installed app passed the updater and engine checks. |
| [Release draft](https://github.com/Ameyanagi/rexafs/actions/runs/52406606412) | After replacing the unsigned Mac archive and checksum and adding the DMG files, we verified all 22 final downloads before and after publication. |
| Registry publication | [crates.io](https://github.com/Ameyanagi/rexafs/actions/runs/52407918930), [PyPI](https://github.com/Ameyanagi/rexafs/actions/runs/52407922192) and [npm](https://github.com/Ameyanagi/rexafs/actions/runs/52407926140) published the six matching files from the tag. |

See the [artifact inventory](published-artifacts.md) for the hashes and
platform limitations, the [consumer checks](published-consumers.md) for
fresh installations and the [release procedure](../../releasing.md) for
the required checks.
