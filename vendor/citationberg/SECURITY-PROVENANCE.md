# Security compatibility copy

Upstream package: `citationberg 0.5.0`.
Registry archive SHA256: `e4595e03beafb40235070080b5286d3662525efc622cca599585ff1d63f844fa`.
Upstream Git commit recorded by the registry archive: `0c6ab57d2dd8ae4641b71b330b033946a7205ad8`.

All shipped upstream source, fixtures and license files are retained; this is not a replacement with another package.

The local patch originally updated quick-xml from 0.36.2 to 0.41. It maps
serialization errors into the existing XmlError API and accepts xml:lang
while retaining the original @lang serialization. The December 27, 2026 refresh
uses quick-xml 0.43.0 with the same serialize and overlapped-lists features.
See the [compatibility checks](../../doc/validation/2026-12-27-app-audit/fixes.md#dependency-checks).

Official advisories: [ZIP permissions](https://rustsec.org/advisories/RUSTSEC-2026-0369.html), [XML CPU](https://rustsec.org/advisories/RUSTSEC-2026-0194.html), [XML namespace allocation](https://rustsec.org/advisories/RUSTSEC-2026-0195.html).
No duplicate checking, parser limits, product features or scientific APIs are disabled.

Review evidence: `/tmp/security-rexafs-zip-xml-candidate-20261024/manifest.json`.
