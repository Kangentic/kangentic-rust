/** A real mouse and real fingers on the text, the scrollbar and links. xterm.js is the judge. */
import { expect, test } from '../../../../../scripts/port-page/test';
import type { Page } from 'playwright/test';
import { box, cell, classes, drag, fingers, heard, open, oursAlone, picture, pretend, send, settle, SOFTWARE, styles, write } from './page';

test.use({ launchOptions: SOFTWARE });

const selected = (page: Page) => page.evaluate(() => window.terminal.selectedText());
const top = (page: Page) => page.evaluate(() => window.terminal.topLine());
const LINES = Array.from({ length: 60 }, (_, index) => `line ${index} of all`).join('\r\n');

test('selecting', async ({ page, same }) => {
  await open(page);
  await write(page, 'one two-three four\r\nfive six seven\r\n\r\neight');
  await drag(page, [4, 0], [8, 1]);
  same('a drag', [await selected(page), await heard(page, 'selection')]);
  await page.mouse.click(...await cell(page, 1, 0));
  same('a click', [await selected(page), await page.evaluate(() => window.terminal.hasSelection())]);
  await page.mouse.dblclick(...await cell(page, 6, 1));
  same('two clicks', await selected(page));
  await page.mouse.click(...await cell(page, 6, 1), { clickCount: 3 });
  same('three clicks', await selected(page));
  await page.keyboard.down('Shift');
  await page.mouse.click(...await cell(page, 2, 3));
  await page.keyboard.up('Shift');
  same('with Shift', await selected(page));
  await page.evaluate(() => window.terminal.selectAll());
  same('all', await selected(page));
  await page.keyboard.down('Alt');
  await page.mouse.move(...await cell(page, 5, 0));
  await page.mouse.move(...await cell(page, 6, 0));
  same('the pointer with Alt', await classes(page, '.xterm'));
  await drag(page, [1, 0], [4, 1]);
  await page.keyboard.up('Alt');
  same('a block with Alt', await selected(page));
  await page.mouse.move(...await cell(page, 6, 0));
  same('the pointer without', await classes(page, '.xterm'));
});

test('a drag that leaves the terminal', async ({ page, same }) => {
  await open(page, { rows: 6 });
  await write(page, LINES);
  await page.mouse.move(...await cell(page, 2, 3));
  await page.mouse.down();
  await page.mouse.move(400, 90, { steps: 3 });
  same('to the right', await selected(page));
  const [x] = await cell(page, 4, 0);
  await page.mouse.move(x, 4);
  await expect.poll(() => top(page)).toBeLessThan(45);
  await page.mouse.up();
  const now = await top(page);
  await settle(page, 200);
  expect(await top(page)).toBe(now);
  expect((await selected(page)).split('\n').length).toBe(58 - now);
  await page.mouse.move(...await cell(page, 1, 1));
  await heard(page);
  await page.mouse.move(...await cell(page, 9, 1));
  same('no button is held any more', await heard(page, 'selection'));
});

test('a button that was pressed elsewhere', async ({ page, same }) => {
  await open(page);
  await write(page, 'one two three\x1b[?1002;1006h');
  await page.mouse.move(700, 600);
  await page.mouse.down();
  await page.mouse.move(...await cell(page, 5, 0));
  await page.mouse.up();
  same('counts for nothing', [await heard(page), await selected(page)]);
});

test('a second button during a drag', async ({ page, same }) => {
  await open(page);
  await write(page, 'one two three');
  await page.mouse.move(...await cell(page, 0, 0));
  await page.mouse.down();
  await page.mouse.move(...await cell(page, 5, 0));
  await page.mouse.down({ button: 'middle' });
  await page.mouse.up({ button: 'middle' });
  await page.mouse.move(...await cell(page, 8, 0));
  await page.mouse.up();
  same('the text', await selected(page));
});

for (const [name, modes] of Object.entries({ clicks: '1000;1006', drags: '1002;1006', 'every move': '1003;1006', 'the first kind': '9', 'the old way': '1000', pixels: '1002;1016' })) {
  test(`a program that asks for ${name}`, async ({ page, same }) => {
    await open(page);
    await write(page, `text\x1b[?${modes}h`);
    same('the pointer', [await classes(page, '.xterm'), await styles(page, '.xterm', 'cursor')]);
    await drag(page, [2, 1], [5, 3]);
    same('a drag', await heard(page, 'send', 'bytes', 'selection'));
    await page.mouse.click(...await cell(page, 28, 7), { button: 'right' });
    same('the right button', await heard(page, 'send', 'bytes'));
    await page.mouse.wheel(0, 120);
    await settle(page);
    same('the wheel', await heard(page, 'send', 'bytes'));
    await page.keyboard.down('Shift');
    await drag(page, [0, 0], [3, 0]);
    await page.keyboard.up('Shift');
    same('Shift selects all the same', [await selected(page), await heard(page, 'send', 'bytes')]);
    await write(page, `\x1b[?${modes}l`);
    same('no more', await classes(page, '.xterm'));
  });
}

