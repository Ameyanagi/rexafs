# Published rexafs 0.2.18 artifacts

On 28 December 2026 UTC we checked the [GitHub release](https://github.com/Ameyanagi/rexafs/releases/tag/v0.2.18)
and all three registries against the [tagged build](https://github.com/Ameyanagi/rexafs/actions/runs/52309876178)
and [Mac signing run](https://github.com/Ameyanagi/rexafs/actions/runs/52318718376).
See the [release review](review.md#release-and-publication) for the commit
and publication runs, and the [consumer checks](published-consumers.md) for
the packages we ran locally.

## Registry downloads

All six files matched the build manifest. The [crates.io index](https://index.crates.io/re/xa/rexafs)
checksum matched the crate. Its source metadata identifies the tagged commit
with no local changes, and its manifest pins ReFEFF to 0.6.0.
[PyPI metadata](https://pypi.org/pypi/rexafs/0.2.18/json) matched the file
set, sizes and SHA-256 hashes of the three wheels and source archive.
The [npm registry](https://registry.npmjs.org/rexafs/0.2.18) supplied a
matching SHA-512 integrity value. The `latest` tag pointed to 0.2.18 at
verification time.

| Registry | File | Bytes | SHA-256 |
|---|---|---:|---|
| crates.io | [`rexafs-0.2.18.crate`](https://static.crates.io/crates/rexafs/rexafs-0.2.18.crate) | 3956565 | `741317ba401c38634b1dd5dd3b3b3c603ef5c5dc80849d2edc9601a82bdb7d65` |
| npm | [`rexafs-0.2.18.tgz`](https://registry.npmjs.org/rexafs/-/rexafs-0.2.18.tgz) | 9776899 | `284875ba145a18fc5d37e82be3b4b8a01c8de414edee8991b7f95856b99c9b2e` |
| PyPI | [`rexafs-0.2.18-cp310-abi3-macosx_11_0_arm64.whl`](https://pypi.org/project/rexafs/0.2.18/#files) | 7057532 | `c6fa1628cfdbd5f29d260b60c19b0a6b9c72c1870e489e8d3b3a3a8ec5f42764` |
| PyPI | [`rexafs-0.2.18-cp310-abi3-manylinux2014_x86_64.manylinux_2_17_x86_64.whl`](https://pypi.org/project/rexafs/0.2.18/#files) | 8215808 | `b344e518c43e6a1f229870c09d9f1f34848c2f4ab6c6c27b2715a3c64d3927bb` |
| PyPI | [`rexafs-0.2.18-cp310-abi3-win_amd64.whl`](https://pypi.org/project/rexafs/0.2.18/#files) | 7381353 | `7acf12296b2acb6350b8d1f04bbf7c990fdf507b882f26e8a05207fa06ca8bc7` |
| PyPI | [`rexafs-0.2.18.tar.gz`](https://pypi.org/project/rexafs/0.2.18/#files) | 4147486 | `c6af98f20113560c634c387cee5edeb529db197bfb1f2ab0299785f8075b80fe` |

## Desktop downloads

All 22 downloads matched the sizes and SHA-256 digests in the public GitHub
release metadata. The public `SHA256SUMS` matched the final distribution
manifest and covered the other 21 files. The 16 Windows and Linux files
matched the tagged build directly. The five Mac files matched the signing
run. The Mac ZIP used as **input** to signing had SHA-256
`adc08f901a84f540b89ca0145bb129fa507fb85a49358347b775d4fc66f4eb1b`.
Use the **published** ZIP checksum below to verify a download.

| File | Bytes | SHA-256 |
|---|---:|---|
| [`SHA256SUMS`](https://github.com/Ameyanagi/rexafs/releases/download/v0.2.18/SHA256SUMS) | 2426 | `07b349953deca2b4cc4eb40dee7f663db380228e99cb2092624ecba6b27b20d0` |
| [`rexafs-0.2.18-aarch64-apple-darwin.dmg`](https://github.com/Ameyanagi/rexafs/releases/download/v0.2.18/rexafs-0.2.18-aarch64-apple-darwin.dmg) | 54115370 | `fc3b91d8a85f51d3854557413c8eb6fa2067a5f364301978d1c3ec22b01ba3b2` |
| [`rexafs-0.2.18-aarch64-apple-darwin.dmg.json`](https://github.com/Ameyanagi/rexafs/releases/download/v0.2.18/rexafs-0.2.18-aarch64-apple-darwin.dmg.json) | 1561 | `63001197f99653459f022a1218ac88bfa0491e5683d53e688357838c788780de` |
| [`rexafs-0.2.18-aarch64-apple-darwin.dmg.sha256`](https://github.com/Ameyanagi/rexafs/releases/download/v0.2.18/rexafs-0.2.18-aarch64-apple-darwin.dmg.sha256) | 105 | `1102d5fcd4a647eb8cdf52df3a919aad89eb18b94a6002b0bbc7580d7e2978e2` |
| [`rexafs-0.2.18-aarch64-apple-darwin.zip`](https://github.com/Ameyanagi/rexafs/releases/download/v0.2.18/rexafs-0.2.18-aarch64-apple-darwin.zip) | 58931568 | `6ce7b1755b14d928fd8c36947a7809b2fb0d8b36c7a14ecd47bf00d7bca8fb35` |
| [`rexafs-0.2.18-aarch64-apple-darwin.zip.sha256`](https://github.com/Ameyanagi/rexafs/releases/download/v0.2.18/rexafs-0.2.18-aarch64-apple-darwin.zip.sha256) | 105 | `1cca51ff381206766f35f040ba4fd1b5c6cdb4dffda0eb9ff50b17071ecf3af9` |
| [`rexafs-0.2.18-aarch64-pc-windows-msvc-setup.build.json`](https://github.com/Ameyanagi/rexafs/releases/download/v0.2.18/rexafs-0.2.18-aarch64-pc-windows-msvc-setup.build.json) | 160884 | `8060495c9e30f9cefa86be4f7cef1cd91aad84a74915401af853157b3f8567bf` |
| [`rexafs-0.2.18-aarch64-pc-windows-msvc-setup.exe`](https://github.com/Ameyanagi/rexafs/releases/download/v0.2.18/rexafs-0.2.18-aarch64-pc-windows-msvc-setup.exe) | 36999363 | `81d194d23e2bb6d92afe3154dbb2330d713f7dd72fa8b22e1f57e130ec9cf763` |
| [`rexafs-0.2.18-aarch64-pc-windows-msvc-setup.exe.qualification.json`](https://github.com/Ameyanagi/rexafs/releases/download/v0.2.18/rexafs-0.2.18-aarch64-pc-windows-msvc-setup.exe.qualification.json) | 1207 | `5440e617f6e3c0a5044ff5e1217b64f58a45b9e41c7cca0dd5f610b59b505e5d` |
| [`rexafs-0.2.18-aarch64-pc-windows-msvc-setup.exe.sha256`](https://github.com/Ameyanagi/rexafs/releases/download/v0.2.18/rexafs-0.2.18-aarch64-pc-windows-msvc-setup.exe.sha256) | 115 | `a3a124f6247759df3f24700538071fbe621ae9daa20c790f6921c44cf6de5520` |
| [`rexafs-0.2.18-aarch64-pc-windows-msvc.zip`](https://github.com/Ameyanagi/rexafs/releases/download/v0.2.18/rexafs-0.2.18-aarch64-pc-windows-msvc.zip) | 52966581 | `dcf279cc1fc5ea4f11483e168b22d4bbe0ea9b9a1ab021e37d4e6cc360b75dd1` |
| [`rexafs-0.2.18-aarch64-pc-windows-msvc.zip.sha256`](https://github.com/Ameyanagi/rexafs/releases/download/v0.2.18/rexafs-0.2.18-aarch64-pc-windows-msvc.zip.sha256) | 109 | `80985f963d420b22fad087bfa8df18e27ed89935d931417ea7c2f69b4b16f15d` |
| [`rexafs-0.2.18-aarch64-unknown-linux-gnu.tar.gz`](https://github.com/Ameyanagi/rexafs/releases/download/v0.2.18/rexafs-0.2.18-aarch64-unknown-linux-gnu.tar.gz) | 59931244 | `ffa3e398cad6240920667377643bbf0ba96b1fe5e092e3d85b65b93c3fb12e89` |
| [`rexafs-0.2.18-aarch64-unknown-linux-gnu.tar.gz.sha256`](https://github.com/Ameyanagi/rexafs/releases/download/v0.2.18/rexafs-0.2.18-aarch64-unknown-linux-gnu.tar.gz.sha256) | 113 | `6592756bf2fac0c01e3fca344d71fb390b30ea47579070c2c3a1393f18e8e9c9` |
| [`rexafs-0.2.18-x86_64-pc-windows-msvc-setup.build.json`](https://github.com/Ameyanagi/rexafs/releases/download/v0.2.18/rexafs-0.2.18-x86_64-pc-windows-msvc-setup.build.json) | 163419 | `4e8711062d70e2337b57b6be16e9a14c62d46b1220a81b632e5c23e8bf41cdc8` |
| [`rexafs-0.2.18-x86_64-pc-windows-msvc-setup.exe`](https://github.com/Ameyanagi/rexafs/releases/download/v0.2.18/rexafs-0.2.18-x86_64-pc-windows-msvc-setup.exe) | 40292975 | `36b8c09a004cc8fd413767c1ffe1773d35128b61258e82d27e25c44d95025507` |
| [`rexafs-0.2.18-x86_64-pc-windows-msvc-setup.exe.qualification.json`](https://github.com/Ameyanagi/rexafs/releases/download/v0.2.18/rexafs-0.2.18-x86_64-pc-windows-msvc-setup.exe.qualification.json) | 1152 | `ee361cf820133f116ce5a410f652434384752a009cd2651cba72a4afe6899ba8` |
| [`rexafs-0.2.18-x86_64-pc-windows-msvc-setup.exe.sha256`](https://github.com/Ameyanagi/rexafs/releases/download/v0.2.18/rexafs-0.2.18-x86_64-pc-windows-msvc-setup.exe.sha256) | 114 | `e6aea7c1b4e08e682ee8951de04cddedf8525d0c1e87a7b8983280048ce2b8c7` |
| [`rexafs-0.2.18-x86_64-pc-windows-msvc.zip`](https://github.com/Ameyanagi/rexafs/releases/download/v0.2.18/rexafs-0.2.18-x86_64-pc-windows-msvc.zip) | 56846404 | `41d862cc6b90d85a2412e499736f39178a8f080dd918fe0e2e1385e429a83ac6` |
| [`rexafs-0.2.18-x86_64-pc-windows-msvc.zip.sha256`](https://github.com/Ameyanagi/rexafs/releases/download/v0.2.18/rexafs-0.2.18-x86_64-pc-windows-msvc.zip.sha256) | 108 | `0c6e2e78484fd8aa4e9e6990d75cdcc458397cdc684d10b76e0d69002d2a2581` |
| [`rexafs-0.2.18-x86_64-unknown-linux-gnu.tar.gz`](https://github.com/Ameyanagi/rexafs/releases/download/v0.2.18/rexafs-0.2.18-x86_64-unknown-linux-gnu.tar.gz) | 65065061 | `a5362f56415634732b370a50c20bbfd74980ebece63e42b68e7e6e2ab9cd8557` |
| [`rexafs-0.2.18-x86_64-unknown-linux-gnu.tar.gz.sha256`](https://github.com/Ameyanagi/rexafs/releases/download/v0.2.18/rexafs-0.2.18-x86_64-unknown-linux-gnu.tar.gz.sha256) | 112 | `3d9d2243eec0af44d9beeaa93ab80910cea3b1c51906dd9c80549f6cfd73c48e` |

## Platform checks

- **macOS ARM64.** The tested release candidate DMG and published DMG
  matched byte for byte. Disk image verification, code signing checks and
  stapled ticket validation passed. Gatekeeper accepted the DMG, mounted
  app and installed copy as notarized Developer ID software. The installed
  app passed the signed updater helper check, copper processing check and
  first-shell copper calculations with ReFEFF and FEFF10.
- **Windows x64 and ARM64.** Both installer qualification reports above
  record installation, reinstallation, payload hashes, shortcuts, engine
  architecture, the packaged example, removal and preservation of user
  projects. Update checks were enabled. Both installers are unsigned. The
  hosted runners did not exercise the interactive Windows interface.
- **Linux x64 and ARM64.** The [tagged build workflow](https://github.com/Ameyanagi/rexafs/blob/v0.2.18/.github/workflows/release-build.yml#L380-L403)
  ran the graphical and updater checks on a virtual X11 display. This
  covers the runner environment only. See [installation requirements](../../installing.md#linux-portable-archive)
  for the system libraries and graphics driver.
