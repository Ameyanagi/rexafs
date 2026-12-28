# Desktop RMC validation · 27 December 2026

The median time for setup and 48 attempted moves on the bundled Cu example
fell from **10.91 s to 5.96 s**. Both builds produced the same numerical
checkpoint in every pair. All 48-attempt replays also matched the original
desktop checkpoint. This short run checks the implementation. It cannot
establish convergence, physical accuracy or performance on other materials.

The [28 December follow-up](../2026-12-28-rmc/README.md) uses the revised
core on this page as its baseline. It compares a further round of changes
over longer runs and tighter cache limits. The measurements here retain
their original comparison.

## Release results

| Cache limit and attempts | Build | Setup (s) | Search (s) | Total (s) | Total range (s) | Peak RSS (MiB) |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 256 MiB, 48 | Before | 4.344 | 6.569 | 10.913 | 9.792–14.269 | 98.73 |
| 256 MiB, 48 | Revised | 2.872 | 3.205 | 5.957 | 5.380–6.801 | 92.03 |
| 38 MiB, 3 | Before | 3.484 | 7.749 | 11.255 | 11.107–11.295 | 96.22 |
| 38 MiB, 3 | Revised | 2.076 | 0.592 | 2.673 | 2.556–2.862 | 78.04 |

The [24 observations](timings.csv) are in execution order. There were eight
pairs at 256 MiB and four at 38 MiB. Each pair used a new process for each
build. The first build alternated between pairs. Each column reports its own
median except the minimum–maximum range. Total time is the median of each
run's setup plus search time. Ratios use unrounded medians.

- At 256 MiB, setup plus search took 45.4% less time (1.83× speedup) and
  the search alone was 2.05× faster. Setup evaluated 8,674 exact paths,
  down from 16,896. Across all 48 attempts including setup, exact evaluations
  fell from 25,716 to 17,494. Both builds served 12,288 warm site requests.
  The accounted cache payload increased from 42,059,776 to 42,639,360 bytes.
  The revised calculator also retains direct sums and counts shared curves
  separately for each site.
- The 38 MiB case deliberately fits fewer than 256 snapshots. Repeated misses
  across three sweeps fell from 768 to 51 and evictions from 782 to 17.
  The 4.21× total speedup reflects this cache pressure. The desktop normally
  selects its budget automatically. This test uses fixed limits to make the
  two revisions comparable.

Peak RSS is the maximum resident set size of the full replay process, from
macOS `/usr/bin/time -l`. It includes reading the input and serializing output.
The CSV also records the OS peak memory footprint separately. The cache
budget covers only the [retained numerical payload](../../rmc-acceleration.md).
The timed sections use monotonic wall time around
[`RmcSession::new` and `step`](../../../crates/rexafs/src/xafs/rmc/session.rs).
They exclude application launch, reading JSON, constructing the worker pool,
plotting, desktop diagnostics, scheduled saves and export. The setup interval
includes preparing the paths and electronic inputs and scoring the initial state.

### Repeatability

An [earlier series](initial-timings.csv) used the same inputs and pair counts
before the last worker group stopped building unused lookup entries. The
earlier CSV calls the revised build `shared`. With lighter background activity,
the 48-attempt totals ranged from 6.075 to 9.586 s for the baseline and 3.549
to 5.041 s for the revised build. Medians were 7.851 and 4.030 s (1.95×).
The search alone was 2.05× faster in both series. Compare builds within each
series. The difference in absolute times between series does not isolate the
cost of that last code change.

## Workload and reproduction

