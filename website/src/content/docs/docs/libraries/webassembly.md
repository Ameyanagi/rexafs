---
title: "WebAssembly support"
description: "What runs in a browser, and which capabilities require the native packages."
audience: user
---

[Process a spectrum](/app/) or [calculate scattering with ReFEFF](/app/scattering/).
Both previews run locally in the browser. The processing engine follows the
website's source checkout; scattering uses the published ReFEFF 0.6.0 engine.

The TypeScript package already runs the Rust spectrum-processing engine in
WebAssembly (WASM). Install `rexafs`; the package includes the compiled module.

| Capability | Browser package, 0.2.18 |
|---|---|
| Normalization, AUTOBK, forward and inverse transforms | Available |
| Beamline text, HDF5, Athena, Larix and XTUNES import | Shared reader; explicit detector/dataset selection where needed |
| MBACK, XANES peak fitting, fluorescence correction and Cauchy wavelets | Available through the native-core bindings |
| NumPy/Python interface | Separate native Python package |
| Groups, LCF/PCA, structures, path fitting and gradient fits | Not exposed in TypeScript |
| ReFEFF calculations | Separate browser workspace; not part of the npm API |
| FEFF10 calculations | Native packages only |
| Desktop interface | Native application |

Follow the [browser quick start](/docs/libraries/typescript/#browser-initialization) for
initialization, input arrays and memory cleanup. Calculations are synchronous;
use a Web Worker for long processing so the page remains responsive. Load input
through the browser and pass arrays to `Spectrum`.

## How do I choose the right channels?

In [Process a spectrum](/app/), choose **Open data file** or **Load Cu
example**. Check the filename, scan and signal. A transmission signal
uses the natural logarithm of the incident intensity divided by the
transmitted intensity. For fluorescence yield, select the detector
columns to sum and the incident monitor to divide by.

For an HDF5 file with no detected scan, **Dataset selection and saved
arrays** opens automatically. Select the energy and signal vectors from
the same acquisition and choose **Use selected vectors**. The vectors
must be real and have the same length. Check the units and column
assignments before processing. Matching lengths alone cannot confirm that
the channels belong together.

If you change the highlighted vectors, processing waits until you apply
the new selection or choose **Restore selection**. The exported record
identifies the paths and columns used in the calculation.

## Can ReFEFF run in WASM?

Yes. [ReFEFF 0.6.0](https://github.com/Ameyanagi/refeff/releases/tag/v0.6.0)
provides a browser Worker with an in-memory filesystem through WASI, the
WebAssembly System Interface. It runs on one calculation thread. Its compiled
engine loads separately when you start a scattering calculation.

1. Open the [scattering workspace](/app/scattering/) and load the ZnSe test input
   or your `feff.inp`.
2. Check the input cards, then choose **Run calculation**. Progress appears
   while the page stays responsive; **Cancel** stops the Worker.
3. Inspect the calculated $\chi(k)$ and download the generated files and
   provenance record. Editing the input requires a new calculation.

The plot shows dimensionless EXAFS $\chi$ against photoelectron wave number
$k$ in Å⁻¹. Generated FEFF files retain their original columns and headers.
Record the input and engine version when using calculated paths in a fit.

The unchanged upstream test input includes a krypton (Kr) scatterer; it is not
a pure ZnSe material model. The browser test compares every numeric column in
`chi.dat` and `xmu.dat` with a serial native ReFEFF 0.6.0 calculation. This
checks agreement for this example only. Inputs, intermediate files and
outputs share the browser's memory, so large calculations may exceed its limits.
The [ReFEFF guide](https://github.com/Ameyanagi/refeff/blob/v0.6.0/wasm/README.md)
describes the adapter and upstream validation. See [licenses and example
provenance](/licenses/) before redistributing its assets.

ReFEFF's WASI adapter is separate from rexafs's `wasm-bindgen` processing module.
[Native rexafs 0.2.18](https://github.com/Ameyanagi/rexafs/blob/v0.2.18/Cargo.lock#L7295-L7296)
also uses ReFEFF 0.6.0. Native rexafs 0.2.16 and
[0.2.17](https://github.com/Ameyanagi/rexafs/blob/v0.2.17/Cargo.lock#L7177-L7178)
shipped with ReFEFF 0.4.0. Structural fitting, the full desktop
interface and the native Python extension remain outside these browser previews.
Use [Rust](/docs/libraries/rust/) or the [desktop](/docs/desktop/fitting/) for
those workflows. The [build assessment](https://github.com/Ameyanagi/rexafs/blob/v0.2.18/doc/webassembly.md)
retains the earlier 0.3.0 compile probes and current integration details.
