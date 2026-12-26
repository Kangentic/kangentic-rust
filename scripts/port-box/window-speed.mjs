// The gate for the app's screens on Linux: is WebKitGTK as fast as Chromium there? Three programs, one after the other, on
// the same screen with the same board of 100 cards:
//
//   electron   Electron 0.74.0
//   webkit     the port as a person gets it, in WebKitGTK
//   chromium   the port's page and core in Playwright's Chromium (crates/port-tools/box-window). It tells a slow WebKit from a slow port
//
//   node scripts/port-box/window-speed.mjs <the port's program> <a folder for pictures and numbers> [rounds]
//
// window.mjs starts it, in the container only. Keys and mouse come from xdotool, so all three get them from X11 as from a
// person. The container has no graphics card: the numbers compare the three with each other and say nothing else.
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { sleep } from '../port-bench/cdp.mjs';
import { droppedShare, median, runOrder, summarizeFrames } from '../port-bench/numbers.mjs';
import {
  BLOCK_COLORS, followBlock, framesBetween, installProbes, pageNow, placeOf, readKeyAt, readTextAt, readWatch,
  startFrameLog, stopFrameLog, stopWatch, watchForBlock, watchForSwap, watchForText,
} from '../port-bench/page-probes.mjs';
import { buildEnvironment, homeFolders, SCREEN } from '../port-bench/programs.mjs';
import { AGENT_LANE, DRAG_LANES, SEARCH_WORD } from '../port-bench/seed.mjs';
import { boardOf, openPrograms, originOf, x } from './three-programs.mjs';

const ROOT = process.cwd();
const output = path.resolve(process.argv[3]);
const ROUNDS = Number(process.argv[4] ?? 3);
const CARDS = 100;
const KEYS = 20;
const TERMINALS = 8;
/** Xvfb has no refresh of its own, and both browsers then draw 60 times a second. */
const REFRESH_MS = 1000 / 60;
/** More than this behind Electron asks for a profile. */
const TOO_SLOW = 1.2;

const NUMBERS = {
  start: 'Start until the board shows, ms',
  memory: 'Memory with an idle board, MB',
  dropped: 'Frames dropped while dragging, %',
  droppedUnderWay: 'The same on the way, without the lift and the drop, %',
  longest: 'Longest frame while dragging, ms',
  search: 'Search, last key until the result, ms',
  key: 'Key until the letter shows, one quiet terminal, ms',
  keyHand: 'The same from the moment the key was sent, ms',
  keyBusy: 'Key until the letter shows, 8 busy terminals, ms',
  keyBusyHand: 'The same from the moment the key was sent, ms',
  framesBusy: 'Frames dropped with 8 busy terminals, %',
  cpuBusy: 'Processor with 8 busy terminals, % of a core',
  memoryBusy: 'Memory with 8 busy terminals, MB',
};

const say = (line) => console.log(line);

/** What does not belong to the measured program: this script, the agents, and the screen. */
const NOT_ITS_OWN = /^(node|MainThread|sh|bash|dash|zsh|fish|tmux.*|Xvfb|xvfb-run|openbox|dunst|dbus-.*|xdotool|WebKitWebDriver|git)$/;

/** The threads of every process of the program: how much processor each had, by name. */
function threads() {
  const found = new Map();
  for (const pid of fs.readdirSync('/proc').filter((name) => /^\d+$/.test(name))) {
    try {
      const name = fs.readFileSync(`/proc/${pid}/comm`, 'utf8').trim();
      if (NOT_ITS_OWN.test(name) || fs.readlinkSync(`/proc/${pid}/exe`) === process.execPath) continue;
      for (const thread of fs.readdirSync(`/proc/${pid}/task`)) {
        const text = fs.readFileSync(`/proc/${pid}/task/${thread}/stat`, 'utf8');
        const fields = text.slice(text.lastIndexOf(')') + 2).split(' ');
        const threadName = text.slice(text.indexOf('(') + 1, text.lastIndexOf(')'));
        // Ticks of a hundredth of a second.
        found.set(`${pid}/${thread}`, { name: `${name}/${threadName}`, ms: (Number(fields[11]) + Number(fields[12])) * 10 });
      }
    } catch {
      // It ended in between.
    }
  }
  return found;
}

/** The share of a core that each kind of thread had between two looks, the busiest first. */
function busiest(before, after, elapsedMs) {
  const byName = new Map();
  for (const [id, { name, ms }] of after) {
    const used = ms - (before.get(id)?.ms ?? 0);
    if (used > 0) byName.set(name, (byName.get(name) ?? 0) + (used / elapsedMs) * 100);
  }
  return [...byName].sort((one, other) => other[1] - one[1]);
}

/** Memory of the program in MB. What several of its processes share counts once. */
function megabytes() {
  const pids = new Set([...threads().keys()].map((id) => id.split('/')[0]));
  return [...pids].reduce((total, pid) => {
    try {
      return total + Number(/^Pss:\s+(\d+)/m.exec(fs.readFileSync(`/proc/${pid}/smaps_rollup`, 'utf8'))?.[1] ?? 0) / 1024;
    } catch {
      return total;
    }
  }, 0);
}

