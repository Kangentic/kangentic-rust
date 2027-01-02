/** What a diff looks like from its first moment on, in the fonts, themes and options the app can ask for. */
import { expect, test } from '../../../../../scripts/port-page/test';
import { better, click, configure, FONT_WITHOUT_ARROW, open, pointAt, replace, seen, withCursorsOf, withoutWords } from './helpers';

const original = 'fn one() {\n        let first = 1;\n\t  \tlet second = 2;   \n    let third = 3;\n}\n';
const modified = 'fn one() {\n    let third = 4;\n}\n';

test('no indent stands out before the cursor was moved', async ({ page, same }) => {
  await open(page, { original, modified });
  same('at first', await seen(page));
  await click(page, await pointAt(page, 'original', 2, 12));
  same('after a click', await seen(page));
  await replace(page, { original: `${original}fn two() {}\n`, modified });
  // Better than the original: no word of the new text is marked for the one that was clicked in the old.
  better(same, 'with other texts', await seen(page), (theirs) => ({ ...theirs, original: withoutWords(theirs.original) }));
});

for (const font of ['StageFont', FONT_WITHOUT_ARROW]) {
  test(`blanks of deleted lines in ${font}`, async ({ page, same }) => {
    await open(page, { original, modified, options: { sideBySide: false, font } });
    const pieces = await page.evaluate(() => [...document.querySelectorAll('#stage .view-lines .view-line')].flatMap((row) => [...row.querySelectorAll(':scope > span > span')].filter((piece) => /[\u00b7\u2192\uffeb]/.test(piece.textContent ?? '')).map((piece) => {
      const { left, width } = piece.getBoundingClientRect();
      return [piece.textContent, piece.className.split(' ')[0], (piece as HTMLElement).style.width, left, width];
    })));
    expect(pieces.length).toBeGreaterThan(3);
    same('each piece', pieces);
    same('all of it', await seen(page));
  });
}

test('the options of a person', async ({ page, same }) => {
  await open(page, { original, modified, options: { light: true } });
  same('light', await seen(page));
  // Better than the original: the cursor in the ruler takes the color of the new theme at once.
  const inDark = async (name: string) => better(same, name, await seen(page), (theirs) => withCursorsOf('dark', theirs));
  await configure(page, { light: false });
  await inDark('dark');
  await configure(page, { ignoreTrimWhitespace: true });
  await inDark('blanks at the ends do not count');
  await configure(page, { legacy: true });
  await inDark('compared in the older way');
  await configure(page, { stickyLines: false, wraps: true });
  await inDark('wrapped');
});
