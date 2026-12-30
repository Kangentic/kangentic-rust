/**
 * Under loop=1 a scene plays its cycle back to rest, and a visitor's own input stops it.
 */
import { expect } from '@playwright/test';
import { test, collectUnexpectedErrors, gotoScene, sweptNodes, CHOREOGRAPHY_TEST_RATE, firstCycleTimeoutMs, CHOREOGRAPHED_SCENES, setChoreographyRate } from './demo-frame';

// The site frame's size, which every terminal recording was made for (demo/README.md,
// geometry): the window geometry in the scenes and the state blobs below is fractional, so this
// is what gives a default-rect window its recorded 154 by 37 grid (a fitted floating window takes
// its recording's grid at any display scale), and it is wide enough for the Changes panel's file
// tree and split diff to lay out side by side.
test.use({ viewport: { width: 1600, height: 1000 } });

test('the registry carries choreographies to play', () => {
  // Vacuity guard: the loop below would pass on an empty list. Every pose scene now plays on past
  // its pose, so the hold branch below waits for a scene that ends on one.
  expect(CHOREOGRAPHED_SCENES.filter((entry) => entry.cycles).length).toBeGreaterThan(0);
  expect(CHOREOGRAPHED_SCENES.some((entry) => (entry.scene.choreography ?? []).some((step) => 'pose' in step))).toBe(true);
});

/**
 * Whether a scene's cycle ends on a held drag (card-drag, window-dock): the pose follows a held
 * drag, and the cycle runs the steps after the pose and then the ones before it, so the last
 * thing it does is carry the drag to the pose and keep the button down.
 */
function endsOnHeldDrag(scene: (typeof CHOREOGRAPHED_SCENES)[number]['scene']): boolean {
  const steps = scene.choreography ?? [];
  const poseIndex = steps.findIndex((step) => 'pose' in step);
  const last = poseIndex > 0 ? steps[poseIndex - 1] : undefined;
  return last !== undefined && 'drag' in last && last.drag.hold === true;
}

for (const { scene, cycles } of CHOREOGRAPHED_SCENES) {
  test(`view=${scene.name} under loop=1 ${cycles ? 'plays a cycle back to rest' : 'holds its pose'} with a clean console`, async ({ page }) => {
    test.setTimeout(firstCycleTimeoutMs(scene) + 30_000);
    const getUnexpectedErrors = collectUnexpectedErrors(page);
    await setChoreographyRate(page, CHOREOGRAPHY_TEST_RATE);
    const readAtCycleEnd = cycles && endsOnHeldDrag(scene);
    if (readAtCycleEnd) {
      // A cycle that ends on a held drag goes straight on to its drop with no rest between, and the
      // drop hides what `ready` names (the snap preview is display:none a few milliseconds later,
      // and shows again only when the next cycle carries the drag back to the edge). So `ready` is
      // read where the cycle ends: the observer's callback runs in the task that flips the root to
      // rest with one cycle done, before the drop's timer. Read after the test's own round trips it
      // raced that drop, and passed only by catching the next cycle's re-arm inside the timeout.
      await page.addInitScript((readySelector) => {
        const holder = window as unknown as { __readyAtCycleEnd?: boolean };
        // Observed on the document, not its root: an init script runs before the root element exists.
        new MutationObserver(() => {
          const root = document.documentElement;
          if (holder.__readyAtCycleEnd !== undefined) return;
          if (root.getAttribute('data-demo-choreography') !== 'rest' || root.getAttribute('data-demo-cycles') !== '1') return;
          const element = document.querySelector(readySelector);
          const rect = element?.getBoundingClientRect();
          holder.__readyAtCycleEnd = element !== null && element !== undefined && rect !== undefined
            && rect.width > 0 && rect.height > 0 && getComputedStyle(element).visibility !== 'hidden';
        }).observe(document, { subtree: true, attributes: true, attributeFilter: ['data-demo-choreography'] });
      }, scene.ready);
    }
    await gotoScene(page, { view: scene.name, embed: '1', loop: '1' });
    const root = page.locator('html');
    if (cycles) {
      // A cycle that ends anywhere but rest logs an error and stops, which the console check catches.
      await expect(root).toHaveAttribute('data-demo-choreography', 'playing', { timeout: 15_000 });
      await expect(root).toHaveAttribute('data-demo-cycles', '1', { timeout: firstCycleTimeoutMs(scene) });
      expect(getUnexpectedErrors(), 'the player says here why it stopped').toEqual([]);
      await expect(root).not.toHaveAttribute('data-demo-choreography', 'stopped');
    } else {
      await expect(root).toHaveAttribute('data-demo-choreography', 'rest', { timeout: 15_000 });
      await expect(page.locator('[data-demo-cursor]'), 'a held pose draws no pointer').toHaveCount(0);
    }
    if (readAtCycleEnd) {
      const readyAtCycleEnd = await page.evaluate(() => (window as unknown as { __readyAtCycleEnd?: boolean }).__readyAtCycleEnd);
      expect(readyAtCycleEnd, `${scene.ready} is showing where the first cycle ends`).toBe(true);
    } else {
      await expect(page.locator(scene.ready).first()).toBeVisible();
    }
    expect(await sweptNodes(page), `${scene.name}: the extension sweep hid part of the app during a cycle`).toEqual([]);
    expect(getUnexpectedErrors()).toEqual([]);
  });
}

