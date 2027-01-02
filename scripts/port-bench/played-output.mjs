// How fast a program's real window takes what agents print, how a key does meanwhile, and how long a running task takes
// to open and to change to. On this computer, with no agent: the port's real terminal host plays them (`played-host.mjs`), and Electron's
// own host has played terminals under it (`played-electron.mjs`). Only Electron's also stores what a terminal prints.
//
//   node scripts/port-bench/played-output.mjs --program port:<exe> --host <exe> --template <folder>
//
//   --program <p>      port:<exe>, or electron-build with terminals of its own host that are played too. Repeat it to compare
//   --host <exe>       for the port: cargo build --release -p kangentic-pty-host --example host_replay
//   --template <dir>   the seeded home, as in played.mjs
//   --rounds <n>       starts of each program, in turns (default 3)
//   --agents <n>       busy agents in all, with the ones that are looked at, so 2 at least (default 8)
//   --only <list>      output, open, change, key. And history, alone: how long a task takes to open when its terminal has
//                      as much history as the terminal host keeps. Its agents print on the normal screen
//   --profile          also says in which functions the page spends its time during a flood, and with --follow in each opening
//   --trace            the same for the browser's own work
//   --follow           also says what the port's page asks and hears in each opening of a task, from the press to the picture
//   --out <folder>     where table.md and results.json go (default a new temporary folder)
import fs from 'node:fs';
import path from 'node:path';
import { parseArgs } from 'node:util';
import { installLaunchClock, MARKS, timeLaunch } from '../port-actions/launch-page.mjs';
import { clickOn, installClock, waitUntilShown } from '../port-actions/press.mjs';
import { sleep } from './cdp.mjs';
import { gesturesOn } from './gestures.mjs';
import { format, median, summarizeFrames } from './numbers.mjs';
import { BLOCK_COLORS, framesBetween, pageNow, readWatch, startFrameLog, stopFrameLog, watchForBlock, watchForSwap } from './page-probes.mjs';
import { inPlayedWindow, inTurns, preparePlayed } from './played-window.mjs';
import { profilePage } from './profile.mjs';
import { followPage } from '../port-actions/profile.mjs';
import { tracePage } from './trace.mjs';

/** What one `F` prints (`FLOOD` in `crates/main/pty/host/examples/replay/agent.rs`). */
const FLOOD_MB = 20;
const FLOODS = 5;
/** Enough for all the keys of one run. */
const FLOODS_UNDER_KEYS = 40;
const TIMES = 6;
const LETTER = { key: 'x', code: 'KeyX', keyCode: 88, text: 'x' };
const FLOOD = { key: 'F', code: 'KeyF', keyCode: 70, text: 'F', modifiers: 8 };
const TASK_WINDOW = '[data-testid="task-detail-dialog"]';
const CLOSE = `${TASK_WINDOW} [data-testid="task-detail-close"]`;

const { values: options } = parseArgs({
  options: {
    program: { type: 'string', multiple: true, default: [] },
    host: { type: 'string' },
    template: { type: 'string' },
    rounds: { type: 'string', default: '3' },
    agents: { type: 'string', default: '8' },
    only: { type: 'string', default: 'output,open,change,key' },
    profile: { type: 'boolean', default: false },
    trace: { type: 'boolean', default: false },
    follow: { type: 'boolean', default: false },
    out: { type: 'string' },
  },
});

/** Runs in the page: in which terminals the pixel watch looks. */
function lookWithin(selector) {
  window.__portBench.options.terminal = selector;
}

/**
 * Runs in the page: looks for the end of a flood only once all of it has come. Each look reads a pixel back from the
 * graphics card, and the page stands still until the card is done.
 */
function lookOnceAllCame(least) {
  const { watch } = window.__portBench;
  const { look } = watch;
  watch.look = () => window.__played.pieces.reduce((sum, { bytes, carried }) => sum + (bytes ?? 0) + (carried ?? 0), 0) >= least && look();
}

