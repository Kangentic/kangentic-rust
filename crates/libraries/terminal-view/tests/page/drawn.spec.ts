/** What is on the screen: each picture is the one of xterm's WebGL addon, pixel for pixel. */
import { expect, test } from '../../../../../scripts/port-page/test';
import { drag, hurry, open, oursAlone, picture, pretend, settle, SOFTWARE, write } from './page';

test.use({ launchOptions: SOFTWARE });

/** Bars, blocks, shades, lines and arrows that the terminal draws itself, whatever the font is. */
const OWN = [
  '\u2588\u2584\u2580\u258c\u2590\u2591\u2592\u2593\u2596\u259f\u{1fb00}\u{1fb3b}\u{1fb8c}',
  '\u2500\u2502\u250c\u2510\u2514\u2518\u253c\u2550\u2551\u2554\u256c\u2501\u2503\u254b\u2504\u254c\u2507',
  '\u256d\u256e\u256f\u2570\u2571\u2572\u2573\ue0b0\ue0b1\ue0b2\ue0b3\ue0b4\ue0b5\ue0b6\ue0b8\ue0bc\u2801\u28ff\ue0a0\ue0c0\u{1fbb1}\u{1fbbd}',
];
const COLORS = '\x1b[31mred \x1b[42mon green\x1b[0m \x1b[1mbold\x1b[0m \x1b[2mfaint\x1b[0m \x1b[7minverse\x1b[0m \x1b[8mhidden\x1b[0m \x1b[1;91mhot';
const LINES = '\x1b[4mone gap\x1b[0m \x1b[21mtwo\x1b[0m \x1b[4:3mcurl\x1b[0m \x1b[4:4mdots\x1b[0m \x1b[4:5mdash\x1b[0m \x1b[58;5;3;4mcolor';
const MORE_LINES = '\x1b[9mthrough\x1b[0m \x1b[9;53m\u2591\x1b[0m \x1b[53mover\x1b[0m \x1b[3mslanted\x1b[0m \x1b[1;3;38;2;9;200;100mboth';

test('marks, colors, letters and lines', async ({ page, same }) => {
  await open(page, { columns: 44, rows: 10 });
  same('nothing', await picture(page));
  await write(page, `${OWN.join('\r\n')}\r\n`);
  same('marks', await picture(page));
  await write(page, '\x1b[41m  \x1b[48;5;120m  \x1b[48;2;1;2;3m  \x1b[0m\r\n');
  same('colors', await picture(page));
  await write(page, `${COLORS}\x1b[0m\r\n`);
  same('letters', await picture(page));
  await write(page, `${LINES}\x1b[0m\r\n${MORE_LINES}\x1b[0m\r\n`);
  same('lines', await picture(page));
  await write(page, '\x1b[1;1Hx\x1b[3;5H\x1b[K\x1b[10;1H\r\n\r\nlast');
  const last = await picture(page);
  same('one changed, one cleared and all moved up', last);
  expect(last.drawn).toBeGreaterThan(2000);
});

for (const cursor of ['block', 'underline', 'bar'] as const) {
  test(`a ${cursor} for a cursor`, async ({ page, same }) => {
    await open(page, { cursor, rows: 3, columns: 12, theme: 'paper' });
    await write(page, 'under\b\b\u{1f600}\b');
    same('before it ever had the keyboard', await picture(page));
    await page.evaluate(() => window.terminal.focus());
    same('with the keyboard', await picture(page));
    await page.evaluate(() => window.terminal.blur());
    same('without it', await picture(page));
    await write(page, '\x1b[?25l');
    same('hidden', await picture(page));
  });
}

for (const resting of ['outline', 'block', 'underline', 'bar', 'none'] as const) {
  test(`a cursor that rests as ${resting}`, async ({ page, same }) => {
    await open(page, { resting, rows: 2, columns: 6 });
    await page.evaluate(() => window.terminal.focus());
    await page.evaluate(() => window.terminal.blur());
    await write(page, 'a\b');
    same('at rest', await picture(page));
  });
}

test('selected text', async ({ page, same }) => {
  await open(page, { rows: 5, theme: 'paper' });
  await write(page, 'first line\r\n\x1b[31msecond\x1b[0m line\r\n\x1b[44mthird line');
  await drag(page, [3, 0], [6, 2]);
  same('with the keyboard', await picture(page));
  await page.evaluate(() => window.terminal.blur());
  same('without it', await picture(page));
  await page.evaluate(() => window.terminal.clearSelection());
  same('not any more', await picture(page));
});

test('looks that change', async ({ page, same }) => {
  await open(page, { rows: 4, columns: 24 });
  await write(page, `${OWN[1]}\r\n${COLORS.slice(0, 60)}`);
  const changes = {
    smaller: { size: 11 }, 'larger, with a part of a pixel': { size: 17.5 }, thicker: { size: 16, weight: '600', boldWeight: '900' },
    'high lines': { lineHeight: 1.4 }, 'far letters': { letterSpacing: 3 }, 'near letters': { letterSpacing: -1 }, 'another theme': { theme: 'paper' }, 'another font': { font: 'Other' },
  } as const;
  for (const [name, change] of Object.entries(changes)) {
    await page.evaluate((options) => window.terminal.configure(options), change);
    same(name, await picture(page));
    same(`${name}: a cell`, await page.evaluate(() => window.terminal.cellSize()));
  }
});

