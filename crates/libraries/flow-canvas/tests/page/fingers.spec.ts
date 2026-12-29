/** Fingers on the canvas, on its cards and on their ports. */
import type { Page } from 'playwright/test';

import { expect, test } from '../../../../../scripts/port-page/test';
import { CARD, EMPTY, holdTime, pass, placeOf, press, seen, settle, WAY_OUT } from './steps';

test.use({ hasTouch: true });

test.beforeEach(async ({ page }) => {
  await expect(page.locator('#stage[data-ready=true]')).toBeVisible();
  await settle(page);
});

type Phase = 'touchstart' | 'touchmove' | 'touchend' | 'touchcancel';
type Finger = [finger: number, x: number, y: number];

/** Puts fingers down, moves them or lifts them, all in one event for each element they came down on. */
const touch = (page: Page, phase: Phase, ...fingers: Finger[]) => page.evaluate(({ type, moved }) => {
  const store = window as unknown as { held?: Map<number, Touch> };
  store.held ??= new Map();
  const { held } = store;
  const changed = moved.map(([identifier, clientX, clientY]) => {
    const target = held.get(identifier)?.target ?? document.elementFromPoint(clientX, clientY) ?? document.body;
    return new Touch({ identifier, target, clientX, clientY });
  });
  for (const finger of changed) {
    if (type === 'touchstart' || type === 'touchmove') held.set(finger.identifier, finger);
    else held.delete(finger.identifier);
  }
  const taken: boolean[] = [];
  for (const target of new Set(changed.map((finger) => finger.target))) {
    const event = new TouchEvent(type, {
      touches: [...held.values()], targetTouches: [...held.values()].filter((finger) => finger.target === target),
      changedTouches: changed.filter((finger) => finger.target === target), bubbles: true, cancelable: true, composed: true, view: window,
    });
    target.dispatchEvent(event);
    taken.push(event.defaultPrevented);
  }
  return taken;
}, { type: phase, moved: fingers });

test('one finger moves the canvas', async ({ page, same }) => {
  const { x, y } = EMPTY;
  await touch(page, 'touchstart', [7, x, y]);
  same('taken as far as a tap may go', await touch(page, 'touchmove', [7, x + 4, y]));
  same('as far as a tap may go', await seen(page));
  same('taken', await touch(page, 'touchmove', [7, x + 10.25, y - 20.5]));
  same('moved', await seen(page));
  same('taken at the end', await touch(page, 'touchend', [7, x + 10.25, y - 20.5]));
  same('lifted', await seen(page));
  await touch(page, 'touchstart', [8, x, y]);
  await touch(page, 'touchmove', [8, x + 30, y]);
  await touch(page, 'touchcancel', [8, x + 30, y]);
  same('lost', await seen(page));
  await touch(page, 'touchmove', [8, x + 60, y]);
  same('it goes on', await seen(page));
});

test('two fingers zoom the canvas', async ({ page, same }) => {
  const { x, y } = EMPTY;
  await touch(page, 'touchstart', [1, x - 50, y], [2, x + 50, y]);
  same('both came down', await seen(page));
  await touch(page, 'touchmove', [1, x - 51, y], [2, x + 51, y]);
  same('a little', await seen(page));
  await touch(page, 'touchmove', [2, x + 80.5, y - 30.25]);
  same('one moves', await seen(page));
  await touch(page, 'touchmove', [1, x - 400, y - 300], [2, x + 400, y]);
  same('as near as it goes', await seen(page));
  await touch(page, 'touchmove', [1, x - 5, y], [2, x + 5, y]);
  same('as far as it goes', await seen(page));
  await touch(page, 'touchmove', [1, x, y], [2, x, y]);
  same('one on the other', await seen(page));
  await touch(page, 'touchmove', [1, x - 40, y], [2, x + 60, y]);
  await touch(page, 'touchend', [1, x - 40, y]);
  same('the first is lifted', await seen(page));
  await touch(page, 'touchmove', [2, x + 90, y - 10]);
  same('the other goes on', await seen(page));
  await touch(page, 'touchstart', [3, x - 60, y]);
  await touch(page, 'touchmove', [3, x - 90, y]);
  same('and a new one', await seen(page));
  await touch(page, 'touchstart', [4, x, y - 60]);
  await touch(page, 'touchmove', [4, x, y - 90]);
  same('a third does nothing', await seen(page));
  await touch(page, 'touchend', [4, x, y - 90]);
  await touch(page, 'touchmove', [3, x - 100, y]);
  same('two again', await seen(page));
  await touch(page, 'touchend', [2, x + 90, y - 10], [3, x - 100, y]);
  same('none', await seen(page));
});

