/**
 * A held key plays the recorded utterance into the Settings search.
 */
import { expect, type Page } from '@playwright/test';
import { DEMO_DICTATION_RECORDING } from '../captures/helpers/demo-dataset';
import { test, collectUnexpectedErrors, gotoScene } from './demo-frame';

// The site frame's size, which every terminal recording was made for (demo/README.md,
// geometry): the window geometry in the scenes and the state blobs below is fractional, so this
// is what gives a default-rect window its recorded 154 by 37 grid (a fitted floating window takes
// its recording's grid at any display scale), and it is wide enough for the Changes panel's file
// tree and split diff to lay out side by side.
test.use({ viewport: { width: 1600, height: 1000 } });

/**
 * Let go of push-to-talk the way a visitor's mouse does: a pointerup on the button the pose's
 * hotkeyDown pressed (Mouse:Back is button 3, src/shared/keybindings/keybindings.ts), dispatched on `document`
 * as boot.js dispatches its pointerdown, which useDictation's capture-phase `window` listener
 * matches through matchesMouseRelease(event, 'Mouse:Back').
 */
async function releasePushToTalk(page: Page): Promise<void> {
  await page.evaluate(() => {
    document.dispatchEvent(new PointerEvent('pointerup', {
      button: 3, buttons: 0, bubbles: true, cancelable: true, pointerId: 1, pointerType: 'mouse', isPrimary: true,
    }));
  });
}

test('a still holds push-to-talk over the empty Settings search box, and a release there lands no text', async ({ page }) => {
  // A still arms no timer, so the held key hears none of the recorded utterance: the poster is the
  // press itself. Letting go then commits what was heard, which is nothing.
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await gotoScene(page, { view: 'dictation-field', embed: '1', still: '1' });
  const searchInput = page.locator('[data-testid="settings-search"]');
  await expect(searchInput).toHaveValue('');
  await releasePushToTalk(page);
  // LiveDictationChip renders null once the dictation store is back to 'idle', which
  // finalizeOnRelease reaches only after stop() has resolved and the input sink's submit() has
  // run - the observable end of the release, not a fixed wait for it.
  await expect(page.locator('[data-testid="dictation-live-chip"]')).toHaveCount(0, { timeout: 5000 });
  await expect(searchInput).toHaveValue('');
  expect(getUnexpectedErrors()).toEqual([]);
});

test('the held key types the recorded utterance into the Settings search, and the release lands its refined final', async ({ page }) => {
  // The live frame replays DEMO_DICTATION_RECORDING from the press: each partial the live model
  // streamed is typed into the focused box on the recording's clock, and the release commits the
  // refinement's text. The Settings search narrows to the rows the words name. Auto-submit is on
  // (the default), so the release also presses Enter on the box, which submits nothing there: the
  // panel stays open with the text in place.
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await gotoScene(page, { view: 'dictation-field', embed: '1' });
  const searchInput = page.locator('[data-testid="settings-search"]');
  const lastPartial = DEMO_DICTATION_RECORDING.partials[DEMO_DICTATION_RECORDING.partials.length - 1].text;
  await expect(searchInput).toHaveValue(lastPartial, { timeout: 10_000 });
  await expect(page.locator('[data-testid="dictation-live-chip"]')).toBeVisible();
  await releasePushToTalk(page);
  await expect(page.locator('[data-testid="dictation-live-chip"]')).toHaveCount(0, { timeout: 5000 });
  await expect(searchInput).toHaveValue(DEMO_DICTATION_RECORDING.final.text);
  // "Push to talk." names the Dictation card's push-to-talk rows, so its Release buffer stays and
  // the Transcription card goes. A final whose closing period broke the match would hide both.
  await expect(page.locator('[data-testid="dictation-release-buffer"]')).toBeVisible();
  await expect(page.locator('[data-testid="dictation-model-lines"]')).toBeHidden();
  await expect(page.locator('[data-testid="settings-panel"]')).toBeVisible();
  expect(getUnexpectedErrors()).toEqual([]);
});