async function measure(name, home, seeded, round) {
  const values = {};
  const profiles = {};
  const env = buildEnvironment(home);
  const logFile = fs.openSync(path.join(output, `${name}.log`), 'a');
  const { modeFile } = homeFolders(home);
  const running = await programs[name](home, env, logFile);
  const { page } = running;
  const picture = (what) => execFileSync('import', ['-window', 'root', path.join(output, `${name}-${what}.png`)]);
  const attempt = async (what, work) => {
    try {
      await work();
    } catch (error) {
      say(`  ${name}, ${what}: not measured, ${error.message.split('\n')[0]}`);
      await page.evaluate(stopWatch).catch(() => undefined);
      picture(`failed-${what}`);
    }
  };
  /** Runs work, and keeps which threads were busy in it. */
  const profiled = async (what, work) => {
    const before = threads();
    const started = performance.now();
    await work();
    profiles[what] = busiest(before, threads(), performance.now() - started);
  };

  try {
    const board = await boardOf(running, seeded.count);
    values.start = board.at - running.spawnedAt;
    await page.evaluate(installProbes, { terminal: SCREEN.terminal, colors: BLOCK_COLORS, refreshMs: REFRESH_MS });
    await sleep(4000);
    values.memory = megabytes();
    if (round === 1) picture('board');

    const origin = await originOf(page);
    const at = (point) => [Math.round(origin.x + point.x), Math.round(origin.y + point.y)];
    const click = (point) => x('mousemove', ...at(point), 'click', 1);
    const place = (selector, what, scroll = false) => page.waitFor(placeOf, { selector, scroll }, { what });

    const drag = async (taskId, lane, steps = 75) => {
      const from = await place(SCREEN.cardOf(taskId), 'the card', true);
      const target = await place(SCREEN.lane(lane), `the ${lane} column`);
      const to = { x: target.x, y: target.top + Math.min(120, target.height / 2) };
      const moves = Array.from({ length: steps }, (_unused, index) => {
        const share = (index + 1) / steps;
        return ['mousemove', ...at({
          x: from.x + 12 * Math.min(1, share * 20) + (to.x - from.x - 12) * share,
          y: from.y + (to.y - from.y) * share + Math.sin(share * Math.PI * 2) * 20,
        }), 'sleep', 0.016];
      });
      const start = await page.evaluate(pageNow);
      // One program for the whole way, so the steps come evenly. Not awaited in this process, which looks at nothing now.
      const hand = spawn('xdotool', ['mousemove', ...at(from), 'mousedown', 1, ...moves.flat(), 'mouseup', 1].map(String));
      await new Promise((resolve) => { hand.once('exit', resolve); });
      await page.waitFor(({ card, dragging }) => !document.querySelector(dragging) && Boolean(document.querySelector(card)),
        { card: SCREEN.cardInLane(taskId, lane), dragging: SCREEN.dragging }, { timeoutMs: 5000, what: `the card in ${lane}` });
      return { start, end: await page.evaluate(pageNow) };
    };

    await attempt('drag', async () => {
      const [near, away] = DRAG_LANES;
      const [card] = seeded.cards[near];
      // The first drags after a start run slow while the program compiles its code.
      for (const lane of [away, near]) await drag(card, lane);
      await page.evaluate(startFrameLog);
      const drags = [];
      await profiled('drag', async () => {
        for (const lane of [away, near, away, near]) drags.push(await drag(card, lane));
      });
      await page.evaluate(stopFrameLog);
      const frames = [];
      for (const one of drags) frames.push(summarizeFrames(await page.evaluate(framesBetween, one), REFRESH_MS));
      values.dropped = droppedShare(frames);
      const underWay = [];
      for (const { start } of drags) underWay.push(summarizeFrames(await page.evaluate(framesBetween, { start: start + 100, end: start + 1150 }), REFRESH_MS));
      values.droppedUnderWay = droppedShare(underWay);
      values.longest = Math.max(...frames.map(({ longestGapMs }) => longestGapMs));
    });

    await attempt('search', async () => {
      x('key', 'ctrl+shift+f');
      click(await place(SCREEN.searchInput, 'the search field'));
      await page.evaluate(watchForText, { selector: SCREEN.searchResult, text: SEARCH_WORD });
      x('type', '--delay', 30, SEARCH_WORD);
      const shownAt = await page.waitFor(readTextAt, undefined, { what: 'the search result' });
      values.search = shownAt - await page.evaluate(readKeyAt);
    });
    x('key', 'Escape');
    await sleep(500);

    const swapped = async () => page.waitFor(readWatch, undefined, { timeoutMs: 10_000, what: 'the answer to a key', everyMs: 30 });
    const keys = async (id) => {
      click(await place(SCREEN.terminal, 'a terminal'));
      await page.evaluate(watchForBlock);
      for (let turn = 0; turn < 20 && !(await page.evaluate(readWatch)); turn += 1) {
        x('key', turn % 2 === 0 ? 'x' : 'BackSpace');
        await sleep(150);
      }
      if (!(await page.evaluate(readWatch))) throw new Error("the pixel probe did not find the terminal's block");
      await page.evaluate(followBlock);
      x('key', 'x');
      await sleep(500);
      const inPage = [];
      const fromHand = [];
      for (let index = 0; index < KEYS; index += 1) {
        await page.evaluate(watchForSwap);
        const sentAt = Date.now();
        x('key', index % 2 === 0 ? 'BackSpace' : 'x');
        const { milliseconds, shownAt } = await swapped();
        inPage.push(milliseconds);
        fromHand.push(shownAt - sentAt);
        await sleep(90 + (index % 7));
      }
      values[id] = median(inPage);
      values[`${id}Hand`] = median(fromHand);
    };
    const agents = seeded.cards[DRAG_LANES[0]].slice(2, 2 + TERMINALS);
    const startAgents = async (tasks, total) => {
      for (const task of tasks) await drag(task, AGENT_LANE, 12).catch(() => drag(task, AGENT_LANE, 12));
      await page.waitFor(({ tab, count }) => document.querySelectorAll(tab).length >= count,
        { tab: SCREEN.terminalTab, count: total }, { timeoutMs: 20_000, what: `${total} terminals` });
      await sleep(2000);
    };

    await attempt('key', async () => {
      await startAgents(agents.slice(0, 1), 1);
      await profiled('key', () => keys('key'));
    });
    await attempt('busy', async () => {
      await startAgents(agents.slice(1), TERMINALS);
      fs.writeFileSync(modeFile, 'busy');
      await sleep(2500);
      await page.evaluate(startFrameLog);
      const start = await page.evaluate(pageNow);
      await profiled('busy', () => sleep(5000));
      const end = await page.evaluate(pageNow);
      await page.evaluate(stopFrameLog);
      values.framesBusy = droppedShare([summarizeFrames(await page.evaluate(framesBetween, { start, end }), REFRESH_MS)]);
      values.cpuBusy = profiles.busy.reduce((total, [, share]) => total + share, 0);
      values.memoryBusy = megabytes();
      if (round === 1) picture('busy');
      await profiled('keyBusy', () => keys('keyBusy'));
    });
  } finally {
    fs.writeFileSync(modeFile, 'quiet');
    await running.close();
    fs.closeSync(logFile);
  }
  return { values, profiles };
}

