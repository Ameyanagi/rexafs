# Checks of the published rexafs 0.3.0 libraries

We installed 0.3.0 in separate Rust, Python and JavaScript projects on
Apple Silicon with macOS 27.0.1 on 28 December 2026 UTC. The
[artifact inventory](published-artifacts.md#registry-downloads) lists
the bytes and SHA-256 digest of each public download. All three registries
reported 0.3.0 as the latest stable version when checked.

## Rust

The Cargo project used Rust 1.98.1 and the dependency
`rexafs = { version = "=0.3.0", features = ["refeff-runner"] }`.
The resolved registry checksum matched the downloaded crate. The
[guide examples](../../../website/src/content/docs/docs/libraries/rust.md)
compiled, including the call to `initialize_gradient` with a prepared
calculator. We exercised the transform and configuration setters, verified
that changing the background invalidated the transform, and checked these
[RMC migration cases](../../release-notes-0.3.0.md#update-rust-code).

- New `GradientSettings` used single and double scattering. Deserializing
  older settings without a path choice selected single scattering. Saving
  those settings again omitted the new field.
- The Rust session kept the energy shift fixed by default. An explicit
  call to `with_energy_refinement` enabled a search.
- The progress observer and monitor APIs compiled. An Extended XYZ frame
  for a two-atom copper cell contained both atoms and the lattice.

The five [numerical fits](review.md#copper-replay-from-the-packaged-crate)
used an example compiled from the build archive before publication. The
public crate matched that archive byte for byte.

## Python and JavaScript

We installed the Apple Silicon wheel from PyPI with uv, CPython 3.12.15
and NumPy 2.6.0. The [wheel checker](../../../scripts/check-python-wheels.py)
verified the installed files. The [Python tests](../../../py-rexafs/tests)
passed 39 tests and 41 subtests. The [editor checks](../../../js-rexafs/test/python-editor.mjs)
exercised hovers, completions and signature defaults.

We installed the public package with `npm install rexafs@0.3.0` using
Node.js 24.22.1. The lockfile integrity value matched the registry archive.
The [isolated package test](../../../scripts/test-npm-package.mjs) checked
the Node and browser entry points and strict TypeScript compilation.
That test uses Node for both entry points. We also tested the browser
module in headless Chromium 161.0.8219.4, Firefox 162.0.1 and WebKit 27.2.
The browser loaded the packaged JavaScript and WebAssembly through local
request interception. No bundler or public hosting service was involved.

We ran nine scripts based on the [Python](../../../website/src/content/docs/docs/libraries/python.md),
[JavaScript](../../../website/src/content/docs/docs/libraries/typescript.md)
and [measurement](../../../website/src/content/docs/docs/reference/stable/measurement-reading.md)
guides. The [offline instructions](../../installing.md#offline-installation)
also worked with a Python wheel directory and an empty uv cache. Bun 1.4.5
installed the local tarball, and Node ran the copper checks against it.

## Copper processing

The first two columns of [the 150 K Cu scan](../../../website/public/examples/cu_150k.xmu)
supplied 618 measurements of energy and absorption. See the
[data provenance](../../../website/public/examples/PROVENANCE.txt).
Rust, Python and JavaScript found an edge energy of 8977.493 eV, 501
wave-number samples and 326 Fourier distance samples.

We compared the wave number, χ(k), forward window, distance, real and
imaginary parts of χ(R), magnitude, inverse grid and filtered signal.
All 3,209 values matched Node exactly in each browser. The largest
absolute Python to Node difference was below 5 × 10⁻¹³. The comparison
used an absolute and relative tolerance of 10⁻¹⁰ on each array.

For an independent [forward transform](../../processing-theory.md#4-transform-from-k-to-r),
we multiplied the returned χ(k) by k² and the forward window. We used
NumPy's 2,048-point real FFT with a scale of 0.05 Å⁻¹ divided by √π.
The maximum absolute complex difference was below 1.84 × 10⁻¹⁵ Å⁻³.
For the [inverse transform](../../processing-theory.md#5-filter-in-r-and-transform-back-to-q),
we kept bins from 1 to 3 Å inclusive and applied the reciprocal scale.
The filtered signal agreed with the zero-width taper setting to within
1.78 × 10⁻¹⁵ Å⁻². These comparisons check transform conventions for
the supplied χ(k). They leave the background model and physical
interpretation of the spectrum open.

Both readers recovered all 408 rows of the [room-temperature Cu file](../../../website/public/examples/cu_metal_rt.xdi)
from the XAS Data Library ([CC0](../../../website/public/examples/cu_metal_rt.xdi.license)).
The energy and transmission absorption matched columns 1 and 4 read with
NumPy. A synthetic channel table checked explicit transmission, reference
and fluorescence calculations.
