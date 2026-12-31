// Which lines of the Rust code the tests run, and which no test does.
//
//   node scripts/port-lines.mjs run [crates]      runs the tests with counters in them, here, and keeps what they saw
//   node scripts/port-lines.mjs                   a table of all crates, from what is kept
//   node scripts/port-lines.mjs --missing [place]     each function with lines nothing runs, below a folder or in one file
//   node scripts/port-lines.mjs --not-seen [place]    each function no run compiled, for another system or for the page
//   node scripts/port-lines.mjs --changed [base]      fails on a line changed since `base` (main) that nothing runs. port-check.mjs asks
//                                                     this. What only a page runs cannot be counted, so screens are left out: `isHeld`
//   node scripts/port-lines.mjs --check [place]       fails on every line nothing runs that is not in the list
//   node scripts/port-lines.mjs --limit               fails when the tests run less of the code than `LEAST_SHARE`. GitHub asks this by night
//   node scripts/port-lines.mjs --list                says what is wrong with the list itself
//   node scripts/port-lines.mjs --clean               deletes the build of all crates with counters, tens of GB
//
// The list is tests/app/lines-not-run.json: file, function (* for the whole file), how many lines, kind and reason. Every other line needs a test.
//
// What a run saw is kept in dist/port-lines/<name>.json, with a mark of each file's content. Once a file changes, its part no longer
// counts. So the runs of this computer and of the container (`port-box.mjs lines`) are joined line by line, and a run of a few
// crates leaves the rest as it was. The code of tests does not count, wherever it lies. A crate whose own tests changed is counted
// anew. A test of another crate that ran its lines and is gone since is not noticed before that.
//
// A run of all crates builds in target/lines. A run of a few builds in target, beside the ordinary build and with the same outside
// libraries: cargo keeps what a RUSTC_WORKSPACE_WRAPPER made apart. port-check.mjs runs the crates of a branch that way.
//
// The counters are the compiler's own (-C instrument-coverage), and cargo-llvm-cov puts them into the port's crates alone. It is in the
// port's folder for tools: cargo install --locked --root <that folder> cargo-llvm-cov@0.9.4. Rust's tools for the numbers are a part of
// the compiler: rustup component add llvm-tools. A branch of a condition is counted only by the nightly compiler, so this counts lines.
//
// Tests with #[ignore] never run here (AGENTS.md).
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { toolsFolder } from './port-chromium.mjs';
import { APP, cratesOf, examplesToBuild, RUNNING_AGENT } from './port-ci/steps.mjs';
import { asRanges, changedLines, codeOfApp, fromRanges, functionsIn, joinRuns, readLcov, withoutListed } from './port-lines-code.mjs';
import { memoryGate } from './port-memory.mjs';
import { readCrates } from './port-safety.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const KEPT = path.join(ROOT, 'dist', 'port-lines');
const LIST = path.join(ROOT, 'tests', 'app', 'lines-not-run.json');
const BUILD = path.join(ROOT, 'target', 'lines');
const MOST_OUTPUT = 512 * 1024 * 1024;
/** How many of 100 lines a test runs or the list explains, at the least. It only ever goes up. On 2026-12-30 it was 89.2. */
export const LEAST_SHARE = 89;
/** The systems whose runs make the number. Each compiles lines that the other does not. */
const COUNTED_SYSTEMS = ['linux', 'win32'];
/**
 * Whether a test has to run each new line of a file. What a screen does on the page is shown by Playwright, and the page has no
 * counters. The app itself is the window, which no test here opens. What stands in for a library is held by
 * port-own-parts.mjs, which counts the tests in its page too.
 */
