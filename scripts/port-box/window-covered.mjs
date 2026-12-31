// What a window draws while other windows lie over it on Linux: Electron 0.74.0 and the port, one after the other on the same screen.
//
//   node scripts/port-box/window-covered.mjs <the port's program> <a folder for the numbers>
//
// window.mjs starts it, in the container only. The screen there has no compositor, so X11 says which window is covered. Under most
// desktops of today a compositor keeps a picture of every window, and X11 calls none of them covered.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { sleep } from '../port-bench/cdp.mjs';
import { readProcesses } from '../port-bench/system-linux.mjs';
import { buildEnvironment, DRAWS_COVERED } from '../port-bench/programs.mjs';
import { boardOf, openPrograms, x } from './three-programs.mjs';

const output = path.resolve(process.argv[3]);
const CARDS = 20;
const MARKS = 4;
const MEASURE_MS = 4000;
/** Longer than a page of the port draws on after it has come. */
const SETTLE_MS = 13_000;
const NAME = { electron: 'Electron 0.74.0', port: 'Rust' };

fs.mkdirSync(output, { recursive: true });

const setMarks = (count) => {
  for (let at = 0; at < count; at += 1) {
    const mark = document.createElement('div');
    mark.style.cssText = `position:fixed;left:${8 + at * 34}px;bottom:8px;width:24px;height:24px;border:4px solid red;border-top-color:transparent;border-radius:50%;z-index:99999;pointer-events:none`;
    document.body.append(mark);
    mark.animate([{ transform: 'rotate(0)' }, { transform: 'rotate(360deg)' }], { duration: 1400, iterations: Infinity });
  }
};
const drawing = () => new Promise((resolve) => {
  let frames = 0;
  let next = 0;
  const count = () => { frames += 1; next = requestAnimationFrame(count); };
  next = requestAnimationFrame(count);
  setTimeout(() => { cancelAnimationFrame(next); resolve({ visibility: document.visibilityState, frames, hasKeyboard: document.hasFocus() }); }, 1000);
});

/** The processor time of all that began after `known`, but for this script's own helpers. */
const usedSince = (known) => readProcesses().filter(({ pid }) => !known.has(pid)).reduce((sum, { exactCpuMs }) => sum + exactCpuMs, 0);

/** A plain window over the whole screen. */
async function openCover() {
  const before = x('getactivewindow');
  const cover = spawn('xev', ['-geometry', '1920x1200+0+0', '-event', 'button'], { stdio: 'ignore' });
  for (let turn = 0; turn < 50 && x('getactivewindow') === before; turn += 1) await sleep(100);
  const window = x('getactivewindow');
  if (window === before) throw new Error('the cover did not open');
  return { window, close: () => cover.kill() };
}

const rows = [];
const { programs, freshHome, seeded } = await openPrograms({ root: process.cwd(), executable: path.resolve(process.argv[2]), output, cards: CARDS });
for (const name of ['electron', 'port']) {
  const home = freshHome(name, 0);
  const known = new Set(readProcesses().map(({ pid }) => pid));
  const running = await programs[name](home, buildEnvironment(home, { [DRAWS_COVERED]: '0' }), fs.openSync(path.join(output, `${name}.log`), 'a'));
  let cover = null;
  try {
    const { page } = running;
    await boardOf(running, seeded.count);
    await page.evaluate(setMarks, MARKS);
    const window = x('getactivewindow');
    const measure = async (state) => {
      await sleep(SETTLE_MS);
      const { visibility, frames, hasKeyboard } = await page.evaluate(drawing);
      const before = usedSince(known);
      await sleep(MEASURE_MS);
      const row = { program: NAME[name], state, visibility, frames, hasKeyboard, corePercent: Math.round((usedSince(known) - before) / MEASURE_MS * 1000) / 10 };
      rows.push(row);
      console.log(JSON.stringify(row));
    };
    await measure('seen');
    cover = await openCover();
    await measure('covered');
    x('windowmove', cover.window, 960, 0);
    await measure('covered in part');
    cover.close();
    cover = null;
    x('windowactivate', '--sync', window);
    x('windowminimize', window);
    await measure('minimized');
    x('windowactivate', '--sync', window);
    await measure('seen again');
  } finally {
    cover?.close();
    await running.close();
  }
}
fs.writeFileSync(path.join(output, 'rows.json'), JSON.stringify(rows, null, 1));

/** Whether a program draws in a state. A page that is asked for frames and gives none rests. */
const draws = (program, state) => rows.find((row) => row.program === program && row.state === state).frames > 5;
const differs = [...new Set(rows.map(({ state }) => state))].filter((state) => draws(NAME.port, state) && !draws(NAME.electron, state));
for (const state of differs) console.log(`FAILED: ${state}, the port draws on and 0.74.0 does not`);
const isBack = rows.filter(({ state }) => state === 'seen again').every(({ frames, hasKeyboard }) => frames > 5 && hasKeyboard);
if (!isBack) console.log('FAILED: a window that came back does not draw, or its page has no keyboard');
const partlySeen = rows.find(({ program, state }) => program === NAME.port && state === 'covered in part');
if (partlySeen.frames <= 5) console.log('FAILED: a page rests while a part of its window can be seen');
if (differs.length === 0 && partlySeen.frames > 5) console.log('what 0.74.0 does not draw, the port does not draw either');
if (isBack) console.log('a window that came back draws and has the keyboard');
process.exitCode = differs.length > 0 || !isBack || partlySeen.frames <= 5 ? 1 : 0;