interface DictationTap {
  partials: Array<{ at: number; text: string }>;
  finals: Array<{ at: number; text: string }>;
  /** Every value the Settings search box took, from its input events. */
  values: string[];
}

interface DictationTapWindow {
  __dictationTap: DictationTap;
  electronAPI: { dictation: { __cancelCalls: string[] } };
}

/**
 * Slow the recorded utterance's clock to `rate` and tap what the seed pushes, before any script runs.
 *
 * The box alone cannot tell a replay that was ended from one that kept running: useDictation drops
 * its onPartial and onFinal subscriptions on a release or a cancel, so a timer the seed failed to
 * clear would emit to nobody and the box would never change. The tap sits in the mock's own listener
 * lists, which the mock appends its subscribers to rather than replacing (the idiom of
 * __mockDataListeners), so it hears every push whoever is subscribed.
 */
async function tapDictation(page: Page, rate: number): Promise<void> {
  await page.addInitScript((divisor) => {
    const holder = window as unknown as {
      __demoChoreographyRate: number;
      __dictationTap: DictationTap;
      __mockDictationPartialListeners: Array<(dictationSessionId: string, text: string) => void>;
      __mockDictationFinalListeners: Array<(dictationSessionId: string, text: string) => void>;
    };
    holder.__demoChoreographyRate = divisor;
    const tap: DictationTap = { partials: [], finals: [], values: [] };
    holder.__dictationTap = tap;
    holder.__mockDictationPartialListeners = [(_dictationSessionId, text) => { tap.partials.push({ at: performance.now(), text }); }];
    holder.__mockDictationFinalListeners = [(_dictationSessionId, text) => { tap.finals.push({ at: performance.now(), text }); }];
    document.addEventListener('input', (event) => {
      const field = event.target;
      if (field instanceof HTMLInputElement && field.getAttribute('data-testid') === 'settings-search') tap.values.push(field.value);
    }, true);
  }, rate);
}

const readDictationTap = (page: Page): Promise<DictationTap> => page.evaluate(() => (window as unknown as DictationTapWindow).__dictationTap);

/**
 * Wait until the page's clock is `afterMs` past `since` (a `performance.now()` reading). This is
 * the fixed window a "never happens" check needs, since nothing can be polled for non-occurrence,
 * but read off the page's own clock so a slow runner cannot cut it short.
 */
function pageClockPast(page: Page, since: number, afterMs: number): Promise<unknown> {
  return page.waitForFunction((deadline) => performance.now() >= deadline, since + afterMs, { polling: 100 });
}

test('letting go after the first partial commits what the live model had heard, never the refined final', async ({ page }) => {
  // stop() answers the partial heard so far when the key goes up before the last one, and the
  // refinement only after it. The gap between the two partials is 560 ms at the recording's pace
  // and 2.24 s at a quarter of it, which clears the 250 ms release buffer (stop() runs that long
  // after the release, with the clock still live) and the poll's latency.
  test.setTimeout(60_000);
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  const rate = 0.25;
  const [heard, notYetHeard] = DEMO_DICTATION_RECORDING.partials;
  await tapDictation(page, rate);
  await gotoScene(page, { view: 'dictation-field', embed: '1' });
  const searchInput = page.locator('[data-testid="settings-search"]');
  // 50 ms steps, not toHaveValue's backoff, which is at one second by the time the first partial
  // lands and would spend the gap before the key went up.
  await expect.poll(() => searchInput.inputValue(), { intervals: [50], timeout: 20_000 }).toBe(heard.text);
  await releasePushToTalk(page);
  await expect(page.locator('[data-testid="dictation-live-chip"]')).toHaveCount(0, { timeout: 5000 });
  await expect(searchInput).toHaveValue(heard.text);
  // Past the moment the second partial would have been heard, and a margin on top.
  const afterFirst = (await readDictationTap(page)).partials[0];
  expect(afterFirst, 'the first partial was pushed').toBeDefined();
  await pageClockPast(page, afterFirst.at, (notYetHeard.t - heard.t) / rate + 500);
  const tap = await readDictationTap(page);
  expect(tap.partials.map((partial) => partial.text), 'the replay ended with the key: no partial after the release').toEqual([heard.text]);
  expect(tap.finals.map((final) => final.text), 'main commits the partial heard so far, not the refinement').toEqual([heard.text]);
  expect(tap.values, 'the box never took a later partial or the final').not.toContain(notYetHeard.text);
  expect(tap.values).not.toContain(DEMO_DICTATION_RECORDING.final.text);
  await expect(searchInput).toHaveValue(heard.text);
  await expect(page.locator('[data-testid="settings-panel"]')).toBeVisible();
  expect(getUnexpectedErrors()).toEqual([]);
});

