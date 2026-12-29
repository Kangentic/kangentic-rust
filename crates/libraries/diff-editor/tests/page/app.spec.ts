/** What the app asks of the viewer, and texts of all kinds. */
import type { Page } from 'playwright/test';
import { test } from '../../../../../scripts/port-page/test';
import { click, configure, drag, drawn, FONT, middleOf, open, pointAt, replace, scrolls, seen, settled, size, state } from './helpers';

const lines = Array.from({ length: 120 }, (_, index) => `item_${index}(first, second);`);
const original = lines.join('\n');
const modified = [...lines.slice(0, 10), 'added();', ...lines.slice(10, 80), ...lines.slice(83)].join('\n');

/** What the viewer says of itself without being looked at. */
const said = (page: Page) => page.evaluate(() => (['original', 'modified'] as const).map((side) => ({
  lines: window.stage.lineCount(side), sizes: window.stage.sizes(side), visible: window.stage.visibleLines(side),
  tops: [1, 12, 90, 500].map((line) => window.stage.lineTop(side, line)), places: [1, 12, 90].map((line) => window.stage.place(side, line)),
})));

test('marks and texts of the app', async ({ page, same }) => {
  await open(page, { original, modified });
  same('said at first', await said(page));
  await page.evaluate(() => window.stage.mark('modified', 3, 6));
  await settled(page);
  same('marked', await seen(page));
  await page.evaluate(() => {
    window.stage.mark('modified', 0, 0);
    window.stage.mark('original', 2, 2);
    window.stage.annotate('original', Array.from({ length: 120 }, (_, index) => `abc${index % 10}def  Somebody `), true);
  });
  await settled(page);
  same('annotated', await seen(page));
  const note = await middleOf(page, '.editor.original .blame-gutter-annotation', 3);
  await click(page, note);
  same('a press on such a text', await state(page));
  await drag(page, note, { x: note.x + 200, y: note.y + 36 });
  same('a drag from there', await state(page));
  await page.evaluate(() => window.stage.annotate('original', [], false));
  await settled(page);
  same('taken away', await seen(page));
});

test('texts of the app in wrapped lines', async ({ page, same }) => {
  const long = [original, 'word '.repeat(100)].join('\n');
  await open(page, { original: `${'word '.repeat(60)}\n${long}`, modified: `${'word '.repeat(60)}\n${long}`, options: { wraps: true } });
  await page.evaluate(() => window.stage.annotate('modified', ['abc0def  Somebody ', 'abc0def  Somebody Else '], false));
  await settled(page);
  same('annotated', await seen(page));
});

test('where things are, and going there', async ({ page, same }) => {
  await open(page, { original, modified });
  const spots = await page.evaluate(() => {
    const found: string[] = [];
    for (const side of ['original', 'modified'] as const) {
      const box = document.querySelector(`#stage .editor.${side}`)?.getBoundingClientRect();
      if (!box) throw new Error('no such text');
      for (const x of [3, 20, 45, 120, box.width - 5]) {
        for (const y of [9, 190, 200, 209, 400]) found.push(`${side} ${x} ${y} ${window.stage.spot(side, box.left + x, box.top + y)}`);
      }
    }
    found.push(window.stage.spot('original', 5, 5), window.stage.spot('original', -50, 5));
    return found;
  });
  same('spots', spots);
  for (const line of [60, 1, 500]) {
    await page.evaluate((to) => window.stage.showInCenter('modified', to), line);
    await settled(page);
    same(`line ${line} in the middle`, await scrolls(page));
  }
  await page.evaluate(() => window.stage.scrollTo('original', 0, 700));
  await settled(page);
  same('scrolled', await said(page));
  await page.evaluate(() => window.stage.selectAll('original'));
  await settled(page);
  same('all is selected', await seen(page));
  await page.evaluate(() => window.stage.focus('modified'));
  await drawn(page);
  same('the other has the focus', await state(page));
  await page.evaluate(() => window.stage.alignAgain());
  await settled(page);
  same('aligned again', await seen(page));
  await page.evaluate(() => {
    const box = document.querySelector<HTMLElement>('#stage');
    if (box) box.style.width = '1000px';
    window.stage.fit();
  });
  same('it fits at once', await said(page));
  await settled(page);
});

