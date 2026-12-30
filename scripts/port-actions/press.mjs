/**
 * The clock of `scripts/port-actions.mjs`: from a real press until the frame that shows its result.
 *
 * It starts at the page's own time stamp of the press, which the browser takes before the page gets the
 * event, so a page that is busy pays for that too. It ends at the frame after the one in which the result
 * was in the page, because that is when it can be on the screen. Both programs get the same condition.
 *
 * The functions that run in the page are sent as source text, so none may use anything from outside itself.
 */
import { sleep } from '../port-bench/cdp.mjs';
import { placeOf } from '../port-bench/page-probes.mjs';

const SHOWN_TIMEOUT_MS = 30_000;
/** How long the page is watched after the result, for what still comes in. */
const SETTLE_MS = 700;

/** Runs in the page. Listen for the presses, and hold the page's thread at one when the probe is checked. */
export function installClock({ holdMs }) {
  if (window.__portActions) {
    window.__portActions.holdMs = holdMs;
    return;
  }
  const clock = { holdMs, waitsFor: null, pressedAt: null, shownAt: null, lastChangeAt: null, lastChanged: null, turn: 0 };
  window.__portActions = clock;

  const note = (event) => {
    if (clock.waitsFor !== event.type || !event.isTrusted) return;
    clock.waitsFor = null;
    clock.pressedAt = event.timeStamp;
    const until = performance.now() + clock.holdMs;
    while (performance.now() < until);
  };
  window.addEventListener('pointerdown', note, true);
  window.addEventListener('pointerup', note, true);
  window.addEventListener('keydown', note, true);

  new MutationObserver((changes) => {
    if (clock.pressedAt === null) return;
    clock.lastChangeAt = performance.now();
    clock.lastChanged = changes.at(-1).target;
  }).observe(document, { childList: true, characterData: true, subtree: true });

  /** Whether everything the action has to show is in the page. */
  clock.isShown = ({ present = [], gone = [], text = [], least = [] }) => {
    const visible = (selector) => [...document.querySelectorAll(selector)].filter((element) => element.getClientRects().length > 0);
    return gone.every((selector) => visible(selector).length === 0)
      && present.every((selector) => visible(selector).length > 0)
      && least.every(({ selector, count }) => document.querySelectorAll(selector).length >= count)
      && text.every(({ selector, has }) => visible(selector).some((element) => (
        `${element.textContent} ${element.value ?? ''}`.replaceAll('\u00a0', ' ').includes(has)
      )));
  };

  clock.arm = ({ event, shown, sooner }) => {
    clock.turn += 1;
    const { turn } = clock;
    if (clock.isShown(shown)) return false;
    Object.assign(clock, { waitsFor: event, pressedAt: null, shownAt: null, soonerAt: null, lastChangeAt: null, lastChanged: null });
    let hasSooner = false;
    const look = () => {
      if (clock.turn !== turn) return;
      if (sooner && !hasSooner && clock.pressedAt !== null && clock.isShown(sooner)) {
        hasSooner = true;
        requestAnimationFrame((now) => { clock.soonerAt = now; });
      }
      if (clock.pressedAt !== null && clock.isShown(shown)) requestAnimationFrame((now) => { clock.shownAt = now; });
      else requestAnimationFrame(look);
    };
    requestAnimationFrame(look);
    return true;
  };
}

function armClock(input) {
  return window.__portActions.arm(input);
}

function readClock() {
  const { pressedAt, shownAt, soonerAt, lastChangeAt, lastChanged } = window.__portActions;
  if (shownAt === null) return null;
  const element = lastChanged?.nodeType === Node.ELEMENT_NODE ? lastChanged : lastChanged?.parentElement;
  return { pressedAt, shownAt, soonerAt, lastChangeAt, lastChanged: element?.closest('[data-testid]')?.dataset.testid ?? element?.nodeName ?? null };
}

function describeShown(shown) {
  const { isShown, pressedAt } = window.__portActions;
  const missing = Object.entries(shown).flatMap(([kind, parts]) => (
    parts.filter((part) => !isShown({ [kind]: [part] })).map((part) => `${kind} ${JSON.stringify(part)}`)
  ));
  return `${pressedAt === null ? 'the press never arrived, ' : ''}missing: ${missing.join(', ')}`;
}

/** Whether the page shows it now. */
export function shows(page, shown) {
  return page.evaluate((spec) => window.__portActions.isShown(spec), shown);
}

/** Wait until the page shows it, with no clock. */
export async function waitUntilShown(page, shown, timeoutMs = SHOWN_TIMEOUT_MS) {
  try {
    await page.waitFor((spec) => window.__portActions.isShown(spec), shown, { timeoutMs });
  } catch (error) {
    throw new Error(`${error.message}: ${await page.evaluate(describeShown, shown)}`);
  }
}

/** The place of a visible element, once it is there. */
export function findPlace(page, selector) {
  return page.waitFor(placeOf, { selector, scroll: true }, { what: selector });
}

/** Click without a clock, for the way to an action and back. */
export async function clickOn(page, selector, button = 'left') {
  const place = await findPlace(page, selector);
  if (button === 'left') {
    await page.click(place);
    return;
  }
  const event = { x: place.x, y: place.y, button, clickCount: 1 };
  await page.send('Input.dispatchMouseEvent', { ...event, type: 'mouseMoved', button: 'none' });
  await page.send('Input.dispatchMouseEvent', { ...event, type: 'mousePressed', buttons: 2 });
  await page.send('Input.dispatchMouseEvent', { ...event, type: 'mouseReleased', buttons: 0 });
}

export const ESCAPE = { key: 'Escape', code: 'Escape', keyCode: 27 };

/** Time from the page event `event` that `press` causes until `shown` holds. `sooner` is a part of it that has a time of its own. */
export async function timePress(page, event, shown, press, timeoutMs = SHOWN_TIMEOUT_MS, sooner = null) {
  if (!await page.evaluate(armClock, { event, shown, sooner })) throw new Error(`the page showed the result before the press: ${JSON.stringify(shown)}`);
  await press();
  let read;
  try {
    read = await page.waitFor(readClock, undefined, { timeoutMs, what: 'the result' });
  } catch (error) {
    throw new Error(`${error.message}, ${await page.evaluate(describeShown, shown)}`);
  }
  await sleep(SETTLE_MS);
  const { lastChangeAt, lastChanged } = await page.evaluate(readClock);
  return {
    value: read.shownAt - read.pressedAt,
    soonerMs: read.soonerAt === null ? null : read.soonerAt - read.pressedAt,
    /** When the page last changed. Far behind `value`, the condition may have met only a part of the result. */
    settledMs: (lastChangeAt ?? read.shownAt) - read.pressedAt,
    lastChanged,
    pressedAt: read.pressedAt,
    shownAt: read.shownAt,
  };
}

/** Click an element, and time until `shown` holds. The pointer rests on it first, as a hand does. */
export async function timeClick(page, selector, shown, timeoutMs, sooner) {
  const place = await findPlace(page, selector);
  await page.mouse('mouseMoved', place);
  await sleep(150);
  return timePress(page, 'pointerdown', shown, async () => {
    // Sent together, so the release does not wait for a page that is busy with the press.
    await Promise.all([page.mouse('mousePressed', place, 1), page.mouse('mouseReleased', place)]);
  }, timeoutMs, sooner);
}

/** Press a key, and time until `shown` holds. */
export function timeKey(page, key, shown) {
  return timePress(page, 'keydown', shown, () => page.press(key));
}
