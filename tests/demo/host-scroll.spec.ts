/**
 * No frame scrolls the page that hosts it. These need the full Chromium, whose headless shell stops a scroll at a fixed box.
 */
import { expect, chromium, type Browser, type Page } from '@playwright/test';
import { SCENES, playsCycle, type SceneDefinition } from '../captures/scenes';
import { test, collectUnexpectedErrors, hostStartY, hostFrame, demoContentFrame, CHOREOGRAPHY_TEST_RATE, CHOREOGRAPHED_SCENES, setChoreographyRate } from './demo-frame';

// The site frame's size, which every terminal recording was made for (demo/README.md,
// geometry): the window geometry in the scenes and the state blobs below is fractional, so this
// is what gives a default-rect window its recorded 154 by 37 grid (a fitted floating window takes
// its recording's grid at any display scale), and it is wide enough for the Changes panel's file
// tree and split diff to lay out side by side.
test.use({ viewport: { width: 1600, height: 1000 } });

type HostScrollProof = 'a scroll in the frame' | 'the canvas focused';

/** What a cycle did inside a frame hosted half on screen, counted by an init script in the frame. */
interface FrameActivity { scrolls: number; canvasFocused: boolean }

/** The globals the half-on-screen host page and its frame's init script set. */
interface HostScrollGlobal {
  __hostStart?: { x: number; y: number };
  __hostMoves?: string[];
  __frameActivity?: FrameActivity;
}

/**
 * The cycles that once scrolled the page embedding the frame, each with what proves the cycle did
 * its part, so a pass is never a cycle that did nothing. A `scroll` step ran `scrollIntoView`,
 * which scrolls every box above the element and, in an embedded frame, carries on into the
 * embedding page: kangentic.com's landing page moved under its reader with no input. The Knowledge
 * Graph's canvas focused itself on a press without `preventScroll`, which jumped the page 464 px;
 * the graph's project scenes play the same orbit, so one of them stands for the rest.
 */
const HOST_SCROLL_CASES: Array<{ scene: (typeof CHOREOGRAPHED_SCENES)[number]['scene']; proof: HostScrollProof }> = [
  ...CHOREOGRAPHED_SCENES
    .filter((entry) => entry.cycles && (entry.scene.choreography ?? []).some((step) => 'scroll' in step))
    .map((entry) => ({ scene: entry.scene, proof: 'a scroll in the frame' as const })),
  { scene: SCENES['knowledge-graph'], proof: 'the canvas focused' },
];

test('the registry carries the cycles that once scrolled the host page', () => {
  // Vacuity guard: the loop below would pass on a list with no scroll step in it.
  expect(HOST_SCROLL_CASES.some((entry) => entry.proof === 'a scroll in the frame')).toBe(true);
  expect(playsCycle(SCENES['knowledge-graph'].choreography), 'the Knowledge Graph scene stopped playing a cycle').toBe(true);
});

test.describe('a frame hosted half on screen in a taller page', () => {
  // Playwright's bundled Chromium in new headless mode, not the tier's headless shell. Measured on
  // 2026-10-20: the shell (153 and 147) stops a scroll at a `position: fixed` box, while new
  // headless 153, Electron 44 and Firefox carry it on into the embedding page. The Board Manager,
  // the settings panel and the graph are fixed boxes, so on the shell their cases passed against
  // the bug. Launched here because `test.use` refuses a channel inside a describe.
  let fullChromium: Browser;
  test.beforeAll(async () => {
    fullChromium = await chromium.launch({ channel: 'chromium', headless: true });
  });
  test.afterAll(async () => {
    await fullChromium?.close();
  });

  for (const { scene, proof } of HOST_SCROLL_CASES) {
    test(`view=${scene.name} under loop=1 never scrolls the page that embeds it`, async () => {
      test.setTimeout(90_000);
      const context = await fullChromium.newContext({ viewport: { width: 1600, height: 1000 } });
      try {
        await expectHostNeverScrolls(await context.newPage(), scene.name, proof);
      } finally {
        await context.close();
      }
    });
  }

  test('a boot click on a text field the viewport hides leaves the embedding page where it was', async () => {
    const context = await fullChromium.newContext({ viewport: { width: 1600, height: 1000 } });
    try {
      await expectBootFocusLeavesHostAlone(await context.newPage(), SCENES['dictation-field']);
    } finally {
      await context.close();
    }
  });
});

/** The text field dictation-field's last boot click lands on: the Settings search box. */
const BOOT_CLICKED_FIELD = '[data-testid="settings-search"]';

/** What the frame's init script saw the boot's click do to the field: how many times it took focus. */
interface FieldFocusActivity { focusins: number }

/** The global the frame's init script sets for the boot click's field. */
interface FieldFocusGlobal {
  __fieldFocus?: FieldFocusActivity;
}

/**
 * Boot a still of a scene whose boot clicks a text field, hosted with the half of the frame that
 * does NOT hold the field on screen, and fail on any position the host page takes. The boot's
 * click focuses the field the way a visitor's pointer would, and `focus()` alone scrolls the field
 * into view through every box above it and on into the embedding page; the cycles above all
 * start with the field's half on screen, where that scroll has nowhere to go. A still runs the
 * boot clicks and holds the scene's pose without a timer or a recording, so nothing after the
 * reveal can move the host: whatever moved it is the boot.
 */
