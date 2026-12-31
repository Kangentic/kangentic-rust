/**
 * Records which functions of the page a start and the first openings after it run, into `crates/app/first-functions.txt`. The
 * browser compiles these ahead, all at once, and any other one at its first call. Windows only.
 *
 *   npm run build                                        the Electron app, which fills the test home
 *   cargo run -p kangentic-app -- screens --small        the page, whose names stay in target/page-names
 *   cargo build --release -p kangentic-app
 *   node scripts/port-chromium.mjs ready --profile release
 *   node scripts/port-first-functions.mjs [--program <kangentic-app.exe>] [--check]
 *
 * It starts the app with 100 and with 500 tasks, with a trace of the browser. With 100 it also opens what somebody may open
 * first (`openFirstThings` of `port-actions/actions.mjs`). No agent and no shell starts. A list that is a little old does no
 * harm: a new function is compiled at its first call, as all were before. So record it again when a start got slower, or when
 * `screens --small` says that the page has few of its names. `--check` writes nothing, and says what a program still
 * compiles at first calls although it has the list.
 */
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { parseArgs } from 'node:util';
import { openFirstThings } from './port-actions/actions.mjs';
import { sleep } from './port-bench/cdp.mjs';
import { waitForBoard } from './port-bench/page-probes.mjs';
import { describeProgram, DRIVEN_SWITCHES, liveDataFolders, refuseLiveFolder, repositoryRoot, startProgram, stopRunningProgram } from './port-bench/programs.mjs';
import { copyHome, seedHome } from './port-bench/seed.mjs';
import { stopCore } from './port-bench/start.mjs';

/** `tracedSeconds` counts from the start of the browser on, with room for a computer that is busy. */
const STARTS = [{ count: 100, opens: true, tracedSeconds: 30 }, { count: 500, opens: false, tracedSeconds: 20 }];
/** The services begin after the board, and the page then hears of them. */
const SETTLE_MS = 4000;
/** The trace is written when its seconds are over, and the window has to be there until then. */
const TRACE_TIMEOUT_MS = 60_000;
/** V8's word for one function that is compiled because it was called. */
const FIRST_CALL = 'wasm.CompileLazy';
/** In the kind of each event that V8 writes about wasm. */
const OF_WASM = 'v8.wasm';

const { values: options } = parseArgs({
  options: { program: { type: 'string' }, check: { type: 'boolean', default: false } },
});
const { target_directory: target } = JSON.parse(execFileSync('cargo', ['metadata', '--no-deps', '--format-version', '1'], { cwd: repositoryRoot, encoding: 'utf8', maxBuffer: 1 << 28 }));
const executable = path.resolve(options.program ?? path.join(target, 'release', 'kangentic-app.exe'));
const app = path.join(repositoryRoot, 'crates', 'app');
const pageWithNames = options.check ? null : pageOf(executable);
const work = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'port-first-functions-')));
refuseLiveFolder(work, liveDataFolders());
const logFile = path.join(work, 'programs.log');
/** Ends the core of the start that is being traced. It outlives its window. */
let endCore = null;

/** The page in this program, with its names. The numbers of another page would get the names of functions that no start calls. */
function pageOf(program) {
  const number = fs.readFileSync(path.join(app, 'screens', 'page-number.txt'), 'utf8').trim();
  const page = path.join(target, 'page-names', `${number}.wasm`);
  if (!fs.existsSync(page)) throw new Error(`${page} is missing. Build the page with screens --small`);
  if (!fs.readFileSync(program).includes(number)) throw new Error(`${program} has another page than crates/app/screens. Build it again`);
  return page;
}

function removeWork() {
  fs.rmSync(work, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
}

// Without this, Ctrl+C would leave the app and its core running.
process.once('SIGINT', () => {
  console.error('Stopping: closing the program first');
  stopRunningProgram().then(() => endCore?.()).then(removeWork).catch((error) => console.error(error.message)).finally(() => process.exit(130));
});

/** The numbers of the functions that one start compiles at their first call, and the time that takes on the page's thread. */
async function firstCalls({ count, opens, tracedSeconds }) {
  const template = path.join(work, `seed-${count}`);
  const seeded = await seedHome(describeProgram('electron-build'), template, logFile, count);
  const home = path.join(work, `home-${count}`);
  copyHome(template, home);

  const traceFile = path.join(work, `trace-${count}.json`);
  const switches = [
    'trace-startup=v8.wasm,disabled-by-default-v8.wasm.detailed', `trace-startup-file=${traceFile}`,
    `trace-startup-duration=${tracedSeconds}`, 'trace-startup-format=json',
    // Else the functions of the last list would be missing in this one.
    ...(options.check ? [] : ['js-flags=--no-wasm-compilation-hints']),
  ];
  const described = describeProgram(`port:${executable}`);
  const program = {
    ...described,
    environmentFor: (folder, port) => ({ ...described.environmentFor(folder, port), [DRIVEN_SWITCHES]: switches.join('\n') }),
  };
  endCore = () => {
    endCore = null;
    stopCore(program, home);
  };
  const running = await startProgram(program, home, { logFile });
  try {
    const { page } = running;
    await page.evaluateWhenReady(waitForBoard, { card: program.screen.card, count, timeoutMs: 60_000 });
    running.sendToBack();
    await sleep(SETTLE_MS);
    if (opens) await openFirstThings({ page, program, seeded });
    const openedBy = (Date.now() - running.spawnedAt) / 1000;
    if (openedBy > tracedSeconds) throw new Error(`the trace ended after ${tracedSeconds} s, and the last thing opened after ${openedBy.toFixed(0)} s`);
    for (let waited = 0; !fs.existsSync(traceFile); waited += 250) {
      if (waited > TRACE_TIMEOUT_MS) throw new Error('the browser wrote no trace. Is this a build whose browser can be driven?');
      await sleep(250);
    }
    await sleep(1000);
  } finally {
    // The window first. One that loses its core starts another.
    await running.stop({ keepCore: true, closes: true }).finally(() => endCore?.());
  }
  const { traceEvents } = JSON.parse(fs.readFileSync(traceFile, 'utf8'));
  if (!traceEvents.some((event) => event.cat?.includes(OF_WASM))) throw new Error('the trace says nothing of wasm. Chromium may name it another way now');
  const calls = traceEvents.filter((event) => event.name === FIRST_CALL);
  const milliseconds = calls.reduce((sum, event) => sum + (event.dur ?? 0), 0) / 1000;
  console.log(`${count} tasks: ${calls.length} functions compiled at their first call, ${milliseconds.toFixed(0)} ms`);
  return calls.map((event) => event.args.func_index);
}

try {
  const numbers = new Set();
  for (const start of STARTS) for (const number of await firstCalls(start)) numbers.add(number);
  if (!options.check) {
    if (numbers.size === 0) throw new Error('the trace names no function');
    const numbersFile = path.join(work, 'numbers.json');
    fs.writeFileSync(numbersFile, JSON.stringify([...numbers].sort((left, right) => left - right)));
    execFileSync('cargo', ['run', '-p', 'kangentic-symbols', '--', 'first', pageWithNames, numbersFile, path.join(app, 'first-functions.txt')], { cwd: repositoryRoot, stdio: 'inherit' });
    console.log('The next `screens --small` puts them into the page.');
  }
} finally {
  removeWork();
}
