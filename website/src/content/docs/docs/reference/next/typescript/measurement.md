---
title: "TypeScript · Measurement"
description: "Measurement declarations, defaults and API explanations."
audience: user
pagefind: false
---

**Next API · unreleased.** This reference describes the source checkout. Compare with stable npm rexafs@0.2.18 before using it with an installed package.

[Installation and version guide](/docs/reference/) · [TypeScript tutorial](/docs/libraries/typescript/)

[Declaration source](https://github.com/Ameyanagi/rexafs/blob/main/js-rexafs/types.d.ts) · [JSDoc source](https://github.com/Ameyanagi/rexafs/blob/main/js-rexafs/types.d.ts)

Owned universal reader (since 0.2.6). Supports text/CSV, beamline layouts,
historical binary, Athena Perl/JSON, Larix 1.0 sessions, XTUNES, gzip and HDF5. Browser callers first await
init(). No filesystem/network access, processing or input mutation occurs.
Input and expanded gzip text are each limited to 256 MiB; HDF5 numeric values
have a 256 MiB decoded budget. Gzip requires one complete member with no
trailing data. Malformed input throws Error. Inspect warnings
and choose a scan and signal; detector images require reduction/calibration.

## constructor

```typescript
constructor(data: string | Uint8Array);
```

Parse UTF-8 text or binary bytes into independent native storage.

## document

```typescript
readonly document: MeasurementDocument;
```

Copy metadata and raw arrays. Nonfinite source cells are represented by null.

## preview

```typescript
preview(): { document: MeasurementDocument; rowCounts: number[] };
```

Copy an inspection preview and original row counts in scan order (since 0.2.18).
Each column, real or imaginary dataset vector has up to three samples.
Headers and metadata or attribute values have at most 32 KiB of UTF-8 text
each. Shapes, mappings and warnings are unchanged. Use document for export.
The preview remains usable after free(). Calling this after free() throws.

## diagnostics

```typescript
diagnostics(scan?: number): { format: string; warnings: string[] };
```

Copy the format and combined container and scan warnings without copying
samples (since 0.2.18). The zero-based scan defaults to 0. An invalid index
or a call after free() throws.

## arrays

```typescript
arrays(scan?: number, mapping?: SpectrumMapping): { energy: Float64Array; mu: Float64Array };
```

Select columns with exact names or indices, for example arrays({energy:"energy", i0:"I0", it:"It"}).
Missing/duplicate names fail. Retains the same owned arrays, ordering, conversion checks and
no-processing behavior as the positional overload. Cannot combine options with a mapping.

## arrays

```typescript
arrays(options: MeasurementOptions): { energy: Float64Array; mu: Float64Array };
```

Select columns with exact names or indices, for example arrays({energy:"energy", i0:"I0", it:"It"}).
Missing/duplicate names fail. Retains the same owned arrays, ordering, conversion checks and
no-processing behavior as the positional overload. Cannot combine options with a mapping.

## select_datasets

```typescript
select_datasets(paths: string[]): number;
```

Append copied real dataset vectors in path order; return the new scan index.
Requires at least two distinct nonempty vectors of equal length. Invalid
paths/shapes and complex arrays throw. Multidimensional detector arrays require reduction.
No processing occurs; original scans and datasets remain unchanged.

## free

```typescript
free(): void;
```

Release native data. Copied arrays remain valid; repeated free() is harmless.
