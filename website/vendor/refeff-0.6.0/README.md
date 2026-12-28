# ReFEFF 0.6.0 WASI dependency notices

The website's [release manifest](../../src/data/refeff-release.json) records
the byte count and SHA-256 digest of the [published archive](https://github.com/Ameyanagi/refeff/releases/tag/v0.6.0),
the WebAssembly module and each notice file. The archive's `build-info.json`
identifies [commit `6b553e8fbd683fd088d6b6572708275c7a01dbef`](https://github.com/Ameyanagi/refeff/tree/6b553e8fbd683fd088d6b6572708275c7a01dbef)
and `refeff-cli` 0.5.0. The [upstream build script](https://github.com/Ameyanagi/refeff/blob/6b553e8fbd683fd088d6b6572708275c7a01dbef/wasm/build.mjs)
targets `wasm32-wasip1`, the WebAssembly System Interface (WASI) Preview 1 target.

The archive's ReFEFF and FEFF10 license and both browser WASI shim licenses
match the 0.5.0 archive byte for byte. The separately retained
[upstream notice](../../third-party/refeff/NOTICE.md) also matches the
[0.6.0 source](https://github.com/Ameyanagi/refeff/blob/6b553e8fbd683fd088d6b6572708275c7a01dbef/NOTICE.md).

## Cargo dependencies

[RUST-NOTICES.txt](RUST-NOTICES.txt) preserves 166 license, COPYING and NOTICE
files in 56 distinct sections. The [inventory](rust-dependencies.json) records
each source, digest and byte offset. It covers the 97 packages in the CLI's
normal and build dependency graph, including procedural macros. It excludes
development-only dependencies. A listed package may contribute no code to the
final module.

The [generator](../../scripts/generate-refeff-notices.py) reads six workspace
packages from a Git archive of the pinned commit and verifies 91 registry
archives against its `Cargo.lock`. All 91 registry packages and the 166 notice
texts match the [0.5.0 inventory](../refeff-0.5.0/rust-dependencies.json).
Twelve registry archives omit their primary license text. For those packages
the generator reused the previously retained repository licenses after checking
the source revision in each crate archive and the pinned SHA-256 digest.
The inventory lists these packages under `supplementedPackages`.

To verify the two Cargo files, run this command from the rexafs root with Git,
Cargo, Python 3.12 and a local ReFEFF repository containing the pinned commit.

```sh
uv run --no-project --python 3.12 website/scripts/generate-refeff-notices.py \
  --refeff-repository ../refeff --check
```

Omit `--check` to regenerate them. To use the previous release's supplemental
licenses when starting with an empty directory, add
`--supplements-from website/vendor/refeff-0.5.0`. The generator can download
missing supplemental licenses and Cargo may download locked crate archives.
It leaves the ReFEFF checkout unchanged and does not compile WebAssembly.

## Runtime notices

The `producers` section of the published `wasm/dist/refeff.wasm` identifies
rustc 1.95.0 (`59807616e`, 2026-04-14) and clang 21.1.4-wasi-sdk
(`222fc11f2b8f25f6a0f4976272ef1bb7bf49521d`). Both match the
[0.5.0 runtime](../refeff-0.5.0/README.md#runtime-notices). The module's
`name` section contains function names for `dlmalloc`,
`__wasilibc_get_environ`, `__wasilibc_stat` and `__multi3`, and Rust symbols
containing `rustc_demangle` and `compiler_builtins`.

[TOOLCHAIN-NOTICES.txt](TOOLCHAIN-NOTICES.txt) updates the release label and
preserves every recorded byte range for Rust, compiler-builtins and WASI libc.
The [Rust standard-library notice](rust-COPYRIGHT-library.html) is unchanged.
[Toolchain provenance](toolchain-provenance.json) binds these files to this
module's digest and traces WASI SDK 30 and its libc revision through the Rust
distribution. It records source URLs, archive hashes and retained ranges.
These identify the runtime distribution without establishing a complete list
of linked functions.

The Cargo generator leaves the runtime files untouched. Before reusing them,
check the module's producers and function names. If the toolchain changes,
verify the corresponding source archives and record the new notice bytes,
hashes and offsets. The `dlmalloc` notice retains the license and version
preamble before `Quickstart`. The other source notices are complete files.
