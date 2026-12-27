# Reproducing the application audit

These diagnostics record the unreleased working tree on 2026-12-27. See the
[audit](README.md) for interpretation, units, limitations and source links.
Use a disposable checkout that includes the local changes. None of the
diagnostics requires a network service, a user project or beamline hardware.
The expected failures below describe the audited revision.

## Rust core

From the repository root, save this block as
`crates/rexafs/examples/audit.rs` in the disposable copy and run
`cargo run --locked -p rexafs --example audit`. The probe uses the public
nalgebra API. The audit linked it directly to the core test build with the
desktop features enabled. The narrow interval intentionally exercises a
panic. The panic hook prints an error before the probe catches it and continues.

```rust
use nalgebra::DVector;
use rexafs::prelude::*;
use rexafs::xafs::fitting::transform::*;
fn main() {
    // k is the photoelectron wave number in inverse angstroms. For a synthetic
    // sine with no scattering phase, sin(2 k R) tests the R axis in angstroms.
    // The Fourier convention and test assumptions are described in the audit.
    let base = FeffFitTransform {
        kmin: 2.,
        kmax: 12.,
        ..Default::default()
    };
    let k = DVector::from_iterator(481, (0..481).map(|i| i as f64 * 0.025));
    let signal = k.map(|x| (8. * x).sin());
    for step in [Some(0.05), Some(0.025)] {
        let t = FeffFitTransform {
            kstep: step,
            ..base.clone()
        };
        let x = apply_kweight_transform(&k, &signal, &t, 2.).unwrap();
        println!(
            "input step 0.025, configured {step:?}, peak R = {:.5} A",
            x.r_space.r[x.r_space.chir_mag.imax()]
        );
    }
    let k = DVector::from_iterator(241, (0..241).map(|i| i as f64 * 0.05));
    let signal = k.map(|x| (4. * x).sin());
    for t in [
        FeffFitTransform {
            rmin: 8.,
            rmax: 12.,
            ..base.clone()
        },
        FeffFitTransform {
            rwindow: FTWindow::KaiserBessel,
            ..base.clone()
        },
        FeffFitTransform {
            dk: 0.,
            ..base.clone()
        },
        base.clone(),
    ] {
        let x = apply_kweight_transform(&k, &signal, &t, 2.).unwrap();
        println!(
            concat!(
                "R {}..{}, {:?}, dk {}, last selected {:.5}, ",
                "{} scalar entries, N_ind {:.3}, max windowed magnitude {:.6}"
            ),
            t.rmin, t.rmax, t.rwindow, t.dk,
            x.r_space.r[*x.r_space.mask_indices.last().unwrap()],
            x.residual_len(FitSpace::R),
            compute_n_idp(&t),
            x.r_space.chir.iter().map(|z| z.norm()).fold(0., f64::max)
        );
    }
    let t = FeffFitTransform {
        kmin: 11.,
        ..base.clone()
    };
    println!(
        "narrow interval accepted = {}, panic = {}",
        validate_transform(&t).is_ok(),
        std::panic::catch_unwind(|| apply_kweight_transform(&k, &signal, &t, 2.)).is_err()
    );
    // Fit the Cu path to its own synthetic signal with a dimensionless
    // amplitude of 0.9, and inspect a separate expression of that amplitude.
    let path = feffpath(
        "crates/rexafs/tests/testfiles/feffcu01.dat",
        FeffFlavor::Feff85L,
    )
    .unwrap()
    .set_s02("amp");
    let mut truth = FitVariables::new();
    truth.insert("amp", FitVariable::new(0.9, false));
    let synthetic = ff2chi(std::slice::from_ref(&path), &truth, &k).unwrap();
    let fit = FeffFit::new()
        .data(&k, &synthetic.chi)
        .add_path(path)
        .set_init("amp", 0.8)
        .var_expr("twice", "2*amp")
        .krange(2., 12.)
        .fit()
        .unwrap();
    println!(
        "amp {}, twice stored {}, resolved {}",
        fit.variables.get("amp").unwrap().value,
        fit.variables.get("twice").unwrap().value,
        fit.variables.resolve_values().unwrap()["twice"]
    );
    let mut a = io::load_spectrum_QAS_trans("crates/rexafs/tests/testfiles/Ru_QAS.dat").unwrap();
    a.calc_background().unwrap();
    let mut b = XASSpectrum::from_arrays(&[10., 11., 12.], &[0., 1., 0.]).unwrap();
    b.set_normalization_method(a.normalization.clone()).unwrap();
    b.set_background_method(a.background.clone()).unwrap();
    println!(
        "B has 3 samples, copied norm length {:?}, chi length {:?}, FFT succeeded = {}",
        b.norm().map(|x| x.len()),
        b.chi().map(|x| x.len()),
        b.fft().is_ok()
    );
}
```

