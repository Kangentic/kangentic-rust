/**
 * One start of one program, with every number taken in it. A number a program cannot give is left out
 * with the reason, and the rest go on.
 */
import fs from 'node:fs';
import path from 'node:path';
import { sleep } from './cdp.mjs';
import { drawsAtFullRate, droppedShare, median, summarizeFrames } from './numbers.mjs';
import {
  BLOCK_COLORS, followBlock, framesBetween, installProbes, pageNow, placeOf, readKeyAt, readTextAt, readWatch,
  startFrameLog, stopFrameLog, stopWatch, waitForBoard, waitForFirstPaint, watchForBlock, watchForSwap, watchForText,
} from './page-probes.mjs';
import { homeFolders, processOptions, startProgram } from './programs.mjs';
import { AGENT_LANE, CHANGED_TEXT, DRAG_LANES, SEARCH_WORD } from './seed.mjs';
import { minimizeWindows, startWindow } from './system.mjs';

const BOARD_TIMEOUT_MS = 60_000;
const SETTLE_MS = 5000;
const WINDOW_MS = 5000;
/** The browser gives memory back some time after its window is gone. */
const MINIMIZED_MS = 15_000;
const KEYS_PER_RUN = 30;
const KEY_GAP_MS = 90;
const DRAG_STEP_MS = 16;
const DRAG_STEPS = 75;
/** For a drag that only moves a card. */
const QUICK_DRAG_STEPS = 12;
const FLOOD_BYTES = 10 * 1024 * 1024;
const LETTER = { key: 'x', code: 'KeyX', keyCode: 88, text: 'x' };
const ERASE = { key: 'Backspace', code: 'Backspace', keyCode: 8 };
const FLOOD = { key: 'F', code: 'KeyF', keyCode: 70, text: 'F', modifiers: 8 };

/** The numbers, in the order of the results table. `unit` goes behind the value. */
export const NUMBERS = [
  { id: 'start', name: 'Start until the board shows', unit: 'ms' },
  { id: 'memoryIdle', name: 'Memory, idle', unit: 'MB' },
  { id: 'cpuIdle', name: 'Processor, idle', unit: '% of a core' },
  { id: 'memoryMinimized', name: 'Memory, window minimized', unit: 'MB' },
  { id: 'cpuMinimized', name: 'Processor, window minimized', unit: '% of a core' },
  { id: 'framesDropped', name: 'Frames dropped while dragging', unit: '%' },
  { id: 'longestFrame', name: 'Longest frame while dragging', unit: 'ms' },
  { id: 'search', name: 'Search, last key until the result', unit: 'ms' },
  { id: 'key', name: 'Key until the letter shows, one quiet terminal', unit: 'ms', needsAgents: true },
  { id: 'output', name: 'Terminal output', unit: 'MB per second', needsAgents: true },
  { id: 'memory1', name: 'Memory, 1 busy terminal', unit: 'MB', needsAgents: true },
  { id: 'cpu1', name: 'Processor, 1 busy terminal', unit: '% of a core', needsAgents: true },
  { id: 'memory4', name: 'Memory, 4 busy terminals', unit: 'MB', needsAgents: true },
  { id: 'cpu4', name: 'Processor, 4 busy terminals', unit: '% of a core', needsAgents: true },
  { id: 'memory8', name: 'Memory, 8 busy terminals', unit: 'MB', needsAgents: true },
  { id: 'cpu8', name: 'Processor, 8 busy terminals', unit: '% of a core', needsAgents: true },
  { id: 'keyBusy', name: 'Key until the letter shows, 8 busy terminals', unit: 'ms', needsAgents: true },
  { id: 'memory20', name: 'Memory, 20 busy terminals', unit: 'MB', needsAgents: true },
  { id: 'cpu20', name: 'Processor, 20 busy terminals', unit: '% of a core', needsAgents: true },
  { id: 'diff', name: 'Large diff, click until it shows', unit: 'ms', needsAgents: true },
];

