# D-Bus header compatibility for zbus 5.19.0

The Linux and FreeBSD accessibility adapter and Linux GPUI integrations depend
on zbus 5.x. The upstream [RustSec advisory](https://github.com/RustSec/advisory-db/blob/main/crates/zbus/RUSTSEC-2026-0724.md)
lists 6.9.0 as the first fixed release. This is a local backport, with the
original package name and version. Remove the workspace patch when all these
consumers support the fixed upstream release.

## Sources and scope

The [registry archive](https://crates.io/api/v1/crates/zbus/5.19.0/download)
has SHA-256 `5db4be7c075cb421e4b7ee645541604239bd243ba7c357511f4ff3a74b555907`.
Its source revision is [7518d73](https://github.com/z-galaxy/zbus/tree/7518d73db4dbf830ec1c9c43865bf8aeae9a8ffd/zbus).
This directory retains the upstream library, README and [MIT license](LICENSE).
The normalized manifest omits upstream examples, integration tests, benchmarks
and their benchmark dependency. It adds the local compatibility test. Production
dependency requirements and features are unchanged.

[Upstream pull request 2251](https://github.com/z-galaxy/zbus/pull/2251) credits
Zeeshan Ali Khan and Hamza Gouda. This patch adapts the Serde portion of
[49c1cae](https://github.com/z-galaxy/zbus/commit/49c1cae3870b26ea24397f5930c0db2d5e0b142e)
and [3aade28](https://github.com/z-galaxy/zbus/commit/3aade28b1e48a6152da2ffeefb83aae3adaabc16)
to the existing 5.x reader. The [field codes](src/message/field_code.rs)
distinguish reserved zero from unknown nonzero codes. The
[field visitor](src/message/fields.rs) rejects zero, consumes extension values
with Serde's `IgnoredAny` and preserves the existing conversions for known fields.
In 5.x, the receive path uses this same Serde reader. The separate 6.x wire
parser, bus validation API and option-array decoder are outside this backport.

The [primary header](src/message/header.rs) retains the flag byte during
deserialization and reserialization as in the [6.9.0 parser](https://github.com/z-galaxy/zbus/blob/2eba27486ae18c0ad6eee2966994d9d1e6148bcf/zbus/src/message/parser/primary_header.rs#L18-L19).
The existing 5.x accessor exposes only the defined flags. This follows
the [D-Bus message protocol](https://dbus.freedesktop.org/doc/dbus-specification.html#message-protocol-messages).

## Verification

Copy this directory outside the rexafs workspace and run
`cargo test --test header_compatibility`. The [tests](tests/header_compatibility.rs)
serialize ordinary D-Bus headers with extension fields in both byte orders and
check that known fields still decode. They also verify that known and extension
flags survive a round trip. They require no running D-Bus service.