The probe printed the following results. The panic hook output is omitted.

```text
input step 0.025, configured Some(0.05), peak R = 1.99418 A
input step 0.025, configured Some(0.025), peak R = 3.98835 A
R 8..12, Hanning, dk 4, last selected 9.97088, 130 scalar entries, N_ind 26.465, max windowed magnitude 0.043033
R 1..3, KaiserBessel, dk 4, last selected 2.97592, 130 scalar entries, N_ind 13.732, max windowed magnitude 0.000000
R 1..3, Hanning, dk 0, last selected 2.97592, 130 scalar entries, N_ind 13.732, max windowed magnitude 0.000000
R 1..3, Hanning, dk 4, last selected 2.97592, 130 scalar entries, N_ind 13.732, max windowed magnitude 80.046023
narrow interval accepted = true, panic = true
amp 0.8999999999999924, twice stored 0, resolved 1.7999999999999847
B has 3 samples, copied norm length Some(645), chi length Some(315), FFT succeeded = true
```

### Grid origin

Use this second example in place of the first and run the same command.
The synthetic sine represents R = 2 Å with no phase shift. The two grids
have identical data throughout the 4–10 Å⁻¹ interval and the tapers extending
1 Å⁻¹ to either side. The three sampled window weights are dimensionless.
The peak magnitude uses weight 2 and has units of Å⁻³.

```rust
use nalgebra::DVector;
use rexafs::prelude::*;
use rexafs::xafs::fitting::transform::*;
fn main() {
    // Retain the whole taper from 3 to 11 on both grids.
    let t = FeffFitTransform {
        kmin: 4.,
        kmax: 10.,
        dk: 2.,
        window: FTWindow::Hanning,
        ..Default::default()
    };
    for first in [0, 40] {
        let k = DVector::from_iterator(321 - first, (first..321).map(|i| i as f64 * 0.05));
        let signal = k.map(|x| (4. * x).sin());
        let x = apply_kweight_transform(&k, &signal, &t, 2.).unwrap();
        let w = &x.r_space.kwin;
        println!(
            "first {}, window at 4, 7 and 10 = {:.6}, {:.6}, {:.6}, max magnitude {:.6}",
            k[0],
            w[80 - first],
            w[140 - first],
            w[200 - first],
            x.r_space.chir_mag.max()
        );
    }
}
```

```text
first 0, window at 4, 7 and 10 = 0.500000, 1.000000, 0.500000, max magnitude 88.328745
first 2, window at 4, 7 and 10 = 0.000000, 1.000000, 1.000000, max magnitude 142.439034
```

## Desktop state

Append this test module to the end of
[journal.rs](../../../crates/rexafs-gui/src/app/shell/journal.rs) in the disposable copy.
Run `cargo test --locked -p rexafs-gui --bin rexafs audit_probes -- --nocapture`.
It simulates publication by inserting another group with the same durable
identity. Removal, restoration, journal recording and saving use the real code.
The intended assertions fail on the audited revision. The save call rejects
duplicate identifiers before the reopen step.

