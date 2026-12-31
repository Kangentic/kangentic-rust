// Times every action somebody feels in Electron 0.74.0 and in the Rust port, on this computer (Windows only).
//
//   npm run build
//   cargo run -p kangentic-app -- screens --small      the page that ships. Without --small it is another, larger one
//   cargo build --profile ship -p kangentic-app
//   node scripts/port-actions.mjs
//
//   --port <exe>       the port's program (default target/ship/kangentic-app.exe)
//   --only <ids>       only these rows, by id, separated by commas. `--list` names them
//   --program <kinds>  electron, port or both (default both)
//   --runs <n>         measured runs per program after a warm-up (default 5). A run starts it once for each kind of row
//   --hold <ms>        the proof: also measure with the page's thread held this long at each press
//   --profile          take a processor profile of the page for each action, in each run and program
//   --cost-seconds <n> how long the idle program is watched (default 60)
//   --seed <folder>    keep the seeded data here, and use it when it is there already. A new one may hold no `home`
//   --out <folder>     where the table, results.json and the log go (default: the run folder)
//   --list             name the rows and end
//
// The rows are those of scripts/port-actions/rows.json, and numbers.mjs beside it says what each kind has to
// reach. Neither program starts an agent or a shell here. The rows
// that need one run in the test container: node scripts/port-actions/port-box-agents.mjs.
//
// Programs take turns, one window at a time, behind the others and without the keyboard.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { parseArgs } from 'node:util';
import { ACTIONS, goToProject } from './port-actions/actions.mjs';
import { buildTable, compareRuns, heldTable, lateChanges, skippedRows } from './port-actions/numbers.mjs';
import { installClock } from './port-actions/press.mjs';
import { followPage } from './port-actions/profile.mjs';
import { addUnreadConversations, seedActions } from './port-actions/seed.mjs';
import { sleep } from './port-bench/cdp.mjs';
import { format, runOrder } from './port-bench/numbers.mjs';
import { BLOCK_COLORS, installProbes, waitForBoard } from './port-bench/page-probes.mjs';
import { describeProgram, homeFolders, liveDataFolders, refuseLiveFolder, repositoryRoot, startProgram, stopRunningProgram } from './port-bench/programs.mjs';
import { stopCore } from './port-bench/start.mjs';
import { displayRefreshRate, startWindow } from './port-bench/system.mjs';

/** After the board shows, the first-run work and the search index still have to finish. */
const SETTLE_MS = 8000;

function fail(message) {
  console.error(message);
  process.exit(1);
}

const { values: options } = parseArgs({
  options: {
    port: { type: 'string', default: path.join(repositoryRoot, 'target', 'ship', 'kangentic-app.exe') },
    only: { type: 'string' },
    program: { type: 'string', default: 'both' },
    runs: { type: 'string', default: '5' },
    hold: { type: 'string', default: '0' },
    profile: { type: 'boolean', default: false },
    'cost-seconds': { type: 'string', default: '60' },
    seed: { type: 'string' },
    out: { type: 'string' },
    list: { type: 'boolean', default: false },
  },
});

if (options.list) {
  for (const action of ACTIONS) console.log(`${action.id.padEnd(16)} ${action.rows.join(', ')}${action.needsAgents ? ' (in the test container)' : ''}`);
  process.exit(0);
}

const only = options.only?.split(',') ?? null;
const unknown = only?.find((id) => !ACTIONS.some((action) => action.id === id));
if (unknown !== undefined) fail(`There is no row "${unknown}". The rows: ${ACTIONS.map((action) => action.id).join(', ')}`);
const wanted = ACTIONS.filter((action) => !only || only.includes(action.id));
for (const action of wanted.filter((one) => one.needsAgents)) console.log(`Not here: "${action.rows.join(', ')}" starts agents. It runs in the test container.`);
const actions = wanted.filter((action) => !action.needsAgents);
if (actions.length === 0) process.exit(0);
const [runs, holdMs, costSeconds] = [options.runs, options.hold, options['cost-seconds']].map(Number);
if (!Number.isInteger(runs) || runs < 1) fail('--runs has to be a whole number above 0');
if (!(holdMs >= 0) || !(costSeconds > 0)) fail('--hold and --cost-seconds have to be numbers');
if (!['electron', 'port', 'both'].includes(options.program)) fail('--program has to be electron, port or both');

const electron = describeProgram('electron-build');
const programs = [
  ...(options.program === 'port' ? [] : [electron]),
  ...(options.program === 'electron' ? [] : [describeProgram(`port:${options.port}`)]),
];