/** The middle of each step between two pieces of output. */
function wayOfPieces(notes) {
  const pieces = notes.filter(({ bytes }) => bytes > 0);
  const drawn = notes.filter(({ answeredAt }) => answeredAt);
  const carrying = drawn.filter(({ carried }) => carried > 0);
  const kilobytes = (values) => `${(values.reduce((sum, value) => sum + value, 0) / 1024).toFixed(0)} KB`;
  const middle = (values) => values.length > 0 ? `${format(median(values))} ms` : 'none';
  const waits = drawn.slice(1).map(({ drawnAt }, at) => drawnAt - drawn[at].answeredAt).filter((wait) => wait >= 0);
  return [
    `${pieces.length} pieces by themselves with ${kilobytes(pieces.map(({ bytes }) => bytes))}, taken in ${middle(pieces.map(({ cameAt, takenAt }) => takenAt - cameAt))}`,
    `${carrying.length} of ${drawn.length} answers with ${kilobytes(carrying.map(({ carried }) => carried))}, there in ${middle(drawn.map(({ drawnAt, answeredAt }) => answeredAt - drawnAt))}`,
    `from an answer to the next note ${middle(waits)}`,
  ].join('; ');
}

/** What the page asked and heard from a press until the picture, as lines to read. */
async function wayOfOpening(page, pressedAt, seen) {
  const { asked, pieces } = await page.evaluate(() => {
    const notes = { asked: window.__played.asked, pieces: window.__played.pieces };
    Object.assign(window.__played, { asked: null, pieces: null });
    return notes;
  });
  const at = (time) => (time === null ? 'later' : (time - pressedAt).toFixed(1));
  return [
    ...asked.map(({ what, from, to }) => ({ from, text: `${what}, answered at ${at(to)}` })),
    ...pieces.filter(({ bytes }) => bytes > 0).map(({ cameAt, takenAt, bytes }) => ({ from: cameAt, text: `output of ${bytes}, taken in at ${at(takenAt)}` })),
    ...Object.entries(seen).map(([what, after]) => ({ from: pressedAt + after, text: `the ${what} shows` })),
  ].filter(({ from }) => from <= pressedAt + seen.picture).sort((left, right) => left.from - right.from)
    .map(({ from, text }) => `    ${at(from).padStart(6)}  ${text}`);
}