export async function measureOnce(program, home, seeded, { refreshMs, allowAgents, only = null, environment, logFile, say }) {
  const values = {};
  const skipped = {};
  const { screen } = program;
  const { modeFile } = homeFolders(home);

  let running = null;
  const endStart = startWindow(() => running?.root ?? null, processOptions(program));
  running = await startProgram(program, home, {
    logFile,
    environment: { PORT_BENCH_FLOOD_BYTES: String(FLOOD_BYTES), ...environment },
  });
  const { page } = running;
  const openWindow = () => startWindow(() => running.root, running.options);
  const put = (id, value, outsidePercent, { slowPage = false, ...detail } = {}) => {
    values[id] = { value, outsidePercent, slowPage, detail };
    say(`  ${id}: ${value.toFixed(1)} (outside ${outsidePercent.toFixed(0)}%${slowPage ? ', the page drew slowly' : ''})`);
  };
  const attempt = async (ids, work) => {
    if (only && !ids.some((id) => only.includes(id))) return;
    try {
      await work();
    } catch (error) {
      for (const id of ids) if (!values[id]) skipped[id] = error.message.split('\n')[0];
      await page.evaluate(stopWatch).catch(() => {});
      const picture = path.join(path.dirname(logFile), `failed-${ids[0]}.png`);
      const shot = await page.send('Page.captureScreenshot').catch(() => null);
      if (shot) fs.writeFileSync(picture, Buffer.from(shot.data, 'base64'));
      say(`  ${ids.join(', ')}: not measured, ${error.message.split('\n')[0]}${shot ? ` (${picture})` : ''}`);
    }
  };
  const place = async (selector, what, scroll = false) => (
    page.waitFor(placeOf, { selector, scroll }, { what: what ?? selector })
  );

  const drawsFully = async () => {
    await page.evaluate(startFrameLog);
    const start = await page.evaluate(pageNow);
    await sleep(500);
    const end = await page.evaluate(pageNow);
    await page.evaluate(stopFrameLog);
    const frames = summarizeFrames(await page.evaluate(framesBetween, { start, end }), refreshMs);
    return frames !== null && drawsAtFullRate(frames.usualGapMs, refreshMs);
  };

  /**
   * Take a number that counts frames. The page has to draw at the display's rate before and after,
   * while nothing else happens. When it did not, the number is taken again. The third try counts
   * whatever the rate, and is marked: a program too slow for the display would otherwise lose its
   * number, or keep only its best one.
   */
  const atFullRate = async (work) => {
    for (let tries = 1; ; tries += 1) {
      const isLastTry = tries === 3;
      const drewBefore = await drawsFully();
      if (drewBefore || isLastTry) {
        const result = await work();
        const drewAfter = await drawsFully();
        if ((drewBefore && drewAfter) || isLastTry) return { ...result, slowPage: !(drewBefore && drewAfter) };
      }
      await sleep(1000);
    }
  };

  /** Drag a card to a lane with trusted mouse events, as scripts/drag-perf-rig.mjs does. */
  const dragCard = async (taskId, lane, steps = DRAG_STEPS) => {
    const from = await place(screen.cardOf(taskId), 'the card', true);
    const target = await place(screen.lane(lane), `the ${lane} column`);
    const to = { x: target.x, y: target.top + Math.min(120, target.height / 2) };
    const start = await page.evaluate(pageNow);
    await page.mouse('mouseMoved', from);
    await page.mouse('mousePressed', from, 1);
    for (let step = 1; step <= steps; step += 1) {
      const share = step / steps;
      await page.mouse('mouseMoved', {
        x: from.x + 12 * Math.min(1, share * 20) + (to.x - from.x - 12) * share,
        y: from.y + (to.y - from.y) * share + Math.sin(share * Math.PI * 2) * 20,
      }, 1);
      await sleep(DRAG_STEP_MS);
    }
    await page.mouse('mouseReleased', to);
    await page.waitFor(({ card, dragging }) => (
      !document.querySelector(dragging) && Boolean(document.querySelector(card))
    ), { card: screen.cardInLane(taskId, lane), dragging: screen.dragging }, { timeoutMs: 5000, what: `the card in ${lane}` });
    const end = await page.evaluate(pageNow);
    return { start, end };
  };

  const waitForSwap = async (timeoutMs) => {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
      const result = await page.evaluate(readWatch);
      if (result) return result;
      await sleep(4);
    }
    await page.evaluate(stopWatch);
    throw new Error('the answer to a key never showed');
  };

  /** Focus the terminal on screen and find the block in it. */
  const focusTerminal = async () => {
    await page.click(await place(screen.terminal, 'a terminal'));
    await page.evaluate(watchForBlock);
    for (let tries = 0; tries < 20; tries += 1) {
      await page.press(tries % 2 === 0 ? LETTER : ERASE);
      await sleep(150);
      if (await page.evaluate(readWatch)) break;
    }
    if (!(await page.evaluate(readWatch))) {
      await page.evaluate(stopWatch);
      throw new Error('the pixel probe did not find the terminal\'s block');
    }
    await page.evaluate(followBlock);
    await page.press(LETTER);
    await sleep(500);
  };

  const measureKeys = async (id) => {
    const { times, outsidePercent, slowPage } = await atFullRate(async () => {
      await focusTerminal();
      const end = openWindow();
      const taken = [];
      for (let index = 0; index < KEYS_PER_RUN; index += 1) {
        await page.evaluate(watchForSwap);
        await page.press(index % 2 === 0 ? ERASE : LETTER);
        taken.push((await waitForSwap(5000)).milliseconds);
        // Not a whole number of frames, so the keys do not all fall at the same point of one.
        await sleep(KEY_GAP_MS + (index % 7));
      }
      return { times: taken, outsidePercent: end().outsidePercent };
    });
    put(id, median(times), outsidePercent, { slowPage, slowest: Math.max(...times) });
  };

  const needTerminals = async (terminals) => {
    const shown = await page.evaluate((tab) => document.querySelectorAll(tab).length, screen.terminalTab);
    if (shown < terminals) throw new Error(`only ${shown} of ${terminals} terminals started`);
  };

  const measureLoad = async (memoryId, cpuId, terminals = 0) => {
    await needTerminals(terminals);
    const end = openWindow();
    await sleep(WINDOW_MS);
    const used = end();
    const detail = { agentMegabytes: used.agentBytes / 1024 / 1024, agentCorePercent: used.agentCorePercent, processes: used.programCount, parts: used.programParts, agentParts: used.agentParts };
    put(memoryId, used.programBytes / 1024 / 1024, used.outsidePercent, detail);
    put(cpuId, used.programCorePercent, used.outsidePercent, detail);
  };

  const startAgents = async (taskIds, total) => {
    for (const taskId of taskIds) {
      const drag = () => dragCard(taskId, AGENT_LANE, QUICK_DRAG_STEPS);
      await drag().catch(drag);
    }
    await page.waitFor(({ tab, count }) => document.querySelectorAll(tab).length >= count,
      { tab: screen.terminalTab, count: total }, { timeoutMs: 20_000, what: `${total} terminals` });
    await sleep(3000);
  };

  const measureMinimized = async () => {
    // The page would otherwise go on as if somebody looked at it.
    await page.send('Emulation.setFocusEmulationEnabled', { enabled: false });
    if (minimizeWindows(running.root.pid, true) === 0) throw new Error('the program has no window to minimize');
    try {
      await sleep(MINIMIZED_MS);
      await measureLoad('memoryMinimized', 'cpuMinimized');
    } finally {
      minimizeWindows(running.root.pid, false);
      running.sendToBack();
      await page.send('Emulation.setFocusEmulationEnabled', { enabled: true });
      await sleep(1000);
    }
  };

  const measureEmptyPage = async () => {
    const shown = await page.evaluateWhenReady(waitForFirstPaint, undefined);
    put('start', Date.now() - running.spawnedAt, endStart().outsidePercent, { shown });
    tookForeground = running.tookForeground();
    running.sendToBack();
    await sleep(SETTLE_MS);
    await attempt(['memoryIdle', 'cpuIdle'], () => measureLoad('memoryIdle', 'cpuIdle'));
    await attempt(['memoryMinimized', 'cpuMinimized'], measureMinimized);
    for (const number of NUMBERS) if (!values[number.id]) skipped[number.id] ??= 'an empty page has nothing to measure it with';
  };

  let closing;
  let tookForeground = false;
  try {
    if (program.isEmpty) {
      await measureEmptyPage();
      return { values, skipped, tookForeground, endedByForce: [] };
    }
    let board = null;
    const boardDeadline = Date.now() + BOARD_TIMEOUT_MS;
    while (board === null) {
      const timeoutMs = boardDeadline - Date.now();
      if (timeoutMs <= 0) throw new Error(`the board of ${seeded.count} cards did not show within ${BOARD_TIMEOUT_MS} ms`);
      try {
        board = await page.evaluate(waitForBoard, { card: screen.card, count: seeded.count, timeoutMs });
      } catch (error) {
        // The first page is replaced while the program starts.
        if (Date.now() > boardDeadline) throw error;
        await sleep(10);
      }
    }
    put('start', board.at - running.spawnedAt, endStart().outsidePercent, { readyAtOnce: board.readyAtOnce });
    if (board.readyAtOnce) say('  the board was there before the script looked, so the start was shorter than this');
    await page.send('Emulation.setFocusEmulationEnabled', { enabled: true });
    await page.evaluate(installProbes, { terminal: screen.terminal, colors: BLOCK_COLORS, refreshMs });
    tookForeground = running.tookForeground();
    running.sendToBack();
    await sleep(SETTLE_MS);

    await attempt(['memoryIdle', 'cpuIdle'], () => measureLoad('memoryIdle', 'cpuIdle'));

    await attempt(['memoryMinimized', 'cpuMinimized'], measureMinimized);

    await attempt(['framesDropped', 'longestFrame'], async () => {
      const [home0, away] = DRAG_LANES;
      const [card] = seeded.cards[home0];
      // The first drags after a start run slow while the program compiles its code.
      for (const lane of [away, home0]) await dragCard(card, lane);
      const { drags, outsidePercent, slowPage } = await atFullRate(async () => {
        await page.evaluate(startFrameLog);
        const end = openWindow();
        const taken = [];
        for (const lane of [away, home0, away, home0]) {
          taken.push(summarizeFrames(await page.evaluate(framesBetween, await dragCard(card, lane)), refreshMs));
        }
        const { outsidePercent: outside } = end();
        await page.evaluate(stopFrameLog);
        return { drags: taken, outsidePercent: outside };
      });
      put('framesDropped', droppedShare(drags), outsidePercent, { slowPage });
      put('longestFrame', Math.max(...drags.map((drag) => drag.longestGapMs)), outsidePercent, { slowPage });
    });

    await attempt(['search'], async () => {
      await page.press(screen.searchKey);
      await page.click(await place(screen.searchInput, 'the search field'));
      const end = openWindow();
      await page.evaluate(watchForText, { selector: screen.searchResult, text: SEARCH_WORD });
      await page.type(SEARCH_WORD);
      const shownAt = await page.waitFor(readTextAt, undefined, { what: 'the search result' });
      put('search', shownAt - await page.evaluate(readKeyAt), end().outsidePercent);
    });
    await page.press({ key: 'Escape', code: 'Escape', keyCode: 27 });
    await sleep(500);

    if (allowAgents) {
      const agents = seeded.cards[DRAG_LANES[0]].slice(2, 22);
      const isWanted = (...ids) => !only || ids.some((id) => only.includes(id));
      if (isWanted(...NUMBERS.filter((number) => number.needsAgents).map((number) => number.id))) {
        await startAgents(agents.slice(0, 1), 1).catch((error) => say(`  ${error.message}`));
      }
      await attempt(['key', 'output'], async () => {
        await measureKeys('key');
        await page.evaluate(watchForSwap);
        const end = openWindow();
        await page.press(FLOOD);
        const { milliseconds } = await waitForSwap(60_000);
        put('output', FLOOD_BYTES / 1024 / 1024 / (milliseconds / 1000), end().outsidePercent);
      });
      fs.writeFileSync(modeFile, 'busy');
      await attempt(['memory1', 'cpu1'], async () => {
        await sleep(3000);
        await measureLoad('memory1', 'cpu1', 1);
      });
      if (isWanted('memory4', 'cpu4', 'memory8', 'cpu8', 'keyBusy', 'memory20', 'cpu20')) {
        await startAgents(agents.slice(1, 4), 4).catch((error) => say(`  ${error.message}`));
      }
      await attempt(['memory4', 'cpu4'], () => measureLoad('memory4', 'cpu4', 4));
      if (isWanted('memory8', 'cpu8', 'keyBusy', 'memory20', 'cpu20')) {
        await startAgents(agents.slice(4, 8), 8).catch((error) => say(`  ${error.message}`));
      }
      await attempt(['memory8', 'cpu8'], () => measureLoad('memory8', 'cpu8', 8));
      await attempt(['keyBusy'], async () => {
        await needTerminals(8);
        await measureKeys('keyBusy');
      });
      if (isWanted('memory20', 'cpu20')) {
        await startAgents(agents.slice(8, 20), 20).catch((error) => say(`  ${error.message}`));
      }
      await attempt(['memory20', 'cpu20'], () => measureLoad('memory20', 'cpu20', 20));
      // Last, because the diff editor stays in memory and would be counted with the terminals.
      fs.writeFileSync(modeFile, 'quiet');
      await sleep(1500);
      await attempt(['diff'], async () => {
        // The app shows the Changes button only for a task that has a session.
        await page.click(await place(screen.cardOf(agents[0]), 'the card of the agent', true));
        const button = await place(screen.changesButton, 'the changes button');
        await sleep(1000);
        const end = openWindow();
        await page.evaluate(watchForText, { selector: screen.diffLine, text: CHANGED_TEXT, also: screen.diffMark });
        const clickedAt = await page.evaluate(pageNow);
        await page.click(button);
        const shownAt = await page.waitFor(readTextAt, undefined, { timeoutMs: 30_000, what: 'the diff' });
        put('diff', shownAt - clickedAt, end().outsidePercent);
      });
    } else {
      for (const number of NUMBERS) if (number.needsAgents) skipped[number.id] = 'starts agents, which this program may do only in the VM';
    }
  } finally {
    fs.writeFileSync(modeFile, 'quiet');
    closing = await running.stop({ closes: !program.isEmpty });
  }
  return { values, skipped, tookForeground, endedByForce: closing.endedByForce };
}
