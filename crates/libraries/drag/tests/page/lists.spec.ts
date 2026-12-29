/** Sorting with the mouse: one list, lists beside each other, and which item or list the held one is over. */
import { test } from '../../../../../scripts/port-page/test';
import { drop, grab, heard, moveTo, open, press, pressPoint, pull, reach, seen, settled, tell } from './steps';

test('a row is dragged down over rows of other heights, and up again', async ({ page, same }) => {
  await open(page, 'rows');
  same('at rest', await seen(page));
  await grab(page, 'b');
  same('held', await seen(page));
  for (const [step, by] of [30, 30, 60, -90, -90].entries()) {
    await pull(page, 3, by);
    same(`after step ${step}`, await seen(page));
  }
  await drop(page);
  same('dropped', await seen(page));
  same('heard', await heard(page));
});

test('an item of a list that runs across moves by parts of a pixel', async ({ page, same }) => {
  await open(page, 'across');
  await grab(page, 'a');
  await pull(page, 70.5, 2.25);
  same('over the next', await seen(page));
  await pull(page, 200, 0);
  same('over the last', await seen(page));
  await drop(page);
  same('dropped', await seen(page));
  same('heard', await heard(page));
});

test('a press is a drag only past its distance', async ({ page, same }) => {
  await open(page, 'far');
  const { x, y } = await pressPoint(page, 'a');
  await moveTo(page, x, y);
  await page.mouse.down();
  await moveTo(page, x, y + 20);
  await settled(page);
  same('at the distance', [await seen(page), await heard(page)]);
  await page.mouse.up();
  await settled(page);
  await moveTo(page, x, y);
  await page.mouse.down();
  await moveTo(page, x, y + 20.5);
  await moveTo(page, x, y + 45);
  await settled(page);
  same('past it', await seen(page));
  await drop(page);
  same('heard', await heard(page));
});

test('Escape before the distance does nothing, and a cancel gives the press up', async ({ page, same }) => {
  await open(page, 'far');
  const { x, y } = await pressPoint(page, 'a');
  await moveTo(page, x, y);
  await page.mouse.down();
  await moveTo(page, x, y + 10);
  await page.keyboard.press('Escape');
  await moveTo(page, x, y + 60);
  await settled(page);
  same('after Escape', [await seen(page), await heard(page)]);
  await page.mouse.up();
});

test('a list that rests still keeps its place and its order', async ({ page, same }) => {
  await open(page, 'still');
  await grab(page, 'a');
  await pull(page, 0, 50);
  same('held', await seen(page));
  await drop(page);
  same('dropped', await seen(page));
});

test('an item that may not be dragged or dropped on stays out of it', async ({ page, same }) => {
  await open(page, 'traits');
  await grab(page, 'b');
  same('a locked one', [await seen(page), await heard(page)]);
  await page.mouse.up();
  await grab(page, 'c');
  same('a fixed one', [await seen(page), await heard(page)]);
  await page.mouse.up();
  await grab(page, 'a');
  for (const step of [1, 2, 3, 4]) {
    await pull(page, 0, 48);
    same(`past ${step}`, await seen(page));
  }
  await tell(page, 'traits b');
  same('one is unlocked meanwhile', await seen(page));
  await drop(page);
  same('dropped', [await seen(page), await heard(page)]);
  await grab(page, 'd');
  await pull(page, 0, -48);
  same('a closed one is held', await seen(page));
  await drop(page);
  same('it is dropped', [await seen(page), await heard(page)]);
});

for (const scene of ['corners', 'pointer', 'covers']) {
  test(`the rule "${scene}" says which list and which item it is over`, async ({ page, same }) => {
    await open(page, scene);
    await grab(page, 'a');
    for (const [step, [x, y]] of [[10, 46], [60, 0], [120, 4], [0, 80], [0, 260]].entries()) {
      await pull(page, x, y);
      same(`after step ${step}`, await seen(page));
    }
    await pull(page, 0, -290);
    same('back', await seen(page));
    await drop(page);
    same('dropped', [await seen(page), await heard(page)]);
  });
}