function measure(opened, only) {
  return inPlayedWindow(opened, async (played) => {
    const { page, screen, refreshMs, openWindow, startAgents, taskIds, timeKeys, waitForSwap, place } = played;
    const numbers = {};
    const put = (name, values) => {
      numbers[name] = [...numbers[name] ?? [], ...[values].flat()];
      console.log(`  ${name}: ${[values].flat().map(format).join(', ')}`);
    };
    await page.evaluate(installClock, { holdMs: 0 });
    await page.evaluate(installLaunchClock, { marks: { ...MARKS, first: [BLOCK_COLORS[0]], second: [BLOCK_COLORS[1]] }, refreshMs, holdMs: 0 });
    const tab = async (index) => page.click(await page.waitFor(({ selector, at }) => {
      const element = document.querySelectorAll(selector)[at];
      element?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
      const box = element?.getBoundingClientRect();
      return box ? { x: box.x + box.width / 2, y: box.y + box.height / 2 } : null;
    }, { selector: screen.terminalTab, at: index }, { what: `tab ${index}` }));
    await startAgents(Number(options.agents));
    await sleep(5000);

    if (only.includes('output')) {
      // It also gives the terminal the focus.
      put('key, ms', (await timeKeys()).times);
      for (let index = 0; index < FLOODS; index += 1) {
        await page.evaluate(startFrameLog);
        await page.evaluate(watchForSwap);
        const start = await page.evaluate(pageNow);
        const end = openWindow();
        await page.evaluate(() => { window.__played.pieces = []; });
        await page.evaluate(lookOnceAllCame, FLOOD_MB * 1024 * 1024);
        await page.press(FLOOD);
        const { milliseconds } = await waitForSwap(60_000);
        const notes = await page.evaluate(() => window.__played.pieces.splice(0));
        // Only the script in the port's page follows the way of a piece.
        if (opened.program.kind === 'port') console.log(`    ${wayOfPieces(notes)}`);
        put('output, MB/s', FLOOD_MB / (milliseconds / 1000));
        const { programParts } = end();
        console.log(`    cores: ${programParts.filter(({ cores }) => cores >= 0.02).map(({ kind, cores }) => `${kind} ${cores.toFixed(2)}`).join(', ')}`);
        const frames = summarizeFrames(await page.evaluate(framesBetween, { start, end: await page.evaluate(pageNow) }), refreshMs);
        await page.evaluate(stopFrameLog);
        put('longest frame in a flood, ms', frames.longestGapMs);
        await sleep(500);
      }
      if (options.trace) {
        for (let index = 0; index < 10; index += 1) await page.press(FLOOD);
        console.log((await tracePage(page, 2000)).join('\n'));
        await page.waitFor((selector) => window.__portBench.lookFor.block(selector) !== null, screen.terminal, { timeoutMs: 60_000, what: 'the end of the flood', everyMs: 500 }).catch(() => null);
      }
      if (options.profile) {
        for (let index = 0; index < 10; index += 1) await page.press(FLOOD);
        console.log((await profilePage(page, 2000)).join('\n'));
        await sleep(6000);
      }
    }

    const openTask = async (taskId, name) => {
      const at = await place(screen.cardOf(taskId), 'the card', true);
      const isFollowed = options.follow && opened.program.kind === 'port';
      if (isFollowed) await page.evaluate(() => { Object.assign(window.__played, { asked: [], pieces: [] }); });
      const profiled = isFollowed && options.profile ? await followPage(page) : null;
      const { seen, pagePressedAt } = await timeLaunch(page, {
        event: 'pointerdown',
        signs: { window: { present: [TASK_WINDOW] }, picture: { mark: 'picture', within: TASK_WINDOW } },
        press: () => page.click(at),
      });
      if (isFollowed) console.log((await wayOfOpening(page, pagePressedAt, seen)).join('\n'));
      if (profiled) {
        profiled.mark(name, { pressedAt: pagePressedAt, shownAt: pagePressedAt + seen.picture });
        opened.openings.push(await profiled.end());
        fs.writeFileSync(path.join(opened.out, 'openings.json'), JSON.stringify(opened.openings, null, 1));
      }
      if (!name) return;
      put(`${name}, window, ms`, seen.window);
      put(`${name}, picture, ms`, seen.picture);
    };
    const closeTask = async () => {
      await clickOn(page, CLOSE);
      await waitUntilShown(page, { gone: [TASK_WINDOW] });
      await sleep(700);
    };
    if (only.includes('open')) {
      for (let index = 0; index < TIMES; index += 1) {
        // The panel shows the first one too, and at another size.
        const which = ['the one in the panel', 'another'][index % 2];
        await openTask(taskIds[index % 2], index === 0 ? 'open a running task, the first' : `open a running task, ${which}`);
        await sleep(700);
        await closeTask();
      }
    }
    if (only.includes('history')) {
      // The window gives the terminal its size, and what it prints from then on is its history.
      await openTask(taskIds[1], null);
      await page.evaluate(lookWithin, TASK_WINDOW);
      await page.click(await place(TASK_WINDOW, 'the terminal of the task'));
      await page.evaluate(watchForBlock);
      await page.waitFor(readWatch, null, { what: 'the block of the agent' });
      await page.evaluate(watchForSwap);
      await page.press(FLOOD);
      await waitForSwap(60_000);
      await closeTask();
      for (let index = 0; index < TIMES; index += 1) {
        await openTask(taskIds[1], 'open a task with a full history');
        await sleep(700);
        await closeTask();
      }
    }
    if (only.includes('change')) {
      // The two terminals have to show different colors, so that the picture of one is told from the other's. The color is
      // read, because several keys that came in one piece have swapped it only once.
      const colorOf = async (index) => {
        await tab(index);
        await sleep(700);
        await page.evaluate(watchForBlock);
        const { color } = await page.waitFor(readWatch, null, { what: 'the color of a terminal' });
        return color;
      };
      const colors = [await colorOf(0), await colorOf(1)];
      if (colors[0] === colors[1]) {
        await page.click(await place(screen.terminal, 'the terminal'));
        await page.press(LETTER);
        await sleep(300);
        colors[1] = 1 - colors[1];
      }
      for (let index = 0; index < TIMES; index += 1) {
        const to = index % 2;
        const mark = ['first', 'second'][colors[to]];
        const { seen } = await timeLaunch(page, {
          event: 'pointerdown', signs: { picture: { mark, within: screen.terminal } }, press: () => tab(to),
        });
        put('change to another running terminal, ms', seen.picture);
        await sleep(700);
      }
    }
    if (only.includes('key')) {
      // One terminal floods in the panel, and somebody types in the window of another task.
      await openTask(taskIds[0], null);
      await page.evaluate(lookWithin, TASK_WINDOW);
      const inWindow = gesturesOn({ page, screen: { ...screen, terminal: TASK_WINDOW }, refreshMs, openWindow });
      put('key in a task window, ms', (await inWindow.timeKeys()).times);
      await tab(1);
      await sleep(700);
      await page.click(await place(screen.terminal, 'the terminal of the panel'));
      for (let index = 0; index < FLOODS_UNDER_KEYS; index += 1) await page.press(FLOOD);
      const before = await page.evaluate(() => ({ bytes: window.__played.bytes, at: performance.now() }));
      put('key beside a flood, ms', (await inWindow.timeKeys()).times);
      const after = await page.evaluate(() => ({ bytes: window.__played.bytes, at: performance.now() }));
      put('output beside the keys, MB/s', (after.bytes - before.bytes) / 1024 / 1024 / ((after.at - before.at) / 1000));
    }
    return numbers;
  });
}

