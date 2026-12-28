# ReFEFF 0.5.0 release comparison · 28 December 2026

This check covers the unreleased rexafs source based on
[1ba53600](https://github.com/Ameyanagi/rexafs/commit/1ba536002f23ad86658ff263f2c4a459ccb2faa7).
The five [locked Rust packages](../../../Cargo.lock) and the
[browser archive](../../../website/src/data/refeff-release.json) trace to
[ReFEFF 0.5.0](https://github.com/Ameyanagi/refeff/tree/2ad69cc20bf601a2f51df5722f68beddbf4c1653).
Native tests used Rust 1.98.1 on a ten-core Apple M4 with 32 GiB of memory
running macOS 27.0.1. We excluded the first numerical check from the timing
comparison because it overlapped compilation. We then ran the optimized
probes one at a time with other builds and numerical experiments paused.

## Release timings

The [22 replays](timings.csv) used the copper request described below.
Elapsed time includes preparing the calculator and scoring the starting
structure, followed by the requested moves. It excludes reading the file,
creating the worker pool, plotting, desktop diagnostics and saving results.
Each short series reports the median of the totals for each version. We
alternated which version ran first in successive pairs. For the single full
pair we ran 0.4.0 first. Each process started with empty calculation caches.

| Attempts | Pairs | ReFEFF 0.4.0, seconds (range) | ReFEFF 0.5.0, seconds (range) | Speedup | Time saved |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 48 | 6 | 1.636 (1.085–1.933) | 1.027 (0.770–1.057) | 1.59× | 37.2% |
| 200 | 4 | 4.706 (4.506–4.861) | 2.725 (2.696–2.812) | 1.73× | 42.1% |
| 10,000 | 1 | 173.233 | 103.879 | 1.67× | 40.0% |

We calculated each speedup by dividing the unrounded 0.4.0 time by the
0.5.0 time. The new build finished sooner in all 11 pairs. Total process
CPU time, summed across threads, fell from 1,112.25 to 633.39 seconds in
the full run. The peak resident set rose from 105.2 to 108.0 MiB. The
separate macOS peak physical footprint fell from 95.9 to 91.8 MiB. Both
builds retained 27,151,336 bytes of numerical cache data. These are
different measures of memory use. The full pair gives one observation per
version. Its 1.67× speedup describes a single pair on this M4. The first
48-attempt pair had the shortest internal times and the largest gaps between
process and internal times (0.375 and 0.330 seconds). Launch overhead,
scheduling and CPU frequency may vary. We did not isolate their effects.

## Reproduce the native comparisons

Use an Apple Silicon Mac with the Rust 1.98.1 toolchain, Clang, Python 3.11
or newer, Git and `curl`. Start at the repository root with the history
containing the base revision. The previous replay executable came from
[0608e7eb](https://github.com/Ameyanagi/rexafs/commit/0608e7eb703a16d08aa70198414495e805f3d2aa).
Its core sources, workspace manifest and lockfile match the pre-upgrade
revision below. The [source patch](replay.patch) reconstructs the measured
0.5.0 code even if the current checkout uses a later release.

The [build script](build.sh) links the [replay](../2026-12-27-rmc/replay.rs)
and [path generator](runner.rs) against each optimized library. The
[recorded request](input.json) retains the numerical inputs to the replay
from the [XrayLarch copper foil measurement](../../../crates/rexafs/tests/testfiles/xraylarch_d867/README.md).
It omits unused project metadata, structural tracking settings and results.
The [path checksums](path-checksums.json) cover the two input files and
each generated path. All outputs go to a new temporary directory.

```sh
set -e
export PYTHON=python3.12
bench="$(mktemp -d)"
records=doc/validation/2026-12-28-refeff
cp "$records"/{build.sh,compare.py,scatter.py,runner.rs,replay.patch,input.json,path-checksums.json} "$bench/"
cp doc/validation/2026-12-27-rmc/replay.rs "$bench/"
cp crates/rexafs/tests/testfiles/xraylarch_d867/feffit/Feff_ZnSe/feff.inp "$bench/ZnSe.inp"
curl -fsSL https://raw.githubusercontent.com/times-software/feff10/0a4fbd797cf72938f64dda034a438ce009ec6eb7/examples/EXAFS/Cu/feff.inp -o "$bench/Cu.inp"
mkdir "$bench/source"
git archive 1ba536002f23ad86658ff263f2c4a459ccb2faa7 \
  Cargo.toml Cargo.lock rust-toolchain.toml .cargo README.md vendor crates py-rexafs |
  tar -x -C "$bench/source"
(
  cd "$bench/source"
  bash "$bench/build.sh" 0.4.0
  git apply "$bench/replay.patch"
  bash "$bench/build.sh" 0.5.0
)
"$PYTHON" "$bench/compare.py" "$bench/replays"
"$PYTHON" "$bench/scatter.py" "$bench/paths"
echo "$bench"
```

For a quick check, run `"$PYTHON" "$bench/compare.py" --smoke "$bench/smoke"`
after building. This runs one 48-attempt pair. The full [comparison](compare.py)
runs all 11 pairs. It verifies the version in each checkpoint and compares the
settings digest and all numerical fields separately. The older same-engine
comparison requires an identical version and will reject this upgrade.

Both scripts set `RAYON_NUM_THREADS=10` and `REFEFF_CACHE=audit`. The
[ReFEFF cache](https://github.com/Ameyanagi/refeff/blob/2ad69cc20bf601a2f51df5722f68beddbf4c1653/crates/refeff-engine/src/cache.rs#L62-L72)
requires `provenance` to enable disk reuse. We used `audit` simply to override
any inherited value. Each process runs under macOS `/usr/bin/time -l`.
Its user and system times are in seconds. Maximum resident set size and peak
memory footprint are in bytes. Divide by 1,048,576 for MiB.

## Copper replay

We used the [release replay](../2026-12-27-rmc/replay.rs) with the
[same measured copper spectrum and settings](../2026-12-27-rmc/README.md#workload-and-reproduction)
as the [previous run](../2026-12-28-rmc/full-run.csv). Each build started
from the original 256-site cell with a 256 MiB cache limit. The search used
fixed reference potentials and seed 20260918.

The [catalogue](../../../crates/rexafs/src/xafs/rmc/paths.rs) allowed up
to four legs. Counting directed paths at the initial positions gave 4,608
active two-leg paths and 12,288 active three-leg paths. No four-leg path
could pass the 4 Å half-length cutoff. The shortest separation was about 2.55646 Å
and each endpoint could move by at most 0.2 Å. Even if both endpoints
moved toward each other, every leg would exceed 2.156 Å.
Four such legs have a half-length greater than 4.312 Å.

Both runs accepted 4,036 of 10,000 attempts and reached a best objective of
0.0765648737567. All acceptance decisions, the initial, current and best
states, random stream, history and diagnostics agreed exactly. The sole
change among the 14 checkpoint fields was the ReFEFF version in
`calculator`. Its settings digest stayed the same.

To repeat the comparison, run each replay as `replay checkpoint.json 10000 256`
and save its JSON output. Extract the `checkpoint` object from each output.
For each digest below, use Python's `json.dumps` with `sort_keys=True`,
`separators=(",", ":")` and `allow_nan=False`. Hash the UTF-8 bytes with
SHA-256. Omit `calculator` only in a copy for comparison. Keep the complete
identity in every saved run.

| Checkpoint | SHA-256 |
| --- | --- |
| ReFEFF 0.4.0 | `deb286963b3bd6b9fb1d23f8d66ef61a52def9da62f171d8ff04dc4790e5c151` |
| ReFEFF 0.5.0 | `9d101f62f3a4b4187adc6b53a045005fc6073cb49de2e371fecbbd15ff0ea251` |
| Both, excluding the calculator identity | `117ba9fe8017fdf2a1a52dc895dc87b1aa193e06214b5226df65fd4779731c8f` |

The 0.5.0 calculator rejected direct continuation of a 0.4.0 checkpoint.
Starting a new 0.5.0 run, saving it after 48 attempts and resuming for four
more reproduced every field of an uninterrupted 52-attempt run. In the
desktop we also recovered the old checkpoint with no spectrum open and
exported it. The exported and project-embedded copies retained every original
field.

The signed [rexafs 0.2.17 desktop](https://github.com/Ameyanagi/rexafs/releases/tag/v0.2.17)
also opened a copy of the 0.4.0 project and continued from attempt 48 to 73.
The 73 decisions and scores matched the uninterrupted 0.4.0 replay.
The only difference in the numerical checkpoint was the missing
[`edge_step_source` field](../../../crates/rexafs/src/xafs/normalization.rs).
The signed app retained the edge step of 2.307739943291919 but omitted
the newer record that the software had selected it automatically.
The random number generator state also matched.

The packaged Apple Silicon app reopened that project directly in Results.
Cancelling the new preview restored the original result. The next preview
saved a separate checkpoint with the same inputs and zero attempts. We
started optimization, paused at 113 attempts, stopped, recovered the run
from disk and resumed to 366. The desktop used automatic cache sizing.
All 14 fields of its numerical checkpoint matched a continuous 366-attempt
replay with a 256 MiB cache. We saved a separate project and verified that
the original project and standalone checkpoint stayed byte-for-byte intact.
See [opening an older checkpoint](../../rmc-desktop-workflow.md#opening-an-older-checkpoint).

## Fresh scattering paths

The [native runner](../../../crates/rexafs/src/xafs/fitting/runner.rs) generated
15 path files each for [Cu](https://github.com/times-software/feff10/blob/0a4fbd797cf72938f64dda034a438ce009ec6eb7/examples/EXAFS/Cu/feff.inp)
and [ZnSe](../../../crates/rexafs/tests/testfiles/xraylarch_d867/feffit/Feff_ZnSe/feff.inp).
This Cu input is separate from the 150 K fit. In all [12 pairs](paths.csv)
each file matched the 0.4.0 name and bytes. The table shows medians across
six pairs per input. We alternated build order and used a new output
directory and process for every call. The [path comparison](scatter.py)
allowed ten Rayon workers for both versions. The median ratio of whole-process
CPU time to wall time rose from 0.98 to 3.09 for Cu and from 0.99 to 3.59 for
ZnSe. The speedups include additional parallelism on this ten-core machine.

| Input | ReFEFF 0.4.0, seconds (range) | ReFEFF 0.5.0, seconds (range) | Speedup | Peak resident memory, 0.4.0 → 0.5.0 |
| --- | ---: | ---: | ---: | ---: |
| Cu | 0.451 (0.427–0.524) | 0.108 (0.101–0.119) | 4.18× | 30.1 → 37.6 MiB |
| ZnSe | 0.781 (0.725–0.852) | 0.180 (0.163–0.189) | 4.34× | 38.3 → 45.4 MiB |

The `paths_s` column measures `run_feff` with `RefeffPipeline`, no timeout,
no `sfconv` stage and `keep_all_outputs` set to false. The process then
parsed every returned path with `feffpath` before exiting. Elapsed time for
the runner fell by 76–77%. Whole-process CPU time fell by about 26% for Cu
and 17% for ZnSe. The larger elapsed-time improvement reflects more work
running concurrently. Path generation and a prepared RMC step have different
costs, so the speedups apply to their respective operations.

## Browser calculation

The [Chromium test](../../../website/tests/browser/scattering.spec.ts) used a
[separate upstream ZnSe input and serial native reference](../../../website/tests/fixtures/refeff-0.5.0/provenance.json).
All 4,010 numeric entries in `chi.dat` and `xmu.dat` met the recorded tolerance.
We also ran the same WebAssembly module under Node 24.22.1 with the
[upstream runner](https://github.com/Ameyanagi/refeff/blob/2ad69cc20bf601a2f51df5722f68beddbf4c1653/wasm/run-wasi.mjs).
Of the 4,010 entries, 1,179 differed numerically. The largest difference
relative to its own tolerance used 41.9% of the permitted margin.

The full replay files were retained locally. The digests, input descriptions
and browser reference are in the repository. Agreement on these examples
does not establish physical accuracy, convergence or equivalence for other
inputs. In particular, the [potential integration corrections](https://github.com/Ameyanagi/refeff/blob/2ad69cc20bf601a2f51df5722f68beddbf4c1653/README.md#L421-L424)
can change a spectrum.
