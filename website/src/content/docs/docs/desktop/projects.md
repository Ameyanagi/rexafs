---
title: "Projects, sharing and recovery"
description: "Save portable inputs and recover the previous project save."
audience: user
---

Use **Save project** and **Open project** for `.rxs` files. Format 1 is the first
released project format; unreleased codename formats have no compatibility
loader or file association. `.rxs` is the only project suffix.

Projects store processing settings, overrides, derived spectra, fit models/history,
joint assignments and publication settings, including figure sizes and captions.
Materials Project credentials remain in machine-local settings.

Save explicitly. `.rxs.bak` contains the previous completed save, not later
edits. Opening a project resets undo/redo and the action journal; export an
analysis folder before closing to retain the journal. Saved derived-operation
provenance, fit history and completed Assistant conversations have separate
retention rules.

**From 0.2.15:** macOS Dock activation focuses or recreates the analysis window.
Opening an `.rxs` file from Finder uses the ordinary project loader and prompts
to save unsaved work before replacing it. See the
[native open handling](https://github.com/Ameyanagi/rexafs/blob/v0.2.15/crates/rexafs-gui/src/main.rs).

## Raw data: paths or embedded originals

Choose **Save project**, then **Include source files** or **Link source files**.
The selected mode is recorded in the project and also applies to
**Publish report…**. Since 0.2.15, each Save project dialog starts with
**Include source files** selected, even after opening a linked project.
Choose links explicitly when needed. See the
[save dialog](https://github.com/Ameyanagi/rexafs/blob/v0.2.15/crates/rexafs-gui/src/app/shell/chrome.rs).

| Mode | Contents | Moving or sharing |
|---|---|---|
| **Include source files** (`Embedded`) | Losslessly compressed original spectra and referenced FEFF inputs | Reopen the `.rxs` file without its original input files |
| **Link source files** (`Paths`) | References to the original spectra and an embedded copy of the available FEFF calculation | Move the project and source folders together, preserving their relative layout |

Since [0.2.17](https://github.com/Ameyanagi/rexafs/blob/v0.2.17/crates/rexafs-gui/src/project/storage.rs),
**Link source files** keeps the spectra linked but includes
the available FEFF path files, `feff.inp`, crystal record and engine record.
These calculation files normally live in `~/.rexafs/feff`. When you reopen a
project, rexafs uses the original calculation folder if its files are unchanged.
If any file is missing or changed, rexafs restores the whole calculation from
the embedded copy.

**Sharing with an older release?** rexafs 0.2.16 and earlier cannot open a
linked project that contains embedded files. Keep a separate copy before
using an older application. If a project predates this change and its FEFF
files are missing, see [Recover a missing calculation](/docs/desktop/structures/#recover-a-missing-calculation).

If you work with [gradient fits](/docs/desktop/rmc/#try-a-gradient-fit),
keep a copy before saving in 0.3.0. Version 0.2.18 can reject the extra
path and energy fields in a new fit report. Opening an older project in
0.3.0 preserves its saved path settings.

Relative paths resolve against the **project's directory**. For example,
`run.rxs` beside a `data` folder stores `data/cu.xmu`; a project inside `projects`
stores `../data/cu.xmu`. Save As recalculates references to the same files.
Different Windows drives require absolute paths. The save dialog starts in the
project's directory, or the source folder for a new project.

Embedded mode includes the imported spectrum folder, standalone sources, override
and joint-fit inputs, current/historical FEFF references, and available
`feff.inp`, `crystal.json` and `engine.txt` metadata. It waits for catalog scanning
and fails if a required source is missing or unreadable. Original bytes,
including comments, line endings and non-text bytes, survive unchanged.
Identical files share one compressed payload. Extraction checks byte counts and
SHA-256 hashes and writes only inside the private rexafs cache.

You can save a linked project when a source file is missing. That file has
no saved size or checksum. A linked spectrum that is present at save time
gets a checksum, but rexafs reads its current contents when you reopen the
project. It does not compare the spectrum with its saved checksum. The
[project loader](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/crates/rexafs-gui/src/project/storage.rs)
checks the embedded files during extraction.

Switching from **Include source files** to **Link source files** can leave
links to spectra extracted into the private cache. Use **Include source files**
to keep a portable snapshot.

Processed spectra are recomputed on reopening. Derived spectra retain full
energy and μ arrays in both modes. Historical fit statistics, models, result
curves and exact transform settings (k/R windows, window families and taper
widths) are saved, so **Publish** can export a reopened project's fits without
a refit. **From 0.2.15:** the fit displayed when you saved reopens in
**Fit → Results**, including a result that already needed an update. Its saved
**Needs update** warning remains visible; previously current results are checked
against the restored spectrum, processing settings and model. Retained fit curves
can be viewed and published even when original source files are missing.
See the [project result fields](https://github.com/Ameyanagi/rexafs/blob/v0.2.15/crates/rexafs-gui/src/project.rs)
and [project restoration](https://github.com/Ameyanagi/rexafs/blob/v0.2.15/crates/rexafs-gui/src/app.rs).
Projects saved by older releases still open; their fits keep statistics and
models, and their curves return after a refit.
Embedded mode excludes unrelated workspace files and executables/backends.
[**Publish report…**](/docs/desktop/publication/#analysis-folder-contents)
adds processed arrays, available fit arrays and captioned figures/tables beside
`project.rxs`.

<a id="merge-saved-spectra-unreleased"></a>

## Merge saved spectra

From 0.2.15, mark at least two compatible saved groups and choose **Merge**. Groups whose
arrays are stored in the project use recorded measurement-channel evidence to
distinguish sample and reference spectra. Merging these groups does not require
their original source path when that evidence is sufficient. Missing or
ambiguous channel evidence is reported, and the usual quantity, edge and
energy-overlap checks still apply. See the
[merge implementation](https://github.com/Ameyanagi/rexafs/blob/v0.2.15/crates/rexafs-gui/src/app/merge.rs).

To use the new merged group as an alignment standard immediately, select the
spectrum to align, choose **Align current → Choose standard**, and select the
merged result. Review the preview and choose **Apply offset** without reopening
the project. See the
[alignment controls](https://github.com/Ameyanagi/rexafs/blob/v0.2.15/crates/rexafs-gui/src/app/shell/tools.rs).

## File information and limits

Projects record software/format versions, source references, timestamps and
checksums. Comment-header previews are bounded; embedded payloads retain the
complete original bytes. Limits are 512 MiB per project file and 1 GiB for
expanded inputs. Missing/corrupt embedded payloads and unsafe archive paths
produce errors.

In 0.3.0, each Series measurement or fit run stores identical processing
settings once. Live and series fits also share identical copies of the frozen
FEFF scattering files in both storage modes. Each model keeps its own file
names, labels and expressions. Opening a project verifies the frozen bytes
against their saved checksums. Projects with a separate copy
of the settings and files in every record still open.

## Compatibility from the first release onward

- Application and project-format versions are independent. Optional additions can
  retain format 1 only if their interpretation stays compatible. Existing defaults
  are part of the format contract.
- Loading never rewrites the source. Saved values, bounds, expressions, derived
  arrays and assignments must survive load/save/reopen. Unknown top-level metadata
  is retained; undocumented nested extension fields are outside this contract.
- Future formats are rejected with an actionable error, and cannot be overwritten.
  Incompatible formats require explicit migration. Failed loading leaves the
  session intact. Missing versions, missing headers and malformed input are errors.

Backward compatibility means **new releases read projects from earlier released
versions**. An older executable cannot be guaranteed to retain later features
when saving a newer file. Keep the original/backup when switching versions.

<a id="unsaved-work-unreleased"></a>

## Unsaved work

A dot after the project name marks work that the project file does not contain.
Settings, imported files, fits and other retained results count, including results
that a background calculation adds. The current selection and marks do not count,
although a save records them. The comparison runs shortly after a change, so the
dot can take a moment to appear or, after **Undo**, to clear.

Before you close the window, quit the app, open another project or open a
measurement recovery copy, rexafs checks the current project for unsaved
changes. If there are any, you can choose how to proceed.

- **Save…** asks for a location, writes the project and then continues. Cancelling
  the location or a failed save keeps the analysis open.
- **Discard** continues without saving.
- **Cancel** keeps working.

The question also names running calculations, because continuing stops them.
If only calculations are pending, choose **Stop and continue** or **Cancel**.
A save contains what was complete when you chose the location. If more results
arrive during the write, the status says that newer changes are not saved yet.

An operating-system shutdown, a forced quit or **Quit** from the macOS Dock can
end rexafs without this question. Save before using them.

## Safe saving and recovery

The project is validated before the destination changes, then written to a
temporary file, flushed and renamed in the same directory. Failed writes, syncs
and renames leave the previous project intact. `project.rxs.bak` retains the
exact bytes of the immediately preceding save.

To recover, copy `project.rxs.bak` to `recovered.rxs` and open the copy. This
backup is on the same disk; keep separate archival copies of valuable experiments.



[![Full save-project dialog with embedded source files selected](/screenshots/0.2.11/save-project.jpg)](/screenshots/0.2.11/save-project.jpg)

*Saving embedded sources. Full window, rexafs 0.2.11 on macOS; select to enlarge.*
