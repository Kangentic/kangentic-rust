// How the port's real window types and drags beside many busy agents, on this computer. It starts no agent: a script in
// the page plays them (`played-agents.mjs`).
//
//   node scripts/port-bench/played.mjs --program port:<exe> --template <folder>
//
//   --program <p>      port:<exe>. Repeat it to compare
//   --template <dir>   the seeded home. It is made there by the Electron build when it is not there yet
//   --steps <list>     busy agents at each step (default 1,8,20,40,60,80)
//   --rounds <n>       times each program climbs, in turns (default 3)
//   --host <exe>       the terminals are in the real terminal host, as in the app. It is made with
//                      cargo build --release -p kangentic-pty-host --example host_replay
//   --profile          also says in which functions the page spends its time at each step
//   --trace            the same for the browser's own work, such as styles and paint
//   --out <folder>     where table.md and results.json go (default a new temporary folder)
import fs from 'node:fs';
import path from 'node:path';
import { parseArgs } from 'node:util';
import { sleep } from './cdp.mjs';
import { droppedShare, median } from './numbers.mjs';
import { inPlayedWindow, inTurns, preparePlayed } from './played-window.mjs';
import { profilePage } from './profile.mjs';
import { tracePage } from './trace.mjs';

const SETTLE_MS = 5000;
const LOAD_MS = 5000;
/** Three times the keys of the bench at each step, because the slowest tenth has to mean something. */
const KEY_ROUNDS = 3;

const { values: options } = parseArgs({
  options: {
    program: { type: 'string', multiple: true, default: [] },
    template: { type: 'string' },
    host: { type: 'string' },
    steps: { type: 'string', default: '1,8,20,40,60,80' },
    rounds: { type: 'string', default: '3' },
    profile: { type: 'boolean', default: false },
    trace: { type: 'boolean', default: false },
    out: { type: 'string' },
  },
});

/** Middle and slowest tenth of each part of the way of a key, in ms after the one before it. */
function partsOfWay(keys, ways, hostKeys) {
  const whole = keys.flatMap((key) => {
    const way = ways.find(({ sentAt }) => sentAt >= key.keyAt - 0.1);
    if (!way?.cameAt) return [];
    const inHost = hostKeys?.filter((time) => time > way.sentAt && time < way.cameAt) ?? [];
    if (hostKeys && inHost.length === 0) return [];
    const at = [key.keyAt, way.sentAt, ...inHost.slice(0, 1), way.cameAt, way.takenAt, key.keyAt + key.frame, key.keyAt + key.drawn, key.keyAt + key.milliseconds];
    return [at.slice(1).map((time, index) => time - at[index])];
  });
  const there = hostKeys ? ['until its terminal has it', 'until the answer is in the page'] : ['there and back'];
  const names = ['until the page sends it', ...there, 'the page takes it in', 'until its frame', 'the frame draws', 'until the screen has it'];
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

function climb(opened, steps) {
  return inPlayedWindow(opened, async ({ page, host, openWindow, startAgents, dragCard, timeKeys, timeDrags, dragged, homeLane, away }) => {
    const rows = [];
    for (const lane of [away, homeLane]) await dragCard(dragged, lane);
    for (const agents of steps) {
      await startAgents(agents);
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
      const { drags } = await timeDrags(dragged, homeLane, away);
      const row = {
        agents, times, key: median(times), key90: ninetieth(times), longestKey: Math.max(...times), dropped: droppedShare(drags),
        longestFrame: Math.max(...drags.map((drag) => drag.longestGapMs)), cores: used.programCorePercent / 100, megabytes: used.programBytes / 1024 / 1024, told, work, outsidePercent,
      };
      rows.push(row);
      const ways = await page.evaluate(() => window.__played.ways.splice(0));
      const origin = await page.evaluate(() => performance.timeOrigin);
      row.way = partsOfWay(keys, ways, host?.takeKeys().map((time) => time - origin));
      console.log(`  ${agents} agents: key ${row.key.toFixed(1)}, 9 of 10 ${row.key90.toFixed(1)}, longest ${row.longestKey.toFixed(1)}, drops ${row.dropped.toFixed(1)}%, longest frame ${row.longestFrame.toFixed(1)}, ${row.cores.toFixed(2)} cores, ${row.megabytes.toFixed(0)} MB, ${told} pushes in 5 s, others used ${outsidePercent.toFixed(0)}%`);
      console.log(`    the page worked ${Object.entries(work).map(([name, spent]) => `${name} ${spent.toFixed(0)}`).join(', ')} ms a second`);
      console.log(`    ${row.way.join(', ')}`);
    }
    return rows;
  });
}

/** The middle of the climbs, and how far apart they were. */
function tableOf(climbs) {
  const lines = ['| Program | Agents | Key, ms | 9 of 10 keys, ms | Drag drops, % | Longest frame, ms | Cores | Memory, MB |', '| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |'];
  for (const { label, rounds } of climbs) {
    for (const agents of new Set(rounds.flat().map((row) => row.agents))) {
      const rows = rounds.flat().filter((row) => row.agents === agents);
      const cell = (name, digits) => {
        const values = rows.map((row) => row[name]);
        return `${median(values).toFixed(digits)} (${Math.min(...values).toFixed(digits)} to ${Math.max(...values).toFixed(digits)})`;
      };
      lines.push(`| ${[label, agents, cell('key', 1), cell('key90', 1), cell('dropped', 1), cell('longestFrame', 1), cell('cores', 2), cell('megabytes', 0)].join(' | ')} |`);
    }
  }
  return lines.join('\n');
}

async function main() {
  const { programs, labels, seeded, out, logFile, freshHome, clear } = await preparePlayed(options);
  const steps = options.steps.split(',').map(Number);
  const climbs = labels.map((label) => ({ label, rounds: [] }));
  await inTurns(programs, Number(options.rounds), async (place, round) => {
    console.log(`${labels[place]}, round ${round + 1}`);
    climbs[place].rounds.push(await climb({ program: programs[place], home: freshHome(), seeded, hostProgram: options.host, logFile }, steps));
    fs.writeFileSync(path.join(out, 'results.json'), JSON.stringify(climbs));
  });
  const table = tableOf(climbs);
  fs.writeFileSync(path.join(out, 'table.md'), `${table}\n`);
  console.log(`\n${table}\n\nWritten to ${out}`);
  clear();
}

try {
  await main();
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
