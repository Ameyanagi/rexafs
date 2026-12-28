#!/bin/bash
# Prepare the release probe for the current checkout. Run from its repository root.
set -euo pipefail
dest="$(cd "$(dirname "$0")" && pwd)"
version="${1:?Pass the ReFEFF version for the current checkout}"
"${PYTHON:-python3}" - "$version" <<'CHECK'
from pathlib import Path
import sys
import tomllib
packages = tomllib.loads(Path("Cargo.lock").read_text())["package"]
versions = [p["version"] for p in packages if p["name"] == "refeff"]
if versions != [sys.argv[1]]:
    raise SystemExit(f"Check the current checkout. Cargo.lock contains ReFEFF {versions}.")
CHECK
if test -e "$dest/replay-$version" || test -e "$dest/runner-$version"; then
    echo "Use a fresh directory for each comparison." >&2
    exit 1
fi
export CARGO_TARGET_DIR="$dest/target" CARGO_PROFILE_RELEASE_DEBUG=0 CARGO_INCREMENTAL=0
cargo +1.98.1 build --locked --release -j 7 -p rexafs --features refeff-runner --lib \
  --example rmc_population_benchmark --example rmc_path_benchmark \
  --example rmc_transform_benchmark --example rmc_benchmark
deps="$CARGO_TARGET_DIR/release/deps"
json=("$deps"/libserde_json-*.rlib)
test "${#json[@]}" -eq 1
rustc +1.98.1 -C linker=clang -O --edition=2021 "$dest/replay.rs" -L dependency="$deps" \
  --extern rexafs="$CARGO_TARGET_DIR/release/librexafs.rlib" --extern serde_json="${json[0]}" \
  -o "$dest/replay-$version"

rustc +1.98.1 -C linker=clang -O --edition=2021 "$dest/runner.rs" \
    -L dependency="$dest/target/release/deps" \
    --extern rexafs="$dest/target/release/librexafs.rlib" -o "$dest/runner-$version"
