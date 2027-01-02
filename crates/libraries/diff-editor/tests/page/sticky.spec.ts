/** The lines that stay at the top while their block goes on. */
import type { Page } from 'playwright/test';
import { test } from '../../../../../scripts/port-page/test';
import { better, click, configure, drag, drawn, middleOf, open, replace, seen, settled, size, state, withCursorsOf } from './helpers';

/** Blocks in blocks, three deep, each deep one with ten lines. */
const block = (name: string) => [
  `mod ${name} {`,
  ...['first', 'second'].flatMap((inner) => [
    `    fn ${inner}(value: usize) {`,
    `        for step in 0..value {`,
    ...Array.from({ length: 10 }, (_, index) => `            work(${index}, "${inner}");`),
    '        }',
    '    }',
  ]),
  '}',
];
const lines = [...block('one'), ...block('two'), ...block('three')];
const original = lines.join('\n');
const modified = [...lines.slice(0, 20), '            added();', ...lines.slice(20)].join('\n');

const content = '.editor.modified .sticky-line-content';
const number = '.editor.modified .sticky-line-number';

/** What has the focus, and what is at the top. */
const kept = async (page: Page) => ({
  focus: await page.evaluate(() => {
    const active = document.activeElement;
    return active === document.body ? 'nothing' : [active?.className.replace(/ +/g, ' ').trim(), active?.getAttribute('data-sticky-line-index')];
  }),
  seen: await seen(page),
});

/** The left edge of a letter in a line that stays. */
const letter = (page: Page, row: number, index: number) => page.evaluate(([nth, before]) => {
  const walker = document.createTreeWalker(document.querySelectorAll('#stage .editor.modified .sticky-line-content')[nth], NodeFilter.SHOW_TEXT);
  let rest = before;
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    const length = node.textContent?.length ?? 0;
    if (rest < length) {
      const range = document.createRange();
      range.setStart(node, rest);
      range.setEnd(node, rest + 1);
      const box = range.getBoundingClientRect();
      return { x: box.left + 1, y: box.top + box.height / 2 };
    }
    rest -= length;
  }
  throw new Error('no such letter');
}, [row, index]);

const scrollTo = async (page: Page, down: number) => {
  await page.evaluate((to) => window.stage.scrollTo('modified', 0, to), down);
  await settled(page);
};

test('they come and go', async ({ page, same }) => {
  await open(page, { original, modified });
  // The blocks are looked for a while after the texts are there.
  await page.waitForTimeout(500);
  same('at the top', await seen(page));
  for (const down of [10, 90, 200, 236, 250, 262, 400, 520]) {
    await scrollTo(page, down);
    same(`scrolled by ${down}`, await seen(page));
  }
  // Better than the original: the cursor in the ruler takes the color of the new theme at once.
  const inLight = async (name: string) => better(same, name, await seen(page), (theirs) => withCursorsOf('light', theirs));
  await configure(page, { light: true });
  await inLight('light');
  await size(page, 760, 400);
  await inLight('in one');
  await configure(page, { stickyLines: false });
  await inLight('turned off');
  await configure(page, { stickyLines: true });
  await page.waitForTimeout(500);
  await settled(page);
  await inLight('turned on again');
  await replace(page, { original: modified, modified: original });
  await page.waitForTimeout(500);
  await scrollTo(page, 100);
  same('other texts', await seen(page));
});

test('a click goes to the line', async ({ page, same }) => {
  await open(page, { original, modified });
  await page.waitForTimeout(500);
  await scrollTo(page, 150);
  await click(page, await letter(page, 1, 8));
  same('on a word', { ...await state(page), ...await kept(page) });
  await scrollTo(page, 150);
  const first = await middleOf(page, content);
  await click(page, { x: first.x + 300, y: first.y });
  same('right of the line', await state(page));
  await scrollTo(page, 150);
  await click(page, await middleOf(page, number, 1));
  same('on a number', await state(page));
  await scrollTo(page, 150);
  await click(page, await letter(page, 0, 1), { button: 'right' });
  same('the right button', await state(page));
  await page.keyboard.down('Control');
  await click(page, await letter(page, 0, 1));
  await page.keyboard.up('Control');
  same('with Control', await state(page));
  const end = await letter(page, 0, 8);
  await click(page, { x: end.x + 60, y: end.y });
  same('behind the last letter', await state(page));
  await scrollTo(page, 150);
  await page.evaluate(() => document.querySelector('#stage .editor.modified .sticky-widget')?.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true })));
  await settled(page);
  same('on none of them', await state(page));
  const from = await middleOf(page, '.editor.modified .view-lines > .view-line', 8);
  await drag(page, from, await letter(page, 0, 4), false);
  same('dragged over them', await state(page));
  await page.mouse.up();
});

test('Shift goes to the end of a block', async ({ page, same }) => {
  await open(page, { original, modified });
  await page.waitForTimeout(500);
  await scrollTo(page, 150);
  const at = await letter(page, 1, 8);
  await page.mouse.move(at.x, at.y);
  await page.keyboard.down('Shift');
  await settled(page);
  same('the last line shows', await seen(page));
  await page.mouse.move((await letter(page, 0, 1)).x, (await letter(page, 0, 1)).y);
  await settled(page);
  same('of the other', await seen(page));
  await page.keyboard.up('Shift');
  await settled(page);
  same('the first line again', await seen(page));
  await page.mouse.move(at.x, at.y);
  await page.keyboard.down('Shift');
  await click(page, at);
  same('a click', await state(page));
  await page.mouse.move(at.x, at.y + 300);
  await scrollTo(page, 150);
  await settled(page);
  same('the pointer left', await seen(page));
  await page.keyboard.up('Shift');
});

test('by the keyboard', async ({ page, same }) => {
  await open(page, { original, modified });
  await page.waitForTimeout(500);
  await scrollTo(page, 150);
  const enter = () => page.evaluate(() => document.querySelector<HTMLElement>('#stage .editor.modified .sticky-line-content')?.focus());
  await enter();
  await drawn(page);
  same('the last one has the focus', await kept(page));
  for (const [step, key] of ['ArrowDown', 'ArrowUp', 'ArrowUp', 'ArrowUp', 'ArrowDown', 'x', 'Shift+ArrowDown'].entries()) {
    await page.keyboard.press(key);
    await drawn(page);
    same(`${step + 1}: ${key}`, (await kept(page)).focus);
  }
  await scrollTo(page, 236);
  same('scrolled to other lines', await kept(page));
  await page.keyboard.press('Enter');
  await settled(page);
  same('Enter', { ...await state(page), ...await kept(page) });
  await scrollTo(page, 150);
  await enter();
  await page.keyboard.press('Escape');
  await settled(page);
  same('Escape', { ...await state(page), ...await kept(page) });
  await enter();
  await scrollTo(page, 0);
  same('scrolled to where none are', await kept(page));
  await scrollTo(page, 150);
  await enter();
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await drawn(page);
  same('the focus went elsewhere', await kept(page));
});
