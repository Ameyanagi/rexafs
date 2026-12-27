import { accessSync, readFileSync } from "node:fs";
import { engineIdentity, sourceIdentity } from "./engine-identity.mjs";

try {
  const built = JSON.parse(readFileSync(new URL("./dist/engine.json", import.meta.url), "utf8"));
  if (built.source !== sourceIdentity() || built.engines !== engineIdentity()) {
    throw Error("The Rust sources or generated engines changed since the last build.");
  }
  for (const file of ["LICENSE-MIT", "LICENSE-APACHE"]) accessSync(new URL(file, import.meta.url));
} catch (cause) {
  throw Error("Package assets are missing or stale. Run npm --prefix js-rexafs run build before packing.", { cause });
}
