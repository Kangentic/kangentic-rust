/**
 * The tests of the screens that are written in Rust, in `crates/port-tools/screen-tests/`: builds their program, says which
 * cases a file has, and plays files with it. The program drives Chromium by itself (`crates/libraries/browser-page`). It takes
 * the one that Playwright brought, so both kinds of files see the same browser.
 *
 *   node scripts/port-spec/rust-screens.mjs <folder>   builds the programs of both tiers and copies them there, for another computer
 */
import { spawn, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

export const RUST_PROGRAM = 'crates/port-tools/screen-tests/tests';
export const RUST_SCREENS = `${RUST_PROGRAM}/screens`;
const WHOLE_PROGRAM = `${RUST_PROGRAM}/end_to_end`;
/** Where the files of each tier are. Each tier has a program of its own, and `TARGETS` has its name. */
export const RUST_FOLDERS = { ui: RUST_SCREENS, e2e: `${WHOLE_PROGRAM}/files` };
export const TARGETS = { ui: 'screens', e2e: 'end-to-end' };

export const tierOf = (spec) => spec.split('/')[0];

export const isRust = (spec) => spec.endsWith('.rs');

/** What drives the browser. A change of it can change what any case says. */
const ENGINE = ['crates/libraries/browser-page/src', 'crates/libraries/browser-page/tests', 'crates/libraries/browser-page/fixtures', 'vendor/rustwright-core/src'];

/** The names in the list at the top of a file. What the file needs can stand behind the list, such as `.with_tools()`. Reading them takes no build, so a script on any computer can. */
export function casesIn(text) {
  const list = /^pub const FILE: File = File::\w+\(&\[([\s\S]*?)\]\)(?:;|\r?\n\.\w+\(.*\);)$/m.exec(text);
  if (!list) return [];
  // A list with one case begins on the line of its bracket. A comma ends each part of a case, so a name that has brackets or quotes in it does not end one.
  return [...list[1].matchAll(/\(\s*"((?:[^"\\]|\\.)*)",\s*[\w:]+,?\s*\)/g)].map((match) => JSON.parse(`"${match[1]}"`));
}

/**
 * The files that a file of tests in `folder` is made of, by its name: itself, its parts in the folder of that name, and all of each other file that one
 * of them takes something from. Whoever keeps an answer for a file keeps it for these.
 */
export function partsOf(root, name, tests = RUST_SCREENS, seen = new Set()) {
  const own = `${tests}/${name}.rs`;
  if (seen.has(own) || !fs.existsSync(path.join(root, own))) return [...seen];
  seen.add(own);
  const folder = path.join(root, tests, name);
  const inside = fs.existsSync(folder) ? fs.readdirSync(folder, { recursive: true }).filter((one) => one.endsWith('.rs')).sort() : [];
  for (const one of inside) seen.add(`${tests}/${name}/${one.replaceAll('\\', '/')}`);
  for (const one of [own, ...inside.map((part) => `${tests}/${name}/${part}`)]) {
    // One `use` can name several of them in braces, and a name in there that is no file is left out.
    for (const [, other, several = ''] of fs.readFileSync(path.join(root, one), 'utf8').matchAll(/\bsuper::(?!super\b)(?:(\w+)|\{([^;]*)\};)/g)) {
      for (const each of other ? [other] : several.match(/\w+/g) ?? []) partsOf(root, each, tests, seen);
    }
  }
  return [...seen];
}

/** The texts that a file of the program takes in, but for those whose path is put together by a macro. */
function takenIn(file) {
  return [...fs.readFileSync(file, 'utf8').matchAll(/include_str!\(\s*"([^"]+)"/g)]
    .map((match) => path.join(path.dirname(file), match[1]))
    .filter((one) => fs.existsSync(one));
}

/** What starts the programs for the end to end files, and their helpers. Not the files and their list. */
export function aroundEndToEnd(root) {
  return fs.readdirSync(path.join(root, WHOLE_PROGRAM), { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile() && entry.name !== 'files.rs')
    .map((entry) => path.join(entry.parentPath, entry.name))
    .filter((one) => !path.relative(root, one).replaceAll('\\', '/').startsWith(`${RUST_FOLDERS.e2e}/`));
}

/** What a file is played with beside the page: itself, its seeds, what lies around it in the program, and what drives the browser. */
export function rustTextKey(root, file) {
  if (!fs.existsSync(file)) return null;
  const tests = path.relative(root, path.dirname(file)).replaceAll('\\', '/');
  const parts = partsOf(root, path.basename(file, '.rs'), tests);
  const own = parts.filter((one) => path.posix.dirname(one) === tests).map((one) => path.basename(one, '.rs'));
  const inFolder = (folder, isWanted, options = {}) => fs.readdirSync(path.join(root, folder), { withFileTypes: true, ...options })
    .filter((entry) => entry.isFile() && isWanted(entry.name))
    .map((entry) => path.join(entry.parentPath, entry.name));
  const seeds = `${tests}/seeds`;
  // The parts of what lies around the files, such as the scripts of `layout_change`. The demo is a program of its own.
  const around = fs.readdirSync(path.join(root, RUST_PROGRAM), { withFileTypes: true })
    .filter((entry) => entry.isDirectory() && !['screens', 'demo', 'end_to_end'].includes(entry.name))
    .map((entry) => `${RUST_PROGRAM}/${entry.name}`);
  const programs = [
    ...parts.map((one) => path.join(root, one)),
    // The list of all files changes with each new one, and no case with it.
    ...inFolder(RUST_PROGRAM, (name) => name !== 'screens.rs'),
    ...around.flatMap((folder) => inFolder(folder, () => true, { recursive: true })),
    ...(tests === RUST_FOLDERS.e2e ? aroundEndToEnd(root) : []),
  ];
  const files = [...new Set([
    ...programs,
    ...programs.filter(isRust).flatMap(takenIn),
    ...(fs.existsSync(path.join(root, seeds)) ? inFolder(seeds, (name) => own.some((one) => name.startsWith(one))) : []),
    ...ENGINE.filter((folder) => fs.existsSync(path.join(root, folder))).flatMap((folder) => inFolder(folder, () => true, { recursive: true })),
  ])];
  const hash = createHash('sha256');
  for (const one of files.sort()) hash.update(path.basename(one)).update(fs.readFileSync(one));
  return hash.digest('hex').slice(0, 16);
}

/** Names a program that another computer has built. */
export const BUILT_ELSEWHERE = { screens: 'PORT_SPEC_TESTS', 'end-to-end': 'PORT_SPEC_END_TO_END_TESTS' };

/** The program that plays the files of a tier. */
export const programOfTier = (root, tier) => rustProgram(root, TARGETS[tier]);

/** Builds one of the programs and gives back where it is. */
export function rustProgram(root, target = 'screens') {
  const elsewhere = process.env[BUILT_ELSEWHERE[target]];
  if (elsewhere) {
    const given = path.resolve(elsewhere);
    // An artifact of GitHub keeps no permissions.
    if (process.platform !== 'win32') fs.chmodSync(given, 0o755);
    return given;
  }
  const { status, stdout } = spawnSync('cargo', [
    'test', '-p', 'kangentic-screen-tests', '--test', target, '--no-run', '--message-format', 'json-render-diagnostics',
  ], { cwd: root, encoding: 'utf8', maxBuffer: 256 * 1024 * 1024, windowsHide: true, stdio: ['ignore', 'pipe', 'inherit'] });
  if (status !== 0) throw new Error('The program of the screen tests did not build');
  const built = stdout.split('\n').filter((line) => line.includes('"executable":"')).map((line) => JSON.parse(line));
  const program = built.find((one) => one.target.name === target)?.executable;
  if (!program) throw new Error('Cargo did not say where the program of the screen tests is');
  return program;
}

/**
 * The Chromium that `npx playwright install` put on this computer. Nearly all tests take the shell without a window, which starts sooner.
 * `chromium` is the whole browser, with parts that the shell leaves out.
 */
export function chromiumProgram(root, name = 'chromium-headless-shell') {
  const { registry } = createRequire(path.join(root, 'package.json'))('playwright-core/lib/coreBundle');
  const program = registry.registry.findExecutable(name)?.executablePath();
  if (!program || !fs.existsSync(program)) throw new Error('There is no Chromium for the screen tests. Run: npx playwright install chromium');
  return program;
}

/** Plays files, as Playwright does with the others. Each file is a line in the results as soon as it is over. */
export async function playRust({ root, program, specs, fileOf, output, workers, environment }) {
  fs.mkdirSync(output, { recursive: true });
  const list = path.join(output, `rust-files-${process.pid}.json`);
  fs.writeFileSync(list, JSON.stringify(specs.map((spec) => ({ spec, text: rustTextKey(root, path.join(root, fileOf(spec))) }))));
  const child = spawn(program, [], {
    cwd: root,
    stdio: ['ignore', 'inherit', 'inherit'],
    windowsHide: true,
    env: {
      ...process.env,
      ...environment,
      PORT_SPEC_ROOT: root,
      PORT_SPEC_FILES: list,
      PORT_SPEC_OUTPUT: output,
      PORT_SPEC_WORKERS: String(workers),
      // A whole program lives on the date of the computer.
      PORT_SPEC_DATE_SHIFT: environment.PORT_SPEC_DATE ? String(new Date(environment.PORT_SPEC_DATE).getTime() - Date.now()) : 'none',
      PORT_SPEC_CHROMIUM: chromiumProgram(root),
      // Our build of the engine has no code that reports its use. These two ask for the same.
      DO_NOT_TRACK: '1',
      DISABLE_TELEMETRY: '1',
    },
  });
  const status = await new Promise((resolve, reject) => {
    child.on('error', reject);
    child.on('exit', (code, signal) => resolve(signal ?? code));
  });
  fs.rmSync(list, { force: true });
  // 1 says that a case failed, which the lines tell.
  if (status !== 0 && status !== 1) throw new Error(`The program of the screen tests ended with ${status}`);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const folder = path.resolve(process.argv[2]);
  fs.mkdirSync(folder, { recursive: true });
  for (const target of Object.values(TARGETS)) {
    fs.copyFileSync(rustProgram(path.resolve(path.dirname(process.argv[1]), '..', '..'), target), path.join(folder, target));
  }
}