test('the wheel over the history', async ({ page, same }) => {
  await open(page);
  await write(page, LINES);
  // For output xterm tells of each line, and ours once a drawing.
  expect(await heard(page, 'scrolled')).not.toEqual([]);
  await page.mouse.move(...await cell(page, 5, 3));
  await page.mouse.wheel(0, -120);
  await settle(page);
  same('a notch', [await top(page), await heard(page, 'scrolled')]);
  await page.mouse.wheel(0, -30);
  await settle(page);
  same('a quarter', await top(page));
  await page.keyboard.down('Alt');
  await page.mouse.wheel(0, -120);
  await page.keyboard.up('Alt');
  await settle(page);
  same('with Alt', await top(page));
  await page.mouse.wheel(0, 5000);
  await settle(page);
  same('to the end', await top(page));
  const [clientX, clientY] = await cell(page, 5, 3);
  for (const [name, deltaMode, deltaY] of [['lines', 1, -3], ['pages', 2, -1], ['pixels', 0, -48]] as const) {
    same(name, [await send(page, '.xterm-screen', 'wheel', 'wheel', { deltaMode, deltaY, clientX, clientY }), await top(page)]);
  }
  const before = await top(page);
  await page.evaluate(() => { document.querySelector('.xterm-screen')!.addEventListener('wheel', (event) => event.preventDefault(), { once: true }); });
  await page.mouse.wheel(0, -120);
  await settle(page);
  expect(await top(page)).toBe(before);
  await page.mouse.wheel(0, 9000);
  await settle(page);
  same('nothing further down', [await send(page, '.xterm-screen', 'wheel', 'wheel', { deltaY: 100, clientX, clientY }), await top(page)]);
});

test('the wheel beside the text', async ({ page, same }) => {
  await open(page);
  await write(page, LINES);
  // The terminal is as wide as its box, and the text is not.
  await page.mouse.move(500, 60);
  await page.mouse.wheel(0, -120);
  await settle(page);
  same('nothing', await top(page));
  await page.evaluate(() => { document.querySelector<HTMLElement>('.xterm')!.style.padding = '30px'; });
  await page.mouse.move(30, 60);
  await page.mouse.wheel(0, -120);
  await settle(page);
  same('nor at its edge', await top(page));
});

test('the wheel for a program without history', async ({ page, same }) => {
  await open(page);
  await write(page, '\x1b[?1049hfull screen');
  await heard(page);
  await page.mouse.move(...await cell(page, 5, 3));
  await page.mouse.wheel(0, -120);
  await settle(page);
  same('up', await heard(page, 'send'));
  await write(page, '\x1b[?1h');
  await page.mouse.wheel(0, 120);
  await settle(page);
  same('down', await heard(page, 'send'));
  same('sideways', [await send(page, '.xterm-screen', 'wheel', 'wheel', { deltaX: 100 }), await heard(page, 'send')]);
});

test('the scrollbar', async ({ page, same }) => {
  const [bar, slider] = ['.xterm-scrollbar.xterm-vertical', '.xterm-scrollbar.xterm-vertical .xterm-slider'];
  await open(page);
  await write(page, LINES);
  const visible = async () => (await classes(page, bar)).filter((name) => /visible|fade/.test(name));
  same('far from the mouse', [await box(page, slider), await box(page, bar)]);
  await page.mouse.move(...await cell(page, 5, 3));
  await settle(page);
  same('near the mouse', await visible());
  const [left, , width, height] = await box(page, slider);
  const x = left + width / 2;
  const middle = async () => { const [, y] = await box(page, slider); return y + height / 2; };
  await page.mouse.move(x, await middle());
  await page.mouse.down();
  await settle(page);
  same('held', [await visible(), await classes(page, slider)]);
  await page.mouse.move(x, 70, { steps: 3 });
  await settle(page);
  same('dragged up', [await top(page), await box(page, slider)]);
  await page.mouse.move(x + 60, 100, { steps: 2 });
  await settle(page);
  same('beside it', await top(page));
  await page.mouse.up();
  await settle(page);
  same('let go', await classes(page, slider));
  await page.mouse.click(x, 34);
  await settle(page);
  same('a click above', [await top(page), await box(page, slider)]);
  await page.mouse.click(x, await middle(), { button: 'right' });
  same('the right button', [await top(page), await classes(page, slider)]);
  await page.mouse.move(700, 600);
  await settle(page, 600);
  same('left alone', await visible());
});