test('a second finger comes before the first has gone some way', async ({ page, same }) => {
  const { x, y } = EMPTY;
  await touch(page, 'touchstart', [1, x, y]);
  await touch(page, 'touchmove', [1, x + 2, y]);
  await touch(page, 'touchstart', [2, x + 100, y]);
  same('both', await seen(page));
  await touch(page, 'touchmove', [2, x + 101, y]);
  same('a pixel', await seen(page));
  await touch(page, 'touchend', [1, x + 2, y]);
  await touch(page, 'touchmove', [2, x + 103, y]);
  same('the second goes on', await seen(page));
  await touch(page, 'touchend', [2, x + 103, y]);
  await touch(page, 'touchstart', [1, x, y]);
  await touch(page, 'touchstart', [2, x + 100, y]);
  await touch(page, 'touchend', [1, x, y]);
  await touch(page, 'touchmove', [2, x + 102, y]);
  same('the first is lifted at once', await seen(page));
  await touch(page, 'touchend', [2, x + 102, y]);
  // A finger whose end nobody heard of.
  await touch(page, 'touchstart', [1, x, y]);
  await page.evaluate(() => { (window as unknown as { held?: Map<number, Touch> }).held?.clear(); });
  await touch(page, 'touchstart', [5, x - 50, y]);
  await touch(page, 'touchmove', [5, x - 30, y]);
  same('one was lost', await seen(page));
  await touch(page, 'touchend', [5, x - 30, y]);
  same('none', await seen(page));
});

test('the canvas moves under fingers by something else', async ({ page, same }) => {
  const { x, y } = EMPTY;
  await touch(page, 'touchstart', [1, x - 50, y], [2, x + 50, y]);
  await press(page, 'small', 'fit', 'whole');
  await touch(page, 'touchmove', [2, x + 70, y]);
  same('before they moved', await seen(page));
  await press(page, 'fit');
  await touch(page, 'touchmove', [2, x + 90, y]);
  same('after', await seen(page));
  await touch(page, 'touchend', [1, x - 50, y], [2, x + 90, y]);
  same('none', await seen(page));
});

test('a finger moves a card', async ({ page, same }) => {
  const { x, y } = await placeOf(page, CARD('one'));
  await touch(page, 'touchstart', [1, x, y]);
  same('taken as far as a tap may go', await touch(page, 'touchmove', [1, x + 4, y]));
  same('as far as a tap may go', await seen(page));
  await touch(page, 'touchmove', [1, x + 20, y + 10]);
  await touch(page, 'touchmove', [1, x + 40.5, y + 30.25]);
  same('on the way', await seen(page));
  same('taken at the end', await touch(page, 'touchend', [1, x + 40.5, y + 30.25]));
  same('lifted', await seen(page));
  await touch(page, 'touchstart', [1, x + 40, y + 30]);
  await touch(page, 'touchmove', [1, x + 10, y]);
  await touch(page, 'touchmove', [1, x, y]);
  await touch(page, 'touchcancel', [1, x, y]);
  same('lost', await seen(page));
  await touch(page, 'touchmove', [1, x + 60, y]);
  same('it goes on', await seen(page));
});

test('two fingers on one card', async ({ page, same }) => {
  const { x, y } = await placeOf(page, CARD('one'));
  await touch(page, 'touchstart', [1, x, y]);
  await touch(page, 'touchmove', [1, x + 20, y]);
  await touch(page, 'touchmove', [1, x + 30, y]);
  await touch(page, 'touchstart', [2, x + 10, y]);
  same('another comes', await seen(page));
  await touch(page, 'touchmove', [2, x + 20, y]);
  same('it moves', await seen(page));
  await touch(page, 'touchmove', [1, x + 60, y]);
  same('the first moves', await seen(page));
  await touch(page, 'touchend', [2, x + 20, y]);
  same('one is lifted', await seen(page));
  await touch(page, 'touchmove', [1, x + 80, y]);
  same('the first goes on', await seen(page));
  await touch(page, 'touchend', [1, x + 80, y]);
  same('both are lifted', await seen(page));
  const after = await placeOf(page, CARD('one'));
  await touch(page, 'touchstart', [1, after.x, after.y], [2, after.x + 10, after.y]);
  await touch(page, 'touchmove', [1, after.x + 30, after.y], [2, after.x + 40, after.y]);
  same('both came at once', await seen(page));
  await touch(page, 'touchend', [1, after.x + 30, after.y], [2, after.x + 40, after.y]);
  same('and are lifted at once', await seen(page));
  await touch(page, 'touchstart', [1, after.x, after.y]);
  await touch(page, 'touchmove', [1, after.x + 30, after.y]);
  await touch(page, 'touchmove', [1, after.x + 35, after.y]);
  await touch(page, 'touchend', [1, after.x + 35, after.y]);
  same('the next drag', await seen(page));
});

