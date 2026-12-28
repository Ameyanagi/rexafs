# rexafs application audit · 27 December 2026

This audit describes the original checkout. See the [follow-up and regression checks](fixes.md) for subsequent changes.

**Original recommendation for the pre-fix checkout — hold release.** Fix the silent changes to scientific results, the blocked save workflow and the Python source package first. The highest-value performance work is to bound comparison jobs and make Live process only changed data.

The review covered the unreleased changes on top of `2644b932` on `feature/desktop-review-followup`, including untracked files. The manifests identify the tree as 0.2.12. This is a point-in-time review of that checkout. It does not establish which issues affect published releases.

Claude Opus 5.6 reviewed desktop workflows. Gemini 4 Neon reviewed resource use and concurrency. GPT Astra reviewed numerical algorithms, bindings, packaging and integration, checked the other reviews against the code and ran the probes. The [reproduction notes](probes.md) include the inputs and unexpected results. **Reproduced** means a local probe exercised the failing operation. **Traced** means the code establishes the path, with the proposed test still to run. Visual observations use archived screenshots. Scaling estimates count operations, without predicting elapsed time.

## Priorities

| Order | Work | Acceptance check |
| --- | --- | --- |
| Before releasing | Fix the seven [scientific findings](#scientific-results-and-algorithms) and [source packaging](#release-and-developer-workflow). | All seven reproducers produce the intended values or actionable errors. A source archive installs in isolation. |
| Before long acquisitions | Address [save, undo and restart](#project-integrity-and-desktop-workflows) and Live session isolation in finding 16. | Remove, receive, undo, save and reopen a Live average. An old session cannot validate a new model. |
| For large collections | Start with [comparison and idle Live work](#performance-and-memory), then optimize repeated fits. | Complete a 1,152-trace comparison without silent eviction. Idle polling processes no historical indexes after recovery. |
| For everyday use | Improve [failure explanations, focus and plot context](#usability-and-accessibility). | Users can identify the fit interval, resolve a missing path and cancel an edit by keyboard. |

## What to check in existing work

- Recheck fits made with nondefault background grid spacing, prepared k grids starting above zero, requested Fourier distances above 10 Å, or zero-width Kaiser–Bessel windows. Verify the effective spacing, weights and actual fit interval before interpreting the output.
- In a Series run that followed processing weights, compare the saved per-frame weight against the result. When all frames should use one weight, set it explicitly. For different weights, check individual fits until the Series path is fixed.
- Pause Live and finish calculations before saving or restarting. Avoid removing a running average and then undoing removal during acquisition. No probe overwrote an existing project.

## Scientific results and algorithms

Here, k is photoelectron wave number in inverse angstroms (Å⁻¹), χ(k) is the dimensionless oscillating signal and R is the Fourier distance in angstroms (Å). A weight w multiplies χ by k raised to the power w. The synthetic sine tests use the [rexafs Fourier convention](../../../doc/processing-theory.md#L172) with no scattering phase. They test numerical coordinates, without establishing physical bond lengths. The [fitting guide](../../../doc/fitting-statistics.md#L108) explains the residuals, the differences between fit spaces and the role of noise scaling.

### 1. A fit can use the wrong k spacing or origin · High · Reproduced

On 481 samples spaced by 0.025 Å⁻¹, the test oscillation for R = 4 Å peaked at **1.99418 Å** with the default fit settings and **3.98835 Å** with the correct spacing. The difference comes from the axis calibration. A given Fourier bin has half the distance when the assumed sample spacing doubles. The fit can therefore select the wrong bins, even when its preview looks consistent.

[Background processing](../../../crates/rexafs-gui/src/params.rs#L2224) can produce the finer [k grid](../../../crates/rexafs/src/xafs/background.rs#L880). The [single fit](../../../crates/rexafs-gui/src/fitting.rs#L590), [joint fit](../../../crates/rexafs-gui/src/joint_fitting.rs#L298) and [preview](../../../crates/rexafs-gui/src/app/shell/fit_preview.rs#L37) keep the [0.05 default](../../../crates/rexafs/src/xafs/fitting/types.rs#L830). Resolve the uniform spacing from each prepared dataset once and pass it explicitly to the transform, masks, noise estimator and [noise conversion](../../../crates/rexafs/src/xafs/fitting/transform.rs#L371). Test two spacings in one joint fit. Simply setting the spacing to automatic leaves a 0.05 fallback in the noise conversion.

A separate [grid-origin probe](probes.md#grid-origin) kept the spacing at 0.05 Å⁻¹ and removed only samples below 2 Å⁻¹. Both inputs covered the entire 3–11 Å⁻¹ window. At k = 4 and 10 Å⁻¹ the Hanning weights changed from **0.5 and 0.5** to **0 and 1**. Peak magnitude rose from 88.33 to 142.44 Å⁻³. The [window index conversion](../../../crates/rexafs/src/xafs/xafsutils.rs#L654) divides by the spacing without subtracting the first coordinate. The [dataset](../../../crates/rexafs/src/xafs/fitting/types.rs#L862) treats starting at zero as a convention. Either require that origin explicitly or account for it in window indices, transform phase and the back-transform grid. Check that trimming samples wholly outside the window preserves the result.

### 2. Series ignores the processing weight of each frame · High · Reproduced

With **Each spectrum** and `follow_transform = true`, the Cu fixture requested weights **1 and 3**. Both retained fit results used **2**. The [single-spectrum fit](../../../crates/rexafs-gui/src/app.rs#L7357) stores a resolved weight in history. [Recipe capture](../../../crates/rexafs-gui/src/live/exafs.rs#L18) copies it, and [Series](../../../crates/rexafs-gui/src/series_fits.rs#L254) passes it unchanged. The [batch path](../../../crates/rexafs-gui/src/app.rs#L7821) already resolves the weight per frame.

Apply [FitRanges::resolved](../../../crates/rexafs-gui/src/fitting.rs#L293) to the effective frame settings before fitting. Use that same policy for Live preview and calculation when following is enabled. Test 1 and 3, a copied setting and explicit multi-weight fits. Preserve the actual weights in the retained result.

### 3. The plotting limit silently shortens R-space fits · High · Reproduced

A request for 8–12 Å with 2,048 transform points at 0.05 Å⁻¹ stopped at **9.97088 Å**. The fit used 130 real and imaginary residual entries. The full inclusive interval contains 262. The [transform](../../../crates/rexafs/src/xafs/fitting/transform.rs#L267) applies the 10 Å display limit before building the fit mask. The [residual](../../../crates/rexafs/src/xafs/fitting/transform.rs#L416) uses this shortened mask, while the [statistics](../../../crates/rexafs/src/xafs/fitting/solver.rs#L94) use the full requested span. The reported independent-point estimate was 26.465 for k = 2–12 Å⁻¹. This mismatch affects the objective and uncertainty scaling.

Build the fit mask on the full supported transform and crop only display arrays, or reject unsupported ranges. Test intervals crossing and wholly above 10 Å, and compare the mask and statistics with the accepted interval.

### 4. A zero-width Kaiser–Bessel window erases the signal · High · Reproduced

On the [Ru fixture](../../../crates/rexafs/tests/testfiles/Ru_QAS.dat), the rebuilt JavaScript binding returned a maximum Fourier magnitude of **0.75135 Å⁻³** at the default weight 2 and taper 1 Å⁻¹. Setting the taper to zero made every window and magnitude sample zero. The [web form](../../../website/src/pages/app.astro#L83) explicitly accepts zero. In the Rust fit probe, choosing the Kaiser–Bessel R window with the default zero taper also removed every R component. Distinct models can then appear equally good.

The [window formula](../../../crates/rexafs/src/xafs/xafsutils.rs#L746) floors the denominator while the numerator vanishes. Specify a meaningful zero-width policy for this family or reject it with an actionable error. Require nonzero sensitivity to distinct inputs in both R and back-transformed Q space. Keep the normal Hanning hard-edge case covered separately.

### 5. Short grids can panic in a checked transform · High · Reproduced

For k from 0 to 12 Å⁻¹ in steps of 0.05, a range of 11–12 with taper 4 passed [validation](../../../crates/rexafs/src/xafs/fitting/transform.rs#L98). The [window builder](../../../crates/rexafs/src/xafs/xafsutils.rs#L673) tried to access index 260 in an array of length 241. The Rust probe caught a bounds panic. The Ru WebAssembly probe with k = 15.5–16 and taper 2 raised `RuntimeError: unreachable`.

Validate the discrete endpoints wherever [window construction](../../../crates/rexafs/src/xafs/xrayfft.rs#L302) is used. Return a domain error giving the available range and suggested adjustment. Test both array backends and a subsequent valid operation after failure.

### 6. Reusing a method can transfer another spectrum’s data · High · Reproduced

Giving a three-point spectrum the processed Ru spectrum’s normalization and background methods exposed **645 normalized values and 315 χ values**. Its Fourier transform succeeded using those cached values. The [normalization](../../../crates/rexafs/src/xafs/xasspectrum.rs#L568) and [background](../../../crates/rexafs/src/xafs/xasspectrum.rs#L677) setters clear the outgoing methods, then install populated replacements. [FFT](../../../crates/rexafs/src/xafs/xasspectrum.rs#L775) sees a populated cache and skips preparation.

Separate settings from calculated outputs or clear imported outputs while preserving explicit user overrides. Verify that setters expose no derived arrays until the receiving spectrum has been processed. Include two valid spectra of equal length to catch cases that shape checks miss.

### 7. Expression parameters can report a placeholder · High · Reproduced

The synthetic Cu fit recovered amplitude 0.9. The returned value for `twice = 2*amp` was **0**, while `resolve_values()` returned **1.8**. The [builder](../../../crates/rexafs/src/xafs/fitting/builder.rs#L253) initializes the expression variable to zero. [Parameter updates](../../../crates/rexafs/src/xafs/fitting/variables.rs#L46) change independent variables, while [result construction](../../../crates/rexafs/src/xafs/fitting/solver.rs#L90) copies the stored values. Consumers that explicitly resolve expressions already get the intended answer.

Resolve the dependency graph when constructing the result and retain the expression text. Test nested expressions and serialization. Do not assign an independent standard error to a derived value without propagating its uncertainty.

## Project integrity and desktop workflows

### 8. Removing and undoing a Live average can block saving · High · Reproduced in a state test

Remove an average, let another scan update that channel and batch, then undo. [Average identity](../../../crates/rexafs-gui/src/live/averages.rs#L150) is stable across revisions. [Publication](../../../crates/rexafs-gui/src/app/shell/live.rs#L905) can insert a replacement when the group is absent. [Undo](../../../crates/rexafs-gui/src/app/shell/journal.rs#L159) then reinserts the old group. A test simulating the replacement reached **“Group IDs must be unique”** during save. [Compact validation](../../../crates/rexafs-gui/src/project/compact.rs#L142) invokes [the parser](../../../crates/rexafs-gui/src/project.rs#L407) before the file is written. This safeguards the previous file but leaves the new work unsaved.

Honor excluded IDs during publication and reconcile revisions by durable ID on undo. Test remove → arrival → undo → save → reopen with a single group, the intended revision and the original processing overrides.

### 9. Close, quit and opening another project can discard work · High · Traced

The [close callback](../../../crates/rexafs-gui/src/app.rs#L2991) permits closing after notifying the Assistant. [Quit](../../../crates/rexafs-gui/src/main.rs#L131) calls the application exit directly. [Project replacement](../../../crates/rexafs-gui/src/app.rs#L8915) installs the next state without a general unsaved-work decision. The [title dot](../../../crates/rexafs-gui/src/app/shell/mod.rs#L520) compares only Assistant history revisions. A fit or parameter change can therefore leave no visible reminder.

Track the latest saved analysis revision, including derived results and background completions. Offer Save, Discard and Cancel on all exit and replacement paths. Test a failed save and cancellation of the file picker as well as a clean project.

### 10. A successful save can describe an older snapshot · High · Traced

[Save](../../../crates/rexafs-gui/src/app.rs#L8807) captures the project and completed-run IDs before the path dialog. It sets the busy flag only after the user chooses a destination. A Series fit can finish during that interval. The resulting file excludes the completion, while the status still says “Saved”.

Reserve the save operation before the dialog, capture the current revision after choosing the path, and keep later edits visibly unsaved. Test delayed selection, cancellation, project replacement and a result arriving during the write.

### 11. Update and restart can interrupt active analysis · High · Traced

The [update gate](../../../crates/rexafs-gui/src/app/shell/updates_view.rs#L220) relies on [a job count](../../../crates/rexafs-gui/src/app.rs#L3429) that omits Live and Series fits. The recovery snapshot precedes the download. The [handoff check](../../../crates/rexafs-gui/src/app/shell/updates_view.rs#L323) checks project identity, which stays unchanged when a frame finishes. Work completed during the download can be absent after restart. Live has separate durable records, so a stale project does not establish loss of its raw scans.

Use one active-job inventory across restart and close, capture recovery after download, and verify the analysis revision before handoff. Exercise a slow download with an active Series run and a paused Live worker still completing a frame.

### 12. Journal coalescing can erase a fit entry · Medium · Reproduced

Edit a parameter, record a fit, then change the same parameter on the same target. The test returned two edit descriptions and lost the intervening fit entry. [Journal recording](../../../crates/rexafs-gui/src/app/shell/journal.rs#L295) adds some events only to the transcript. [Coalescing](../../../crates/rexafs-gui/src/app/shell/journal.rs#L321) checks the undo stack and overwrites the last transcript entry. This finding concerns the journal record, not deletion of the fitted curves.

Merge only adjacent edits in the same interaction. Treat fits, undo, redo and target changes as boundaries. Test the three-event sequence and a continuous drag that should still undo in a single step.

## Performance and memory

### 13. Large comparisons use memory for the entire batch and then lose traces · High · Reproduced

The comparison probe processed **1,152** copies of the 517-point Cu fixture successfully. The processed cache retained **1,024**, the raw cache retained **256**, and the first spectrum had been evicted. Maximum resident memory was **182.7 MiB** for that process and **27.7 MiB** for a one-spectrum control. These are test-process measurements, including libraries and allocator overhead. They exclude native rendering.

[Mark all](../../../crates/rexafs-gui/src/app/shell/palette.rs#L598) invokes loading even in Current scope. [Sampling defaults to off](../../../crates/rexafs-gui/src/plotting.rs#L151). The [parallel loader](../../../crates/rexafs-gui/src/app.rs#L5858) collects all results before filling the bounded caches. Superseding the job discards results after computation. The [plot builder](../../../crates/rexafs-gui/src/app.rs#L5970) then looks up traces in that same cache, so “ready” can refer to more spectra than it can show.

Defer overlay work in Current scope, allow cancellation between bounded chunks, and keep visible plot data independent of cache eviction. For a large set, offer a clearly labeled preview or a full comparison with an explicit memory budget. Verify that displayed, sampled, unavailable and failed counts reconcile.

### 14. Idle Live polls replay the complete individual fit history · High · Reproduced

In Individual mode with EXAFS enabled, [each poll](../../../crates/rexafs-gui/src/app/shell/live.rs#L726) invokes [build_exafs](../../../crates/rexafs-gui/src/live/exafs.rs#L113) even without arrivals. It [reads every record](../../../crates/rexafs-gui/src/live/store.rs#L193), parses the payloads and reads each existing fit index. [Publication](../../../crates/rexafs-gui/src/app/shell/live.rs#L940) searches the group list and saved fit list for each row on the UI thread. For 2,000 one-frame records with matching indexes, that is 2,000 record decodes and 2,000 index reads per idle pass, plus potentially millions of comparisons. The 500 ms delay follows the work.

With 500 synthetic, already indexed frames and no arrivals, ten calls to the worker returned **5,000 old rows** in 627 ms total. The same ten calls at 100 frames took 120 ms. These are local unoptimized worker timings. They exclude polling, fitting, rendering and UI reconciliation. See the [idle lookup probe](probes.md#idle-live-lookups).

Process only newly committed or unresolved identities. Keep explicit recovery and retry paths. Index by group and fit key, and notify only on changes. Instrument ten idle passes after recovery and require no historical index reads or plot updates.

### 15. Running averages repeatedly read old spectra · High · Traced

[Average rebuilding](../../../crates/rexafs-gui/src/live/averages.rs#L20) loads the ledger, groups the latest revisions and [reads contributors again](../../../crates/rexafs-gui/src/live/averages.rs#L102). With one new scan per pass in a single channel, 1,000 scans cause **500,500 contributor visits**. This is a count for an append-only scenario. Batched arrivals reduce the count. Retained source revisions serve a legitimate recovery purpose.

Keep an incremental accumulator per channel or batch. Rebuild affected groups on replacement and replay from the ledger after recovery. Verify agreement with the full rebuild when grids differ, overlap shrinks or a source is rewritten. Batch [initial baseline inserts](../../../crates/rexafs-gui/src/live/store.rs#L117) in one transaction.

### 16. Live redraws copy historical data and can validate against old sessions · High · Traced

[Monitor rendering](../../../crates/rexafs-gui/src/app/shell/live/monitor.rs#L924) calls refresh. It [clones session and group data](../../../crates/rexafs-gui/src/app/shell/live/monitor.rs#L198) before checking whether the plot changed. Even a held frame includes a newly collected source count in the key. [Trend refresh](../../../crates/rexafs-gui/src/app/shell/live/monitor.rs#L430) clones the summary cache. [Attaching a session](../../../crates/rexafs-gui/src/app/shell/live.rs#L614) resets plots but leaves those summaries in place. [Expression validation](../../../crates/rexafs-gui/src/app/shell/live/fit_trends.rs#L230) accepts a match from any cache entry, including a prior model.

Use borrowed IDs and a count, clone only displayed rows, and keep separate revisions for a held curve and changing status. Scope the cache and expression validation to the active model. Test a switch between sessions with disjoint variable names and check that old summaries are released.

### 17. Series repeatedly prepares paths and recalculates unchanged trends · Medium · Traced

[Each frame](../../../crates/rexafs-gui/src/series_fits.rs#L254) materializes the frozen path bytes. [Publication](../../../crates/rexafs-gui/src/live/store.rs#L53) checks existing bytes, then the [fitter](../../../crates/rexafs-gui/src/fitting.rs#L533) and [details snapshot](../../../crates/rexafs-gui/src/fit_details.rs#L169) each parse the path. [Frame completion](../../../crates/rexafs-gui/src/app/shell/series/fits.rs#L334) invalidates the plot. [Plot refresh](../../../crates/rexafs-gui/src/app/shell/series/fits.rs#L776) reads the selected artifact and evaluates the trend across every row. The [inspector](../../../crates/rexafs-gui/src/app/shell/series/fits.rs#L659) separately repeats [finite differences](../../../crates/rexafs-gui/src/fit_details.rs#L71) during rendering.

Prepare immutable models and path geometry once. Cache estimates by row revision and expression, update the appended point, and coalesce plot updates. Then benchmark bounded parallel frame processing with deterministic order and cancellation. Keep the input-revision checks that detect changes after freezing.

### 18. The solver rebuilds invariant spline data · Medium · Traced

The [trust-region Jacobian](../../../crates/rexafs/src/xafs/fitting/solver.rs#L722) evaluates a base model and perturbs each movable parameter to measure sensitivity. Each evaluation [interpolates four FEFF columns per path](../../../crates/rexafs/src/xafs/fitting/path_model.rs#L183), rebuilding the [spline coefficients](../../../crates/rexafs/src/xafs/fitting/path_model.rs#L280). With 12 enabled paths and eight perturbations, this gives 432 coefficient setups for one linearization. Only 48 column tables are distinct. The interpolated sample positions can still change with energy shift.

Cache coefficients, masks and windows, while evaluating splines at the current positions. [Transform construction](../../../crates/rexafs/src/xafs/fitting/transform.rs#L252) also computes back-transforms and plotting outputs for residuals that do not require them. Compute the requested residual during optimization and construct plot products at the solution. Benchmark time and allocations in K, R and Q space and compare residuals, fitted values and covariance.

### 19. Project snapshots and repeated settings inflate large runs · Medium · Reproduced size, traced scaling

[Project capture](../../../crates/rexafs-gui/src/app.rs#L8785) creates and sorts owned paths for the full catalog on the UI thread. [Series fit rows](../../../crates/rexafs-gui/src/series_fits.rs#L163) allocate independent settings. Default settings encoded to **1,286 JSON bytes** in the probe. Repeating them 10,000 times means about 12.3 MiB for settings alone. [Frozen paths](../../../crates/rexafs-gui/src/live/exafs.rs#L11) serialize byte vectors as JSON numbers, and repeated runs duplicate those bytes. The [project writer](../../../crates/rexafs-gui/src/project.rs#L292) enforces a 512 MiB limit after building the buffer.

Move path expansion to a worker using a stable catalog snapshot. Reuse the [measurement settings dictionary](../../../crates/rexafs-gui/src/series_measurements/storage.rs#L39) and store shared path bytes by digest. Check peak memory, file size and load time for repeated runs. Round-trip old projects and preserve exact bytes and provenance.

The [100,000-frame measurement test](../../../crates/rexafs-gui/src/series_measurements/tests.rs#L232) passed separately in 21.19 seconds with 22.5 MiB maximum resident memory. It processes one 256-point prototype repeatedly, retaining only 800,000 bytes of scalar output. This gives a useful reference for serial calculation. Add a second test with distinct frame identities and retained rows, then save and reopen the run to measure the full project cost.

### 20. The browser creates full snapshots for small previews · Medium · Measured

[Inspection and processing](../../../website/src/browser/analysis.worker.ts#L58) both request the full document. The [Rust binding](../../../crates/rexafs-wasm/src/lib.rs#L1427) serializes all values, and the [JavaScript facade](../../../js-rexafs/measurement.js#L15) parses them before inspection slices columns to three samples. On 100,000 rows × eight columns, a 7,215,177-byte synthetic input, the getter alone took **63–132 ms** in three Node processes. JavaScript heap grew by **6.27 MiB** each time. Resident memory rose by **13.0–15.0 MiB**. These deltas are neither peak allocations nor browser frame timings.

Add a bounded preview operation in Rust and a metadata-only processing path. Transfer selected numeric arrays using typed buffers. Keep the existing full-document API for callers that need it. Compare warnings, scan identities and selected arrays across plain text and container formats.

## Usability and accessibility

### 21. A setup failure looks like cancellation · Medium · Traced

Move a saved model’s scattering-path file, then choose **Fit all frames**. The [setup error handler](../../../crates/rexafs-gui/src/app/shell/series/fits.rs#L286) stores the error, clears the active flag and calls `finish(true)`. The [center panel](../../../crates/rexafs-gui/src/app/shell/series/fits.rs#L442) then replaces the explanation with a stopped count. [Pending rows](../../../crates/rexafs-gui/src/series_fits.rs#L223) describe cancellation.

Retain a distinct setup failure on the run. Show the missing filename and a **Review model** action. Reserve “stopped” for user requests. Test missing files, unavailable storage and an actual Stop action.

### 22. Keyboard actions can disagree with focus · Medium · Traced, needs device testing

The [Axis range editor](../../../crates/rexafs-gui/src/plot_ranges.rs#L463) applies on any Enter key-down reaching its container, including when **Cancel** or **All Auto** has focus. The [text input](../../../crates/rexafs-gui/src/widgets/text_input.rs#L66) has separate commit handling. Bind the default action to the intended input context and let focused buttons handle their own activation. Tab through every button and test Return, Space and Escape.

In the [Live selector](../../../crates/rexafs-gui/src/app/shell/live/ui.rs#L485), arrow keys change a visual cursor while focus returns to the overlay. The item’s selected state indicates the committed choice. Expose the active item to assistive technology, keep it visible while scrolling and verify the announcement with a screen reader. No VoiceOver test was run.

### 23. The plot needs clearer cues about what was fitted · Medium · Visual review

The archived [Series screen](../2026-09-23-series-fit-live/series-fit.jpg) shows curves to roughly 4.5 Å for the [recorded 1–3 Å fit](../2026-09-23-series-fit-live/README.md). The [plot code](../../../crates/rexafs-gui/src/app/shell/series/fits.rs#L839) deliberately extends the curve beyond the range without indicating the boundary. This makes it difficult to distinguish a poor fit from differences outside the objective. Shade the fitted interval, show the fit space and weight, and retain out-of-range data for context. Make the same distinction in [Live](../../../crates/rexafs-gui/src/app/shell/live/monitor.rs#L544).

In the [370-pixel monitor](../2026-09-23-series-fit-live/compact-live-trend.jpg), 62 overlapping error bars nearly fill the trend. Keep the numerical values available. Emphasize the active point, reduce the visual weight of historical bars and show the selected value and uncertainty beside the chart. Share the [trend builder](../../../crates/rexafs-gui/src/plotting.rs#L23) with the [duplicated Series implementation](../../../crates/rexafs-gui/src/app/shell/series/fits.rs#L916) so both views handle gaps and missing uncertainties consistently.

### 24. Plot range state outlives its views · Low · Traced

The [global range registry](../../../crates/rexafs-gui/src/plot_ranges.rs#L149) keeps a configuration per key. Removing dead weak references bounds the view list per key, but closed runs and sessions leave keys behind. [Live keys](../../../crates/rexafs-gui/src/app/shell/live/monitor.rs#L70) also include the comparison space, so switching between k and R separates the limits of the same parameter trend. Session-long retention is intentional. Decide whether to share trend limits across the two views and bound obsolete state when many projects are opened.

Profile [manual range refresh](../../../crates/rexafs-gui/src/plot_ranges.rs#L332) before optimizing. It clones a plot and constructs a temporary session to recover natural bounds. Reuse current plot entities where possible. Test switching views, replacing frames while editing, and resetting limits to Auto.

## Release and developer workflow

### 25. The Python source distribution fails to build · Release blocker · Reproduced

The ordinary Python wheel built and passed its runtime and editor checks. The [release archive command](../../../.github/workflows/release-build.yml#L220) failed because the [workspace patch](../../../Cargo.toml#L77) needs `vendor/citationberg/Cargo.toml`, which the [source distribution manifest](../../../pyproject.toml#L27) omits. Adding the complete vendor tree alone exposed a second error from Cargo’s locked validation of the reduced workspace.

A disposable staging tree containing just the core and Python workspace members, the local citationberg patch and its files, and a lockfile resolved for that scope produced a source archive. It passed the [archive check](../../../scripts/check-python-sdist.py) and built a wheel from the unpacked archive with `--locked --offline` using the local build cache. This was a diagnostic experiment. Keep the desktop patches in the main workspace. Automate staging, verify the resolved versions against the intended pins and test a clean installation in release CI. See the [staging notes](probes.md#python-source-package).

### 26. The npm package check accepts stale generated engines · Medium · Reproduced

The existing ignored build output lacked newer exports, including `Wavelet`. The [prepack check](../../../js-rexafs/verify-package.mjs#L1) checks only the existence of files. Rebuilding both targets from the working tree made all 38 tests pass. No published npm package was tested or found defective.

Check a generated engine identity against the binding sources or build before packing. Include a small runtime test against the packed archive for both exports. Preserve a clean rebuild in CI.

## Documentation discrepancies

| User or API expectation | Behavior in this checkout |
| --- | --- |
| [Series guide](../../../doc/series-fitting.md#L15) says following uses each frame’s processing weight. | [Series calculation](../../../crates/rexafs-gui/src/series_fits.rs#L254) uses the captured model weight. See 2. |
| [Fit builder](../../../crates/rexafs/src/xafs/fitting/builder.rs#L158) describes a zero R taper as a hard edge. | [Kaiser–Bessel](../../../crates/rexafs/src/xafs/xafsutils.rs#L746) yields an all-zero window. See 4. |
| [Checked FFT](../../../crates/rexafs/src/xafs/xasspectrum.rs#L769) promises typed errors, and [the window helper](../../../crates/rexafs/src/xafs/xafsutils.rs#L616) recommends the checked route. | Bounds failures reach Rust panic or a WebAssembly trap. See 5. |
| The [normalization](../../../crates/rexafs/src/xafs/xasspectrum.rs#L556) and [background](../../../crates/rexafs/src/xafs/xasspectrum.rs#L669) setters describe clearing calculated results. | Populated incoming modules can restore a different spectrum’s results. See 6. |
| [Fit result documentation](../../../crates/rexafs/src/xafs/fitting/types.rs#L1264) describes expression-derived values. | The stored scalar can remain at its initial value. See 7. |
| [Journal documentation](../../../crates/rexafs-gui/src/app/shell/journal.rs#L1) describes a line for every fit and only consecutive edits merging. | A later edit can replace the intervening fit line. See 12. |
| [Catalog documentation](../../../crates/rexafs-gui/src/catalog.rs#L1) says parsing waits until display. | [Mark all](../../../crates/rexafs-gui/src/app/shell/palette.rs#L598) can process hidden comparisons. See 13. |
| [Update guide](../../../doc/desktop-updates.md#L9) requires active calculations to finish. | [Job counting](../../../crates/rexafs-gui/src/app.rs#L3429) omits Series fits and Live. See 11. |
| [Projects guide](../../../website/src/content/docs/docs/desktop/projects.md#L23) uses “Raw: paths / Raw: embedded” beside Save. | The [Save dialog](../../../crates/rexafs-gui/src/app/shell/chrome.rs#L270) uses “Link source files” and “Include source files”. |
| [Live guide](../../../doc/live-acquisition.md#L206) uses “Show Live source scans”. | The [menu](../../../crates/rexafs-gui/src/app/shell/live/ui.rs#L401) uses “Show source scans”. |

The [Live intake limits](../../../doc/live-acquisition.md#L229) apply to pending locators and displayed curves. They do not cap fit-history reconciliation or average rebuilding. The [fit statistics guide](../../../doc/fitting-statistics.md#L141) correctly documents the 0.05 noise fallback. The desktop needs to carry the actual spacing through to that calculation.

## Verification scope

The machine ran macOS 27.0.1 on Apple M4 with 32 GiB of memory. Tools included Rust 1.98.1, CPython 3.12.15, maturin 1.17.1, Node 24.22.1 and wasm-bindgen 0.2.128. The native command was `CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --locked -p rexafs -p rexafs-gui --no-fail-fast`. This used an unoptimized profile. For the separate measurement test, run the desktop test executable under `/usr/bin/time -l` with `--ignored hundred_thousand_frames_use_one_prepared_spectrum_at_a_time --nocapture`. The WebAssembly build used the release profile. Other compilation and tests shared the machine, so the measurements are diagnostic samples.

| Area | Result |
| --- | --- |
| Rust core and native desktop | 1,178 passed and 0 failed, including 499 core tests, 668 desktop tests and 11 documentation tests. The default run ignored 14 tests. One of those, the 100,000-frame measurement test, passed separately. |
| Python | 38 tests and 41 subtests passed against each of the workspace wheel and the diagnostic archive wheel. The workspace wheel passed the Pyright editor checks. The current source archive failed as described in finding 25. |
| JavaScript and TypeScript | 38 tests passed with freshly built browser and Node WebAssembly, including package and editor checks. The initial ignored local build was stale. |
| Website | 23 Node tests and 8 generator tests passed. |
| Repository checks | All 12 release-tool suites passed. Beamline fixture, provenance and Cargo package-exclusion checks passed. |
| Extra probes | The [diagnostics](probes.md) ran separately. The intentional failures in those probes are excluded from the repository test counts. |

The review sampled the scientific core, measurement readers, desktop processing, Live, Series, projects, updates, Assistant import and permissions, visualization, language bindings, browser workspace and release tooling. It did not exercise every option or line. UI evidence came from source, state tests and the cited archived screenshots. No interactive desktop or Playwright session, assistive-technology session, platform installer test, real acquisition or live Assistant request was performed. No application source, user project, historical fixture or release configuration was changed.