test('letting go before the first partial commits nothing, and the replay ends with the key', async ({ page }) => {
  // The first partial is 2.4 s after the frame reveals at half the recording's pace, which the
  // release beats by a wide margin; the poll then runs past the last partial's time.
  test.setTimeout(60_000);
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  const rate = 0.5;
  const partials = DEMO_DICTATION_RECORDING.partials;
  const lastPartial = partials[partials.length - 1];
  await tapDictation(page, rate);
  await gotoScene(page, { view: 'dictation-field', embed: '1' });
  const searchInput = page.locator('[data-testid="settings-search"]');
  const releasedAt = await page.evaluate(() => performance.now());
  await expect(searchInput).toHaveValue('');
  await releasePushToTalk(page);
  await expect(page.locator('[data-testid="dictation-live-chip"]')).toHaveCount(0, { timeout: 5000 });
  // The clock started at the reveal, which was no later than the release.
  await pageClockPast(page, releasedAt, lastPartial.t / rate + 500);
  const tap = await readDictationTap(page);
  expect(tap.partials, 'nothing is heard once the key is up').toEqual([]);
  expect(tap.finals.map((final) => final.text), 'a release before any partial commits nothing').toEqual(['']);
  expect(tap.values.filter((value) => value !== ''), 'the box took no text').toEqual([]);
  await expect(searchInput).toHaveValue('');
  expect(getUnexpectedErrors()).toEqual([]);
});

test('Clear on the live chip cancels the dictation: the typed text goes and the replay ends', async ({ page }) => {
  // The chip's Clear control is the one visitor path to dictation.cancel (useDictation's
  // clearDictation erases the live text, then cancels). The replay must end with it: a later
  // partial emitted to nobody is the only trace a still-running clock leaves.
  test.setTimeout(60_000);
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  const rate = 0.25;
  const [heard, notYetHeard] = DEMO_DICTATION_RECORDING.partials;
  await tapDictation(page, rate);
  await gotoScene(page, { view: 'dictation-field', embed: '1' });
  const searchInput = page.locator('[data-testid="settings-search"]');
  await expect.poll(() => searchInput.inputValue(), { intervals: [50], timeout: 20_000 }).toBe(heard.text);
  await page.locator('[data-testid="dictation-live-clear"]').click();
  await expect(page.locator('[data-testid="dictation-live-chip"]')).toHaveCount(0, { timeout: 5000 });
  await expect(searchInput).toHaveValue('');
  await expect.poll(() => page.evaluate(() => (window as unknown as DictationTapWindow).electronAPI.dictation.__cancelCalls.length)).toBe(1);
  const afterFirst = (await readDictationTap(page)).partials[0];
  expect(afterFirst, 'the first partial was pushed').toBeDefined();
  await pageClockPast(page, afterFirst.at, (notYetHeard.t - heard.t) / rate + 500);
  const tap = await readDictationTap(page);
  expect(tap.partials.map((partial) => partial.text), 'the replay ended with the cancel: no partial after it').toEqual([heard.text]);
  // The seed answers stop() with a final push, so none means Clear aborted the utterance rather than finishing it.
  expect(tap.finals, 'a cancel commits nothing').toEqual([]);
  expect(tap.values, 'the box never took a later partial or the final').not.toContain(notYetHeard.text);
  expect(tap.values).not.toContain(DEMO_DICTATION_RECORDING.final.text);
  await expect(searchInput).toHaveValue('');
  await expect(page.locator('[data-testid="settings-panel"]')).toBeVisible();
  expect(getUnexpectedErrors()).toEqual([]);
});
