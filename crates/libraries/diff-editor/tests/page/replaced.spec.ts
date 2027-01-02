/** What becomes of the marks at the cursor when the app puts another file into the diff. */
import type { Page } from 'playwright/test';
import { test } from '../../../../../scripts/port-page/test';
import { better, click, open, pointAt, replace, seen, settled, withoutWords } from './helpers';

const original = 'fn one() {\n        let first = 1;\n    let second = 2;\n    let third = 3;\n}\n';
const modified = 'fn one() {\n    let third = 4;\n    let other = first;\n}\n';
const others = { original: 'mod two;\nfn two() {\n  let first = 1; let x = 1;\n  let y = 1;\n}\n', modified: 'mod two;\nfn two() {\n  let first = 2; let x = 1;\n  let y = 1;\n}\n' };

const marks = (page: Page, side: 'original' | 'modified') => seen(page).then((now) => now[side].marks.filter((mark) => /wordHighlight/.test(mark)));

const words = (page: Page) => seen(page).then((now) => Object.fromEntries((['original', 'modified'] as const).map((side) => [side, {
  marks: now[side].marks.filter((mark) => /wordHighlight|bracket|selectionHighlight/.test(mark)), ruler: now[side].ruler,
}])));

/**
 * Better than the original: a word that was clicked is marked in its own text alone. Monaco goes on to mark the word that stands at that
 * place in each text that comes after it.
 */
const unmarked = (theirs: Awaited<ReturnType<typeof words>>) => Object.fromEntries(Object.entries(theirs).map(([side, text]) => [side, withoutWords(text)]));

for (const side of ['original', 'modified'] as const) {
  test(`a word was clicked in the ${side} text`, async ({ page, same }) => {
    await open(page, { original, modified });
    await click(page, await pointAt(page, side, 3, 6));
    same('clicked', await words(page));
    // As when another file is picked in the list beside the diff.
    await page.mouse.click(1100, 650);
    await settled(page);
    same('the focus is elsewhere', await words(page));
    await replace(page, { original: `${original}fn two() { let x = 1; }\n`, modified });
    better(same, 'the original is another', await words(page), unmarked);
    await page.waitForTimeout(800);
    better(same, 'later', await words(page), unmarked);
    await replace(page, { original, modified: `${modified}fn two() { let x = 1; }\n` });
    // Without the ruler: monaco often draws it before the lines are aligned, and leaves it so.
    better(same, 'both are others', [await marks(page, 'original'), await marks(page, 'modified')], () => [[], []]);
    await replace(page, others);
    better(same, 'another file', await words(page), unmarked);
    await page.evaluate(() => window.stage.focus('modified'));
    await settled(page);
    same('with the focus', await words(page));
    await replace(page, { original, modified });
    better(same, 'back again', await words(page), unmarked);
  });
}

test('a file is read again and the reader goes back to the place', async ({ page, same }) => {
  await open(page, { original, modified });
  await click(page, await pointAt(page, 'modified', 3, 6));
  await page.evaluate(() => window.stage.save());
  await page.evaluate((texts) => {
    window.stage.replace(...texts);
    window.stage.restore();
  }, [original, `use a;\n${modified}`, 'rust'] as [string, string, string]);
  await settled(page);
  better(same, 'with a line more', await seen(page), (theirs) => ({ ...theirs, original: withoutWords(theirs.original), modified: withoutWords(theirs.modified) }));
});

test('the new text is shorter than where the word was', async ({ page, same }) => {
  await open(page, { original, modified });
  await click(page, await pointAt(page, 'modified', 3, 20));
  same('clicked', await words(page));
  await replace(page, { original, modified: 'let a = 1;\nlet b' });
  same('a shorter text', await words(page));
  await replace(page, { original, modified: '' });
  same('no text', await words(page));
  await replace(page, { original, modified });
  better(same, 'the first one', await words(page), unmarked);
  await page.mouse.dblclick(...await pointAt(page, 'modified', 3, 20).then(({ x, y }) => [x, y] as const));
  await settled(page);
  same('selected', await words(page));
  await replace(page, { original, modified: `${modified}// more\n` });
  better(same, 'after it was selected', await words(page), unmarked);
  await click(page, await pointAt(page, 'modified', 4, 1));
  same('beside no word', await words(page));
  await replace(page, { original, modified });
  same('after that', await words(page));
});
