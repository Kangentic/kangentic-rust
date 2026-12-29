/** The mouse, fingers, a pen and the wheel on the canvas: the camera, the points on the screen and what is told are the ones of camera-controls. */
import { expect, test } from '../../../../../scripts/port-page/test';
import { fingers, frames, open, send, SOFTWARE, state } from './page';

test.use({ launchOptions: SOFTWARE });

test('the points of a scene are at the same places', async ({ page, same }) => {
  await open(page);
  same('at rest', await state(page));
});

for (const button of ['left', 'middle', 'right'] as const) {
  test(`the ${button} button drags, also outside the canvas, and it glides on`, async ({ page, same }) => {
    await open(page);
    await page.mouse.move(400, 250);
    same('a mouse that only moves', await frames(page, 1));
    await page.mouse.down({ button });
    same('pressed', await frames(page, 1));
    await page.mouse.move(460, 281);
    same('moved', await frames(page, 2));
    await page.mouse.move(900, 600);
    same('outside', await frames(page, 2));
    await page.mouse.up({ button });
    same('released', await frames(page, 3));
    await page.mouse.move(300, 200);
    same('later', await frames(page, 60));
  });
}

test('two buttons at once do both', async ({ page, same }) => {
  await open(page);
  await page.mouse.move(400, 250);
  await page.mouse.down({ button: 'left' });
  await page.mouse.down({ button: 'right' });
  await page.mouse.move(430, 230);
  same('both', await frames(page, 2));
  await page.mouse.up({ button: 'left' });
  await page.mouse.move(450, 260);
  same('only the right one', await frames(page, 2));
  await page.mouse.up({ button: 'right' });
  same('none', await frames(page, 40));
});

test('the wheel goes to what is under the mouse', async ({ page, same }) => {
  await open(page);
  await page.mouse.move(250, 120);
  for (const [name, delta] of [['nearer', -240], ['farther', 600]] as const) {
    const before = (await state(page)).heard.filter((event) => event === 'control').length;
    await page.mouse.wheel(0, delta);
    await expect.poll(async () => (await state(page)).heard.filter((event) => event === 'control').length).toBe(before + 1);
    same(name, await frames(page, 4));
  }
  same('at rest', await frames(page, 60));
});

test('a wheel that counts in lines, and a pinch on a touch pad', async ({ page, same }) => {
  await open(page);
  const at = { clientX: 300.25, clientY: 200.75 };
  same('by lines', [await send(page, 'canvas', 'wheel', 'wheel', { ...at, deltaY: -3, deltaMode: 1 }), await frames(page, 4)]);
  same('by pages', [await send(page, 'canvas', 'wheel', 'wheel', { ...at, deltaY: -3, deltaMode: 2 }), await frames(page, 4)]);
  same('a pinch', [await send(page, 'canvas', 'wheel', 'wheel', { ...at, deltaY: -60, ctrlKey: true }), await frames(page, 4)]);
  same('a pinch by lines', [await send(page, 'canvas', 'wheel', 'wheel', { ...at, deltaY: 60, deltaMode: 1, ctrlKey: true }), await frames(page, 40)]);
});

test('a wheel on a Mac', async ({ page, same }) => {
  // The library asks for it once, when it loads.
  await page.addInitScript(() => Object.defineProperty(navigator, 'platform', { value: 'MacIntel' }));
  await page.reload();
  await page.locator('html[data-started=yes]').waitFor({ state: 'attached' });
  await open(page);
  await send(page, 'canvas', 'wheel', 'wheel', { clientX: 300, clientY: 200, deltaY: -40 });
  same('it goes farther', await frames(page, 4));
});

test('one finger turns, two pinch, three move', async ({ page, same }) => {
  await open(page);
  const touch = await fingers(page);
  await touch('touchStart', [[1, 300, 200]]);
  await touch('touchMove', [[1, 330, 215]]);
  await touch('touchMove', [[1, 360, 230]]);
  same('one', await frames(page, 2));
  await touch('touchStart', [[1, 360, 230], [2, 520, 330]]);
  same('a second one', await frames(page, 1));
  await touch('touchMove', [[1, 360, 230], [2, 580, 380]]);
  same('two', await frames(page, 2));
  await touch('touchStart', [[1, 360, 230], [2, 580, 380], [3, 400, 150]]);
  await frames(page, 1);
  await touch('touchMove', [[1, 360, 230], [2, 580, 380], [3, 430, 190]]);
  same('three', await frames(page, 2));
  await touch('touchEnd', []);
  same('none', await frames(page, 60));
});

