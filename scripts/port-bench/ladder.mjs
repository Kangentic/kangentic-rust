// How many busy agents a program carries before its window gets slow. In the test container only, because it starts
// agents: `node scripts/port-box.mjs bench` builds both programs and runs this.
//
//   --program <p>    electron-build or port:<exe>. Repeat it to compare
//   --steps <list>   busy agents at each step (default 1,8,20,40,60,80). One shows what the container itself takes
//   --out <folder>   where the table and results.json go
//   --rounds <n>     climbs of each program, in turns (default 1). The table has the middle and the spread.
//                    One round says nothing about dropped frames
//   --profile        also says in which functions the page spends its time at each step
//   --build <exe>    in place of --program: Electron and this build of the port, with the page beside it. Then also
//   --against <name> an earlier build that was kept
//   --only <p>       only electron or only port
//
// Each program starts once a round and climbs. One terminal is on the screen at every step, as in the app's bottom panel, and
// all of them redraw ten times a second. Each agent runs its hooks and its status line as Claude Code does. A number
// from here never stands beside one taken outside it.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { parseArgs } from 'node:util';
import { bridgeScript } from '../port-spec/page-bridge.mjs';
import { isTestBox } from '../port-spec/box.mjs';
import { readShapes } from '../port-spec/shapes.mjs';
import { readTable } from '../port-spec/table.mjs';
import { sleep } from './cdp.mjs';
import { gesturesOn } from './gestures.mjs';
import { countNews } from './news.mjs';
import { droppedShare, ladderRow, ladderTable, LADDER_COLUMNS, lostPictures, median, middleStep, partsTable } from './numbers.mjs';
import { BLOCK_COLORS, installProbes, waitForBoard } from './page-probes.mjs';
import { followKeys, profilePage } from './profile.mjs';
import { describeProgram, homeFolders, programsToCompare, repositoryRoot, startProgram } from './programs.mjs';
import { DRAG_LANES, seedHome } from './seed.mjs';
import { stopCore } from './start.mjs';
import { displayRefreshRate, startWindow } from './system.mjs';
import { containerUse } from './system-linux.mjs';

/** Two fifths of the cards are in To Do, where the agents start. */
const CARDS = 240;
const SETTLE_MS = 6000;
const LOAD_MS = 10_000;
/** Long enough for the last redraw of every agent to arrive, and for its note of it. */
const QUIET_MS = 4000;
const PROFILE_MS = 5000;
const NEWS_MS = 5000;

const { values: options } = parseArgs({
  options: {
    program: { type: 'string', multiple: true, default: [] },
    steps: { type: 'string', default: '1,8,20,40,60,80' },
    out: { type: 'string' },
    rounds: { type: 'string', default: '1' },
    profile: { type: 'boolean', default: false },
    build: { type: 'string' },
    against: { type: 'string' },
    only: { type: 'string' },
  },
});

/** What each agent wrote down of itself last: the redraw it was at, when, and how many rows it had. */
function readNotes(home) {
  const sessions = path.join(homeFolders(home).project, '.kangentic', 'sessions');
  return fs.readdirSync(sessions).flatMap((name) => {
    try {
      return [{ name, ...JSON.parse(fs.readFileSync(path.join(sessions, name, 'bench-note.json'), 'utf8')) }];
    } catch {
      // It is no session of an agent, or the agent is writing right now.
      return [];
    }
  });
}

/** Redraws a second of each agent. One whose terminal is held up falls behind the ten it wants. */
function redrawRates(before, after) {
  const earlier = new Map(before.map((note) => [note.name, note]));
  return after.flatMap((note) => {
    const was = earlier.get(note.name);
    return was && note.at > was.at ? [((note.step - was.step) * 1000) / (note.at - was.at)] : [];
  });
}

/** The number in the last line of each terminal's picture, as the program itself holds it. */
async function readPictures(page) {
  return page.evaluate(async () => {
    const running = (await window.electronAPI.sessions.list()).filter((session) => session.status === 'running');
    const numbers = [];
    for (const { id } of running) {
      const text = await window.electronAPI.sessions.getScrollback(id);
      const found = [...text.matchAll(/(\d+) reading src\/renderer\/file-/g)].map((match) => Number(match[1]));
      numbers.push(found.length === 0 ? null : Math.max(...found));
    }
    return numbers;
  });
}