test('two fingers put a card back where its last drag left it', async ({ page, same }) => {
  const { x, y } = await placeOf(page, CARD('three'));
  await touch(page, 'touchstart', [1, x, y]);
  await touch(page, 'touchmove', [1, x + 20, y]);
  await touch(page, 'touchmove', [1, x + 40, y + 50]);
  await touch(page, 'touchend', [1, x + 40, y + 50]);
  same('dragged', await seen(page));
  await press(page, 'reread');
  same('read again', await seen(page));
  const now = await placeOf(page, CARD('three'));
  await touch(page, 'touchstart', [1, now.x, now.y], [2, now.x + 10, now.y]);
  await touch(page, 'touchmove', [1, now.x + 30, now.y], [2, now.x + 40, now.y]);
  same('two fingers', await seen(page));
  await touch(page, 'touchend', [1, now.x + 30, now.y], [2, now.x + 40, now.y]);
  same('lifted', await seen(page));
});

test('one finger on a card and one on a part of it that does not drag', async ({ page, same }) => {
  await press(page, 'others', 'fit');
  const { x, y } = await placeOf(page, CARD('fields'), [0.02, 0.5]);
  await touch(page, 'touchstart', [1, x, y]);
  await touch(page, 'touchmove', [1, x + 20, y]);
  await touch(page, 'touchmove', [1, x + 30, y]);
  const part = await placeOf(page, `${CARD('fields')} .nodrag:not(.nopan)`);
  await touch(page, 'touchstart', [2, part.x, part.y]);
  same('both', await seen(page));
  await touch(page, 'touchmove', [2, part.x + 20, part.y]);
  same('the one on the part moves', await seen(page));
  await touch(page, 'touchend', [2, part.x + 20, part.y]);
  same('and is lifted', await seen(page));
  await touch(page, 'touchmove', [1, x + 60, y]);
  same('the other goes on', await seen(page));
  await touch(page, 'touchend', [1, x + 60, y]);
  same('none', await seen(page));
});

test('one finger on a card and one on the canvas', async ({ page, same }) => {
  const { x, y } = await placeOf(page, CARD('one'));
  await touch(page, 'touchstart', [1, x, y]);
  await touch(page, 'touchmove', [1, x + 20, y]);
  await touch(page, 'touchstart', [2, EMPTY.x, EMPTY.y]);
  same('both', await seen(page));
  await touch(page, 'touchmove', [2, EMPTY.x + 20, EMPTY.y]);
  same('the one on the canvas moves', await seen(page));
  await touch(page, 'touchmove', [1, x + 40, y]);
  same('the one on the card moves', await seen(page));
  await touch(page, 'touchend', [1, x + 40, y]);
  same('the one on the card is lifted', await seen(page));
  await touch(page, 'touchmove', [2, EMPTY.x + 40, EMPTY.y]);
  same('the other goes on', await seen(page));
  await touch(page, 'touchend', [2, EMPTY.x + 40, EMPTY.y]);
  same('none', await seen(page));
  await touch(page, 'touchstart', [3, EMPTY.x, EMPTY.y]);
  await touch(page, 'touchmove', [3, EMPTY.x + 20, EMPTY.y]);
  same('a new one on the canvas', await seen(page));
  await touch(page, 'touchend', [3, EMPTY.x + 20, EMPTY.y]);
  same('none again', await seen(page));
});

test('two fingers on two cards', async ({ page, same }) => {
  const [one, two] = [await placeOf(page, CARD('one')), await placeOf(page, CARD('two'))];
  await touch(page, 'touchstart', [1, one.x, one.y]);
  await touch(page, 'touchmove', [1, one.x + 20, one.y]);
  await touch(page, 'touchstart', [2, two.x, two.y]);
  await touch(page, 'touchmove', [2, two.x + 20, two.y]);
  same('both', await seen(page));
  await touch(page, 'touchend', [1, one.x + 20, one.y]);
  await touch(page, 'touchmove', [2, two.x + 40, two.y]);
  same('one is lifted', await seen(page));
  await touch(page, 'touchend', [2, two.x + 40, two.y]);
  same('none', await seen(page));
});

