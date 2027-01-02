// Runs one job of .github/workflows/rust-ci.yml. The same command plays a failed job again on a computer of a person.
//
//   node scripts/port-ci.mjs checks            format, licenses, and the tests of the scripts, rules, docs and workflows
//   node scripts/port-ci.mjs clippy [part] [names]
//                                              for the `programs`, for the `page`, or for both when it names neither
//   node scripts/port-ci.mjs tests <group> [2/3] [names]
//                                              the tests of a group of crates, screens or core, or a part of them. `tools` are those of
//                                              the app with its tools for developers.
//                                              Names of crates leave out the others, and what is none of the group is passed over
//   node scripts/port-ci.mjs page              builds the page of the screen tests, and puts it in dist/port-ci/page
//   node scripts/port-ci.mjs screen-program    builds the program of the screen tests in Rust into dist/port-ci/screen-program
//   node scripts/port-ci.mjs screens <2/6>     the second of six parts of the screen tests, on that page and with that program
//   node scripts/port-ci.mjs app-page          builds the page that the program shows into dist/port-ci/app-page, for the end to end tests
//   node scripts/port-ci.mjs programs          builds the programs of those tests into dist/port-ci/programs. On Linux only
//   node scripts/port-ci.mjs canvas-page       builds the page that shows canvases into dist/port-ci/app-page
//   node scripts/port-ci.mjs app-pages         builds these two pages side by side
//   node scripts/port-ci.mjs original          builds the frozen Electron code into .vite/build, where the end to end tests look for it
//   node scripts/port-ci.mjs end-to-end <2/10> the second of ten parts of the end to end tests, in the test container
//   node scripts/port-ci.mjs macos [names]     compiles all crates, or some, on a Mac and builds no program
//   node scripts/port-ci.mjs lines             counts the lines that the tests run on Windows, for scripts/port-lines.mjs. The container counts Linux
//   node scripts/port-ci.mjs own-parts [parts] the tests of our own parts in crates/libraries, those in a page too, and whether they run each line
//   node scripts/port-ci.mjs breaks            breaks what landed in the last day, in the container, and names what no test noticed
//   node scripts/port-ci.mjs electron-screens <1/4>
//                                              a part of the screen tests on the page of the frozen Electron app
//   node scripts/port-ci.mjs electron-end-to-end <1/4>
//                                              the same for the end to end tests, in the test container
//   node scripts/port-ci.mjs installer         builds the installer of Windows or macOS with screens that `screens --small` left. The container builds
//                                              those of Linux: node scripts/port-box.mjs package
//   node scripts/port-ci.mjs phone             builds the program that lets a phone connect after an update into dist/port-ci/phone
//   node scripts/port-ci.mjs window [parts]    the app's real window on Windows (scripts/port-ci/window.mjs). The page is built before
//   node scripts/port-ci.mjs desktop           says whether the desktop repo's main still merges. It never fails
//
//   node scripts/port-ci.mjs crates [2/3] <names>
//                                              clippy and the tests of a few crates, or of a part of them
//   node scripts/port-ci.mjs proof <2/4> <names>
//                                              plays the second of four parts of the proof that files in Rust can take the place of those in
//                                              TypeScript (scripts/port-spec/same-tests.mjs). `list` in place of the part joins what all found
//   node scripts/port-ci.mjs new-lines         whether a test runs each line that this branch changed. On Windows only
//   node scripts/port-ci.mjs specs <files>     a few screen files. It builds the page when there is none
//   node scripts/port-ci.mjs chosen            what a run by hand asks for, from RUN, NAMES and PART
//
//   node scripts/port-ci.mjs libraries         builds the outside libraries of all jobs, and nothing of ours, for the cache
//   node scripts/port-ci.mjs ours              compiles our crates, without the programs, for the cache of sccache
//   node scripts/port-ci.mjs sccache           fetches sccache, starts it, and tells the next steps of the job to use it
//   node scripts/port-ci.mjs drop-unused       takes out of its folder what this job did not use, before that is saved
//   node scripts/port-ci.mjs rust              installs the compiler that the test container has
//   node scripts/port-ci.mjs tools             fetches what builds the page, on Linux
//   node scripts/port-ci.mjs packages          prints the Linux packages that the test container has too
//   node scripts/port-ci.mjs install-packages  installs them, from the cache when they are there
//   node scripts/port-ci.mjs keep-packages     fetches them for the cache
//   node scripts/port-ci.mjs seconds <files>   writes scripts/port-ci/seconds.json from cases.jsonl files of port-spec.mjs, and from logs
//
// The last job, which waits for all others, is scripts/port-ci/gate.mjs.
//
// The tests with #[ignore] and the end to end tests are not here: they start agents, so they run in the test container with
// `node scripts/port-box.mjs ignored` and `specs`. No command here passes --ignored on.
//
// A step that failed does not stop the others, but for a build that the rest needs. Why it failed comes at the end.
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { isEntrypoint } from './lib/is-entrypoint.mjs';
import { toCountAgain } from './port-check-base.mjs';
import { testCount, whyItFailed } from './port-check-output.mjs';
import { toolsFolder } from './port-chromium.mjs';
import { annotate } from './port-ci/annotate.mjs';
import { dropUnused, makeFront } from './port-ci/before-sccache.mjs';
import { desktopMerge } from './port-ci/desktop.mjs';
import { brokenLibraries, librarySteps, makeRefuser, ownSteps } from './port-ci/libraries.mjs';
import { macosSteps } from './port-ci/macos.mjs';
import { addedLines, callsBrowser, chooseFiles, isInContainer, judge, shareOfNight } from './port-ci/mutants.mjs';
import { computerLine, meterLine, openMeter } from './port-ci/meter.mjs';
import { brokenCrates } from './port-ci/ours.mjs';
import { installPackages, keepPackages } from './port-ci/packages.mjs';
import { BUILD, keepPrograms, programFiles } from './port-ci/programs.mjs';
import { programShards, proofShards, readSeconds, screenShards, writeSeconds } from './port-ci/screens.mjs';
import {
  APP, buildEnvironment, checkSteps, CLIPPY_PARTS, clippyOf, clippySteps, CORE, cratesIn, cratesInPart, cratesOf, namedCrates, recordingSteps, testSteps, TOOLS_GROUP, toolsSteps, WITH_TOOLS,
} from './port-ci/steps.mjs';
import { windowSteps } from './port-ci/window.mjs';
import { ChangedFile, fetchBindgen, fetchBundler, fetchLineCounter, fetchSccache, fetchTools } from './port-ci/tools.mjs';
import { IN_PARTS } from './port-box/inside.mjs';
import { changedHere, cratesToCount, look } from './port-lines.mjs';
import { HELD } from './port-own-parts.mjs';
import { bindgenPlace } from './port-page-tests.mjs';
import { CANVAS_SPECS, allSpecs, readGroups } from './port-spec/files.mjs';
import { pairOf } from './port-spec/proof.mjs';
import { isRust, TARGETS } from './port-spec/rust-screens.mjs';
import { parseShardArgument } from './ui-shard-plan.mjs';

