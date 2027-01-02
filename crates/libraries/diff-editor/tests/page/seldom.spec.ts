/** What seldom happens to the viewer: a question at an odd moment, an event nobody expects, another system, and a page that is broken. */
import type { Page } from 'playwright/test';
import { expect, test } from '../../../../../scripts/port-page/test';
import { better, click, configure, drag, drawn, FONT, FONT_WITHOUT_ARROW, middleOf, open, pointAt, replace, scrolls, seen, settled, size, state, withCursorsOf } from './helpers';

const lines = Array.from({ length: 160 }, (_, index) => `let value_${index} = ${index} * 7;`);
const original = lines.join('\n');
const modified = [...lines.slice(0, 30), 'let other = 1;', ...lines.slice(31, 90), 'let new_one = 2;', ...lines.slice(90, 130), ...lines.slice(132)].join('\n');

const bar = (side: string, part: string) => `.editor.${side} .diff-hidden-lines-widget ${part}`;

/** Sends an event that only a script can send, as one that a person starts would come. */
const tell = (page: Page, selector: string, name: string, given: MouseEventInit & PointerEventInit = {}) => page.evaluate(([wanted, type, init]) => {
  const Kind = type.startsWith('pointer') ? PointerEvent : MouseEvent;
  const target = document.querySelector(`#stage ${wanted}`);
  if (!target) throw new Error(`there is no ${wanted}`);
  target.dispatchEvent(new Kind(type, { bubbles: true, cancelable: true, composed: true, view: window, ...init }));
}, [selector, name, given] as const);

/** What the app asks of each text besides what `seen` has. */
const asked = (page: Page) => page.evaluate(() => (['original', 'modified'] as const).map((side) => {
  const box = window.stage.element(side)?.getBoundingClientRect();
  return { cursor: window.stage.cursor(side), box: box ? [box.left, box.top, box.width, box.height] : null, isFolded: window.stage.isFolded(), font: window.stage.fontFamily() };
}));

test('questions of the app', async ({ page, same }) => {
  await open(page, { original, modified });
  same('at first', await asked(page));
  await configure(page, { font: FONT_WITHOUT_ARROW });
  await configure(page, { hideUnchanged: true });
  await page.evaluate(() => window.stage.select('modified', 31, 9, 31, 4));
  same('later', await asked(page));
  await configure(page, { sideBySide: false });
  same('in one', await asked(page));
});

test('folds that were saved', async ({ page, same }) => {
  await open(page, { original, modified });
  await page.evaluate(([left, right, font]) => {
    window.stage.open(left, right, 'rust', { font });
    window.stage.save();
  }, [original, modified, FONT] as const);
  await settled(page);
  await configure(page, { hideUnchanged: true });
  await click(page, await middleOf(page, bar('modified', '.top'), 1));
  await page.evaluate(() => window.stage.restore());
  await settled(page);
  same('saved before the texts were compared', await seen(page));
  await page.evaluate(() => window.stage.save());
  await configure(page, { hideUnchanged: false });
  await configure(page, { hideUnchanged: true });
  same('all are hidden again', await seen(page));
  await page.evaluate(() => window.stage.restoreFolds());
  await settled(page);
  same('only those of before', await seen(page));
});

test('it is drawn before it answers', async ({ page, same }) => {
  await open(page, { original, modified });
  same('after a scroll', await page.evaluate(() => {
    const at = () => document.elementFromPoint(560, 300)?.closest('.view-line')?.textContent;
    window.stage.scrollTo('modified', 0, 1000);
    const before = at();
    const place = window.stage.place('modified', 60);
    return { place, isSame: before === at(), text: at() };
  }));
  // What is under a place that is not drawn yet.
  same('spots after a scroll', await page.evaluate(() => {
    window.stage.scrollTo('modified', 0, 2000);
    return [[560, 300], [490, 300], [900, 300]].map(([across, down]) => window.stage.spot('modified', across, down));
  }));
  await settled(page);
  same('later', await scrolls(page));
});

test('it is asked while it is out of sight', async ({ page, same }) => {
  await open(page, { original, modified });
  same('spots', await page.evaluate(() => {
    const stage = document.querySelector<HTMLElement>('#stage');
    if (!stage) throw new Error('no diff is open');
    stage.style.display = 'none';
    const spots = [[560, 300], [490, 300], [0, 0], [3, 9]].map(([across, down]) => window.stage.spot('modified', across, down));
    stage.style.display = '';
    return spots;
  }));
  await settled(page);
  same('shown again', await seen(page));
});