test('a pen drags like a mouse, at a part of a pixel', async ({ page, same }) => {
  await open(page);
  const pen = { pointerId: 7, pointerType: 'pen', buttons: 1 };
  same('down', await send(page, 'canvas', 'pointer', 'pointerdown', { ...pen, clientX: 300.25, clientY: 200.5 }));
  await frames(page, 1);
  same('moved', [await send(page, 'document', 'pointer', 'pointermove', { ...pen, clientX: 341.75, clientY: 219.125 }), await frames(page, 2)]);
  same('up', [await send(page, 'document', 'pointer', 'pointerup', { ...pen, buttons: 0, clientX: 341.75, clientY: 219.125 }), await frames(page, 30)]);
});

test('a pointer the browser takes away ends the drag', async ({ page, same }) => {
  await open(page);
  const finger = { pointerId: 9, pointerType: 'touch', buttons: 1 };
  await send(page, 'canvas', 'pointer', 'pointerdown', { ...finger, clientX: 300, clientY: 200 });
  await send(page, 'canvas', 'pointer', 'pointercancel', { ...finger, clientX: 300, clientY: 200 });
  same('a move after it', [await send(page, 'document', 'pointer', 'pointermove', { ...finger, clientX: 380, clientY: 260 }), await frames(page, 3)]);
});

test('a second pointer stays when the first one goes', async ({ page, same }) => {
  await open(page);
  const finger = (pointerId: number, clientX: number) => ({ pointerId, pointerType: 'touch', buttons: 1, clientX, clientY: 200 });
  await send(page, 'canvas', 'pointer', 'pointerdown', finger(1, 300));
  await send(page, 'canvas', 'pointer', 'pointerdown', finger(2, 400));
  await send(page, 'document', 'pointer', 'pointerup', finger(1, 300));
  await frames(page, 1);
  same('it turns', [await send(page, 'document', 'pointer', 'pointermove', finger(2, 440)), await frames(page, 3)]);
  await send(page, 'document', 'pointer', 'pointerup', finger(2, 440));
  same('nobody listens', [await send(page, 'document', 'pointer', 'pointermove', finger(2, 480)), await frames(page, 3)]);
});

test('what is under the mouse, the nearest first', async ({ page, same }) => {
  await open(page);
  const { points } = await state(page);
  same('on each point', await page.evaluate((places) => places.map(([x, y]) => Array.from(window.view.pick(x, y))), points));
  same('beside them', await page.evaluate(() => [[101, 51], [699, 450], [400, 250], [400, 255], [-900, 9000]].map(([x, y]) => Array.from(window.view.pick(x, y)))));
});

test('the canvas keeps the browser from its own gestures until the scene goes', async ({ page, same }) => {
  await open(page);
  const look = async () => ({
    styles: await page.evaluate(() => ['touch-action', 'user-select', '-webkit-user-select'].map((name) => window.canvas.style.getPropertyValue(name))),
    wheel: await send(page, 'canvas', 'wheel', 'wheel', { deltaY: 1 }),
    menu: await send(page, 'canvas', 'mouse', 'contextmenu', {}),
    press: await send(page, 'canvas', 'pointer', 'pointerdown', { pointerId: 3, pointerType: 'mouse', buttons: 1 }),
    move: await send(page, 'document', 'pointer', 'pointermove', { pointerId: 3, pointerType: 'mouse', buttons: 1 }),
    fixedMove: await page.evaluate(() => document.dispatchEvent(new PointerEvent('pointermove', { pointerId: 3, buttons: 1 }))),
  });
  same('with a scene', await look());
  // In the middle of a drag.
  await page.evaluate(() => window.view.free());
  same('without one', await look());
});
