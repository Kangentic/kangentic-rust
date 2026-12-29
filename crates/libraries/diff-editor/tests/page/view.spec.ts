/** Both texts side by side and in one, and how they go along with each other. */
import { expect, test } from '../../../../../scripts/port-page/test';
import { configure, drag, events, open, pointAt, scrolls, seen, selected, settled } from './helpers';

/** 90 lines with a changed one, two new ones, three that are gone, and one that is longer than its side is wide. */
const lines = Array.from({ length: 30 }, (_, index) => [`fn part_${index}(count: usize) -> usize {`, `    count * ${index} // times`, '}']).flat();
const original = lines.join('\n');
const modified = [
  ...lines.slice(0, 4), '    count + 1 // plus', '}', ...lines.slice(6, 9), 'const FIRST: &str = "one";', 'const SECOND: &str = "two";',
  ...lines.slice(9, 15), ...lines.slice(18, 24), `// ${'a long line '.repeat(20)}`, ...lines.slice(24),
].join('\n');

test('two texts are read, selected, scrolled, and shown in one', async ({ page, same }) => {
  await open(page, { original, modified });
  for (const side of ['original', 'modified'] as const) {
    const { x, y } = await pointAt(page, side, 8, 11);
    await page.mouse.click(x, y);
  }
  await settled(page);
  same('at first', await seen(page));
  same('changes', await page.evaluate(() => window.stage.changeCount()));
  await events(page);

  await drag(page, await pointAt(page, 'modified', 2, 5), await pointAt(page, 'modified', 5, 14));
  same('dragged over', await selected(page, 'modified'));
  same('with a selection', await seen(page));
  same('told of the press', await events(page));

  await page.mouse.wheel(0, 300);
  await expect.poll(async () => (await scrolls(page)).modified[1]).toBeGreaterThan(0);
  await settled(page);
  same('scrolled down', await scrolls(page));
  same('further down', await seen(page));

  await configure(page, { sideBySide: false });
  same('in one', await seen(page));
});
