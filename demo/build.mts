/**
 * Puts the web demo together: the app's own page (`crates/port-tools/demo-page`), with the demo's scripts, recordings,
 * fonts and pages around it (`demo/assets.mts`). `scripts/build-demo.js` bundles this file and runs it.
 *
 * Nothing here reads `src/`. The folder it writes is all that a host needs: static files, each with a hash of what is in
 * it in its name, but for the three a host names itself: `index.html`, `stage.html` and `scenes.json`.
 */
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, readdirSync, readFileSync, renameSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { build } from 'esbuild';
import { buildPage } from '../scripts/port-spec/build-page.mjs';
import { SCENES } from '../tests/captures/scenes';
import { buildScenesManifest, demoDir, hashedName, minifyClassicScript, planDemoAssets, readAppVersion, repoRoot, type PlannedAsset, type ViewerFile } from './assets.mts';
import { buildCoreScript } from './core.mts';

const PACKAGE = 'kangentic-demo-page';
/** The files of the canvas viewer's page, as its crate writes them. */
const VIEWER_FILES = ['index.html', 'viewer.css', 'viewer.js'];

/** What the compiler uses of WebAssembly beyond its first version. Every browser of the last years has them. */
const WASM_FEATURES = ['bulk-memory', 'multivalue', 'mutable-globals', 'nontrapping-float-to-int', 'reference-types', 'sign-ext', 'simd'];

export interface DemoBuildOptions {
  /** Where the host serves the folder: it starts and ends with a slash. */
  base: string;
  outDir: string;
  /** The profile that compiles in minutes and is some 60 percent larger. For a look, and never for a host. */
  quick: boolean;
}

/** Where `dx` keeps the optimizer it fetches. `cargo run -p kangentic-app -- screens --small` makes it fetch one. */
function findOptimizer(): string {
  const tools = path.join(os.homedir(), '.dx', 'tools');
  const versions = existsSync(tools) ? readdirSync(tools).filter((name) => name.startsWith('binaryen-')).sort() : [];
  const program = process.platform === 'win32' ? 'wasm-opt.exe' : 'wasm-opt';
  const found = versions.map((version) => path.join(tools, version, 'bin', program)).findLast((file) => existsSync(file));
  if (!found) throw new Error('[demo] wasm-opt is missing. Run "cargo run -p kangentic-app -- screens --small" once, which fetches it, or build with --quick.');
  return found;
}

/**
 * Makes the program smaller once more, for size alone. Each result is kept by what went in, because it takes a minute
 * and a build for another address changes nothing here.
 */
function optimize(program: Buffer): Buffer {
  const folder = path.join(targetFolder(), 'demo-optimized');
  const [before, after] = ['in', 'out'].map((end) => path.join(folder, hashedName(`${end}.wasm`, program)));
  if (existsSync(after)) return readFileSync(after);
  // Only the last one is worth its place on the disk.
  rmSync(folder, { recursive: true, force: true });
  mkdirSync(folder, { recursive: true });
  writeFileSync(before, program);
  const half = `${after}.half`;
  const args = [before, '-o', half, '-Oz', '--strip-debug', '--strip-producers', ...WASM_FEATURES.map((name) => `--enable-${name}`)];
  const { status, error } = spawnSync(findOptimizer(), args, { stdio: 'inherit', windowsHide: true });
  if (error) throw new Error(`[demo] wasm-opt did not start: ${error.message}`);
  if (status !== 0) throw new Error(`[demo] wasm-opt ended with ${status}`);
  rmSync(before);
  renameSync(half, after);
  return readFileSync(after);
}

function targetFolder(): string {
  return path.resolve(repoRoot, process.env.CARGO_TARGET_DIR ?? 'target');
}

function buildAppPage({ base, quick }: DemoBuildOptions): string {
  const basePath = base.replace(/^\/|\/$/g, '');
  return buildPage(repoRoot, targetFolder(), {
    packageName: PACKAGE,
    profile: quick ? 'wasm-check' : 'wasm-demo',
    // The page's own program names its styles and pictures, so it has to know where they will be.
    extra: basePath === '' ? [] : ['--base-path', basePath],
  });
}

