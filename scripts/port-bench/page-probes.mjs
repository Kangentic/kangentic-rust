/**
 * Functions that run inside the measured page. Each is sent as source text, so none may use anything
 * from outside itself. They look only at what any page has: animation frames, key events, elements
 * and canvases.
 */

/** The two colors the mock agent swaps between (BLOCK_COLORS in mock-terminal-agent.js). */
export const BLOCK_COLORS = [[255, 0, 200], [0, 255, 120]];

/**
 * Install the frame log and the pixel watch.
 *
 * A WebGL canvas can be read only in the frame that drew it, before the browser takes the picture. So
 * the watch wraps requestAnimationFrame and looks right after each drawing callback. The reading time
 * is taken before the look, so the look costs the measured key nothing.
 */
export function installProbes(options) {
  if (window.__portBench) return;
  const nativeFrame = window.requestAnimationFrame.bind(window);
  const bench = { options, frames: [], isLogging: false, keyAt: null, watch: null, textWatch: null };
  window.__portBench = bench;

  // The log asks for every frame, which costs processor time, so it runs only while frames are counted.
  // Each start has a list of its own: a stopped loop still has one frame to come, and must not go on.
  bench.startLog = () => {
    const frames = [];
    const logFrame = (now) => {
      if (bench.frames !== frames || !bench.isLogging) return;
      frames.push(now);
      nativeFrame(logFrame);
    };
    bench.frames = frames;
    bench.isLogging = true;
    nativeFrame(logFrame);
  };
  window.addEventListener('keydown', (event) => { bench.keyAt = event.timeStamp; }, true);

  /** The pixels of a canvas region, from the bottom left for WebGL and the top left for 2D. */
  const readPixels = (canvas, x, y, width, height) => {
    const gl = canvas.getContext('webgl2') ?? canvas.getContext('webgl');
    if (gl) {
      const pixels = new Uint8Array(width * height * 4);
      gl.readPixels(x, y, width, height, gl.RGBA, gl.UNSIGNED_BYTE, pixels);
      return pixels;
    }
    return canvas.getContext('2d')?.getImageData(x, y, width, height).data ?? null;
  };
  const isColor = (pixels, index, color) => (
    Math.abs(pixels[index] - color[0]) < 12
    && Math.abs(pixels[index + 1] - color[1]) < 12
    && Math.abs(pixels[index + 2] - color[2]) < 12
  );

  bench.lookFor = {
    /** Find the block on any canvas under the selector. Resolves its place and which color it has. */
    block: () => {
      for (const canvas of document.querySelectorAll(`${options.terminal} canvas`)) {
        // A small canvas beside the text can show a copy of the block that no later key changes.
        if (canvas.width < 100 || canvas.height < 100) continue;
        const pixels = readPixels(canvas, 0, 0, canvas.width, canvas.height);
        if (!pixels) continue;
        for (let color = 0; color < options.colors.length; color += 1) {
          let count = 0;
          let sumX = 0;
          let sumY = 0;
          for (let index = 0; index < pixels.length; index += 4) {
            if (!isColor(pixels, index, options.colors[color])) continue;
            count += 1;
            sumX += (index / 4) % canvas.width;
            sumY += Math.floor(index / 4 / canvas.width);
          }
          if (count > 200) return { canvas, x: Math.round(sumX / count), y: Math.round(sumY / count), color };
        }
      }
      return null;
    },
    /** Whether the block now has the wanted color. */
    color: (place, color) => {
      const pixels = readPixels(place.canvas, place.x, place.y, 1, 1);
      return pixels !== null && isColor(pixels, 0, options.colors[color]);
    },
  };

  window.requestAnimationFrame = (callback) => nativeFrame((now) => {
    callback(now);
    if (!bench.watch) return;
    const drawnAt = performance.now();
    const found = bench.watch.look();
    if (!found) return;
    const { resolve } = bench.watch;
    bench.watch = null;
    // The picture reaches the screen at the refresh after the one that drew it.
    const refreshes = Math.max(1, Math.ceil((drawnAt - now) / options.refreshMs));
    resolve({ found, frameAt: now, drawnAt, shownAt: now + refreshes * options.refreshMs });
  });
}

