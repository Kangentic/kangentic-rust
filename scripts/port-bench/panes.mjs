// What Browser panes cost: the time until the first and the next one show their page, and the memory at rest without one, with
// one and with four. In turns, one window at a time, behind the others and without the keyboard. No agent starts.
//
//   npm run build
//   node scripts/port-bench/panes.mjs --program electron-build --program port:<exe> --template <folder>
//
//   --program <p>      electron-build or port:<exe>. Repeat it to compare
//   --template <dir>   the seeded home. The Electron build makes it there when it is not there yet
//   --rounds <n>       starts of each program (default 5)
//   --out <folder>     where panes.md and panes.json go (default a new temporary folder)
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { parseArgs } from 'node:util';
import { sleep } from './cdp.mjs';
import { format, summarizeRuns } from './numbers.mjs';
import { waitForBoard } from './page-probes.mjs';
import { describeProgram, liveDataFolders, refuseLiveFolder, startProgram } from './programs.mjs';
import { copyHome, seedHome } from './seed.mjs';
import { stopCore } from './start.mjs';
import { startWindow } from './system.mjs';

const CARDS = 100;
const PANES = 4;
/** A browser goes on working for some seconds after a page is there. */
const SETTLE_MS = 5000;
const WATCH_MS = 1000;
const ROWS = [
  ['first', 'First pane until its page is loaded, ms'],
  ['next', 'Next pane, the middle of three, ms'],
  ['memory0', 'Memory at rest, MB'],
  ['memory1', 'Memory at rest with one pane, MB'],
  ['memory4', 'Memory at rest with four panes, MB'],
];

const { values: options } = parseArgs({
  options: {
    program: { type: 'string', multiple: true, default: [] },
    template: { type: 'string' },
    rounds: { type: 'string', default: '5' },
    out: { type: 'string' },
  },
});

const placeOfPane = (index) => ({ x: 100 + (index % 2) * 700, y: 100 + Math.floor(index / 2) * 420, width: 680, height: 400 });

/** Runs in the page of 0.74.0. Gives the ms until the page of the pane is loaded. */
function openInElectron({ url, bounds }) {
  return new Promise((resolve) => {
    const from = performance.now();
    const view = document.createElement('webview');
    view.setAttribute('partition', 'persist:kng-bench');
    view.setAttribute('src', url);
    view.style.cssText = `position:fixed;z-index:99999;left:${bounds.x}px;top:${bounds.y}px;width:${bounds.width}px;height:${bounds.height}px`;
    view.addEventListener('did-finish-load', () => resolve(performance.now() - from), { once: true });
    document.body.append(view);
  });
}

/** Runs in the page of the port, and asks as its own screens do. */
async function openInPort({ url, index, bounds }) {
  const { invoke } = window.__TAURI__.core;
  const from = performance.now();
  const key = 900 + index;
  const given = { key, src: url, partition: 'persist:kng-bench', allowsPopups: true, hearsFrames: false };
  const { pane } = JSON.parse(await invoke('core_request', { name: 'pane.open', params: JSON.stringify(given) }));
  await invoke('pane_place', { pane, place: { bounds, cuts: [], isShown: true, takesInput: true } });
  const params = JSON.stringify({ key, script: 'document.readyState === "complete" && document.title' });
  const until = from + 20_000;
  while (JSON.parse(await invoke('core_request', { name: 'pane.run', params }).catch(() => 'null') ?? 'null') !== 'A page') {
    if (performance.now() > until) throw new Error('the page of the pane did not load');
    await new Promise((resolve) => { setTimeout(resolve, 5); });
  }
  return performance.now() - from;
}