/** The texts of each language but English, which the program is built without (`kangentic-i18n`, `texts-apart`). */
function buildLanguageFiles(): Array<PlannedAsset & { locale: string }> {
  const folder = path.join(targetFolder(), 'demo-texts');
  rmSync(folder, { recursive: true, force: true });
  runCargo('the texts of the languages', ['-p', 'kangentic-i18n', '--example', 'write-texts', '--', folder]);
  return readdirSync(folder).map((name) => {
    const source = readFileSync(path.join(folder, name));
    return { locale: path.basename(name, '.txt'), fileName: hashedName(`assets/texts-${name}`, source), source };
  });
}

function runCargo(what: string, args: string[]): void {
  const { status, error } = spawnSync('cargo', ['run', '--quiet', ...args], { cwd: repoRoot, stdio: 'inherit', windowsHide: true });
  if (error) throw new Error(`[demo] cargo did not start: ${error.message}`);
  if (status !== 0) throw new Error(`[demo] ${what} did not build (${status})`);
}

/** The page that shows a canvas, which the Artifacts view opens in a frame of its own (`crates/artifact-viewer`). */
function buildViewerFiles(): ViewerFile[] {
  const folder = path.join(targetFolder(), 'demo-viewer');
  runCargo('the canvas viewer', ['-p', 'kangentic-artifact-viewer', '--example', 'build-page', '--', folder]);
  return VIEWER_FILES.map((name) => ({ name, source: readFileSync(path.join(folder, name)) }));
}

/** What the page fetches late, each part in a file of its own. The first file only knows how to fetch the others. */
async function bundleParts(): Promise<{ entry: string; files: PlannedAsset[] }> {
  const result = await build({
    entryPoints: { 'demo-parts': path.join(demoDir, 'parts-entry.ts') },
    outdir: path.join(repoRoot, 'assets'),
    entryNames: '[name]-[hash]',
    chunkNames: '[name]-[hash]',
    bundle: true,
    splitting: true,
    format: 'esm',
    minify: true,
    legalComments: 'none',
    target: 'es2022',
    // The pointer's drawings, which are put into the page as text.
    loader: { '.svg': 'text' },
    define: { __KANGENTIC_DEV__: 'false' },
    metafile: true,
    write: false,
  });
  const nameOf = (file: string): string => `assets/${path.basename(file)}`;
  const entry = Object.entries(result.metafile.outputs).find(([, output]) => output.entryPoint !== undefined);
  if (!entry) throw new Error('[demo] the late parts have no first file');
  return {
    entry: nameOf(entry[0]),
    files: result.outputFiles.map((file) => ({ fileName: nameOf(file.path), source: file.contents })),
  };
}

function only<Item>(items: Item[], what: string): Item {
  if (items.length !== 1) throw new Error(`[demo] the built page has ${items.length} ${what}, and one was expected`);
  return items[0];
}

/** The built page's files, its program and its WebAssembly named by what is in them. */
function takeAppPage(folder: string, quick: boolean): { html: string; program: string; files: PlannedAsset[] } {
  const names = readdirSync(path.join(folder, 'assets'));
  const wasm = only(names.filter((name) => name.endsWith('.wasm')), 'WebAssembly files');
  const script = only(names.filter((name) => name.endsWith('.js')), 'programs');
  const read = (name: string): Buffer => readFileSync(path.join(folder, 'assets', name));
  const compiled = quick ? read(wasm) : optimize(read(wasm));
  const wasmFile = { fileName: hashedName('assets/app.wasm', compiled), source: compiled };
  const written = read(script).toString('utf8');
  if (written.split(wasm).length !== 2) throw new Error(`[demo] the page's program does not name ${wasm} once`);
  const source = written.replace(wasm, path.basename(wasmFile.fileName));
  const program = { fileName: hashedName('assets/app.js', source), source };
  const others = names.filter((name) => name !== wasm && name !== script)
    .map((name) => ({ fileName: `assets/${name}`, source: read(name) }));
  return { html: readFileSync(path.join(folder, 'index.html'), 'utf8'), program: program.fileName, files: [wasmFile, program, ...others] };
}