async function expectBootFocusLeavesHostAlone(page: Page, scene: SceneDefinition): Promise<void> {
  // Vacuity guard: the test means nothing for a scene that stopped clicking the field.
  expect(
    (scene.steps ?? []).some((step) => 'click' in step && step.click === BOOT_CLICKED_FIELD),
    `${scene.name} no longer clicks ${BOOT_CLICKED_FIELD} at boot`,
  ).toBe(true);
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  // Init scripts run in the host page too, whose own focus is not the frame's.
  await page.addInitScript((fieldSelector) => {
    if (window.top === window) return;
    const activity: FieldFocusActivity = { focusins: 0 };
    (window as FieldFocusGlobal).__fieldFocus = activity;
    document.addEventListener('focusin', (event) => {
      if (event.target instanceof Element && event.target.matches(fieldSelector)) activity.focusins += 1;
    });
  }, BOOT_CLICKED_FIELD);
  await hostFrame(page, scene.name, { halfOnScreen: 'bottom' });
  const start = await page.evaluate(() => (window as HostScrollGlobal).__hostStart ?? null);
  expect(start?.y, 'the host page opened scrolled to the bottom half of the frame').toBe(hostStartY('bottom'));
  // Only calls that never scroll the host while it records: a locator action would.
  const hostMoves = await page.evaluate(() => (window as HostScrollGlobal).__hostMoves ?? null);
  expect(hostMoves?.slice(0, 5), `${scene.name} scrolled the page that embeds it`).toEqual([]);
  // The field must sit wholly above the viewport's top edge, or the click had nothing to scroll to.
  const frame = await demoContentFrame(page);
  const fieldBottomInFrame = await frame.evaluate((fieldSelector) => document.querySelector(fieldSelector)?.getBoundingClientRect().bottom ?? null, BOOT_CLICKED_FIELD);
  const frameTopInHost = await page.evaluate(() => document.getElementById('demo')?.offsetTop ?? null);
  if (fieldBottomInFrame === null || frameTopInHost === null) throw new Error(`${BOOT_CLICKED_FIELD} or the host's #demo iframe is missing`);
  expect(frameTopInHost + fieldBottomInFrame, 'the clicked field is off screen in the host').toBeLessThan(hostStartY('bottom'));
  // The boot did its part: the field holds focus, and took it as an event.
  const focus = await frame.evaluate((fieldSelector) => ({
    activeIsField: document.activeElement?.matches(fieldSelector) ?? false,
    activity: (window as FieldFocusGlobal).__fieldFocus ?? null,
  }), BOOT_CLICKED_FIELD);
  if (!focus.activity) throw new Error('the frame never ran its init script');
  expect(focus.activeIsField, 'the boot click left focus on the field').toBe(true);
  expect(focus.activity.focusins, 'the field never took focus').toBeGreaterThan(0);
  expect(getUnexpectedErrors()).toEqual([]);
}

/** Play one cycle of a scene hosted half on screen, and fail on any position the host page takes. */
async function expectHostNeverScrolls(page: Page, sceneName: string, proof: HostScrollProof): Promise<void> {
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await setChoreographyRate(page, CHOREOGRAPHY_TEST_RATE);
  // Init scripts run in the host page too, whose own scroll and focus are not the frame's.
  await page.addInitScript(() => {
    if (window.top === window) return;
    const activity: FrameActivity = { scrolls: 0, canvasFocused: false };
    (window as HostScrollGlobal).__frameActivity = activity;
    // A terminal's viewport scrolls as its replay plays, whatever the cycle does.
    document.addEventListener('scroll', (event) => {
      if (event.target instanceof Element && !event.target.closest('.xterm')) activity.scrolls += 1;
    }, true);
    document.addEventListener('focusin', (event) => {
      if (event.target instanceof Element && event.target.matches('[data-testid="knowledge-graph-canvas"] canvas')) activity.canvasFocused = true;
    });
  });
  await hostFrame(page, sceneName, { params: { loop: '1' }, halfOnScreen: 'top' });
  const start = await page.evaluate(() => (window as HostScrollGlobal).__hostStart ?? null);
  expect(start?.y, 'the host page opened scrolled to the frame').toBe(hostStartY('top'));
  // Only calls that never scroll the host while it records: a locator action would.
  const root = page.frameLocator('#demo').locator('html');
  await expect(root).toHaveAttribute('data-demo-cycles', '1', { timeout: 60_000 });
  await expect(root).not.toHaveAttribute('data-demo-choreography', 'stopped');
  const hostMoves = await page.evaluate(() => (window as HostScrollGlobal).__hostMoves ?? null);
  expect(hostMoves?.slice(0, 5), `${sceneName} scrolled the page that embeds it`).toEqual([]);
  const activity = await (await demoContentFrame(page)).evaluate(() => (window as HostScrollGlobal).__frameActivity ?? null);
  if (!activity) throw new Error('the frame never ran its init script');
  if (proof === 'a scroll in the frame') expect(activity.scrolls, 'the cycle scrolled nothing in the frame').toBeGreaterThan(0);
  else expect(activity.canvasFocused, 'the cycle never pressed the canvas').toBe(true);
  expect(getUnexpectedErrors()).toEqual([]);
}
