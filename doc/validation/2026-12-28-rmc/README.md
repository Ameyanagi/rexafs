# Exact reverse Monte Carlo release comparison · 28 December 2026

On the bundled copper example, the median time to prepare a new fit and
attempt 48 moves fell from **4.529 s to 2.132 s** (2.12× speedup) at
256 MiB. The 200-move search alone went from 12.571 s to 4.384 s
(2.87×). All 48 short runs matched the previously saved numerical
checkpoint for their attempt count. A separate 10,000-attempt run went
from **11 min 48 s to 5 min 50 s** with the same numerical result.

[![The 10,000-attempt copper run used 50.5% less elapsed time and 15.7% less peak resident memory.](release-comparison.png)](release-comparison.png)

## What changed

The [prepared calculator](../../../crates/rexafs/src/xafs/rmc/accelerated.rs)
groups absorbing sites that need new work. The
[ReFEFF adapter](../../../crates/rexafs/src/xafs/rmc/prepared.rs) shares
a curve when all scattering inputs match. It prepares the full electronic
grid and evaluates only the energy points needed for the output spectrum
and path importance. For this input that was the first 55 of 76 points.
The [periodic image search](../../../crates/rexafs/src/xafs/rmc/geometry.rs)
skips directions where another image cannot fall within the cutoff. The
[implementation notes](../../rmc-acceleration.md#determinism-and-resources)
explain the equality tests, energy bounds and summation order.

The two builds use the same locked ReFEFF 0.4.0 package and 0.3.0 core,
engine and I/O libraries. **Before** is the previous revision of this
branch, [112fd37d](https://github.com/Ameyanagi/rexafs/commit/112fd37d497332fbbfe6171e1f13e5e5f8d7ded7).
**Revised** uses [0608e7eb](https://github.com/Ameyanagi/rexafs/commit/0608e7eb703a16d08aa70198414495e805f3d2aa).
The [earlier comparison](../2026-12-27-rmc/README.md) used a different
baseline. Each speedup here comes from a direct comparison of these two builds.

## Release measurements

| Cache | Attempts | Pairs | Total before | Total revised | Speedup | Search before | Search revised |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 256 MiB | 48 | 8 | 4.529 s | 2.132 s | 2.12× | 2.107 s | 0.977 s |
| 256 MiB | 200 | 4 | 14.910 s | 5.429 s | 2.75× | 12.571 s | 4.384 s |
| 38 MiB | 48 | 4 | 16.452 s | 3.178 s | 5.18× | 13.723 s | 1.927 s |
| 38 MiB | 3 | 4 | 2.756 s | 0.966 s | 2.85× | 0.602 s | 0.055 s |
| 20 MiB | 3 | 4 | 7.053 s | 1.402 s | 5.03× | 4.293 s | 0.145 s |

The [raw observations](timings.csv) are in execution order. Each replay
started a new process with an empty cache. The first build alternated
between pairs in each series. The revised build took less total time in
24 of 24 pairs. The machine also ran independent workloads,
including ReFEFF calculations. We kept our builds and tests separate from
timing. Results describe this shared machine and workload. The spread and
CPU times help distinguish work saved from changes in processor availability.

| Cache | Attempts | Build | Setup (s) | Total range (s) | CPU (s) | Peak RSS (MiB) | Snapshot payload (MiB) |
| --- | ---: | --- | ---: | ---: | ---: | ---: | ---: |
| 256 MiB | 48 | Before | 2.351 | 3.978–8.604 | 19.83 | 90.91 | 40.66 |
| 256 MiB | 48 | Revised | 1.085 | 1.869–4.715 | 6.45 | 65.28 | 25.36 |
| 256 MiB | 200 | Before | 2.339 | 14.058–17.165 | 49.36 | 101.55 | 40.66 |
| 256 MiB | 200 | Revised | 1.029 | 4.648–7.165 | 21.31 | 77.61 | 27.36 |
| 38 MiB | 48 | Before | 2.799 | 13.378–18.812 | 73.15 | 91.87 | 37.96 |
| 38 MiB | 48 | Revised | 1.322 | 2.966–3.893 | 6.58 | 65.61 | 25.36 |
| 38 MiB | 3 | Before | 2.159 | 2.670–2.955 | 13.63 | 79.45 | 37.96 |
| 38 MiB | 3 | Revised | 0.913 | 0.908–1.017 | 1.92 | 52.59 | 22.26 |
| 20 MiB | 3 | Before | 2.761 | 6.728–7.764 | 38.17 | 69.56 | 19.86 |
| 20 MiB | 3 | Revised | 1.259 | 1.272–1.577 | 2.38 | 53.05 | 19.99 |

Each column reports its own median except the minimum–maximum range.
Total time is the median of each run's setup plus search. Ratios use
unrounded medians. The [release probe](../2026-12-27-rmc/replay.rs)
times session construction, including electronic preparation and the initial
objective, then the requested number of attempted moves. These timers exclude
input parsing, worker-pool construction, JSON output, desktop rendering,
structural diagnostics and export.

CPU time adds user and system time for the entire process across threads
and can exceed elapsed time. Peak resident set size (RSS) is the largest
resident memory measurement for that process. Both come from macOS
`/usr/bin/time -l`. The CSV also records peak memory footprint separately.
The [cache budget](../../rmc-structural-evolution.md#cache-memory-and-responsive-preparation)
applies to the retained numerical snapshot payload. Other allocations include
electronic tables, catalogues, the curve index and temporary work.

## Full 10,000-attempt check

We ran the full default attempt budget at 256 MiB once per build, starting
with the earlier build. The [two observations](full-run.csv) are separate
from the alternating pairs. Other jobs changed the CPU load during this
longer test. The CPU and path counts help assess the change in work.

| Build | Setup (s) | Search (s) | Total (s) | CPU (s) | Peak RSS (MiB) | Exact calculations |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Before | 3.755 | 703.873 | 707.627 | 2,015.61 | 127.06 | 1,787,820 |
| Revised | 1.669 | 348.803 | 350.472 | 973.10 | 107.17 | 1,082,612 |

Elapsed time fell by 50.5% and process CPU time by 51.7%. Both runs retained all
10,000 attempts in order, accepted 4,036 moves and reached the same best
objective of 0.0765648737567. The complete numerical checkpoints matched,
including all decisions, the random generator state and the final structure.
Their SHA-256 digest was
`deb286963b3bd6b9fb1d23f8d66ef61a52def9da62f171d8ff04dc4790e5c151`.

The shorter runs and desktop restarts using this 10,000-attempt schedule
agreed with the corresponding portions of the history. The
[move evaluator](../../../crates/rexafs/src/xafs/rmc/session.rs)
rejected 2,670 proposals on structural constraints before calculating their
trial spectra. The remaining 7,330 proposals led to 1,876,480 site requests
across 256 absorbers. All of those requests found a site snapshot in both
builds. Even without repeat misses, sharing exact curves saved 705,208
path calculations over the full run, including setup.

## Exact work and cache pressure

| Cache | Attempts | Exact calculations at setup | Exact calculations during moves | Repeat site misses | Sites retained at end |
| --- | ---: | ---: | ---: | ---: | ---: |
| 256 MiB | 48 | 8,674 → 897 | 8,820 → 5,304 | 0 → 0 | 256 → 256 |
| 256 MiB | 200 | 8,674 → 897 | 37,408 → 22,506 | 0 → 0 | 256 → 256 |
| 38 MiB | 48 | 8,674 → 897 | 62,373 → 5,304 | 816 → 0 | 239 → 256 |
| 38 MiB | 3 | 8,674 → 897 | 3,896 → 324 | 51 → 0 | 239 → 256 |
| 20 MiB | 3 | 8,704 → 897 | 26,261 → 578 | 393 → 81 | 125 → 229 |

Each arrow goes from the previous build to the revised one. Each shared
sample array counts once within a site snapshot. Separate snapshots each
count the arrays they use, even when they share physical storage. This
lets the revised calculator retain all 256 sites at 38 MiB for these moves.
At 20 MiB both builds have to drop sites. A missing site can still reuse
individual curves held by other sites. As atoms move, fewer curves may
match and the required payload can grow.

A separate 96-attempt check recorded the following counters. These runs
overlapped other tests and contributed no timings to the paired series.

| Build | Cache | Exact calculations including setup | Repeat site misses | Sites retained | Payload (bytes) |
| --- | --- | ---: | ---: | ---: | ---: |
| Before | 38 MiB | 133,481 | 1,632 | 239 | 39,807,840 |
| Revised | 38 MiB | 11,715 | 0 | 256 | 27,936,944 |
| Revised | 20 MiB | 117,175 | 4,965 | 193 | 20,968,712 |

## Numerical agreement

The comparison parses the complete numerical checkpoint, sorts JSON object
keys and checks equality across processes, builds and cache budgets for the
same number of attempts. This covers all 14 fields, including the initial,
current and best states, the history and the random generator state. The
48-attempt result also matches the desktop checkpoint. Checkpoint digests
in the CSV use SHA-256 of the compact, sorted JSON. The three 96-attempt
checks all gave `e42def73b756f237beccad626df32520959456053c885d92d8f6a39478d27222`.

| Attempts | Accepted | Best objective |
| ---: | ---: | ---: |
| 3 | 3 | 3.300914852614 |
| 48 | 47 | 2.874925392715 |
| 96 | 92 | 2.496524572513 |
| 200 | 192 | 1.591054045122 |

The [full-grid regression test](../../../crates/rexafs/src/xafs/rmc/prepared.rs)
compares every sampled value with the full energy calculation, both with
and without linear polarization. The [controller tests](../../../crates/rexafs/tests/rmc_refeff.rs)
also exercise changed inputs, different wave-number grids, zero budget and
rejected trials. The [image enumeration test](../../../crates/rexafs/src/xafs/rmc/geometry.rs)
compares orthogonal and skew cells with a wider search at several cutoffs.

### Desktop recovery

The [desktop screenshots](../2026-12-28-desktop/README.md#resume-a-copper-fit)
show the reopened fit, an invalid cache entry and the restored run details.

We opened the 48-attempt checkpoint in a fresh macOS release build with
no spectra loaded. We paused at 55 attempts, resumed the prepared calculator,
then stopped and saved at 88. The result matched the earlier build running
88 attempts without interruption. All 14 numerical checkpoint fields matched,
including the random generator state. The best objective was 2.564514891099
with 85 accepted moves.

In another fresh launch, we opened that checkpoint and used the
[Results controls](../../../crates/rexafs-gui/src/app/shell/rmc.rs) to set a
20 MiB cache without importing a spectrum or rebuilding a supercell by hand.
At 100 attempts, **Stop and save** recorded 95 accepted moves and a best
objective of 2.473294907544. This restart retained all 88 prior attempts.
Its numerical checkpoint matched all 14 fields of an uninterrupted run
of the earlier build at 256 MiB, with digest
`8a165b4abc1752a4051ac968cd747b1756ad408c81173dbac1f2e3579608a2a7`.

The checkpoint recorded 190 snapshots and 20,962,584 bytes of payload against
a 20,971,520-byte limit. **Run details** rounded the estimate for one snapshot
per absorber up from 27,957,320 bytes to 27 MiB. Despite 961 repeat site misses, the
calculator reused 223,888 active paths and needed 34,766 exact calculations
during this session. The saved project preserved the checkpoint after
returning the setting for the next start to **Auto**.

During manual entry, the previous numeric field rejected the full-width
digits `２７`. The [number parser](../../../crates/rexafs-gui/src/widgets/numeric_field.rs)
now treats `２７` and `27` alike and rejects input that mixes a number
with unrelated text. The [text input](../../../crates/rexafs-gui/src/widgets/text_input.rs)
also uses the start of the inserted text as the origin for both selection
offsets, following [AppKit’s marked-text contract](https://developer.apple.com/documentation/appkit/nstextinputclient/setmarkedtext%28_%3Aselectedrange%3Areplacementrange%3A%29).
The regression test covers expanding and shortening a composition in a
single-line field with a prefix.

We reopened the 100-attempt project, entered `２７` for cache memory and
resumed through 180 attempts. The result had 175 accepted moves and a best
objective of 1.705688265383. In a separate launch we tried `２７ MiB`,
restored the previous value, checked that 1,048,577 MiB was out of range
and returned to **Auto**. Invalid values disabled **Resume saved run**.
Correcting the input cleared the warning immediately. We set 27 MiB again,
resumed, paused at 186 and continued to 224. The resulting project and
recovery file agreed on 211 accepted moves and a best objective of
1.435963825284. At both 180 and 224 attempts, all 14 numerical checkpoint
fields matched uninterrupted runs of the earlier build at 256 MiB. The
histories also matched both full runs up to the respective stopping points.

The macOS accessibility tree exposed the initial and best objective,
fit ranges, progress, cache counters and field errors. We scrolled
**Run details** and expanded **About these numbers** to check the
explanations. This check covered the labels and actions exposed by the
[desktop accessibility layer](../../../crates/rexafs-gui/src/accessibility.rs).
It did not test speech output.

For a separate first-run check we imported the Cu example, selected the
curated Cu structure and kept the default 4 × 4 × 4 supercell. We previewed
and completed two attempts. Zero additional attempts and an increase of
999,999,999 both disabled **Continue optimization**. Entering `２` enabled
the action and extended the run to four attempts. Both original history
rows were preserved. Only the attempt limit changed in the search settings.
We replayed the saved request for four uninterrupted attempts with the
earlier build. All 14 checkpoint fields matched. This check used the
original two-attempt cooling schedule, separate from the timed series.

After reopening the completed project we entered `２個` for the increase
and `２７ MiB` for the cache. Both fields requested a number. Only the
cache offered **Use Auto**. Choosing it cleared that warning and left
**Continue optimization** disabled. Restoring the attempt count cleared
the second warning and enabled the button without starting another run.

Both [large desktop checks](../../../crates/rexafs-gui/src/rmc_fitting.rs)
also passed in release mode. One prepared all 256 Cu absorbers. The other
retained 2,246,144 catalogue paths under the automatic limit of 4,194,304.
These checks use four k samples. The [earlier validation](../2026-12-27-rmc/README.md#larger-site-and-catalogue-checks)
includes the commands. None of these desktop checks contributed timings.

### Cuprite

The [Cu₂O population example](../../../crates/rexafs/examples/rmc_population_benchmark.rs)
uses a 48-atom periodic cell, one copper absorber, 12 disordered parents and
240 parent or child requests. Both builds returned the same 191 values per
request at one and 25 snapshots per context. Including setup, exact path
calculations fell from 13,831 to 9,216 at one snapshot and from 1,711 to
1,116 at 25. To compare both builds directly, the test copy of the example
included `"spectra": spectra` in its final JSON object. The compact JSON array
of all 45,840 values had SHA-256
`510044b7c84f9c8f4b0cb26bcafaba29350748113d4b24044f03db36d93c5e0b`.

The [Cu₂O path example](../../../crates/rexafs/examples/rmc_path_benchmark.rs)
also reproduced the spectra before and after moving a neighboring oxygen,
the frozen-basis comparison with exact paths and the pinned-potential
pipeline results. These checks establish numerical agreement for these
inputs. They cannot establish convergence, physical accuracy or performance
on other materials.

## Reproduction

The machine ran macOS 27.0.1 on a ten-core Apple M4 with 32 GiB of memory
and Rust 1.98.1. Follow the [input and build instructions](../2026-12-27-rmc/README.md#workload-and-reproduction)
at the two revisions above. Use the same exported Cu example for both.
The periodic 4 × 4 × 4 cell contains 256 Cu K-edge sites with 35,328 directed
catalogue paths. The calculation uses exact paths at fixed reference
potentials, ten workers, parallel paths, shared electronic inputs, seed
20260918 and the original 10,000-attempt schedule. Keep the history capacity
at 10,000 so the complete run can verify every attempted move. Each run
stops at the specified attempt count.

From the repository containing this record, run the
[comparison script](../2026-12-27-rmc/compare_release.py) with the two probes
and input checkpoint. Use fresh output paths. The last three commands
reproduce the separate 96-attempt checks.

```sh
python3 doc/validation/2026-12-27-rmc/compare_release.py --extended \
  "$BEFORE" "$REVISED" "$INPUT" > measurements.csv
python3 doc/validation/2026-12-27-rmc/compare_release.py --full-run \
  "$BEFORE" "$REVISED" "$INPUT" > full-run.csv
"$BEFORE" "$INPUT" 96 38 > before-96.json
"$REVISED" "$INPUT" 96 38 > revised-96.json
"$REVISED" "$INPUT" 96 20 > smaller-96.json
```