test('presses that come from elsewhere', async ({ page, same }) => {
  await open(page, { original, modified });
  await page.evaluate(() => window.stage.select('modified', 4, 5, 4, 9));
  const { x, y } = await pointAt(page, 'modified', 8, 6);
  await tell(page, '.editor.modified .native-edit-context', 'mousedown', { clientX: x, clientY: y, detail: 1, buttons: 1 });
  await tell(page, '.editor.modified .native-edit-context', 'mouseup', { clientX: x, clientY: y, detail: 1 });
  await page.mouse.move(x, y);
  await settled(page);
  same('on what hears the keys', await state(page));

  const [from, on, to] = [await pointAt(page, 'original', 2, 6), await pointAt(page, 'original', 4, 9), await pointAt(page, 'original', 6, 14)];
  const rows = '.editor.original .view-lines';
  const known = { pointerId: 77, pointerType: 'mouse', buttons: 1 };
  await tell(page, rows, 'pointerdown', { ...known, clientX: from.x, clientY: from.y });
  await tell(page, rows, 'mousedown', { clientX: from.x, clientY: from.y, detail: 1, buttons: 1 });
  await tell(page, rows, 'mousedown', { clientX: on.x, clientY: on.y, detail: 2, buttons: 1 });
  await tell(page, rows, 'pointermove', { ...known, clientX: to.x, clientY: to.y });
  await drawn(page);
  same('two without letting go', await state(page));
  await page.mouse.move(to.x, to.y + 40);
  await settled(page);
  same('let go', await state(page));
});

test('a drag over what is no text', async ({ page, same }) => {
  await open(page, { original, modified });
  await configure(page, { hideUnchanged: true });
  const [from, over] = [await pointAt(page, 'modified', 29, 4), await middleOf(page, bar('modified', '.center'), 1)];
  await drag(page, from, { x: from.x + 30, y: from.y + 18 }, false);
  same('on the text', await state(page));
  await page.mouse.move(over.x, over.y);
  await drawn(page);
  same('on a bar for hidden lines', await state(page));
  await page.mouse.up();
});

test('other buttons on a bar for hidden lines', async ({ page, same }) => {
  await open(page, { original, modified });
  await configure(page, { hideUnchanged: true });
  for (const part of ['.top', '.bottom']) await tell(page, bar('modified', part), 'mousedown', { button: 1 });
  await settled(page);
  same('they do nothing', await seen(page));
});

test('hidden lines at the end of a text', async ({ page, same }) => {
  await open(page, { original: lines.slice(0, 60).join('\n'), modified: `first();\n${lines.slice(1, 60).join('\n')}` });
  await configure(page, { hideUnchanged: true });
  same('hidden', await seen(page));
  await click(page, await middleOf(page, bar('original', '.bottom')));
  same('more below', await seen(page));
});

test('a wheel that somebody else took', async ({ page, same }) => {
  await open(page, { original, modified });
  await page.evaluate(() => {
    window.addEventListener('wheel', (event) => event.preventDefault(), { capture: true, once: true, passive: false });
  });
  await page.mouse.move(600, 300);
  await page.mouse.wheel(0, 200);
  await settled(page);
  same('the first', await scrolls(page));
  await page.mouse.wheel(0, 200);
  await settled(page);
  same('the next', await scrolls(page));
});

test('keys with several cursors', async ({ page, same }) => {
  const long = 'abcdefghi '.repeat(40);
  await open(page, { original, modified: [...lines.slice(0, 10), long, long, ...lines.slice(10)].join('\n') });
  const add = async (line: number, column: number) => {
    const at = await pointAt(page, 'modified', line, column);
    await page.keyboard.down('Alt');
    await click(page, at);
    await page.keyboard.up('Alt');
  };
  await click(page, await pointAt(page, 'modified', 11, 5));
  await add(12, 9);
  await page.keyboard.press('End');
  await settled(page);
  same('at the ends of two long lines', await seen(page));
  await page.keyboard.press('Home');
  await settled(page);
  same('at their starts', await seen(page));
  await page.evaluate(() => window.stage.scrollTo('modified', 0, 1200));
  await settled(page);
  await page.keyboard.press('ArrowRight');
  await settled(page);
  same('back in view', await seen(page));
  await page.evaluate(() => window.stage.scrollTo('modified', 0, 1200));
  await settled(page);
  await add(75, 3);
  await page.keyboard.press('ArrowDown');
  await settled(page);
  same('too far apart', await seen(page));
});

