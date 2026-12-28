---
title: "Updates and offline use"
description: "Keep analyses portable and install rexafs without a live connection."
audience: user
---

This guide describes **rexafs 0.3.0**.

## Saved projects and RMC fits

Keep a copy of your project and its original desktop installer before
upgrading. Version 0.3.0 reads gradient fits saved in 0.2.18 and keeps
their single-scattering derivatives. For a new [gradient fit](/docs/desktop/rmc/#try-a-gradient-fit),
the desktop uses single and double scattering to propose moves and
refines the energy shift by default. Use **Save As** to keep a separate
copy if you might need to return to 0.2.18. The older reader can reject
the new fit report fields.

The 0.3.0 desktop uses [ReFEFF 0.6.0](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/Cargo.toml#L71).
You can inspect and export an older reverse Monte Carlo (RMC) fit in
**Results**. To resume a run made with an older engine or use **Refine best…**,
open it in the original desktop build.

To start again with 0.6.0, export the old result or save a separate project
copy first. **Preview new fit** recalculates the original starting structure
with the saved inputs. A successful preview replaces the active result and
starts at zero attempts. See [opening an older checkpoint](https://github.com/Ameyanagi/rexafs/blob/v0.3.0/doc/rmc-desktop-workflow.md#opening-an-older-checkpoint).

Since 0.2.17, [linked projects](/docs/desktop/projects/) can include embedded
FEFF calculation files. Version 0.2.16 and earlier cannot open linked
projects containing those files.

## Update the desktop

Save your project, then open **Help → Updates**. You can also search for
**Check for updates** with Cmd+K on macOS or Ctrl+K on Windows/Linux. Use
**Stable** for routine work; **Nightly** is opt-in and includes unreleased changes.

**Check on startup** is enabled by default. Turn it off in this panel for offline
use. Checks do not install software or upload spectra; the channel and startup
preference are saved on this computer.

**From 0.2.15:** the application menu has
**Settings…** (Cmd+, on macOS, Ctrl+, on Windows/Linux), which opens
Preferences. It gathers the settings already saved in `~/.rexafs/settings.json`
(or the file named by `REXAFS_SETTINGS`): the Dark/Light theme, the update
channel and **Check for updates on startup**. It also lists the structure
sources and Assistant choices saved there, which you still change where they are
used, and shows the settings file location. Changes apply immediately and are
saved at once, exactly as from **Switch theme** or the Updates panel.
**About rexafs** now opens an About panel with the version, the CI commit (local
builds show "local build"), the MIT OR Apache-2.0 licence, and links to
**Licenses** and the source repository, instead of the Help menu.

Desktop versions through 0.2.7 need one manual installation from the
[download page](/download/) to acquire the new updater. On macOS, quit rexafs
before moving the updated app into Applications; on Windows run the installer;
on Linux replace the complete portable folder. Nightly has a separate app name
and can coexist with Stable.

Cached downloads are verified again before reuse. If a size or SHA-256 check
fails, remove the file named in the error and retry. Failed new downloads discard
their temporary files. After a network error, retry or check the release page;
the error does not establish that your version is current.

### Update and restart

On Apple Silicon, if you have 0.2.10 or 0.2.11, install 0.3.0 manually once from
the [download page](/download/). The older signed updater loses its app-bundle
layout and cannot start the replacement helper. Version 0.2.12 copies the complete
signed helper bundle, and signed ZIP/DMG qualification checks its startup.
The existing app and saved analysis are preserved if the older helper fails.
Windows and Linux use different helpers.

From 0.2.12, macOS desktop and Python releases require Apple Silicon. Intel Mac
users can retain the archived 0.2.11 downloads; no newer Intel asset is provided.


On macOS, Windows and Linux, choose **Update and restart** to download, verify and
install a newer build of the current channel. rexafs saves an embedded recovery
copy of the analysis, then reopens that copy after restarting. Your original
project is unchanged. Save the reopened project to your preferred location;
the session undo stack and running calculations are not restored.

Progress and **Cancel** remain available until the restart begins. Finish active
imports, calculations and Assistant turns before updating. A recovery-save or
verification error keeps the current app open. A failed replacement or launch
restores the previous app. The previous bundle and recovery file remain in a
private `.rexafs-update-*` folder beside the application.

Windows installations run the matching installer automatically, preserving
shortcuts and the uninstall entry. Portable Windows and Linux copies update the
complete extracted folder. User files inside that folder are preserved; a file
collision stops the update before replacement. x64 and ARM64 use their matching
packages.

Run the app from a writable installation folder. Source executables, macOS disk
images, channel changes and system-managed Linux packages retain manual updates.
Expand **Preferences** in **Updates** to see the download-only option.
Automatic installation requires a matching release asset for your platform.

## Remove old installers and updater copies

Open **Help → Storage** to inspect managed downloads and inactive updater app
copies. Review the listed files and combined size before choosing **Delete listed
files**. The view also opens the hidden storage locations in your file manager.
Current applications, recovery projects and scientific calculation files are
retained. See [storage and cleanup](/docs/desktop/storage/) for the scope and
lock checks.

## Install offline

Copy a desktop installer or complete portable folder to another computer with
the same OS and architecture. The bundled Cu example and built-in structures work
offline. Online structure databases and the optional assistant require connectivity.

For Python, prepare uv and the Python interpreter on the offline computer first.
Download wheels on a connected computer with the same OS, architecture and
Python version. Replace 3.12 below with the destination version. Use pip in a
temporary uv environment because uv has no `pip download` command:

```sh
uv run --no-project --python 3.12 --with pip python -m pip download --only-binary=:all: rexafs==0.3.0 --dest wheelhouse
```

On the offline computer, create the project:

```sh
uv init --offline --python 3.12 rexafs-analysis
cd rexafs-analysis
```

Copy `wheelhouse` into the project, then run:

```sh
uv add --offline --no-index --find-links wheelhouse rexafs==0.3.0
uv run --offline python -c "import rexafs; print(rexafs.__version__)"
```

Keep `pyproject.toml`, `uv.lock`, `.python-version` and the wheelhouse to recreate
the environment. These wheels target only the OS, architecture and Python
version used for the download. See [uv's project
workflow](https://docs.astral.sh/uv/guides/projects/).

For TypeScript/JavaScript, install Bun on the destination first. Download the
[0.3.0 package archive](https://registry.npmjs.org/rexafs/-/rexafs-0.3.0.tgz)
on the connected computer, copy it to your project on the offline computer, and run:

```sh
bun add ./rexafs-0.3.0.tgz
```

The rexafs 0.3.0 archive includes its WebAssembly binaries and has no runtime
package dependencies. Your application may have other dependencies that need to
be prepared separately. Bun supports [installing local
tarballs](https://bun.sh/docs/pm/cli/add). For Rust, use `cargo vendor` in your
consuming project and retain its generated Cargo configuration before building
offline.

Use an embedded project to move original spectra and FEFF inputs together.
[Project portability](/docs/desktop/projects/) explains what is included.