async function climb(program, home, seeded, steps, { logFile, say }) {
  const { modeFile } = homeFolders(home);
  const refreshMs = 1000 / displayRefreshRate();
  const running = await startProgram(program, home, { logFile, environment: { PORT_BENCH_RUN_HOOKS: '1' } });
  const { page } = running;
  const { screen } = program;
  const rows = [];
  try {
    await page.evaluateWhenReady(waitForBoard, { card: screen.card, count: seeded.count, timeoutMs: 60_000 }, 90_000);
    await page.send('Emulation.setFocusEmulationEnabled', { enabled: true });
    await page.evaluate(installProbes, { terminal: screen.terminal, colors: BLOCK_COLORS, refreshMs });
    const size = await page.evaluate(() => `${window.innerWidth}x${window.innerHeight}`);
    say(`  the page is ${size}`);
    if (program.kind === 'port') {
      const table = readTable(repositoryRoot);
      const script = bridgeScript({ ...table, platform: process.platform }, readShapes(repositoryRoot, table));
      await page.send('Runtime.evaluate', { expression: script });
    }
    const openWindow = () => startWindow(() => running.root, running.options);
    const { dragCard, timeKeys, timeDrags, startAgents } = gesturesOn({ page, screen, refreshMs, openWindow });
    const [home0, away] = DRAG_LANES;
    const [dragged, , ...agents] = seeded.cards[home0];
    // The first drags after a start run slow while the program compiles its code.
    for (const lane of [away, home0]) await dragCard(dragged, lane);

    let started = 0;
    for (const count of steps) {
      fs.writeFileSync(modeFile, 'busy');
      const values = { agents: count, size };
      rows.push(values);
      try {
        await startAgents(agents.slice(started, count), count);
        started = count;
        await sleep(SETTLE_MS);

        const notes = readNotes(home);
        const before = containerUse();
        const startedAt = performance.now();
        const end = openWindow();
        await sleep(LOAD_MS);
        const used = end();
        const elapsedMs = performance.now() - startedAt;
        const after = containerUse();
        const rates = redrawRates(notes, readNotes(home));
        Object.assign(values, {
          containerCores: (after.busyMs - before.busyMs) / elapsedMs,
          heldUpShare: ((after.heldUpMs - before.heldUpMs) / elapsedMs) * 100,
          containerMegabytes: after.memoryBytes / 1024 / 1024,
          programCores: used.programCorePercent / 100,
          agentCores: used.agentCorePercent / 100,
          programMegabytes: used.programBytes / 1024 / 1024,
          agentMegabytes: used.agentBytes / 1024 / 1024,
          redraws: median(rates),
          slowestRedraws: Math.min(...rates),
          counted: rates.length,
          parts: used.programParts,
          agentParts: used.agentParts,
        });

        const news = await countNews(page, NEWS_MS);
        Object.assign(values, { news: news.news, newsMessages: news.messages, mostInFrame: news.mostInFrame });
        if (options.profile) say((await profilePage(page, PROFILE_MS)).join('\n'));
        const { times, slowPage: slowKeys } = await timeKeys();
        // Only the port's page here has a socket to its window.
        if (options.profile && program.kind === 'port') say((await followKeys(page, timeKeys)).join('\n'));
        const sorted = [...times].sort((left, right) => left - right);
        Object.assign(values, { key: median(times), key90: sorted[Math.floor(sorted.length * 0.9)] });
        const { drags, slowPage: slowDrags } = await timeDrags(dragged, home0, away);
        Object.assign(values, { dropped: droppedShare(drags), longestFrame: Math.max(...drags.map((drag) => drag.longestGapMs)), slowPage: slowKeys || slowDrags });

        fs.writeFileSync(modeFile, 'quiet');
        await sleep(QUIET_MS);
        Object.assign(values, lostPictures(readNotes(home), await readPictures(page), count));
      } catch (error) {
        values.failed = error.message.split('\n')[0];
        const shot = await page.send('Page.captureScreenshot').catch(() => null);
        if (shot) fs.writeFileSync(path.join(path.dirname(logFile), `failed-${program.label.replaceAll(' ', '-')}-${count}.png`), Buffer.from(shot.data, 'base64'));
      }
      say(`  ${ladderRow(values).join(' | ')}`);
      // A program that cannot start this many cannot start more.
      if (values.failed) break;
    }
  } finally {
    fs.writeFileSync(modeFile, 'quiet');
    await running.stop({ closes: program.kind !== 'port' });
    // After its window, which would start another one.
    if (program.kind === 'port') stopCore(program, home);
  }
  return rows;
}

