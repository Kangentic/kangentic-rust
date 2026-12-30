// Is the port as fast as Electron 0.74.0 on Linux? Both, one after the other, on the same screen with the same board of 100
// cards.
//
//   node scripts/port-box/window-speed.mjs <the port's program> <a folder for pictures and numbers> [rounds]
//
// window.mjs starts it, in the container only. Keys and mouse come from xdotool, so both get them from X11 as from a
// person. The container has no graphics card: the numbers compare the two with each other and say nothing else.
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { sleep } from '../port-bench/cdp.mjs';
import { droppedShare, median, runOrder, summarizeFrames } from '../port-bench/numbers.mjs';
import {
  BLOCK_COLORS, followBlock, framesBetween, installProbes, isThere, pageNow, placeOf, readAllCardsAt, readClickAnswer, readKeyAt,
  readTextAt, readWatch, startFrameLog, stopFrameLog, stopWatch, watchFirstClick, watchForBlock, watchForSwap, watchForText,
} from '../port-bench/page-probes.mjs';
import { buildEnvironment, homeFolders, SCREEN } from '../port-bench/programs.mjs';
import { AGENT_LANE, DRAG_LANES, SEARCH_WORD } from '../port-bench/seed.mjs';
import { boardOf, openPrograms, originOf, x } from './three-programs.mjs';

const ROOT = process.cwd();
const output = path.resolve(process.argv[3]);
const ROUNDS = Number(process.argv[4] ?? 3);
const CARDS = 100;
const KEYS = 20;
/** How many busy agents there are while a key is timed. */
const TERMINALS = [1, 8, 20, 60];
const PANES = 4;
const ADD_TASK = '[data-swimlane-name="To Do"] [data-testid="swimlane-add-task"]';
const NEW_TASK_DIALOG = '[data-testid="new-task-dialog"]';
/** Xvfb has no refresh of its own, and both browsers then draw 60 times a second. */
const REFRESH_MS = 1000 / 60;
/** More than this behind Electron asks for a profile. */
const TOO_SLOW = 1.2;

const NUMBERS = {
  startFirst: 'First start of all until the board shows, ms',
  start: 'Start until the board shows, ms',
  click: 'Start until a first click is answered, ms',
  memory: 'Memory at rest, MB',
  memoryPane: 'Memory at rest with one pane, MB',
  memoryPanes: 'Memory at rest with four panes, MB',
  dropped: 'Frames dropped while dragging, %',
  droppedUnderWay: 'The same on the way, without the lift and the drop, %',
  longest: 'Longest frame while dragging, ms',
  search: 'Search, last key until the result, ms',
  searchAll: 'Search, first key until the result, ms',
  key: 'Key until the letter shows, one quiet terminal, ms',
  keyHand: 'The same from the moment the key was sent, ms',
  ...Object.fromEntries(TERMINALS.flatMap((count) => [
    [`key${count}`, `Key until the letter shows, ${count} busy, ms`],
    [`key${count}Hand`, `The same from the moment the key was sent, ${count} busy, ms`],
    [`frames${count}`, `Frames dropped, ${count} busy, %`],
    [`cpu${count}`, `Processor, ${count} busy, % of a core`],
    [`memory${count}`, `Memory, ${count} busy, MB`],
  ])),
};

const say = (line) => console.log(line);

/** What does not belong to the measured program: this script, the agents, and the screen. */
const NOT_ITS_OWN = /^(node|MainThread|sh|bash|dash|zsh|fish|tmux.*|Xvfb|xvfb-run|openbox|dunst|dbus-.*|xdotool|git)$/;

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

/** One page for the panes of every program. */
const site = http.createServer((_request, response) => {
  const lines = Array.from({ length: 300 }, (_unused, index) => `<p id="line-${index}">A line of a page that somebody looks at beside a task, number ${index}.</p>`);
  response.setHeader('content-type', 'text/html');
  response.end(`<!doctype html><title>A page</title><body style="margin:20px;font:16px sans-serif">${lines.join('')}</body>`);
});
await new Promise((resolve) => { site.listen(0, '127.0.0.1', resolve); });

/** Four places beside each other in the window. */
const placeOfPane = (index) => ({ x: 100 + (index % 2) * 700, y: 100 + Math.floor(index / 2) * 420, width: 680, height: 400 });

