/** Presses and drags of the mouse on both texts. */
import type { Page } from 'playwright/test';
import { expect, test } from '../../../../../scripts/port-page/test';
import { click, configure, drag, drawn, events, middleOf, open, pointAt, scrolls, seen, settled, size, state } from './helpers';

/** 100 lines. The fifth has words, tabs and letters of two bytes, the seventh is long, and some are new on the right. */
const lines = Array.from({ length: 100 }, (_, index) => `    item_${index}(first, second);`);
lines[4] = '\tlet größe = "Ünï"; // one  two';
lines[6] = `let long = "${'abcdefghi '.repeat(40)}";`;
lines[8] = '';
const original = lines.join('\n');
const modified = [...lines.slice(0, 10), 'added();', 'added_too();', ...lines.slice(10, 60), ...lines.slice(64)].join('\n');

/** A point beside another. */
const beside = ({ x, y }: { x: number; y: number }, across: number, down: number) => ({ x: x + across, y: y + down });

/** Waits until a text no longer scrolls by itself. */
async function scrolledUpTo(page: Page, isThere: (at: Awaited<ReturnType<typeof scrolls>>) => boolean) {
  await expect.poll(async () => isThere(await scrolls(page)), { timeout: 20_000 }).toBe(true);
  await drawn(page);
  await drawn(page);
}

test('one, two, three and four clicks', async ({ page, same }) => {
  await open(page, { original, modified });
  const word = await pointAt(page, 'modified', 5, 8);
  for (const clickCount of [1, 2, 3, 4]) {
    await click(page, word, { clickCount });
    same(`${clickCount} clicks`, await seen(page));
    same(`${clickCount} clicks select`, await state(page));
    // The next clicks do not count on.
    await click(page, await pointAt(page, 'modified', 1, 1));
  }
  await events(page);
  await click(page, beside(word, 2, 0));
  await click(page, beside(word, 4, 0));
  same('near an end of a letter', await state(page));
  await page.keyboard.down('Shift');
  await click(page, await pointAt(page, 'modified', 9, 1));
  same('with Shift', await state(page));
  await click(page, await pointAt(page, 'modified', 3, 9), { clickCount: 2 });
  same('two with Shift', await state(page));
  await page.keyboard.up('Shift');
  await click(page, beside(await pointAt(page, 'modified', 4, 20), 200, 0));
  same('right of a line', await state(page));
  same('told', await events(page));
});

test('presses beside the text', async ({ page, same }) => {
  await open(page, { original, modified });
  const numbers = await middleOf(page, '.editor.modified .line-numbers', 3);
  await click(page, numbers);
  same('on a number', await state(page));
  await page.keyboard.down('Shift');
  await click(page, beside(numbers, 0, 54));
  same('on a number with Shift', await state(page));
  await page.keyboard.up('Shift');
  await drag(page, numbers, beside(numbers, 0, 40));
  same('over numbers', await state(page));
  await click(page, numbers, { button: 'right' });
  same('on a number with the right button', await state(page));
  await click(page, beside(await pointAt(page, 'original', 2, 1), -6, 0));
  same('between a number and its line', await state(page));
  await click(page, beside(await middleOf(page, '.editor.original .line-numbers', 1), -22, 0));
  same('left of a number', await state(page));

  // They are as wide as the longest line.
  const slanted = { x: 250, y: (await middleOf(page, '.editor.original .diagonal-fill')).y };
  await click(page, beside(slanted, 0, -10));
  same('where lines are missing, above the middle', await state(page));
  await click(page, beside(slanted, 0, 10));
  same('where lines are missing, below the middle', await state(page));
  await drag(page, await pointAt(page, 'original', 9, 1), slanted);
  same('from above into missing lines', await state(page));
  await drag(page, await pointAt(page, 'original', 13, 4), slanted);
  same('from below into missing lines', await state(page));
  await click(page, beside(slanted, -215, 0));
  same('beside missing lines', await state(page));
  same('all of it', await seen(page));
  same('told', await events(page));
});

test('other buttons and other keys', async ({ page, same }) => {
  await open(page, { original, modified });
  const [from, to] = [await pointAt(page, 'modified', 2, 6), await pointAt(page, 'modified', 6, 14)];
  await page.keyboard.down('Alt');
  await drag(page, from, to);
  same('with Alt', await state(page));
  await click(page, await pointAt(page, 'modified', 12, 4));
  await page.keyboard.up('Alt');
  same('one more cursor', await seen(page));
  await page.keyboard.down('Alt');
  await page.keyboard.down('Shift');
  await drag(page, from, to);
  await page.keyboard.up('Shift');
  await page.keyboard.up('Alt');
  await settled(page);
  same('a block of columns', await seen(page));
  await click(page, from);

  await page.mouse.move(from.x, from.y);
  await page.mouse.down({ button: 'middle' });
  await page.mouse.move(to.x, to.y, { steps: 4 });
  await page.mouse.move(to.x + 200, to.y + 18, { steps: 2 });
  await page.mouse.up({ button: 'middle' });
  await settled(page);
  same('the middle button', await seen(page));

  await drag(page, from, to);
  await click(page, await pointAt(page, 'modified', 4, 8), { button: 'right' });
  same('the right button inside', await state(page));
  await click(page, await pointAt(page, 'modified', 14, 8), { button: 'right' });
  same('the right button outside', await state(page));
  await click(page, await pointAt(page, 'original', 3, 8), { button: 'right' });
  same('the right button on the other text', await state(page));
});

