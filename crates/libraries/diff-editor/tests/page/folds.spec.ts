/** The unchanged lines that are hidden, and the bars that show them. */
import { test } from '../../../../../scripts/port-page/test';
import { click, configure, middleOf, open, pointAt, replace, scrolls, seen, settled, state } from './helpers';

/** 160 lines. One is changed near the start, one is new in the middle, and two are gone near the end. */
const lines = Array.from({ length: 160 }, (_, index) => `let value_${index} = ${index} * 7;`);
const original = lines.join('\n');
const modified = [...lines.slice(0, 30), 'let other = 1;', ...lines.slice(31, 90), 'let new_one = 2;', ...lines.slice(90, 130), ...lines.slice(132)].join('\n');

const bar = (side: string, part: string) => `.editor.${side} .diff-hidden-lines-widget ${part}`;

test('hidden lines are shown by their bars, side by side', async ({ page, same }) => {
  await open(page, { original, modified });
  await configure(page, { hideUnchanged: true });
  same('hidden', await seen(page));

  await click(page, await middleOf(page, bar('modified', '.top')), { button: 'right' });
  same('the right button does nothing', await seen(page));
  await click(page, await middleOf(page, bar('modified', '.top'), 1));
  same('more above', await seen(page));
  await click(page, await middleOf(page, bar('original', '.bottom')));
  same('more below', await seen(page));

  const top = await middleOf(page, bar('original', '.top'));
  await page.mouse.move(top.x, top.y);
  await page.mouse.down();
  await settled(page);
  same('an end is held', await seen(page));
  await page.mouse.move(top.x + 3, top.y + 58, { steps: 4 });
  await settled(page);
  same('it is dragged down', await seen(page));
  await page.mouse.move(top.x, top.y - 400, { steps: 4 });
  await settled(page);
  same('it is dragged above its start', await seen(page));
  await page.mouse.move(top.x, top.y + 40, { steps: 4 });
  await page.mouse.up();
  await settled(page);
  same('it is let go', await seen(page));
});

test('the lower end of a bar is dragged', async ({ page, same }) => {
  await open(page, { original, modified });
  await configure(page, { hideUnchanged: true });
  const bottom = await middleOf(page, bar('modified', '.bottom'), 1);
  await page.mouse.move(bottom.x, bottom.y);
  await page.mouse.down();
  await page.mouse.move(bottom.x, bottom.y - 1);
  await page.mouse.move(bottom.x, bottom.y - 95, { steps: 5 });
  await settled(page);
  same('the lower end is dragged up', await seen(page));
  await page.mouse.move(bottom.x, bottom.y - 60, { steps: 2 });
  await page.mouse.up();
  await settled(page);
  same('the lower end is let go', await seen(page));
});

test('all lines of a bar are shown and hidden again', async ({ page, same }) => {
  await open(page, { original, modified });
  await configure(page, { hideUnchanged: true });
  await click(page, await middleOf(page, bar('modified', '.default-control'), 1));
  same('by its button', await seen(page));
  await click(page, await middleOf(page, '.editor.original .fold-unchanged'), { button: 'right' });
  same('the right button hides nothing', await state(page));
  await click(page, await middleOf(page, '.editor.original .fold-unchanged'));
  same('hidden by the sign', await seen(page));
  await click(page, await middleOf(page, bar('original', '.content-row span')), { clickCount: 2 });
  same('by its text', await seen(page));
  await click(page, await middleOf(page, '.editor.original .fold-unchanged'));
  same('hidden once more', await seen(page));

  await page.evaluate(() => window.stage.select('modified', 60, 3, 62, 5));
  await settled(page);
  same('a selection shows its lines', await seen(page));
  await page.evaluate(() => window.stage.select('original', 12, 1, 12, 4));
  await settled(page);
  same('and so on the left', await seen(page));
  const { x, y } = await pointAt(page, 'modified', 29, 2);
  await click(page, { x, y });
  await page.keyboard.press('Control+End');
  await settled(page);
  same('at the end', await seen(page));
  await page.keyboard.press('Shift+PageUp');
  await settled(page);
  same('a page up', await seen(page));

  await replace(page, { original: lines.slice(20).join('\n'), modified: `${lines.slice(20, 100).join('\n')}\nlast` });
  const other = await seen(page);
  // Monaco draws its ruler again or not, by what comes first in the same frame.
  for (const side of [other.original, other.modified]) side.ruler = [];
  same('other texts', other);
  await configure(page, { hideUnchanged: false });
  same('nothing is hidden', await seen(page));
});

test('a press selects up to a hidden line', async ({ page, same }) => {
  await open(page, { original, modified });
  await configure(page, { hideUnchanged: true });
  const { x, y } = await middleOf(page, '.editor.modified .line-numbers', 6);
  await click(page, { x, y });
  same('on a number', await seen(page));
  const text = await pointAt(page, 'original', 28, 6);
  await click(page, text, { clickCount: 3 });
  same('three times', await seen(page));
});

test('hidden lines with both texts in one', async ({ page, same }) => {
  await open(page, { original, modified, options: { sideBySide: false } });
  await configure(page, { hideUnchanged: true });
  same('hidden', await seen(page));
  await click(page, await middleOf(page, bar('original', '.bottom'), 1));
  same('more below', await seen(page));
  await click(page, await middleOf(page, bar('modified', '.bottom')));
  same('more below the first', await seen(page));
  const { x, y } = await middleOf(page, bar('modified', '.top'), 1);
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x, y + 77, { steps: 4 });
  await page.mouse.up();
  await settled(page);
  same('dragged', await seen(page));
  await configure(page, { sideBySide: true });
  same('side by side again', await seen(page));
  await configure(page, { wraps: true, stickyLines: false });
  same('wrapped', await seen(page));
});

test('what stays when lines are hidden', async ({ page, same }) => {
  await open(page, { original, modified });
  await page.evaluate(() => window.stage.scrollTo('modified', 0, 1000));
  await settled(page);
  await configure(page, { hideUnchanged: true });
  same('scrolled before', await seen(page));
  await page.mouse.move(700, 300);
  await page.mouse.wheel(0, 200);
  await settled(page);
  same('scrolled after', await scrolls(page));
  await click(page, await middleOf(page, bar('modified', '.bottom')));
  same('more below', await seen(page));

  await replace(page, { original, modified: original });
  same('texts without a change', await seen(page));
});