test('a scrollbar whose button was let go outside of the window', async ({ page, same }) => {
  const slider = '.xterm-scrollbar.xterm-vertical .xterm-slider';
  await open(page);
  await write(page, LINES);
  const [clientX, clientY] = [255, 150];
  await send(page, slider, 'pointer', 'pointerdown', { button: 0, buttons: 1, clientX, clientY, pointerId: 1 });
  await send(page, slider, 'pointer', 'pointermove', { buttons: 1, clientX, clientY: 120, pointerId: 1 });
  await settle(page);
  same('held', [await top(page), await classes(page, slider)]);
  await send(page, slider, 'pointer', 'pointermove', { buttons: 0, clientX, clientY: 60, pointerId: 1 });
  await settle(page);
  same('not any more', [await top(page), await classes(page, slider)]);
});

test('links', async ({ page, same }) => {
  await open(page);
  await write(page, 'see link-one and link-two\r\n\x1b]8;;https://example.com\x07named\x1b]8;;\x07 \x1b]8;;ftp://example.com\x07other\x1b]8;;\x07');
  await page.mouse.move(...await cell(page, 6, 0));
  await settle(page);
  same('the first', [await heard(page, 'enter', 'leave'), await classes(page, '.xterm-screen'), await styles(page, '.xterm-screen', 'cursor')]);
  same('it has a line', await picture(page));
  await page.mouse.move(...await cell(page, 18, 0));
  await settle(page);
  same('the second', await heard(page, 'enter', 'leave'));
  await page.mouse.click(...await cell(page, 19, 0));
  await settle(page);
  same('a click', await heard(page, 'open'));
  await page.mouse.move(...await cell(page, 2, 1));
  await settle(page);
  same('one of the program', await heard(page, 'enter', 'leave'));
  await page.mouse.move(...await cell(page, 8, 1));
  await settle(page);
  same('an address that is not of the web', await heard(page, 'enter', 'leave'));
  await page.mouse.move(...await cell(page, 6, 0));
  await settle(page);
  await heard(page);
  await page.mouse.move(700, 600);
  await settle(page);
  same('away', [await heard(page, 'enter', 'leave'), await classes(page, '.xterm-screen')]);
  same('no line any more', await picture(page));
});

test('links that are found later', async ({ page, same }) => {
  await open(page);
  await write(page, 'see link-one');
  await page.evaluate(() => window.terminal.findLinksLater());
  await page.mouse.move(...await cell(page, 6, 0));
  await settle(page);
  same('not yet', await heard(page, 'enter'));
  await page.evaluate(() => window.terminal.answer());
  same('now', await heard(page, 'enter'));
});

test.describe('fingers', () => {
  test.use({ hasTouch: true });

  test('scroll the history, and let it glide', async ({ page, same }) => {
    await open(page);
    await write(page, LINES);
    const touch = await fingers(page);
    const [x, y] = await cell(page, 5, 1);
    await touch('touchStart', [[1, x, y]]);
    for (let step = 1; step <= 4; step += 1) {
      await touch('touchMove', [[1, x, y + step * 16]]);
      await settle(page, 0);
    }
    const held = await top(page);
    // It holds still before it goes, so nothing glides.
    await page.waitForTimeout(200);
    await touch('touchEnd', []);
    await settle(page);
    same('as far as the finger', [held, await top(page)]);
    await touch('touchStart', [[1, x, y]]);
    for (let step = 1; step <= 5; step += 1) await touch('touchMove', [[1, x, y + step * 20]]);
    await touch('touchEnd', []);
    const start = await top(page);
    await expect.poll(() => top(page)).toBeLessThan(start);
    await touch('touchStart', [[1, 700, 600]]);
    await touch('touchEnd', []);
    await settle(page);
    const stopped = await top(page);
    await settle(page, 150);
    expect(await top(page)).toBe(stopped);
  });

  test('beside the terminal do nothing', async ({ page, same }) => {
    await open(page);
    await write(page, LINES);
    const touch = await fingers(page);
    await touch('touchStart', [[1, 700, 300]]);
    await touch('touchMove', [[1, 700, 400]]);
    await touch('touchEnd', []);
    await settle(page);
    same('the history', await top(page));
  });
});

test('no finger can touch this screen', async ({ page }) => {
  oursAlone('it asks for the listeners of our page');
  await pretend(page);
  await page.evaluate(() => {
    const names: string[] = [];
    Object.assign(window, { names });
    const add = document.addEventListener;
    document.addEventListener = (name: string, ...rest: [EventListener]) => { names.push(name); add.call(document, name, ...rest); };
  });
  const touches = await page.evaluate(() => 'ontouchstart' in window || navigator.maxTouchPoints > 0);
  await open(page);
  const names = await page.evaluate(() => (window as unknown as { names: string[] }).names);
  expect(names).toContain('mousedown');
  expect(names.includes('touchstart')).toBe(touches);
});