/** On Linux GitHub's checkout stands at the place of the test container too, so both can use one cache. The job says where. */
const ROOT = process.env.PORT_CI_ROOT || path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const PAGE = path.join(ROOT, 'dist', 'port-ci', 'page');
const APP_PAGE = path.join(ROOT, 'dist', 'port-ci', 'app-page');
const CANVAS_PAGE = path.join(APP_PAGE, 'viewer');
const TEST_PROGRAMS = path.join(ROOT, 'dist', 'port-ci', 'screen-program');
const SCREEN_PROGRAM = path.join(TEST_PROGRAMS, TARGETS.ui);
const PROGRAMS_FOLDER = path.join(ROOT, 'dist', 'port-ci', 'programs');
const PROOF = path.join(ROOT, 'dist', 'port-ci', 'proof');

/** The packages that setup.sh of the test container installs, so there is one list. */
export function linuxPackages(setup) {
  const block = /^apt-get install (?:.*\\\n)+.*$/m.exec(setup.replaceAll('\r\n', '\n'));
  const words = block ? block[0].replaceAll('\\\n', ' ').split(/\s+/).slice(2).filter((word) => word !== '' && !word.startsWith('-')) : [];
  if (words.length === 0) throw new Error('scripts/port-box/setup.sh no longer has its list of packages in the shape this reads');
  return words;
}

/** The compiler of the test container, so there is one version. */
export function rustVersion(setup) {
  const version = /^RUST=(\d+\.\d+\.\d+)\r?$/m.exec(setup)?.[1];
  if (!version) throw new Error('scripts/port-box/setup.sh no longer says RUST=<version>');
  return version;
}

const readSetup = () => fs.readFileSync(path.join(ROOT, 'scripts', 'port-box', 'setup.sh'), 'utf8');
const hasRecorder = (file) => fs.existsSync(path.join(ROOT, file));

const metadata = () => JSON.parse(execFileSync('cargo', ['metadata', '--no-deps', '--format-version', '1'], { cwd: ROOT, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 }));
const crates = () => cratesOf(metadata().packages, ROOT);

/** Runs a program and gives back its status and what it printed. `isQuiet` keeps that for the end. */
export function run({ command, args, environment = {} }, isQuiet) {
  return new Promise((resolve) => {
    const program = command === 'node' ? process.execPath : command;
    const child = spawn(program, args, { cwd: ROOT, stdio: ['ignore', 'pipe', 'pipe'], windowsHide: true, env: { ...buildEnvironment(), ...environment } });
    let text = '';
    for (const [stream, out] of [[child.stdout, process.stdout], [child.stderr, process.stderr]]) {
      stream.setEncoding('utf8');
      stream.on('data', (piece) => {
        text += piece;
        if (!isQuiet) out.write(piece);
      });
    }
    child.on('error', (error) => resolve({ status: null, text: `${text}${error.message}\n` }));
    child.on('close', (status) => resolve({ status, text }));
  });
}

