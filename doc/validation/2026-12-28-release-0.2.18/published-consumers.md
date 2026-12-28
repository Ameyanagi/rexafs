# Checks of the published rexafs 0.2.18 libraries

On 28 December 2026 UTC we ran separate Rust, Python and Node.js projects
on Apple Silicon with macOS 27.0.1. The [artifact inventory](published-artifacts.md#registry-downloads)
identifies the files by name, size and SHA-256.

| Consumer | Package and setup |
|---|---|
| Rust 1.98.1 | A new Cargo project used `rexafs = { version = "=0.2.18", features = ["refeff-runner"] }` with default features. The lockfile checksum matched the published crate. |
| CPython 3.12.15 | A fresh virtual environment used an existing NumPy 2.5.5 installation. We installed the macOS ARM64 wheel using `pip install --no-index --no-deps --no-compile`. `pip check` passed. |
| Node.js 24.22.1 | We unpacked the npm tarball into `node_modules/rexafs` without running installation scripts. The browser entry point ran under Node with the packaged WebAssembly bytes supplied locally. |

Nine scripts drawn from the [Python](../../../website/src/content/docs/docs/libraries/python.md),
[JavaScript](../../../website/src/content/docs/docs/libraries/typescript.md)
and [measurement](../../../website/src/content/docs/docs/reference/stable/measurement-reading.md)
guides passed. The checks covered the examples prepared for 0.2.18.
They did not exercise browser delivery, TypeScript compilation, notebooks
or Python wheels for other platforms.

## Copper processing

We used the first two columns of [`cu_150k.xmu`](../../../website/public/examples/cu_150k.xmu),
a 618-row copper foil spectrum recorded at 150 K at NSLS X-11A in September
1992. The [data provenance](../../../website/public/examples/PROVENANCE.txt)
identifies the XrayLarch source and the separate room-temperature data below.

All three packages returned an edge energy of 8977.493 eV, 501 wave number
samples (`k`) and 326 Fourier distance bins (`R`). In Rust,
`Spectrum::from_arrays` initially had no Fourier magnitude. After `fft()`
all 326 values were finite. The Rust consumer also checked that
`GradientSettings::default().max_steps` was 16. It did not run an
optimization. See the [gradient validation](../2026-12-28-gradient/README.md)
for separate optimizer tests.

We compared Python and JavaScript with relative and absolute tolerances
of 10⁻¹⁰. A configured 1–3 Å inverse filter returned 201 samples on the
back-transformed wave number grid (`q`).

| Output | Largest absolute difference |
|---|---:|
| `k`, `R` and `q` coordinates | 0 |
| Absorption oscillations χ(k) | 4.12 × 10⁻¹⁴ |
| Forward window | 1.67 × 10⁻¹⁵ |
| Real part, imaginary part and magnitude in R | ≤ 4.94 × 10⁻¹³ Å⁻³ |
| Filtered χ(q) | 1.51 × 10⁻¹⁴ Å⁻² |

For a separate [forward transform](../../processing-theory.md#4-transform-from-k-to-r)
check, we multiplied the returned χ(k) by k² and the returned window,
then applied a 2048-point real fast Fourier transform with NumPy. Scaling
by the grid step of 0.05 Å⁻¹ divided by √π gave complex values within
1.84 × 10⁻¹⁵ Å⁻³ of rexafs. For the [inverse check](../../processing-theory.md#5-filter-in-r-and-transform-back-to-q),
we kept bins from 1 through 3 Å inclusive, used the same transform length
and applied the reciprocal scale. This agreed with a zero-width
Kaiser–Bessel filter (`dr=0`) within 1.78 × 10⁻¹⁵ Å⁻². The forward window
with `dk=0` also kept exactly the requested 2–12 Å⁻¹ interval. The NumPy
comparison checks transform conventions given the package's χ(k).
Background removal and the physical accuracy of the fit are outside its scope.

## Measurement reading

Both readers recovered all 408 rows of the [room-temperature copper XDI file](../../../website/public/examples/cu_metal_rt.xdi)
from the XAS Data Library ([CC0](../../../website/public/examples/cu_metal_rt.xdi.license)).
The energy and stored absorption matched columns 1 and 4 read directly with
NumPy. In JavaScript, `preview()` returned three values per column and the
full row count. `diagnostics(0)` reported `xdi` with no warnings.
Invalid scan access and calls after freeing the reader raised errors.
A synthetic channel table also checked explicit transmission, reference
and fluorescence calculations.