```rust
#[cfg(test)]
mod audit_probes {
    use super::*;
    #[test]
    fn audit_live_restoration() {
        let registry = GroupRegistry::default();
        let mut state = GroupState::default();
        let id = GroupId::new_result();
        let mut derived = vec![DerivedSpectrum {
            id: 1,
            group_id: Some(id.clone()),
            label: "Live average".into(),
            ..Default::default()
        }];
        registry.replace_derived(&derived);
        let s = RemovalSnapshot::take(
            BTreeSet::from([id.clone()]),
            &registry,
            &mut derived,
            &mut state,
            crate::app::group_rows::InteractionIds::capture([None; 3], |_| None),
        );
        // Simulate the new-group branch of publish_live_averages with a new revision.
        derived.push(DerivedSpectrum {
            id: 2,
            group_id: Some(id),
            label: "Newer Live average".into(),
            ..Default::default()
        });
        registry.replace_derived(&derived);
        s.restore(&registry, &mut derived, &mut state);
        let project = crate::project::ProjectFile {
            derived,
            ..Default::default()
        };
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("example.rxs");
        crate::project::save_with_storage(&path, &project, crate::project::DataStorage::Paths)
            .unwrap();
        println!("Saved {} groups", project.derived.len());
        if let Err(e) = crate::project::load_with_cache_root(&path, || Ok(tmp.path().join("cache")))
        {
            panic!("Reopen failed: {e}");
        }
    }
    #[test]
    fn audit_journal() {
        let mut j = JournalState::default();
        let mut a = PipelineParams::default();
        let mut b = a.clone();
        b.rbkg = Some(1.2);
        j.record_param_edit(
            None,
            Some(ParamKey::Rbkg),
            a.clone(),
            b.clone(),
            "first".into(),
        );
        j.record("fit", None);
        a.rbkg = Some(1.3);
        j.record_param_edit(None, Some(ParamKey::Rbkg), b, a, "second".into());
        assert_eq!(
            j.entries
                .iter()
                .map(|e| e.text.as_str())
                .collect::<Vec<_>>(),
            vec!["first", "fit", "second"]
        );
    }
}
```

