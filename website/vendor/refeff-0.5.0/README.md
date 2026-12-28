# ReFEFF 0.5.0 WASI dependency notices

This directory preserves the 0.5.0 qualification. Use the
[source from the original check](https://github.com/Ameyanagi/rexafs/tree/9598550a478cc04ff1865ae503b5bdf5ff23aef8)
to reproduce the steps below. The current generator follows the active
website manifest.

The [0.5.0 manifest](https://github.com/Ameyanagi/rexafs/blob/9598550a478cc04ff1865ae503b5bdf5ff23aef8/website/src/data/refeff-release.json) pins the upstream
[ReFEFF 0.5.0 archive](https://github.com/Ameyanagi/refeff/releases/tag/v0.5.0),
its WebAssembly module and the notices distributed with it. The archive's
`build-info.json` identifies the source as
[`2ad69cc20bf601a2f51df5722f68beddbf4c1653`](https://github.com/Ameyanagi/refeff/tree/2ad69cc20bf601a2f51df5722f68beddbf4c1653)
and the root package as `refeff-cli` 0.4.0. The
[build script](https://github.com/Ameyanagi/refeff/blob/2ad69cc20bf601a2f51df5722f68beddbf4c1653/wasm/build.mjs)
uses the `wasm32-wasip1` target.

## Cargo dependencies

`RUST-NOTICES.txt` preserves 166 license, COPYING and NOTICE files from 97
packages. Identical files share one of 56 sections. `rust-dependencies.json`
records every package, declared license, source file, checksum and byte offset.
The inventory covers normal and build dependencies, including procedural macros.
It excludes development-only dependencies. A listed package may contribute
no code to the final module. The website separately distributes the ReFEFF
and FEFF10 license, upstream notice and browser WASI shim licenses.

The generator reads six workspace packages from a clean Git archive. It checks
the 91 registry archives against the pinned `Cargo.lock` before reading them.
Twelve archives omit the main license text for their package. These are
`equator` and `equator-macro` 0.2.2 and 0.2.1 respectively, `faer` and
`faer-traits` 0.24.0, `nano-gemm` 0.2.2, six `nano-gemm-*` 0.2.1 packages
and `pulp-wasm-simd-flag` 0.1.0. Their repository-root licenses match the
source revisions recorded in the crate archives. The generator reused the
[0.4.0 bundle](../refeff-0.4.0/README.md) for these unchanged texts after
checking their source URLs and SHA-256 digests.

Run the following command from the rexafs root with Git, Cargo and Python 3.12.
The local ReFEFF repository must contain the pinned commit.

```sh
uv run --no-project --python 3.12 website/scripts/generate-refeff-notices.py \
  --refeff-repository ../refeff --check
```

Omit `--check` to regenerate the two Cargo files. By default the generator
looks for supplemental licenses in the output directory. To start from a
previous release, add `--supplements-from website/vendor/refeff-0.4.0`.
It downloads missing supplemental texts and verifies their pinned digests.
Cargo may download locked crate archives. The generator leaves the upstream
checkout unchanged and does not rebuild WebAssembly. When upgrading the engine,
review the inventory and update both Cargo file hashes and sizes in the release
manifest before staging.

## Runtime notices

The published module's `producers` section identifies rustc 1.95.0
(`59807616e`, 2026-04-14) and clang 21.1.4-wasi-sdk
(`222fc11f2b8f25f6a0f4976272ef1bb7bf49521d`). Both match the
[previous release](../refeff-0.4.0/README.md#bundled-runtime-notices).
`TOOLCHAIN-NOTICES.txt` retains the same Rust, compiler-builtins and WASI
libc notice bytes with an updated introduction. `rust-COPYRIGHT-library.html`
retains Rust's complete standard-library notice unchanged.

`toolchain-provenance.json` records the module hash, observed producers and
runtime symbols, source URLs, archive hashes and byte ranges. It traces WASI
SDK 30 and its libc revision through the matching Rust distribution. These
records describe the runtime sources without identifying every linked function.

The Cargo generator does not update the runtime files. For each new module,
inspect its producers and symbols before reusing any notices. If the toolchain
changes, verify the corresponding upstream sources and release archives, retain
their original notice bytes and record the new hashes and offsets. The
`dlmalloc` notice retains the license and version preamble before `Quickstart`.
The other source notices are complete files.
