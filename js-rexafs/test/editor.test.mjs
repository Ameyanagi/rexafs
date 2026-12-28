// Exercise the declarations from an npm tarball, as an editor sees an installed
// dependency. Runtime processing tests alone cannot catch missing exports/docs.
import test from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { spawnSync } from "node:child_process";
// Microsoft's recommended aliases keep the native compiler alongside the
// compatibility package that provides the JavaScript language-service API.
import ts from "typescript";

const root = fileURLToPath(new URL("../", import.meta.url));
const directory = mkdtempSync(join(tmpdir(), "rexafs-types-"));
const npm = process.platform === "win32" ? "npm.cmd" : "npm";
const compiler = fileURLToPath(new URL("../node_modules/@typescript/native/bin/tsc", import.meta.url));
function run(args, cwd) {
  const result = spawnSync(npm, args, { cwd, encoding: "utf8", shell: process.platform === "win32" });
  assert.equal(result.status, 0, result.stdout + result.stderr);
  return result.stdout;
}
const packed = JSON.parse(run(["pack", "--json", "--pack-destination", directory], root))[0];
writeFileSync(join(directory, "package.json"), '{"type":"module","private":true}');
run(["install", "--ignore-scripts", "--no-audit", "--no-fund", join(directory, packed.filename)], directory);
process.on("exit", () => rmSync(directory, { recursive: true, force: true }));

test("default TypeScript commands select native and compatibility compilers", () => {
  const nativePackage = new URL("../node_modules/@typescript/native/package.json", import.meta.url);
  const nativeVersion = JSON.parse(readFileSync(nativePackage, "utf8")).version;
  assert.equal(run(["exec", "--offline", "--", "tsc", "--version"], root).trim(), `Version ${nativeVersion}`);
  assert.equal(run(["exec", "--offline", "--", "tsc6", "--version"], root).trim(), `Version ${ts.version}`);
});

