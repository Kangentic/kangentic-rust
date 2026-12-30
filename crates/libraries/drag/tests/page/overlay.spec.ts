/** The copy under the pointer: how big it is, what it covers, and how it goes home. */
import type { Page } from 'playwright/test';
import { test } from '../../../../../scripts/port-page/test';
import { drop, grab, heard, holdNextSlide, open, press, pull, reach, seen, settled, tell } from './steps';

/** The slide home, read before it ends: its two ends, its time, and the item that waits for it. */
const slideHome = (page: Page, id: string) => page.evaluate((item) => {
  const [slide] = document.getAnimations();
  const effect = slide?.effect as KeyframeEffect | undefined;
  return {
    slides: document.getAnimations().length,
    transforms: effect?.getKeyframes().map(({ transform }) => transform) ?? null,
    timing: effect && { duration: effect.getTiming().duration, easing: effect.getTiming().easing, fill: effect.getTiming().fill },
    opacity: document.querySelector<HTMLElement>(`[data-id="${item}"]`)?.style.opacity,
  };
}, id);

test('a copy follows the pointer and slides home', async ({ page, same }) => {
  await open(page, 'copy');
  await grab(page, 'b');
  same('held', await seen(page));
  await pull(page, 30, 62);
  same('moved', await seen(page));
  await page.mouse.up();
  await page.waitForFunction(() => document.getAnimations().length > 0);
  same('the slide', await slideHome(page, 'b'));
  await settled(page);
  same('home', [await seen(page), await heard(page)]);
});

test('a copy that is told to hide is gone at once', async ({ page, same }) => {
  await open(page, 'copy hides');
  await grab(page, 'b');
  await pull(page, 10, 62);
  await drop(page);
  same('dropped', [await seen(page), await heard(page)]);
});

test('a copy that is home already slides nowhere', async ({ page, same }) => {
  await open(page, 'stays');
  await grab(page, 'b');
  same('held', await seen(page));
  await drop(page);
  same('dropped', [await seen(page), await heard(page)]);
  await grab(page, 'b');
  await pull(page, 0, 50);
  await page.mouse.up();
  await page.waitForFunction(() => document.getAnimations().length > 0);
  same('back to its own place', await slideHome(page, 'b'));
  await settled(page);
  same('home', await seen(page));
});

for (const scene of ['two copies', 'drawing', 'item copy']) {
  test(`"${scene}" in the overlay: what the library measures of it`, async ({ page, same }) => {
    await open(page, scene);
    await grab(page, 'b');
    same('held', [await seen(page), await heard(page)]);
    await pull(page, 5, 50);
    same('moved', await seen(page));
    await drop(page);
    same('dropped', [await seen(page), await heard(page)]);
  });
}

test('a copy that gets another size collides with that size', async ({ page, same }) => {
  await open(page, 'copy');
  await grab(page, 'a');
  await pull(page, 0, 30);
  same('before', [await seen(page), await heard(page)]);
  await tell(page, 'copy 60px 150px');
  same('taller', [await seen(page), await heard(page)]);
  await pull(page, 0, 10);
  same('moved', [await seen(page), await heard(page)]);
  await drop(page);
  same('dropped', [await seen(page), await heard(page)]);
});

test('a copy that the keys hold slides to each place', async ({ page, same }) => {
  await open(page, 'copy', true);
  await reach(page, 'a');
  await press(page, 'Space');
  const transition = () => page.evaluate(() => [...document.querySelectorAll<HTMLElement>('.frame div')].find(({ style }) => style.touchAction === 'none')?.style.transition);
  same('its transition', await transition());
  await press(page, 'ArrowDown');
  same('moved', await seen(page));
  await press(page, 'Space');
  same('dropped', [await seen(page), await heard(page)]);
  await grab(page, 'a');
  same('no transition with the mouse', await transition());
  await drop(page);
});

test('the slide home of a second drop does not start while the first one runs', async ({ page, same }) => {
  await open(page, 'copy');
  await grab(page, 'a');
  await pull(page, 0, 50);
  // The slide of the first copy is held from its start, so the second drop comes while it runs, however busy the computer is.
  await holdNextSlide(page);
  await page.mouse.up();
  await page.waitForFunction(() => document.getAnimations().some(({ playState }) => playState === 'paused'));
  await grab(page, 'd');
  await pull(page, 0, -50);
  same('the second is held', await seen(page));
  await page.mouse.up();
  await settled(page);
  same('the second is dropped', [await seen(page), await heard(page)]);
  await page.evaluate(() => document.getAnimations().forEach((slide) => slide.finish()));
  await settled(page);
  same('all are home', await seen(page));
});

test('an item that was dropped outside the window is shown', async ({ page, same }) => {
  await open(page, 'copy');
  await grab(page, 'a');
  await pull(page, 0, 40);
  await tell(page, 'above 900');
  await drop(page);
  same('dropped', [await seen(page), await heard(page)]);
});

test('an item whose row is gone has no home', async ({ page, same }) => {
  await open(page, 'copy');
  await grab(page, 'a');
  await pull(page, 0, 40);
  await tell(page, 'remove a');
  same('gone', [await seen(page), await heard(page)]);
  await pull(page, 0, 40);
  same('moved', [await seen(page), await heard(page)]);
  await drop(page);
  same('dropped', [await seen(page), await heard(page)]);
});

test('a copy in a frame that is scaled and moved', async ({ page, same }) => {
  await open(page, 'turned frame');
  await grab(page, 'a');
  await pull(page, 0, 30);
  same('held', [await seen(page), await heard(page)]);
  await drop(page);
  same('dropped', [await seen(page), await heard(page)]);
});