export function isHeld(file, { manifest }) {
  if (/^crates\/(libraries|port-tools)\//.test(file)) return false;
  return !file.startsWith('crates/app/') && !/^(dioxus|kangentic-ui-kit)\b/m.test(manifest);
}

/**
 * The crates with a changed file that no kept run of this system counted as it is now, with the tests its crate has now. `changed` is
 * from `changedHere`. Another system compiles other lines, so its run alone is not enough.
 */
export function cratesToCount({ crates, code, runs }, changed, system = process.platform) {
  const known = runs.filter(({ name }) => name === system).map(({ files }) => stillTrue(files, code));
  return crates.filter((crate) => {
    const files = crate.files.map(({ file }) => file).filter((file) => changed.get(file)?.size > 0 && code.has(file) && isHeld(file, crate) && functionsIn(code.get(file).text).length > 0);
    if (files.length === 0) return false;
    // Without a mark only another crate's tests ran it. What they left open is asked of its own crate then.
    const marks = [undefined, testsMarkOf(crate, code)];
    return files.some((file) => !known.some((seen) => seen.has(file) && marks.includes(seen.get(file).tests)));
  }).map(({ name }) => name);
}

const executable = (name) => (process.platform === 'win32' ? `${name}.exe` : name);

/** Without line ends, which Git may write another way on another system. */
export const markOf = (text) => createHash('sha1').update(text.replaceAll('\r\n', '\n')).digest('hex').slice(0, 16);

/** A mark of all test code of a crate: its files that only tests have, and the parts for tests in the others. */
export function testsMarkOf({ files }, code) {
  const texts = files.toSorted((left, right) => (left.file < right.file ? -1 : 1)).map(({ file, text }) => {
    const own = code.get(file);
    return own ? text.split('\n').filter((_, index) => own.isTest(index + 1)).join('\n') : text;
  });
  return markOf(texts.join('\n'));
}

/** `KEY=value` lines of `cargo llvm-cov show-env`. */
export function readEnvironment(text) {
  return Object.fromEntries(text.split(/\r?\n/).filter((row) => /^\w+=/.test(row)).map((row) => {
    const at = row.indexOf('=');
    return [row.slice(0, at), row.slice(at + 1).replace(/^(["'])(.*)\1$/, '$2')];
  }));
}

/** The programs in what `cargo --message-format=json` printed: test programs, examples, and the ones a test starts. */
export function programsOf(text) {
  return [...new Set(text.split('\n').filter((row) => row.startsWith('{')).map((row) => JSON.parse(row).executable).filter(Boolean))];
}

/** What a run saw of each file, as it is kept. Paths are the ones of the repo. */
export function toKeep(lcov, root, read) {
  const below = `${root.replaceAll('\\', '/').replace(/\/$/, '')}/`.toLowerCase();
  const files = {};
  for (const [name, lines] of readLcov(lcov)) {
    const full = name.replaceAll('\\', '/');
    if (!full.toLowerCase().startsWith(`${below}crates/`)) continue;
    const file = full.slice(below.length);
    const side = (ran) => asRanges([...lines].filter(([, count]) => (count > 0) === ran).map(([line]) => line));
    files[file] = { mark: markOf(read(file)), run: side(true), open: side(false) };
  }
  return files;
}

/** The files of one kept run that are the same now. */
export function stillTrue(files, code) {
  return new Map(Object.entries(files).filter(([file, { mark }]) => code.has(file) && markOf(code.get(file).text) === mark)
    .map(([file, { run, open, tests }]) => [file, { run: new Set(fromRanges(run)), open: new Set(fromRanges(open)), tests }]));
}

/**
 * The files of a run together with what was kept before. A run of a few crates sees the crates below them too, and less of those than a
 * run of all did. A file whose own crate was counted with other tests than before (`tests`) starts anew: a test that ran it can be gone.
 */
export function joinKept(before, now) {
  const joined = { ...now };
  for (const [file, old] of Object.entries(before)) {
    const seen = now[file];
    if (!seen) joined[file] = old;
    else if (seen.mark === old.mark && (seen.tests === undefined || seen.tests === old.tests)) {
      const run = new Set([...fromRanges(old.run), ...fromRanges(seen.run)]);
      joined[file] = { ...old, run: asRanges(run), open: asRanges(new Set([...fromRanges(old.open), ...fromRanges(seen.open)].filter((line) => !run.has(line)))) };
    }
  }
  return joined;
}

const kept = () => (fs.existsSync(KEPT) ? fs.readdirSync(KEPT).filter((name) => name.endsWith('.json')).map((name) => JSON.parse(fs.readFileSync(path.join(KEPT, name), 'utf8'))) : []);
const listed = () => (fs.existsSync(LIST) ? JSON.parse(fs.readFileSync(LIST, 'utf8')) : []);

/** Runs a program, shows what it says and gives back what it printed. */
function works(command, args, environment = {}, { shows = true } = {}) {
  const { status, stdout, error } = spawnSync(command, args, {
    cwd: ROOT, env: { ...process.env, ...environment }, encoding: 'utf8', maxBuffer: MOST_OUTPUT, stdio: ['ignore', shows ? 'inherit' : 'pipe', 'inherit'], windowsHide: true,
  });
  if (error) throw error;
  return { status, text: stdout ?? '' };
}

/** The same, and it gives back all of what it shows. */
function shownAndKept(command, args, environment) {
  return new Promise((done, fail) => {
    const child = spawn(command, args, { cwd: ROOT, env: { ...process.env, ...environment }, stdio: ['ignore', 'pipe', 'pipe'], windowsHide: true });
    let text = '';
    for (const [stream, out] of [[child.stdout, process.stdout], [child.stderr, process.stderr]]) {
      stream.setEncoding('utf8');
      stream.on('data', (piece) => { text += piece; out.write(piece); });
    }
    child.on('error', fail);
    child.on('close', (status) => done({ status, text }));
  });
}

/**
 * Puts the plugins of the agents beside the programs, as an installed app has them. A program in target/debug finds them in the sources
 * two folders up, and one in target/lines/debug does not.
 */
export function putPlugins(build, root = ROOT) {
  const adapters = path.join(root, 'crates', 'main', 'agent', 'adapters');
  for (const agent of fs.readdirSync(adapters)) {
    const plugin = path.join(adapters, agent, 'plugin');
    if (fs.existsSync(plugin)) fs.cpSync(plugin, path.join(build, 'debug', 'plugins', agent), { recursive: true });
  }
}

function countersOf(build) {
  const own = path.join(toolsFolder(), 'bin', executable('cargo-llvm-cov'));
  const tool = fs.existsSync(own) ? own : executable('cargo-llvm-cov');
  try {
    const text = execFileSync(tool, ['llvm-cov', 'show-env', '--no-cfg-coverage'], {
      cwd: ROOT, encoding: 'utf8', env: { ...process.env, CARGO_TARGET_DIR: build }, stdio: ['ignore', 'pipe', 'ignore'], windowsHide: true,
    });
    // As RUSTC_WRAPPER it would leave its programs under the names of the ordinary ones. The wrapper that was there stays in front.
    const { RUSTC_WRAPPER: counts, __CARGO_LLVM_COV_RUSTC_WRAPPER_PRE_EXISTING: before, ...others } = readEnvironment(text);
    // One file for each program and not for each start of it, because a test program of the app is started hundreds of times.
    return { ...others, ...(before ? { RUSTC_WRAPPER: before } : {}), RUSTC_WORKSPACE_WRAPPER: counts, CARGO_TARGET_DIR: build, LLVM_PROFILE_FILE: path.join(build, 'profiles', '%8m.profraw') };
  } catch (error) {
    throw new Error(`port-lines: cargo-llvm-cov does not run (${error.code ?? error.message}). Install it: cargo install --locked --root "${toolsFolder()}" cargo-llvm-cov@0.9.4`);
  }
}

function numbersTool(name) {
  const library = execFileSync('rustc', ['--print', 'target-libdir'], { cwd: ROOT, encoding: 'utf8' }).trim();
  const tool = path.join(library, '..', 'bin', executable(name));
  if (!fs.existsSync(tool)) throw new Error(`port-lines: ${name} is not there. Run: rustup component add llvm-tools`);
  return tool;
}

/**
 * Builds and runs the tests of the crates, or of all, and keeps what they saw as `name`. `forTests` goes to the test programs. The
 * answer is whether all tests passed, what they said, and the file.
 */
export async function measure({ crates = [], name = process.platform, features = [], forTests = [], environment = {}, offline = false, build = crates.length === 0 ? BUILD : path.join(ROOT, 'target') } = {}) {
  const [profdata, cov] = ['llvm-profdata', 'llvm-cov'].map(numbersTool);
  const counters = { ...countersOf(build), ...environment };
  const { packages } = JSON.parse(execFileSync('cargo', ['metadata', '--no-deps', '--format-version', '1', ...(offline ? ['--offline'] : [])], { cwd: ROOT, encoding: 'utf8', maxBuffer: MOST_OUTPUT }));
  const chosen = crates.length === 0 ? packages : packages.filter((one) => crates.some((crate) => [crate, `kangentic-${crate}`].includes(one.name)));
  if (chosen.length < crates.length) throw new Error(`port-lines: not every one of these is a crate: ${crates.join(' ')}`);
  const selected = crates.length === 0 ? ['--workspace'] : chosen.flatMap((one) => ['-p', one.name]);
  const options = [...(offline ? ['--offline', '--locked'] : []), ...features];
  const examples = examplesToBuild(cratesOf(chosen, ROOT));
  // Taken before the tests run, because a file may change meanwhile.
  const names = new Set(chosen.map(({ name: crate }) => crate));
  const all = readCrates(ROOT);
  const code = codeOfApp(all.flatMap(({ files }) => files));
  const own = all.filter((crate) => names.has(crate.name)).map((crate) => ({ files: crate.files, tests: testsMarkOf(crate, code) }));
  const profiles = path.join(build, 'profiles');
  fs.rmSync(profiles, { recursive: true, force: true });
  fs.mkdirSync(profiles, { recursive: true });
  memoryGate()();

  const asJson = '--message-format=json-render-diagnostics';
  const programs = [];
  const builds = [['test', ...options, ...selected, '--tests', '--no-run', asJson]];
  // Its tests start the app's program, which counts too, and that one puts the program of a host on it.
  const itStarts = [APP, 'kangentic-remote-host-program'].filter((crate) => !names.has(crate)).flatMap((crate) => ['-p', crate]);
  if (names.has(RUNNING_AGENT)) builds.push(['build', ...options, ...selected, ...itStarts, '--tests', '--bins', asJson]);
  if (examples.length > 0) builds.push(['build', ...options, ...selected, ...examples.flatMap((example) => ['--example', example]), asJson]);
  for (const args of builds) {
    const { status, text } = works('cargo', args, counters, { shows: false });
    if (status !== 0) throw new Error('port-lines: the tests do not compile. The reason is above');
    programs.push(...programsOf(text));
  }
  if (build === BUILD) putPlugins(build);
  const started = Date.now();
  const { status, text: said } = await shownAndKept('cargo', ['test', ...options, ...selected, '--tests', '--no-fail-fast', ...(forTests.length > 0 ? ['--', ...forTests] : [])], counters);
  console.log(`== tests with counters: ${status === 0 ? 'passed' : 'FAILED'} in ${Math.round((Date.now() - started) / 1000)} s`);
  // Rust ends such a program with ExitProcess there, and the counters are written only at a normal end.
  if (status !== 0 && process.platform === 'win32') console.log('== a program with a failed test leaves no counters on Windows, so its lines count as not run. Mend it and run its crate again');

  // In files, because Windows allows 32,000 characters in a command.
  const inBuild = (file) => path.join(profiles, file);
  const raw = fs.readdirSync(profiles).filter((file) => file.endsWith('.profraw')).map((file) => path.join(profiles, file));
  fs.writeFileSync(inBuild('profiles.txt'), raw.join('\n'));
  if (works(profdata, ['merge', '--sparse', '--failure-mode=all', `--input-files=${inBuild('profiles.txt')}`, '-o', inBuild('all.profdata')]).status !== 0) throw new Error('port-lines: the counters could not be read');
  const quoted = (text) => `"${text.replaceAll('\\', '/')}"`;
  const [first, ...others] = programs;
  fs.writeFileSync(inBuild('programs.txt'), [quoted(first), ...others.map((program) => `--object=${quoted(program)}`)].join('\n'));
  const exported = works(cov, ['export', '--format=lcov', `--instr-profile=${inBuild('all.profdata')}`, '--ignore-filename-regex=[/\\\\](registry|rustc|toolchains)[/\\\\]', `@${inBuild('programs.txt')}`], {}, { shows: false });
  if (exported.status !== 0) throw new Error('port-lines: the counters fit no program');

  fs.rmSync(profiles, { recursive: true, force: true });
  fs.mkdirSync(KEPT, { recursive: true });
  const file = path.join(KEPT, `${name}.json`);
  const files = toKeep(exported.text, ROOT, (one) => fs.readFileSync(path.join(ROOT, one), 'utf8'));
  // A file no system here compiles was looked at as well, and a crate with one need not run again for it.
  for (const { files: those, tests } of own) for (const { file: one, text } of those) files[one] = { ...(files[one] ?? { mark: markOf(text), run: '', open: '' }), tests };
  const before = crates.length > 0 && fs.existsSync(file) ? JSON.parse(fs.readFileSync(file, 'utf8')).files : {};
  const joined = joinKept(before, files);
  const commit = execFileSync('git', ['-C', ROOT, 'rev-parse', 'HEAD'], { encoding: 'utf8' }).trim();
  fs.writeFileSync(file, `${JSON.stringify({ name, commit, at: new Date().toISOString(), files: joined })}\n`);
  console.log(`== kept in ${path.relative(ROOT, file)}: ${Object.keys(joined).length} files, from ${programs.length} programs`);
  return { passed: status === 0, said, file };
}

/** What is known of the code as it is now. */
export function look() {
  const crates = readCrates(ROOT);
  const code = codeOfApp(crates.flatMap(({ files }) => files));
  const runs = kept();
  return { crates, code, runs, joined: joinRuns(code, runs.map(({ files }) => stillTrue(files, code))) };
}

/** The files at a place: a folder or one file, with either kind of slash. A place without any is a mistake, and not a good answer. */
export function filesAt(files, place) {
  if (place === undefined) return new Set(files);
  const wanted = place.replaceAll('\\', '/').replace(/^\.\//, '').replace(/\/$/, '');
  const found = new Set([...files].filter((file) => file === wanted || file.startsWith(`${wanted}/`)));
  if (found.size === 0) throw new Error(`port-lines: there is no code of the app at ${place}`);
  return found;
}

/** The lines of each function, one row each. */
export function rowsOf(file, lines) {
  return [...Map.groupBy(lines, ({ name }) => name)].map(([name, those]) => `${file}: ${name}: ${asRanges(those.map(({ line }) => line))}`);
}

function table({ crates, joined, runs }) {
  const { left } = withoutListed(joined, listed());
  const count = (files, of) => files.reduce((sum, file) => sum + of(file), 0);
  const rows = crates.map(({ name, files }) => {
    const own = files.map(({ file }) => file).filter((file) => joined.has(file));
    const [run, open] = [count(own, (file) => joined.get(file).run.size), count(own, (file) => joined.get(file).open.length)];
    return { name, run, open, unlisted: count(own, (file) => left.get(file)?.length ?? 0), notSeen: count(own, (file) => joined.get(file).notSeen.length) };
  }).filter(({ run, open, notSeen }) => run + open + notSeen > 0);
  const total = rows.reduce((sum, row) => Object.fromEntries(Object.entries(sum).map(([key, value]) => [key, key === 'name' ? value : value + row[key]])), { name: 'all', run: 0, open: 0, unlisted: 0, notSeen: 0 });
  const share = ({ run, open }) => (run + open === 0 ? '-' : `${(Math.floor((1000 * run) / (run + open)) / 10).toFixed(1)}%`);
  const width = Math.max(...rows.map(({ name }) => name.length));
  for (const run of runs) console.log(`${run.name}: commit ${run.commit.slice(0, 10)}, ${run.at}, ${Object.keys(run.files).length} files`);
  console.log(`${'crate'.padEnd(width)}   lines    share  not run  not in the list  functions not seen`);
  for (const row of [...rows.sort((left, right) => right.open - left.open), total]) {
    console.log(`${row.name.padEnd(width)}  ${`${row.run + row.open}`.padStart(6)}  ${share(row).padStart(7)}  ${`${row.open}`.padStart(7)}  ${`${row.unlisted}`.padStart(15)}  ${`${row.notSeen}`.padStart(18)}`);
  }
}

/**
 * Whether enough of the code is run. Without a whole run of both systems at this very commit there is no number, and that fails too.
 */
export function answerForLimit({ joined, left, runs, commit, least = LEAST_SHARE }) {
  const missing = COUNTED_SYSTEMS.filter((system) => !runs.some((run) => run.name === system && run.commit === commit));
  if (missing.length > 0) return { isGood: false, says: `there is no count of ${missing.join(' and ')} at commit ${commit.slice(0, 10)}` };
  const count = (sizes) => sizes.reduce((sum, size) => sum + size, 0);
  const all = count([...joined.values()].map(({ run, open }) => run.size + open.length));
  if (all === 0) return { isGood: false, says: 'the counts hold no line of the app' };
  const open = count([...left.values()].map((lines) => lines.length));
  // Rounded down, so 85.99 is not 86.
  const share = Math.floor((1000 * (all - open)) / all) / 10;
  const says = `${share.toFixed(1)}% of ${all} lines are run by a test or in the list, and ${least}% is the least`;
  return { isGood: share >= least, says: share >= least + 1 ? `${says}. Raise LEAST_SHARE in scripts/port-lines.mjs to ${Math.floor(share)}` : says };
}

/** Lines changed since `base` that no run ran, as rows. `isMine` chooses the files. */
export function openAmongChanged({ joined, list, changed, isMine = () => true }) {
  const { left } = withoutListed(joined, list);
  return [...left].filter(([file]) => changed.has(file) && isMine(file))
    .flatMap(([file, lines]) => rowsOf(file, lines.filter(({ line }) => changed.get(file).has(line))));
}

/** The functions with a changed line that no run compiled, as rows. */
export function notSeenAmongChanged({ joined, changed, isMine = () => true }) {
  return [...joined].filter(([file]) => changed.has(file) && isMine(file)).flatMap(([file, { notSeen }]) => notSeen
    .filter(({ first, last }) => [...changed.get(file)].some((line) => line >= first && line <= last)).map(({ name, first, last }) => `${file}: ${name}: ${first}-${last}`));
}

/** What `--changed` says, and whether it is good. A function no run compiled is only named: it may be for another system. */
export function answerForChanged({ rows, uncounted, problems, notSeen }) {
  const says = [
    ...(uncounted.length > 0 ? [`changed after they were counted. Run: node scripts/port-lines.mjs run ${uncounted.join(' ')}`] : []),
    ...rows.map((row) => `no test runs ${row}`),
    ...(rows.length > 0 ? ['write the test. A line that only a test in the container runs, or that nothing can run, gets a row in tests/app/lines-not-run.json with its reason'] : []),
    ...problems.map((problem) => `tests/app/lines-not-run.json: ${problem}`),
    ...notSeen.map((row) => `no run compiled ${row}. That is fine for another system, a feature or what the compiler works out. Else no test uses it`),
  ];
  return { says, isGood: rows.length + uncounted.length + problems.length === 0 };
}

/** The lines this checkout changed since `base`. A file Git does not know yet is new as a whole. */
export function changedHere(base) {
  const git = (...args) => execFileSync('git', ['-C', ROOT, ...args], { encoding: 'utf8', maxBuffer: MOST_OUTPUT });
  const mergeBase = git('merge-base', base, 'HEAD').trim();
  // A user can set other letters before the paths, or none. Without -l0 Git looks for no more than 1000 files that moved.
  const changed = changedLines(git('diff', '--unified=0', '--no-color', '--no-ext-diff', '--find-renames', '-l0', '--src-prefix=a/', '--dst-prefix=b/', mergeBase, '--', 'crates'));
  for (const file of git('ls-files', '--others', '--exclude-standard', '-z', '--', 'crates').split('\0').filter((one) => one.endsWith('.rs'))) {
    const count = fs.readFileSync(path.join(ROOT, file), 'utf8').split('\n').length;
    changed.set(file, new Set(Array.from({ length: count }, (_, index) => index + 1)));
  }
  return changed;
}

async function main([what, ...rest]) {
  if (what === 'run') return (await measure({ crates: rest })).passed ? 0 : 1;
  if (what === '--clean') {
    fs.rmSync(BUILD, { recursive: true, force: true });
    return 0;
  }
  const seen = look();
  if (seen.runs.length === 0 && !['--changed', '--list'].includes(what)) throw new Error('port-lines: nothing is kept yet. Start with: node scripts/port-lines.mjs run');
  if (what === undefined) {
    table(seen);
    return 0;
  }
  const [place] = rest;
  if (what === '--not-seen') {
    const here = filesAt(seen.joined.keys(), place);
    for (const [file, { notSeen }] of seen.joined) if (here.has(file)) for (const { name, first, last } of notSeen) console.log(`${file}:${first}-${last}: ${name}`);
    return 0;
  }
  const list = listed();
  const { left, problems } = withoutListed(seen.joined, list);
  if (what === '--list') {
    for (const problem of problems) console.error(`port-lines: tests/app/lines-not-run.json: ${problem}`);
    return problems.length === 0 ? 0 : 1;
  }
  if (what === '--limit') {
    const commit = execFileSync('git', ['-C', ROOT, 'rev-parse', 'HEAD'], { encoding: 'utf8' }).trim();
    const { isGood, says } = answerForLimit({ joined: seen.joined, left, runs: seen.runs, commit });
    console.log(`port-lines: ${isGood ? '' : 'FAILED: '}${says}`);
    return isGood ? 0 : 1;
  }
  if (what === '--missing' || what === '--check') {
    const here = filesAt(seen.joined.keys(), place);
    const rows = [...left].filter(([file]) => here.has(file)).flatMap(([file, lines]) => rowsOf(file, lines));
    for (const row of rows) console.log(row);
    if (what === '--missing') return 0;
    for (const problem of problems) console.error(`port-lines: ${problem}`);
    console.log(`port-lines: ${rows.length === 0 ? 'every line is run by a test or in the list' : `${rows.length} functions have lines that nothing runs and that are not in tests/app/lines-not-run.json`}`);
    return rows.length + problems.length === 0 ? 0 : 1;
  }
  if (what === '--changed') {
    const changed = changedHere(place ?? 'main');
    const held = new Set(seen.crates.flatMap((crate) => crate.files.map(({ file }) => file).filter((file) => isHeld(file, crate))));
    const among = { joined: seen.joined, changed, isMine: (file) => held.has(file) };
    const { says, isGood } = answerForChanged({
      rows: openAmongChanged({ ...among, list }), uncounted: cratesToCount(seen, changed), problems, notSeen: notSeenAmongChanged(among),
    });
    for (const line of says) console.error(`port-lines: ${line}`);
    return isGood ? 0 : 1;
  }
  console.error('port-lines: use run [crates], --missing [place], --not-seen [place], --changed [base], --check [place], --limit, --list, --clean or nothing');
  return 2;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    process.exitCode = await main(process.argv.slice(2));
  } catch (error) {
    console.error(error instanceof Error ? error.message : String(error));
    process.exitCode = 2;
  }
}