for (const what of ['fix', 'hide', 'remove'] as const) {
  test(`a card under a finger and then ${what}`, async ({ page, same }) => {
    const { x, y } = await placeOf(page, CARD('one'));
    await touch(page, 'touchstart', [1, x, y]);
    await touch(page, 'touchmove', [1, x + 20, y]);
    await touch(page, 'touchmove', [1, x + 30, y]);
    await press(page, what);
    same('on the way', await seen(page));
    await touch(page, 'touchmove', [1, x + 60, y]);
    same('it goes on', await seen(page));
    await touch(page, 'touchend', [1, x + 60, y]);
    same('lifted', await seen(page));
    if (what === 'remove') return;
    await press(page, what === 'fix' ? 'loosen' : 'show');
    same('and back again', await seen(page));
    const again = await placeOf(page, CARD('one'));
    await touch(page, 'touchstart', [2, again.x, again.y]);
    await touch(page, 'touchmove', [2, again.x + 20, again.y]);
    await touch(page, 'touchmove', [2, again.x + 40, again.y]);
    await touch(page, 'touchend', [2, again.x + 40, again.y]);
    same('the next drag', await seen(page));
  });
}

test('a finger draws a link', async ({ page, same }) => {
  const port = await placeOf(page, WAY_OUT('one'));
  await touch(page, 'touchstart', [1, port.x, port.y]);
  await touch(page, 'touchmove', [1, port.x + 1, port.y]);
  same('a pixel', await seen(page));
  await touch(page, 'touchmove', [1, EMPTY.x, EMPTY.y]);
  same('over the empty canvas', await seen(page));
  const { x, y } = await placeOf(page, CARD('three'));
  await touch(page, 'touchmove', [1, x, y]);
  same('over a card that takes it', await seen(page));
  await touch(page, 'touchstart', [2, EMPTY.x, EMPTY.y]);
  await touch(page, 'touchmove', [2, EMPTY.x + 30, EMPTY.y]);
  same('another finger', await seen(page));
  await touch(page, 'touchend', [2, EMPTY.x + 30, EMPTY.y]);
  same('which is lifted', await seen(page));
  await touch(page, 'touchend', [1, x, y]);
  same('lifted', await seen(page));
  await touch(page, 'touchstart', [1, port.x, port.y]);
  await touch(page, 'touchmove', [1, EMPTY.x, EMPTY.y]);
  await touch(page, 'touchcancel', [1, EMPTY.x, EMPTY.y]);
  same('lost', await seen(page));
  await touch(page, 'touchstart', [3, port.x, port.y]);
  await touch(page, 'touchend', [3, port.x, port.y]);
  same('the next tap', await seen(page));
});

test('the browser sends a tap and a drag itself', async ({ page, same }) => {
  const { x, y } = await placeOf(page, CARD('one'));
  await page.touchscreen.tap(x, y);
  same('a tap on a card', await seen(page));
  await page.touchscreen.tap(EMPTY.x, EMPTY.y);
  same('a tap on the canvas', await seen(page));
  const session = await page.context().newCDPSession(page);
  const send = (type: 'touchStart' | 'touchMove' | 'touchEnd', ...touchPoints: { x: number; y: number; id: number }[]) => session.send('Input.dispatchTouchEvent', { type, touchPoints });
  await send('touchStart', { x, y, id: 1 });
  for (let step = 1; step <= 5; step += 1) await send('touchMove', { x: x + step * 10, y: y + step * 5, id: 1 });
  await send('touchEnd');
  same('a drag of a card', await seen(page));
  await send('touchStart', { x: EMPTY.x, y: EMPTY.y, id: 1 });
  await send('touchStart', { x: EMPTY.x, y: EMPTY.y, id: 1 }, { x: EMPTY.x + 100, y: EMPTY.y, id: 2 });
  for (let step = 1; step <= 5; step += 1) await send('touchMove', { x: EMPTY.x, y: EMPTY.y, id: 1 }, { x: EMPTY.x + 100 + step * 10, y: EMPTY.y, id: 2 });
  await send('touchEnd');
  same('a pinch', await seen(page));
});

test('the mouse after a finger', async ({ page, same }) => {
  await holdTime(page);
  const drag = async (name: string, from: { x: number; y: number }) => {
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    await page.mouse.move(from.x + 10, from.y);
    await page.mouse.move(from.x + 20, from.y);
    await page.mouse.up();
    await pass(page);
    same(name, await seen(page));
  };
  await touch(page, 'touchstart', [1, EMPTY.x, EMPTY.y]);
  await touch(page, 'touchend', [1, EMPTY.x, EMPTY.y]);
  await page.clock.runFor(400);
  await drag('the canvas, too early', EMPTY);
  await page.clock.runFor(200);
  await drag('the canvas, late enough', EMPTY);
  const card = await placeOf(page, CARD('one'));
  await touch(page, 'touchstart', [1, card.x, card.y]);
  await touch(page, 'touchend', [1, card.x, card.y]);
  await page.clock.runFor(100);
  await drag('the card, too early', card);
  await page.clock.runFor(100);
  await drag('another card', await placeOf(page, CARD('two')));
  await page.clock.runFor(500);
  await drag('the card, late enough', await placeOf(page, CARD('one')));
});
