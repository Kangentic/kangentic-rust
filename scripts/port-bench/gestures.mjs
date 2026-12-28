/**
 * What a person does with the board and a terminal, timed in the page: keys, drags and starting agents. The two
 * benches share them, so a number of one means what it means in the other.
 */
import { sleep } from './cdp.mjs';
import { drawsAtFullRate, summarizeFrames } from './numbers.mjs';
import {
  followBlock, framesBetween, pageNow, placeOf, readWatch, startFrameLog, stopFrameLog, stopWatch, watchForBlock, watchForSwap,
} from './page-probes.mjs';
import { AGENT_LANE } from './seed.mjs';

const KEYS_PER_RUN = 30;
const KEY_GAP_MS = 90;
const DRAG_STEP_MS = 16;
const DRAG_STEPS = 75;
/** For a drag that only moves a card. */
const QUICK_DRAG_STEPS = 12;
const LETTER = { key: 'x', code: 'KeyX', keyCode: 88, text: 'x' };
const FLOOD = { key: 'F', code: 'KeyF', keyCode: 70, text: 'F', modifiers: 8 };
const ERASE = { key: 'Backspace', code: 'Backspace', keyCode: 8 };

/** `openWindow` starts a measuring window of `startWindow`. */
export function gesturesOn({ page, screen, refreshMs, openWindow }) {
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

  /** Milliseconds from each key until its letter is on the screen. */
  const timeKeys = () => atFullRate(async () => {
    await focusTerminal();
    const end = openWindow();
    const times = [];
    const keys = [];
    for (let index = 0; index < KEYS_PER_RUN; index += 1) {
      await page.evaluate(watchForSwap);
      await page.press(index % 2 === 0 ? ERASE : LETTER);
      const shown = await waitForSwap(5000);
      keys.push(shown);
      times.push(shown.milliseconds);
      // Not a whole number of frames, so the keys do not all fall at the same point of one.
      await sleep(KEY_GAP_MS + (index % 7));
    }
    return { times, keys, outsidePercent: end().outsidePercent };
  });

  /** Megabytes a second of a terminal whose agent prints `bytes` as fast as it is read, until its last picture shows. */
  const timeFlood = async (bytes) => {
    await focusTerminal();
    await page.evaluate(watchForSwap);
    const end = openWindow();
    await page.press(FLOOD);
    const { milliseconds } = await waitForSwap(120_000);
    return { rate: bytes / 1024 / 1024 / (milliseconds / 1000), outsidePercent: end().outsidePercent };
  };

  /** Four drags of a card between two columns. The first drags after a start have to be done before. */
  const timeDrags = async (card, home, away) => atFullRate(async () => {
    await page.evaluate(startFrameLog);
    const end = openWindow();
    const drags = [];
    for (const lane of [away, home, away, home]) {
      drags.push(summarizeFrames(await page.evaluate(framesBetween, await dragCard(card, lane)), refreshMs));
    }
    const { outsidePercent } = end();
    await page.evaluate(stopFrameLog);
    return { drags, outsidePercent };
  });

  const startAgents = async (taskIds, total) => {
    for (const taskId of taskIds) {
      const drag = () => dragCard(taskId, AGENT_LANE, QUICK_DRAG_STEPS);
      await drag().catch(drag);
    }
    await page.waitFor(({ tab, count }) => document.querySelectorAll(tab).length >= count,
      { tab: screen.terminalTab, count: total }, { timeoutMs: Math.max(20_000, total * 1000), what: `${total} terminals` });
    await sleep(3000);
  };

  return { place, dragCard, timeKeys, timeFlood, timeDrags, startAgents, waitForSwap };
}
