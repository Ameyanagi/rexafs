---
title: "Rust"
description: "Use the full rexafs processing, analysis, structure and fitting API."
audience: user
---

## Install and process

Use [Rust 1.98 or later](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/Cargo.toml#L22)
and add the crate to your project.

```sh
cargo add rexafs@0.3.0
```

```rust
use rexafs::Spectrum;

fn transform(energy: &[f64], mu: &[f64]) -> rexafs::Result<()> {
    let mut spectrum = Spectrum::from_arrays(energy, mu)?;
    spectrum.fft()?;
    println!("{:?}", spectrum.chir_mag());
    Ok(())
}
```

[`Spectrum::from_arrays`](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/crates/rexafs/src/lib.rs#L26-L30)
copies two equal-length slices with at least two finite samples each.
Energy must increase strictly, in eV. Construction and processing return
`Result`. `k()` and `chi()` borrow slices. `chir()` borrows the complete
complex FFT representation. Other array getters return owned vectors. Getters
return `None` when results are unavailable and never calculate a stage implicitly.

Rust setters take ownership of configurations. Clone a setting explicitly to reuse
it. Changed inputs/settings invalidate dependent results through the setters;
after direct edits to legacy public fields, call `invalidate_derived()`.

## Full API reference

The [stable reference](/api/rust/rexafs/index.html) covers the 0.3.0 crate
with the default nalgebra backend and optional features. It excludes the legacy
`ndarray-compat` backend, which replaces parts of that API and has different
defaults.

The [Next reference](/api/rust-next/rexafs/index.html) uses the checkout with the
same features. Use it when working from source.

| Module | Operations |
|---|---|
| `Spectrum`, `Group` | Normalization, background, FFT/IFFT, collections and parallel processing |
| `tools` | Calibration, alignment, deglitching, truncation, smoothing, rebinning, merging and differences |
| `analysis` | Bounded linear combination fitting, principal component analysis, MCR-ALS, target transformation and composite XANES peak fits |
| `io` | Content-detected measurement import, raw columns/datasets and explicit signal selection |
| `structure` | CIF/XYZ models, symmetry, clusters, neighbors, structure databases and FEFF input |
| `fitting` | FEFF paths, variables/expressions, k/R/q transforms, joint and independent fitting |
| `rmc` | Reverse Monte Carlo (RMC) refinement, evolutionary searches and optional gradient fits |
| `plot` | Optional spectrum/group/fit figures |

Read beamline files with `rexafs::io::read_measurement(path)`. Inspect the returned
scans and select stored absorption, transmission or fluorescence by column name
or index. The [reader guide](/docs/reference/stable/measurement-reading/) explains
automatic choices, units, angle conversion and supported containers.

## Optional features

| Cargo feature | Enables |
|---|---|
| `trust-region` | Default trust-region solver support |
| `plotting` | ruviz plotting integration |
| `refeff-runner` | Embedded [ReFEFF 0.6.0](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/Cargo.toml#L71) calculations and gradient fits |
| `feff10-runner` | FEFF10 integration; verify platform compatibility |
| `amcsd` | Local AMCSD catalog support |
| `materials-project`, `cod` | HTTP structure-source integrations |
| `ndarray-compat` | Legacy ndarray compatibility backend |

For example, `cargo add rexafs@0.3.0 --features plotting,refeff-runner` enables
plotting and ReFEFF. Fitting existing FEFF paths needs neither runner.
Backend availability depends on the platform. See
[WebAssembly support](/docs/libraries/webassembly/) for browser limits.

Follow [theory and units](/docs/science/processing/),
[structural fitting](/docs/desktop/structures/) and
[statistics](/docs/science/fitting-statistics/) when designing an analysis.

## Configure a stage

Pass settings directly to the stage setter:

```rust
use rexafs::{AUTOBK, Spectrum};

fn configure(spectrum: &mut Spectrum) -> rexafs::Result<()> {
    let mut background = AUTOBK::new();
    background.rbkg = Some(1.2); // Background cutoff in angstroms.
    spectrum.set_background_method(background)?;
    Ok(())
}
```

Normalization similarly accepts `set_normalization_method(prepost)?`.
Existing enum forms, `Some(...)` and `None` for default settings remain supported.
Use `set_fft(transform)` for `XrayFFTF` forward settings and `set_ifft(inverse)`
for `XrayFFTR` inverse settings. Each setter invalidates the affected stage and
its dependents; run `fft()` or `ifft()` to calculate the new results.

## Collections and errors

`Group::fft()` processes all members in parallel with each spectrum's settings;
`fft_seq()` runs sequentially. Both attempt every member and collect indexed
errors. Successful members retain their results if another fails, so a batch is
not an atomic transaction. The same execution choices exist for normalization,
background removal, edge detection and inverse transforms.

Use `group.spectra.get(index)` for ordinary checked access. The legacy
`get_spectrum(index)` method returns the last member for an oversized index and
errors only when the group is empty.

The `io` module also supports Athena `.prj` interchange. Its legacy JSON/BSON
serializers are separate from the desktop `.rxs` project format and do not provide
the desktop's backup, migration or atomic replacement behavior.


## RMC from a processed Spectrum

Call `spectrum.calc_background()?` if you have not yet calculated χ(k). Use
[`RmcDataset::from_spectrum`](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/crates/rexafs/src/xafs/rmc/spectrum.rs#L166-L216)
to copy the selected samples and processing state. Supply the R-space fit
transform in `RmcSpectrumOptions`. The constructor leaves the spectrum
unchanged. Enable `refeff-runner` for a prepared ReFEFF calculation. The
[RMC guide](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/doc/rmc.md) provides
runnable examples, checkpoint/resume and evolutionary search. The
[desktop workflow](/docs/desktop/rmc/) explains the shared background-range
guard and residual-trend interpretation. Adaptive scattering remains experimental
and explicitly opt-in.

Since 0.2.11, `AccelerationSettings` supports a shared worker budget for absorber
and path calculations. Set `workers` from 1 to 64 and enable `parallel_paths`
to use spare workers within an absorber. Rust defaults remain one worker and
path parallelism disabled; new desktop jobs select an automatic CPU budget.
`EnergyRefinement` configures optional periodic theoretical ΔE₀ searches with
fixed S₀². See the RMC guide for setup, bounds, saved-state behavior and limits.

Since 0.2.12, `radial_distribution` calculates species-resolved distributions
with density and shell-volume normalization for periodic cells. Prepared-cache
diagnostics distinguish cold from repeated misses. The desktop retains bounded
structural histories and chooses memory and catalogue budgets automatically;
Rust retains explicit resource settings. See the [structural and resource guide](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/doc/rmc-structural-evolution.md)
for normalization, defaults, limits and saved-state behavior.

## Gradient fits

Enable `refeff-runner`. Use unpolarized scattering and an exact
`PreparedRefeffCalculator`. Rust holds the theoretical energy shift ΔE₀
fixed by default. To refine it, [set the search bounds](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/crates/rexafs/src/xafs/rmc/session.rs#L64-L85)
in eV when configuring a new session. Use bounds appropriate for your
calibration and the available theory range.

```rust
use rexafs::rmc::SessionSettings;

let settings = SessionSettings::default().with_energy_refinement(-10.0..=10.0);
```

Once you have created the session and calculator, call the
[initializer](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/crates/rexafs/src/xafs/rmc/session/gradient.rs#L562-L586)
before any Monte Carlo moves.

```rust
use rexafs::rmc::GradientSettings;

let report = session.initialize_gradient(&GradientSettings::default(), &mut calculator)?;
println!("{:?}, retained score {}", report.outcome, report.best_score());
```

The [defaults](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/crates/rexafs/src/xafs/rmc/session/gradient.rs#L18-L97)
allow up to 16 trials, including a small random displacement to break
symmetry. Two-leg paths supply distance derivatives. Three-leg paths add
sensitivity to bond angles. The session checks the proposed structure
against every configured path and the structural penalties. Only a
feasible improvement is retained. With energy refinement enabled, the
session calibrates the input and checks nearby shifts at each full
calculation. The RMC attempt count stays at zero.

For a single structure and spectrum, choose `initialize_gradient_ensemble`
to compare independent starts or `initialize_refined_gradient` to continue
from the best checked start. The latter accepts a limit on further passes.
Try one start and four passes. The [gradient guide](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/doc/rmc-gradient.md)
explains the tradeoffs. A lower score alone cannot identify a unique structure.

To report progress, read [`snapshot_with_gradient`](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/crates/rexafs/src/xafs/rmc/prepared_monitor.rs#L156-L172)
from the calculator's monitor. Use [`set_gradient_observer`](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/crates/rexafs/src/xafs/rmc/accelerated.rs#L801-L814)
for each full score. The callback runs synchronously. Copy only what you
need for display and let the calculation continue.

### Upgrade from 0.2

Five public structs in the experimental RMC module gained fields.
Check the [migration table](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/doc/release-notes-0.3.0.md#update-rust-code)
before updating struct literals or exhaustive patterns. To retain the
single-scattering derivatives used in 0.2.18, set the path choice
explicitly for new fits.

```rust
use rexafs::rmc::{GradientPaths, GradientSettings};

let radial = GradientSettings {
    paths: GradientPaths::Single,
    ..GradientSettings::default()
};
```

Saved settings without a path choice still use those radial derivatives.
To export fitted coordinates, use [`Configuration::to_extxyz`](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/crates/rexafs/src/xafs/rmc/geometry.rs#L179-L195)
for element symbols, Cartesian coordinates in Å and the periodic cell
when present.
