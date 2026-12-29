# Website maintenance

This directory builds the public [rexafs website](https://rexafs.com/)
with Astro and Starlight. This README is for maintainers and is not bundled.
The [audience inventory](../doc/documentation-audience.csv) and
[site plan](../doc/documentation-site-plan.md) explain the content boundary.

## Build and preview

Use Bun 1.4.4 or later, Node 24.22.1 or later (the scripts run under Node),
Python 3.12 and Rust 1.98.1. Earlier Bun and Node releases bundle a Brotli
decoder with a remote-code-execution flaw (CVE-2026-111497). Dependencies are
locked in `bun.lock`. From the repository root:

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-pack --locked --version 0.15.2
bun install --cwd website --frozen-lockfile
uv run --no-project --python 3.12 website/scripts/generate-python-reference.py
node website/scripts/generate-typescript-reference.mjs
node website/scripts/generate-citations.mjs
node website/scripts/build-rust-reference.mjs
bun run --cwd website check
bun run --cwd website test:generators
bun run --cwd website build
bun run --cwd website test
bun run --cwd website preview
```

The Python generator parses source declarations with the standard library; it
does not import rexafs or require a package installation. `--no-project` avoids
building the repository's Python package just to render its documentation.
User analysis projects use the [uv init/add/run workflow](src/content/docs/docs/libraries/python.md).

`package.json` overrides every nested `katex` dependency to the top-level
`katex` version so the rendered math HTML and the bundled `katex.min.css` come
from the same release; KaTeX 0.18 renamed its sizing classes, and a mismatch
leaves subscripts and superscripts unstyled. After changing `katex` or the
Markdown plugins, run `bunx astro build --force`: Astro's content cache otherwise
keeps HTML rendered by the previous version. The browser test checks that a
subscript is rendered smaller than its base.

Open the preview's `/rexafs/` path. `bun run --cwd website dev` gives live
editing; generate Rust reference files first if you want their links to work.
On a cache miss, the Rust generator downloads the published crate, verifies its
recorded SHA-256, and runs rustdoc with the default backend and optional capabilities, with no
dependency documentation. It deliberately excludes `ndarray-compat`, which
replaces several default numerical modules with legacy implementations. Cargo may
download optional engine build artifacts. Existing warnings in the published
crate's rustdoc remain visible in the build log; the website does not patch a
release's source silently. Set `DOCS_CARGO_TARGET_DIR` to an absolute cache path
to reuse compilation between local builds. Stable and Next HTML are cached
separately in `website/.cache/rustdoc-html/`; `DOCS_HTML_CACHE_DIR` can select
another directory. Each restore checks the source identity and every cached
file's SHA-256. Stable follows the published crate checksum; Next follows the
checkout's source bytes, including embedded data and local dependencies. Both
include compiler identity, the header and build policy. Unrelated website copy
and release download metadata do not require another Rustdoc build. Delete the
HTML cache to force regeneration.

For browser checks, run these commands inside `website/`:

```sh
bunx playwright install chromium
bun run test:browser
```

Tests exercise links and anchors at the deployment base, user-only content,
math rendering, citation links, original screenshot dimensions, generated API
coverage, code tabs, search, mobile overflow and automated accessibility checks.
Browser screenshots are retained in `test-results/` for visual review. Automated
checks supplement review of the prose, figures, source claims and citations.
Generator tests use temporary release tags and edited source docstrings to check
that explanations propagate, unreleased signatures stay out of Stable, and
removing a public member's help fails generation.

## Browser workspace

`/app/` runs spectrum processing locally in a module Worker, using this checkout's
WASM bindings. It is labeled as an unreleased preview. It supports numeric
text/CSV, beamline, HDF5, Athena, Larix and XTUNES import through the shared
Rust reader, explicit scan/detector/dataset roles and energy calibration,
normalization, AUTOBK, forward Fourier transforms and CSV/JSON export.
The [Worker](src/browser/analysis.worker.ts) uses the 0.3.0 reader's
`preview()` for inspection and `diagnostics(scan)` for export warnings.

`/app/scattering/` runs the published ReFEFF 0.6.0 WASI engine through its browser
Worker. It accepts a FEFF input, displays calculated EXAFS and offers generated
files and a provenance record for download. Native rexafs 0.3.0
[pins ReFEFF 0.6.0](../Cargo.toml) independently of the
[browser archive](src/data/refeff-release.json). Native rexafs 0.2.16 and
[0.2.17](https://github.com/Ameyanagi/rexafs/blob/v0.2.17/Cargo.lock#L7177-L7178)
shipped with ReFEFF 0.4.0. The two browser engines have separate manifests.

`bun run dev` and `bun run build` first prepare both engines. Install `wasm-pack 0.15.2`
and the `wasm32-unknown-unknown` target before either command. Cargo's binary
directory must be on `PATH`; `REXAFS_WASM_PACK` can select an explicit executable.
The build stages the JavaScript runtime modules listed in the npm package,
excluding its Node entry point, in ignored `public/wasm/`. It also stages the
browser Wasm loader and binary and writes
a manifest with the source commit, uncommitted-change flag and WASM SHA-256. The Worker verifies that hash
before initialization; no source files are uploaded for processing.
The website tests import the built engine and read the Cu example before the
browser interaction tests, so an omitted runtime module fails with its filename.

Import/setting limits are documented in `src/browser/input.ts` and tested with
`bun run test`. After normalization resolves E0, the preview checks that the inferred
AUTOBK grid fits its unchanged default of 2048 points at 0.05 Å⁻¹ spacing. Both
forward-transform grid choices must fit the calculated k grid and upper window
extent within the selected FFT length; insufficient lengths produce an error
instead of silent truncation. A preview-specific budget also limits each
estimated dense spline basis to 2 million double-precision values (16 MB).
The estimate multiplies the larger of the post-edge raw/grid counts by AUTOBK's
automatic knot count, including its 5–128 knot bounds. It does not bound total
browser memory. These guards reject input without cropping or resampling it;
they do not change the core numerical API. See the implementing
[AUTOBK grid](../crates/rexafs/src/xafs/background.rs) and
[basis allocation](../crates/rexafs/src/xafs/background/fixed.rs).

Browser tests process the real Cu fixture, compare exports with Node,
check cancellation/recovery and verify that edited settings invalidate exports.
Cancel terminates the Worker and discards its state; progress reports stage
boundaries. The JSON export records requested settings and resolved E0; other
inferred settings are not exposed by the current bindings.

ReFEFF assets come from the pinned upstream release archive, verified by SHA-256
during staging. The build retains engine, adapter and third-party notices in
ignored `public/refeff/`. No ReFEFF source build is needed for this website.
Staging uses Python 3's standard ZIP reader; `REXAFS_PYTHON` can select it.
`REXAFS_REFEFF_ARCHIVE` accepts a local copy of the pinned archive for offline
builds without bypassing checksum verification.
The browser verifies the WASM bytes before starting a calculation and loads
them only on demand. Its tests compare all ZnSe `chi.dat`/`xmu.dat` numeric
columns with [serial native 0.6.0 output](tests/fixtures/refeff-0.6.0/provenance.json)
at the upstream tolerance of `5e-8 + 5e-5 * abs(reference)`. The new native run
reproduced both retained 0.4.0 files byte for byte, so the test reuses those
files. That case does not qualify every FEFF workflow.
The unchanged upstream input includes a Kr scatterer; preserve this distinction
when describing the example.

`vendor/refeff-0.6.0/` retains the Cargo dependency notices and source inventory.
Ordinary builds verify and copy these files. When updating the pinned engine,
follow the [notice generation instructions](vendor/refeff-0.6.0/README.md) and
update the staging hashes with the reviewed outputs. The Python 3.12 generator
reads the pinned upstream commit without modifying its checkout or rebuilding
WebAssembly. From the repository root, verify the retained outputs with:

```sh
uv run --no-project --python 3.12 website/scripts/generate-refeff-notices.py \
  --refeff-repository ../refeff --check
```

The same directory retains runtime notices from the identified Rust distribution
and its WASI libc sources. Their inventory records exact source URLs, hashes and
retained byte ranges. They are refreshed separately from the Cargo generator;
follow the vendor README and preserve the original notice bytes.

## Content ownership

- `src/content/docs/` owns the curated public manual. Every page requires
  `audience: user`; the collection schema rejects any other audience.
- `doc/` retains source-checkout guides and historical records. Website guides
  target stable 0.3.0. Source-checkout additions belong in Next. Desktop
  screenshot captions preserve their actual build and capture provenance. Keep shared
  scientific explanations synchronized when the underlying method changes. Do not import `doc/` recursively.
- The `python/` and `typescript/` directories under
  `src/content/docs/docs/reference/{stable,next}/` are generated. Maintain
  the sibling `measurement-reading.md` guides by hand. Edit Python
  stubs/native docstrings or TypeScript declarations, then regenerate. Stable
  membership and signatures come from the release tag; Next uses the checkout.
  Both use maintained checkout docstrings/JSDoc for explanations. Help for shared
  members must be checked against both implementations: do not describe a new
  calling convention as available in the stable release. Put those examples in
  the Next guide. Generators reject missing descriptions instead of rendering
  empty fields or Python's generic constructor help. Next pages are visibly
  labeled and excluded from the default search index.
- `public/api/rust/` is generated from the checksum-verified published crate and
  ignored by Git. It includes public modules enabled by optional features while
  preserving the default numerical backend.
- `public/api/rust-next/` is generated separately from the checkout, with its
  updated Rust comments and API. Its banner states that it is unreleased and
  links back to Stable. Do not use it as evidence of a released signature.
  Missing public Rust documentation and broken intra-doc links fail the Next
  build. Cache misses clear generated HTML between channels; cache hits verify
  every retained file. Both completely replace the public output directory,
  so obsolete pages cannot carry over into the reference.
- `src/data/api-citations.json` is generated from authored API documentation
  links, including scientific papers, specifications and supporting code. New
  links must still be reviewed for relevance and explained where they are used.
  Extraction includes the Python declarations/native help, every TypeScript
  entry-point declaration, Wasm help and the Rust core's public documentation.
- `public/` contains only selected public assets. Application screenshots are
  full windows captured through native GUI interaction. The two original PNGs
  in `screenshots/0.3.0/` show live fit progress and shell measurements.
  Their [capture record](public/screenshots/0.3.0/capture.json) identifies
  the development builds and source files. The two indexed PNGs
  in `screenshots/0.2.18/` show measured copper fits in packaged development
  builds. Their [source record](../doc/validation/2026-12-28-gradient/README.md#desktop-walkthrough)
  explains each calculation. `capture.json` identifies the source files and
  hashes. The images do not document the signed installer.
  `screenshots/0.2.14/`
  contains eight signed-release Live, Series-fit, axis-range and Assistant windows.
  Its manifest records the native Accessibility fallback after the Computer Use
  connector's authentication error, original dimensions and all artifact/input
  hashes. These are original native window PNGs, not connector output.
  `screenshots/0.2.13/` contains
  six original 1192 × 768 windows from the signed ARM64 0.2.13 DMG: the new copper
  example, fresh default PCA/MCR results, Series differences and Storage. Its
  `capture.json` identifies the signed artifact and all inputs and images, and
  records exact agreement for 92,709 saved numerical values. Storage was inspected
  without deleting files. `screenshots/0.2.12/` contains
  eight original 1192 × 768 windows from the signed ARM64 0.2.12 DMG, including
  fresh RMC calculations, structural histories, automatic values and publication
  controls. Its `capture.json` records artifact, input and image hashes.
  `screenshots/0.2.11/` contains
  three RMC captures and 29 refreshed workflow captures from the signed ARM64
  0.2.11 release installed from its DMG. All are original 1192 × 768 windows
  captured through `cua_repl`; no cropping, resizing or replacement plots.
  `capture.json` retains the RMC record, and `workflow-capture.json` records the
  import, processing, Assistant, fitting, Series and collection-analysis images.
  The homepage and current guides use these versioned images. PCA/MCR reopen
  saved 0.2.9 calculations; LCF and component processing were checked in 0.2.11.
  The original inputs, permissions, numerical scope and image hashes are recorded
  explicitly. The ten-attempt RMC example does not establish convergence.
  Older captures remain as historical evidence: 0.2.10 tagged CI images,
  0.2.9 and 0.2.4 release images, and source-build images in `screenshots/next/`.
  Keep their version, input and capture provenance in
  the public licenses page. Do not crop them or replace plots with mockups.

The writing and scientific baseline in [CONTRIBUTING.md](../CONTRIBUTING.md)
applies to every page, example and generated source comment. XrayLarch's official
manual informed the reader journeys; scientific behavior must be traced to
rexafs's own source and described with appropriate citations.

## Update a release

Update `src/data/release.json` only after desktop assets, PyPI, npm and crates.io
are actually published. Verify every asset and checksum URL. Record the exact tag,
commit and crate checksum. Install the matching Python wheel in a separate uv
analysis project to verify the examples, update versioned installation examples,
regenerate all API pages, and review
which Next changes have become stable. Regenerate screenshots when their workflow
changes; retain their actual software version in captions. Run the documented
Python and Node Cu examples with the corresponding published packages.

The Website workflow regenerates references and fails on drift before building.
Pull requests build and test; only `main` deploys to the `github-pages` environment.
The Pages publishing source must be **GitHub Actions**. No generated `dist/` or
`gh-pages` branch is committed.

## Package versions on the public site

Cloudflare can mistake a package name followed by `@` and a version for an
email address. The [build hook](scripts/package-versions.mjs) marks the
published package specifier with [Cloudflare's HTML comments](https://developers.cloudflare.com/waf/tools/scrape-shield/email-address-obfuscation/#prevent-cloudflare-from-obfuscating-email).
This keeps the commands readable without JavaScript and preserves the text
used by copy buttons. After deployment, check the commands on the download
page and in the installation guide with JavaScript disabled.

## Domain and deployment paths

The repository's Pages custom domain is `rexafs.com`; its Actions variables are
`SITE_URL=https://rexafs.com` and `SITE_BASE=/`. DNS and certificate provisioning
must complete before the custom address is reachable. The domain uses Cloudflare
nameservers. The configuration verified on 2026-09-13 has both `rexafs.com` and
`www.rexafs.com` as proxied CNAME records targeting `ameyanagi.github.io`, with
automatic TTL. Cloudflare supports the apex record through
[CNAME flattening](https://developers.cloudflare.com/dns/cname-flattening/).
The browser connects to Cloudflare; successful public HTTPS checks alone do not
verify the separate Cloudflare-to-GitHub TLS settings. The `www` address redirects
to `https://rexafs.com/`.

If intentionally moving away from Cloudflare's proxy, follow
[GitHub's custom-domain guide](https://docs.github.com/en/pages/configuring-a-custom-domain-for-your-github-pages-site/managing-a-custom-domain-for-your-github-pages-site),
verify GitHub's certificate for the custom hostname, then enable **Enforce HTTPS**.
Preserve unrelated mail and verification records in either configuration.

These two build variables change navigation, assets, canonical URLs, sitemap and
search together. The fallback without variables is the original project path,
`https://ameyanagi.github.io/rexafs/`. No `CNAME` file is required for a custom
GitHub Actions deployment. If reverting to the project address, remove the Pages
custom domain and unset the two variables before redeploying.

Test the domain's root-path build locally:

```sh
SITE_URL=https://rexafs.com SITE_BASE=/ bun run --cwd website build
SITE_URL=https://rexafs.com SITE_BASE=/ bun run --cwd website test
SITE_URL=https://rexafs.com SITE_BASE=/ bun run --cwd website test:browser
```

Restart any existing preview server when switching base paths. After deployment,
check downloads, a deep manual link, search, a full screenshot and Rust reference
on the custom domain, and verify the old Pages address redirects as intended.
Consult the [Astro GitHub Pages guide](https://docs.astro.build/en/guides/deploy/github/)
for hosting behavior.