/** Runs the steps in their order. Neighbours that say `besideOthers` run several at once. Gives back those that failed. */
export async function play(steps, { runStep = run, say = console.log, atOnce = os.availableParallelism(), now = Date.now } = {}) {
  const failures = [];
  const one = async (step) => {
    say(`== ${step.label}`);
    const started = now();
    const { status, text } = await runStep(step, step.besideOthers === true);
    say(`== ${step.label}: ${status === 0 ? 'passed' : 'FAILED'} in ${Math.round((now() - started) / 1000)} s${testCount(text)}`);
    if (status !== 0) failures.push({ label: step.label, text });
    return status === 0;
  };
  for (let place = 0; place < steps.length;) {
    if (!steps[place].besideOthers) {
      const passed = await one(steps[place]);
      if (!passed && steps[place].stopsTheRest) return failures;
      place += 1;
      continue;
    }
    const waiting = [];
    while (steps[place]?.besideOthers) waiting.push(steps[place++]);
    const work = async () => { while (waiting.length > 0) await one(waiting.shift()); };
    await Promise.all(Array.from({ length: Math.max(1, atOnce) }, work));
  }
  return failures;
}

const hasPage = () => fs.existsSync(path.join(PAGE, 'index.html'));
const hasCanvasPage = () => fs.existsSync(CANVAS_PAGE);
const hasScreenProgram = () => fs.existsSync(SCREEN_PROGRAM);

/** `program` is the one with the tests in Rust. Without it port-spec.mjs builds them, so no test plays that is older than its file. */
const playScreens = (label, files, program = null) => play([{
  label,
  command: 'node',
  args: ['scripts/port-spec.mjs', ...files, '--whole', '--devtools'],
  // The list of what is left out asks which page this is. port-spec.mjs sets it only when it builds one itself.
  environment: {
    PORT_SPEC_PAGE: PAGE, CARGO_PROFILE_WASM_CHECK_DEBUG_ASSERTIONS: 'true', ...(hasCanvasPage() ? { PORT_SPEC_VIEWER: CANVAS_PAGE } : {}),
    ...(program ? { PORT_SPEC_TESTS: program } : {}),
  },
}]);

async function screens(words) {
  const { shardIndex, shardTotal } = parseShardArgument(words[0]);
  const { files, seconds } = screenShards(ROOT, shardTotal)[shardIndex - 1];
  if (files.length === 0) throw new Error(`Part ${words[0]} has no file, and a run with nothing in it would pass.`);
  if (!hasPage()) throw new Error('There is no page in dist/port-ci/page. Run: node scripts/port-ci.mjs page');
  // Without it port-spec.mjs would build one, which needs a compiler.
  if (files.some((file) => CANVAS_SPECS.includes(file)) && !hasCanvasPage()) throw new Error('There is no page in dist/port-ci/app-page/viewer. Run: node scripts/port-ci.mjs canvas-page');
  if (files.some(isRust) && !hasScreenProgram()) throw new Error('There is no program in dist/port-ci/screen-program. Run: node scripts/port-ci.mjs screen-program');
  console.log(`== ${files.length} files, about ${Math.round(seconds)} seconds of cases`);
  return playScreens(`screen tests, part ${words[0]}`, files, hasScreenProgram() ? SCREEN_PROGRAM : null);
}

async function specs(words) {
  if (words.length === 0) throw new Error('Name at least one screen file');
  const failures = hasPage() ? [] : await page();
  return failures.length > 0 ? failures : playScreens('screen tests', words);
}

/** The specs are shared by both apps. One that was changed until it no longer tells what 0.74.0 does fails here and nowhere else. */
function electronScreens(words) {
  const { shardIndex, shardTotal } = parseShardArgument(words[0]);
  const { files } = screenShards(ROOT, shardTotal)[shardIndex - 1];
  if (files.length === 0) throw new Error(`Part ${words[0]} has no file, and a run with nothing in it would pass.`);
  return play([{ label: `screen tests of the Electron app, part ${words[0]}`, command: 'node', args: ['scripts/port-spec.mjs', ...files, '--original', '--whole', '--devtools'] }]);
}

/** The page with the tools for developers, which the terminal files and `npm run test:screens` play. */
const page = () => play([{ label: 'the page of the screen tests', command: 'node', args: ['scripts/port-ci/page.mjs', 'tests', PAGE], stopsTheRest: true }]);

/** The screen tests and the end to end tests that are written in Rust, each as one program for all parts. */
const screenProgram = () => play([{ label: 'the programs of the tests in Rust', command: 'node', args: ['scripts/port-spec/rust-screens.mjs', TEST_PROGRAMS] }]);