/** Watch for the block, from now until it is found. The answer is read with `readWatch`. */
export function watchForBlock() {
  const bench = window.__portBench;
  bench.place = null;
  bench.result = null;
  bench.watch = {
    look: () => bench.lookFor.block(),
    resolve: ({ found }) => {
      bench.place = found;
      bench.result = { color: found.color };
    },
  };
}

/**
 * Keep the block's color up to date until the next watch. In a busy terminal the block can be found
 * before the answer to the last key is drawn, and the color found then is already old.
 */
export function followBlock() {
  const bench = window.__portBench;
  bench.watch = {
    look: () => {
      const { place } = bench;
      if (bench.lookFor.color(place, 1 - place.color)) place.color = 1 - place.color;
      return false;
    },
    resolve: () => {},
  };
}

/** Watch for the block's other color. The time runs from the page's own key event. */
export function watchForSwap() {
  const bench = window.__portBench;
  const wanted = 1 - bench.place.color;
  bench.result = null;
  bench.keyAt = null;
  bench.watch = {
    look: () => bench.keyAt !== null && bench.lookFor.color(bench.place, wanted),
    resolve: ({ frameAt, drawnAt, shownAt }) => {
      bench.place.color = wanted;
      const { keyAt } = bench;
      bench.result = { milliseconds: shownAt - keyAt, keyAt, frame: frameAt - keyAt, drawn: drawnAt - keyAt, shownAt: performance.timeOrigin + shownAt };
    },
  };
}

export function readWatch() {
  return window.__portBench.result;
}

export function stopWatch() {
  const bench = window.__portBench;
  bench.watch = null;
  bench.textWatch = null;
}

export function startFrameLog() {
  window.__portBench.startLog();
}

export function stopFrameLog() {
  window.__portBench.isLogging = false;
}

export function pageNow() {
  return performance.now();
}

export function framesBetween({ start, end }) {
  return window.__portBench.frames.filter((time) => time >= start && time <= end);
}

/** The board shows once every card is in the page and two frames have passed. Null when it never does. */
export function waitForBoard({ card, count, timeoutMs }) {
  const readyAtOnce = document.querySelectorAll(card).length >= count;
  const deadline = performance.now() + timeoutMs;
  return new Promise((resolve) => {
    const look = () => {
      if (performance.now() > deadline) {
        resolve(null);
        return;
      }
      if (document.querySelectorAll(card).length < count) {
        requestAnimationFrame(look);
        return;
      }
      requestAnimationFrame(() => requestAnimationFrame(() => resolve({ at: Date.now(), readyAtOnce })));
    };
    look();
  });
}

/** Resolves once the page has drawn something. An empty page has nothing else to wait for. */
export function waitForFirstPaint() {
  return new Promise((resolve) => {
    new PerformanceObserver((_list, observer) => {
      observer.disconnect();
      resolve({});
    }).observe({ type: 'paint', buffered: true });
  });
}

/**
 * Resolves once the first cards show, with the time and the place to click, and from then on looks for what
 * the click opens. Null while the button is not in the page, or when the page is not the app yet. A board can fill
 * itself after that, so the moment every card is there is noted beside it.
 */
export function watchFirstClick({ card, count, button, answer }) {
  const deadline = performance.now() + 60_000;
  const frames = (left, then) => (left === 0 ? then() : requestAnimationFrame(() => frames(left - 1, then)));
  return new Promise((resolve) => {
    const look = () => {
      if (performance.now() > deadline) { resolve(null); return; }
      if (!document.querySelector(card)) { requestAnimationFrame(look); return; }
      window.__allCardsAt = null;
      const lookForAll = () => {
        if (document.querySelectorAll(card).length < count) requestAnimationFrame(lookForAll);
        else frames(2, () => { window.__allCardsAt = Date.now(); });
      };
      lookForAll();
      frames(2, () => {
        const board = Date.now();
        const box = document.querySelector(button)?.getBoundingClientRect();
        if (!box) { resolve(null); return; }
        window.__firstClickAnswer = null;
        const lookForAnswer = () => {
          if (document.querySelector(answer)) frames(1, () => { window.__firstClickAnswer = Date.now(); });
          else requestAnimationFrame(lookForAnswer);
        };
        lookForAnswer();
        resolve({ board, button: { x: box.x + box.width / 2, y: box.y + box.height / 2 } });
      });
    };
    look();
  });
}