test('what ends a drag', async ({ page, same }) => {
  await open(page, { original, modified });
  const [from, on, to] = [await pointAt(page, 'original', 2, 6), await pointAt(page, 'original', 4, 9), await pointAt(page, 'original', 6, 14)];
  await drag(page, from, on, false);
  await page.keyboard.down('Shift');
  await page.mouse.move(to.x, to.y);
  await page.keyboard.up('Shift');
  same('Shift does not', await state(page));
  await page.keyboard.press('F9');
  await page.mouse.move(on.x, on.y);
  same('a key does', await state(page));
  await page.mouse.up();

  await drag(page, from, on, false);
  await page.mouse.down({ button: 'right' });
  await page.mouse.move(to.x, to.y);
  same('another button does', await state(page));
  await page.mouse.up({ button: 'right' });
  await page.mouse.up();

  await drag(page, from, on, false);
  await size(page, 940, 500);
  await page.mouse.move(to.x, to.y);
  same('another height does', await state(page));
  await page.mouse.up();
  await drag(page, from, on, false);
  await size(page, 930, 500);
  await page.mouse.move(to.x, to.y);
  same('another width does not', await state(page));
  await page.mouse.up();
});

test('a drag over the edges of a text', async ({ page, same }) => {
  await open(page, { original, modified });
  const from = await pointAt(page, 'modified', 7, 20);
  await drag(page, from, { x: 640, y: 660 }, false);
  await scrolledUpTo(page, ({ modified: [, down] }) => down === Math.round(down) && down > 1200);
  await settled(page);
  same('at the end', await state(page));
  await page.mouse.move(640, 20, { steps: 3 });
  await scrolledUpTo(page, ({ modified: [, down] }) => down === 0);
  same('at the start', await state(page));
  await page.mouse.move(from.x, from.y);
  await page.mouse.up();
  same('back where it began', await state(page));

  await drag(page, await pointAt(page, 'modified', 7, 30), beside(from, 700, 0), false);
  await scrolledUpTo(page, ({ modified: [across] }) => across > 1900);
  await settled(page);
  same('at the right end', await state(page));
  await page.mouse.move(490, from.y, { steps: 3 });
  await scrolledUpTo(page, ({ modified: [across] }) => across === 0);
  same('at the left end', await state(page));
  // From one side to the one above it goes on in the other direction.
  await page.mouse.move(640, 20);
  await drawn(page);
  await page.mouse.up();
  same('above the first line', await state(page));
});

test('a drag that nobody holds', async ({ page, same }) => {
  await open(page, { original, modified });
  const [from, to] = [await pointAt(page, 'original', 2, 6), await pointAt(page, 'original', 4, 9)];
  // A pointer the browser does not know cannot be kept, so the window hears it.
  await page.evaluate(([start, end]) => {
    const target = document.elementFromPoint(start.x, start.y);
    const told = { bubbles: true, cancelable: true, composed: true, view: window };
    const at = ({ x, y }: { x: number; y: number }) => ({ clientX: x, clientY: y });
    target?.dispatchEvent(new PointerEvent('pointerdown', { ...told, ...at(start), pointerId: 77, pointerType: 'mouse', button: 0, buttons: 1 }));
    target?.dispatchEvent(new MouseEvent('mousedown', { ...told, ...at(start), detail: 1, button: 0, buttons: 1 }));
    target?.dispatchEvent(new PointerEvent('pointermove', { ...told, ...at(end), pointerId: 77, pointerType: 'mouse', button: -1, buttons: 1 }));
  }, [from, to]);
  await drawn(page);
  same('it follows', await state(page));
  await page.mouse.move(to.x, to.y + 60);
  same('it ends with the button up', await state(page));
});

test('wrapped lines, and a short text', async ({ page, same }) => {
  await open(page, { original, modified: 'one\ntwo\n' });
  await click(page, { x: 640, y: 400 });
  same('below the last line', await state(page));
  await click(page, { x: 482, y: 400 });
  same('in the margin below the last line', await state(page));
  await click(page, { x: 640, y: 400 }, { button: 'right' });
  same('the right button below the last line', await state(page));
  await configure(page, { wraps: true });
  const from = await pointAt(page, 'original', 7, 80);
  await drag(page, from, beside(from, 40, 36));
  same('over the rows of a line', await seen(page));
  await click(page, from, { clickCount: 3 });
  same('three clicks on such a line', await state(page));
});