/** A part of the proof, or `list`. A file that differs makes only the list red, so a red part is one that could not play. */
function proof([part, ...words]) {
  const known = { specs: allSpecs(ROOT), groups: readGroups(ROOT) };
  const pairs = words.map((word) => pairOf(word, known));
  if (pairs.length === 0) throw new Error('Name at least one file that is there in both kinds');
  if (part === 'list') return play([{ label: 'each file is proven', command: 'node', args: ['scripts/port-spec/same-tests.mjs', ...new Set(pairs.map((pair) => pair.old)), '--join', PROOF] }]);

  const { shardIndex, shardTotal } = parseShardArgument(part);
  const { files, seconds } = proofShards(ROOT, pairs.map((pair) => pair.old), shardTotal)[shardIndex - 1];
  if (files.length === 0) {
    console.log(`== part ${part} has no file, because there are fewer files than parts`);
    return [];
  }
  console.log(`== ${files.length} files, about ${Math.round(seconds)} seconds of cases in one play`);
  withTestProgram();
  const status = statusOf(['scripts/port-box.mjs', 'proof', ...files]) ?? 1;
  const found = path.join(ROOT, 'dist', 'port-box', 'proof.json');
  if (status !== 0 || !fs.existsSync(found)) return [{ label: `proof, part ${part}`, text: 'The container could not play it. It says why, in the log\n' }];
  fs.mkdirSync(PROOF, { recursive: true });
  fs.copyFileSync(found, path.join(PROOF, `part-${shardIndex}.json`));
  return [];
}

/** The page the program shows, in the folder that port-box.mjs takes it from. */
const APP_PAGE_STEP = { label: 'the page of the app', command: 'node', args: ['scripts/port-ci/page.mjs', 'app', path.join(APP_PAGE, 'screens')] };
const appPage = () => play([APP_PAGE_STEP]);

/** Without a page inside: the tests play it from its folder. The build of the app then puts an empty one there. */
async function programs() {
  if (process.platform !== 'linux') throw new Error('The programs are for the test container, so only Linux builds them');
  const failures = await play([{ label: 'the programs of the end to end tests', command: 'cargo', args: BUILD }]);
  if (failures.length > 0) return failures;
  const { packages, target_directory: target } = metadata();
  const files = programFiles(packages);
  console.log(`== ${files.join(', ')}: ${keepPrograms(files, path.join(target, 'debug'), PROGRAMS_FOLDER)} MB`);
  return failures;
}

/** It never changes, and each part of the end to end tests would build it anew. */
const original = () => play([{ label: 'the frozen Electron code', command: 'node', args: ['scripts/build.js'] }]);

/** The page that shows an agent's canvases. It lies beside the other one there, and has screen files of its own. */
const CANVAS_PAGE_STEP = { label: 'the page for canvases', command: 'cargo', args: ['run', '-p', 'kangentic-artifact-page', '--example', 'build-page', '--', CANVAS_PAGE] };
const canvasPage = () => play([CANVAS_PAGE_STEP]);

/** Each in a target folder of its own, because Cargo lets one build at a time into a folder. */
export const appPagesSteps = () => [
  { ...APP_PAGE_STEP, besideOthers: true },
  { ...CANVAS_PAGE_STEP, besideOthers: true, environment: { CARGO_TARGET_DIR: path.join(ROOT, 'target', 'canvas-page') } },
];
const appPages = () => play(appPagesSteps());

/** Puts the end to end tests in Rust beside the programs they start, from where the container takes them all. */
function withTestProgram() {
  const [from, to] = [TEST_PROGRAMS, PROGRAMS_FOLDER].map((folder) => path.join(folder, TARGETS.e2e));
  if (fs.existsSync(PROGRAMS_FOLDER)) fs.copyFileSync(from, to);
}

/** Container and all. It says itself why a file failed. `more` are switches of port-box.mjs. */
function endToEnd(words, more = []) {
  const { shardIndex, shardTotal } = parseShardArgument(words[0]);
  const { files, seconds } = programShards(ROOT, shardTotal)[shardIndex - 1];
  if (files.length === 0) throw new Error(`Part ${words[0]} has no file, and a run with nothing in it would pass.`);
  console.log(`== ${files.length} files, about ${Math.round(seconds)} seconds of cases`);
  withTestProgram();
  return statusOf(['scripts/port-box.mjs', 'specs', ...files, ...more]) ?? 1;
}

/** The measured seconds, and for some crates more. */
const withMore = (known, more) => ({ ...known, ...Object.fromEntries(Object.entries(more).map(([name, seconds]) => [name, (known[name] ?? 0) + seconds])) });

/**
 * What these take on Windows on top of their tests: compiled as for users, and once more with their tools for developers. The number of
 * the core is two compiles of 140 seconds and its tests once more.
 */
const TWICE_SECONDS = { [APP]: 435, [CORE]: 370 };

/** Clippy, tests and recordings of the named crates that are in this part. Few crates in many parts leave one empty, and it says so. */
export function crateSteps(named, { part = '1/1', known = {}, hasRecorderFor = hasRecorder } = {}) {
  const those = cratesInPart(named, part, withMore(known, TWICE_SECONDS));
  return those.length === 0 ? [] : [...clippyOf(those), ...testSteps(those), ...recordingSteps(those, hasRecorderFor)];
}