test('a key, and scrolled elsewhere before it is drawn', async ({ page, same }) => {
  const long = 'abcdefghi '.repeat(40);
  await open(page, { original, modified: `${long}\n${modified}` });
  await click(page, await pointAt(page, 'modified', 1, 5));
  await page.evaluate(() => {
    const key = { key: 'End', code: 'End', keyCode: 35, bubbles: true, cancelable: true, composed: true };
    document.activeElement?.dispatchEvent(new KeyboardEvent('keydown', key));
    window.stage.scrollTo('modified', 0, 900);
  });
  await settled(page);
  same('it stays there', await scrolls(page));
});

test('a key, and drawn on the way to its row', async ({ page, same }) => {
  const long = 'abcdefghi '.repeat(40);
  await open(page, { original, modified: [...lines.slice(0, 100), long, ...lines.slice(101)].join('\n') });
  await page.evaluate(() => {
    window.stage.focus('modified');
    window.stage.select('modified', 101, 5, 101, 5);
    window.stage.scrollTo('modified', 0, 0);
  });
  await settled(page);
  await page.evaluate(() => {
    const key = { key: 'End', code: 'End', keyCode: 35, bubbles: true, cancelable: true, composed: true };
    document.activeElement?.dispatchEvent(new KeyboardEvent('keydown', key));
    window.stage.scrollTo('modified', 0, 700);
  });
  await settled(page);
  same('its row is not there yet', await scrolls(page));
  await page.evaluate(() => window.stage.scrollTo('modified', 0, 1500));
  await settled(page);
  same('its row is there', await scrolls(page));
});

test('a cursor that stays where it is', async ({ page, same }) => {
  await open(page, { original, modified: 'a word that is long\nword\nanother word that is long' });
  await click(page, await pointAt(page, 'modified', 1, 12));
  await page.keyboard.press('ArrowDown');
  await settled(page);
  same('at the end of a short line', await seen(page));
  await page.keyboard.press('End');
  await settled(page);
  same('sent to that end', await seen(page));
  await page.keyboard.press('ArrowDown');
  await settled(page);
  same('further down', await state(page));
});

test('two short texts', async ({ page, same }) => {
  await open(page, { original: 'one\n\ntwo', modified: 'one\n\ntwo!' });
  await click(page, { x: 482, y: 400 });
  same('the margin below them', await state(page));
  await click(page, await pointAt(page, 'modified', 1, 2));
  await click(page, { x: 640, y: 400 });
  same('below them', await state(page));
  const from = await pointAt(page, 'modified', 1, 2);
  await drag(page, from, { x: from.x + 1, y: from.y + 18 }, false);
  same('dragged to an empty line', await state(page));
  await page.mouse.move(from.x + 90, from.y + 200);
  await drawn(page);
  same('and below the last', await state(page));
  await page.mouse.up();
  await tell(page, '.editor.modified .editor-scrollable', 'mousedown', { clientX: from.x, clientY: from.y, detail: 1, buttons: 1 });
  await settled(page);
  same('a press on what holds the text', await state(page));
});

test('presses below the window', async ({ page, same }) => {
  await open(page, { original, modified });
  await size(page, 940, 1100);
  await page.evaluate(() => window.stage.select('modified', 2, 3, 2, 6));
  // The browser knows no text there.
  for (const across of [600, 900]) {
    await tell(page, '.editor.modified .view-lines', 'mousedown', { clientX: across, clientY: 1000, detail: 1, buttons: 1 });
    await tell(page, '.editor.modified .view-lines', 'mouseup', { clientX: across, clientY: 1000, detail: 1 });
    await settled(page);
    same(`at ${across}`, await state(page));
  }
});