async function measure(program, home, seeded, address, logFile) {
  const running = await startProgram(program, home, { logFile });
  const { page } = running;
  try {
    await page.evaluateWhenReady(waitForBoard, { card: program.screen.card, count: seeded.count, timeoutMs: 60_000 }, 90_000);
    if (running.tookForeground()) throw new Error('its window took the keyboard');
    running.sendToBack();
    const memory = async () => {
      await sleep(SETTLE_MS);
      const end = startWindow(() => running.root, running.options);
      await sleep(WATCH_MS);
      const { programBytes, outsidePercent } = end();
      return { value: programBytes / 1024 / 1024, outsidePercent };
    };
    const open = async (index) => {
      const end = startWindow(() => running.root, running.options);
      const work = program.kind === 'port' ? openInPort : openInElectron;
      const value = await page.evaluate(work, { url: `${address}/${index}`, index, bounds: placeOfPane(index) });
      return { value, outsidePercent: end().outsidePercent };
    };
    const values = { memory0: await memory(), first: await open(0), memory1: await memory() };
    const next = [];
    for (let index = 1; index < PANES; index += 1) next.push(await open(index));
    values.next = next.toSorted((one, other) => one.value - other.value)[1];
    values.memory4 = await memory();
    if (running.tookForeground()) throw new Error('a pane took the keyboard');
    return values;
  } finally {
    await running.stop({ closes: program.kind !== 'port' });
    // After its window, which would start another one.
    if (program.kind === 'port') stopCore(program, home);
  }
}

async function main() {
  const programs = options.program.map(describeProgram);
  if (programs.length === 0 || !options.template) throw new Error('Name programs with --program, and the seeded home with --template');
  const template = path.resolve(options.template);
  refuseLiveFolder(template, liveDataFolders());
  const work = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'port-panes-')));
  const out = options.out ? path.resolve(options.out) : work;
  fs.mkdirSync(out, { recursive: true });
  const logFile = path.join(out, 'programs.log');
  const seedFile = `${template}.json`;
  if (!fs.existsSync(seedFile)) {
    fs.mkdirSync(template, { recursive: true });
    fs.writeFileSync(seedFile, JSON.stringify(await seedHome(describeProgram('electron-build'), template, logFile, CARDS)));
  }
  const seeded = JSON.parse(fs.readFileSync(seedFile, 'utf8'));
  const site = http.createServer((_request, response) => {
    const lines = Array.from({ length: 300 }, (_unused, index) => `<p>A line of a page that somebody looks at beside a task, number ${index}.</p>`);
    response.setHeader('content-type', 'text/html');
    response.end(`<!doctype html><title>A page</title><body style="margin:20px;font:16px sans-serif">${lines.join('')}</body>`);
  });
  await new Promise((resolve) => { site.listen(0, '127.0.0.1', resolve); });
  const taken = programs.map(() => []);
  const home = path.join(work, 'home');
  try {
    for (let round = 0; round < Number(options.rounds); round += 1) {
      // Every round begins with the next program.
      for (let turn = 0; turn < programs.length; turn += 1) {
        const at = (round + turn) % programs.length;
        fs.rmSync(home, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
        copyHome(template, home);
        const values = await measure(programs[at], home, seeded, `http://127.0.0.1:${site.address().port}`, logFile);
        taken[at].push(values);
        console.log(`${options.program[at]}, round ${round + 1}: ${ROWS.map(([id]) => `${id} ${values[id].value.toFixed(0)}`).join(', ')}`);
        fs.writeFileSync(path.join(out, 'panes.json'), JSON.stringify({ programs: options.program, taken }, null, 1));
      }
    }
  } finally {
    site.close();
  }
  const cell = (runs, id) => {
    const { middle, lowest, highest, rough } = summarizeRuns(runs.map((run) => run[id]));
    return `${format(middle)} (${format(lowest)} to ${format(highest)})${rough ? ', rough' : ''}`;
  };
  const table = [
    `| | ${programs.map(({ label }, index) => `${index + 1}: ${label}`).join(' | ')} |`, `|---|${programs.map(() => '---|').join('')}`,
    ...ROWS.map(([id, name]) => `| ${name} | ${taken.map((runs) => cell(runs, id)).join(' | ')} |`),
  ].join('\n');
  fs.writeFileSync(path.join(out, 'panes.md'), `${table}\n`);
  console.log(`\n${table}\n\nWritten to ${out}`);
  fs.rmSync(home, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
}

try {
  await main();
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
