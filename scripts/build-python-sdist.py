# /// script
# requires-python = ">=3.11"
# dependencies = ["maturin==1.17.1", "tomli-w==1.2.0"]
# ///
"""Build a Python source distribution without the desktop-only Cargo patches."""

import argparse
from pathlib import Path
import shutil
import subprocess
import tempfile
import tomllib

import tomli_w

ROOT = Path(__file__).resolve().parents[1]


def packages(lock):
    """Compare package identities, including source and archive checksum."""
    return {
        (p["name"], p["version"], p.get("source"), p.get("checksum"))
        for p in tomllib.loads(lock.read_text())["package"]
    }


def build(output):
    """Stage Cargo's distributable files and prune the workspace lock in isolation."""
    manifest = tomllib.loads((ROOT / "Cargo.toml").read_text())
    manifest["workspace"]["members"] = ["crates/rexafs", "py-rexafs"]
    # Drop only the desktop overrides. The optional plotting feature in the
    # core crate still needs the local citationberg patch during resolution.
    del manifest["patch"]["crates-io"]["gpui"]
    del manifest["patch"]["crates-io"]["zbus"]
    del manifest["patch"]["https://github.com/zed-industries/zed"]
    with tempfile.TemporaryDirectory() as temporary:
        stage = Path(temporary)
        (stage / "Cargo.toml").write_text(tomli_w.dumps(manifest))
        for name in ("Cargo.lock", "pyproject.toml", "LICENSE", "LICENSE-MIT", "LICENSE-APACHE"):
            shutil.copyfile(ROOT / name, stage / name)
        for member in manifest["workspace"]["members"]:
            files = subprocess.check_output(
                ["cargo", "package", "--locked", "--allow-dirty", "--list"],
                cwd=ROOT / member, text=True,
            )
            for name in files.splitlines():
                if name in {".cargo_vcs_info.json", "Cargo.toml.orig", "Cargo.lock"}:
                    continue  # Cargo generates these for individual crate archives.
                destination = stage / member / name
                destination.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(ROOT / member / name, destination)
        shutil.copytree(ROOT / "vendor/citationberg", stage / "vendor/citationberg",
                        ignore=shutil.ignore_patterns("target"))
        # Cargo prunes unused workspace members. Reject any new resolution
        # before maturin packages and validates the resulting lockfile.
        subprocess.run(["cargo", "metadata", "--format-version", "1"],
                       cwd=stage, stdout=subprocess.DEVNULL, check=True)
        changed = packages(stage / "Cargo.lock") - packages(ROOT / "Cargo.lock")
        if changed:
            raise ValueError(f"Unexpected Python source dependencies: {changed}")
        subprocess.run(["maturin", "sdist", "--manifest-path", "py-rexafs/Cargo.toml",
                        "--out", str(output.resolve())], cwd=stage, check=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, default=Path("dist"))
    build(parser.parse_args().out)