The machine was an Apple M4 with 32 GB of memory, macOS 27.0.1 and Rust
1.98.1. It was a shared desktop, with no CPU affinity or isolation. The
baseline was [bf0e0de6](https://github.com/Ameyanagi/rexafs/commit/bf0e0de69dde96e97c84d412a41d7395d1f7e19d).
The revised build at [94e89032](https://github.com/Ameyanagi/rexafs/commit/94e8903266d8cf598c7eb164b7998e48e0338c8f)
used the [prepared calculator](../../../crates/rexafs/src/xafs/rmc/accelerated.rs)
and [exact path keys](../../../crates/rexafs/src/xafs/rmc/prepared.rs) in this
change. The CSV labels these builds `before` and `revised`, respectively.

Follow the [desktop steps](../../rmc-desktop-workflow.md) with
[cu_150k.xmu](../../../crates/rexafs/tests/testfiles/xraylarch_d867/xafsdata/cu_150k.xmu)
from the bundled XrayLarch test data and the Cu library structure. Export the
initial fit and keep a single copy of its `checkpoint.json` for both builds.
The [probe](replay.rs) reads the saved request and starts a new search from it
each time. Check these inputs before comparing.

| Parameter | Value |
| --- | --- |
| Structure | Periodic 4 × 4 × 4 Cu supercell, 256 Cu K-edge sites, equal weights |
| Scattering | Exact paths at fixed reference potentials, 6 Å cluster, 4 Å path radius, up to four legs, 0.2 Å displacement envelope |
| Path catalogue | 35,328 paths across all sites before screening by current radius, 4,194,304 total path limit |
| Objective | Complex R-space residual over 1.15–4 Å, k² weighting over 2–15 Å⁻¹, Kaiser–Bessel windows, 2,048-point transform with 0.05 Å⁻¹ spacing |
| Calibration | Fixed S₀² = 1 and ΔE₀ = 0 eV |
| Moves | Automatic, seed 20260918, initial width 0.05 Å, minimum distance 1 Å, 10,000-attempt schedule preserved even for short prefixes |
| Execution | 10 workers, parallel paths enabled, one backend thread, shared electronic inputs, one snapshot per site |

On Apple Silicon, copy `replay.rs` outside the repository before switching
revisions. In each revision's root, set `PROBE` and `INPUT` to the absolute
paths to that copy and the saved checkpoint. Build once with a clean target
directory for each revision. Retain the two executables for alternating runs.

```sh
export CARGO_TARGET_DIR="$(mktemp -d)"
export CARGO_INCREMENTAL=0 CARGO_PROFILE_RELEASE_DEBUG=0
cargo build --locked --release -p rexafs --features refeff-runner --lib \
  --example rmc_population_benchmark --example rmc_path_benchmark \
  --example rmc_transform_benchmark --example rmc_benchmark
deps="$CARGO_TARGET_DIR/release/deps"
rustc -C linker=clang -O --edition=2021 "$PROBE" -L dependency="$deps" \
  --extern rexafs="$CARGO_TARGET_DIR/release/librexafs.rlib" \
  --extern serde_json="$(find "$deps" -name 'libserde_json-*.rlib' -print -quit)" \
  -o "$CARGO_TARGET_DIR/replay"
```

Set `BEFORE` and `REVISED` to the two resulting `replay` executables. Run the
[comparison script](compare_release.py) from the revised repository root.
The script alternates build order and stops if any numerical state differs
from the first replay of that workload.

```sh
python3 doc/validation/2026-12-27-rmc/compare_release.py \
  "$BEFORE" "$REVISED" "$INPUT" > measurements.csv
```

The output includes the input spectrum. Compare the complete `checkpoint`
object separately from timings and cache statistics. The CSV digest is SHA-256
over Python's `json.dumps(checkpoint, sort_keys=True, separators=(',', ':')).encode()`.
Both builds produced the same digest at three attempts, and the same digest at
48 attempts. The latter also matched the original desktop checkpoint. Different
platforms or updated inputs can give different digests.

## Desktop checks

The native macOS checks covered the initial Cu preview, optimization, pause,
resume and stop. Canceling during preparation left setup available without
reporting a scattering error. Opening the original 48-attempt checkpoint
with no imported spectrum restored the curves and saved inputs. All 48 exported
history rows agreed with the saved attempts and the exported checkpoint retained
the numerical state. The local links in `REPORT.md` resolved to exported files.

Resuming that checkpoint in the revised app and stopping at 66 attempts produced
the same 14 numerical checkpoint fields as an uninterrupted baseline release
replay, including the random generator state, 64 accepted moves and a best
objective of 2.7458113957903465. An uninterrupted run of the final revised
engine also matched all 14 fields.

**Recover latest run** restored this result in an empty session. Opening the
checkpoint-only project from a fresh launch went directly to **Fit → Results**
with the curves and resume action visible. Two invalid copies with an
out-of-range absorbing site and a conflicting attempt limit were rejected
without replacing the saved result. With both side panels open, the structure
view displayed the 256 atoms and the convergence tab showed the short history
and the minimum attempt requirement. These checks used a native desktop test
build. Only the release engine measurements above are timed.

### Larger site and catalogue checks

The [manual desktop tests](../../../crates/rexafs-gui/src/rmc_fitting.rs)
exercise all 256 sites independently, then evaluate a batch with an 8 Å
cluster, a 6 Å path radius and up to four legs per path. The latter checks
that the selected capacity accommodates more than one million catalogue paths.
Both tests use four k samples to check calculation coverage. They are separate
from the timing workload and run explicitly because they are expensive.

```sh
cargo test --locked -p rexafs-gui --bin rexafs rmc_fitting::tests::native_256_site_ \
  -- --ignored --test-threads=1 --nocapture
```
