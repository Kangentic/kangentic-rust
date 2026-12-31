// What the app takes while a person looks at it, and while other windows lie over it. On this computer, with a small window
// that takes no keyboard. It starts no agent.
//
//   node scripts/port-bench/covered.mjs --program electron-build --program port:<exe> --template <folder>
//
//   --program <p>      electron-build or port:<exe>. Each is measured twice: "draws on", told to draw under other windows as it does when it is
//                      seen, and as users have it
//   --template <dir>   the seeded home. It is made there by the Electron build when it is not there yet
//   --marks <list>     how many marks of 24 pixels turn in the page, as those of busy agents do (default 0,4,20)
//   --played           agents are played in the port's page too, as many as marks (`played-agents.mjs`). Electron has the marks alone
//   --seconds <n>      how long each state is measured (default 4)
//   --in-front         also the states in which the window is seen. It comes in front of all others then, some twenty times, so only where
//                      nobody works. Without it the window and its cover lie behind all others
//   --out <file>       the rows as JSON
//
// The processor time is that of the program's own processes, and `ownPercent` that of the one with the window alone, which also looks
// for covers. What others used at the same time stands beside it. Somebody who works here moves windows too. So a state is
// measured again when the page was in another one or changed it meanwhile, and the windows are brought up again before that. `isSteady` is false
// when no try helped, or when somebody minimized the window, and such a row says nothing.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { parseArgs } from 'node:util';
import { sleep } from './cdp.mjs';
import { bringUp, bringUpUnder, openCover, sendUnder } from './cover.mjs';
import { BLOCK_COLORS, waitForBoard } from './page-probes.mjs';
import { playAgents } from './played-agents.mjs';
import { preparePlayed } from './played-window.mjs';
import { describeProgram, DRAWS_COVERED, homeFolders, KEEP_DRAWING, startProgram } from './programs.mjs';
import { DRAG_LANES } from './seed.mjs';
import { stopCore } from './start.mjs';
import { minimizeWindows, pictureOf, startWindow, windowStatesOf } from './system.mjs';

const { values: options } = parseArgs({
  options: {
    program: { type: 'string', multiple: true, default: [] },
    template: { type: 'string' },
    marks: { type: 'string', default: '0,4,20' },
    played: { type: 'boolean', default: false },
    seconds: { type: 'string', default: '4' },
    'in-front': { type: 'boolean', default: false },
    out: { type: 'string' },
  },
});
const isInFront = options['in-front'];
const PLACE = { x: 60, y: 40, width: 1000, height: 700 };
/** A page of the port that has just come draws for ten seconds under a cover. */
const UNTIL_REST_MS = 13_000;
/** One that was covered before rests after a second. */
const UNTIL_REST_AGAIN_MS = 4000;
const SETTLE_MS = 2500;
const MOST_TRIES = 5;

/** As a user starts it: without the switches that keep a covered window drawing. */
const asUsersHaveIt = (program) => ({
  ...program, argumentsFor: (home, port) => program.argumentsFor(home, port).filter((word) => !KEEP_DRAWING.includes(word)),
});
const variants = options.program.map(describeProgram).flatMap((program) => (program.kind === 'port'
  ? [{ label: 'Rust, draws on', program, draws: '1' }, { label: 'Rust', program, draws: '0' }]
  : [{ label: 'Electron 0.74.0, draws on', program, draws: null }, { label: 'Electron 0.74.0', program: asUsersHaveIt(program), draws: null }]));
const port = options.program.find((name) => name.startsWith('port:'));
if (!port || !options.template) throw new Error('Name the port with --program port:<exe>, and the seeded home with --template');
const { seeded, freshHome, logFile, clear } = await preparePlayed({ program: [port], template: options.template });

const setMarks = (count) => {
  for (const mark of document.querySelectorAll('[data-bench-mark]')) mark.remove();
  for (let at = 0; at < count; at += 1) {
    const mark = document.createElement('div');
    mark.dataset.benchMark = '';
    mark.style.cssText = `position:fixed;left:${8 + (at % 10) * 34}px;bottom:${8 + Math.floor(at / 10) * 34}px;width:24px;height:24px;border:4px solid red;border-top-color:transparent;border-radius:50%;z-index:99999;pointer-events:none`;
    document.body.append(mark);
    mark.animate([{ transform: 'rotate(0)' }, { transform: 'rotate(360deg)' }], { duration: 1400, iterations: Infinity });
  }
};
/** Asking for each frame has the page draw them, so it is asked apart from the processor time. */
const drawing = () => new Promise((resolve) => {
  let frames = 0;
  let next = 0;
  const count = () => { frames += 1; next = requestAnimationFrame(count); };
  next = requestAnimationFrame(count);
  setTimeout(() => { cancelAnimationFrame(next); resolve({ state: document.visibilityState, frames }); }, 1000);
});
/** How often the page has heard until now that it is seen or not. */
const changesOfSight = () => {
  if (window.benchSight === undefined) {
    window.benchSight = 0;
    document.addEventListener('visibilitychange', () => { window.benchSight += 1; });
  }
  return window.benchSight;
};
const isEmpty = ({ pixels }) => {
  const first = pixels.readUInt32LE(0);
  for (let at = 0; at < pixels.length; at += 404) if (pixels.readUInt32LE(at) !== first) return false;
  return true;
};