/** Opens one Browser pane, as the program's own page does. */
async function openPane(name, page, index) {
  const url = `http://127.0.0.1:${site.address().port}/${index}`;
  const given = { url, index, bounds: placeOfPane(index) };
  if (name === 'electron') {
    await page.evaluate(({ url: src, bounds }) => new Promise((resolve) => {
      const view = document.createElement('webview');
      view.setAttribute('partition', 'persist:kng-bench');
      view.setAttribute('src', src);
      view.style.cssText = `position:fixed;z-index:99999;left:${bounds.x}px;top:${bounds.y}px;width:${bounds.width}px;height:${bounds.height}px`;
      view.addEventListener('did-finish-load', () => resolve(true), { once: true });
      document.body.append(view);
    }), given);
    return;
  }
  await page.evaluate(async ({ url: src, index: number, bounds }) => {
    const { invoke } = window.__TAURI__.core;
    const params = JSON.stringify({ key: 900 + number, src, partition: 'persist:kng-bench', allowsPopups: true, hearsFrames: false });
    const { pane } = JSON.parse(await invoke('core_request', { name: 'pane.open', params }));
    await invoke('pane_place', { pane, place: { bounds, cuts: [], isShown: true, takesInput: true } });
    // As the other program waits for its page.
    const run = JSON.stringify({ key: 900 + number, script: 'document.readyState === "complete" && document.title' });
    const until = Date.now() + 20_000;
    while (JSON.parse(await invoke('core_request', { name: 'pane.run', params: run }).catch(() => 'null') ?? 'null') !== 'A page') {
      if (Date.now() > until) throw new Error('the page of the pane did not load');
      await new Promise((resolve) => { setTimeout(resolve, 50); });
    }
  }, given);
}

async function measure(name, home, seeded, round) {
  const values = {};
  const profiles = {};
  const env = buildEnvironment(home);
  const logFile = fs.openSync(path.join(output, `${name}.log`), 'a');
  const { modeFile } = homeFolders(home);
  const picture = (what) => execFileSync('import', ['-window', 'root', path.join(output, `${name}-${what}.png`)]);
  /** One run of the program from its start to its end. */
  const inOneRun = async (work) => {
    const running = await programs[name](home, env, logFile);
    try {
      return await work(running);
    } finally {
      await running.close();
      await sleep(500);
    }
  };
  // What a browser keeps of a program is kept after this one, as on a person's computer.
  await inOneRun(async (running) => {
    values.startFirst = (await boardOf(running, seeded.count)).at - running.spawnedAt;
    await sleep(8000);
  });
  const starts = [];
  const origin = await inOneRun(async (running) => {
    starts.push((await boardOf(running, seeded.count)).at - running.spawnedAt);
    await sleep(4000);
    values.memory = megabytes();
    if (round === 1) picture('board');
    const from = await originOf(running.page);
    try {
      await openPane(name, running.page, 0);
      await sleep(4000);
      values.memoryPane = megabytes();
      for (let index = 1; index < PANES; index += 1) await openPane(name, running.page, index);
      await sleep(4000);
      values.memoryPanes = megabytes();
      if (round === 1) picture('panes');
    } catch (error) {
      say(`  ${name}, panes: not measured, ${error.message.split('\n')[0]}`);
      picture('failed-panes');
    }
    return from;
  });

  const running = await programs[name](home, env, logFile);
  const { page } = running;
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
    const at = (point) => [Math.round(origin.x + point.x), Math.round(origin.y + point.y)];
    const click = (point) => x('mousemove', ...at(point), 'click', 1);
    let first = null;
    while (!first) {
      if (Date.now() - running.spawnedAt > 60_000) throw new Error('the board did not show');
      // The first page is replaced while the program starts.
      first = await page.evaluate(watchFirstClick, { card: SCREEN.card, count: seeded.count, button: ADD_TASK, answer: NEW_TASK_DIALOG }).catch(() => sleep(20));
    }
    click(first.button);
    values.click = await page.waitFor(readClickAnswer, undefined, { what: 'the answer to the first click', everyMs: 20 }) - running.spawnedAt;
    starts.push(await page.waitFor(readAllCardsAt, undefined, { what: 'all cards' }) - running.spawnedAt);
    values.start = (starts[0] + starts[1]) / 2;
    await page.evaluate(installProbes, { terminal: SCREEN.terminal, colors: BLOCK_COLORS, refreshMs: REFRESH_MS });
    x('key', 'Escape');
    await sleep(3000);
    if (await page.evaluate(isThere, { selector: NEW_TASK_DIALOG })) {
      const holder = () => { try { return `${x('getwindowfocus')} ${x('getactivewindow')}`; } catch (error) { return error.message; } };
      picture('failed-first-click');
      throw new Error(`the dialog of the first click stays. Keyboard: ${holder()}, page: ${JSON.stringify(await page.evaluate(() => [document.hasFocus(), document.activeElement?.outerHTML.slice(0, 200)]))}`);
    }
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
      await page.evaluate(() => {
        window.__searchFrom = null;
        window.addEventListener('keydown', () => { window.__searchFrom ??= performance.now(); }, true);
      });
      x('type', '--delay', 30, SEARCH_WORD);
      const shownAt = await page.waitFor(readTextAt, undefined, { what: 'the search result' });
      values.search = shownAt - await page.evaluate(readKeyAt);
      values.searchAll = shownAt - await page.evaluate(() => window.__searchFrom);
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
    const agents = [...seeded.cards[DRAG_LANES[0]].slice(2), ...['Executing', 'Code Review'].flatMap((lane) => seeded.cards[lane])];
    const startAgents = async (tasks, total) => {
      for (const task of tasks) {
        // The board can scroll under a card that comes from far, and then it lands beside the column.
        for (let left = 4; ; left -= 1) {
          try {
            await drag(task, AGENT_LANE, 12);
            break;
          } catch (error) {
            if (left === 0) throw error;
          }
        }
      }
      await page.waitFor(({ tab, count }) => document.querySelectorAll(tab).length >= count,
        { tab: SCREEN.terminalTab, count: total }, { timeoutMs: 60_000, what: `${total} terminals` });
      await sleep(2000);
    };

    await attempt('key', async () => {
      await startAgents(agents.slice(0, 1), 1);
      await profiled('key', () => keys('key'));
    });
    let started = 1;
    for (const count of TERMINALS) {
      await attempt(`busy${count}`, async () => {
        fs.writeFileSync(modeFile, 'quiet');
        const more = agents.slice(started, count);
        started = Math.max(started, count);
        if (more.length > 0) await startAgents(more, count);
        fs.writeFileSync(modeFile, 'busy');
        await sleep(2500);
        await page.evaluate(startFrameLog);
        const start = await page.evaluate(pageNow);
        await profiled(`busy${count}`, () => sleep(5000));
        const end = await page.evaluate(pageNow);
        await page.evaluate(stopFrameLog);
        values[`frames${count}`] = droppedShare([summarizeFrames(await page.evaluate(framesBetween, { start, end }), REFRESH_MS)]);
        values[`cpu${count}`] = profiles[`busy${count}`].reduce((total, [, share]) => total + share, 0);
        values[`memory${count}`] = megabytes();
        if (round === 1) picture(`busy${count}`);
        await profiled(`key${count}`, () => keys(`key${count}`));
      });
    }
  } finally {
    fs.writeFileSync(modeFile, 'quiet');
    await running.close();
    fs.closeSync(logFile);
  }
  return { values, profiles };
}