async function main() {
  if (!isTestBox()) throw new Error('This starts agents, so it runs in the test container only: node scripts/port-box.mjs bench');
  const programs = options.build
    ? programsToCompare(options.build, options).filter(({ isMeasured }) => isMeasured)
    : options.program.map(describeProgram);
  const steps = options.steps.split(',').map(Number);
  if (programs.length === 0 || steps.some((count) => !Number.isInteger(count) || count < 1)) {
    throw new Error('Name a program with --program, and whole numbers with --steps');
  }
  const rounds = Number(options.rounds);
  if (!Number.isInteger(rounds) || rounds < 1) throw new Error('--rounds takes a whole number');
  const work = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'port-ladder-')));
  const out = options.out ? path.resolve(options.out) : work;
  fs.mkdirSync(out, { recursive: true });
  const logFile = path.join(out, 'programs.log');
  const home = path.join(work, 'home');
  const template = path.join(work, 'template');
  const agent = path.join(work, 'mock-agent');
  const mock = path.join(repositoryRoot, 'scripts', 'port-bench', 'mock-terminal-agent.js');
  fs.writeFileSync(agent, `#!/bin/sh\nexec '${process.execPath}' '${mock}' "$@"\n`, { mode: 0o755 });

  fs.mkdirSync(home);
  console.log(`Making the board of ${CARDS} tasks`);
  const seeded = await seedHome(describeProgram('electron-build'), home, logFile, CARDS, { mostAgents: Math.max(...steps), agent });
  fs.cpSync(home, template, { recursive: true });

  const climbs = programs.map(({ label }) => ({ label, rounds: [] }));
  for (let round = 0; round < rounds; round += 1) {
    // Every other round is turned around, so no program always runs right after the same one.
    const order = round % 2 === 0 ? [...programs.keys()] : [...programs.keys()].reverse();
    for (const index of order) {
      const program = programs[index];
      console.log(`${program.label}, round ${round + 1} of ${rounds}`);
      fs.rmSync(home, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
      fs.cpSync(template, home, { recursive: true });
      climbs[index].rounds.push(await climb(program, home, seeded, steps, { logFile, say: console.log }));
      fs.writeFileSync(path.join(out, 'results.json'), JSON.stringify({ columns: LADDER_COLUMNS, climbs }, null, 2));
    }
  }
  // A round that ended early has no row for the steps after it.
  const rowsOf = (climbed, count) => climbed.flatMap((rows) => rows.filter(({ agents }) => agents === count));
  const taken = climbs.flatMap(({ label, rounds: climbed }) => steps
    .map((count) => ({ label, count, rows: rowsOf(climbed, count) })).filter(({ rows }) => rows.length > 0));
  const parts = taken.flatMap(({ label, count, rows }) => {
    const whole = rows.filter((row) => row.parts);
    if (whole.length === 0) return [];
    return [
      '', `${label}, ${count} agents, private MB / share MB by process`, '',
      ...partsTable([label, 'its agents'], [whole.map((row) => row.parts), whole.map((row) => row.agentParts)]),
    ];
  });
  const results = climbs.map(({ label }) => ({ label, rows: taken.filter((step) => step.label === label).map(({ rows }) => middleStep(rows)) }));
  const table = [...ladderTable(results), ...parts].join('\n');
  fs.writeFileSync(path.join(out, 'table.md'), `${table}\n`);
  console.log(`\n${table}`);
}

try {
  await main();
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
