"""Build two experimental controls and a four-leg rescorer in a new directory.

Run python3 controls.py OUT with the same Cargo environment as the main build.
OUT/rmc_controls accepts the arguments of rmc_gradient. With --all-paths the
first search uses only radial derivatives and later corrections use all paths.
With --important-paths every search uses the 99% threshold instead of 95%.
Keep these runs separate from ordinary results because their checkpoint mode
names do not distinguish the controls. OUT/rescore accepts the original
four-leg request and the gradient result files in the desired output order.
"""

import argparse
import os
import shutil
import subprocess
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]


def replace_once(path, old, new):
    text = path.read_text()
    if text.count(old) != 1:
        raise RuntimeError(f"Expected one occurrence of {old!r} in {path}")
    path.write_text(text.replace(old, new))


def copy_source(workspace):
    # Keep the workspace dependency graph and lockfile intact. Only the core
    # source is edited, and every edit goes into a private copy.
    for name in (
        "Cargo.toml",
        "Cargo.lock",
        "rust-toolchain.toml",
        ".cargo/config.toml",
    ):
        dest = workspace / name
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(ROOT / name, dest)
    (workspace / "vendor").symlink_to(ROOT / "vendor", target_is_directory=True)
    for name in (
        "py-rexafs",
        "crates/rexafs-gui",
        "crates/rexafs-wasm",
        "crates/rexafs",
    ):
        src, dest = ROOT / name, workspace / name
        dest.mkdir(parents=True)
        shutil.copyfile(src / "Cargo.toml", dest / "Cargo.toml")
        if name != "crates/rexafs":
            (dest / "src").symlink_to(src / "src", target_is_directory=True)

    core = workspace / "crates/rexafs"
    original = ROOT / "crates/rexafs"
    for folder in ("src", "examples"):
        shutil.copytree(
            original / folder,
            core / folder,
            ignore=shutil.ignore_patterns(".git", "target"),
        )
    (core / "benches").symlink_to(original / "benches", target_is_directory=True)
    shutil.copyfile(HERE / "rescore.rs", core / "examples/rescore.rs")
    # Cargo can reuse the ordinary release example in a shared build cache
    # when only the scratch workspace path changes. Give the local package
    # its own feature fingerprint, leaving third-party dependencies unchanged.
    return core


def prepare(workspace):
    core = copy_source(workspace)
    replace_once(
        core / "Cargo.toml", "[features]\n", "[features]\nvalidation-controls = []\n"
    )
    replace_once(
        core / "examples/rmc_gradient.rs",
        '"setup_seconds": prepared.',
        '"validation_controls": true, "setup_seconds": prepared.',
    )

    rmc = core / "src/xafs/rmc"
    initial = "            self.jacobian = Some(search.multiple.linearize("
    replace_once(
        rmc / "session/gradient/starts.rs",
        initial,
        """            if self.template.settings.paths == GradientPaths::All {
                self.jacobian = Some(PathJacobian::default());
                return Ok(());
            }
"""
        + initial,
    )
    replace_once(
        rmc / "accelerated/multiple/importance.rs",
        "sum < 0.95 * total",
        "sum < 0.99 * total",
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    out = parser.parse_args().out.resolve()
    out.mkdir(parents=True)
    with tempfile.TemporaryDirectory(prefix="rexafs-controls-") as scratch:
        workspace = Path(scratch)
        prepare(workspace)
        # Reuse the existing dependency cache but publish the final examples
        # inside the scratch directory so the normal rmc_gradient stays intact.
        env = os.environ.copy()
        cache = Path(env.get("CARGO_TARGET_DIR", ROOT / "target")).resolve()
        env.setdefault("CARGO_BUILD_BUILD_DIR", str(cache))
        env["CARGO_TARGET_DIR"] = str(workspace / "target")
        subprocess.run(
            [
                "cargo",
                "build",
                "--release",
                "--locked",
                "--offline",
                "-p",
                "rexafs",
                "--features",
                "refeff-runner,validation-controls",
                "--example",
                "rmc_gradient",
                "--example",
                "rescore",
            ],
            cwd=workspace,
            env=env,
            check=True,
        )
        binaries = workspace / "target/release/examples"
        shutil.copy2(binaries / "rmc_gradient", out / "rmc_controls")
        shutil.copy2(binaries / "rescore", out / "rescore")


if __name__ == "__main__":
    main()
