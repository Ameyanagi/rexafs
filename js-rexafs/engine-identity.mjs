// Capture the contents used to build both engines, independent of Git status
// and modification times. Include vendored data files embedded by Rust.
import { createHash } from "node:crypto";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../", import.meta.url));

function digest(files) {
  const hash = createHash("sha256");
  for (const path of files) {
    const bytes = readFileSync(join(root, path));
    hash.update(JSON.stringify([path, bytes.length])).update(bytes);
  }
  return hash.digest("hex");
}

export function sourceIdentity() {
  const files = ["Cargo.lock", "Cargo.toml", "rust-toolchain.toml", "js-rexafs/build.mjs"];
  for (const crate of ["crates/rexafs", "crates/rexafs-wasm"]) {
    files.push(`${crate}/Cargo.toml`);
    for (const entry of readdirSync(join(root, crate, "src"), { recursive: true, withFileTypes: true })) {
      if (!entry.isFile()) continue;
      const path = join(entry.parentPath, entry.name).slice(root.length).replaceAll("\\", "/");
      files.push(path);
    }
  }
  return digest(files.sort());
}

export function engineIdentity() {
  return digest(["web", "node"].flatMap(target =>
    ["package.json", "rexafs_wasm.js", "rexafs_wasm_bg.wasm"].map(file => `js-rexafs/dist/${target}/${file}`)));
}
