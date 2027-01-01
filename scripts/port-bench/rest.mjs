// What a program takes while nobody does anything, from its start on: memory after 5 s and after a minute, the processor after that
// minute, and both again while other windows lie over it and while it is minimized. On this computer, behind all other windows.
// It starts no agent.
//
//   node scripts/port-bench/rest.mjs --program electron-build --program port:<exe> --template <folder>
//
//   --program <p>        electron-build, electron-packaged:<exe> or port:<exe>, in turns
//   --template <dir>     the seeded home. It is made there by the Electron build when it is not there yet
//   --cards <n>          the cards of the seeded home (default 100). One that is there keeps its own
//   --rounds <n>         starts of each (default 3)
//   --may-take-keyboard  a packaged Electron takes it when it starts, and is measured only with this
//   --out <folder>       where rest.json goes (default a new temporary folder)
//
// Each round has two starts of each program. The first draws on as a window does that is seen. The second is as users have it, so
// that it may rest under its cover and on the taskbar, and the script ends when its window was not there. Memory is the private
// working set of all processes of the program.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { parseArgs } from 'node:util';
import { sleep } from './cdp.mjs';
import { openCover, sendUnder } from './cover.mjs';
import { median } from './numbers.mjs';
import { waitForBoard } from './page-probes.mjs';
import { inTurns } from './played-window.mjs';
import { asUsersHaveIt, describeProgram, liveDataFolders, refuseLiveFolder, startProgram } from './programs.mjs';
import { copyHome, seedHome } from './seed.mjs';
import { stopWithCore } from './start.mjs';
import { minimizeWindows, startWindow, windowStatesOf } from './system.mjs';

const EARLY_MS = 5000;
const LATE_MS = 60_000;
const WINDOW_MS = 30_000;

const { values: options } = parseArgs({
  options: {
    program: { type: 'string', multiple: true, default: [] },
    template: { type: 'string' },
    cards: { type: 'string', default: '100' },
    rounds: { type: 'string', default: '3' },
    'may-take-keyboard': { type: 'boolean', default: false },
    out: { type: 'string' },
  },
});

async function measure(running, state, withProcessor = true) {
  const end = startWindow(() => running.root, running.options);
  await sleep(withProcessor ? WINDOW_MS : 0);
  const used = end();
  const row = {
    state, megabytes: used.programBytes / 1024 / 1024, processes: used.programCount,
    // Without a stretch of time there is nothing to say about the processor.
    outsidePercent: withProcessor ? used.outsidePercent : null,
    corePercent: withProcessor ? used.programCorePercent : null,
    parts: used.programParts.map(({ kind, count, privateBytes, cores }) => ({ kind, count, megabytes: privateBytes / 1024 / 1024, cores: withProcessor ? cores : null })),
  };
  console.log(`  ${state}: ${row.megabytes.toFixed(0)} MB${withProcessor ? `, ${row.corePercent.toFixed(2)}% of a core, others used ${row.outsidePercent.toFixed(0)}%` : ''}`);
  return row;
}

/** Throws when the page believes that it is seen, or when the window is on the taskbar and should not be, or the other way about. */
async function expectUnseen({ root, page }, { handle }, state, shouldBeMinimized) {
  const isMinimized = windowStatesOf(root.pid).find((one) => one.handle === handle)?.isMinimized === true;
  const visibility = await page.evaluate(() => document.visibilityState);
  if (isMinimized !== shouldBeMinimized || visibility !== 'hidden') throw new Error(`The window was not ${state}: its page is ${visibility}, and it is ${isMinimized ? '' : 'not '}minimized`);
}

/** Starts the program on a fresh copy of the home, and runs `work` from the moment its board shows. */
async function fromStart(program, home, seeded, logFile, work) {
  const running = await startProgram(program, home, { logFile });
  try {
    await running.page.evaluateWhenReady(waitForBoard, { card: program.screen.card, count: seeded.count, timeoutMs: 60_000 }, 90_000);
    const shownAt = Date.now();
    if (running.tookForeground() && !options['may-take-keyboard']) throw new Error(`${program.label} takes the keyboard when it starts.`);
    running.sendToBack();
    return await work(running, (after) => sleep(Math.max(0, shownAt + after - Date.now())));
  } finally {
    await stopWithCore(running, home);
  }
}

async function main() {
  const programs = options.program.map(describeProgram);
  if (programs.length === 0 || !options.template) throw new Error('Name programs with --program, and the seeded home with --template');
  if (programs.some(({ kind }) => kind === 'electron-packaged') && !options['may-take-keyboard']) throw new Error('A packaged Electron takes the keyboard. Say --may-take-keyboard when nobody is there.');
  if (!(Number(options.rounds) >= 1)) throw new Error('--rounds takes 1 or more');
  const template = path.resolve(options.template);
  refuseLiveFolder(template, liveDataFolders());
  const work = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'port-bench-rest-')));
  const out = options.out ? path.resolve(options.out) : work;
  fs.mkdirSync(out, { recursive: true });
  const logFile = path.join(out, 'programs.log');
  const seedFile = `${template}.json`;
  if (!fs.existsSync(seedFile)) {
    fs.mkdirSync(template, { recursive: true });
    fs.writeFileSync(seedFile, JSON.stringify(await seedHome(describeProgram('electron-build'), template, logFile, Number(options.cards))));
  }
  const seeded = JSON.parse(fs.readFileSync(seedFile, 'utf8'));
  const home = path.join(work, 'home');
  const remove = (folder) => fs.rmSync(folder, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
  const freshHome = () => {
    remove(home);
    copyHome(template, home);
  };
  const results = programs.map(({ label, kind }) => ({ label, kind, rounds: [] }));
  const play = async (place, round) => {
    console.log(`${programs[place].label}, round ${round + 1}`);
    freshHome();
    const seen = await fromStart(programs[place], home, seeded, logFile, async (running, until) => {
      await until(EARLY_MS);
      const early = await measure(running, 'seen, after 5 s', false);
      await until(LATE_MS);
      return [early, await measure(running, 'seen, after 60 s')];
    });
    freshHome();
    const unseen = await fromStart(asUsersHaveIt(programs[place]), home, seeded, logFile, async (running, until) => {
      const window = windowStatesOf(running.root.pid).find((one) => one.isVisible && one.hasTitle);
      const cover = openCover(window, { isBehind: true });
      try {
        sendUnder(cover, window);
        await until(LATE_MS);
        const covered = await measure(running, 'covered, after 60 s');
        await expectUnseen(running, window, 'covered', false);
        cover.close();
        minimizeWindows(running.root.pid, true);
        await sleep(LATE_MS);
        const minimized = await measure(running, 'minimized for 60 s');
        await expectUnseen(running, window, 'minimized', true);
        return [covered, minimized];
      } finally {
        cover.close();
      }
    });
    results[place].rounds.push([...seen, ...unseen]);
    fs.writeFileSync(path.join(out, 'rest.json'), JSON.stringify(results, null, 1));
  };
  try {
    await inTurns(programs, Number(options.rounds), play);
  } finally {
    remove(out === work ? home : work);
  }
  for (const { label, rounds } of results) {
    for (const [index, { state }] of rounds[0].entries()) {
      const rows = rounds.map((round) => round[index]);
      const cores = rows[0].corePercent === null ? '' : `, ${median(rows.map((row) => row.corePercent)).toFixed(2)}% of a core`;
      console.log(`${label}, ${state}: ${median(rows.map((row) => row.megabytes)).toFixed(0)} MB${cores}`);
    }
  }
  console.log(`Written to ${out}`);
}

try {
  await main();
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