test('a visitor\'s own click stops the choreography and takes the pointer away', async ({ page }) => {
  test.setTimeout(60_000);
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await setChoreographyRate(page, CHOREOGRAPHY_TEST_RATE);
  await gotoScene(page, { view: 'column-automation-edit', embed: '1', loop: '1' });
  const root = page.locator('html');
  await expect(root).toHaveAttribute('data-demo-choreography', 'playing', { timeout: 15_000 });
  await expect(page.locator('[data-demo-cursor]')).toHaveCount(1);
  // The dialog's own title: a real click there changes nothing in the form.
  await page.locator('[data-testid="edit-automation-dialog"] h3').first().click();
  await expect(root).toHaveAttribute('data-demo-choreography', 'stopped');
  await expect(page.locator('[data-demo-cursor]')).toHaveCount(0);
  await expect(page.locator('[data-demo-hover]'), 'no element is left marked as hovered').toHaveCount(0);
  const cycles = await root.getAttribute('data-demo-cycles');
  // Well past a cycle at this pacing: nothing plays again.
  await page.waitForTimeout(4_000);
  await expect(root).toHaveAttribute('data-demo-cycles', cycles ?? '0');
  expect(getUnexpectedErrors()).toEqual([]);
});

test('a visitor\'s click after the frame is ready but before the player has loaded stops the loop before it starts', async ({ page }) => {
  // boot.js marks the frame ready and only then fetches the choreography chunk, which is what
  // listens for a visitor. Input in that gap used to be missed: the loop started anyway, on the
  // state the visitor had just changed. The chunk is held at the network so the gap is as wide
  // as the test needs, and the click lands inside it.
  test.setTimeout(60_000);
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await setChoreographyRate(page, CHOREOGRAPHY_TEST_RATE);
  const heldRequests: string[] = [];
  let releasePlayer: () => void = () => undefined;
  const playerReleased = new Promise<void>((resolve) => { releasePlayer = resolve; });
  await page.route(/\/assets\/choreography-[^/?]+\.js(\?.*)?$/, async (route) => {
    heldRequests.push(route.request().url());
    await playerReleased;
    await route.continue();
  });
  try {
    await gotoScene(page, { view: 'column-automation-edit', embed: '1', loop: '1' });
    const root = page.locator('html');
    // The vacuity guard: without these two the click would meet a player that is already
    // listening, which stops the loop by its own path and passes the assertions below untested.
    await expect.poll(() => heldRequests.length, { message: 'the player chunk was requested and is being held' }).toBeGreaterThan(0);
    await expect(root, 'no player exists yet, so nothing is listening for a visitor').not.toHaveAttribute('data-demo-choreography');
    // The dialog's own title: a real click there changes nothing in the form.
    const title = await page.locator('[data-testid="edit-automation-dialog"] h3').first().boundingBox();
    expect(title).not.toBeNull();
    await page.mouse.click((title?.x ?? 0) + 8, (title?.y ?? 0) + 4);
    await expect(root, 'the held chunk is still not loaded after the click').not.toHaveAttribute('data-demo-choreography');
    releasePlayer();
    await expect(root).toHaveAttribute('data-demo-choreography', 'stopped');
    await expect(root).toHaveAttribute('data-demo-cycles', '0');
    await expect(page.locator('[data-demo-cursor]')).toHaveCount(0);
    // Intentional fixed wait: nothing can be polled for "never starts". Well past the opening
    // rest at this pacing (2.5 s over 8), where a loop that had started would be drawing its pointer.
    await page.waitForTimeout(3_000);
    await expect(root).toHaveAttribute('data-demo-choreography', 'stopped');
    await expect(root).toHaveAttribute('data-demo-cycles', '0');
    await expect(page.locator('[data-demo-cursor]')).toHaveCount(0);
    expect(getUnexpectedErrors()).toEqual([]);
  } finally {
    releasePlayer();
  }
});

