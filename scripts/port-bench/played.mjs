// How the port's real window types and drags beside many busy agents, on this computer. It starts no agent: a script in
// the page plays them (`played-agents.mjs`).
//
//   node scripts/port-bench/played.mjs --program port:<exe> --template <folder>
//
//   --program <p>      port:<exe>. Repeat it to compare
//   --template <dir>   the seeded home. It is made there by the Electron build when it is not there yet
//   --steps <list>     busy agents at each step (default 1,8,20,40,60,80)
//   --rounds <n>       times each program climbs, in turns (default 3)
//   --profile          also says in which functions the page spends its time at each step
//   --trace            the same for the browser's own work, such as styles and paint
//   --out <folder>     where table.md and results.json go (default a new temporary folder)
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { parseArgs } from 'node:util';
import { sleep } from './cdp.mjs';
import { gesturesOn } from './gestures.mjs';
import { droppedShare, median } from './numbers.mjs';
import { BLOCK_COLORS, installProbes, waitForBoard } from './page-probes.mjs';
import { playAgents } from './played-agents.mjs';
import { profilePage } from './profile.mjs';
import { tracePage } from './trace.mjs';
import { describeProgram, liveDataFolders, refuseLiveFolder, startProgram } from './programs.mjs';
import { copyHome, DRAG_LANES, seedHome } from './seed.mjs';
import { stopCore } from './start.mjs';
import { displayRefreshRate, startWindow } from './system.mjs';

const CARDS = 240;
const SETTLE_MS = 5000;
const LOAD_MS = 5000;
/** Three times the keys of the bench at each step, because the slowest tenth has to mean something. */
const KEY_ROUNDS = 3;

const { values: options } = parseArgs({
  options: {
    program: { type: 'string', multiple: true, default: [] },
    template: { type: 'string' },
    steps: { type: 'string', default: '1,8,20,40,60,80' },
    rounds: { type: 'string', default: '3' },
    profile: { type: 'boolean', default: false },
    trace: { type: 'boolean', default: false },
    out: { type: 'string' },
  },
});

/** Middle and slowest tenth of each part of the way of a key, in ms after the one before it. */
function partsOfWay(keys, ways) {
  const whole = keys.flatMap((key) => {
    const way = ways.find(({ sentAt }) => sentAt >= key.keyAt - 0.1);
    if (!way?.cameAt) return [];
    const at = [key.keyAt, way.sentAt, way.cameAt, way.takenAt, key.keyAt + key.frame, key.keyAt + key.drawn, key.keyAt + key.milliseconds];
    return [at.slice(1).map((time, index) => time - at[index])];
  });
  const names = ['until the page sends it', 'there and back', 'the page takes it in', 'until its frame', 'the frame draws', 'until the screen has it'];
  return names.map((name, index) => {
    const values = whole.map((parts) => parts[index]);
    return `${name} ${median(values).toFixed(1)} (${ninetieth(values).toFixed(1)})`;
  });
}

const ninetieth = (values) => [...values].sort((left, right) => left - right)[Math.floor(values.length * 0.9)];

/** What the page's thread was busy with since the page loaded, in ms, as the browser counts it. */
async function readWork(page) {
  const { metrics } = await page.send('Performance.getMetrics');
  const of = (name) => metrics.find((metric) => metric.name === name).value * 1000;
  return { all: of('TaskDuration'), program: of('ScriptDuration'), styles: of('RecalcStyleDuration'), layout: of('LayoutDuration') };
}