// Asked before anything is written, and again for where a link leads.
for (const folder of [options.seed, options.out]) if (folder) refuseLiveFolder(path.resolve(folder), liveDataFolders());
const work = options.seed ? path.resolve(options.seed) : fs.mkdtempSync(path.join(os.tmpdir(), 'port-actions-'));
const out = options.out ? path.resolve(options.out) : work;
for (const folder of [work, out]) {
  fs.mkdirSync(folder, { recursive: true });
  refuseLiveFolder(fs.realpathSync(folder), liveDataFolders());
}
const root = fs.realpathSync(work);
const home = path.join(root, 'home');
const template = path.join(root, 'template');
const seedFile = path.join(root, 'seeded.json');
const logFile = path.join(out, 'programs.log');
const profileOf = (program) => path.join(root, `profile-${program.kind}`);
const refreshMs = 1000 / displayRefreshRate();
const removing = { recursive: true, force: true, maxRetries: 20, retryDelay: 250 };

/** Put the seeded home back at the path its databases name, with the browser folder of the program's warm-up. */
function restoreHome(program) {
  fs.rmSync(home, removing);
  fs.cpSync(template, home, { recursive: true });
  const profile = path.join(home, 'user-data');
  fs.rmSync(profile, removing);
  if (fs.existsSync(profileOf(program))) fs.cpSync(profileOf(program), profile, { recursive: true });
}

/** The window goes first and its core after it. A window that loses its core starts another, which would hold the home. */
async function stop(running) {
  if (running.program.kind !== 'port') {
    await running.stop();
    return;
  }
  await running.stop({ keepCore: true });
  try {
    stopCore(running.program, home);
  } catch (error) {
    console.log(`  the core did not end when asked: ${error.message.split('\n')[0]}`);
    await running.stop({ closes: false });
  }
}

/** One start of a program, with the actions of one kind of start in it. */
async function measure(program, seeded, startKind, startActions, { hold, isWarmUp = false, run }) {
  restoreHome(program);
  if (startKind === 'unread') addUnreadConversations(home, seeded);
  const running = await startProgram(program, home, { logFile });
  const { page } = running;
  const result = { numbers: {}, notes: {}, skipped: {} };
  try {
    await page.evaluateWhenReady(waitForBoard, { card: program.screen.card, count: seeded.projects.bench.count, timeoutMs: 60_000 });
    running.sendToBack();
    if (running.tookForeground()) console.log('  its window took the foreground');
    if (startKind !== 'unread') await sleep(SETTLE_MS);
    if (isWarmUp) return result;
    await page.evaluate(installProbes, { terminal: program.screen.terminal, colors: BLOCK_COLORS, refreshMs });
    for (const action of startActions) {
      await page.evaluate(installClock, { holdMs: hold });
      const end = startWindow(() => running.root, running.options);
      const names = [];
      const follow = options.profile ? await followPage(page) : null;
      try {
        await action.run({
          program, running, page, seeded, home, refreshMs, holdMs: hold, costMs: costSeconds * 1000,
          record: (name, kind, value, more = {}) => {
            names.push(name);
            result.numbers[name] = { kind, row: action.id, value, ...more };
          },
          skip: (name, why) => {
            result.skipped[name] = why;
            console.log(`  ${name}: ${why}`);
          },
          note: (name, note) => {
            result.notes[name] = note;
            follow?.mark(name, note);
          },
        });
      } catch (error) {
        // A gap that is known goes through `skip`. This is an error, so the script ends with one too.
        process.exitCode = 1;
        result.skipped[action.id] = error.message;
        console.log(`  ${action.id}: ${error.message}`);
        await savePicture(page, `${program.kind}-${run}-${action.id}`);
        // Whatever is open would be in the way of the next action.
        await page.send('Page.reload');
        await sleep(1000);
        await page.evaluateWhenReady(waitForBoard, { card: program.screen.card, count: 1, timeoutMs: 60_000 });
        await sleep(3000);
        await page.evaluate(installProbes, { terminal: program.screen.terminal, colors: BLOCK_COLORS, refreshMs });
        await page.evaluate(installClock, { holdMs: hold });
        // It can have failed in another project, and each action starts in this one.
        await goToProject(page, seeded.projects.bench);
      }
      const { outsidePercent } = end();
      for (const name of names) result.numbers[name].outsidePercent = outsidePercent;
      if (follow) fs.writeFileSync(path.join(out, `profile-${program.kind}-${action.id}-${run}.json`), JSON.stringify(await follow.end(), null, 2));
      console.log(`  ${action.id}, other use ${outsidePercent.toFixed(0)}%: ${names.map((name) => `${name} ${format(result.numbers[name].value)}`).join('; ')}`);
    }
    return result;
  } finally {
    await stop(running);
  }
}

