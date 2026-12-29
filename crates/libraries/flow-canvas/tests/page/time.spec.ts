/** What the canvas does by itself, frame by frame, while the test holds the time. */
import type { Page } from 'playwright/test';

import { test } from '../../../../../scripts/port-page/test';
import { CARD, drawn, EMPTY, hold, holdTime, pass, placeOf, press, seen, WAY_OUT } from './steps';

test.beforeEach(async ({ page }) => { await holdTime(page); });

/** Where the canvas and the first card are after each of so many frames. */
async function frames(page: Page, count: number) {
  const views: unknown[] = [];
  for (let frame = 0; frame < count; frame += 1) {
    await pass(page);
    const { view, cards } = await drawn(page);
    views.push([view, cards[0]?.slice(2, 4)]);
  }
  return views;
}

/** Moves the canvas away with the wheel, so that it has a way to go. */
async function goAway(page: Page) {
  await page.mouse.move(200, 150);
  await page.keyboard.down('Control');
  await page.mouse.wheel(0, 180);
  await page.keyboard.up('Control');
  await page.mouse.wheel(0, 900);
  await page.mouse.wheel(500, 0);
  await pass(page, 20);
}

test('the canvas glides until all cards show', async ({ page, same }) => {
  await goAway(page);
  same('away', await seen(page));
  await press(page, 'glide');
  same('on the way', await frames(page, 24));
  same('there', await seen(page));
  await press(page, 'glide');
  same('no way to go', await frames(page, 3));
});

test('a glide that is stopped', async ({ page, same }) => {
  const begin = async () => {
    await goAway(page);
    await press(page, 'glide');
    await pass(page, 8);
  };
  await begin();
  await page.mouse.wheel(0, 30);
  same('by the wheel', await frames(page, 3));
  await pass(page, 20);
  await begin();
  await page.mouse.move(EMPTY.x, EMPTY.y);
  await page.mouse.down();
  same('by a press on the canvas', await frames(page, 3));
  await page.mouse.up();
  await begin();
  await press(page, 'fit');
  same('by a jump', await frames(page, 3));
  await begin();
  await press(page, 'glide');
  same('by another glide', await frames(page, 22));
  await begin();
  await press(page, 'small');
  same('not by another size', await frames(page, 16));
  await press(page, 'whole');
  await begin();
  await press(page, 'none');
  same('not by the cards', await frames(page, 16));
  await press(page, 'glide');
  same('no cards to glide to', await frames(page, 3));
});

test('a short glide ends a long one', async ({ page, same }) => {
  await goAway(page);
  await press(page, 'glide');
  await pass(page, 4);
  // It is over with its first frame, and the long one does not go on after it.
  await press(page, 'blink');
  same('the short one', await frames(page, 5));
  same('there', await seen(page));
});

test('a glide that something else is done to before it begins', async ({ page, same }) => {
  await goAway(page);
  await press(page, 'glide');
  await page.mouse.wheel(0, 30);
  same('the wheel before the first frame', await frames(page, 4));
  await page.mouse.wheel(0, 30);
  await pass(page, 20);
  await goAway(page);
  await press(page, 'glide');
  await pass(page);
  await page.mouse.wheel(0, 30);
  same('the wheel after the first frame', await frames(page, 4));
  await press(page, 'glide', 'glide');
  same('two at once', await frames(page, 4));
  await pass(page, 20);
  await goAway(page);
  await press(page, 'glide', 'fit');
  same('a glide and a jump', await frames(page, 4));
});

test('the wheel at the end of the zoom while a glide waits', async ({ page, same }) => {
  const toTheEnd = async () => {
    await page.mouse.move(200, 150);
    await page.keyboard.down('Control');
    await page.mouse.wheel(0, 5000);
    await pass(page, 20);
  };
  await toTheEnd();
  await press(page, 'glide');
  await page.mouse.wheel(0, 5000);
  same('with the key', await frames(page, 4));
  await page.keyboard.up('Control');
  await pass(page, 20);
  await toTheEnd();
  await press(page, 'glide');
  // A finger does not say that the key is held, and it still is.
  await page.evaluate(() => window.dispatchEvent(new PointerEvent('pointerdown', { pointerType: 'touch' })));
  await page.mouse.wheel(0, 5000);
  same('with the key, after a finger', await frames(page, 4));
  await page.keyboard.up('Control');
  await pass(page, 20);
  await toTheEnd();
  await press(page, 'glide');
  await page.evaluate(() => window.dispatchEvent(new PointerEvent('pointerdown', { pointerType: 'mouse' })));
  await page.mouse.wheel(0, 5000);
  same('with the key, after a mouse that says it is up', await frames(page, 4));
  await page.keyboard.up('Control');
  await pass(page, 20);
  await toTheEnd();
  await page.keyboard.up('Control');
  await press(page, 'glide');
  // A touchpad says Ctrl and no key was pressed.
  await page.evaluate(() => document.querySelector('.react-flow__pane')?.dispatchEvent(new WheelEvent('wheel', {
    bubbles: true, cancelable: true, clientX: 200, clientY: 150, deltaY: 500, ctrlKey: true,
  })));
  same('by a pinch', await frames(page, 4));
});