test('a visitor\'s press mid-travel ends the step in flight: the choreography presses nothing after it', async ({ page }) => {
  // At a quarter of the pacing a travel lasts over two seconds, so a press as the cycle starts
  // lands while the pointer is still on its way to its first target. That step used to go on to
  // its click once the travel gave up, onto whatever the pointer had reached.
  test.setTimeout(60_000);
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await page.addInitScript(() => {
    (window as { __demoChoreographyRate?: number }).__demoChoreographyRate = 0.25;
    const seen: Array<{ type: string; trusted: boolean }> = [];
    (window as unknown as { __pointerLog: typeof seen }).__pointerLog = seen;
    for (const type of ['pointerdown', 'mousedown', 'pointerup', 'click']) {
      window.addEventListener(type, (event) => seen.push({ type, trusted: event.isTrusted }), { capture: true });
    }
  });
  await gotoScene(page, { view: 'column-automation-edit', embed: '1', loop: '1' });
  const root = page.locator('html');
  await expect(root).toHaveAttribute('data-demo-choreography', 'playing', { timeout: 30_000 });
  // The dialog's own title: a real press there changes nothing in the form.
  const title = await page.locator('[data-testid="edit-automation-dialog"] h3').first().boundingBox();
  expect(title).not.toBeNull();
  await page.mouse.click((title?.x ?? 0) + 8, (title?.y ?? 0) + 4);
  await expect(root).toHaveAttribute('data-demo-choreography', 'stopped');
  // Long enough for the press and the 360 ms hold this pacing gives it to have gone out.
  await page.waitForTimeout(1_500);
  const log = await page.evaluate(() => (window as unknown as { __pointerLog: Array<{ type: string; trusted: boolean }> }).__pointerLog);
  const visitorPress = log.findIndex((entry) => entry.trusted && entry.type === 'pointerdown');
  expect(visitorPress, 'the visitor\'s press was seen').toBeGreaterThan(-1);
  // Letting go of a press the choreography was holding is a release (pointerup, click), which a
  // takeover sends on purpose; a new press is the step going on without it.
  const syntheticPresses = log.slice(visitorPress).filter((entry) => !entry.trusted && (entry.type === 'pointerdown' || entry.type === 'mousedown'));
  expect(syntheticPresses, 'no synthetic press after the visitor took over').toEqual([]);
  expect(getUnexpectedErrors()).toEqual([]);
});

