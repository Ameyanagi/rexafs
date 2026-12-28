# rexafs 0.2.18

## Start a fit and inspect it before continuing

Open a processed spectrum and choose **Fit → RMC**. For a first try, open
the copper example and choose the copper structure. Leave the energy shift
fixed and use unpolarized scattering. In **3 · Fit settings**, keep one
start and leave **Refinement passes** off for a quick fit. Choose **4**
or **32** if you want the optimizer to keep working on the best start.
Select **Gradient fit**. The app stops at the first pass without a
full-score improvement. Check the measured and fitted curves in
**Results**. Choose **Start RMC** to continue from the retained structure.

The [gradient fit](rmc-gradient.md) uses a fast approximation to move several
atoms at once. The desktop keeps a change only when the structure satisfies
the constraints and improves the full configured objective. The trial count
is separate from reverse Monte Carlo (RMC) attempts. A lower objective alone
cannot establish a unique set of atomic coordinates. See the
[timings and structure checks](validation/2026-12-28-gradient/README.md)
for an experimental copper example and simulations with known geometry.

For this copper example, try one start with **4** passes before increasing
the number of starts. On six seeds, this took less time and gave a lower
score than eight starts without extra passes. Check the distances and an
independent scan before interpreting small improvements. Additional
passes can fit noise, especially when the measurement is weak.

For a population search, choose **Genetic / EA** or **Hybrid EA–RMC** and
enable **Use gradients**. Choose 1, 8 or 32 starts. The app checks each
fit before using it in the initial population. When the best structure
improves, the next generation tries a further gradient update. The hybrid
method adds local RMC moves. A saved population resumes without repeating
the initial fits.

## Save progress and reopen a fit

The [desktop workflow](rmc-desktop-workflow.md) shows preparation and search
progress separately. You can change the memory budget before resuming and
open a checkpoint from any step. Cancelling preparation or a resume before
the search begins preserves the previous result. Export includes a linked
report, the retained history and the gradient settings when used.

The native calculator uses ReFEFF 0.6.0. In prepared calculations,
[smaller transition matrices](rmc-acceleration.md#transition-storage-in-0218)
also resolve a failure for unpolarized M₄ and M₅ multiple-scattering paths.
Earlier runs still open for review and export. To continue a fit made
with an older engine, use its original
application version. Export the old fit or keep a separate project copy
before choosing **Preview new fit**. A successful preview replaces the
active result in the workspace. Check the new starting spectrum before
optimizing. The browser
scattering preview uses a separately verified ReFEFF 0.6.0 WebAssembly
archive. Gradient fitting is available in the desktop app and Rust.

## Review browser inputs

The browser shows which file or example is active. When no scan is
detected in an HDF5 file with numeric arrays, the dataset selector opens
automatically. Choose matching energy and signal vectors and select
**Use selected vectors**. If the new selection fails, **Restore
selection** brings back the last applied channels.

## Compare candidate phases in Rust

The [examples](rmc-gradient.md#fit-phases-contributing-to-one-edge) estimate
how much each phase contributes to one absorption edge. For a fixed spectral
library and an independent measurement, `rmc_posterior` reports conditional
phase probabilities and separate simultaneous confidence bounds. Use the
latter only when the assumed spectra and Gaussian measurement errors are
credible. Check the grid and residual warnings. Edge contributions generally
differ from mass fractions. When several structural descriptions are
plausible, [combine their predictions](rmc-gradient.md#allow-for-several-plausible-structures)
and inspect the separate fit checks and combined confidence ranges.

See the [change log](../CHANGELOG.md) for processing, dependency and workflow
changes and the [qualification record](validation/2026-12-28-release-0.2.18/review.md)
for the scope of testing.