const rows = [];
for (const { label, program, draws } of variants) {
  const home = freshHome();
  const { settings } = homeFolders(home);
  fs.writeFileSync(settings, JSON.stringify({ ...JSON.parse(fs.readFileSync(settings, 'utf8')), windowBounds: PLACE, windowMaximized: false }));
  const isPort = program.kind === 'port';
  const environment = isPort ? { [DRAWS_COVERED]: draws } : {};
  const running = await startProgram(isPort ? { ...program, argumentsFor: () => ['--unfocused'] } : program, home, { logFile, environment });
  let cover = null;
  try {
    const { page } = running;
    const board = { card: program.screen.card, count: seeded.count, timeoutMs: 60_000 };
    await page.evaluateWhenReady(waitForBoard, board, 90_000);
    if (options.played && isPort) {
      const played = JSON.stringify({ colors: BLOCK_COLORS, projectId: seeded.projectId, taskIds: seeded.cards[DRAG_LANES[0]].slice(2), isHosted: false });
      await page.send('Page.enable');
      await page.send('Page.addScriptToEvaluateOnNewDocument', { source: `document.addEventListener('readystatechange', () => { (${playAgents})(${played}); }, { once: true });` });
      await page.send('Page.reload');
      await sleep(1000);
      await page.evaluateWhenReady(waitForBoard, board, 90_000);
    }
    const window = windowStatesOf(running.root.pid).find((one) => one.isVisible && one.hasTitle);
    const measureOnce = async (state, marks) => {
      const before = await page.evaluate(changesOfSight);
      const { state: visibility, frames } = await page.evaluate(drawing);
      const end = startWindow(() => running.root, running.options);
      await sleep(Number(options.seconds) * 1000);
      const used = end();
      const isSeen = label.endsWith(', draws on') ? state !== 'minimized' : ['seen', 'covered in part'].includes(state);
      const isMinimized = windowStatesOf(running.root.pid).find(({ handle }) => handle === window.handle)?.isMinimized === true;
      const isSteady = await page.evaluate(changesOfSight) === before && (visibility === 'visible') === isSeen && isMinimized === (state === 'minimized');
      return {
        isSteady,
        label, state, marks, visibility, frames,
        corePercent: Math.round(used.programCorePercent * 10) / 10,
        ownPercent: Math.round(used.rootCorePercent * 100) / 100,
        megabytes: Math.round(used.programBytes / 1024 / 1024),
        othersPercent: Math.round(used.outsidePercent),
        hasPicture: state === 'minimized' ? null : !isEmpty(pictureOf(window)),
      };
    };
    const measure = async (state, marks, bringBack = () => {}) => {
      let row = await measureOnce(state, marks);
      for (let tries = 1; tries < MOST_TRIES && !row.isSteady; tries += 1) {
        bringBack();
        await sleep(SETTLE_MS);
        row = await measureOnce(state, marks);
      }
      rows.push(row);
      console.log(JSON.stringify(row));
    };
    for (const marks of options.marks.split(',').map(Number)) {
      await page.evaluate(setMarks, marks);
      if (options.played && isPort) await page.evaluate((count) => window.__played.start(count), marks);
      if (isInFront) {
        bringUp(window);
        await sleep(SETTLE_MS);
        await measure('seen', marks, () => bringUp(window));
        bringUp(window);
      }
      cover = openCover(window, { isBehind: !isInFront });
      const bothUp = () => (isInFront ? bringUpUnder : sendUnder)(cover, window);
      await sleep(rows.some((row) => row.label === label) ? UNTIL_REST_AGAIN_MS : UNTIL_REST_MS);
      await measure('covered', marks, bothUp);
      if (marks === 4) {
        cover.stir();
        await sleep(SETTLE_MS);
        await measure('covered, with a busy program over it', marks);
      }
      if (marks === 4 && isInFront) {
        cover.close();
        bringUp(window);
        cover = openCover(window, { leavesFree: 60 });
        await sleep(SETTLE_MS);
        await measure('covered in part', marks, bothUp);
      }
      cover.close();
      cover = null;
    }
    minimizeWindows(running.root.pid, true);
    await sleep(SETTLE_MS);
    await measure('minimized', Number(options.marks.split(',').at(-1)));
  } finally {
    cover?.close();
    await running.stop({ closes: false });
    // After its window, which would start another one.
    if (isPort) stopCore(program, home);
  }
}
clear();
if (options.out) fs.writeFileSync(path.resolve(options.out), JSON.stringify({ takenAt: new Date().toISOString(), cores: os.cpus().length, rows }, null, 1));
console.table(rows);
