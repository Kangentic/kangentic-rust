// Runs the checks a branch needs, and says whether the Electron type check, lint and unit tests have to
// run as well.
//
//   node scripts/port-check.mjs [base] [--own | --short] [--again]     base defaults to main; uncommitted files count too
//
// Clippy and the tests cover the crates the branch changed and every crate that depends on one of
// them. The rest of the workspace is the same as before, so it is type-checked only when a library both use changed.
// Clippy reads those of them that a browser page uses a second time, for the page. The app is read and tested once
// more with its tools for developers, which a build has only when it asks for them. The recordings of the
// original are played again where a recorder changed, not where the Rust code did.
// The crates whose code the branch changed run their tests with counters in them, once, in place of the plain run. Then each new
// line has to have been run by a test (port-lines.mjs). When one was not, the crates that use its crate run theirs with
// counters too, because a test there may be the one. And each row of tests/app/tests-plan.json needs its test (port-tests-plan.mjs).
// A part that stands in for a library is tested by nobody else. So when the branch changed one, port-own-parts.mjs fails
// on a line that no test of it runs, in its page too.
//
// Tests marked #[ignore] never run here (AGENTS.md), and no test runs at all while `cargo tools safety` finds
// one that should be marked and is not. A branch that changed rules, skills, docs, workflows or the port's own
// scripts gets the few unit tests that read those. `cargo tools docs` reads the pages of docs/ on every branch, because a file, a
// command, a setting or a message that a branch renames can be named in one.
//
// When the format, the test markers, crates that use each other in a circle, a dropped error without its reason (port-dropped.mjs), the size of a
// crate that has to stay small, the features of the libraries or clippy fail, it ends there. The fix changes a file, so the long steps would run
// again anyway. With --short it goes on, because no step after them is long.
//
// A step that passes prints one line. Why the others failed comes after the last step, each compiler error
// once, and target/port-check.log has everything, the result included. So a wait on that log for "^Rust checks:" ends too.
//
// A build waits, four minutes at most over the whole run, while the computer has less than 6 GB of memory left.
//
// When it passed before on the same files and the same base, it says so at once. When it passed on other files, only what
// changed since is looked at, if that is less than what the branch changed. When only tests failed, their crates and
// what changed since are. A failed test of the scripts, a recording, a page of the docs, a license or a claim says
// nothing about a crate, so the crates stay good and only that step runs again. A file may change while it runs: the
// pass then holds for all crates that file does not reach.
// --again looks at all the branch changed.
//
// --own leaves out the crates that only depend on a changed one. It is for a branch whose pull request checks those on GitHub.
// Only for a new line that no test of its own crate runs does it ask the crates that use that one. What it passed on is kept apart, so
// a check without --own never takes it for its own.
//
// --short is for a code review. It plays the steps that read text and the changed recordings, and compiles no crate of the app. The pull
// request plays all else. So with a changed crate it ends on `Rust checks: the short steps passed`, and no later check takes that for a pass.
//
// The last line is `Rust checks: passed`, `Rust checks: the short steps passed`, `Rust checks: failed` or `Rust checks: nothing to check`. It
// is the last of these when the branch changed only notes in port/, or nothing.
// The line before it is `Electron tiers: not needed`, or `Electron tiers: needed (<file>)`.
import { execFileSync, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { affectedBy, changesALibrary, closest, cratesWith, owedAfter, toCountAgain } from './port-check-base.mjs';
import { isOfPage } from './port-check-features.mjs';
import { APP, docTestArguments, examplesToBuild, hasDocTests, protocolSteps, WITH_TOOLS, withTools } from './port-ci/steps.mjs';
import { testCount, whyItFailed } from './port-check-output.mjs';
import { recordingsToPlay } from './port-check-recordings.mjs';
import { REPO_TESTS, reachesEveryCrate } from './port-check-scope.mjs';
import { changedBetween, filesNow, lastGood, passedAt, rememberPass } from './port-check-seen.mjs';
import { changedHere, cratesToCount, look } from './port-lines.mjs';
import { keepLibraries, takeLibraries } from './port-libraries.mjs';
import { memoryGate } from './port-memory.mjs';
import { partsOf } from './port-own-parts.mjs';
import { pruneIncremental } from './port-prune.mjs';
import { crateFolders } from './port-safety.mjs';

// Several checks can run at once on one computer. The compilers and tests started here inherit this, so
// the user's own programs get the processor first.
os.setPriority(os.constants.priority.PRIORITY_BELOW_NORMAL);

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const again = process.argv.includes('--again');
const onlyShort = process.argv.includes('--short');
/** The short steps look at the changed crates alone too, so a pass of those counts for them. */
const onlyOwn = onlyShort || process.argv.includes('--own');
const base = process.argv.slice(2).find((argument) => !argument.startsWith('--')) ?? 'main';
const git = (...args) => execFileSync('git', ['-C', root, ...args], { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 }).split('\0').filter(Boolean);

const mergeBase = execFileSync('git', ['-C', root, 'merge-base', base, 'HEAD'], { encoding: 'utf8' }).trim();
/** All that the branch changed. */
const ofBranch = [...new Set([
  ...git('diff', '--name-only', '--no-renames', '-z', mergeBase),
  ...git('ls-files', '--others', '--exclude-standard', '-z'),
])];
const WORKSPACE_FILES = new Set(['Cargo.toml', 'clippy.toml', 'rustfmt.toml', '.cargo/config.toml']);
const isRust = (file) => file.startsWith('crates/') || WORKSPACE_FILES.has(file) || file === 'Cargo.lock';
// Notes on the port. No test reads them.
const isPortNote = (file) => file.startsWith('port/');
// The port's own scripts, the ones its agents work with, and the lists they read. The Electron app never loads them.
const isPortTool = (file) => /^(scripts|tests\/unit)\/(port-|public-|bash-guard\.|review-verdict|[a-z]+-review-pack)|^tests\/app\/[^/]+\.json$/.test(file);
// Everything the Electron app, its build or its tests can read.
const isElectron = (file) => !isPortTool(file) && (/^(src|tests|scripts|packages|build|config|demo)\//.test(file)
  || /^(package(-lock)?\.json|index\.html|electron-builder\.yml|tsconfig[^/]*\.json|[^/]+\.config\.[^/]+)$/.test(file));
const firstElectronFile = ofBranch.find(isElectron);
// These start hundreds of programs, minutes on a busy computer. Each runs when a script changed that it reads.
const SLOW_TESTS = {
  'port-record': ['port-record'],
  'bash-guard': ['bash-guard'],
};
const isChanged = (name) => changed.some((file) => file.startsWith(`scripts/${name}`) || file.startsWith(`tests/unit/${name}`));
const runsHere = (test) => REPO_TESTS.some((name) => test.startsWith(name))
  && Object.entries(SLOW_TESTS).every(([name, reads]) => !test.startsWith(name) || reads.some(isChanged));
const LOG = 'target/port-check.log';
/** Lines a step that passed may show. */
const MOST_TOLD = 20;
fs.mkdirSync(path.join(root, 'target'), { recursive: true });
/** Says it here and in the log, where others wait for it. */
const sayInBoth = (text) => {
  console.log(text);
  fs.appendFileSync(path.join(root, LOG), `${text}\n`);
};
const verdict = (result) => {
  sayInBoth(`\nElectron tiers: ${firstElectronFile ? `needed (${firstElectronFile})` : 'not needed'}`);
  sayInBoth(`Rust checks: ${result}`);
  process.exit(result === 'failed' ? 1 : 0);
};
const state = { files: filesNow(root), mergeBase, onlyOwn };
const known = again ? undefined : passedAt(root, state);
if (known) {
  console.log(`== every step passed at ${known} on these same files. Nothing runs again, unless you add --again`);
  verdict('passed');
}
const hasRust = ofBranch.some(isRust);
const { packages } = hasRust ? JSON.parse(execFileSync('cargo', ['metadata', '--no-deps', '--format-version', '1'], { cwd: root, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 })) : { packages: [] };
const members = new Map(packages.map((member) => [member.name, {
  folder: path.relative(root, path.dirname(member.manifest_path)).replaceAll('\\', '/'),
  dependsOn: member.dependencies.filter((dependency) => dependency.path).map((dependency) => dependency.name),
  drawsScreens: member.dependencies.some(({ name }) => name === 'dioxus' || name === 'kangentic-ui-kit'),
  runsInPage: isOfPage(member),
  hasDocTests: hasDocTests(member),
  examples: member.targets.filter((target) => target.kind.includes('example') && !target['required-features']).map(({ name }) => name),
}]));
const readNow = (file) => fs.readFileSync(path.join(root, file), 'utf8');
const edited = cratesWith(ofBranch, members);
/** With --own no other crate is looked at, whatever changed. */
const own = onlyOwn ? edited : undefined;
/** What there is to look at when the files of `good` are known to be good. */
function comparedWith(good, changed, owed) {
  const wasIn = (file) => spawnSync('git', ['-C', root, 'show', `${good}:${file}`], { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 }).stdout;
  const everything = changed.some((file) => WORKSPACE_FILES.has(file)
    && (file !== 'Cargo.toml' || reachesEveryCrate(wasIn(file), readNow(file))));
  const affected = affectedBy({ changed, members, everything, own, owed });
  return { good, changed, affected, wasIn };
}
const last = again || !hasRust ? undefined : lastGood(root, state);
const { good, changed, affected, wasIn } = closest([
  // With --own a crate whose tests failed may be none of the branch's, so nothing else would bring it back.
  comparedWith(mergeBase, ofBranch, onlyOwn ? last?.owed : undefined),
  ...(last ? [comparedWith(last.files, last.changed, last.owed)] : []),
]);
if (good !== mergeBase) {
  const owed = last.owed ? `, but for ${last.owed.length > 4 ? `${last.owed.length} crates and steps` : last.owed.join(', ')}` : '';
  console.log(`== every step passed at ${last.at}${owed}. So only what changed since is looked at: ${affected.size} of ${members.size} crates. --again takes all`);
}
if (onlyOwn && !onlyShort && hasRust) console.log(`== only the crates the branch changed, ${edited.size} of ${members.size}. The ones that depend on them are left to the pull request`);
/** Whether that step failed last time. It runs then, although nothing it reads has changed since. */
const isOwed = (label) => last?.owed?.includes(label) ?? false;
const log = fs.openSync(path.join(root, LOG), 'w');
const failures = [];
const waitForMemory = memoryGate();
/**
 * `runsAgain`: it says nothing about a crate, and the next check runs it whatever changed, or because it is owed. `tells` finds the lines that
 * are shown here also when it passes.
 */
function step(label, command, args, { isTests = false, runsAgain = false, tells } = {}) {
  // The tools are one small crate.
  if (command === 'cargo' && args[0] !== 'tools') waitForMemory();
  console.log(`== ${label}`);
  fs.writeSync(log, `\n== ${label}\n`);
  const started = Date.now();
  const before = fs.fstatSync(log).size;
  const { status, error } = spawnSync(command, args, { cwd: root, stdio: ['ignore', log, log] });
  const text = fs.readFileSync(path.join(root, LOG)).subarray(before).toString('utf8') + (error ? `${error.message}\n` : '');
  console.log(`== ${label}: ${status === 0 ? 'passed' : 'FAILED'} in ${Math.round((Date.now() - started) / 1000)} s${testCount(text)}`);
  if (status !== 0) failures.push({ label, text, isTests, runsAgain });
  else if (tells) {
    const told = text.split(/\r?\n/).filter((line) => tells.test(line));
    for (const line of told.slice(0, MOST_TOLD)) console.log(`   ${line}`);
    if (told.length > MOST_TOLD) console.log(`   and ${told.length - MOST_TOLD} more in ${LOG}`);
  }
  return status === 0;
}
/** All code below a folder, or an empty text when there is no such folder. */
function codeIn(folder) {
  if (!fs.existsSync(folder)) return '';
  return fs.readdirSync(folder, { withFileTypes: true, recursive: true })
    .filter((entry) => entry.isFile() && /\.(ts|tsx|js|mjs)$/.test(entry.name))
    .map((entry) => fs.readFileSync(path.join(entry.parentPath, entry.name), 'utf8')).join('\n');
}
function explain() {
  if (failures.length === 0) return;
  console.log(whyItFailed(failures, { log: LOG }).join('\n'));
  sayInBoth(`\nfailed: ${failures.map(({ label }) => label).join(', ')}. All output: ${LOG}`);
}

// src/ is the frozen reference. A branch that changed it is wrong, whatever its tests say.
const frozen = ofBranch.filter((file) => file.startsWith('src/'));
if (frozen.length > 0) {
  failures.push({ label: 'src/ is frozen', text: `This branch changed ${frozen.join(', ')}. Undo it.`, runsAgain: true });
}
const SCRIPT_TESTS = 'unit tests of the rules, docs and port scripts';
const hasOurText = changed.some((file) => !isRust(file) && !isPortNote(file) && !isElectron(file));
if (isOwed(SCRIPT_TESTS) || hasOurText) {
  const files = fs.readdirSync(path.join(root, 'tests/unit')).filter(runsHere).map((file) => `tests/unit/${file}`);
  // Vitest allows a test 5 seconds, which is not enough while other builds run.
  step(SCRIPT_TESTS, process.execPath, ['node_modules/vitest/vitest.mjs', 'run', ...files, '--maxWorkers=4', '--testTimeout=60000', '--reporter=dot'], { runsAgain: true });
}
/** Without a change of Rust too: the script's own tests use made-up crates, and this is the real workspace. */
function checkFeatures() {
  if (!changed.some((file) => file === 'Cargo.lock' || file.endsWith('Cargo.toml') || file.includes('port-check-features'))) return;
  step('one set of features for each library', process.execPath, ['scripts/port-check-features.mjs']);
}
const hasMoreThanNotes = ofBranch.some((file) => !isPortNote(file));
if (hasMoreThanNotes) step('the pages of docs/ name what is there', 'cargo', ['tools', 'docs'], { runsAgain: true });
const PLAN_ROWS = 'each row of the plan has its test';
// A row can name a test, a spec or a program in any folder, so every change can take one away. It takes two seconds.
if (isOwed(PLAN_ROWS) || changed.length > 0) {
  step(PLAN_ROWS, process.execPath, ['scripts/port-tests-plan.mjs', 'check', mergeBase], { runsAgain: true });
}
// A change of the crate alone too, because its list of types can be older than the package. With Rust in the branch its recordings have a
// step further on.
const isOfProtocol = (file) => /^(?:packages|crates|tests\/unit)\/protocol\/|port-protocol-types/.test(file);
for (const { label, args } of protocolSteps()) {
  if (hasRust && args[0] === 'scripts/port-record.mjs') continue;
  if (isOwed(label) || changed.some(isOfProtocol)) step(label, process.execPath, args, { runsAgain: true });
}
const LINES = 'scripts/port-lines.mjs';
const LINES_LIST = 'tests/app/lines-not-run.json is in order';
// With Rust code in the branch the step for its new lines reads the list, and --short has no such step.
if ((!hasRust || onlyShort) && (isOwed(LINES_LIST) || changed.includes('tests/app/lines-not-run.json'))) step(LINES_LIST, process.execPath, [LINES, '--list'], { runsAgain: true });
const licenses = () => step('licenses', 'cargo', ['tools', 'licenses'], { runsAgain: true });
if (!hasRust) {
  checkFeatures();
  // It holds THIRD_PARTY_NOTICES and the places named in it, which a branch can change without any Rust.
  if (isOwed('licenses') || hasOurText) licenses();
  explain();
  if (failures.length > 0) verdict('failed');
  verdict(hasMoreThanNotes ? 'passed' : 'nothing to check');
}

// Before the builds as well as after them: a check over most crates fills up to 40 GB, and what is left of the
// builds before it would stand beside that.
if (!onlyShort) pruneIncremental(path.join(root, 'target'), { edited: [...edited] });

const selected = [...affected].flatMap((name) => ['-p', name]);
const screens = [...affected].filter((name) => members.get(name).drawsScreens);
const inPage = [...affected].filter((name) => members.get(name).runsInPage);
const PAGE = 'wasm32-unknown-unknown';
// The app and its core with their tools for developers. Every other step sees them as they are shipped, without them.
const tools = WITH_TOOLS.filter((name) => affected.has(name));
const failedBefore = failures.length;
step('no test that runs here starts or ends a process', 'cargo', ['tools', 'safety']);
step('no crates use each other in a circle', 'cargo', ['tools', 'circles']);
step('no result is thrown away without a reason', process.execPath, ['scripts/port-dropped.mjs']);
step('the crates that have to stay small are small', process.execPath, ['scripts/port-crate-size.mjs']);
checkFeatures();
step(`format, ${members.size} crates`, process.execPath, ['scripts/port-format.mjs', '--check']);
if (affected.size > 0 && !onlyShort) {
  takeLibraries(root, ['program']);
  const passed = step(`clippy, ${affected.size} of ${members.size} crates`, 'cargo', ['clippy', ...selected, '--all-targets', '--keep-going', '--', '-D', 'warnings']);
  if (passed && tools.length > 0) step('clippy for the app with its tools for developers', 'cargo', ['clippy', ...withTools(tools), '--all-targets', '--', '-D', 'warnings']);
  if (inPage.length > 0) {
    // Their tests run natively, and so may an example of a crate that draws no screens.
    const forPage = (names, ...targets) => ['clippy', ...names.flatMap((name) => ['-p', name]), '--target', PAGE, ...targets, '--keep-going', '--', '-D', 'warnings'];
    const passed = step(`clippy for the page, ${inPage.length} crates`, 'cargo', forPage(inPage));
    if (passed && screens.length > 0) step(`clippy for the example pages, ${screens.length} crates`, 'cargo', forPage(screens, '--examples'));
    const { stdout } = spawnSync('rustc', ['--print', 'target-libdir', '--target', PAGE], { cwd: root, encoding: 'utf8' });
    if (passed && affected.has(APP)) step('clippy for the page with its tools for developers', 'cargo', ['clippy', ...withTools([APP]), '--target', PAGE, '--', '-D', 'warnings']);
    if (!passed && !fs.existsSync((stdout ?? '').trim())) console.log(`The compiler cannot build for the page yet. Run: rustup target add ${PAGE}`);
  }
}
if (failures.length > failedBefore && !onlyShort) {
  pruneIncremental(path.join(root, 'target'), { edited: [...edited] });
  explain();
  console.log('Fix this first. The tests, the type check of the workspace and the recordings did not run.');
  verdict('failed');
}
const others = () => {
  licenses();
  step('coverage claims', process.execPath, ['scripts/port-coverage.mjs', '--check'], { runsAgain: true });
};
const playRecordings = () => {
  const recordOf = (crate) => `crates/${crate}/fixtures/record.ts`;
  const folders = crateFolders(root);
  const recorders = folders.filter((crate) => fs.existsSync(path.join(root, recordOf(crate))));
  const playing = (crate) => `recordings of ${crate}`;
  const reached = recordingsToPlay({ recorders, folders, changed, textOf: (crate) => codeIn(path.join(root, 'crates', crate, 'fixtures')) });
  const recordings = recorders.filter((crate) => reached.includes(crate) || isOwed(playing(crate)));
  console.log(`== recordings: ${recordings.length} of ${recorders.length} crates have one that a changed file can reach, or that failed before`);
  for (const crate of recordings) step(playing(crate), process.execPath, ['scripts/port-record.mjs', recordOf(crate), '--check'], { runsAgain: true });
};
if (onlyShort) {
  playRecordings();
  others();
  explain();
  verdict(failures.length > 0 ? 'failed' : 'the short steps passed');
}
const counted = cratesToCount(look(), changedHere(mergeBase));
let allCounted = true;
const count = (label, names) => step(`tests with counters, ${names.length} ${label}`, process.execPath, [LINES, 'run', ...names], { isTests: true });
if (counted.length > 0) allCounted = count('crates with new lines', counted);
if (affected.size > 0) {
  const examples = examplesToBuild([...affected].map((name) => members.get(name)));
  if (examples.length > 0) step('build of the examples a test may start', 'cargo', ['build', ...selected, ...examples.flatMap((name) => ['--example', name])]);
  const plain = [...affected].filter((name) => !counted.includes(name));
  if (plain.length > 0) step(`tests, ${plain.length} of ${members.size} crates`, 'cargo', ['test', ...plain.flatMap((name) => ['-p', name]), '--tests', '--no-fail-fast'], { isTests: true });
  if (tools.length > 0) step('tests of the app with its tools for developers', 'cargo', ['test', ...withTools(tools), '--tests', '--no-fail-fast'], { isTests: true });
  const documented = [...affected].map((name) => ({ name, hasDocTests: members.get(name).hasDocTests }));
  if (documented.some((one) => one.hasDocTests)) step('tests in the docs', 'cargo', docTestArguments(documented, selected));
}
// On Windows a program with a failed test leaves no counters, so there is nothing to ask before the tests pass.
if (allCounted) {
  const { status, stderr } = spawnSync(process.execPath, [LINES, '--changed', mergeBase], { cwd: root, encoding: 'utf8' });
  if (status === 1) {
    const more = toCountAgain({ open: stderr, members, counted });
    if (more.length > 0) count('crates that may run the lines still open', more);
  }
  // It looks at all lines of the branch each time, so it is never left out for what passed before.
  step('each new line is run by a test', process.execPath, [LINES, '--changed', mergeBase], { runsAgain: true, tells: /no run compiled/ });
}
// Not a part that was only built again because something below it changed.
for (const part of partsOf(changed).filter((one) => members.has(`kangentic-${one}`))) {
  step(`every line of ${part} is run by a test of its own`, process.execPath, ['scripts/port-own-parts.mjs', part, '--changed', base]);
}
// The other crates are what they were, and everything they are built from is too, but for a library.
if (!onlyOwn && affected.size < members.size && changed.includes('Cargo.lock') && changesALibrary(wasIn('Cargo.lock'), readNow('Cargo.lock'))) step('type check of the whole workspace', 'cargo', ['check', '--workspace', '--all-targets']);
playRecordings();
others();
if (affected.size > 0 && failures.length === 0) keepLibraries(root);
pruneIncremental(path.join(root, 'target'), { edited: [...edited] });

const failed = failures.length === 0 ? [] : owedAfter(failures);
const meanwhile = changedBetween(root, state.files, filesNow(root));
if (failed && meanwhile && !meanwhile.some((file) => WORKSPACE_FILES.has(file) || file === 'Cargo.lock')) {
  const owed = new Set([...failed, ...affectedBy({ changed: meanwhile, members, own })]);
  rememberPass(root, state, owed.size > 0 ? [...owed] : undefined);
}
explain();
verdict(failures.length > 0 ? 'failed' : 'passed');