test('a glide that began before the canvas went away', async ({ page, same }) => {
  await goAway(page);
  await press(page, 'glide');
  await pass(page, 4);
  await press(page, 'away');
  await pass(page, 4);
  same('gone', await page.locator('.react-flow').count());
  await press(page, 'away');
  same('back', await frames(page, 4));
});

test('a card at the edge takes the canvas along', async ({ page, same }) => {
  const from = await hold(page, 'one');
  await page.mouse.move(from.x + 10, from.y);
  await pass(page);
  await page.mouse.move(970, 400);
  same('near the right edge', await frames(page, 5));
  await page.mouse.move(975, 690);
  same('in the corner', await frames(page, 5));
  await page.mouse.move(-300, -200);
  same('out of the window', await frames(page, 5));
  await page.mouse.move(500, 350);
  same('back in the middle', await frames(page, 3));
  await page.mouse.move(20, 350);
  same('near the left edge', await frames(page, 3));
  await page.mouse.up();
  same('let go', await frames(page, 3));
  same('all of it', await seen(page));
});

test('a card at the edge of a small canvas that is far away', async ({ page, same }) => {
  await goAway(page);
  await press(page, 'small', 'fit');
  // The library shows all cards with the next frame, and ours at once.
  await pass(page, 2);
  const from = await hold(page, 'three');
  await page.mouse.move(from.x, from.y + 10);
  await page.mouse.move(from.x + 5, 290);
  same('on the way', await frames(page, 6));
  await page.mouse.up();
  same('let go', await seen(page));
});

for (const what of ['fix', 'hide', 'remove'] as const) {
  test(`a card at the edge and then ${what}`, async ({ page, same }) => {
    const from = await hold(page, 'one');
    await page.mouse.move(from.x + 10, from.y);
    await page.mouse.move(970, 400);
    await pass(page, 3);
    await press(page, what);
    same('it stands still', await frames(page, 3));
    await page.mouse.move(980, 420);
    same('the mouse goes on', await frames(page, 3));
    await page.mouse.up();
    same('let go', await frames(page, 2));
    same('all of it', await seen(page));
  });
}

test('a link at the edge takes the canvas along', async ({ page, same }) => {
  const port = await placeOf(page, WAY_OUT('two'));
  await page.mouse.move(port.x, port.y);
  await page.mouse.down();
  await page.mouse.move(port.x + 10, port.y);
  same('in the middle', await frames(page, 2));
  await page.mouse.move(400, 690);
  const views: unknown[] = [];
  for (let frame = 0; frame < 4; frame += 1) {
    await pass(page);
    const { view, link, drawing } = await drawn(page);
    views.push(view, link, drawing);
  }
  same('at the edge', views);
  await page.mouse.move(400, 300);
  same('back in the middle', await seen(page));
  await page.mouse.move(400, 10);
  await pass(page, 3);
  await page.mouse.up();
  same('let go', await frames(page, 3));
  same('all of it', await seen(page));
});

test('the wheel at the end of the zoom, and in a row', async ({ page, same }) => {
  await page.mouse.move(300, 200);
  await page.keyboard.down('Control');
  await page.mouse.wheel(0, 100);
  await page.mouse.wheel(0, 100);
  same('two in a row', await seen(page));
  await page.mouse.wheel(0, 5000);
  await page.mouse.wheel(0, -5000);
  await page.mouse.wheel(0, 5000);
  same('to both ends', await seen(page));
  await pass(page, 20);
  await page.mouse.wheel(0, 5000);
  same('no farther', await seen(page));
  await page.keyboard.up('Control');
  await page.mouse.wheel(0, 40);
  await page.keyboard.down('Control');
  await page.mouse.wheel(0, -100);
  same('after a move', await seen(page));
  await page.mouse.move(600, 500);
  await page.mouse.wheel(0, -100);
  same('from elsewhere', await seen(page));
  await page.keyboard.up('Control');
});

test('a card that gets the keys comes into view', async ({ page, same }) => {
  const focus = async (name: string) => { await pass(page, 2); same(name, await seen(page)); };
  await page.mouse.move(300, 200);
  await page.keyboard.press('Tab');
  await focus('it shows already');
  await page.mouse.wheel(0, 3000);
  await focus('all are away');
  await page.keyboard.press('Tab');
  await focus('the second comes');
  await page.mouse.wheel(700, 0);
  await page.keyboard.press('Shift+Tab');
  await focus('the first comes');
  const { x, y } = await placeOf(page, CARD('one'));
  await page.mouse.wheel(0, y + 20);
  await pass(page, 2);
  await page.mouse.click(x, y);
  await focus('a click elsewhere');
});
