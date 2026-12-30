/**
 * Plays the tests of the app in `tests/app/`, against the port or against the original. `npm run test:screens` and
 * `npm run test:end-to-end` play one folder whole.
 *
 *   node scripts/port-spec.mjs check-board            a group of tests/app/checks.json
 *   node scripts/port-spec.mjs toast-behavior         a file, or several. The screens have some in TypeScript and some in Rust
 *   node scripts/port-spec.mjs --changed              what looks at the parts this branch changed
 *   node scripts/port-spec.mjs --all              or `screens`, or `end-to-end`, for one folder
 *
 *   --original      plays them against the original, to see that a case passes there. Files named `*.rust.spec.ts` or `*_rust_only.rs` stay out
 *   --webkit        plays them in Playwright's WebKit and not in Chromium, with results of their own. It is another build
 *                   than the one a system brings, so a case that fails only there is looked at in the real window. The files in
 *                   Rust stay out
 *   --workers <n>   at most 3, which is also the usual number
 *   --again         plays files again that this build of the page already played
 *   --whole         plays every file again, and fails when a chosen case could not be played here
 *   --report        plays nothing, and tells what the last runs found
 *   --without-name  goes on when the page does not draw the app's name, which most cases wait for first
 *   --devtools      plays both with the tools for developers, which the `devtools-*` and the terminal files need
 *   --date <date>   the day the screen tests live on, such as 2027-01-02T10:30. Without it they all live on SCREEN_DATE
 *   --quick         ends a step after 5 seconds that has no time of its own, for screens that have not all joined
 *   --vm <folder>   writes a folder with all a clean Windows needs to play every file
 *
 * It prints one line per case: `passed`, `failed`, `needs the VM` or `left out`. A run saves each file as it ends,
 * and the next one goes on from there. Everything is under `dist/port-spec/`.
 *
 * The parts are in `scripts/port-spec/`. The head of each says what it does.
 */
import { spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { buildOriginalPage, buildPortPage } from './port-spec/build-page.mjs';
import { CAUSES, causeOf, drawnIds, withSetupErrors } from './port-spec/causes.mjs';
import { mayRunHere, mayStartAgents } from './port-spec/end-to-end.mjs';
import { allSpecs, changedSpecs, fileOf, isRustOnly, leftOutEntry, readGroups, readLeftOut, rustCases, specsNamed } from './port-spec/files.mjs';
import { buildKey, listCases, openResults, runKey, takeTurn } from './port-spec/results.mjs';
import { isRust, playRust, rustProgram } from './port-spec/rust-screens.mjs';
import { startServer } from './port-spec/serve.mjs';
import { startViteServer, VITE_SPECS } from './port-spec/vite-server.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

/**
 * The day and the hour of every screen test, in the time zone of the computer. The middle of a week, a month and a day,
 * so nothing a case looks at falls into the next one, and after every date the specs seed.
 */
export const SCREEN_DATE = '2026-12-16T10:30';

export function readArguments(given) {
  const wishes = {
    words: [], all: false, changed: false, original: false, again: false, whole: false, report: false, withoutName: false, quick: false,
    devtools: false, webkit: false,
    workers: 3, vm: null, date: null,
  };
  const switches = {
    '--all': 'all', '--changed': 'changed', '--original': 'original', '--again': 'again', '--whole': 'whole', '--report': 'report',
    '--without-name': 'withoutName', '--quick': 'quick', '--devtools': 'devtools', '--webkit': 'webkit',
  };
  for (let place = 0; place < given.length; place += 1) {
    const word = given[place];
    if (switches[word]) {
      wishes[switches[word]] = true;
    } else if (word === '--workers' || word === '--vm' || word === '--date') {
      place += 1;
      const value = given[place];
      if (value === undefined) throw new Error(`${word} needs a value`);
      if (word === '--vm') {
        wishes.vm = value;
      } else if (word === '--date') {
        if (Number.isNaN(Date.parse(value))) throw new Error('--date is a date, such as 2027-01-02T10:30');
        // A day alone would be midnight in London.
        wishes.date = /^\d{4}-\d{2}-\d{2}$/.test(value) ? `${value}${SCREEN_DATE.slice(10)}` : value;
      } else {
        const workers = Number(value);
        if (!Number.isInteger(workers) || workers < 1 || workers > 3) throw new Error('--workers is 1, 2 or 3');
        wishes.workers = workers;
      }
    } else if (word.startsWith('--')) {
      throw new Error(`There is no option ${word}`);
    } else {
      wishes.words.push(word);
    }
  }
  return wishes;
}

export function chosenSpecs(wishes, { specs, groups, changed }) {
  // What plays the files in Rust speaks with Chromium only.
  const mayPlay = (spec) => !(wishes.original && isRustOnly(spec)) && !(wishes.webkit && isRust(spec));
  if (wishes.all) return specs.filter(mayPlay);
  const named = wishes.words.flatMap((word) => specsNamed(word, { specs, groups }));
  const all = [...new Set([...named, ...(wishes.changed ? changed() : [])])];
  if (all.length === 0 && !wishes.changed) throw new Error('Name a group or a file, or give --changed or --all');
  const chosen = all.filter(mayPlay);
  if (chosen.length === 0 && named.length > 0) throw new Error(`${wishes.webkit ? 'Only Chromium' : 'Only the port'} plays ${named.join(', ')}`);
  return chosen;
}

function cargoMetadata() {
  const { stdout, status, stderr } = spawnSync('cargo', ['metadata', '--no-deps', '--format-version', '1'], {
    cwd: ROOT, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024, windowsHide: true,
  });
  if (status !== 0) throw new Error(`cargo metadata failed: ${stderr}`);
  return JSON.parse(stdout);
}

/** Plays files of one kind with Playwright. The reporter writes the cases as it goes. */
export async function play({ files, output, workers, environment }) {
  fs.mkdirSync(output, { recursive: true });
  const list = path.join(output, `files-${process.pid}.json`);
  fs.writeFileSync(list, JSON.stringify(files.map(fileOf)));
  const child = spawn(process.execPath, [
    path.join(ROOT, 'node_modules', 'playwright', 'cli.js'), 'test',
    '--config', path.join(ROOT, 'scripts', 'port-spec', 'playwright.config.ts'),
  ], {
    cwd: ROOT,
    stdio: ['ignore', 'inherit', 'inherit'],
    windowsHide: true,
    env: {
      ...process.env,
      ...environment,
      PORT_SPEC_FILES: list,
      PORT_SPEC_OUTPUT: output,
      PORT_SPEC_WORKERS: String(workers),
      // With it the end to end specs make their window fill the screen.
      HEADED: undefined,
    },
  });
  const status = await new Promise((resolve, reject) => {
    child.on('error', reject);
    child.on('exit', (code, signal) => resolve(signal ?? code));
  });
  fs.rmSync(list, { force: true });
  // 1 says that a case failed, which the lines tell.
  if (status !== 0 && status !== 1) throw new Error(`Playwright ended with ${status}`);
}

/** What a run asks for beside its files: another browser, or patience with an app that is not whole yet. */
function unfinished(wishes) {
  const browser = wishes.webkit ? { PORT_SPEC_BROWSER: 'webkit' } : {};
  if (wishes.original) return browser;
  return {
    ...browser,
    ...(wishes.withoutName ? { PORT_SPEC_WITHOUT_NAME: '1' } : {}),
    ...(wishes.quick ? { PORT_SPEC_QUICK: '1' } : {}),
  };
}

async function playScreens(files, { wishes, folder, output }) {
  const inRust = files.filter(isRust);
  const others = files.filter((file) => !isRust(file));
  // Before anything plays, so that a file that does not compile is known at once.
  const program = inRust.length > 0 ? rustProgram(ROOT) : null;
  const viewer = viewerFor(files, wishes.original);
  const server = await startServer({ folder, core: !wishes.original });
  const needVite = wishes.original && files.some((file) => VITE_SPECS.has(file));
  let vite = null;
  try {
    if (needVite) vite = await startViteServer(ROOT);
    const environment = {
      PLAYWRIGHT_VITE_PORT: String(server.port),
      PORT_SPEC_PROGRAM: wishes.original ? 'original' : 'port',
      PORT_SPEC_DATE: wishes.date ?? SCREEN_DATE,
      ...viewer,
      // The specs of the dev server warm it up first in this mode.
      ...(vite ? { PLAYWRIGHT_VITE_DEV_PORT: String(vite.port), KANGENTIC_UI_BUNDLE: '1' } : {}),
      ...unfinished(wishes),
    };
    // One kind after the other, because each has as many workers as the run may have.
    if (program) await playRust({ root: ROOT, program, specs: inRust, fileOf, output, workers: wishes.workers, environment });
    if (others.length > 0) await play({ files: others, output, workers: wishes.workers, environment });
  } finally {
    await vite?.close();
    await server.close();
  }
}

/** On the screen. The file has them all. */
const SHOWN_FAILURES = 40;

const LINE = { passed: 'passed', skipped: 'skipped by the test' };

/** The port's program ended. The page stands still after it, so "nothing changed" is true for the wrong reason. */
const PANIC = /RuntimeError: unreachable|panicked at/;
export const panicOf = ({ pageErrors = [], console = [] }) => [...pageErrors, ...console].find((text) => PANIC.test(text));

/**
 * Node ends itself on Windows now and then, with this code and no word, on a busy computer above all. It takes the
 * process that plays the cases with it, whatever it plays. That says nothing about a case, so the file is played once
 * more. A case that failed is never played again.
 */
const NODE_ENDED = /worker process exited unexpectedly \(code=3221226505,/;

const isEnded = ({ errors }) => errors.length > 0 && errors.every((error) => NODE_ENDED.test(error));

/** Whether Node ended in this file, on a page where cases fail on purpose. */
export const didNodeEnd = (cases) => (cases ?? []).some(isEnded);

export function isEndedByNode(cases) {
  const all = cases ?? [];
  // A case can also fail without a word, as one does that had to fail and passed, or after its page has ended.
  const isFine = (one) => ['skipped', 'not-run'].includes(one.status) ? one.errors.length === 0 : one.status === 'passed' && !panicOf(one);
  return all.some(isEnded) && all.every((one) => isEnded(one) || isFine(one));
}

/** What a case's line says, and under which count it goes. */
export function judge(one, { leftOut, isOriginal, isDrawn }) {
  const entry = isOriginal ? null : leftOutEntry(leftOut, one.spec, one.name);
  if (entry) return { status: 'left out', about: entry.reason };
  const panic = isOriginal ? undefined : panicOf(one);
  if (one.status === 'passed' && panic) {
    return { status: 'failed', cause: 'port', about: `passed on a page whose program had ended: ${panic.split('\n')[0].slice(0, 200)}` };
  }
  if (LINE[one.status]) return { status: LINE[one.status], about: '' };
  const { cause, about } = causeOf(one, { isDrawn });
  return { status: 'failed', cause: isOriginal ? 'original' : cause, about };
}

/** The cases that a file in Rust has and the program did not play, or the other way round. Then the program is an old one. */
export function otherCases(listed, cases) {
  const played = cases.map(({ name }) => name);
  return [...listed.filter((name) => !played.includes(name)), ...played.filter((name) => !listed.includes(name))];
}

function percent(part, whole) {
  return whole === 0 ? '' : ` (${Math.round((1000 * part) / whole) / 10}%)`;
}

export function summary(judged) {
  const lines = [];
  const count = (status) => judged.filter((one) => one.status === status).length;
  for (const status of ['passed', 'failed', 'needs the VM', 'left out', LINE.skipped]) {
    if (count(status) > 0) lines.push(`${count(status)} ${status}${percent(count(status), judged.length)}`);
  }
  const failed = judged.filter((one) => one.status === 'failed');
  if (failed.length > 0) {
    lines.push('', 'Why they failed:');
    for (const [cause, words] of Object.entries(CAUSES)) {
      const those = failed.filter((one) => one.cause === cause);
      if (those.length === 0) continue;
      lines.push(`  ${those.length} ${words}`);
      const abouts = new Map();
      for (const { about } of those) abouts.set(about, (abouts.get(about) ?? 0) + 1);
      const most = [...abouts].sort((one, other) => other[1] - one[1]).slice(0, 8);
      for (const [about, times] of most) lines.push(`    ${times} ${about}`);
    }
  }
  return lines;
}

/** Builds the page that the screens' files play against, and gives back its folder. With the tools it is a development page. */
export function pageFor(isOriginal, withTools = false) {
  if (withTools) process.env.CARGO_PROFILE_WASM_CHECK_DEBUG_ASSERTIONS = 'true';
  return isOriginal ? buildOriginalPage(ROOT) : buildPortPage(ROOT, cargoMetadata().target_directory);
}

/** This file plays the page that shows an agent's canvases, which is a program of its own and no part of the app's page. */
export const VIEWER_SPEC = 'ui/artifact-viewer-page.spec.ts';

/** Builds the port's page for canvases, and gives back what tells the spec where it lies. */
function viewerFor(files, isOriginal) {
  if (isOriginal || !files.includes(VIEWER_SPEC)) return {};
  // Another computer can have built it.
  if (process.env.PORT_SPEC_VIEWER) return { PORT_SPEC_VIEWER: process.env.PORT_SPEC_VIEWER };
  const folder = path.join(ROOT, 'dist', 'port-spec', 'viewer');
  const { status } = spawnSync('cargo', ['run', '-p', 'kangentic-artifact-viewer', '--example', 'build-page', '--', folder], {
    cwd: ROOT, stdio: ['ignore', 'inherit', 'inherit'], windowsHide: true,
  });
  if (status !== 0) throw new Error('The page for canvases did not build');
  return { PORT_SPEC_VIEWER: folder };
}

/** The folder in `dist/port-spec` that has the results. */
export function resultsFolder({ original, webkit }) {
  return `${original ? 'original' : 'port'}${webkit ? '-webkit' : ''}`;
}

/** The files of the screens that this build has not played. The key does not know the page for canvases, so its file always plays. */
export function screensLeft(screens, { wishes, isPlayed }) {
  if (wishes.again || wishes.whole) return screens;
  return screens.filter((spec) => !isPlayed(spec) || (spec === VIEWER_SPEC && !wishes.original));
}

/** Builds what the files need and plays the ones this build has not played. */
async function playAll({ screens, programs, results, wishes, output }) {
  const mode = unfinished(wishes);
  if (screens.length > 0) {
    // The container gets the page from outside, because it has no tools to build it.
    const folder = process.env.PORT_SPEC_PAGE ?? pageFor(wishes.original, wishes.devtools);
    results.useBuild('ui', runKey(buildKey(ROOT, folder, wishes.original), { ...mode, [wishes.date ?? SCREEN_DATE]: '1' }));
    const left = screensLeft(screens, { wishes, isPlayed: (spec) => results.isPlayed(ROOT, spec) });
    if (left.length < screens.length) console.log(`${screens.length - left.length} files were played before.`);
    results.forget(left);
    if (left.length > 0) await playScreens(left, { wishes, folder, output });
    results.reload();
    const leftOut = wishes.original ? [] : readLeftOut(ROOT);
    const ended = left.filter((spec) => isEndedByNode(results.casesOf(spec)?.filter(({ name }) => !leftOutEntry(leftOut, spec, name))));
    if (ended.length > 0) {
      console.log(`Node ended by itself in ${ended.length} files, so they are played again: ${ended.join(', ')}`);
      results.forget(ended);
      await playScreens(ended, { wishes, folder, output });
    }
  }
  if (programs.length > 0) {
    const { programFor } = await import('./port-spec/programs.mjs');
    const program = await programFor(ROOT, {
      isOriginal: wishes.original,
      withTools: wishes.devtools,
      targetFolder: () => cargoMetadata().target_directory,
    });
    // The screens wrote lines since these results were read.
    results.reload();
    results.useBuild('e2e', runKey(program.key, mode));
    const left = wishes.again || wishes.whole ? programs : programs.filter((spec) => !results.isPlayed(ROOT, spec));
    results.forget(left);
    if (left.length > 0) await play({ files: left, output, workers: 1, environment: { ...program.environment, ...mode } });
  }
  results.reload();
}

async function main() {
  const wishes = readArguments(process.argv.slice(2));
  if (wishes.vm) {
    const { writeVmFolder } = await import('./port-spec/vm-folder.mjs');
    await writeVmFolder(ROOT, path.resolve(wishes.vm), { targetFolder: () => cargoMetadata().target_directory });
    return 0;
  }
  if (wishes.webkit) console.log('The files in Rust stay out, because only Chromium plays them.');
  const specs = allSpecs(ROOT);
  const chosen = chosenSpecs(wishes, { specs, groups: readGroups(ROOT), changed: () => changedSpecs(ROOT, specs) });
  if (chosen.length === 0) {
    console.log('No spec looks at what this branch changed.');
    return 0;
  }
  const leftOut = readLeftOut(ROOT);
  const isLeftOut = (spec) => !wishes.original && Boolean(leftOutEntry(leftOut, spec, '*'));
  const isVm = mayStartAgents(ROOT);
  const mayPlay = (spec) => !spec.startsWith('e2e/') || mayRunHere(spec, { isVm });
  const playable = chosen.filter((spec) => mayPlay(spec) && !isLeftOut(spec));
  const screens = playable.filter((spec) => spec.startsWith('ui/'));
  const programs = playable.filter((spec) => spec.startsWith('e2e/'));

  const output = path.join(ROOT, 'dist', 'port-spec', resultsFolder(wishes));
  const results = openResults(output);
  if (!wishes.report) {
    const endTurn = takeTurn(path.join(ROOT, 'dist', 'port-spec'));
    try {
      results.reload();
      await playAll({ screens, programs, results, wishes, output });
    } finally {
      endTurn();
    }
  }

  const drawn = path.join(output, 'drawn.txt');
  const isDrawn = !wishes.original && fs.existsSync(drawn) ? drawnIds(fs.readFileSync(drawn, 'utf8')) : () => true;
  const names = listCases(ROOT, chosen.filter((spec) => !playable.includes(spec)));
  const judged = [];
  let isOldProgram = false;
  for (const spec of chosen) {
    if (!mayPlay(spec)) {
      for (const name of names.get(spec)) judged.push({ spec, name, status: 'needs the VM', about: '' });
    } else if (isLeftOut(spec)) {
      const { reason } = leftOutEntry(leftOut, spec, '*');
      for (const name of names.get(spec)) judged.push({ spec, name, status: 'left out', about: reason });
    } else {
      const cases = results.casesOf(spec);
      if (!cases) console.log(`${spec} has not been played.`);
      const others = cases && isRust(spec) ? otherCases(rustCases(ROOT, spec), cases) : [];
      if (others.length > 0) {
        isOldProgram = true;
        console.log(`${spec} was played by a program with other cases: ${others.join(', ')}`);
      }
      for (const one of withSetupErrors(cases ?? [])) {
        judged.push({ spec, name: one.name, ...judge({ ...one, spec }, { leftOut, isOriginal: wishes.original, isDrawn }) });
      }
    }
  }
  const lines = judged.map(({ spec, name, status, cause, about }) => (
    `${status}${cause ? ` [${cause}]` : ''}  ${spec}: ${name}${about ? `  (${about})` : ''}`
  ));
  fs.mkdirSync(output, { recursive: true });
  const report = path.join(output, 'cases.txt');
  fs.writeFileSync(report, `${lines.join('\n')}\n`);
  const failures = lines.filter((line) => line.startsWith('failed'));
  for (const line of failures.slice(0, SHOWN_FAILURES)) console.log(line);
  if (failures.length > SHOWN_FAILURES) console.log(`and ${failures.length - SHOWN_FAILURES} more that failed`);
  console.log(['', ...summary(judged), '', `One line per case: ${path.relative(ROOT, report)}`].join('\n'));
  // A file with no result did not load, or the run ended before it. `--report` only tells what there is.
  const isUnplayed = !wishes.report && playable.some((spec) => !results.casesOf(spec));
  const elsewhere = wishes.whole ? judged.filter(({ status }) => status === 'needs the VM').length : 0;
  if (elsewhere > 0) console.log(`${elsewhere} cases were not played, because they need the test container: npm run test:end-to-end`);
  return isUnplayed || isOldProgram || elsewhere > 0 || judged.some(({ status }) => status === 'failed') ? 1 : 0;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    process.exitCode = await main();
  } catch (error) {
    console.error(error instanceof Error ? error.message : String(error));
    process.exitCode = 2;
  }
}
