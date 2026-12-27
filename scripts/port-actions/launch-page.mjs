/**
 * The clock of `launch.mjs`: from one press until each sign of a start is on the screen. `press.mjs` ends at one
 * condition of the page. A start has several, and the last ones are pixels of a terminal.
 *
 * What runs in the page is sent as source text, so it uses nothing from outside itself. It asks `installClock` of
 * `press.mjs` whether an element shows.
 */
import { sleep } from '../port-bench/cdp.mjs';

/** The colors of `stand-in.rs`, and the first one of the mock agent of `scripts/port-bench`. */
export const MARKS = { shell: [[0, 90, 255]], agent: [[255, 140, 0]], picture: [[255, 0, 200], [0, 255, 120]] };

/** Runs in the page. */
export function installLaunchClock({ marks, refreshMs, holdMs }) {
  if (window.__portLaunch) return;
  const nativeFrame = window.requestAnimationFrame.bind(window);
  const nativeCancel = window.cancelAnimationFrame.bind(window);
  const clock = { signs: {}, waitsFor: null, pressedAt: null, seen: {}, turn: 0 };
  window.__portLaunch = clock;

  const note = (event) => {
    if (clock.waitsFor !== event.type || !event.isTrusted) return;
    clock.waitsFor = null;
    clock.pressedAt = event.timeStamp;
    const until = performance.now() + holdMs;
    while (performance.now() < until);
  };
  for (const type of ['pointerdown', 'pointerup', 'keydown']) window.addEventListener(type, note, true);

  /** The left edge of a canvas, where every mark is. A WebGL canvas can be read only in the frame that drew it. */
  const readEdge = (canvas) => {
    const width = Math.min(48, canvas.width);
    const gl = canvas.getContext('webgl2') ?? canvas.getContext('webgl');
    if (!gl) return canvas.getContext('2d')?.getImageData(0, 0, width, canvas.height).data ?? null;
    const pixels = new Uint8Array(width * canvas.height * 4);
    gl.readPixels(0, 0, width, canvas.height, gl.RGBA, gl.UNSIGNED_BYTE, pixels);
    return pixels;
  };
  const hasMark = (selector, colors) => [...document.querySelectorAll(`${selector} canvas`)].some((canvas) => {
    if (canvas.width === 0 || canvas.height === 0) return false;
    const pixels = readEdge(canvas);
    if (!pixels) return false;
    // Plain loops: this runs in the frames it measures.
    for (const [red, green, blue] of colors) {
      let count = 0;
      for (let index = 0; index < pixels.length; index += 4) {
        if (Math.abs(pixels[index] - red) < 12 && Math.abs(pixels[index + 1] - green) < 12 && Math.abs(pixels[index + 2] - blue) < 12) count += 1;
        if (count > 200) return true;
      }
    }
    return false;
  });
  const left = (kind) => Object.entries(clock.signs).filter(([name, sign]) => clock.seen[name] === undefined && Boolean(sign.mark) === (kind === 'mark'));

  // Once in a frame: after the last callback that may have drawn, and so before the browser takes the picture.
  // Reading the pixels after each callback took up to 100 ms of one opening of the Command Terminal.
  let asked = new Set();
  let inFrame = new Set();
  let frameAt = null;
  const lookForMarks = (now) => {
    if (clock.pressedAt === null) return;
    for (const [name, { mark, within }] of left('mark')) {
      const drawnAt = performance.now();
      if (hasMark(within, marks[mark])) clock.seen[name] = now + Math.max(1, Math.ceil((drawnAt - now) / refreshMs)) * refreshMs;
    }
  };
  window.requestAnimationFrame = (callback) => {
    const id = nativeFrame((now) => {
      if (now !== frameAt) [frameAt, inFrame, asked] = [now, asked, new Set()];
      inFrame.delete(id);
      try {
        callback(now);
      } finally {
        if (inFrame.size === 0) lookForMarks(now);
      }
    });
    asked.add(id);
    return id;
  };
  window.cancelAnimationFrame = (id) => {
    asked.delete(id);
    inFrame.delete(id);
    nativeCancel(id);
  };

  clock.arm = ({ event, signs }) => {
    clock.turn += 1;
    const { turn } = clock;
    Object.assign(clock, { signs, waitsFor: event, pressedAt: event === null ? performance.now() : null, seen: {} });
    const { isShown } = window.__portActions;
    const early = left('page').filter(([, sign]) => isShown(sign)).map(([name]) => name);
    const look = () => {
      if (clock.turn !== turn) return;
      if (clock.pressedAt !== null) {
        for (const [name, sign] of left('page')) {
          if (!isShown(sign)) continue;
          clock.seen[name] = null;
          nativeFrame((now) => { clock.seen[name] = now; });
        }
      }
      nativeFrame(look);
    };
    nativeFrame(look);
    return early;
  };
}

const armLaunch = (input) => window.__portLaunch.arm(input);

function readLaunch() {
  const { pressedAt, seen, signs } = window.__portLaunch;
  const isDone = Object.entries(signs).every(([name, sign]) => sign.isExtra || Number.isFinite(seen[name]));
  return { isDone, pressedAt, seen, origin: performance.timeOrigin };
}

function stopLaunch() {
  window.__portLaunch.turn += 1;
  window.__portLaunch.signs = {};
}

/** How far the page's clock is from the system's, which the stand-ins write. */
export async function clockGap(page) {
  let best = null;
  for (let tries = 0; tries < 10; tries += 1) {
    const before = performance.timeOrigin + performance.now();
    const inPage = await page.evaluate(() => performance.timeOrigin + performance.now());
    const after = performance.timeOrigin + performance.now();
    if (!best || after - before < best.taken) best = { taken: after - before, gap: inPage - (before + after) / 2 };
  }
  // Node's own clock was set at its start, and can have drifted since.
  return best.gap + (performance.timeOrigin + performance.now() - Date.now());
}

/**
 * Press, and give the time of each sign after it. `signs` holds conditions of `installClock`, or `{ mark, within }`. One
 * with `isExtra` is noted when it comes and is not waited for. `meanwhile` runs after the press.
 */
export async function timeLaunch(page, { event, signs, press, meanwhile, timeoutMs = 20_000 }) {
  const early = await page.evaluate(armLaunch, { event, signs });
  if (early.length > 0) throw new Error(`the page showed ${early.join(', ')} before the press`);
  await press();
  await meanwhile?.();
  const deadline = performance.now() + timeoutMs;
  let read = await page.evaluate(readLaunch);
  while (!read.isDone) {
    if (performance.now() > deadline) {
      const missing = Object.keys(signs).filter((name) => !Number.isFinite(read.seen[name]));
      await page.evaluate(stopLaunch);
      throw new Error(`${read.pressedAt === null ? 'the press never arrived, ' : ''}never seen: ${missing.join(', ')}`);
    }
    await sleep(20);
    read = await page.evaluate(readLaunch);
  }
  await page.evaluate(stopLaunch);
  const seen = Object.fromEntries(Object.entries(read.seen).filter(([, at]) => Number.isFinite(at)).map(([name, at]) => [name, at - read.pressedAt]));
  return { pressedAt: read.origin + read.pressedAt - await clockGap(page), pagePressedAt: read.pressedAt, seen };
}