/** The middle of the rounds, beside Electron's. */
function table(taken) {
  const middle = (name, id) => median(taken[name].map(({ values }) => values[id]).filter(Number.isFinite));
  const shown = (value) => (value === null ? 'none' : value.toFixed(1));
  const rows = Object.entries(NUMBERS).map(([id, title]) => {
    const [electron, webkit, inChromium] = ['electron', 'webkit', 'chromium'].map((name) => middle(name, id));
    const share = (value) => (electron && value !== null ? `${(value / electron).toFixed(2)}x` : '');
    // A start or memory is no part of the gate. A number that is missing is, and so is one where Electron has none at all.
    const isBehind = webkit === null || electron === null || (electron > 0 ? webkit / electron > TOO_SLOW : webkit > 0);
    const isSlow = isBehind && !['start', 'memory', 'memoryBusy'].includes(id);
    return `| ${title} | ${shown(electron)} | ${shown(webkit)} | ${share(webkit)} | ${shown(inChromium)} | ${share(inChromium)} | ${isSlow ? 'look' : ''} |`;
  });
  return ['| | Electron | Port, WebKitGTK | | Port, Chromium | | |', '|---|---|---|---|---|---|---|', ...rows];
}

fs.mkdirSync(output, { recursive: true });
const { work, seeded, programs, freshHome } = await openPrograms({ root: ROOT, executable: path.resolve(process.argv[2]), output, cards: CARDS });

const taken = { electron: [], webkit: [], chromium: [] };
const names = Object.keys(taken);
for (const { round, program } of runOrder(names.length, ROUNDS).filter(({ round }) => round > 0)) {
  const name = names[program];
  const home = freshHome(name, round);
  const started = Date.now();
  try {
    taken[name].push(await measure(name, home, seeded, round));
  } catch (error) {
    say(`${name}, round ${round}: ${error.message}`);
  }
  say(`${name}, round ${round}: ${Math.round((Date.now() - started) / 1000)} s ${JSON.stringify(taken[name].at(-1)?.values ?? {})}`);
  fs.rmSync(home, { recursive: true, force: true });
}

const lines = table(taken);
for (const what of ['drag', 'key', 'busy', 'keyBusy']) {
  for (const name of names) {
    const profile = taken[name].at(-1)?.profiles[what] ?? [];
    lines.push(`${what}, ${name}, busiest threads in % of a core: ${profile.slice(0, 8).map(([thread, share]) => `${thread} ${share.toFixed(0)}`).join(', ')}`);
  }
}
say(lines.join('\n'));
fs.writeFileSync(path.join(output, 'speed.md'), `${lines.join('\n')}\n`);
fs.writeFileSync(path.join(output, 'speed.json'), JSON.stringify(taken, null, 1));
fs.rmSync(work, { recursive: true, force: true });
if (names.some((name) => taken[name].length < ROUNDS)) process.exitCode = 1;