async function savePicture(page, name) {
  try {
    const { data } = await page.send('Page.captureScreenshot', { format: 'png' });
    fs.writeFileSync(path.join(out, `${name}.png`), Buffer.from(data, 'base64'));
  } catch {
    // The page is gone, and the message above says why.
  }
}

const results = { free: programs.map(() => []), held: programs.map(() => []) };

function save() {
  const [electronAt, portAt] = [programs.findIndex((program) => program.kind !== 'port'), programs.findIndex((program) => program.kind === 'port')];
  const rows = compareRuns(results.free[electronAt] ?? [], results.free[portAt] ?? [], refreshMs);
  const lines = buildTable(rows);
  const late = lateChanges(rows, refreshMs);
  if (late.length > 0) lines.push('', 'The page still changed this long after the end of the time. Look whether it ended too early:', '', ...late);
  const skipped = programs.flatMap((program, index) => skippedRows(program.label, results.free[index]));
  if (skipped.length > 0) lines.push('', 'Not measured:', '', ...skipped);
  for (const [index, program] of programs.entries()) {
    if (results.held[index].length > 0) lines.push('', `${program.label}, the page's thread held:`, '', ...heldTable(results.free[index], results.held[index], holdMs));
  }
  const computer = {
    processor: os.cpus()[0].model.trim(), logicalProcessors: os.cpus().length, refreshMs,
    commit: execFileSync('git', ['-C', repositoryRoot, 'rev-parse', '--short', 'HEAD'], { encoding: 'utf8' }).trim(),
  };
  fs.writeFileSync(path.join(out, 'table.md'), `${lines.join('\n')}\n`);
  fs.writeFileSync(path.join(out, 'results.json'), JSON.stringify({ computer, programs: programs.map((program) => program.label), results }, null, 2));
  return lines.join('\n');
}

// Without this, Ctrl+C would leave the measured program running.
process.once('SIGINT', () => {
  console.error('Stopping: closing the program first');
  stopRunningProgram().finally(() => process.exit(130));
});

if (!fs.existsSync(seedFile)) {
  console.log('Making the data: three projects with 1,100 tasks, and a long conversation');
  for (const folder of [home, template]) if (fs.existsSync(folder)) fail(`${folder} is there, and this script did not finish it. Delete it, or name another folder`);
  fs.mkdirSync(home, { recursive: true });
  try {
    fs.writeFileSync(seedFile, JSON.stringify(await seedActions(electron, home, template, logFile)));
  } catch (error) {
    for (const folder of [home, template]) fs.rmSync(folder, removing);
    throw error;
  }
}
const seeded = JSON.parse(fs.readFileSync(seedFile, 'utf8'));
if (seeded.projects.bench.path !== homeFolders(home).project) fail(`${root} was seeded at another path or for another task. Seed it again.`);

const startKinds = [...new Set(actions.map((action) => action.starts))];
try {
  for (const { round, program: index, warmUp } of runOrder(programs.length, runs)) {
    const program = programs[index];
    console.log(`${program.label}, ${warmUp ? 'warm-up' : `run ${round} of ${runs}`}`);
    if (warmUp) {
      if (fs.existsSync(profileOf(program))) continue;
      await measure(program, seeded, 'board', [], { hold: 0, isWarmUp: true });
      if (fs.existsSync(path.join(home, 'user-data'))) fs.cpSync(path.join(home, 'user-data'), profileOf(program), { recursive: true });
      continue;
    }
    for (const [list, hold] of [[results.free, 0], ...(holdMs > 0 ? [[results.held, holdMs]] : [])]) {
      if (hold > 0) console.log(`  held ${hold} ms`);
      const run = { numbers: {}, notes: {}, skipped: {} };
      for (const kind of startKinds) {
        const part = await measure(program, seeded, kind, actions.filter((action) => action.starts === kind), { hold, run: `${round}${hold > 0 ? '-held' : ''}` });
        for (const field of ['numbers', 'notes', 'skipped']) Object.assign(run[field], part[field]);
      }
      list[index].push(run);
      save();
    }
  }
} finally {
  console.log(`\n${save()}\n\nKept: ${out}`);
  if (!options.seed) for (const folder of [home, template, ...programs.map(profileOf)]) fs.rmSync(folder, removing);
}
