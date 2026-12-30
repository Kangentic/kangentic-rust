/**
 * Every scene of the registry boots to its ready element with a clean console.
 */
import { expect } from '@playwright/test';
import { SCENES } from '../captures/scenes';
import { waitForSettled } from '../captures/helpers/scene-page';
import { test, collectUnexpectedErrors, gotoScene, sweptNodes, SCENE_MARKERS } from './demo-frame';

// The site frame's size, which every terminal recording was made for (demo/README.md,
// geometry): the window geometry in the scenes and the state blobs below is fractional, so this
// is what gives a default-rect window its recorded 154 by 37 grid (a fitted floating window takes
// its recording's grid at any display scale), and it is wide enough for the Changes panel's file
// tree and split diff to lay out side by side.
test.use({ viewport: { width: 1600, height: 1000 } });

/** Every scene boots by name: a held gesture is its choreography's pose, which boot.js plays in the still. */
const BOOTABLE_SCENES = Object.values(SCENES);

test('every deep marker names a scene the build can boot', () => {
  // A marker for a renamed or retired scene would otherwise sit here asserting nothing.
  const bootableNames = new Set(BOOTABLE_SCENES.map((scene) => scene.name));
  for (const name of Object.keys(SCENE_MARKERS)) expect(bootableNames.has(name), `SCENE_MARKERS.${name}`).toBe(true);
});

for (const scene of BOOTABLE_SCENES) {
  test(`view=${scene.name} boots to its ready element with a clean console`, async ({ page }) => {
    const getUnexpectedErrors = collectUnexpectedErrors(page);
    await gotoScene(page, { view: scene.name, embed: '1', still: '1' });
    await expect(page.locator('html')).toHaveAttribute('data-demo-scene', scene.name);
    // boot.js waited for this before it revealed; asserting it VISIBLE is the half boot.js cannot
    // see, since it polls for existence and a mounted-but-hidden element would pass it.
    await expect(page.locator(scene.ready).first()).toBeVisible();
    // A field-focusing step swaps the boot veil from `visibility: hidden` to `opacity: 0` plus
    // `pointer-events: none` on the body (clickTarget), and unveil() then clears all three inline
    // styles on both its success and error paths. toBeVisible() above ignores opacity and
    // pointer-events entirely, so a regression that left the body at opacity: 0 (the veil never
    // lifted) would still pass it; this reads the inline styles boot.js itself sets and clears.
    const veilStyles = await page.evaluate(() => {
      const { visibility, opacity, pointerEvents } = document.body.style;
      return { visibility, opacity, pointerEvents };
    });
    expect(veilStyles, `${scene.name} left the boot veil on the body`).toEqual({ visibility: '', opacity: '', pointerEvents: '' });
    // The rig's own wait (helpers/scene-page.ts), so a scene the posters shoot after its motion
    // settles boots to that settled frame here first, on the same headless shell CI runs.
    if (scene.settle) await waitForSettled(page, scene.settle);
    const deepMarker = SCENE_MARKERS[scene.name];
    if (deepMarker) await deepMarker(page);
    if (scene.focus) {
      // A focus the site crops to must be a real region: not a missing element (the ready
      // message would carry null), not a zero box, and not the whole frame (the Quick Find
      // scenes once named the palette's full-frame backdrop, which crops to nothing). The rect is
      // the box around every element the selector names, which is how boot.js measures it.
      const focusRect = await page.evaluate((selector) => {
        const elements = Array.from(document.querySelectorAll(selector));
        if (elements.length === 0) return null;
        const boxes = elements.map((element) => element.getBoundingClientRect());
        const left = Math.min(...boxes.map((box) => box.left));
        const top = Math.min(...boxes.map((box) => box.top));
        const right = Math.max(...boxes.map((box) => box.right));
        const bottom = Math.max(...boxes.map((box) => box.bottom));
        return { w: (right - left) / window.innerWidth, h: (bottom - top) / window.innerHeight, count: elements.length };
      }, scene.focus);
      expect(focusRect, `${scene.name}.focus (${scene.focus}) matches no element`).not.toBeNull();
      // Each selector in the list names exactly one element. A single selector that began matching
      // a second element would widen that figure's crop to take both in without failing anything.
      const selectorCount = scene.focus.split(',').length;
      expect(focusRect?.count, `${scene.name}.focus should name ${selectorCount} element(s)`).toBe(selectorCount);
      const focusArea = (focusRect?.w ?? 0) * (focusRect?.h ?? 0);
      expect(focusArea, `${scene.name}.focus is an empty box`).toBeGreaterThan(0);
      expect(focusArea, `${scene.name}.focus is the whole frame`).toBeLessThan(0.95);
    }
    expect(await sweptNodes(page), `${scene.name}: the extension sweep hid part of the app`).toEqual([]);
    expect(getUnexpectedErrors()).toEqual([]);
  });
}
