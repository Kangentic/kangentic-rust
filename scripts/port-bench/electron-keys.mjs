// How Electron 0.74.0 types and drags beside many busy agents, on this computer: the row to put beside `played.mjs`, which has
// the port's. Without --played the agents are the mock of port-bench.mjs, started by Electron itself.
//
//   npm run build
//   node scripts/port-bench/electron-keys.mjs --template <folder>
//
//   --template <dir>   a seeded home of its own. It is made there when it is not there yet
//   --steps <list>     busy agents at each step, 0 for one quiet terminal (default 0,1,8,20,60)
//   --rounds <n>       starts (default 5)
//   --played           no agent starts. The terminals of Electron's own host are played (`electron-played-terminals.cjs`), as those of
//                      the port are. The only way to run this on a computer where nothing may start an agent
//   --out <folder>     where electron-keys.json goes (default a new temporary folder)
//
// Without --played the two are not the same in one thing: the port's terminals are in its real terminal host with agents that are no
// programs, and here each is a Node program in a console. So Electron's processor row leaves the agents out, as port-bench.mjs does.
// With it compare with `played.mjs --host`. Two things stay that only Electron does: its own core reads the events and the status lines of
// the agents, where a script tells the port's page of them, and its terminal host stores what each terminal prints, which `host_replay` does not.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { parseArgs } from 'node:util';
import { sleep } from './cdp.mjs';
import { gesturesOn } from './gestures.mjs';
import { droppedShare, median } from './numbers.mjs';
import { BLOCK_COLORS, installProbes, waitForBoard } from './page-probes.mjs';
import { allowAgents, FIRST_AGENT_MS, withPlayedTerminals } from './played-electron.mjs';
import { describeProgram, homeFolders, liveDataFolders, refuseLiveFolder, startProgram } from './programs.mjs';
import { copyHome, DRAG_LANES, seedHome } from './seed.mjs';
import { displayRefreshRate, startWindow } from './system.mjs';

/** Two fifths of them are in To Do, where the agents start. The same board as in played.mjs. */
const CARDS = 240;
const SETTLE_MS = 5000;
const LOAD_MS = 5000;
/** As many keys at each step as in played.mjs. */
const KEY_ROUNDS = 3;

const { values: options } = parseArgs({
  options: {
    template: { type: 'string' },
    steps: { type: 'string', default: '0,1,8,20,60' },
    rounds: { type: 'string', default: '5' },
    played: { type: 'boolean', default: false },
    out: { type: 'string' },
  },
});

async function climb(program, home, seeded, steps, logFile) {
  const refreshMs = 1000 / displayRefreshRate();
  const { modeFile } = homeFolders(home);
  const running = await startProgram(program, home, { logFile });
  const { page } = running;
  const { screen } = program;
  const rows = [];
  try {
    await page.evaluateWhenReady(waitForBoard, { card: screen.card, count: seeded.count, timeoutMs: 60_000 }, 90_000);
    if (running.tookForeground()) throw new Error('its window took the keyboard');
    running.sendToBack();
    await page.send('Emulation.setFocusEmulationEnabled', { enabled: true });
    await page.evaluate(installProbes, { terminal: screen.terminal, colors: BLOCK_COLORS, refreshMs });
    const openWindow = () => startWindow(() => running.root, running.options);
    const { dragCard, timeKeys, timeDrags, startAgents } = gesturesOn({ page, screen, refreshMs, openWindow });
    const [homeLane, away] = DRAG_LANES;
    const [dragged, , ...cards] = seeded.cards[homeLane];
    for (const lane of [away, homeLane]) await dragCard(dragged, lane);
    let started = 0;
    for (const agents of steps) {
      const wanted = Math.max(1, agents);
      fs.writeFileSync(modeFile, agents === 0 ? 'quiet' : 'busy');
      if (wanted > started) await startAgents(cards.slice(started, wanted), wanted);
      if (started === 0) await sleep(FIRST_AGENT_MS);
      started = Math.max(started, wanted);
      await sleep(SETTLE_MS);
      const end = openWindow();
      await sleep(LOAD_MS);
      const used = end();
      const times = [];
      let { outsidePercent } = used;
      for (let round = 0; round < KEY_ROUNDS; round += 1) {
        const typed = await timeKeys();
        console.log(`  ${agents} agents, keys ${round + 1}: ${median(typed.times).toFixed(1)}`);
        times.push(...typed.times);
        outsidePercent = Math.max(outsidePercent, typed.outsidePercent);
      }
      const { drags } = await timeDrags(dragged, homeLane, away);
      const row = {
        agents, key: median(times), key90: times.toSorted((one, other) => one - other)[Math.floor(times.length * 0.9)],
        dropped: droppedShare(drags), longestFrame: Math.max(...drags.map((drag) => drag.longestGapMs)),
        cores: used.programCorePercent / 100, megabytes: used.programBytes / 1024 / 1024, agentProcesses: used.agentCount, outsidePercent, times,
      };
      rows.push(row);
      console.log(`  ${agents} agents: key ${row.key.toFixed(1)}, 9 of 10 ${row.key90.toFixed(1)}, drops ${row.dropped.toFixed(1)}%, longest frame ${row.longestFrame.toFixed(1)}, ${row.cores.toFixed(2)} cores, ${row.megabytes.toFixed(0)} MB, others used ${outsidePercent.toFixed(0)}%`);
    }
  } catch (error) {
    const shot = await page.send('Page.captureScreenshot').catch(() => null);
    if (shot) fs.writeFileSync(path.join(path.dirname(logFile), 'failed.png'), Buffer.from(shot.data, 'base64'));
    throw error;
  } finally {
    fs.writeFileSync(modeFile, 'quiet');
    await running.stop();
  }
  return rows;
}

async function main() {
  if (!options.template) throw new Error('--template names the folder of the seeded home');
  const template = path.resolve(options.template);
  refuseLiveFolder(template, liveDataFolders());
  const steps = options.steps.split(',').map(Number);
  const described = describeProgram('electron-build');
  const program = options.played ? withPlayedTerminals(described) : described;
  const work = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'port-electron-keys-')));
  const out = options.out ? path.resolve(options.out) : work;
  fs.mkdirSync(out, { recursive: true });
  const logFile = path.join(out, 'programs.log');
  const seedFile = `${template}.json`;
  if (!fs.existsSync(seedFile)) {
    fs.mkdirSync(template, { recursive: true });
    fs.writeFileSync(seedFile, JSON.stringify(await seedHome(program, template, logFile, CARDS, { mostAgents: Math.max(...steps) })));
  }
  const seeded = JSON.parse(fs.readFileSync(seedFile, 'utf8'));
  const home = path.join(work, 'home');
  const rounds = [];
  for (let round = 0; round < Number(options.rounds); round += 1) {
    console.log(`Electron, round ${round + 1}`);
    fs.rmSync(home, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
    copyHome(template, home);
    allowAgents(home, Math.max(...steps), { isPlayed: options.played });
    rounds.push(await climb(program, home, seeded, steps, logFile));
    fs.writeFileSync(path.join(out, 'electron-keys.json'), JSON.stringify(rounds));
  }
  fs.rmSync(home, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
  console.log(`Written to ${out}`);
}

try {
  await main();
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