test('back to where the reader was', async ({ page, same }) => {
  await open(page, { original, modified });
  await configure(page, { hideUnchanged: true });
  await page.evaluate(() => {
    window.stage.select('modified', 60, 2, 62, 5);
    window.stage.scrollTo('modified', 0, 300);
  });
  await settled(page);
  const there = await seen(page);
  same('there', there);
  await page.evaluate(() => window.stage.save());
  await configure(page, { hideUnchanged: false });
  await page.evaluate(() => {
    window.stage.select('modified', 1, 1, 1, 1);
    window.stage.scrollTo('modified', 0, 0);
  });
  await settled(page);
  await configure(page, { hideUnchanged: true });
  same('elsewhere', await seen(page));
  await page.evaluate(() => window.stage.restore());
  await settled(page);
  same('back', await seen(page));
  await configure(page, { hideUnchanged: false });
  await page.evaluate(() => {
    window.stage.scrollTo('modified', 0, 1205);
    window.stage.save();
    window.stage.scrollTo('modified', 0, 10);
    window.stage.restore();
  });
  await settled(page);
  same('back in the middle of a row', await scrolls(page));
});

test('the lines in view beside hidden ones', async ({ page, same }) => {
  await open(page, { original, modified });
  await configure(page, { hideUnchanged: true });
  await size(page, 940, 300);
  const visible = () => page.evaluate(() => (['original', 'modified'] as const).map((side) => window.stage.visibleLines(side)));
  same('at the top', await visible());
  for (const down of [60, 130, 200, 5000]) {
    await page.evaluate((to) => window.stage.scrollTo('modified', 0, to), down);
    await settled(page);
    same(`from ${down} down`, await visible());
  }
});

test('the width of a tab in another file', async ({ page, same }) => {
  const by = (blanks: number) => ['fn one() {', `${' '.repeat(blanks)}let a = 1;`, `${' '.repeat(blanks)}if a {`, `${' '.repeat(2 * blanks)}two();`, `${' '.repeat(blanks)}}`, '\tlet b = 2;', '}'].join('\n');
  await open(page, { original: by(4), modified: `${by(4)}\n` });
  await replace(page, { original: by(2), modified: `${by(2)}\n` });
  same('as wide as before', await seen(page));
  await configure(page, { ignoreTrimWhitespace: true });
  same('nor by another way to compare', await seen(page));
  // Another look of the texts after that guesses it again.
  await configure(page, { wraps: true });
  same('guessed again', await seen(page));
  await configure(page, { wraps: false });
  same('and kept', await seen(page));
});

test('made wider by hand', async ({ page, same }) => {
  const isSideBySide = () => page.evaluate(() => document.querySelector('#stage .monaco-diff-editor')?.classList.contains('side-by-side'));
  await open(page, { original, modified });
  await size(page, 800, 560);
  await page.mouse.move(1100, 650);
  await page.mouse.down();
  for (const width of [850, 920, 960]) await size(page, width, 560);
  same('while it is dragged', await isSideBySide());
  await page.mouse.up();
  await settled(page);
  same('it stays inline', await seen(page));
  await page.evaluate(() => window.stage.rearm());
  await settled(page);
  same('until it is asked', await isSideBySide());

  await size(page, 800, 560);
  await page.setViewportSize({ width: 1100, height: 700 });
  await page.setViewportSize({ width: 1150, height: 700 });
  await size(page, 950, 560);
  same('with the window', await isSideBySide());
  await configure(page, { sideBySide: false });
  await configure(page, { sideBySide: true });
  same('another choice', await isSideBySide());
  // The button is held for longer than a change counts.
  await page.mouse.move(1100, 650);
  await page.mouse.down();
  await size(page, 800, 560);
  await page.waitForTimeout(500);
  await size(page, 950, 560);
  same('held for long', await isSideBySide());
  await page.mouse.up();
  await size(page, 800, 560);
  await size(page, 950, 560);
  same('let go before', await isSideBySide());
});