test('a visitor who prefers reduced motion gets the rest, held, and no pointer', async ({ page }) => {
  // WCAG 2.2.2: motion that starts by itself needs a way to stop it, and the system setting is the
  // one a frame can read before anything moves.
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await setChoreographyRate(page, CHOREOGRAPHY_TEST_RATE);
  await gotoScene(page, { view: 'column-automation-edit', embed: '1', loop: '1' });
  const root = page.locator('html');
  await expect(root).toHaveAttribute('data-demo-choreography', 'rest', { timeout: 15_000 });
  // Well past the opening rest at this pacing, where a cycle would have started.
  await page.waitForTimeout(3_000);
  await expect(root).toHaveAttribute('data-demo-choreography', 'rest');
  await expect(root).toHaveAttribute('data-demo-cycles', '0');
  await expect(page.locator('[data-demo-cursor]')).toHaveCount(0);
  expect(getUnexpectedErrors()).toEqual([]);
});

test('a visitor\'s own click lets go of a held pose', async ({ page }) => {
  // card-drag holds its card over Executing; a real press ends the gesture where it stands, as a
  // released mouse would, so the frame is the visitor's from then on.
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await gotoScene(page, { view: 'card-drag', embed: '1', loop: '1' });
  const root = page.locator('html');
  await expect(root).toHaveAttribute('data-demo-choreography', 'rest', { timeout: 15_000 });
  await expect(page.locator('.drag-overlay')).toBeVisible();
  // Empty lane space below To Do's cards, where a press does nothing of its own.
  const lane = await page.locator('[data-swimlane-name="To Do"]').boundingBox();
  if (!lane) throw new Error('To Do has no box');
  await page.mouse.click(lane.x + lane.width / 2, lane.y + lane.height - 24);
  await expect(root).toHaveAttribute('data-demo-choreography', 'stopped');
  await expect(page.locator('.drag-overlay')).toHaveCount(0);
  expect(getUnexpectedErrors()).toEqual([]);
});

// A held pose in a frame that does not loop (the site's take-control dialog never passes loop=1,
// and a reader who prefers reduced motion gets still=1) must still let go on a real press, or the
// visitor is left with a card stuck mid-drag or a window stuck over the dock edge.
const HELD_POSES = [
  { scene: 'card-drag', held: '.drag-overlay' },
  { scene: 'window-dock', held: '[data-testid="snap-preview"]' },
];

for (const { scene, held } of HELD_POSES) {
  for (const mode of [{}, { still: '1' }] as Array<Record<string, string>>) {
    test(`view=${scene} ${mode.still ? 'as a still' : 'live without loop=1'} lets go of its pose on a visitor's own click`, async ({ page }) => {
      const getUnexpectedErrors = collectUnexpectedErrors(page);
      await gotoScene(page, { view: scene, embed: '1', ...mode });
      await expect(page.locator(held)).toBeVisible();
      // The title bar's app name: a real press there does nothing of its own.
      await page.mouse.click(60, 20);
      await expect(page.locator('html')).toHaveAttribute('data-demo-choreography', 'stopped');
      // Hidden, not gone: the drag overlay unmounts, and the dock preview stays mounted with
      // `display: none` (snap-preview-controller.ts).
      await expect(page.locator(held)).toBeHidden();
      await expect(page.locator('[data-demo-hover]'), 'no element is left marked as hovered').toHaveCount(0);
      expect(getUnexpectedErrors()).toEqual([]);
    });
  }
}

/** One flip of `data-demo-choreography` to `rest` or `playing`, with what the page showed at that moment. */
interface StateFlip { state: string; cycles: string; cursor: string; overlay: boolean; at: number }

/** The scenes that end a cycle holding a drag, and one that ends it at rest with the button up. */
const CYCLE_END_SCENES = [
  { scene: 'card-drag', holding: true },
  { scene: 'window-dock', holding: true },
  { scene: 'column-automation-edit', holding: false },
];