test('the squares of colors in a row', async ({ page, same }) => {
  const hebrew = '\u05e9\u05dc\u05d5\u05dd';
  const text = `red is #ff0000 here\n#00ff00 is green\n${hebrew} #0000ff ${hebrew}`;
  await open(page, { original: text, modified: `${text}!`, language: 'plaintext' });
  await page.waitForTimeout(500);
  await settled(page);
  for (const [line, from, to] of [[1, 8, 8], [1, 3, 12], [2, 1, 1], [2, 1, 5], [3, 6, 6], [3, 6, 9], [3, 2, 6], [3, 1, 18]] as const) {
    await page.evaluate((places) => window.stage.select('original', ...places), [line, from, line, to] as const);
    await settled(page);
    const { original: now } = await seen(page);
    same(`line ${line} from ${from} to ${to}`, { marks: now.marks, cursors: now.cursors });
  }
  for (const nth of [0, 1, 2]) {
    const at = await middleOf(page, '.editor.original .colorpicker-color-decoration', nth);
    await click(page, at);
    same(`square ${nth}`, (await state(page)).original.places);
    await drag(page, { x: at.x + 40, y: at.y }, at);
    same(`dragged to square ${nth}`, (await state(page)).original.places);
  }
});

test('selected while it is out of sight', async ({ page, same }) => {
  const long = 'abc def '.repeat(60);
  const hebrew = '\u05e9\u05dc\u05d5\u05dd abc \u05e2\u05d5\u05dc\u05dd';
  await open(page, { original: `${long}\n${hebrew}`, modified: `${long}!\n${hebrew}!`, language: 'plaintext' });
  const hidden = async (places: readonly [number, number, number, number]) => {
    await page.evaluate((given) => {
      const stage = document.querySelector<HTMLElement>('#stage');
      if (stage) stage.style.display = 'none';
      window.stage.select('original', ...given);
    }, places);
    await drawn(page);
    await page.evaluate(() => {
      const stage = document.querySelector<HTMLElement>('#stage');
      if (stage) stage.style.display = '';
    });
    await settled(page);
  };
  await hidden([1, 310, 1, 350]);
  same('far to the right', (await seen(page)).original);
  await hidden([2, 2, 2, 9]);
  same('in both directions', (await seen(page)).original);
});

test('the find widget is open when the reader comes back', async ({ page, same }) => {
  const long = 'abcdefghi '.repeat(40);
  await open(page, { original, modified: [...lines.slice(0, 50), long, long, ...lines.slice(50)].join('\n') });
  await click(page, await pointAt(page, 'modified', 4, 6));
  await page.keyboard.press('Control+f');
  await settled(page);
  await page.evaluate(() => window.stage.save());
  await page.evaluate(() => window.stage.scrollTo('modified', 0, 900));
  await settled(page);
  same('further down', await scrolls(page));
  await page.evaluate(() => window.stage.restore());
  await settled(page);
  same('back', await scrolls(page));
  await page.evaluate(() => {
    window.stage.scrollTo('modified', 0, 5);
    window.stage.save();
    window.stage.scrollTo('modified', 0, 900);
    window.stage.restore();
  });
  await settled(page);
  same('back to the room above the first line', await scrolls(page));
  await page.keyboard.press('Alt+r');
  await page.keyboard.press('Control+a');
  await page.keyboard.type('ghi \\nabc');
  await page.evaluate(() => window.stage.scrollTo('modified', 300, 0));
  await settled(page);
  await page.keyboard.press('Enter');
  await settled(page);
  same('found over two lines', await state(page));
});

test('an empty line in a font of many widths', async ({ page, same }) => {
  await open(page, { original: 'one\n\ntwo \u65e5\n', modified: 'one\n\ntwo \u65e5\n!', options: { font: FONT_WITHOUT_ARROW } });
  for (const places of [[2, 1, 2, 1], [1, 2, 3, 6], [3, 2, 2, 1], [3, 1, 4, 1]] as const) {
    await page.evaluate((given) => window.stage.select('original', ...given), places);
    await settled(page);
    const { original: now } = await seen(page);
    same(`selected ${places.join(' ')}`, { marks: now.marks, cursors: now.cursors });
  }
});

test('rows that change their direction', async ({ page, same }) => {
  const hebrew = '\u05e9\u05dc\u05d5\u05dd \u05e2\u05d5\u05dc\u05dd';
  await open(page, { original: `${hebrew}\nabc\n${hebrew}`, modified: 'abc\ndef\nghi', language: 'plaintext' });
  same('at first', await seen(page));
  await replace(page, { original: `abc\n${hebrew}\n${hebrew} abc`, modified: `abc\n${hebrew}\nghi`, language: 'plaintext' });
  same('the other way', await seen(page));
});

