/**
 * The browser of a checkout on Windows: `node scripts/port-chromium.mjs ready [--profile <name>]`.
 *
 * Chromium's files are 383 MB, and each checkout builds a browser of its own. So all checkouts have links to one copy of the files, in
 * the port's folder for tools. The browser lies there too, because a link cannot lead to another drive. A small file beside the app's
 * program names its folder, which `chromium_program` of crates/main/program/src/shipped.rs reads.
 *
 * The name of a folder comes from what is in it. So none is ever written over, and a browser that runs is in nobody's way.
 */
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';

/** What Chromium needs beside the browser. `CHROMIUM_ON_WINDOWS` of crates/main/program/src/shipped.rs has the same, and a test compares them. */
export const FILES = [
  'chrome_100_percent.pak', 'chrome_200_percent.pak', 'chrome_elf.dll', 'd3dcompiler_47.dll', 'dxcompiler.dll', 'icudtl.dat', 'libcef.dll',
  'locales/en-US.pak', 'resources.pak', 'v8_context_snapshot.bin', 'vk_swiftshader.dll', 'vk_swiftshader_icd.json', 'vulkan-1.dll',
];

/** Chromium's own starter, which gives the browser its sandbox. It takes the library that has its name. */
const STARTER = 'bootstrap.exe';
const BROWSER = 'kangentic_chromium_pane';

/** Beside the app's program. */
export const POINTER = 'chromium-folder.txt';

/** A folder that no checkout asked for in this time goes. It holds some 10 MB of its own. */
const KEPT_MS = 30 * 24 * 60 * 60 * 1000;

/** The words for Cargo. `driven` opens a port for tests when a variable names one, and is in no build for users. */
export function buildWords(profile) {
  return ['rustc', '--locked', '-p', 'kangentic-chromium-pane', '--lib', '--features', 'engine,driven', '--crate-type', 'cdylib', '--profile', profile, '--message-format=json-render-diagnostics'];
}

/** Where Cargo put the library, from what it says of its work. */
export function libraryIn(said) {
  const files = said.split('\n').filter((line) => line.includes('"compiler-artifact"') && line.includes(BROWSER))
    .flatMap((line) => JSON.parse(line).filenames);
  const library = files.findLast((file) => path.basename(file.replaceAll('\\', '/')) === `${BROWSER}.dll`);
  if (!library) throw new Error('port-chromium: Cargo names no library of the browser');
  return library;
}

function build(root, profile, cef) {
  const { status, stdout, error } = spawnSync('cargo', buildWords(profile), {
    cwd: root, env: { ...process.env, CEF_PATH: cef }, stdio: ['ignore', 'pipe', 'inherit'], encoding: 'utf8', maxBuffer: 1 << 28, windowsHide: true,
  });
  if (status !== 0) throw new Error(`port-chromium: the browser did not build${error ? `: ${error.message}` : ''}`);
  return path.resolve(root, libraryIn(stdout));
}

/** Puts the browser and Chromium's files into one folder of `above`, and answers it. `files` lies on the same drive. */
export function layOut(library, files, above) {
  const hash = createHash('sha256').update(fs.readFileSync(library));
  const record = fs.readFileSync(path.join(files, 'archive.json'));
  const folder = path.join(above, hash.update(record).digest('hex').slice(0, 16));
  // `sweep` takes the program first, so a folder without it is what was left of one.
  const isWhole = () => fs.existsSync(path.join(folder, `${BROWSER}.exe`));
  if (!isWhole()) {
    const part = `${folder}.${process.pid}.part`;
    fs.rmSync(part, { recursive: true, force: true });
    fs.mkdirSync(path.join(part, 'locales'), { recursive: true });
    for (const file of FILES) fs.linkSync(path.join(files, file), path.join(part, file));
    fs.linkSync(path.join(files, STARTER), path.join(part, `${BROWSER}.exe`));
    fs.copyFileSync(library, path.join(part, `${BROWSER}.dll`));
    try {
      if (!isWhole()) fs.rmSync(folder, { recursive: true, force: true });
      fs.renameSync(part, folder);
    } catch (error) {
      fs.rmSync(part, { recursive: true, force: true });
      // Another checkout made the same one meanwhile.
      if (!isWhole()) throw error;
    }
  }
  const now = new Date();
  fs.utimesSync(folder, now, now);
  return folder;
}

/** Takes away the folders that nobody asked for in a long time. Windows keeps one whose browser runs, and the next call finds it. */
export function sweep(above, now = Date.now()) {
  for (const name of fs.readdirSync(above)) {
    const folder = path.join(above, name);
    // Another checkout may take one away meanwhile, or give its own the right name.
    const about = fs.statSync(folder, { throwIfNoEntry: false });
    if (!about || now - about.mtimeMs < KEPT_MS) continue;
    try {
      // Its program first: while that cannot go, the rest stays whole.
      fs.rmSync(path.join(folder, `${BROWSER}.exe`), { force: true });
      fs.rmSync(folder, { recursive: true, force: true });
    } catch (error) {
      if (!['EPERM', 'EBUSY', 'EACCES'].includes(error.code)) throw error;
    }
  }
}

/** Writes the file that names the folder. Its time is that of the build's start, so a source saved during the build is newer. */
export function point(beside, folder, began) {
  const pointer = path.join(beside, POINTER);
  fs.writeFileSync(pointer, folder);
  fs.utimesSync(pointer, began, began);
}

/** `files` is the folder with Chromium's files for this computer, two below `cef`. */
export function ready({ root, profile, cef, files }) {
  const began = new Date();
  const library = build(root, profile, cef);
  const above = path.join(cef, 'browsers');
  const folder = layOut(library, files, above);
  point(path.dirname(library), folder, began);
  sweep(above);
  return folder;
}