/** `index.html`: the built page's styles, and the scripts in the order in which they have to run. */
function pageHtml(built: string, base: string, wasm: string, classic: string[], modules: string[]): string {
  const styles = [...built.matchAll(/<link rel="stylesheet"[^>]*>/g)].map(([link]) => link.replace(/href="[^"]*\/assets\//, `href="${base}assets/`));
  if (styles.length === 0) throw new Error('[demo] the built page names no styles');
  const body = /<body[^>]*>/.exec(built)?.[0];
  if (!body) throw new Error('[demo] the built page has no body');
  return [
    '<!DOCTYPE html>',
    '<html lang="en">',
    '  <head>',
    '    <meta charset="UTF-8" />',
    '    <meta name="viewport" content="width=device-width, initial-scale=1.0" />',
    '    <title>Kangentic demo</title>',
    // The largest file by far, and the last one that the page would ask for by itself.
    `    <link rel="preload" as="fetch" type="application/wasm" crossorigin href="${base}${wasm}">`,
    ...styles.map((link) => `    ${link}`),
    ...classic.map((name) => `    <script src="${base}${name}"></script>`),
    // Both run once the page is read, in this order. The late parts put some answers in the mock's place first.
    ...modules.map((name) => `    <script type="module" src="${base}${name}"></script>`),
    '  </head>',
    `  ${body}</body>`,
    '</html>',
    '',
  ].join('\n');
}

/** Only a folder that holds an earlier build, or nothing, is emptied. */
function emptyFolder(folder: string): void {
  if (existsSync(folder) && readdirSync(folder).length > 0 && !existsSync(path.join(folder, 'scenes.json'))) {
    throw new Error(`[demo] ${folder} holds something other than a web demo, so it is left alone`);
  }
  rmSync(folder, { recursive: true, force: true });
  mkdirSync(folder, { recursive: true });
}

export async function buildDemo(options: DemoBuildOptions): Promise<void> {
  const { base, outDir, quick } = options;
  const version = readAppVersion();
  console.log(`[demo] app version stamped into the frame: ${version}`);
  console.log(`[demo] the ${quick ? 'quick' : 'small'} page, for ${base}`);
  const page = takeAppPage(buildAppPage(options), quick);
  const parts = await bundleParts();
  const planned = planDemoAssets(version, base, buildViewerFiles());
  const languages = buildLanguageFiles();
  const languageFiles = Object.fromEntries(languages.map(({ locale, fileName }) => [locale, `${base}${fileName}`]));
  const coreSource = minifyClassicScript('demo-core.js', buildCoreScript(repoRoot, languageFiles));
  const core = { fileName: hashedName('demo-core.js', coreSource), source: coreSource };
  const html = pageHtml(page.html, base, page.files[0].fileName, [...planned.scripts, core.fileName], [parts.entry, page.program]);
  const files: PlannedAsset[] = [
    ...page.files, ...parts.files, ...planned.files, ...languages, core,
    { fileName: 'index.html', source: html },
    // What a visit of its own shows: the frame at 1600 by 1000, scaled to the window.
    { fileName: 'stage.html', source: readFileSync(path.join(demoDir, 'stage.html')) },
    // The site reads the list of scenes at its own build, by this name.
    { fileName: 'scenes.json', source: buildScenesManifest(version) },
  ];
  emptyFolder(outDir);
  for (const file of files) {
    const place = path.join(outDir, file.fileName);
    mkdirSync(path.dirname(place), { recursive: true });
    writeFileSync(place, file.source);
  }
  console.log(`[demo] scenes.json emitted: ${Object.keys(SCENES).length} scenes`);
  const wasm = page.files[0].fileName;
  console.log(`[demo] ${files.length} files in ${outDir}, ${(statSync(path.join(outDir, wasm)).size / 1e6).toFixed(1)} MB of them the app's program`);
}