test('a card and a column of a board are sorted by the same rules', async ({ page, same }) => {
  await open(page, 'board');
  same('at rest', await seen(page));
  await grab(page, 'a');
  await pull(page, 0, 60);
  same('a card in its column', await seen(page));
  await pull(page, 196, 0);
  same('a card over the next column', await seen(page));
  await pull(page, 196, 0);
  same('a card over an empty column', await seen(page));
  await drop(page);
  same('the card is dropped', [await seen(page), await heard(page)]);
  await grab(page, 'column:doing');
  await pull(page, -150, 3);
  same('a column', await seen(page));
  await drop(page);
  same('the column is dropped', [await seen(page), await heard(page)]);
});

test('a press on an item in a whole column takes the item alone', async ({ page, same }) => {
  await open(page, 'whole columns');
  await grab(page, 'a');
  await pull(page, 0, 45);
  same('the item', await seen(page));
  await drop(page);
  const { x, y } = await pressPoint(page, 'column:left');
  await moveTo(page, x, y + 45);
  await page.mouse.down();
  await moveTo(page, x + 10, y + 45);
  await moveTo(page, x + 190, y + 45);
  await settled(page);
  same('the column', await seen(page));
  await drop(page);
  same('dropped', [await seen(page), await heard(page)]);
});

test('a press on an item of an area within an item takes the inner one alone', async ({ page, same }) => {
  await open(page, 'area in area');
  await grab(page, 'x');
  await pull(page, 0, 30);
  same('the inner item', [await seen(page), await heard(page)]);
  await drop(page);
  same('it is dropped', [await seen(page), await heard(page)]);
  await reach(page, 'y');
  await press(page, 'Space', 'ArrowDown', 'Space');
  same('by keyboard', [await seen(page), await heard(page)]);
  await grab(page, 'a');
  await pull(page, 0, 100);
  same('the outer item', [await seen(page), await heard(page)]);
  await drop(page);
  same('dropped', [await seen(page), await heard(page)]);
});

test('a press that its button refuses, or with another button, is no drag', async ({ page, same }) => {
  await open(page, 'inner buttons');
  const refuses = await page.locator('.refuses').boundingBox();
  if (!refuses) throw new Error('no button');
  await moveTo(page, refuses.x + 5, refuses.y + 5);
  await page.mouse.down();
  await pull(page, 0, 50);
  same('refused', [await seen(page), await heard(page)]);
  await page.mouse.up();
  const { x, y } = await pressPoint(page, 'c');
  await moveTo(page, x, y);
  await page.mouse.down({ button: 'right' });
  await pull(page, 0, -50);
  same('the right button', [await seen(page), await heard(page)]);
  await page.mouse.up({ button: 'right' });
});

test('a grip drags its row, and the rest of the row does not', async ({ page, same }) => {
  await open(page, 'grips');
  const row = await page.locator('[data-id=c]').boundingBox();
  if (!row) throw new Error('no row');
  await moveTo(page, row.x + 100, row.y + 30);
  await page.mouse.down();
  await pull(page, 0, -50);
  same('beside the grip', [await seen(page), await heard(page)]);
  await page.mouse.up();
  await grab(page, 'c');
  await pull(page, 0, -50);
  same('on the grip', await seen(page));
  await drop(page);
  same('dropped', [await seen(page), await heard(page)]);
});

test('the click after a drop goes nowhere, and the next one arrives', async ({ page, same }) => {
  await open(page, 'rows');
  await page.evaluate(() => {
    const list = document.querySelector('.list') as HTMLElement;
    list.addEventListener('click', () => { list.dataset.clicks = `${Number(list.dataset.clicks ?? 0) + 1}`; });
  });
  const clicks = () => page.locator('.list').getAttribute('data-clicks');
  await grab(page, 'a');
  await pull(page, -6, 10);
  await drop(page);
  same('after the drop', await clicks());
  await page.mouse.down();
  await page.mouse.up();
  same('after a click', await clicks());
});

test('a drag selects no text, and stops the menu and the drag of the browser', async ({ page, same }) => {
  await open(page, 'rows');
  const stopped = (name: string) => page.evaluate((event) => !window.dispatchEvent(new Event(event, { cancelable: true })), name);
  const selected = () => page.evaluate(() => String(getSelection()));
  const select = () => page.evaluate(() => getSelection()?.selectAllChildren(document.querySelector('.list') as Element));
  await select();
  await grab(page, 'b');
  same('selected at the start', await selected());
  await select();
  await settled(page);
  same('selected meanwhile', await selected());
  same('stopped', [await stopped('contextmenu'), await stopped('dragstart')]);
  await drop(page);
  same('stopped after it', [await stopped('contextmenu'), await stopped('dragstart')]);
});