async function climb(program, home, seeded, steps, logFile) {
  const refreshMs = 1000 / displayRefreshRate();
  const running = await startProgram(program, home, { logFile });
  const { page } = running;
  const { screen } = program;
  const rows = [];
  try {
    const board = { card: screen.card, count: seeded.count, timeoutMs: 60_000 };
    await page.evaluateWhenReady(waitForBoard, board, 90_000);
    running.sendToBack();
    const [home0, away] = DRAG_LANES;
    const [dragged, , ...taskIds] = seeded.cards[home0];
    const played = { colors: BLOCK_COLORS, projectId: seeded.projectId, taskIds };
    await page.send('Page.enable');
    await page.send('Performance.enable');
    await page.send('Page.addScriptToEvaluateOnNewDocument', { source: `document.addEventListener('readystatechange', () => { (${playAgents})(${JSON.stringify(played)}); }, { once: true });` });
    await page.send('Page.reload');
    await sleep(1000);
    await page.evaluateWhenReady(waitForBoard, board, 90_000);
    await page.send('Emulation.setFocusEmulationEnabled', { enabled: true });
    await page.evaluate(installProbes, { terminal: screen.terminal, colors: BLOCK_COLORS, refreshMs });
    // What the page still asks for once its board is there.
    await sleep(5000);
    const openWindow = () => startWindow(() => running.root, running.options);
    const { dragCard, timeKeys, timeDrags } = gesturesOn({ page, screen, refreshMs, openWindow });
    for (const lane of [away, home0]) await dragCard(dragged, lane);
    for (const agents of steps) {
      await page.evaluate((count) => window.__played.start(count), agents);
      await page.waitFor(({ tab, count }) => document.querySelectorAll(tab).length >= count, { tab: screen.terminalTab, count: agents }, { what: `${agents} terminals` });
      await sleep(SETTLE_MS);
      const end = openWindow();
      const before = await page.evaluate(() => window.__played.told);
      const workBefore = await readWork(page);
      const workFrom = performance.now();
      await sleep(LOAD_MS);
      const work = await readWork(page);
      const seconds = (performance.now() - workFrom) / 1000;
      for (const [name, was] of Object.entries(workBefore)) work[name] = (work[name] - was) / seconds;
      const told = await page.evaluate(() => window.__played.told) - before;
      const used = end();
      if (options.trace) console.log((await tracePage(page, 3000)).join('\n'));
      if (options.profile) console.log((await profilePage(page, LOAD_MS)).join('\n'));
      const times = [];
      const keys = [];
      let outsidePercent = 0;
      for (let round = 0; round < KEY_ROUNDS; round += 1) {
        const typed = await timeKeys();
        times.push(...typed.times);
        keys.push(...typed.keys);
        outsidePercent = Math.max(outsidePercent, typed.outsidePercent);
      }
      const { drags } = await timeDrags(dragged, home0, away);
      const row = {
        agents, times, key: median(times), key90: ninetieth(times), longestKey: Math.max(...times), dropped: droppedShare(drags),
        longestFrame: Math.max(...drags.map((drag) => drag.longestGapMs)), cores: used.programCorePercent / 100, told, work, outsidePercent,
      };
      rows.push(row);
      const ways = await page.evaluate(() => window.__played.ways.splice(0));
      row.way = partsOfWay(keys, ways);
      console.log(`  ${agents} agents: key ${row.key.toFixed(1)}, 9 of 10 ${row.key90.toFixed(1)}, longest ${row.longestKey.toFixed(1)}, drops ${row.dropped.toFixed(1)}%, longest frame ${row.longestFrame.toFixed(1)}, ${row.cores.toFixed(2)} cores, ${told} pushes in 5 s, others used ${outsidePercent.toFixed(0)}%`);
      console.log(`    the page worked ${Object.entries(work).map(([name, spent]) => `${name} ${spent.toFixed(0)}`).join(', ')} ms a second`);
      console.log(`    ${row.way.join(', ')}`);
    }
  } catch (error) {
    const shot = await page.send('Page.captureScreenshot').catch(() => null);
    const lines = await page.evaluate(() => window.__played?.agents.filter(({ number }) => number !== null)
      .map(({ updates, ...line }) => ({ ...line, waiting: line.waiting.length, isHeard: updates !== null }))).catch(() => null);
    console.log(`the terminals that were joined: ${JSON.stringify(lines)}`);
    if (shot) fs.writeFileSync(path.join(path.dirname(logFile), 'failed.png'), Buffer.from(shot.data, 'base64'));
    throw error;
  } finally {
    try {
      stopCore(program, home);
    } finally {
      await running.stop({ closes: false });
    }
  }
  return rows;
}

/** The middle of the climbs, and how far apart they were. */
function tableOf(climbs) {
  const lines = ['| Program | Agents | Key, ms | 9 of 10 keys, ms | Drag drops, % | Longest frame, ms | Cores |', '| --- | ---: | ---: | ---: | ---: | ---: | ---: |'];
  for (const { label, rounds } of climbs) {
    for (const agents of new Set(rounds.flat().map((row) => row.agents))) {
      const rows = rounds.flat().filter((row) => row.agents === agents);
      const cell = (name, digits) => {
        const values = rows.map((row) => row[name]);
        return `${median(values).toFixed(digits)} (${Math.min(...values).toFixed(digits)} to ${Math.max(...values).toFixed(digits)})`;
      };
      lines.push(`| ${[label, agents, cell('key', 1), cell('key90', 1), cell('dropped', 1), cell('longestFrame', 1), cell('cores', 2)].join(' | ')} |`);
    }
  }
  return lines.join('\n');
}

async function main() {
  const programs = options.program.map(describeProgram);
  if (programs.length === 0 || programs.some((program) => program.kind !== 'port')) throw new Error('Name programs with --program port:<exe>');
  if (!options.template) throw new Error('--template names the folder of the seeded home');
  const template = path.resolve(options.template);
  refuseLiveFolder(template, liveDataFolders());
  const work = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'port-played-')));
  const out = options.out ? path.resolve(options.out) : work;
  fs.mkdirSync(out, { recursive: true });
  const logFile = path.join(out, 'programs.log');
  const seedFile = `${template}.json`;
  if (!fs.existsSync(seedFile)) {
    fs.mkdirSync(template, { recursive: true });
    const seeded = await seedHome(describeProgram('electron-build'), template, logFile, CARDS);
    fs.writeFileSync(seedFile, JSON.stringify(seeded));
  }
  const seeded = JSON.parse(fs.readFileSync(seedFile, 'utf8'));
  const { DatabaseSync } = await import('node:sqlite');
  const index = new DatabaseSync(path.join(template, 'data', 'index.db'), { readOnly: true });
  seeded.projectId = index.prepare('SELECT id FROM projects').get().id;
  index.close();
  const steps = options.steps.split(',').map(Number);
  const climbs = programs.map((program, place) => ({ label: `${place + 1}: ${path.basename(program.executable)}`, rounds: [] }));
  for (let round = 0; round < Number(options.rounds); round += 1) {
    const order = round % 2 === 0 ? [...programs.keys()] : [...programs.keys()].reverse();
    for (const place of order) {
      console.log(`${climbs[place].label}, round ${round + 1}`);
      const home = path.join(work, 'home');
      fs.rmSync(home, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
      copyHome(template, home);
      climbs[place].rounds.push(await climb(programs[place], home, seeded, steps, logFile));
      fs.writeFileSync(path.join(out, 'results.json'), JSON.stringify(climbs));
    }
  }
  const table = tableOf(climbs);
  fs.writeFileSync(path.join(out, 'table.md'), `${table}\n`);
  console.log(`\n${table}\n\nWritten to ${out}`);
  fs.rmSync(out === work ? path.join(work, 'home') : work, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
}

try {
  await main();
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
