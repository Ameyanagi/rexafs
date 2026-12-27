import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { pathToFileURL } from "node:url";

test("packing rejects stale Rust inputs and changed generated engines", async t => {
  const root = mkdtempSync(join(tmpdir(), "rexafs-engine-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const pkg = join(root, "js-rexafs");
  const put = (file, content = "") => writeFileSync(join(root, file), content);
  for (const crate of ["rexafs", "rexafs-wasm"]) {
    mkdirSync(join(root, "crates", crate, "src"), { recursive: true });
    put(`crates/${crate}/Cargo.toml`);
    put(`crates/${crate}/src/lib.rs`);
  }
  for (const target of ["web", "node"]) {
    mkdirSync(join(pkg, "dist", target), { recursive: true });
    for (const file of ["package.json", "rexafs_wasm.js", "rexafs_wasm_bg.wasm"]) {
      put(`js-rexafs/dist/${target}/${file}`);
    }
  }
  for (const file of ["Cargo.toml", "Cargo.lock", "rust-toolchain.toml",
                      "js-rexafs/build.mjs", "js-rexafs/LICENSE-APACHE", "js-rexafs/LICENSE-MIT"]) put(file);
  for (const file of ["engine-identity.mjs", "verify-package.mjs"]) {
    copyFileSync(new URL(`../${file}`, import.meta.url), join(pkg, file));
  }
  const { sourceIdentity, engineIdentity } = await import(pathToFileURL(join(pkg, "engine-identity.mjs")));
  put("js-rexafs/dist/engine.json", JSON.stringify({ source: sourceIdentity(), engines: engineIdentity() }));
  const verify = () => execFileSync(process.execPath, ["verify-package.mjs"], { cwd: pkg, stdio: "pipe" });
  verify();
  for (const path of ["crates/rexafs/src/lib.rs", "crates/rexafs-wasm/src/lib.rs",
                      "js-rexafs/dist/web/rexafs_wasm_bg.wasm", "js-rexafs/dist/node/rexafs_wasm.js"]) {
    put(path, "changed");
    assert.throws(verify, /assets are missing or stale/);
    put(path);
  }
});
