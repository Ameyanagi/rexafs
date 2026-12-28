# Projects, portability and recovery

**`.rxs` is the only project suffix.** Format 1 is the first release format.
Unreleased codename formats have no compatibility loader or file association.
Use **Save project** and **Open project** in the desktop app.

Projects store processing settings, overrides, derived spectra, fit models/history,
joint assignments and publication settings, including figure sizes and captions.
Materials Project credentials remain in machine-local settings.

Version 0.3.0 keeps format 1. [Gradient fits](rmc-gradient.md) saved in
0.2.18 keep their single-scattering derivatives. A new fit can store the
path selection, energy shifts and full checks. The
[0.2.18 reader](https://github.com/Ameyanagi/rexafs/blob/v0.2.18/crates/rexafs/src/xafs/rmc/session/gradient.rs)
rejects unknown fields in a gradient report. Use **Save As** to keep a
separate copy if you plan to reopen the original with 0.2.18.

Saving is explicit; `.rxs.bak` contains the previous completed save, not edits
made since then. The session's undo/redo stack and action journal are reset on
project open. Export an analysis folder before closing if you need its journal
in the analysis record. Saved derived-operation provenance, fit history and
completed Assistant conversations are separate project records and remain
available according to their own retention rules.

<a id="unsaved-work-unreleased"></a>

### Unsaved work (since 0.2.18)

A dot after the project name marks work that the project file does not contain.
Settings, imported files, fits and other retained results count, including results
that a background calculation adds. The current selection and marks do not count,
although a save records them. The comparison runs shortly after a change, so the
dot can take a moment to appear or, after **Undo**, to clear.

Closing the window, quitting, opening another project and opening a measurement
recovery copy first compare the exact current state. If something would be lost,
rexafs offers these choices:

- **Save…** asks for a location, writes the project and then continues. Cancelling
  the location or a failed save keeps the analysis open.
- **Discard** continues without saving.
- **Cancel** keeps working.

The question also names running calculations, because continuing stops them. A
save contains what was complete when you chose the location. If more results
arrive during the write, the status says that newer changes are not saved yet.

An operating-system shutdown, a forced quit or **Quit** from the macOS Dock can
end rexafs without this question. Save before using them.

The comparison is implemented by [`ProjectFile::revision`](../crates/rexafs-gui/src/project/revision.rs)
and the choices by the [unsaved-work module](../crates/rexafs-gui/src/app/shell/unsaved.rs).

**From 0.2.15:** on macOS, clicking the Dock icon focuses the analysis window or
creates a window after the previous one has closed. Opening an `.rxs` file from
Finder uses the same project loader and unsaved-changes prompt as **Open project**.
Native open events are handled by
[`open_main_window`](../crates/rexafs-gui/src/main.rs) and
[`open_paths_from_desktop`](../crates/rexafs-gui/src/app.rs).

## Raw data: paths or embedded originals

Choose **Save project**, then **Include source files** or **Link source files**.
The selected storage mode is recorded in the project and also applies to
**Export analysis folder**. **From 0.2.15:** each Save project dialog starts with
**Include source files** selected, including after opening a linked project;
choose links explicitly when you want them. See
[`save_project`](../crates/rexafs-gui/src/app/shell/chrome.rs).

| Mode | Contents | Moving or sharing |
|---|---|---|
| **Include source files** (`Embedded`) | Losslessly compressed original spectra and referenced FEFF inputs | Reopen the `.rxs` file without its original input files |
| **Link source files** (`Paths`) | Source references and metadata for spectra; the FEFF calculation is embedded (since 0.2.17) | Move the project and source folders together, preserving their relative layout |

Since 0.2.17, a linked project also embeds its FEFF calculation, including the path
files, `feff.inp`, the crystal record and the engine name. These files are
generated in rexafs's own workspace (`~/.rexafs/feff`) rather than kept beside
your data, so they would otherwise be lost when that folder is cleaned or the
project moves to another computer. On opening, FEFF files still at their
recorded location with unchanged contents are used; a calculation folder with
any file missing or changed is restored from the embedded copy. rexafs 0.2.16
and older reject a linked project that contains embedded data, so they cannot
open linked projects saved this way.

Relative paths resolve against the **directory containing the project**, never the
process working directory. For example, `run.rxs` beside a `data` folder stores
`data/cu.xmu`; a project inside `projects` stores `../data/cu.xmu`. Save As
recalculates references to the same files. Different Windows drives require
absolute paths. The save dialog starts in the current project's directory, or
the source folder for a new project.

Embedded mode includes the imported spectrum folder, standalone sources, override
and joint-fit inputs, referenced current/historical FEFF paths, and available
`feff.inp`, `crystal.json` and `engine.txt` workspace metadata. It waits for
catalog scanning and fails explicitly if a required source is missing or unreadable.
Original bytes, including comments, line endings and non-text bytes, survive
unchanged. Identical files share one compressed payload. Extraction checks byte
counts and SHA-256 hashes and writes only inside the private rexafs cache.

Paths mode permits recording unavailable sources so settings can still be saved;
unavailable entries lack size/checksum metadata. Linked files can change independently.
Their recorded hashes identify the bytes present at save time. Use embedded mode
for a portable input snapshot. Switching an opened embedded project to paths
references its currently extracted cache files; keep embedded mode for sharing it.

Opening a paths project restores its references without comparing today's linked
bytes against those hashes. Processing therefore reads the currently available
source content, which can differ from the content present at save time. Embedded
mode checks its stored payload hashes during extraction. See the [project
loader](https://github.com/Ameyanagi/rexafs/blob/v0.2.4/crates/rexafs-gui/src/project/storage.rs#L547).

Processed spectra are recomputed when reopening. Derived spectra created inside
the app retain full energy and μ arrays in both modes. Historical fit statistics
and models remain saved. Each history fit also saves its result arrays (measured
and modeled χ(k), k window, R-space transforms, path contributions) under
`fit_results`, and the exact Fourier-transform settings it used — k/R windows,
window families, taper widths `dk`/`dr`, FFT length and k step — under its
`transforms` list, so a reopened project can publish its fits without a refit.
**From 0.2.15:** the fit displayed at save time (`current_fit`) reopens directly
in **Fit → Results**, including a fit that already needed an update. Its retained
curves are also available to Publish without reading the original source files.
The saved **Needs update** state is preserved. A previously current fit remains
up to date when the reloaded spectrum has the same group, label and processing
settings as when it was fitted (each entry records the group id and a
processing fingerprint) and the model is unchanged; otherwise it is marked as
needing an update. The fingerprint is a hash computed by the app; a different
rexafs build may compute it differently, which only marks the fit as needing
an update. See the [saved result fields](../crates/rexafs-gui/src/project.rs) and
[`apply_project`](../crates/rexafs-gui/src/app.rs).
Projects saved by releases before this change open unchanged: their fits keep
statistics and models, but their curves return only after a refit, and their
taper was the core default (Kaiser–Bessel k window, `dk` = 4 Å⁻¹; Hanning R
window, `dr` = 0 Å). A result containing NaN or infinity, which JSON cannot
store, is saved without its arrays. Embedded mode does not include unrelated
workspace files or a saved executable/backend. **Export analysis folder** adds
processed arrays, available fit arrays and captioned figures/tables beside `project.rxs`.

## Merge saved spectra

Mark at least two compatible groups and choose **Merge**. Spectra whose full
arrays are stored in the project use their recorded measurement channel to
distinguish sample absorption from reference absorption. They can merge without
an available original source path when the retained arrays and channel evidence
are sufficient. Missing or ambiguous channel evidence is reported rather than
assuming a sample channel. Existing quantity, edge and energy-overlap checks
still apply. See the [merge implementation](../crates/rexafs-gui/src/app/merge.rs).

To align against the merged result in the same session, select the spectrum to
align, choose **Align current → Choose standard**, and select the new merged
group. Review the preview, then choose **Apply offset**; reopening the project is
unnecessary. See the [alignment controls](../crates/rexafs-gui/src/app/shell/tools.rs).

## Metadata header and compact storage

The file is compact UTF-8 JSON beginning with a `header` object. It records:

- `format: "rxs"`, `format_version: 1`, writer name and software version;
- UTC creation/save timestamps, storage mode and `path_base: "project_directory"`;
- source paths, byte counts, SHA-256 hashes and available modification times;
- original leading comment lines, including acquisition metadata already present.

Comment previews are bounded to the first 32 KiB of each source, with
`header_truncated` when a longer comment header is cut off. Embedded payloads
preserve the entire file. Linked projects record metadata for active, overridden,
joint and historical inputs; the folder reference represents the remaining catalog
without duplicating a potentially huge filename list.

The `embedded` object maps SHA-256 hashes to base64-encoded gzip payloads. Header
entries map original references to safe internal archive paths. Limits are
512 MiB per project file and 1 GiB of expanded inputs. Unsafe archive paths,
missing payloads and integrity failures are errors.

Redundant defaults and formatting whitespace are omitted. Numbers are never rounded
or quantized; double-precision values round-trip exactly. Captions, expressions,
arrays and top-level extension metadata remain intact. Before writing, rexafs
reconstructs the compact document and compares its full serialized state against
the original. A mismatch prevents replacement. Savings depend on content.

## Compatibility from the first release onward

- Application and project-format versions are independent. Optional additions can
  retain format 1 only if their interpretation stays compatible. Existing defaults
  are part of the format contract.
- Loading never rewrites the source. Saved values, bounds, expressions, derived
  arrays and assignments must survive load/save/reopen. Unknown top-level metadata
  is retained; undocumented nested extension fields are outside this contract.
- Future formats are rejected with an actionable error; failed loading leaves the
  session intact. Saving over a future-format file is refused. Missing versions,
  missing headers and malformed input are errors.
- Incompatible changes require a new format number, explicit migration from every
  previously released format, retained fixtures and tests. Never silently change
  the meaning of a field, enum value or default.

Backward compatibility means **new releases read projects from earlier released
versions**. An older executable cannot be guaranteed to retain later features
when saving a newer file. Keep the original/backup when switching versions.

## Safe saving and recovery

The complete project is prepared and validated before the destination changes.
A temporary file in the same directory is written, flushed and renamed into place.
Failed writes, syncs and renames leave the previous project intact. Replacing a
project first retains its exact previous bytes in `project.rxs.bak`; only the
immediately preceding save is retained.

To recover, copy `project.rxs.bak` to `recovered.rxs` and open the copy. This
backup is on the same disk; keep separate archival copies of valuable experiments.

## Every-release regression record

The [fixture collection](../crates/rexafs-gui/tests/fixtures/projects/README.md)
starts with release 0.1.0. Each release must add small representative **linked and
embedded** projects, checksums and release entries. Keep every previously released
sample. Tests discover the full manifest.

```bash
python scripts/check-compatibility-fixtures.py
cargo test --locked --release -p rexafs-gui --no-default-features --features refeff-runner
```

Tests cover fixture load/save/reopen, relocation, Save As, original-byte recovery
without source files, repeat embedded saves, FEFF preservation, identical processing
results, metadata, backups and injected failures. Negative tests cover future
formats, corrupt payloads and unsafe paths. Exact-float tests include signed zero,
subnormals, extremes and deterministic finite double samples.
A retained defaults snapshot also catches changes to the meaning of omitted
format-1 fields; a load/save round trip alone would not detect those changes.

GitHub `release-build.yml` requires a fixture pair for the coordinated version,
verifies retained hashes and runs desktop tests on each release platform. Publication,
credential and stale FEFF job tests remain in that suite. Rust numerical references
and installed Python/JavaScript API tests are additional gates. Add a small reproducer
when format or scientific behavior changes; do not replace old references simply
to accept changed results.