for (const { scene, holding } of CYCLE_END_SCENES) {
  test(`view=${scene} ${holding ? 'ends a cycle with the pointer still drawn and goes straight to its drop' : 'ends a cycle with the pointer gone and rests before the next'}`, async ({ page }) => {
    // A cycle that ends on a held drag is a hand mid-gesture: the pointer stays on the page and the
    // drop follows a beat later, where a cycle at rest takes the pointer away for the long pause.
    // At the test pacing that pause is 3.5 s over 8.
    test.setTimeout(90_000);
    const restBetweenCyclesMs = 3500 / CHOREOGRAPHY_TEST_RATE;
    const getUnexpectedErrors = collectUnexpectedErrors(page);
    await page.addInitScript((rate) => {
      (window as { __demoChoreographyRate?: number }).__demoChoreographyRate = rate;
      const flips: StateFlip[] = [];
      (window as unknown as { __stateFlips: StateFlip[] }).__stateFlips = flips;
      new MutationObserver((records) => {
        for (const record of records) {
          if (record.attributeName !== 'data-demo-choreography') continue;
          const root = document.documentElement;
          const cursor = document.querySelector<HTMLElement>('[data-demo-cursor]');
          flips.push({
            state: root.getAttribute('data-demo-choreography') ?? '',
            cycles: root.getAttribute('data-demo-cycles') ?? '',
            cursor: cursor ? cursor.style.opacity : 'none',
            overlay: document.querySelector('.drag-overlay, [data-testid="snap-preview"]:not([style*="display: none"])') !== null,
            at: performance.now(),
          });
        }
      // Observed on the document, not its root: an init script runs before the root element exists.
      }).observe(document, { subtree: true, attributes: true, attributeFilter: ['data-demo-choreography'] });
    }, CHOREOGRAPHY_TEST_RATE);
    await gotoScene(page, { view: scene, embed: '1', loop: '1' });
    const readFlips = (): Promise<StateFlip[]> => page.evaluate(() => (window as unknown as { __stateFlips: StateFlip[] }).__stateFlips);
    // The first cycle's rest, and the play that follows it.
    await expect.poll(async () => {
      const flips = await readFlips();
      const restIndex = flips.findIndex((flip) => flip.state === 'rest' && flip.cycles === '1');
      return restIndex >= 0 && flips.slice(restIndex + 1).some((flip) => flip.state === 'playing');
    }, { timeout: 60_000, message: 'a cycle ended and the next one began' }).toBe(true);
    const flips = await readFlips();
    const restIndex = flips.findIndex((flip) => flip.state === 'rest' && flip.cycles === '1');
    const rest = flips[restIndex];
    const next = flips.slice(restIndex + 1).find((flip) => flip.state === 'playing');
    if (!next) throw new Error('no play followed the first cycle');
    const gap = next.at - rest.at;
    if (holding) {
      expect(rest.cursor, 'the hand holding the drag keeps its pointer').toBe('1');
      expect(rest.overlay, 'the drag is still held at the end of the cycle').toBe(true);
      expect(gap, 'a held drag goes straight on to its drop, with no rest between').toBeLessThan(restBetweenCyclesMs / 2);
    } else {
      expect(rest.cursor, 'a cycle at rest takes the pointer away').toBe('0');
      // A timer never fires early, so the full pause (less a frame's rounding) has passed.
      expect(gap, 'a cycle at rest waits out the pause before the next').toBeGreaterThan(restBetweenCyclesMs * 0.8);
    }
    await expect(page.locator('html')).not.toHaveAttribute('data-demo-choreography', 'stopped');
    expect(getUnexpectedErrors()).toEqual([]);
  });
}

test('a still with a pose plays it without the choreography\'s pointer, and a still without one fetches no player', async ({ page }) => {
  const playerRequests: string[] = [];
  page.on('request', (request) => { if (/\/choreography-[^/]*\.js$/.test(new URL(request.url()).pathname)) playerRequests.push(request.url()); });
  await gotoScene(page, { view: 'card-drag', embed: '1', still: '1' });
  await expect(page.locator('.drag-overlay')).toBeVisible();
  await expect(page.locator('[data-demo-cursor]')).toHaveCount(0);
  await expect(page.locator('html')).not.toHaveAttribute('data-demo-choreography');
  expect(playerRequests.length, 'the pose loads the player').toBe(1);
  playerRequests.length = 0;
  await gotoScene(page, { view: 'column-automation-edit', embed: '1', still: '1' });
  expect(playerRequests, 'a still with no pose has nothing to play').toEqual([]);
});