/** The hatched rows without how wide they are. Monaco says so once, and with a fast comparison that is before it knows its long lines. */
const withoutHatchWidth = (now: Awaited<ReturnType<typeof seen>>) => JSON.parse(JSON.stringify(now).replace(/"(\d+ \d+) \d+ (\d+ \| [^"]*diagonal-fill)/g, '"$1 $2')) as typeof now;

test('texts of all kinds', async ({ page, same }) => {
  const long = 'abc def '.repeat(60);
  const kinds = {
    'long lines': [`${long}1\nend`, `${long}2\nend\n${long}`],
    'nothing at all': ['', ''],
    'nothing on the left': ['', 'one\ntwo'],
    'nothing on the right': ['one\ntwo\n', ''],
    'right to left': ['\u05e9\u05dc\u05d5\u05dd \u05e2\u05d5\u05dc\u05dd\nabc\n\u05d0\u05d1\u05d2 abc \u05d3\u05d4\u05d5\n', '\u05e9\u05dc\u05d5\u05dd \u05e2\u05d5\u05dc\u05dd\nabd\n\u05d0\u05d1\u05d2 abd \u05d3\u05d4\u05d5\n'],
    // No box around a character on the left: 'it is opened out of sight' has that.
    'letters of other widths': ['\u6f22\u5b57 and \ud83d\ude00 more\n  \t \n', '\u6f22\u5b57 or \ud83d\ude00 more\n  \t  \u00a0\n\n'],
  } as const;
  for (const [name, [left, right]] of Object.entries(kinds)) {
    await open(page, { original: left, modified: right, language: 'plaintext' });
    same(name, withoutHatchWidth(await seen(page)));
    await page.evaluate(() => {
      window.stage.focus('modified');
      const last = window.stage.lineCount('modified');
      window.stage.select('modified', 1, 3, last, 200);
    });
    await settled(page);
    same(`${name}, selected`, withoutHatchWidth(await seen(page)));
    await configure(page, { sideBySide: false });
    same(`${name}, in one`, withoutHatchWidth(await seen(page)));
  }
});

for (const inlineWhenNarrow of [true, false]) {
  // The app's viewer is made in a box that has no width yet.
  test(`it is opened out of sight, and ${inlineWhenNarrow ? 'can' : 'cannot'} be inline when narrow`, async ({ page, same }) => {
    await open(page, { original, modified });
    const hiding = await page.addStyleTag({ content: '#stage { display: none; }' });
    await page.evaluate(([font, narrow]) => window.stage.open('one \u00a0 \u200b two\nthree\n', 'one \u00a0 \u200b 2\nthree\n', 'plaintext', { font, inlineWhenNarrow: narrow }), [FONT, inlineWhenNarrow] as const);
    await hiding.evaluate((style) => (style as HTMLStyleElement).remove());
    await settled(page);
    same('shown', await seen(page));
    await configure(page, { sideBySide: false });
    same('in one', await seen(page));
    await configure(page, { sideBySide: true });
    same('side by side again', await seen(page));
  });
}