export function readClickAnswer() {
  return window.__firstClickAnswer;
}

export function readAllCardsAt() {
  return window.__allCardsAt;
}

/**
 * Notes how long the answer to each click takes, from the mouse going up to the frame that shows it, and the
 * longest gap between two frames.
 */
export function watchClicks({ answer }) {
  const notes = { longestGap: 0, clicks: [] };
  window.__clicks = notes;
  let last = null;
  let upAt = null;
  window.addEventListener('mouseup', (event) => { upAt = event.timeStamp; }, true);
  const look = (now) => {
    if (last !== null) notes.longestGap = Math.max(notes.longestGap, now - last);
    last = now;
    if (upAt !== null && document.querySelector(answer)) {
      const since = upAt;
      upAt = null;
      requestAnimationFrame((shown) => { notes.clicks.push(shown - since); });
    }
    requestAnimationFrame(look);
  };
  requestAnimationFrame(look);
}

export function readClicks() {
  return window.__clicks;
}

export function isThere({ selector }) {
  return document.querySelector(selector) !== null;
}

/** What the browser and the page noted while the page loaded, in milliseconds after `origin`. */
export function readPageSteps() {
  const steps = {};
  const program = performance.getEntriesByType('resource').find((entry) => entry.name.includes('.wasm'));
  if (program) steps.loaded = program.responseEnd;
  const paint = performance.getEntriesByName('first-contentful-paint')[0];
  if (paint) steps.paint = paint.startTime;
  for (const name of ['program', 'opens', 'board-read', 'board']) {
    const mark = performance.getEntriesByName(name, 'mark')[0];
    if (mark) steps[name] = mark.startTime;
  }
  return { origin: performance.timeOrigin, steps };
}

/** The middle of the first visible element, and its box. */
export function placeOf({ selector, scroll }) {
  const element = [...document.querySelectorAll(selector)].find((candidate) => candidate.getClientRects().length > 0);
  if (!element) return null;
  if (scroll) element.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  const box = element.getBoundingClientRect();
  return { x: box.x + box.width / 2, y: box.y + box.height / 2, top: box.y, width: box.width, height: box.height };
}

/**
 * Note the time of the frame that first draws an element holding the text. `also` names one more
 * element that has to be there.
 */
export function watchForText({ selector, text, also = null }) {
  const bench = window.__portBench;
  const watch = {};
  bench.textAt = null;
  bench.textWatch = watch;
  const look = () => {
    if (bench.textWatch !== watch) return;
    const shown = [...document.querySelectorAll(selector)].some((element) => (
      element.getClientRects().length > 0 && element.textContent.replaceAll('\u00a0', ' ').includes(text)
    ));
    if (shown && (also === null || document.querySelector(also))) requestAnimationFrame((now) => { bench.textAt = now; });
    else requestAnimationFrame(look);
  };
  requestAnimationFrame(look);
}

export function readTextAt() {
  return window.__portBench.textAt;
}

/** Has this many marks turn in the page, as those of busy agents do, and takes away the ones before. */
export function turnMarks(count) {
  for (const mark of document.querySelectorAll('[data-bench-mark]')) mark.remove();
  for (let at = 0; at < count; at += 1) {
    const mark = document.createElement('div');
    mark.dataset.benchMark = '';
    mark.style.cssText = `position:fixed;left:${8 + (at % 10) * 34}px;bottom:${8 + Math.floor(at / 10) * 34}px;width:24px;height:24px;border:4px solid red;border-top-color:transparent;border-radius:50%;z-index:99999;pointer-events:none`;
    document.body.append(mark);
    mark.animate([{ transform: 'rotate(0)' }, { transform: 'rotate(360deg)' }], { duration: 1400, iterations: Infinity });
  }
}

/** What the page hears of its window, and how often it draws in a second. Asking for each frame has it draw them. */
export function framesInASecond() {
  return new Promise((resolve) => {
    let frames = 0;
    let next = 0;
    const count = () => { frames += 1; next = requestAnimationFrame(count); };
    next = requestAnimationFrame(count);
    setTimeout(() => { cancelAnimationFrame(next); resolve({ visibility: document.visibilityState, frames, hasKeyboard: document.hasFocus() }); }, 1000);
  });
}

export function readKeyAt() {
  return window.__portBench.keyAt;
}