function cratesHere(words) {
  const part = isPart(words[0]) ? words.shift() : '1/1';
  const steps = crateSteps(namedCrates(words, crates()), { part, known: readSeconds(ROOT).crates });
  if (steps.length === 0) console.log(`== none of the named crates is in part ${part}`);
  return play(steps);
}

const MAIN = 'origin/main';
const CHANGED_LINES = ['scripts/port-lines.mjs', '--changed', MAIN];
const countStep = (label, names) => ({ label: `tests with counters, ${names.length} ${label}`, command: 'node', args: ['scripts/port-lines.mjs', 'run', ...names] });

/** The lines still open after the crates with new lines were counted. What it prints names them. */
const linesStillOpen = () => {
  const { status, stderr } = spawnSync(process.execPath, CHANGED_LINES, { cwd: ROOT, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
  return status === 1 ? stderr : '';
};

/** As port-check.mjs has it: the crates with new lines first, and then those that use a crate with a line that is still open. */
export async function newLines({ counted, members, stillOpen = linesStillOpen, playSteps = play }) {
  if (counted.length > 0) {
    const failures = await playSteps([
      { label: 'the tools that read the counters', command: 'rustup', args: ['component', 'add', 'llvm-tools'], stopsTheRest: true },
      countStep('crates with new lines', counted),
    ]);
    if (failures.length > 0) return failures;
    const more = toCountAgain({ open: stillOpen(), members, counted });
    if (more.length > 0) {
      const failuresOfOthers = await playSteps([countStep('crates that may run the lines still open', more)]);
      if (failuresOfOthers.length > 0) return failuresOfOthers;
    }
  }
  return playSteps([{ label: 'each new line is run by a test', command: 'node', args: CHANGED_LINES }]);
}

async function newLinesHere() {
  if (process.platform !== 'win32') throw new Error('The counter that this fetches is for Windows');
  await fetchLineCounter(path.join(toolsFolder(), 'bin'));
  return newLines({ counted: cratesToCount(look(), changedHere(MAIN)), members: new Map(crates().map((member) => [member.name, member])) });
}

/** What compiling these takes on Windows, on top of their tests. Each is compiled when all it is built from is, with nothing left to do beside it. */
const COMPILE_SECONDS = { [APP]: 160, [CORE]: 140 };

/** The names are those of a whole change, so a group can hold none of them. Then there is nothing to do, and it says so. */
export function groupSteps(group, words, all, { part = '1/1', known = {} } = {}) {
  const asked = new Set((words.length === 0 ? all : namedCrates(words, all)).map(({ name }) => name));
  if (group === TOOLS_GROUP) {
    const tools = WITH_TOOLS.filter((name) => asked.has(name));
    return tools.length > 0 ? toolsSteps(tools) : [];
  }
  const those = cratesInPart(cratesIn(group, all), part, withMore(known, COMPILE_SECONDS)).filter(({ name }) => asked.has(name));
  const withTools = new Set(toolsSteps().map(({ label }) => label));
  return those.length === 0 ? [] : testSteps(those).filter(({ label }) => !withTools.has(label));
}

/** Every crate with counters in it. It takes long, so a night does it. */
async function lines() {
  if (process.platform !== 'win32') throw new Error('Linux is counted in the test container: node scripts/port-box.mjs lines');
  await fetchLineCounter(path.join(toolsFolder(), 'bin'));
  return play([
    { label: 'the tools that read the counters', command: 'rustup', args: ['component', 'add', 'llvm-tools'], stopsTheRest: true },
    { label: 'the tests with counters', command: 'node', args: ['scripts/port-lines.mjs', 'run'] },
  ]);
}

/**
 * Our own parts, each held to all its lines by its native tests and those in its page. Nothing else on GitHub plays the ones in a page.
 * On Windows, because the libraries answered there: on Linux a text has other fonts, and a menu opens when the button goes down.
 */
export const ownPartsSteps = (parts) => [
  { label: 'the tools that read the counters', command: 'rustup', args: ['component', 'add', 'llvm-tools'], stopsTheRest: true },
  ...parts.map((part) => ({ label: part, command: 'node', args: ['scripts/port-own-parts.mjs', part] })),
];

async function ownParts(words) {
  await fetchLineCounter(path.join(toolsFolder(), 'bin'));
  await fetchBindgen(bindgenPlace());
  return play(ownPartsSteps(words.length > 0 ? words : HELD));
}

/** In parts, as in the container: the program as one piece needs 12 to 16 GB, and the Macs of GitHub have 7. It starts a little later.
 *  With `--release` the account of a release signs, and the workflow has put it there. */
async function installer(words) {
  const isRelease = words.includes('--release');
  if (words.length > (isRelease ? 1 : 0)) throw new Error('port-ci: installer takes --release and nothing else');
  if (process.platform === 'linux') throw new Error('Those of Linux are built in the test container: node scripts/port-box.mjs package');
  await fetchBundler(path.join(toolsFolder(), 'bin'));
  const chromium = process.env.CEF_PATH || path.join(toolsFolder(), 'cef');
  const certificate = path.join(CI_FOLDER, 'signer', 'throwaway.cer');
  const isWindows = process.platform === 'win32';
  const makesSigner = isWindows ? ['scripts/port-sign-windows.mjs', 'make-throwaway', certificate] : ['scripts/port-sign-mac.mjs', 'make-throwaway'];
  const failures = await play([
    { label: 'the files of Chromium', command: 'node', args: ['scripts/port-chromium.mjs', 'get', '--to', chromium], stopsTheRest: true },
    ...(isRelease ? [] : [{ label: 'a certificate for this trial', command: 'node', args: makesSigner, stopsTheRest: true }]),
    { label: 'the installer', command: 'cargo', args: ['run', '-p', APP, '--', 'package', '--built-screens', '--signed'], environment: { ...IN_PARTS, CEF_PATH: chromium } },
  ]);
  if (failures.length === 0 && isWindows && !isRelease) {
    // The build empties this folder. Whoever tries the installer has to believe its signer first.
    const beside = path.join(ROOT, 'target', 'ship', 'bundle', 'signer');
    fs.mkdirSync(beside, { recursive: true });
    fs.copyFileSync(certificate, path.join(beside, 'throwaway.cer'));
  }
  return failures;
}

/** The program that lets a phone connect after an update, for the trials of one. On Windows also the one that lets an agent start there. */
async function phone() {
  const isWindows = process.platform === 'win32';
  const examples = [['kangentic-mobile-bridge', 'phone_after_update'], ...(isWindows ? [['kangentic-run-guard', 'holds_a_preview']] : [])];
  const failures = await play(examples.map(([crate, name]) => ({ label: name, command: 'cargo', args: ['build', '-p', crate, '--example', name] })));
  if (failures.length > 0) return failures;
  fs.mkdirSync(path.join(CI_FOLDER, 'phone'), { recursive: true });
  for (const [, name] of examples) {
    const file = `${name}${isWindows ? '.exe' : ''}`;
    fs.copyFileSync(path.join(ROOT, 'target', 'debug', 'examples', file), path.join(CI_FOLDER, 'phone', file));
  }
  return failures;
}

function realWindow(words) {
  if (process.platform !== 'win32') throw new Error('Linux plays its window in the test container: node scripts/port-box.mjs window');
  return play(windowSteps(words, path.join(ROOT, 'dist', 'port-ci', 'window')));
}

function breaks() {
  const added = addedLines(execFileSync('git', ['-C', ROOT, 'log', '--since=24.hours', '--numstat', '--format=', '--', 'crates'], { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 }));
  const read = (file) => (fs.existsSync(path.join(ROOT, file)) ? fs.readFileSync(path.join(ROOT, file), 'utf8') : undefined);
  const canBreak = (file) => read(file) !== undefined && !callsBrowser(read(file)) && isInContainer(file, read);
  const chosenFiles = chooseFiles({ added, crates: crates(), canBreak });
  if (!chosenFiles) {
    console.log('== no code landed in the last day whose own tests could notice a break');
    return 0;
  }
  const { name, files, left } = chosenFiles;
  const lines = files.reduce((sum, file) => sum + fs.readFileSync(path.join(ROOT, file), 'utf8').split('\n').length, 0);
  const share = shareOfNight(lines, Date.now());
  console.log(`== ${name}: ${[...files, ...share].join(', ')}${left.length > 0 ? `. Left out: ${left.join(', ')}` : ''}`);
  const status = statusOf(['scripts/port-box.mjs', 'mutants', name, ...files, ...share]);
  const said = path.join(ROOT, 'dist', 'port-box', 'results.txt');
  const { passed, missed } = judge(status, fs.existsSync(said) ? fs.readFileSync(said, 'utf8') : '');
  annotate(`${name}: ${missed.length} breaks that no test noticed`, missed.join('\n'), { kind: 'notice' });
  if (!passed) annotate(`${name}: nothing could be broken`, 'The container says why, in the log. When none of many breaks was noticed, it did not compile these files, or no test holds them', {});
  return passed ? 0 : 1;
}

const isPart = (word) => /^\d+\/\d+$/.test(word ?? '');

function tests([group, ...words]) {
  const part = isPart(words[0]) ? words.shift() : '1/1';
  const steps = groupSteps(group, words, crates(), { part, known: readSeconds(ROOT).crates });
  if (steps.length === 0) console.log(`== none of the named crates has a test in ${group} ${part}`);
  return play(steps);
}

/** Its steps always end with an error, because every crate of ours is refused. What counts is that no library failed. */
async function libraries() {
  const all = crates();
  const ours = new Set(all.map(({ name }) => name));
  return play(librarySteps(all), { runStep: expectingRefusals({ RUSTC_WRAPPER: '', RUSTC_WORKSPACE_WRAPPER: makeRefuser(ROOT) }, (ended) => brokenLibraries(ended, ours)) });
}

const expectingRefusals = (environment, brokenIn) => async (step) => {
  const ended = await run({ ...step, environment }, true);
  const broken = brokenIn(ended);
  return broken.length === 0 ? { status: 0, text: '' } : { status: 1, text: `${ended.text}\nThese did not compile: ${broken.join(', ')}\n` };
};

/** Here too each step ends with an error, because every program is refused. */
function ours() {
  const keeper = process.env.RUSTC_WRAPPER;
  if (!keeper) throw new Error('Without sccache nothing would be kept. Run: node scripts/port-ci.mjs sccache');
  return play(ownSteps(crates()), { runStep: expectingRefusals({ RUSTC_WRAPPER: makeRefuser(ROOT), PORT_CI_KEEPER: keeper }, brokenCrates) });
}

const CI_FOLDER = path.join(ROOT, 'dist', 'port-ci');
const KEPT_PACKAGES = path.join(CI_FOLDER, 'packages');

/**
 * What a compiler answered is kept in a folder, which the cache of GitHub holds as one entry. A job that takes two entries has both in
 * it, and sccache throws out what is above its size.
 *
 * It only makes a build faster. So a job without it compiles everything, says so, and is not red for that. The job that saves the
 * folder on main is: `ours` and `drop-unused` fail there.
 */
export async function startSccache({ fetchProgram = fetchSccache, start = startServer, environmentFile = process.env.GITHUB_ENV, say = console.log } = {}) {
  const withoutIt = (why) => {
    say(`::warning title=The compiler cache::This job compiles everything, because ${why}`);
    return 0;
  };
  let program;
  try {
    program = await fetchProgram(path.join(CI_FOLDER, 'bin'));
  } catch (error) {
    if (error instanceof ChangedFile) throw error;
    return withoutIt(`sccache did not come: ${error instanceof Error ? error.message.split('\n')[0] : error}`);
  }
  const environment = { RUSTC_WRAPPER: makeFront(ROOT), PORT_CI_SCCACHE: program, SCCACHE_DIR: path.join(CI_FOLDER, 'sccache'), SCCACHE_CACHE_SIZE: '4G', SCCACHE_IDLE_TIMEOUT: '0', PORT_CI_SINCE: String(Date.now()) };
  // Before any build, because the first one would wait for whatever keeps its output open.
  const status = start(program, environment);
  if (status !== 0) return withoutIt(`sccache did not start (${status})`);
  if (environmentFile) fs.appendFileSync(environmentFile, Object.entries(environment).map(([name, value]) => `${name}=${value}\n`).join(''));
  say(`sccache runs: ${program}`);
  return 0;
}

const startServer = (program, environment) => spawnSync(program, ['--start-server'], { stdio: 'ignore', env: { ...process.env, ...environment } }).status;

function dropOldAnswers() {
  const { kept, dropped } = dropUnused(path.join(CI_FOLDER, 'sccache'), Number(process.env.PORT_CI_SINCE));
  console.log(`== ${kept} answers stay, and ${dropped} that nothing asked for are gone`);
  return 0;
}

/** How much came out of the cache. Quiet where none is used. */
function sayWhatWasKept() {
  if (process.env.RUSTC_WRAPPER) spawnSync(process.env.RUSTC_WRAPPER, ['--show-stats'], { stdio: 'inherit' });
}

/** Among the names of end to end files it asks for 0.74.0 as well as the port. */
const ON_BOTH = 'original';

/** One command of a run by hand. The names come from outside, so each has to look like a crate or a file, and never like an option. */
export function chosenCommands({ RUN: what, NAMES: names = '', PART: part = '1/1' }) {
  const words = names.split(/\s+/).filter(Boolean);
  const odd = words.find((word) => !/^[\w][\w./-]*$/.test(word));
  if (odd !== undefined) throw new Error(`${JSON.stringify(odd)} is no name of a crate or a file`);
  if (what === 'crates') return [['scripts/port-ci.mjs', 'crates', part, ...words]];
  if (what === 'screens') return [['scripts/port-ci.mjs', 'specs', ...words]];
  if (what === 'proof') return [['scripts/port-ci.mjs', 'proof', part, ...words]];
  if (what === 'container') return words.length === 0 ? [['scripts/port-box.mjs', 'ignored']] : words.map((word) => ['scripts/port-box.mjs', 'ignored', word]);
  if (what === 'end-to-end') {
    const files = words.filter((word) => word !== ON_BOTH);
    const play = ['scripts/port-box.mjs', 'specs', ...(files.length === 0 ? ['end-to-end'] : files)];
    return words.includes(ON_BOTH) ? [play, [...play, '--original']] : [play];
  }
  throw new Error(`Nobody can run ${JSON.stringify(what)}`);
}

const statusOf = (args) => spawnSync(process.execPath, args, { cwd: ROOT, stdio: 'inherit', env: buildEnvironment() }).status;

/** Each command says itself what failed. All of them run, and one that failed fails the job. */
export function chosen(environment = process.env, runCommand = statusOf) {
  const statuses = chosenCommands(environment).map((args) => runCommand(args));
  return statuses.every((status) => status === 0) ? 0 : 1;
}

function installRust() {
  const version = rustVersion(readSetup());
  const rustup = (...args) => execFileSync('rustup', args, { stdio: 'inherit' });
  rustup('toolchain', 'install', version, '--profile', 'minimal', '--component', 'clippy', '--component', 'rustfmt', '--target', 'wasm32-unknown-unknown', '--no-self-update');
  rustup('default', version);
}

/** All of src/ at `ce556826c`, as Git names it. Nothing there may ever differ, whoever changed it. */
const FROZEN = 'be72686b92294f63fac2c37242e1c7ab9829b99d';
export const FROZEN_STEP = { label: 'src/ is frozen', command: 'git', args: ['diff', '--stat', '--exit-code', FROZEN, 'HEAD:src'] };

const JOBS = {
  checks: () => play([FROZEN_STEP, ...checkSteps(crates(), fs.readdirSync(path.join(ROOT, 'tests', 'unit')))]),
  clippy(words) {
    const all = crates();
    const part = CLIPPY_PARTS.includes(words[0]) ? words.shift() : undefined;
    const steps = clippySteps(all, words.length === 0 ? all : namedCrates(words, all), part);
    if (steps.length === 0) console.log(`== none of the named crates has something for clippy in ${part}`);
    return play(steps);
  },
  tests,
  macos(words) {
    if (process.platform !== 'darwin') throw new Error('Only a Mac compiles for macOS, because some libraries ask its own compiler');
    return play(macosSteps(words.length === 0 ? [] : namedCrates(words, crates()).map(({ name }) => name)));
  },
  crates: cratesHere,
  'new-lines': newLinesHere,
  page,
  'app-page': appPage,
  programs,
  'canvas-page': canvasPage,
  'app-pages': appPages,
  original,
  'screen-program': screenProgram,
  proof,
  screens,
  specs,
  'electron-screens': electronScreens,
  lines,
  'own-parts': ownParts,
  installer,
  phone,
  window: realWindow,
  libraries,
  ours,
};

const TAKES_CRATES = new Set(['clippy', 'tests', 'macos']);

async function main() {
  const [job, ...words] = process.argv.slice(2);
  if (job === 'packages') {
    console.log(linuxPackages(readSetup()).join(' '));
    return 0;
  }
  if (job === 'install-packages') {
    console.log(`== Linux packages: ${installPackages(linuxPackages(readSetup()), KEPT_PACKAGES)}`);
    return 0;
  }
  if (job === 'keep-packages') {
    console.log(`== ${keepPackages(linuxPackages(readSetup()), KEPT_PACKAGES)} files of Linux packages`);
    return 0;
  }
  if (job === 'rust') {
    installRust();
    return 0;
  }
  if (job === 'chosen') return chosen();
  if (job === 'end-to-end') return endToEnd(words);
  if (job === 'electron-end-to-end') return endToEnd(words, ['--original']);
  if (job === 'breaks') return breaks();
  if (job === 'sccache') return startSccache();
  if (job === 'drop-unused') return dropOldAnswers();
  if (job === 'tools') {
    console.log(`The tools are in ${await fetchTools()}`);
    return 0;
  }
  if (job === 'seconds') {
    console.log(`${writeSeconds(ROOT, words)} files`);
    return 0;
  }
  if (job === 'desktop') {
    console.log(desktopMerge(ROOT));
    return 0;
  }
  if (!Object.hasOwn(JOBS, job)) throw new Error(`port-ci: use ${[...Object.keys(JOBS), 'end-to-end', 'electron-end-to-end', 'breaks', 'desktop', 'chosen', 'sccache', 'drop-unused', 'rust', 'tools', 'packages', 'install-packages', 'keep-packages', 'seconds'].join(', ')}`);
  console.log(`== ${computerLine(ROOT)}`);
  const meter = openMeter(ROOT);
  // What the first job of the workflow chose. Nothing there is all of them.
  const chosenCrates = TAKES_CRATES.has(job) ? (process.env.CRATES ?? '').split(' ').filter(Boolean) : [];
  const failures = await JOBS[job]([...words, ...chosenCrates]);
  console.log(whyItFailed(failures, { most: 400, log: 'the output above' }).join('\n'));
  annotate([job, ...words].join(' '), whyItFailed(failures, { log: 'the log' }).join('\n'));
  console.log(`\n== ${[job, ...words].join(' ')}: ${meterLine(meter.end())}`);
  sayWhatWasKept();
  console.log(`Job: ${failures.length === 0 ? 'passed' : `failed: ${failures.map(({ label }) => label).join(', ')}`}`);
  return failures.length === 0 ? 0 : 1;
}

if (isEntrypoint(import.meta.url)) {
  try {
    process.exitCode = await main();
  } catch (error) {
    console.error(error instanceof Error ? error.message : String(error));
    process.exitCode = 2;
  }
}