test('places in long and in mixed lines', async ({ page, same }) => {
  const long = 'abc def '.repeat(60);
  const mixed = `\u05e9\u05dc\u05d5\u05dd abc \u05e2\u05d5\u05dc\u05dd ${'\u6f22 '.repeat(20)}`;
  await open(page, { original: `${long}\n${mixed}\n\u05e9\u05dc\u05d5\u05dd \u05e2\u05d5\u05dc\u05dd\n   \n`, modified: `${long}!\n${mixed}!\n`, language: 'plaintext' });
  await page.evaluate(() => window.stage.scrollTo('original', 2000, 0));
  await settled(page);
  const at = await pointAt(page, 'original', 1, 360);
  await click(page, at);
  same('far to the right', await state(page));
  await page.keyboard.press('End');
  await settled(page);
  same('at the end', await seen(page));
  await page.keyboard.press('Shift+Home');
  await settled(page);
  same('selected', await seen(page));
  for (const [line, across] of [[2, 80], [2, 130], [3, 80], [3, 100], [3, 370], [4, 68], [4, 200]] as const) {
    const { y } = await pointAt(page, 'original', line, 1);
    await click(page, { x: across, y });
    same(`line ${line} at ${across}`, await seen(page).then((now) => now.original.cursors));
    same(`line ${line} at ${across}, the place`, (await state(page)).original.places);
  }
  await page.evaluate(() => window.stage.select('original', 2, 2, 2, 14));
  await settled(page);
  same('both directions are selected', await seen(page));
});

test('a line that is too long to be drawn whole', async ({ page, same }) => {
  const long = 'abcdefghi '.repeat(1100);
  await open(page, { original: long, modified: `${long}!`, language: 'plaintext' });
  await page.evaluate(() => window.stage.focus('modified'));
  await page.keyboard.press('End');
  await settled(page);
  same('at its end', await seen(page).then((now) => [now.modified.sizes, now.modified.cursors, now.modified.sliders]));
  await page.keyboard.press('Shift+Home');
  await settled(page);
  same('selected', await seen(page).then((now) => [now.modified.sizes, now.modified.cursors, now.modified.marks]));
});

test('colors a text names', async ({ page, same }) => {
  const css = ['a { color: #ff0000; }', 'b { background: rgb(0, 128, 0) }', 'c { color: #00f8 }'];
  await open(page, { original: css.join('\n'), modified: [...css, 'd { color: #ff0000 }'].join('\n'), language: 'css' });
  await page.waitForTimeout(500);
  await settled(page);
  const squares = () => page.evaluate(() => [...document.querySelectorAll('#stage .colorpicker-color-decoration')].map((square) => {
    const { left, top, width, height } = square.getBoundingClientRect();
    return [Math.round(left), Math.round(top), Math.round(width), Math.round(height), getComputedStyle(square, '::before').backgroundColor, getComputedStyle(square).backgroundColor].join(' ');
  }).sort());
  same('squares', await squares());
});

test('colored at once, and in pieces', async ({ page, same }) => {
  const many = Array.from({ length: 9000 }, (_, index) => `let value_${index} = "text ${index}"; // note`);
  await open(page, { original: 'fn one() {}', modified: 'fn one() {}' });
  await page.evaluate(([left, right]) => {
    window.stage.replace(left, right, 'rust');
    window.stage.colorNow('modified');
    window.stage.colorNow('modified');
  }, [many.join('\n'), many.filter((_, index) => index % 1000 !== 5).join('\n')] as const);
  await settled(page);
  same('all of them', await seen(page));
});

test('it goes away while it works', async ({ page, same }) => {
  await open(page, { original, modified });
  await page.mouse.move(200, 200);
  await page.mouse.down();
  await page.mouse.move(240, 236);
  await page.evaluate(([left, right]) => {
    window.stage.replace(right, left, 'rust');
    window.stage.replace(left, right, 'rust');
    window.stage.configure({ ignoreTrimWhitespace: true });
    window.stage.close();
  }, [original, modified] as const);
  await page.mouse.up();
  await drawn(page);
  same('nothing is left', await page.evaluate(() => document.querySelectorAll('.monaco-diff-editor, #stage').length));
  await open(page, { original, modified });
  await page.evaluate(([left, right]) => {
    window.stage.replace(right, left, 'rust');
    window.stage.replace(left, right, 'rust');
  }, [original, modified] as const);
  await settled(page);
  same('the last texts are compared', await seen(page));
});