function tableOf(labels, runs) {
  const names = [...new Set(runs.flat().flatMap(Object.keys))];
  const cell = (rounds, name) => {
    const values = rounds.flatMap((numbers) => numbers[name] ?? []);
    if (values.length === 0) return '';
    const sorted = [...values].sort((left, right) => left - right);
    return `${format(median(values))} (${format(sorted[0])} to ${format(sorted.at(-1))}, 9 of 10 ${format(sorted[Math.floor(sorted.length * 0.9)])})`;
  };
  return [
    `| | ${labels.join(' | ')} |`,
    `| --- |${labels.map(() => ' ---: |').join('')}`,
    ...names.map((name) => `| ${name} | ${runs.map((rounds) => cell(rounds, name)).join(' | ')} |`),
  ].join('\n');
}

async function main() {
  // The played terminal host gets it from here.
  if (options.only === 'history') process.env.PLAYED_HISTORY = '1';
  if (!options.host && options.program.some((name) => name.startsWith('port:'))) throw new Error('--host names the played terminal host');
  if (!(Number(options.agents) >= 2)) throw new Error('--agents takes 2 or more, because two terminals are looked at');
  const { programs, labels, seeded, out, logFile, freshHome, clear } = await preparePlayed(options, { playsElectron: true });
  const runs = programs.map(() => []);
  const openings = [];
  await inTurns(programs, Number(options.rounds), async (at, round) => {
    console.log(`${labels[at]}, round ${round + 1}`);
    runs[at].push(await measure({ program: programs[at], home: freshHome(), seeded, hostProgram: options.host, logFile, out, openings }, options.only.split(',')));
    fs.writeFileSync(path.join(out, 'results.json'), JSON.stringify({ labels, runs }));
  });
  const table = tableOf(labels, runs);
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