for (const [entry, resolution] of [["rexafs", "NodeNext"], ["rexafs/node", "NodeNext"], ["rexafs/browser", "Bundler"]]) {
  test(`installed ${entry}: TypeScript 7 checking and editor completion, signatures and hover (${resolution})`, () => {
    const filename = join(directory, `example-${entry.replaceAll("/", "-")}.ts`);
    let source = `import init, { Spectrum, PeakFit, MBack, MbackErfc, Wavelet, WaveletMap, FluorescenceCorrection, AUTOBK, PrePostEdge, XrayFFTF, XrayFFTR,
      read_measurement, type SpectrumMapping, type FTWindow, type FFTGrid, type AUTOBKSolver, type AUTOBKClampScalePolicy,
      type AUTOBKOptions, type PrePostEdgeOptions, type XrayFFTFOptions, type XrayFFTROptions } from "${entry}";
await init();
const measurement = read_measurement("energy,mu\\n7100,1\\n7101,2");
const mapping: SpectrumMapping = { energy_column: 0, energy: {kind:"ev"}, signal: {kind:"direct",column:1} };
measurement.arrays(0, mapping).energy[0].toFixed(2);
measurement.arrays({energy:"energy", mu:"mu"}).energy[0].toFixed(2);
measurement.arrays({energy:0, i0:"I0", iff:["IFF1", 3], energy_unit:"keV"});
measurement.arrays(0, {energy_column:"energy",energy:{kind:"ev"},signal:{kind:"direct",column:"mu"}});
// @ts-expect-error selectors cannot be booleans
measurement.arrays({energy:true, mu:1});
// @ts-expect-error invalid unit override
measurement.arrays({energy:0, mu:1, energy_unit:"watts"});
measurement.arrays(0, { ...mapping, energy: { kind: "offset_ev", offset_ev: 20000 } });
// @ts-expect-error Relative energy requires a declared origin
measurement.arrays(0, { ...mapping, energy: { kind: "offset_ev" } });
measurement.select_datasets(["/energy","/mu"]);
const previewRows: number[] = measurement.preview().rowCounts;
const messages: string[] = measurement.diagnostics(0).warnings;
const sessionText: string | undefined = measurement.document.metadata["larix.session_text"];
const imaginary: (number | null)[] | null = measurement.document.datasets[0].imaginary;
console.log(sessionText, imaginary);
// @ts-expect-error Bragg conversion requires crystal spacing and scale
const invalidMapping: SpectrumMapping = {energy_column:0,energy:{kind:"bragg"},signal:{kind:"direct",column:1}};
const energy = new Float64Array([1, 2, 3]);
const spectrum = new Spectrum(energy, energy);
const correction = new FluorescenceCorrection("CuO","Cu","K",{line:"Ka1",angles:[45,45]});
const corrected = spectrum.correct_fluorescence(correction).normalize();
corrected.set_absorption_mode("fluorescence");
corrected.fluorescence_correction()?.internal.norm[0].toFixed();
const correctionResult = correction.apply(energy, energy);
correctionResult.definition.free();
correctionResult.corrected_mu[0].toFixed();
corrected.free(); correction.free();
// @ts-expect-error emission and measured geometry are required
new FluorescenceCorrection("CuO","Cu","K",{});
// @ts-expect-error mode choices have exact spellings
spectrum.set_absorption_mode("guess");
const wavelet = new Wavelet([2,12],{kweight:2,rmax:6});
const waveletMap = spectrum.wavelet(wavelet);
waveletMap.real[0].toFixed();
waveletMap.shape[1].toFixed();
waveletMap.integral([4,10],[1,3]).value.toFixed();
waveletMap.mean([4,10],[1,3]).value.toFixed();
waveletMap.maximum([4,10],[1,3]).value.toFixed();
waveletMap.definition.free();
WaveletMap.from_json(waveletMap.to_json()).free();
// @ts-expect-error wavelet intervals require two numbers
new Wavelet(12);
// @ts-expect-error wavelet choices are named, checked options
new Wavelet([2,12],{resolution:2});
const atomic = new MBack("Cu", "K", {pre_edge:[-200,-50], post_edge:[100,800], erfc:new MbackErfc("Ka1", {width:[500,1500],amplitude:[0,10]})});
const normalized = atomic.fit(new Float64Array([1,2]), new Float64Array([1,2]));
normalized.norm[0].toFixed();
normalized.reference.data.data_sha256.toUpperCase();
normalized.definition.free();
spectrum.set_normalization_method(atomic).normalize();
spectrum.mback_result()?.objective.toFixed();
atomic.free();
// @ts-expect-error a range needs two numbers
new MBack("Cu", "K", {pre_edge:5});
const peak = new PeakFit([-20, 40]).gaussian("p1", { center: 5, area: 2, fwhm: 3 }).linear_baseline();
const fit = spectrum.fit_peaks(peak);
fit.parameters.p1_center.toFixed(3);
fit.components[0].area?.toFixed(3);
const batch = peak.fit_batch([spectrum]);
for (const row of batch) { if (row.result !== null) row.result.objective.toFixed(3); }
// @ts-expect-error peak parameters use named options
peak.gaussian("p", 5, 2, 3);
// @ts-expect-error typo in physical width
peak.gaussian("p", { center: 5, area: 2, width: 3 });
const mean = spectrum.measure("mean", [-20, 30], { space: "flat" });
mean.value.toFixed(3);
mean.standard_error?.toFixed(3);
spectrum.measure("point", 10);
// @ts-expect-error a point takes a scalar
spectrum.measure("point", [0, 1]);
// @ts-expect-error invalid signal
spectrum.measure("mean", [0, 1], { space: "unknown" });
const options: AUTOBKOptions = { rbkg: 1, solver: "LinearDirect" };
const background = new AUTOBK(options);
const forward = new XrayFFTF({ grid: "Larch", window: "Hanning" });
const inverse = new XrayFFTR({ rmin: 1, rmax: 3 });
spectrum.set_normalization_method(new PrePostEdge()).set_background_method(background)
  .set_fft(forward).set_ifft(inverse).ifft();
const q = spectrum.q();
if (q !== undefined) q[0].toFixed(3);
background.rbkg;
forward.kstep;
forward.dk;
spectrum.chir_real();
spectrum.fft();
spectrum.set_background_method;
// @ts-expect-error misspelled option
new AUTOBK({ rbgk: 1 });
// @ts-expect-error invalid window
new XrayFFTF({ window: "Typo" });
// @ts-expect-error optional result must be narrowed
spectrum.chi()[0];
`;
    const compilerOptions = {
      strict: true, exactOptionalPropertyTypes: true, noEmit: true, target: "ES2022",
      module: resolution === "Bundler" ? "ESNext" : "NodeNext",
      moduleResolution: resolution, types: [],
    };
    // Run the current native compiler on the same installed-package fixture,
    // including @ts-expect-error assertions for invalid options and results.
    writeFileSync(filename, source);
    const config = `${filename}.json`;
    writeFileSync(config, JSON.stringify({ compilerOptions, files: [filename] }));
    const checked = spawnSync(process.execPath, [compiler, "--project", config, "--pretty", "false"], {
      cwd: directory, encoding: "utf8",
    });
    assert.equal(checked.status, 0, checked.stdout + checked.stderr);
    const { options, errors } = ts.convertCompilerOptionsFromJson(compilerOptions, directory);
    assert.deepEqual(errors, []);
    const host = {
      getScriptFileNames: () => [filename], getScriptVersion: () => String(source.length),
      getScriptSnapshot: name => name === filename ? ts.ScriptSnapshot.fromString(source)
        : ts.sys.fileExists(name) ? ts.ScriptSnapshot.fromString(ts.sys.readFile(name)) : undefined,
      getCurrentDirectory: () => directory, getCompilationSettings: () => options,
      getDefaultLibFileName: opts => ts.getDefaultLibFilePath(opts),
      fileExists: name => name === filename || ts.sys.fileExists(name),
      readFile: ts.sys.readFile, readDirectory: ts.sys.readDirectory,
    };
    const service = ts.createLanguageService(host);
    try {
      const diagnostics = [...service.getCompilerOptionsDiagnostics(), ...service.getSyntacticDiagnostics(filename), ...service.getSemanticDiagnostics(filename)];
      assert.deepEqual(diagnostics.map(d => ts.flattenDiagnosticMessageText(d.messageText, "\n")), []);
      const hover = (text, offset = 0) => service.getQuickInfoAtPosition(filename, source.indexOf(text) + offset);
      const hoverText = (text, offset) => ts.displayPartsToString(hover(text, offset).documentation).replace(/\s+/g, " ");
      assert.match(hoverText("background.rbkg", 12), /angstroms.*Default: 1.0/);
      assert.match(hoverText("spectrum.fft", 10), /2048/);
      assert.match(hoverText("spectrum.measure", 10), /private copy/);
      assert.match(hoverText("spectrum.wavelet", 10), /private copy/);
      assert.match(hoverText("spectrum.correct_fluorescence", 12), /XANES-only/);
      assert.match(hoverText("correctionResult.corrected_mu", 19), /Final normalization|final normalization/);
      assert.match(hoverText("waveletMap.integral", 13), /native bilinear/);
      assert.match(hoverText("waveletMap.mean", 13), /area/i);
      assert.match(hoverText("waveletMap.maximum", 13), /bilinear/);
      assert.match(hoverText("spectrum.fit_peaks", 10), /E0-relative.*conditional/s);
      assert.match(hoverText("peak.fit_batch", 7), /one outcome per input/);
      assert.match(hoverText("forward.kstep", 8), /infers the first spacing/);
      assert.match(hoverText("forward.dk", 8), /KaiserBessel.*shape parameter/);
      assert.match(hoverText("spectrum.chir_real", 10), /kstep\/sqrt\(pi\)/);
      assert.match(hoverText("type AUTOBKClampScalePolicy", 5), /optimization objective/);
      assert.match(hoverText("spectrum.set_background_method", 10), /undefined or null restores default AUTOBK settings/);
      assert.match(hoverText("spectrum.set_background_method", 10), /work in 0\.2\.4 and later/);
      assert.match(hoverText("spectrum.set_background_method", 10), /direct AUTOBK settings were added in 0\.2\.5/);
      assert.match(hoverText("measurement.arrays", 13), /eV/);
      const completeSource = source;
      const completion = suffix => {
        source = completeSource + suffix;
        const result = service.getCompletionsAtPosition(filename, source.length, {});
        assert.ok(result, suffix);
        return result.entries.map(e => e.name);
      };
      assert.ok(completion('\nnew Wavelet([2,12], { ').includes("kweight"));
      assert.ok(completion('\nnew FluorescenceCorrection("CuO","Cu","K", { ').includes("angles"));
      assert.ok(completion("\nspectrum.").includes("set_ifft"));
      assert.ok(completion("\nspectrum.").includes("fit_peaks"));
      assert.ok(completion("\nspectrum.").includes("mback_result"));
      assert.ok(completion('\nnew MBack("Cu", "K", { ').includes("pre_edge"));
      assert.ok(completion("\nnormalized.").includes("reference"));
      assert.ok(completion('\npeak.gaussian("p", { ').includes("fwhm"));
      assert.ok(completion("\nnew AUTOBK({ ").includes("clamp_lambda"));
      assert.ok(completion('\nnew XrayFFTF({ window: "').includes("KaiserBessel"));
      assert.ok(completion("\nmeasurement.").includes("select_datasets"));
      const columnOptions = completion("\nmeasurement.arrays({ ");
      for (const name of ["energy", "mu", "i0", "it", "iff", "energy_unit"]) {
        assert.ok(columnOptions.includes(name), name);
      }
      source = completeSource + '\nmeasurement.arrays(';
      const readerSignature=service.getSignatureHelpItems(filename,source.length,{});
      assert.ok(readerSignature?.items.some(item=>item.parameters.some(p=>ts.displayPartsToString(p.displayParts).includes("SpectrumMapping"))));
      source = completeSource + '\nnew AUTOBK(';
      const signature = service.getSignatureHelpItems(filename, source.length, {});
      assert.ok(signature?.items.some(item => ts.displayPartsToString(item.parameters[0].displayParts).includes("AUTOBKOptions")));
      assert.ok(signature?.items.some(item => ts.displayPartsToString(item.documentation).includes("recommended defaults")));
      assert.ok(signature?.items.some(item => ts.displayPartsToString(item.documentation).includes("Named options were added in 0.2.5")));
    } finally { service.dispose(); }
  });
}