test('another theme with both texts in one', async ({ page, same }) => {
  // So few lines are colored in one piece, on any computer.
  await open(page, { original: 'let one = 1;\nlet two = 2;', modified: 'let two = 2;', options: { sideBySide: false } });
  await configure(page, { light: true });
  // Better than the original: the deleted line and the cursor in the ruler take the colors of the new theme at once.
  better(same, 'light', await seen(page), (theirs) => {
    const now = withCursorsOf('light', theirs);
    const [, ...rows] = now.modified.rows;
    const deleted = '70 0 1000000 18 | let{rgb(0,0,255)}\u00a0one\u00a0=\u00a0{rgb(0,0,0)}1{rgb(9,134,88)};{rgb(0,0,0)}';
    return { ...now, modified: { ...now.modified, rows: [deleted, ...rows] } };
  });
  await configure(page, { light: false });
  same('dark', await seen(page));
});

test('a window that is hidden', async ({ page, same }) => {
  await open(page, { original, modified });
  await page.evaluate(() => Object.defineProperty(document, 'hidden', { configurable: true, get: () => true }));
  await replace(page, { original: modified, modified: original });
  same('it compares and colors all the same', await seen(page));
});

test.describe('closed by what it does itself', () => {
  // Monaco goes on with a text that is gone. Ours says nothing.
  test.use({ expected: process.env.PORT_PAGE_RECORDS ? [/Model is disposed!/] : [] });

  test('by the focus, and by a press', async ({ page, same }) => {
    await open(page, { original, modified });
    await page.evaluate(() => {
      document.querySelector('#stage')?.addEventListener('focusin', () => window.stage.close(), { once: true });
      window.stage.focus('modified');
    });
    await drawn(page);
    const left = () => page.evaluate(() => document.querySelectorAll('.monaco-diff-editor, #stage').length);
    same('nothing is left', await left());
    await open(page, { original, modified });
    await page.evaluate(() => document.querySelector('#stage')?.addEventListener('focusin', () => window.stage.close(), { once: true }));
    const at = await pointAt(page, 'modified', 4, 6);
    await page.mouse.click(at.x, at.y);
    await drawn(page);
    same('nor after a press', await left());
  });
});

test.describe('on a Mac', () => {
  test.use({ userAgent: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36' });

  test('the bar between the texts, and the mouse', async ({ page, same }) => {
    await open(page, { original, modified });
    same('at first', await seen(page));
    const at = await middleOf(page, '.monaco-diff-editor > .monaco-sash');
    const look = () => page.evaluate(() => ({
      sash: [...(document.querySelector('.monaco-diff-editor > .monaco-sash')?.classList ?? [])].filter((name) => name !== 'hover').sort(),
      pointer: getComputedStyle(document.body).cursor,
    }));
    await drag(page, at, { x: at.x + 40, y: at.y }, false);
    same('held', await look());
    await page.mouse.up();
    await settled(page);
    same('let go', await seen(page));
    await page.keyboard.down('Control');
    await click(page, await pointAt(page, 'modified', 6, 7));
    await page.keyboard.up('Control');
    same('a click with Control', await state(page));
    await page.keyboard.down('Shift');
    await page.mouse.wheel(0, 100);
    await page.keyboard.up('Shift');
    await settled(page);
    same('the wheel with Shift', await scrolls(page));
  });
});

test.describe('in a page that is broken', () => {
  // Only ours says so. Monaco throws where nobody hears it.
  test.skip(Boolean(process.env.PORT_PAGE_RECORDS), 'monaco tells nobody');
  test.use({ expected: [/^failed the browser refused/] });

  test('it says so, and goes on once the page is whole again', async ({ page }) => {
    await open(page, { original, modified });
    await page.evaluate(() => {
      window.stage.events();
      const insert = Element.prototype.insertAdjacentHTML;
      Object.assign(window, { mend: () => { Element.prototype.insertAdjacentHTML = insert; } });
      Element.prototype.insertAdjacentHTML = () => { throw new Error('no more'); };
      window.stage.scrollTo('modified', 0, 90);
    });
    await drawn(page);
    const words = await page.evaluate(() => window.stage.events());
    expect(words.filter((word) => word.startsWith('failed'))).toEqual([expect.stringContaining('failed the browser refused: JsValue(Error: no more')]);
    await page.evaluate(() => {
      (window as unknown as { mend(): void }).mend();
      window.stage.scrollTo('modified', 0, 2000);
    });
    await settled(page);
    expect((await seen(page)).modified.rows.length).toBeGreaterThan(25);
  });
});
