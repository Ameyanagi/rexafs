# Published rexafs 0.3.0 artifacts

We downloaded the [desktop release](https://github.com/Ameyanagi/rexafs/releases/tag/v0.3.0) and all six registry
files without credentials on 28 December 2026 UTC. The [release review](review.md#release-and-publication)
identifies the build and publication runs. The [consumer checks](published-consumers.md)
describe how we tested the libraries.

## Registry downloads

All six SHA-256 digests matched the [tagged build](https://github.com/Ameyanagi/rexafs/actions/runs/52397955089).
The [Cargo index](https://index.crates.io/re/xa/rexafs) and
[PyPI metadata](https://pypi.org/pypi/rexafs/0.3.0/json) gave the same
checksums. The [npm metadata](https://registry.npmjs.org/rexafs/0.3.0)
gave a matching SHA-512 integrity value.

| Registry | File | Bytes | SHA-256 |
| --- | --- | ---: | --- |
| crates.io | [`rexafs-0.3.0.crate`](https://static.crates.io/crates/rexafs/rexafs-0.3.0.crate) | 4005818 | `290ca863ca79a70a7b5c49542076e19b0fe785f5877cf8bb7a55f17a23b297c0` |
| npm | [`rexafs-0.3.0.tgz`](https://registry.npmjs.org/rexafs/-/rexafs-0.3.0.tgz) | 9775704 | `d4d81de506313a4108252c85311de887f3b504f47ed4038bb99f38a4b6938d6d` |
| PyPI | [`rexafs-0.3.0-cp310-abi3-macosx_11_0_arm64.whl`](https://files.pythonhosted.org/packages/1d/d5/303d0a89690d82a74d5db3200b86847f3a41e69f7540174455832ef3423f/rexafs-0.3.0-cp310-abi3-macosx_11_0_arm64.whl) | 7055563 | `47c7d14df89fbfac14a972431693f5cefcf1ca7f0293d7fb2c9b70939451a894` |
| PyPI | [`rexafs-0.3.0-cp310-abi3-manylinux2014_x86_64.manylinux_2_17_x86_64.whl`](https://files.pythonhosted.org/packages/ca/33/6f8691f29c188b3fdbb22fcd8ab622a1308bf79e3079fda0514b5527df23/rexafs-0.3.0-cp310-abi3-manylinux2014_x86_64.manylinux_2_17_x86_64.whl) | 8225000 | `9c48f3218b2a45e75e094543d0d7967021851a541b3ab25bdef575b6cba8cad9` |
| PyPI | [`rexafs-0.3.0-cp310-abi3-win_amd64.whl`](https://files.pythonhosted.org/packages/bf/9e/eebf3b553ca066dcf857cbbbea674639b74a95e32fbbbcfefc07d83fd407/rexafs-0.3.0-cp310-abi3-win_amd64.whl) | 7377292 | `2e2c0c00590a88a2722577b6c71cfbf758aeaf65b2acdb4be903ccd08b64119f` |
| PyPI | [`rexafs-0.3.0.tar.gz`](https://files.pythonhosted.org/packages/90/3b/d80e3a1f423c034d87e43bc193fa7e291c3e2f3a234e486f32c05993c8a7/rexafs-0.3.0.tar.gz) | 4197615 | `a3e729038335ef541e17dc34a61f50705e2a7b565a5264d04324e7a0e05426f8` |

## Desktop downloads

The [draft](https://github.com/Ameyanagi/rexafs/actions/runs/52406606412) started with 18 unsigned distribution
files and a checksum list. We compared those files, the six registry
packages and the six platform test archives with the original 30-entry
build manifest. The [signing workflow](https://github.com/Ameyanagi/rexafs/actions/runs/52406602254) took the
Apple Silicon ZIP with SHA-256 `ce774610416f87f742f6536da40ea8662d520c5f471ea903d0a92ca5b9f74a31` as input. Use the signed
ZIP checksum in the table when checking a download.

The 16 Windows and Linux files matched the build. The five Mac files
matched the signing run. All 22 public downloads matched GitHub's sizes
and SHA-256 digests. The final `SHA256SUMS` covered the other 21 files
and matched the manifest checked before publication.

| File | Bytes | SHA-256 |
| --- | ---: | --- |
| [`SHA256SUMS`](https://github.com/Ameyanagi/rexafs/releases/download/v0.3.0/SHA256SUMS) | 2405 | `a59218c9364761c49047eea6293917b6c9411fe0669e5421537adb6d8708c4c0` |
| [`rexafs-0.3.0-aarch64-apple-darwin.dmg`](https://github.com/Ameyanagi/rexafs/releases/download/v0.3.0/rexafs-0.3.0-aarch64-apple-darwin.dmg) | 54253609 | `42b07169d3a82e293319deb262099f6bdbe23cba8483d509800710c853aaeffd` |
| [`rexafs-0.3.0-aarch64-apple-darwin.dmg.json`](https://github.com/Ameyanagi/rexafs/releases/download/v0.3.0/rexafs-0.3.0-aarch64-apple-darwin.dmg.json) | 1559 | `17acf569547bfd62bea624f44c8f7cee7bc866e43eb73991f1d8ae558e950f63` |
| [`rexafs-0.3.0-aarch64-apple-darwin.dmg.sha256`](https://github.com/Ameyanagi/rexafs/releases/download/v0.3.0/rexafs-0.3.0-aarch64-apple-darwin.dmg.sha256) | 104 | `40b156c0a8198facb8cbe070eb38cbc746231fe4766cd685ec9bad2520ab835a` |
| [`rexafs-0.3.0-aarch64-apple-darwin.zip`](https://github.com/Ameyanagi/rexafs/releases/download/v0.3.0/rexafs-0.3.0-aarch64-apple-darwin.zip) | 59058584 | `83fc898fa74ae3b2bf1964d85fb890d8f125e88550096ca487f83dca88ad84c9` |
| [`rexafs-0.3.0-aarch64-apple-darwin.zip.sha256`](https://github.com/Ameyanagi/rexafs/releases/download/v0.3.0/rexafs-0.3.0-aarch64-apple-darwin.zip.sha256) | 104 | `83856b92919909b929c7bc06a19566bd9f082784333d66b37d58f2e6c14b263e` |
| [`rexafs-0.3.0-aarch64-pc-windows-msvc-setup.build.json`](https://github.com/Ameyanagi/rexafs/releases/download/v0.3.0/rexafs-0.3.0-aarch64-pc-windows-msvc-setup.build.json) | 160879 | `3b6d2b102bd236c4af5099296412a929d8fe7a6abc471fe571dbd0bda3266d3f` |
| [`rexafs-0.3.0-aarch64-pc-windows-msvc-setup.exe`](https://github.com/Ameyanagi/rexafs/releases/download/v0.3.0/rexafs-0.3.0-aarch64-pc-windows-msvc-setup.exe) | 37090121 | `927f53741a992dc716e2312f8399dcbbc9be5fb97dc842a6de3e2be6c20a9a7e` |
| [`rexafs-0.3.0-aarch64-pc-windows-msvc-setup.exe.qualification.json`](https://github.com/Ameyanagi/rexafs/releases/download/v0.3.0/rexafs-0.3.0-aarch64-pc-windows-msvc-setup.exe.qualification.json) | 1206 | `521ec81c8595546fd84af7c8d97cca8a4a19f698e99b071c494de55a315ba963` |
| [`rexafs-0.3.0-aarch64-pc-windows-msvc-setup.exe.sha256`](https://github.com/Ameyanagi/rexafs/releases/download/v0.3.0/rexafs-0.3.0-aarch64-pc-windows-msvc-setup.exe.sha256) | 114 | `9873c3eee4b80ba590d82d1bd00e36e31ffeebc766aa965c17a9c2b4b91b1e57` |
| [`rexafs-0.3.0-aarch64-pc-windows-msvc.zip`](https://github.com/Ameyanagi/rexafs/releases/download/v0.3.0/rexafs-0.3.0-aarch64-pc-windows-msvc.zip) | 53116943 | `3c4ef51e0edb2fbd935b2fa66dc6e25b87d31066e3787831d4c62805a7d57517` |
| [`rexafs-0.3.0-aarch64-pc-windows-msvc.zip.sha256`](https://github.com/Ameyanagi/rexafs/releases/download/v0.3.0/rexafs-0.3.0-aarch64-pc-windows-msvc.zip.sha256) | 108 | `36fabe3154f1aa5efba806f838492fbebffc08145283506ae626a2f3681716bf` |
| [`rexafs-0.3.0-aarch64-unknown-linux-gnu.tar.gz`](https://github.com/Ameyanagi/rexafs/releases/download/v0.3.0/rexafs-0.3.0-aarch64-unknown-linux-gnu.tar.gz) | 60145570 | `017d2f372e3c65a0b196bf532d247ee86cadcd4b65ee1870ea99354e5c5647e1` |
| [`rexafs-0.3.0-aarch64-unknown-linux-gnu.tar.gz.sha256`](https://github.com/Ameyanagi/rexafs/releases/download/v0.3.0/rexafs-0.3.0-aarch64-unknown-linux-gnu.tar.gz.sha256) | 112 | `57c46aff6fe0cc35c569bfff906e7ae8654c061046e576a4887fbd36baee80ea` |
| [`rexafs-0.3.0-x86_64-pc-windows-msvc-setup.build.json`](https://github.com/Ameyanagi/rexafs/releases/download/v0.3.0/rexafs-0.3.0-x86_64-pc-windows-msvc-setup.build.json) | 163414 | `7e423615d0df86dd2da7d1f03a17108943a6a496cbfc6a893fc427fef20c03a3` |
| [`rexafs-0.3.0-x86_64-pc-windows-msvc-setup.exe`](https://github.com/Ameyanagi/rexafs/releases/download/v0.3.0/rexafs-0.3.0-x86_64-pc-windows-msvc-setup.exe) | 40349977 | `7b23cf4fd304b1fa1c56329601071472db858c44d9fca3c76c508dd582b68b1c` |
| [`rexafs-0.3.0-x86_64-pc-windows-msvc-setup.exe.qualification.json`](https://github.com/Ameyanagi/rexafs/releases/download/v0.3.0/rexafs-0.3.0-x86_64-pc-windows-msvc-setup.exe.qualification.json) | 1151 | `07dbabe24b887c7dbb46f51a964c4e4a5ab9a3fb43d5184320ed0f332b074cee` |
| [`rexafs-0.3.0-x86_64-pc-windows-msvc-setup.exe.sha256`](https://github.com/Ameyanagi/rexafs/releases/download/v0.3.0/rexafs-0.3.0-x86_64-pc-windows-msvc-setup.exe.sha256) | 113 | `b8e65cf3b745298e54318d8f97b35312ba2e8bd5b65b6879a4cf22a400d382f5` |
| [`rexafs-0.3.0-x86_64-pc-windows-msvc.zip`](https://github.com/Ameyanagi/rexafs/releases/download/v0.3.0/rexafs-0.3.0-x86_64-pc-windows-msvc.zip) | 56925100 | `6eece52ced5f46fbc151055a5370d8235ae733ee8bca3c29a02168202fee6e9c` |
| [`rexafs-0.3.0-x86_64-pc-windows-msvc.zip.sha256`](https://github.com/Ameyanagi/rexafs/releases/download/v0.3.0/rexafs-0.3.0-x86_64-pc-windows-msvc.zip.sha256) | 107 | `32e982f023f42325b4fb87e66401294b3eedca4b1b89d9d2ba5126bff8b5f8f1` |
| [`rexafs-0.3.0-x86_64-unknown-linux-gnu.tar.gz`](https://github.com/Ameyanagi/rexafs/releases/download/v0.3.0/rexafs-0.3.0-x86_64-unknown-linux-gnu.tar.gz) | 65302247 | `d246e843e1278718c05924ac178402df416a8d11ed58ae77d34d9244be323dea` |
| [`rexafs-0.3.0-x86_64-unknown-linux-gnu.tar.gz.sha256`](https://github.com/Ameyanagi/rexafs/releases/download/v0.3.0/rexafs-0.3.0-x86_64-unknown-linux-gnu.tar.gz.sha256) | 111 | `6151468746dda2895d67ba1637efbe8367aa079c005e2c981fe2197134c80f20` |

## Platform checks

- **Apple Silicon.** Gatekeeper accepted the disk image, mounted app
  and temporary installed copy as notarized Developer ID software.
  The stapled tickets and code signatures passed verification. The
  installed executable matched the digest in the installer record.
  It processed the packaged Cu example, ran the signed updater helper
  and passed first-shell checks with ReFEFF and FEFF10. The public
  disk image matched the tested file. We did not exercise the graphical
  interface of this signed build.
- **Windows x64 and ARM64.** Both installer records cover installation,
  reinstallation, shortcut creation, all payload hashes, engine checks,
  uninstall and preservation of user projects. Both installers are
  unsigned. The ARM64 app and ReFEFF run natively. Its x64 FEFF10 helper
  uses Windows emulation. The tests did not cover interactive use.
- **Linux x64 and ARM64.** On a virtual 1366 × 768 display, both builds
  opened a project and rendered a spectrum. The [GUI test](../../../scripts/smoke-linux-gui.py)
  exercised the Data, Process, Fit and Publish shortcuts, a resize to
  960 × 640 and a clean exit. In the ARM64 capture at the smaller size,
  the four-plot Process grid with both side panels open had overlapping
  axis labels. Double-clicking a plot title enlarges it.

All five archives included license files and a dependency inventory.
Every entry in the four Windows and Linux updater manifests matched
the file inside its archive. The [native update tests](../../../scripts/smoke-desktop-updater.py)
exercised portable replacement and rejection on those four targets.
The two Windows targets also exercised installed updates and rollback.
The tests used disposable installations and preserved a sample project.