For the weight check, edit the existing
[Cu series round-trip test](../../../crates/rexafs-gui/src/series_fits.rs#L299)
in the disposable copy. Make `inputs` mutable and set the following values
immediately before `SeriesFitRun::new`.

```rust
inputs[0].settings.fft_kweight = Some(1.);
inputs[2].settings.fft_kweight = Some(3.);
assert!(model.ranges.follow_transform);
```

After `run.finish(false)`, compare each retained result with its requested
weight. Run `cargo test --locked -p rexafs-gui --bin rexafs cu_series_retains -- --nocapture`.
The original test compares equivalent frames. Remove its equal-R-factor
assertion when using intentionally different weights in a regression test.

```rust
for i in [0, 2] {
    let r = read(&run.rows[i]).unwrap();
    println!("Frame {i} requested {:?} and fitted {}",
        r.settings.fft_kweight, r.result.kweight);
}
println!("Default settings occupy {} JSON bytes",
    serde_json::to_vec(&PipelineParams::default()).unwrap().len());
```

## JavaScript and WebAssembly

Use a fresh build of [the Node package](../../../js-rexafs/README.md).
Run each block as a separate module in the repository root with
`node --expose-gc probe.mjs`. The first uses the same Ru fixture and
transmission conversion as the [processing test](../../../js-rexafs/test/processing.test.mjs).
The first column is energy in eV. The next two are incident and transmitted
intensities in matching units. Their log ratio gives dimensionless absorption.
Window settings are in inverse angstroms. The last case triggers a Wasm trap.

```js
import { Spectrum, XrayFFTF } from "./js-rexafs/node.js";
import { readFileSync } from "node:fs";
const rows = readFileSync("crates/rexafs/tests/testfiles/Ru_QAS.dat", "utf8")
  .split(/\r?\n/)
  .filter((l) => l.trim() && !l.trim().startsWith("#"))
  .map((l) => l.trim().split(/\s+/).map(Number));
const x = Float64Array.from(rows, (r) => r[0]),
  y = Float64Array.from(rows, (r) => Math.log(r[1] / r[2]));
for (const args of [{ dk: 1 }, { dk: 0 }, { kmin: 15.5, kmax: 16, dk: 2 }]) {
  try {
    const s = new Spectrum(x, y).set_fft(new XrayFFTF(args)).fft();
    console.log(args, Math.max(...s.kwin()), Math.max(...s.chir_mag()));
    s.free();
  } catch (e) {
    console.log(args, String(e));
  }
}
```

The second block isolates the snapshot getter after parsing. It constructs
100,000 synthetic rows, each with an increasing axis and seven numeric channels.
It measures elapsed milliseconds and changes in JavaScript heap and resident
memory in bytes. These before-and-after samples cannot determine peak memory.

```js
import { read_measurement } from "./js-rexafs/node.js";
const bytes = new TextEncoder().encode(
  Array.from({ length: 100000 }, (_, i) =>
    [
      7000 + i,
      ...Array.from({ length: 7 }, (_, j) => ((i + 1) / (j + 2)).toFixed(3)),
    ].join(" "),
  ).join("\n"),
);
const m = read_measurement(bytes);
global.gc();
const before = process.memoryUsage();
const start = performance.now();
const doc = m.document;
const elapsed = performance.now() - start;
const after = process.memoryUsage();
console.log(
  JSON.stringify({
    bytes: bytes.length,
    columns: doc.scans[0].columns.length,
    rows: doc.scans[0].columns[0].values.length,
    ms: elapsed,
    heapDelta: after.heapUsed - before.heapUsed,
    rssDelta: after.rss - before.rss,
  }),
);
m.free();
```

Three independent Node processes produced these measurements.

```jsonl
{"bytes":7215177,"columns":8,"rows":100000,"ms":131.62766699999997,"heapDelta":6576768,"rssDelta":15695872}
{"bytes":7215177,"columns":8,"rows":100000,"ms":80.23562500000003,"heapDelta":6576768,"rssDelta":13615104}
{"bytes":7215177,"columns":8,"rows":100000,"ms":63.392832999999996,"heapDelta":6576768,"rssDelta":15024128}
```

## Comparison memory

Append the following test to [app.rs](../../../crates/rexafs-gui/src/app.rs)
in the disposable desktop copy. Build with
`CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --locked -p rexafs-gui --bin rexafs --no-run`.
Use the executable printed by Cargo for each of these two macOS commands.

```sh
AUDIT_N=1 /usr/bin/time -l "$test_binary" audit_overlay --nocapture
AUDIT_N=1152 /usr/bin/time -l "$test_binary" audit_overlay --nocapture
```

The probe gives independent indices to copies of the same 517-sample
[Cu input](../../../crates/rexafs/tests/fixtures/analysis/cu-mixtures/standards/cufoil_abs.xdi).
This isolates the worker batch and cache insertion behavior. It omits native
rendering, diagnostics and catalog lookup. The constant fingerprint is safe
for this probe because the index differs for each processed entry.

```rust
#[cfg(test)]
#[test]
fn audit_overlay() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../rexafs/tests/fixtures/analysis/cu-mixtures/standards/cufoil_abs.xdi");
    let n: usize = std::env::var("AUDIT_N").unwrap().parse().unwrap();
    let missing: Vec<_> = (0..n)
        .map(|ix| CompareLoad {
            ix,
            fingerprint: 1,
            source: Ok(path.clone()),
            params: Default::default(),
        })
        .collect();
    let results = missing
        .par_iter()
        .map(CompareLoad::process)
        .collect::<Vec<_>>();
    let mut cache = LruCache::new(NonZeroUsize::new(PROCESSED_CACHE_CAPACITY).unwrap());
    let mut raw_cache = LruCache::new(NonZeroUsize::new(RAW_CACHE_CAPACITY).unwrap());
    for (ix, fingerprint, result) in results {
        let (sp, raw) = result.unwrap();
        if let Some(raw) = raw {
            raw_cache.put((ix, 1), raw);
        }
        cache.put((ix, fingerprint), Arc::new(sp));
    }
    println!(
        "Processed {n}, retained {} processed and {} raw, first retained = {}",
        cache.len(),
        raw_cache.len(),
        cache.contains(&(0, 1))
    );
}
```

| Requested | Processed cache | Raw cache | First entry retained | Maximum resident bytes |
| ---: | ---: | ---: | --- | ---: |
| 1 | 1 | 1 | Yes | 29,016,064 |
| 1,152 | 1,024 | 256 | No | 191,561,728 |

## Idle Live lookups

In a disposable copy of [the Live tests](../../../crates/rexafs-gui/src/live/tests.rs#L738),
duplicate the setup of `cu_exafs_outputs_freeze_paths_recover_and_embed_without_refitting`
through the first `assert_eq!(rows.len(), 1)`. Name the test `audit_idle_indexes`
and set `config.merge = LiveMerge::Individual`. Finish the new function with
the following block. Run `cargo test --locked -p rexafs-gui --bin rexafs audit_idle_indexes -- --nocapture`.
The new ledger identities and index files are synthetic. The test deliberately
reuses the same source and artifact to isolate the index-hit path. It does
not read the fit artifacts or test physical data acquisition.

```rust
    // Exercise the existing-index path only. Synthetic rows refer to the
    // same raw data. This measures lookup and decoding, not numerical work.
    let template = engine.store.records().unwrap().remove(0);
    for n in [1, 100, 500] {
        let first = engine.store.records().unwrap().len();
        for i in first..n {
            let mut rec = template.clone();
            rec.key = format!("copy-{i}");
            rec.source = folder.join(format!("copy-{i}.xdi"));
            let group = &mut rec.frames[0].group;
            let id = GroupId::new_result();
            group.group_id = Some(id.clone());
            let mut row = rows[0].clone();
            row.key =
                digest(&serde_json::to_vec(&(&engine.store.config.id, &id, &row.source)).unwrap());
            row.group = id;
            std::fs::write(
                engine
                    .store
                    .directory
                    .join(format!("exafs-{}.json", row.key)),
                serde_json::to_vec(&row).unwrap(),
            )
            .unwrap();
            engine.store.commit(&rec).unwrap();
        }
        let start = Instant::now();
        let mut seen = 0;
        for _ in 0..10 {
            seen += build_exafs(&engine.store, &[], true, &cancel)
                .unwrap()
                .len();
        }
        println!(
            "{n} historical rows, {seen} rows returned over ten idle calls, {:?} total",
            start.elapsed()
        );
        assert_eq!(seen, n * 10);
    }
}
```

| Indexed rows | Returned across ten calls | Total elapsed time |
| ---: | ---: | ---: |
| 1 | 10 | 1.50 ms |
| 100 | 1,000 | 119.98 ms |
| 500 | 5,000 | 627.19 ms |

## Python source package

The [release command](../../../.github/workflows/release-build.yml#L220)
with maturin 1.17.1 failed when it tried to read the local citationberg
manifest inside the staged archive. In a disposable copy, including
`vendor/citationberg/**/*` alone advanced to a locked dependency validation
failure. The following experiment passed locally.

1. Stage the root manifests, licenses, Python package, core crate and local
   citationberg tree. Retain the full repository separately.
2. Set the staged workspace members to `crates/rexafs` and `py-rexafs`.
   Keep the citationberg path patch and leave desktop-only GPUI and sum_tree
   patches out of the staged manifest. Do not change the application workspace.
3. In the staged maturin include list, replace the sum_tree entries with
   `{ path = "vendor/citationberg/**/*", format = "sdist" }`. Keep the licenses.
4. Starting from a copy of the repository lockfile, run
   `cargo metadata --offline --format-version 1` to resolve the staged scope.
   Review the resulting dependency changes before using a release build.
5. Run `maturin sdist --manifest-path py-rexafs/Cargo.toml --out dist`.
   Verify with `python scripts/check-python-sdist.py dist/*.tar.gz --require-abi3`
   using the repository's checker. Unpack in a separate directory and run
   `maturin build --locked --offline` there with the local Cargo cache.

This is a packaging diagnosis. Both the ordinary workspace wheel and
the wheel built from this diagnostic archive passed 38 Python tests and
41 subtests in isolated environments. The Pyright check ran against the
ordinary workspace wheel.