const TITLES = { electron: 'Electron', port: 'Port' };

/** The middle of the rounds, beside Electron's. */
function table(taken) {
  const middle = (name, id) => median(taken[name].map(({ values }) => values[id]).filter(Number.isFinite));
  const spread = (name, id) => {
    const all = taken[name].map(({ values }) => values[id]).filter(Number.isFinite).toSorted((one, other) => one - other);
    // Of five rounds the middle three.
    const inner = all.length >= 5 ? all.slice(1, -1) : all;
    return inner.length > 1 ? ` (${inner[0].toFixed(1)} to ${inner.at(-1).toFixed(1)})` : '';
  };
  const shown = (value) => (value === null ? 'none' : value.toFixed(1));
  const rows = Object.entries(NUMBERS).map(([id, title]) => {
    const electron = middle('electron', id);
    const cells = names.map((name) => {
      const value = middle(name, id);
      return `${shown(value)}${spread(name, id)}${name !== 'electron' && electron && value !== null ? `, ${(value / electron).toFixed(2)}x` : ''}`;
    });
    const port = middle('port', id);
    // A start or memory is no part of the gate. A number that is missing is, and so is one where Electron has none at all.
    const isBehind = port === null || electron === null || (electron > 0 ? port / electron > TOO_SLOW : port > 0);
    const isSlow = isBehind && (port === null || !/^(start|click|memory)/.test(id));
    return `| ${title} | ${cells.join(' | ')} | ${isSlow ? 'look' : ''} |`;
  });
  return [`| | ${names.map((name) => TITLES[name]).join(' | ')} | |`, `|${'---|'.repeat(names.length + 2)}`, ...rows];
}

fs.mkdirSync(output, { recursive: true });
const { work, seeded, programs, freshHome } = await openPrograms({ root: ROOT, executable: path.resolve(process.argv[2]), output, cards: CARDS });

const names = Object.keys(programs);
const taken = Object.fromEntries(names.map((name) => [name, []]));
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
for (const what of ['drag', 'key', ...TERMINALS.flatMap((count) => [`busy${count}`, `key${count}`])]) {
  for (const name of names) {
    const profile = taken[name].at(-1)?.profiles[what] ?? [];
    lines.push(`${what}, ${name}, busiest threads in % of a core: ${profile.slice(0, 8).map(([thread, share]) => `${thread} ${share.toFixed(0)}`).join(', ')}`);
  }
}
say(lines.join('\n'));
fs.writeFileSync(path.join(output, 'speed.md'), `${lines.join('\n')}\n`);
fs.writeFileSync(path.join(output, 'speed.json'), JSON.stringify(taken, null, 1));
fs.rmSync(work, { recursive: true, force: true });
site.close();
if (names.some((name) => taken[name].length < ROUNDS)) process.exitCode = 1;
