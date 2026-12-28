# Gradient and population searches in rexafs 0.2.18

[![Time to a checked copper fit and best score at 20 seconds for eleven methods](comparison.png)](comparison.png)

The upper plot compares elapsed time at fixed scores. The lower plot
compares scores at a fixed time. Both use the same 150 K copper foil
measurement. See the [worker comparison](#desktop-worker) and the
[equal-time comparison](#equal-time-search) for the different settings.

## Desktop walkthrough

Both walkthroughs use packaged Apple Silicon builds, the 256-site copper
model and the measured spectrum from the replay below. The screenshots
retain the full 2880 × 1864 window and use indexed PNG color. The
interactive checks ran alongside other work. We exclude their elapsed
times from the benchmarks.

### Refine a single start

In [`fa5026b9`](https://github.com/Ameyanagi/rexafs/commit/fa5026b964a23098e71cfb603eea09f6a0b209d9),
open **Fit → RMC → 3 · Fit settings**. Keep **Gradient starts** at **1**,
choose **4** under **Refinement passes** and click **Gradient fit**.
This action runs the starting fit and up to four further checks.
**Run RMC** starts a separate search from the input.

[![One start and four additional passes selected for a 256-atom copper fit.](refined-settings.png)](refined-settings.png)

The first full check lowered the objective from 3.3329459 to 0.06116425.
All four further checks improved it, reaching 0.0389368 before any RMC
attempts. The 98.83% reduction uses the input as the reference. The
decrease from the first checked start was 36.34%. The measured and
calculated curves still differ, and no RMC convergence assessment is
available at this stage.

[![The four-pass result, the input and measured curves, and the option to start RMC.](refined-results.png)](refined-results.png)

We saved and exported the result. Back in **Fit settings**, we chose
**32**, started a new gradient fit and cancelled when the job bar showed
five completed passes. The original four-pass result returned. **Start
RMC** then ran 48 attempts from that result. It accepted 30 moves and
retained the same best score. We saved a second project, exported it,
quit and reopened it. **Results** showed 48 attempts, four completed
passes and the original gradient score. **Fit settings** retained the
32-pass selection for a future fit.

The [project and export check](refined_project.py) compares both saved
runs to their exported checkpoints, history, gradient records and reports.
It checks score continuity and computes the real and imaginary contributions
from the saved spectra. They were 0.0204057 and 0.0185311 respectively.
The largest displacement in the best structure was 0.199998 Å and the
shortest pair distance was 2.22455 Å. Run the check on the two saved
projects in order, followed by the two corresponding export folders.
The optional fifth argument is the worker's four-pass `run.json` for seed
20260918 and one start.

### Combine gradients with a genetic search and local RMC

Open **Fit → RMC → 3 · Fit settings**, select **Hybrid EA–RMC** and turn
**Use gradients** on. Here eight starts fill eight population slots.
Two members survive each generation and the remaining six each get one
local Monte Carlo attempt. **Run hybrid with gradients** starts both
stages. No separate preview or second start action is needed.

[![Eight gradient starts, a population of eight and three generations on a copper supercell.](hybrid-settings.png)](hybrid-settings.png)

The best of eight checked starts scored 0.0560414. After three
generations the full score fell to 0.0395318, a 29.46% decrease from that
start. The 98.81% figure uses the original input score of 3.3329459.
Neither percentage estimates structural accuracy. The blue and green
curves still differ, particularly beyond the fitted radial range.

[![Three generations completed. The fit plots compare the measurement, initial spectrum and best spectrum.](hybrid-results.png)](hybrid-results.png)

#### Save, cancel and resume

We saved with **⌘S** and added one generation. Cancelling the next
continuation during preparation preserved the fourth generation, its
score of 0.0388836 and the requested increment of one. Retrying reached
five generations and a score of 0.0387896. We saved to a second project,
selected **Export result**, quit the app, reopened that project and
checked that **Results** still showed the fifth generation and its score.

The [project check](project.py) compares the two saved populations
and the final export. Both projects retain identical records for the first
three generations. The exported run, starts, checked gradient updates and
generation records match the corresponding project fields. The script
recomputes the spectral scores and geometric bounds for all 16 saved
population members. Run it with the earlier project, the later project
and the export folder as arguments to reproduce [the five records](project.csv).

Every gradient proposal that reached the full calculation improved this
run's best score. The local searches accepted 19 of 30 moves but never
beat the best gradient candidate in that generation. The desktop project
used a 48-attempt cooling schedule with adaptation frozen after 38
attempts. The timed search below uses the 10,000-attempt schedule.

## Experimental copper replay

The input is the [saved copper foil request](../2026-12-28-refeff/input.json)
from the [ReFEFF comparison](../2026-12-28-refeff/README.md). See that
record for measurement provenance and processing details. The desktop
worker starts with the processed 150 K spectrum and a periodic 4 × 4 × 4
copper cell. All 256 sites absorb. Site zero stays fixed. The remaining
255 sites have displacement limits of 0.2 Å and minimum pair distances
of 1 Å. The catalogue includes paths with up to four legs and a maximum
half length of 4 Å. The energy shift is fixed at zero. The exact prepared
scattering calculator holds the electronic inputs fixed during each fit.

These timings measure a release build on an Apple M4 with 32 GiB of
memory and macOS 27.0.1. The request uses ten workers and parallel path
processing. Each process starts with empty application caches and a
256 MiB scattering cache limit. The limit excludes other process memory.
The [independent check](score.py) recomputes the real and imaginary parts
of the weighted complex R-space residual from the saved spectra with
NumPy. It checks the fixed site, displacement limits and minimum distance
under periodic boundary conditions. This test does not independently
recalculate the electronic structure or establish uniqueness.

### Desktop worker

The [probe](probe.rs) calls the desktop's actual worker. It times startup,
preparation, search, structural tracking and checkpoint writing through
the final completion event. Spectrum processing, project loading, window
rendering and interactive delays are outside the timed interval. The
separate process time includes launching the executable and reading the
request. Peak resident set size and peak memory footprint are the two
different byte counts reported by macOS `/usr/bin/time -l`.

The original target of 0.0765648737567 was selected from the best score in
an earlier 10,000-attempt RMC replay using seed 20260918. That trajectory
first reached it at attempt 9,988. Repeating this endpoint measures timing
variation on a known trajectory. A separate comparison uses round-number
targets 0.2 and 0.1 and seeds 20260918 through 20260921. Both searches
check the full configured score. A gradient trial can move many atoms.
It is not equivalent to a Monte Carlo attempt. The copper gradient uses
one radial table shared across sites. Other compositions, constraints or
path selections can change both speed and fit quality.

#### Matched results with the desktop pass selector

The [worker at `fa5026b9`](https://github.com/Ameyanagi/rexafs/commit/fa5026b964a23098e71cfb603eea09f6a0b209d9)
uses compact transition storage and exposes additional passes. We kept
them off for the time-to-target comparison. Both searches used ReFEFF
0.6.0. Every pair started from the same input and seed and ran in two fresh
processes. We reversed their order between pairs. We paused our other
builds and simulations. Background tasks on the machine remained active.

For the [known target](release-target.csv), RMC first met the threshold
after 9,988 attempts. The gradient search made 12 radial trials, then
confirmed a score of 0.074706 with the full calculator. Every repeat of a
given method produced the same numerical checkpoint. The median worker
times were 62.933 and 0.855 seconds. The median of the four paired ratios
was 72.7×, with a range of 71.8–75.2×. Peak resident memory ranged from
117.8 to 120.4 MiB for RMC and 81.7 to 82.5 MiB for the gradient search.
These measurements compare two ways of reaching a score. They cannot
establish a speedup for a single scattering calculation.

For the [round-number targets](release-transfer.csv), both methods reached
both thresholds on all four seeds. The times below are medians by method.
We divided the RMC time by the gradient time within each pair before
taking the median ratio. The different targets show how strongly the
gain depends on the requested score.

| Target score | RMC | Gradient | Median paired speedup | Range across seeds |
|---:|---:|---:|---:|---:|
| 0.2 | 10.853 s | 0.883 s | 12.6× | 9.5–14.2× |
| 0.1 | 53.466 s | 0.857 s | 61.5× | 60.5–64.4× |

At 0.2 the gradient search needed six or seven trials and RMC needed
1,233–1,846 attempts. At 0.1 they needed 9–12 trials and 8,234–8,716
attempts. These seeds vary the search while holding the measurement,
starting model and physical assumptions fixed.

#### What happens without a score target?

For these [fixed budgets](release-budget.csv), seed 20260918 was the same
for the one-start fit and the unassisted RMC searches. Several starts use
successive seeds and increase the initial coordinate jitter from 0.003 Å
to 0.015 Å per axis. Each row represents one fresh process. Additional
refinement passes were off.

| Search | Work | Worker time | Best score | Peak resident memory |
|---|---:|---:|---:|---:|
| RMC with the earlier 0.5.0 engine | 10,000 moves | 84.318 s | 0.076565 | 133.4 MiB |
| RMC with 0.6.0 | 10,000 moves | 64.112 s | 0.076565 | 117.0 MiB |
| Gradient, one start | 16 trials | 0.964 s | 0.061164 | 82.9 MiB |
| RMC from the one-start fit | 10,000 moves | 59.075 s | 0.061164 | 335.1 MiB |
| Gradient, eight starts | 128 trials | 4.190 s | 0.056041 | 84.5 MiB |
| Gradient, 32 starts | 512 trials | 15.188 s | 0.054757 | 85.7 MiB |

Both unassisted RMC builds accepted 4,036 moves. All numerical fields
matched the [earlier 0.4.0 and 0.5.0 comparison](../2026-12-28-refeff/README.md#copper-replay).
The SHA-256 excluding the calculator identity was
`117ba9fe8017fdf2a1a52dc895dc87b1aa193e06214b5226df65fd4779731c8f`.
The 0.5.0 build predates the changes to reXAFS path evaluation as well
as the engine upgrade. These single runs cannot isolate the effect of
the engine version.

The one-start fit scored 20.1% lower than the ordinary 10,000-move
result on this seed. A fresh worker reloaded that fit and accepted
3,698 of 10,000 moves without lowering the best score. Its peak resident
memory was higher than in the other rows. A single peak cannot establish
the memory cost of resuming a fit. Inspect the
[separate memory checks](#where-does-the-worker-use-memory) before
choosing a cache budget.

#### How many passes should I try?

On this copper example, try **one start and four passes** before adding
more starts. It finished sooner and gave a lower score than eight starts
without refinement on all six seeds. The paired median reductions were
38.7% in worker time and 30.5% in score. This compares the desktop choices,
which also change the initial jitter. It does not isolate the effect of
the number of starts.

The [36 runs](refine.csv) rotated the six combinations through the
running order. Each row shows the median of six measurements. For the
last column we paired the score with the unrefined result at the same
seed and start count before taking the median decrease. Each pass
refreshes the estimate of higher-order scattering, makes up to 64 radial
trials and checks the resulting proposal against the full objective.

| Starts | Pass limit | Worker time | Best score | Decrease from no passes |
|---:|---:|---:|---:|---:|
| 1 | Off | 0.876 s | 0.062839 | — |
| 1 | 4 | 2.568 s | 0.039065 | 38.4% |
| 1 | 32 | 14.301 s | 0.033836 | 46.5% |
| 8 | Off | 4.212 s | 0.056149 | — |
| 8 | 4 | 5.813 s | 0.038236 | 31.5% |
| 8 | 32 | 17.639 s | 0.033472 | 39.4% |

All runs improved with each increase in the limit. Going from four to
32 passes with one start reduced the score by a further 13.3% at the
paired median. At eight starts, seed 20265918 stopped on pass 12 when
the proposal failed to improve the full score. Every other run reached
its pass limit. None of these training scores measures how well the
coordinates match the material. See the [simulations with known
structures](#do-further-passes-recover-the-structure) for that distinction.

#### Matched desktop results before compact transition storage

The first [paired timings](target.csv) used the worker sources at
[`8b0093e1`](https://github.com/Ameyanagi/rexafs/commit/8b0093e19bcf86d7f435eed5054ab0d9b0576d87).
The four ratios of RMC to gradient wall time ranged from 60.5 to 74.4.
The median of the four ratios was **69.5**. This compares two searches
in the same ReFEFF 0.6.0 build. It measures one known objective on one
trajectory. It cannot predict the time for a different material.

| Search | Work at first hit | Median worker time | Checked score | Peak resident memory |
|---|---:|---:|---:|---:|
| RMC | 9,988 attempts | 60.384 s | 0.076565 | 119–1,589 MiB |
| Gradient | 12 trials | 0.856 s | 0.074706 | 83–85 MiB |

Search order reversed on even pairs. All four repeats of each search
produced the same numerical checkpoint. The timing and memory readings
varied with the machine under normal use, including background indexing.
Resident memory includes temporary allocations and retained allocator
pages. The reported peak alone cannot establish a memory leak.

Both searches reached both [round-number targets](transfer.csv) on all
four seeds. These paired ratios compare two fresh processes per seed and
target, in alternating order.

| Target | Median RMC time | Median gradient time | Median paired speedup | Range |
|---|---:|---:|---:|---:|
| 0.2 | 12.707 s | 0.940 s | 13.7× | 9.5–15.3× |
| 0.1 | 58.690 s | 0.957 s | 62.7× | 58.7–66.2× |

The larger speedup at 0.1 reflects the work needed to improve this
particular RMC trajectory. Four seeds on the same spectrum provide no
estimate of variability across materials.

The [fixed-budget checks](budget.csv) use the same seed without a target.
Intermediate ReFEFF 0.5.0 and the 0.6.0 worker produced identical numerical
checkpoints after 10,000 RMC attempts, including 4,036 accepted moves.
The two check runs lasted 82.75 s and 68.31 s respectively. Each ran
once, so they do not establish a version-to-version speedup.

| Gradient starts | Total trials | Worker time | Best checked score |
|---:|---:|---:|---:|
| 1 | 16 | 1.02 s | 0.061164 |
| 8 | 128 | 4.40 s | 0.056041 |
| 32 | 512 | 17.79 s | 0.054757 |

The single start uses 0.003 Å jitter. Eight and 32 starts use 0.015 Å
and share the same first eight seeds and radial tables within each run.
A fresh worker reopened the one-start result, ran 10,000 more RMC attempts
in 67.86 s and retained the same best score.

#### Reproduce the worker runs

These are the SHA-256 checksums of the release-mode worker executables on
this Mac. Each source revision predates the public release tag. Only the
probe uses the extra entry point. We verified its inputs against the
committed core, desktop and example sources, manifests and lock file.

| ReFEFF | Worker revision | SHA-256 |
|---|---|---|
| 0.5.0 | `03fed602` | `a1ef8742f3e9e6833df8b7cbf8ad16a16949d1475d18320e2698b177d51d9904` |
| 0.6.0 | `8b0093e1` | `5c45fbbb62458321d22de23767164982c289f132b4c605c147e483f80bddca53` |
| 0.6.0 | `fa5026b9` | `0c96135f52e21e24e461a6ceacac9d0742993fb73ed66bc1c675f78bba8af1b3` |

The original 0.5.0 probe read seed 20260918 from the saved request.
The published probe also accepts a seed override. Every 0.5.0 run uses
the original seed, verified from its checkpoint. The preparation script
omits the resume handshake for the earlier desktop interface.

To reproduce, copy the source at
[`03fed602`](https://github.com/Ameyanagi/rexafs/commit/03fed60292b60665a5dd7018fef7275d458ac8ba)
for the intermediate 0.5.0 engine and the chosen 0.6.0 revision
to disposable folders outside the checkout. The earlier revision was a
development build. Stable 0.2.17 used ReFEFF 0.4.0. The
[preparation script](prepare.py) adds only a binary target, renames the
windowed entry point in a source copy and appends the worker invocation.
Run these commands from the repository root using Python with NumPy.
Each output directory must be new.

```sh
protocol="$PWD/doc/validation/2026-12-28-gradient"
mkdir binaries
for version in 050 060
do
    export CARGO_TARGET_DIR="$PWD/target/probe-$version"
    python3 "$protocol/prepare.py" "source-$version"
    (
        cd "source-$version"
        cargo +1.98.1 build --release --locked -p rexafs-gui --bin rexafs-worker-probe
    )
    cp "$CARGO_TARGET_DIR/release/rexafs-worker-probe" "binaries/worker-$version"
done
unset CARGO_TARGET_DIR
for suite in smoke target budget transfer refine
do
    python3 "$protocol/desktop.py" "$suite" "results-$suite" --binaries binaries
done
```

Keep independent target folders for the two source trees. Reusing a
build directory between copies of the same package can leave the previous
binary in place. Verify the engine recorded by the checkpoint and the
source paths in Cargo's `.d` files before interpreting the timings.
Use `refine` only with a build that supports the new pass selector.
For that suite the [worker probe](prepare.py) supplies the selected
limit to the same action that the desktop uses. It rotates all six
combinations of one or eight starts and zero, four or 32 extra passes
across six seeds, beginning at 20260918 and adding 1,000 each time.
The verifier checks the original starts and the common prefix of the
two refinement histories for exact agreement at each seed.

For the [memory comparison](allocation.py), prepare a worker from each
of the two 0.6.0 revisions. Save the earlier one in `before/worker-060`
and the later one in `after/worker-060`. Both runs in a pair use the same
seed, target of 0.1 and limit of 10,000 RMC attempts. The order reverses
in the second and fourth pairs. The verifier compares the attempt count,
accepted moves, score, full path evaluations and numerical checkpoint.

```sh
python3 "$protocol/allocation.py" results-memory --before before --after after
python3 "$protocol/summary.py" worker
python3 "$protocol/summary.py" allocation
```

To regenerate the opening chart, install CairoSVG with its Cairo runtime
and run `python3 "$protocol/figure.py" comparison.png` in a folder
without an existing file of that name. The [plotting script](figure.py)
reads the same worker and equal-time CSV files as the summary.

The summary reads the CSV files published beside it. The verification
scripts read the raw result folders. Omit the executable arguments when
checking saved outputs. The numerical digest uses the complete checkpoint
except for the calculator identity, which is checked separately. It uses
SHA-256 over sorted, compact Python JSON. The CSV files retain the
individual measurements. The larger checkpoints and process logs stay
outside the repository.

### Where does the worker use memory?

#### Before and after compact transition matrices

The [matched runs](allocation.csv) compare `8b0093e1` with `fa5026b9`.
Both used ReFEFF 0.6.0, the RMC search and a score target of 0.1. Each
pair reached the same attempt and acceptance counts, number of exact
path calculations, score and numerical checkpoint. The release workers
ran in alternating order, each in its own process.

| Seed | Attempts | Original peak RSS | Compact peak RSS | Original time | Compact time |
|---|---:|---:|---:|---:|---:|
| 20260918 | 8,716 | 1,524.9 MiB | 82.7 MiB | 54.58 s | 53.68 s |
| 20260919 | 8,582 | 1,509.9 MiB | 82.9 MiB | 52.68 s | 51.59 s |
| 20260920 | 8,567 | 1,463.9 MiB | 82.9 MiB | 52.99 s | 52.70 s |
| 20260921 | 8,234 | 83.9 MiB | 83.0 MiB | 50.94 s | 51.64 s |

Median peak resident set size (RSS) fell from 1,486.9 to 82.9 MiB.
The median of the four paired decreases was 94.4%. The corresponding
macOS peak physical footprint fell from a median 595.3 to 67.3 MiB,
an 88.7% paired decrease. Median paired time fell only 1.1%.

The [smaller transition matrices](../../rmc-acceleration.md#transition-storage-in-0218)
reduce temporary storage per calculation. Other code also changed between
the two revisions. One earlier run already had a small peak, and even
the same seed produced widely varying peaks in the earlier replay.
Four pairs on this machine cannot establish the cause of each peak,
a memory ceiling or the saving on a different workload.

#### Sample the heap during longer runs

We recorded [84 samples](heap.csv) from a separate macOS build of
[`fa5026b9`](https://github.com/Ameyanagi/rexafs/commit/fa5026b964a23098e71cfb603eea09f6a0b209d9).
We kept the ten workers, 256 MiB cache limit and seed 20260918 fixed.
We enabled parallel path evaluation for the first and last runs and
disabled it for the middle two. All four runs completed 10,000 attempts
with 4,036 accepted moves and identical numerical checkpoints. Other
validation jobs were active during these runs. The time column locates
each sample within its run and does not enter a speed comparison.

| Run | Parallel paths | Largest sampled cache | Largest sampled live heap | Largest sampled heap allocation | Process peak RSS |
|---|---|---:|---:|---:|---:|
| 1 | Yes | 27.0 MiB | 54.7 MiB | 114.9 MiB | 130.0 MiB |
| 2 | No | 26.9 MiB | 54.7 MiB | 114.9 MiB | 134.4 MiB |
| 3 | No | 26.9 MiB | 54.7 MiB | 114.9 MiB | 135.8 MiB |
| 4 | Yes | 26.8 MiB | 54.7 MiB | 114.9 MiB | 130.3 MiB |

The [macOS sampler](heap.c) reads allocator statistics and task memory
at the first progress event, roughly every 500 attempts and on completion.
The worker's cache counter estimates retained numerical data. The
allocator reports bytes in use and total storage held by its zones.
Resident set size (RSS) measures pages resident for the process. These
quantities overlap. Adding them would count some allocations twice.
The allocator's `max_size_in_use` field returned zero throughout, so we
report the largest observed value of `size_in_use`. A short-lived peak
between samples can escape detection. We also checked the operating
system's process peak with `/usr/bin/time -l`.

At about 500 attempts the live heap occupied 44.6–44.7 MiB. It rose to
50.1 MiB around 9,500 attempts and 54.7 MiB at completion. The retained
cache fell to 25.9 MiB. Disabling parallel paths had little effect in
these four runs. The observations cannot identify the cause of the
larger peaks in the earlier build or rule out growth in longer fits.

To repeat this check on macOS, first run [prepare.py](prepare.py) on
a disposable source copy as above. The [instrumentation](instrument.py)
adds a second diagnostic binary to that copy. It leaves the normal
worker and app unchanged. Run from the repository root with Xcode
command line tools installed.

```sh
export CARGO_TARGET_DIR="$PWD/target/heap-diagnostic"
mkdir -p "$CARGO_TARGET_DIR"
clang -O2 -Wall -Wextra -Werror -c "$protocol/heap.c" -o "$CARGO_TARGET_DIR/heap.o"
python3 "$protocol/instrument.py" source-060
(cd source-060 && cargo +1.98.1 rustc --release --locked -p rexafs-gui \
  --bin rexafs-heap-probe -- -C "link-arg=$CARGO_TARGET_DIR/heap.o")
python3 "$protocol/heap.py" results-heap --binary "$CARGO_TARGET_DIR/release/rexafs-heap-probe"
unset CARGO_TARGET_DIR
```

### Equal-time search

The [search comparison](search.py) uses the
[Rust example](../../../crates/rexafs/examples/rmc_search_benchmark.rs)
in a fresh process per run. It rotates the order of eleven methods across eleven
seeds spaced 1,000 apart. Each gets 20 seconds including preparation.
The trace includes only completed work. A new population or generation
enters when all members have been checked. A late finish increases process
time and earns no credit. The reported score at a deadline is the best
checked objective available by then, including the initial state.

Genetic and hybrid methods use eight individuals and two elites. A high
generation limit leaves elapsed time as the practical stopping rule.
The hybrid adds one local RMC attempt per nonelite child.
Seeded methods share the same first eight starts as the independent
gradient search, with 0.015 Å coordinate jitter and at most 16 trials per
start. The runner checks their starting scores for agreement.

| Method | Initial population or state | Work credited after initialization |
|---|---|---|
| `gradient` | Input | Independent gradient starts |
| `corrected` | One gradient start and the input | Update the best structure's residual and take up to 64 gradient trials per pass |
| `rmc` | Input | Single RMC attempts |
| `genetic` | Input and ordinary mutations | Ordinary genetic generations |
| `seeded` | Eight gradient starts | Ordinary genetic generations |
| `local` | Eight gradient starts | Single-site mutations with one ordinary crossover per generation |
| `guided` | Eight gradient starts | Gradient-guided generations |
| `hybrid` | Input and ordinary mutations | Ordinary generations with local RMC moves |
| `seeded-hybrid` | Eight gradient starts | Ordinary generations with local RMC moves |
| `local-hybrid` | Eight gradient starts | Single-site mutations and one ordinary crossover with local RMC moves |
| `guided-hybrid` | Eight gradient starts | Gradient-guided generations with local RMC moves |

The `corrected` control uses one unchanged elite and one gradient child.
It has no crossover, random mutations after initialization or local moves.
Its first fit uses the same seed and jitter as the first of the eight
starts. The other guided runs combine this same update with crossover and
single-site mutations. See the [generation rules](../../rmc-gradient.md#start-a-genetic-search-with-gradient-fits).
The local controls isolate the effect of smaller mutations. The guided
methods replace one such mutation with a gradient trial when the elite changes.
All runs omit optional shell statistics. RMC attempts and genetic generations
have the same high limit of one million. Only `corrected` may finish early.
Once a deterministic update fails it stops and keeps its best score for
all later deadlines. The retained update count includes any late gradient
check, just as the process time includes work past the deadline.
The input cools linearly from 0.001 to zero over 10,000 attempts and
freezes adaptation after 8,000. The deadline truncates this schedule.
Hybrid searches count only local attempts towards cooling. This measures
the supplied settings, without tuning the cooling for shorter runs.
This comparison excludes the desktop's rendering and checkpoint overhead.
The core uses one cached snapshot per site for independent starts and
RMC. A population of size `n` allows up to `n + 1` snapshots per site
within the same 256 MiB budget. In particular, the `corrected` control
uses three snapshots per site and 0.015 Å jitter. A one-start desktop
fit uses one snapshot per site and 0.003 Å jitter.

```sh
cargo +1.98.1 build --release --locked -p rexafs --features refeff-runner \
  --example rmc_search_benchmark --example rmc_posterior --example rmc_mixture
python3 "$protocol/search.py" results-search --binary target/release/examples/rmc_search_benchmark
```

Omit `--binary` or `--binaries` to recheck the stored runs without fitting.

#### Which search gave the lowest score?

The [121 runs](search.csv) used the release example from
[`735c5c66`](https://github.com/Ameyanagi/rexafs/commit/735c5c6696cd79c446c25d7bee4b6bb44adfed10).
Its SHA-256 was
`e070642bd2cd4c3d204ca396a71c27c866c2dd926123a92b4aaa3f5810a919c1`.
The table shows the median of the 11 checked scores at each deadline
and the full range at 20 seconds. Lower is better. Run
`python3 "$protocol/summary.py" search` to recompute the table and
pairwise comparisons from the measurements.

| Method | 5 s | 10 s | 20 s | Range at 20 s |
|---|---:|---:|---:|---:|
| Repeated gradient correction | 0.03807 | 0.03552 | 0.03167 | 0.03109–0.03319 |
| Guided genetic | 0.04247 | 0.03790 | 0.03608 | 0.03368–0.03805 |
| Guided hybrid | 0.04247 | 0.03834 | 0.03750 | 0.03622–0.03856 |
| Independent gradient starts | 0.05604 | 0.05520 | 0.05281 | 0.05035–0.05543 |
| Local genetic | 0.05574 | 0.05445 | 0.05317 | 0.04749–0.05645 |
| Local hybrid | 0.05581 | 0.05473 | 0.05321 | 0.04715–0.05615 |
| Seeded genetic | 0.05609 | 0.05609 | 0.05609 | 0.05035–0.05851 |
| Seeded hybrid | 0.05609 | 0.05609 | 0.05609 | 0.05035–0.05851 |
| RMC | 0.25460 | 0.19976 | 0.16149 | 0.15667–0.19583 |
| Hybrid | 1.31671 | 0.94401 | 0.52635 | 0.44211–0.64892 |
| Genetic | 1.31671 | 0.85842 | 0.54213 | 0.42078–0.61431 |

For each seed we divided the score decrease by the baseline score, then
took the median. At 20 seconds, combining gradient starts and later
corrections with genetic search reduced the score by 93.5% relative to
ordinary genetic search. The corresponding reduction for hybrid search
was 93.0%. Both comparisons also change the mutation rules and starting
population. To isolate the effect of the later corrections, compare the
guided searches with controls that start from the same eight fits.
Relative to seeding alone the decreases were 34.7% and 33.1%. Compared
with the local mutation controls they were 31.6% and 29.3%. Both guided
methods beat all three of their respective controls for every seed.
These percentages compare fit quality at equal elapsed time.

Repeated correction from one start scored lowest for all 11 seeds.
Its median paired reduction was 39.2% versus independent gradient starts
and 12.3% versus guided genetic search. It finished 39–46 passes, with
one run stopping early. Genetic guidance completed 19–29 generations.
The hybrid spent part of the budget on local RMC moves and finished
13–18 generations. It beat guided genetic search for one seed.
The desktop offers up to 32 extra passes, so its one-start measurements
differ in both jitter and pass count from this control.

The corrected runs used 138–140 MiB peak resident memory, compared with
315–317 MiB for the two guided methods. These values include the different
snapshot and population requirements. One of the short RMC runs peaked at
214 MiB. Startup, operating system activity and cache behavior affect what
finishes by each deadline. The ordering applies to this input, cooling
schedule and budget. It says nothing about which fit recovers the true
coordinates of the foil.

The later desktop refinement work moved the correction into a shared
function. To check the change, we reran `guided`, `guided-hybrid` and
`corrected` at [`fa5026b9`](https://github.com/Ameyanagi/rexafs/commit/fa5026b964a23098e71cfb603eea09f6a0b209d9)
with seeds 20260918, 20264918 and 20270918. Each replay had an 11-second
limit. We compared the initial state, evolutionary settings, best starting
score and every score through the last generation both runs completed.
All [nine comparisons](prefixes.csv) matched exactly. The last column
is SHA-256 over the common list of scores, starting with the input and
initial population, serialized by Python's `json.dumps` with compact
separators. The reruns check numerical agreement only.

### How far should a single gradient search go?

The [trial-limit check](depth.py) compares 16, 64, 128 and 256 trials on
the experimental foil and six synthetic controls. Each condition uses
the first six search seeds, with single-start jitter of 0.003 Å per axis.
It uses one final full check per run, with the higher-order scattering
contribution held at the input during the approximate search. These
168 [checked fits](depth.csv) measure the effect of the limit on the
score. Elapsed time was excluded from this experiment.

| Input | Median at 16 | Median at 64 | Median at 128 | Median at 256 |
|---|---:|---:|---:|---:|
| Cu foil | 0.06284 | 0.04513 | 0.04195 | 0.04041 |
| Ordered Cu₈Pd₂₄ | 7.77 × 10⁻⁵ | 6.53 × 10⁻⁵ | 8.47 × 10⁻⁵ | 1.40 × 10⁻⁴ |
| Random Cu₈Pd₂₄ | 0.001466 | 0.000269 | 0.000396 | 0.000415 |
| Cu₁₃ cuboctahedron | 0.009010 | 2.94 × 10⁻⁵ | 2.76 × 10⁻⁵ | 2.83 × 10⁻⁵ |
| Cu₁₃ icosahedron | 0.000295 | 0.000103 | 0.000103 | 1.24 × 10⁻⁵ |
| Cu₁₉ octahedron | 0.000123 | 1.07 × 10⁻⁵ | 8.63 × 10⁻⁶ | 7.88 × 10⁻⁶ |
| Cu₁₉ double icosahedron | 2.63 × 10⁻⁵ | 3.87 × 10⁻⁶ | 3.55 × 10⁻⁶ | 3.67 × 10⁻⁶ |

Compare columns within one row. The foil fits a complex radial residual,
whereas the [synthetic examples](../../../crates/rexafs/examples/rmc_hypotheses.rs)
fit k²-weighted spectra over 3–10 Å⁻¹. For each synthetic case the fit
uses the generating motif with its ideal starting positions. The two
distance columns give the root mean square error in Å over labelled
interatomic distances relative to the displaced truth. The alloy uses
minimum distances across periodic images. The controls do not test
identification of an unknown motif. More trials improved all six foil
fits at 128 compared with 16, but the ordered alloy improved in only
three of six. The desktop keeps the 16-trial starting fit. Guided
generations update the approximation before taking more trials.

```sh
cargo +1.98.1 build --release --locked -p rexafs --features refeff-runner \
    --example rmc_gradient --example rmc_hypotheses
python3 "$protocol/depth.py" results-depth --binaries target/release/examples
```

### Do further passes recover the structure?

The [refinement check](refinement.py) pairs three fits to each training
spectrum. They start with the same 16-trial budget, seed and 0.003 Å
jitter. The only change is the limit of zero, four or 32 extra passes.
Each pass updates the higher-order scattering estimate and takes up to
64 radial trials. An independent calculation of the k²-weighted score
checks the fit against the training spectrum, the noiseless signal and,
for noisy data, a held-out noise realization.

There are six fixed structures. The
[generator](../../../crates/rexafs/examples/rmc_hypotheses.rs) displaces
each coordinate of the ideal motif uniformly by up to 0.035 Å with seed
71903. The fits use the correct motif, a 0.12 Å displacement limit and the
same pinned electronic model. The distance error is the root mean square
difference in Å between the fitted and true labelled pair distances.
The noiseless controls use six optimizer seeds per structure. Here the
validation and training signals coincide. They provide 108 fits and no
independent validation spectra.

For each structure and each nonzero noise level, 24 training and validation
pairs use independent Gaussian noise with standard deviation 0.005 or
0.05 in k²χ, corresponding to those values divided by k² in χ. Each
measurement contains 71 points at 3–10 Å⁻¹. NumPy 2.0.2 uses PCG64
with the experiment seed 20261228, the structure index, the noise level
index and the draw number. The optimizer seed also changes between
draws. Only the training vector reaches the optimizer. These 864 fits
measure sensitivity to noise and initialization with known structures.
They cannot establish performance on an unseen motif, a wrong electronic
model or an experimental structure without known coordinates.

```sh
python3 "$protocol/refinement.py" results-refinement --binaries target/release/examples
```

#### When did a better fit predict a second measurement?

The [972 fits](refinement.csv) used the release examples from
[`fa5026b9`](https://github.com/Ameyanagi/rexafs/commit/fa5026b964a23098e71cfb603eea09f6a0b209d9).
The [per-structure tables](refinement.md) report the median errors, median
paired changes and counts of improvements. All 3,143 recorded passes
attempted at least one radial trial. The largest displacement across the
fits was 0.10195 Å.

The table counts the draws in which allowing up to four passes reduced the
error compared with the same start and no extra passes. Each entry is out
of 24. The noise columns give the standard deviation in k²χ in Å⁻². Each
validation draw uses an independently simulated measurement of the same
structure. The distance columns measure how often the fit moved closer to
the true pair distances.

| Fixed geometry | Validation at 0.005 | Distances at 0.005 | Validation at 0.05 | Distances at 0.05 |
|---|---:|---:|---:|---:|
| Ordered Cu₈Pd₂₄ | 24 | 8 | 13 | 8 |
| Random Cu₈Pd₂₄ | 24 | 17 | 22 | 11 |
| Cu₁₃ cuboctahedron | 24 | 4 | 24 | 4 |
| Cu₁₃ icosahedron | 24 | 1 | 24 | 2 |
| Cu₁₉ octahedron | 24 | 18 | 13 | 1 |
| Cu₁₉ double icosahedron | 24 | 0 | 10 | 0 |

At the lower noise level every validation score improved, yet the
distance error increased in all 24 draws for the double icosahedron.
Even with noiseless input, four passes lowered the fitted error for
all six starts of that particle and increased the distance error for
all six. Several geometries can explain a spectrum closely.

At the higher noise level, raising the limit from four to 32 improved
the training score for 19 draws of the Cu₁₉ octahedron. Of those 19,
only three improved the independent score. The other 16 got worse.
Five more draws were unchanged. On ordered Cu₈Pd₂₄, comparing four
passes with zero, the median validation score rose from 0.0026288 to
0.0026554 Å⁻⁴ even though 13 of 24 paired scores improved. The median
of the individual changes and the change between medians measure
different quantities.

Use repeated measurements and structural constraints to decide how
much refinement is credible. Selecting a pass limit on a validation
spectrum makes it part of model selection. Reserve another independent
measurement if you need a final test of predictive error.

## Synthetic measurement controls

The [coverage check](coverage.py) tests the published API through the
[phase comparison program](../../../crates/rexafs/examples/rmc_posterior.rs).
It uses separate fixed spectra for copper, cuprite (Cu₂O) and tenorite
(CuO) from the [mixture example](../../../crates/rexafs/examples/rmc_mixture.rs).
The generating library displaces each Cartesian coordinate uniformly by up
to 0.025 Å with seeds 77001–77003. The second library uses the ideal cells.
These are simulated observations with known truth.

We fix the Cu₂O edge contribution at 30%, vary the CuO contribution across
0%, 1%, 2.5%, 4.9%, 5% and 20%, and assign the balance to Cu. The 4.9%
case deliberately falls between grid points. Each condition uses 500
independent Gaussian noise vectors from NumPy's default generator with seed
20261228. We reuse vectors across conditions. On the 91-point grid, the
dimensionless standard error of χ is 0.0015 and the correlation between
points `i` and `j` is `0.5^|i−j|`. All seven nonempty phase subsets have
equal prior weight. Positive grid allocations within a subset have equal
probability with denominator 400. See the
[statistical assumptions](../../rmc-gradient.md#check-the-error-bars).

The matched controls use the generating library and the actual covariance.
The ideal library and the runs reporting half the true standard error are
deliberate violations. A matched row fails the regression check if the
number of joint hits is more than four binomial standard deviations below
the 95% expectation. This software guard is separate from the
[95% Wilson intervals](https://www.itl.nist.gov/div898/handbook/prc/section2/prc241.htm)
for the simulated coverage rate in each row. Empty intervals are misses
and excluded from the mean interval width. Coverage refers to all three
contributions at once. The separate posterior summaries depend on the
model weights, allocation prior and grid.

```sh
target/release/examples/rmc_mixture --demo 0 20261001 0.015 > demo.json
python3 "$protocol/coverage.py" target/release/examples/rmc_posterior demo.json results-coverage
```

### Results on 10,000 simulated measurements

The [coverage counts](coverage.csv) represent 20 conditions of 500 draws
each. The combined analysis gives the generating and ideal libraries
equal prior weights. It integrates the 80,601 allocations in each library
and takes a separate union of the simultaneous confidence intervals.
The same noise vectors recur across conditions, so the rows cannot be
treated as 10,000 independent measurements of the coverage rate.

| Spectra used for analysis | Assumed standard error | All three fractions covered, out of 500 per composition |
|---|---:|---:|
| Generating | 0.0015 | 481 in every row |
| Generating and ideal | 0.0015 | 485–488 |
| Ideal only | 0.0015 | 1–57 |
| Generating | 0.00075 | 277 in both tested rows |

For the generating library the estimated joint coverage was 96.2% (95%
Wilson interval 94.1–97.6%). For the two-library analysis a joint hit
requires every true contribution to lie in its own union. Different
libraries may supply the intervals for different phases. Only the 0%
and 20% CuO mixtures were tested with half the true standard error.
These results depend on the simulated structures and noise. In particular,
the ideal-library failures show how strongly structural bias can affect
concentration estimates.

At 1% true CuO the combined 95% Bayesian interval included the true CuO
contribution in 379 of 500 draws. The CuO confidence union covered it in
497 and all three unions covered their targets in 487. At 4.9% true CuO,
32 draws assigned at least 95% posterior probability to a contribution
of 5% or more. A posterior threshold alone cannot establish a detection
limit. See [how to report the intervals](../../rmc-gradient.md#check-the-error-bars).

The [independent check](direct.csv) evaluates all 14 combinations of
library and phase set on draws 0, 250 and 499 for each composition. It
uses the 91 observed values directly. For residuals divided by 0.0015
it leaves the first term unchanged and replaces each subsequent term
`rᵢ` by `(rᵢ − 0.5 rᵢ₋₁) / √0.75` before summing squares. This removes
the known first-order correlation without using the Rust matrix
factorization. All checked marginal quantiles agreed within 10⁻¹⁴.
The largest absolute difference over library weights, mean fractions,
presence probabilities and probabilities of at least 5% was 6.22 × 10⁻¹⁵.

In the CSV, `credible` and `confidence` count CuO interval hits, `joint`
counts simultaneous hits and `empty` counts missing CuO bounds. The
`reported` and `reported_ge_05` counts use a 95% posterior threshold for
presence and a contribution of at least 5%, respectively. `flagged` means
every candidate library had residual probability below 0.001. `coarse`
counts grids with a step above one standard deviation. Widths and biases
are fractions of the Cu edge. The width of a union excludes gaps.