test('colors a program sets', async ({ page, same }) => {
  await open(page, { rows: 3, columns: 20 });
  await write(page, '\x1b[31mred\x1b[0m plain \x1b[48;5;200m  \x1b[0m');
  await write(page, '\x1b]4;1;#00ff00;200;rgb:12/34/56\x07');
  same('two of the palette', await picture(page));
  await write(page, '\x1b]10;#ffff00\x07\x1b]11;#000080\x07\x1b]12;#ff00ff\x07');
  await page.evaluate(() => window.terminal.focus());
  same('text, ground and cursor', await picture(page));
  await write(page, '\x1b]104;1\x07\x1b]111\x07');
  same('two of them back', await picture(page));
  await page.evaluate(() => window.terminal.setTheme('usual'));
  same('the theme set once more', await picture(page));
});

test('more letters than fit on one sheet', async ({ page, same }) => {
  await open(page, { rows: 8, columns: 20, size: 40, left: 0, top: 0 });
  for (let round = 0; round < 12; round += 1) {
    const letters = Array.from({ length: 159 }, (_, index) => `\x1b[38;2;${round * 20};${index};${255 - index}m${String.fromCharCode(33 + (index * 7 + round) % 90)}`);
    await write(page, `\x1b[H${letters.join('')}`);
  }
  same('the last of them', await picture(page));
});

test('two terminals side by side', async ({ page, same }) => {
  await open(page, { rows: 2, columns: 10 });
  await write(page, 'one');
  await page.evaluate(async () => {
    const host = document.createElement('div');
    host.id = 'other';
    host.style.cssText = 'position: absolute; left: 400px; top: 300px;';
    document.body.append(host);
    const other = new window.part.Shown(host, 10, 2, { font: 'Stage', size: 16 }, () => {});
    other.useWebgl(true);
    await new Promise<void>((done) => { other.write('two\x1b[31m\u2588', done); });
  });
  same('the second', await picture(page, '#other .xterm-screen'));
  same('the first', await picture(page, '#host .xterm-screen'));
});

for (const ratio of [1.25, 2]) {
  test.describe(`${ratio} pixels for one`, () => {
    test.use({ deviceScaleFactor: ratio });
    test('sharp letters and thin lines', async ({ page, same }) => {
      await open(page, { rows: 5, columns: 36, left: 20.4, top: 30.3 });
      await write(page, `${OWN[1]}\r\n${COLORS.slice(0, 60)}\x1b[0m\r\n${LINES}`);
      same('all of it', await picture(page));
      same('a cell', await page.evaluate(() => window.terminal.cellSize()));
    });
  });
}

test('the 2D canvas gives the picture of the graphics card', async ({ page }) => {
  oursAlone('xterm has no such canvas');
  await open(page, { rows: 6, columns: 44, theme: 'paper' });
  await write(page, `${OWN[0]}\r\n${COLORS}\x1b[0m\r\n${LINES}\x1b[0m\r\n${MORE_LINES}\x1b[0m\r\n`);
  await page.evaluate(() => { window.terminal.focus(); window.terminal.select(2, 1, 60); });
  const card = await picture(page);
  await page.evaluate(() => window.terminal.useWebgl(false));
  expect(await page.evaluate(() => window.terminal.isWebgl())).toBe(false);
  expect(await picture(page)).toEqual(card);
  // The browser's copy of the letters is thrown away with the old look, and only the changed lines of it are sent again.
  await page.evaluate(() => window.terminal.configure({ size: 18 }));
  await write(page, 'new letters: XYZ');
  const larger = await picture(page);
  await page.evaluate(() => window.terminal.useWebgl(true));
  expect(await picture(page)).toEqual(larger);
  expect(larger).not.toEqual(card);
});

test('a cursor that blinks', async ({ page, same }) => {
  await open(page, { rows: 1, columns: 4, blink: true });
  await write(page, 'a');
  const none = await picture(page);
  await page.evaluate(() => window.terminal.focus());
  const there = await picture(page);
  same('there', there);
  expect(there).not.toEqual(none);
  let gone = there;
  await expect.poll(async () => { gone = await picture(page); return gone.sum; }, { intervals: [50] }).not.toBe(there.sum);
  same('gone', gone);
  await expect.poll(async () => (await picture(page)).sum, { intervals: [50] }).toBe(there.sum);
  // A click anywhere on the page starts it over.
  await page.evaluate(() => document.body.dispatchEvent(new MouseEvent('mousedown', { bubbles: true })));
  same('there again', await picture(page));
  await page.evaluate(() => window.terminal.configure({ blink: false }));
  await settle(page, 700);
  same('still', await picture(page));
});

test('a cursor that blinked for five minutes stays', async ({ page, same }) => {
  await pretend(page);
  await hurry(page, 5 * 60 * 1000, 100);
  await open(page, { rows: 1, columns: 4, blink: true });
  await page.evaluate(() => window.terminal.focus());
  await settle(page, 300);
  const looks = new Set<number>();
  for (let count = 0; count < 14; count += 1) {
    looks.add((await picture(page)).sum);
    await settle(page, 60);
  }
  same('one look only', [...looks]);
});

test('a canvas that the browser makes smaller', async ({ page, same }) => {
  const shrink = (width: number) => page.evaluate((wanted) => { document.querySelector<HTMLCanvasElement>('.xterm-screen canvas:last-child')!.style.width = `${wanted}px`; }, width);
  await open(page, { rows: 3, columns: 13 });
  await write(page, 'shown');
  await shrink(103);
  await settle(page, 100);
  same('is drawn again', await picture(page));
  await write(page, '\x1b[?2026h');
  await shrink(102);
  await settle(page, 100);
  same('is empty while a program holds its frame back', await picture(page));
  await write(page, '\x1b[?2026l');
  same('and drawn after that', await picture(page));
});
