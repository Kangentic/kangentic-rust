/** Finding in a text: the widget, its keys and buttons, the room it takes and the matches it marks. */
import type { Page } from 'playwright/test';
import { test } from '../../../../../scripts/port-page/test';
import { click, open, pointAt, replace, size } from './helpers';
import { blinkingHint, findWidget, found, hint, hintSays, still } from './widgets';

const lines = Array.from({ length: 120 }, (_, index) => `fn item_${index}(count: usize) -> Item { Item(count) }`);
lines[3] = 'let größe = "Ünï ünï ÜNÏ"; // שלום עולם שלום';
lines[5] = `let long = "${'needle and thread '.repeat(30)}";`;
lines[7] = 'Item item ITEM items';
const original = lines.join('\n');
const modified = [...lines.slice(0, 60), 'added(Item);', ...lines.slice(60)].join('\n');

async function into(page: Page, side: 'original' | 'modified', line: number, column: number) {
  await click(page, await pointAt(page, side, line, column));
}

async function find(page: Page, side: 'original' | 'modified' = 'modified') {
  await into(page, side, 1, 1);
  await page.keyboard.press('Control+f');
  await still(page);
}

/** A search is kept half a second after the last letter of it. */
const kept = (page: Page) => page.waitForTimeout(600);

const button = (page: Page, name: RegExp) => page.locator('.editor.modified .find-widget').getByRole('button', { name });
const toggle = (page: Page, name: RegExp) => page.locator('.editor.modified .find-widget').getByRole('checkbox', { name });

test('it opens with the word at the cursor, goes on and back, and closes', async ({ page, same }) => {
  await open(page, { original, modified });
  same('before', await findWidget(page));
  await into(page, 'modified', 8, 8);
  await page.keyboard.press('Control+f');
  same('opened', await found(page));
  await page.keyboard.press('Enter');
  same('next', await found(page));
  await page.keyboard.press('Shift+Enter');
  await page.keyboard.press('Shift+Enter');
  same('back twice', await found(page));
  await page.keyboard.press('F3');
  same('F3', await found(page));
  await page.keyboard.press('Shift+F3');
  same('Shift F3', await found(page));
  await button(page, /^Next Match/).click();
  same('the next button', await found(page));
  await button(page, /^Previous Match/).click();
  same('the previous button', await found(page));
  await page.keyboard.press('Escape');
  same('closed', await found(page));
  await page.keyboard.press('F3');
  same('F3 while it is closed', await found(page));
  await page.keyboard.press('Escape');
  await page.keyboard.press('Control+f');
  same('open again', await found(page));
  // Its hint takes two lines and covers it, in Monaco too, so a mouse would be a matter of luck.
  await button(page, /^Close/).dispatchEvent('click');
  same('closed by its button', await found(page));
});

test('a search for nothing that opens with some lines selected', async ({ page, same }) => {
  await open(page, { original, modified });
  await into(page, 'modified', 1, 1);
  await page.keyboard.press('Shift+ArrowDown');
  for (const time of ['first', 'second']) {
    await page.keyboard.press('Control+f');
    await still(page);
    same(`the ${time} time`, await found(page));
    await page.keyboard.press('Escape');
    await still(page);
    same(`closed the ${time} time`, await found(page));
  }
});

test('what is typed is looked for, and nothing is found', async ({ page, same }) => {
  await open(page, { original, modified });
  await find(page);
  await page.keyboard.type('count');
  same('typed', await found(page));
  await page.keyboard.type('nothing');
  same('no result', await found(page));
  await page.keyboard.press('Enter');
  same('Enter with no result', await found(page));
  await page.keyboard.press('Control+a');
  await page.keyboard.press('Backspace');
  same('empty', await found(page));
  await page.keyboard.type('שלום');
  same('right to left', await found(page));
  await page.keyboard.press('Control+a');
  await page.keyboard.type('ünï');
  same('letters outside ASCII', await found(page));
  await page.keyboard.press('Control+a');
  await page.keyboard.type('thread');
  for (let step = 0; step < 4; step += 1) await page.keyboard.press('Enter');
  same('far along a long line', await found(page));
  await page.keyboard.press('Control+a');
  await page.keyboard.type('item_110');
  same('far down', await found(page));
});

test('case, whole word and pattern, by their toggles and keys', async ({ page, same }) => {
  await open(page, { original, modified });
  await find(page);
  await page.keyboard.type('Item');
  same('plain', await found(page));
  await kept(page);
  await toggle(page, /^Match Case/).click();
  same('case', await found(page));
  await toggle(page, /^Match Whole Word/).click();
  same('whole word', await found(page));
  await toggle(page, /^Match Case/).click();
  await toggle(page, /^Match Whole Word/).click();
  await page.keyboard.press('Alt+c');
  same('case by key', await found(page));
  await page.keyboard.press('Alt+w');
  same('whole word by key', await found(page));
  await page.keyboard.press('Alt+c');
  await page.keyboard.press('Alt+w');
  await page.keyboard.press('Control+a');
  await page.keyboard.type('ite[a-z]_1\\d+');
  same('a pattern that is not one yet', await found(page));
  await page.keyboard.press('Alt+r');
  same('a pattern', await found(page));
  await toggle(page, /^Use Regular Expression/).click();
  same('text again', await found(page));
});

test('a broken pattern says what is wrong under the field', async ({ page, same }) => {
  await open(page, { original, modified });
  await find(page);
  await page.keyboard.press('Alt+r');
  await page.keyboard.type('item(');
  same('broken', await found(page));
  await page.keyboard.type('[');
  same('broken in another way', await found(page));
  await toggle(page, /^Match Case/).click();
  same('checked again for the case', await found(page));
  await page.locator('.editor.modified .find-part textarea').click();
  await into(page, 'modified', 1, 1);
  same('without the focus', await found(page));
  await page.locator('.editor.modified .find-part textarea').click();
  same('with the focus again', await found(page));
  await page.keyboard.press('Control+a');
  await page.keyboard.type('item');
  same('mended', await found(page));
  await page.keyboard.type('(');
  await page.keyboard.type('a');
  same('broken in the same way still', await found(page));
  await page.keyboard.press('Escape');
  same('closed while broken', await found(page));
  await page.keyboard.press('Control+f');
  same('opened again', await found(page));
});

test('the toggles show over the text while it is closed', async ({ page, same }) => {
  // Before any wait of the viewer's own, or it could not end one of them.
  await page.clock.install();
  await open(page, { original, modified });
  await into(page, 'modified', 8, 1);
  await page.keyboard.press('Alt+c');
  same('case', await found(page));
  await page.keyboard.press('Control+d');
  same('a next word beside them', await found(page));
  // On its edge, where no toggle shows a hint that would take the pointer from it.
  const options = await page.locator('.editor.modified .findOptionsWidget').boundingBox();
  if (!options) throw new Error('no toggles');
  await page.mouse.move(options.x + 1, options.y + 10);
  await page.clock.fastForward(2100);
  same('stays under the pointer', await findWidget(page));
  const whole = page.locator('.editor.modified .findOptionsWidget [aria-label^="Match Whole Word"]');
  const at = await whole.boundingBox();
  if (!at) throw new Error('no toggle');
  await page.mouse.move(at.x + at.width / 2, at.y + at.height / 2);
  same('the hint of a toggle at the top', await blinkingHint(page, /Whole Word/));
  await page.mouse.move(options.x + 1, options.y + 10);
  // A press gives it the focus first.
  await whole.focus();
  await whole.dispatchEvent('click');
  same('a toggle of it', await found(page));
  await page.mouse.move(700, 500);
  await page.clock.fastForward(5000);
  same('gone after the pointer left', await findWidget(page));
  await page.clock.resume();
  await page.keyboard.press('Alt+c');
  await page.keyboard.press('Control+f');
  same('the widget takes them over', await found(page));
});

test('a selection bounds the search', async ({ page, same }) => {
  await open(page, { original, modified });
  await into(page, 'modified', 10, 4);
  await page.keyboard.down('Shift');
  await into(page, 'modified', 14, 12);
  await page.keyboard.up('Shift');
  await page.keyboard.press('Control+f');
  same('opened over lines', await found(page));
  await page.keyboard.type('count');
  same('typed', await found(page));
  await toggle(page, /^Find in Selection/).click();
  same('in the selection', await found(page));
  await page.keyboard.press('Enter');
  same('next in it', await found(page));
  await toggle(page, /^Find in Selection/).click();
  same('everywhere again', await found(page));
  await page.keyboard.press('Alt+l');
  same('by key', await found(page));
  await page.keyboard.press('Alt+l');
  same('off by key', await found(page));
});

test('keys of the field and of the buttons', async ({ page, same }) => {
  await open(page, { original, modified });
  await find(page);
  await page.keyboard.type('count');
  await page.keyboard.press('Control+Enter');
  await page.keyboard.type('fn');
  same('two lines in the field', await found(page));
  await page.keyboard.press('ArrowUp');
  await page.keyboard.press('ArrowUp');
  await page.keyboard.press('ArrowDown');
  same('arrows in them', await found(page));
  await page.keyboard.press('Control+a');
  await page.keyboard.type('count');
  await page.keyboard.press('Control+ArrowDown');
  same('down into the text', await found(page));
  await kept(page);
  await page.keyboard.press('Control+f');
  await page.keyboard.press('Tab');
  same('to the first toggle', await found(page));
  for (const key of ['ArrowRight', 'ArrowRight', 'ArrowRight', 'ArrowLeft']) await page.keyboard.press(key);
  same('along the toggles', await found(page));
  await page.keyboard.press('Space');
  same('a toggle by Space', await found(page));
  await page.keyboard.press('Enter');
  same('and by Enter', await found(page));
  await page.keyboard.press('Escape');
  same('back to the field', await found(page));
  for (let step = 0; step < 4; step += 1) await page.keyboard.press('Tab');
  same('to the previous button', await found(page));
  await page.keyboard.press('Enter');
  same('pressed by Enter', await found(page));
  await page.keyboard.press('Tab');
  await page.keyboard.press('Space');
  same('the next button by Space', await found(page));
  await page.keyboard.press('Tab');
  await page.keyboard.press('Tab');
  await page.keyboard.press('Enter');
  same('the close button by Enter', await found(page));
});

test('earlier searches come back', async ({ page, same }) => {
  // Before any wait of the viewer's own, or it could not end one of them.
  await page.clock.install();
  await open(page, { original, modified });
  await find(page);
  // Monaco names the match it was at before, when the new one has the same number. What it says of the count is left out.
  const look = async () => {
    const shown = await found(page);
    return { ...shown, said: shown.said?.filter((text) => !text.includes(' found for ')) };
  };
  for (const word of ['count', 'item', 'usize']) {
    await page.keyboard.press('Control+a');
    await page.keyboard.type(word);
    await page.clock.fastForward(600);
  }
  await page.clock.resume();
  same('typed three', await look());
  await page.keyboard.press('ArrowUp');
  same('one back', await look());
  await page.keyboard.press('ArrowUp');
  await page.keyboard.press('ArrowUp');
  await page.keyboard.press('ArrowUp');
  same('at the oldest', await look());
  await page.keyboard.press('ArrowDown');
  same('one on', await look());
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('ArrowDown');
  same('past the newest', await look());
  await into(page, 'modified', 1, 1);
  same('without the focus', await look());
});

test('it is made wider by hand', async ({ page, same }) => {
  await open(page, { original, modified });
  await find(page);
  const sash = page.locator('.editor.modified .find-widget .monaco-sash');
  const at = await sash.boundingBox();
  if (!at) throw new Error('there is no sash');
  const [x, y] = [at.x + 1, at.y + at.height / 2];
  await page.mouse.move(x, y);
  await page.waitForFunction(() => document.querySelector('.editor.modified .find-widget .monaco-sash')?.classList.contains('hover'));
  same('lit', await sash.getAttribute('class'));
  await page.mouse.down();
  await page.mouse.move(x - 20, y, { steps: 3 });
  same('held', { ...await found(page), sash: await sash.getAttribute('class') });
  await page.mouse.move(x - 2000, y, { steps: 3 });
  same('past the widest', await found(page));
  await page.mouse.move(x + 100, y, { steps: 3 });
  same('below the narrowest', await found(page));
  await page.mouse.move(x - 120, y, { steps: 3 });
  await page.mouse.up();
  await page.mouse.move(700, 500);
  same('let go', { ...await found(page), sash: await sash.getAttribute('class') });
  await sash.dblclick();
  same('a double click', await found(page));
  await sash.dblclick();
  same('and another', await found(page));
  await size(page, 700, 560);
  same('in a narrower room', await found(page));
});

test('in all widths', async ({ page, same }) => {
  await open(page, { original, modified });
  await find(page);
  await page.keyboard.type('Item');
  // A pointer that rests where the field moves to would show and hide its hint for ever.
  await page.mouse.move(2, 2);
  for (const [width, height] of [[900, 560], [800, 400], [560, 400], [420, 300], [330, 300], [200, 200], [60, 100], [20, 100], [940, 560]] as const) {
    await size(page, width, height);
    same(`${width} by ${height}`, await found(page));
  }
});

test('the other text takes the same room, and new texts keep the search', async ({ page, same }) => {
  await open(page, { original, modified });
  await into(page, 'original', 8, 1);
  await page.keyboard.press('Control+f');
  same('on the left', await found(page, 'original'));
  same('the right one beside it', await findWidget(page, 'modified'));
  await page.mouse.wheel(0, 200);
  await still(page);
  await replace(page, { original: modified, modified: original });
  same('other texts', await found(page, 'original'));
  await page.keyboard.press('Escape');
  same('closed', await found(page, 'original'));
});

test('new texts while the top is in view keep the room, also the same texts', async ({ page, same }) => {
  await open(page, { original, modified });
  await find(page);
  await replace(page, { original: modified, modified: original });
  same('other texts at the top', await found(page));
  await replace(page, { original: modified, modified: original });
  same('the same texts', await found(page));
  // Closed in the same turn as the texts came, before the room is made again. From the very top no scroll tells of them.
  await page.mouse.move(700, 300);
  await page.mouse.wheel(0, -500);
  await still(page);
  await page.evaluate(
    ([first, second]) => {
      void window.stage.replace(first, second, 'rust');
      document.querySelector<HTMLElement>('.editor.modified .find-widget [aria-label^="Close"]')?.click();
    },
    [original, modified] as const,
  );
  await still(page);
  same('closed at once', await found(page));
});

test('arrows in a field with no earlier search', async ({ page, same }) => {
  await open(page, { original: 'one\n\ntwo', modified: 'one\n\ntwo' });
  await into(page, 'modified', 2, 1);
  await page.keyboard.press('Control+f');
  await still(page);
  await page.keyboard.press('ArrowUp');
  same('up', await found(page));
  await page.keyboard.press('ArrowDown');
  same('down', await found(page));
});

test('another search while it is closed makes the field lower', async ({ page, same }) => {
  await open(page, { original, modified });
  await find(page);
  await page.keyboard.press('Control+a');
  await page.keyboard.type('Item');
  await page.keyboard.press('Control+Enter');
  await page.keyboard.type('item');
  same('two lines', await found(page));
  await kept(page);
  await page.keyboard.press('Escape');
  await into(page, 'modified', 8, 8);
  // This one gives the search the word, and leaves the widget closed.
  await page.keyboard.press('Control+d');
  same('the word at the cursor', await found(page));
  await kept(page);
  await page.keyboard.press('Control+f');
  // The toggles go two seconds after the search was changed.
  await page.locator('.editor.modified .findOptionsWidget').waitFor({ state: 'hidden' });
  same('open with one line', await found(page));
});

test('it opens scrolled down, and beside a selection', async ({ page, same }) => {
  await open(page, { original, modified });
  await page.evaluate(() => window.stage.scrollTo('modified', 0, 900));
  await still(page);
  await into(page, 'modified', 58, 1);
  await page.keyboard.press('Control+f');
  same('further down', await found(page));
  await page.keyboard.press('Escape');
  same('closed again', await found(page));
  await page.evaluate(() => window.stage.scrollTo('modified', 0, 0));
  await still(page);
  await into(page, 'modified', 1, 30);
  await page.keyboard.down('Shift');
  await into(page, 'modified', 2, 40);
  await page.keyboard.up('Shift');
  await page.keyboard.press('Control+f');
  same('under the widget', await found(page));
});

test('the next same word is selected too', async ({ page, same }) => {
  await open(page, { original, modified });
  await into(page, 'modified', 8, 2);
  await page.keyboard.press('Control+d');
  same('the word', await found(page));
  await page.keyboard.press('Control+d');
  same('the next one', await found(page));
  await page.keyboard.press('Control+d');
  same('one more', await found(page));
  await page.keyboard.press('Escape');
  await into(page, 'modified', 8, 2);
  await page.keyboard.press('Control+Shift+L');
  same('all of them', await found(page));
  await page.keyboard.press('Escape');
  await into(page, 'modified', 8, 2);
  await page.keyboard.press('Control+f');
  await into(page, 'modified', 8, 2);
  await page.keyboard.press('Control+d');
  same('with the widget open', await found(page));
  await page.keyboard.press('Control+F2');
  same('every one in the text', await found(page));
  await page.keyboard.press('Escape');
  await page.keyboard.press('Escape');
  await page.keyboard.press('Control+f');
  await page.keyboard.press('Alt+Enter');
  same('all matches from the widget', await found(page));
});

test('the next of the same word by its keys, closed and open', async ({ page, same }) => {
  await open(page, { original, modified });
  await into(page, 'modified', 8, 2);
  // The widget is closed, so only what is seen of the text is compared.
  const seen = async () => {
    const { focus, selection, scrolls } = await found(page);
    return { focus, selection, scrolls };
  };
  await page.keyboard.press('Control+F3');
  same('the next one', await seen());
  await page.keyboard.press('Control+F3');
  same('the one after it', await seen());
  await page.keyboard.press('Escape');
  await into(page, 'modified', 8, 2);
  await page.keyboard.press('Control+Shift+F3');
  same('the one before it', await seen());
});

test('in a wide room it is made wider and narrower', async ({ page, same }) => {
  await page.setViewportSize({ width: 1900, height: 700 });
  await open(page, { original, modified });
  await size(page, 1800, 560);
  await find(page);
  const sash = page.locator('.editor.modified .find-widget .monaco-sash');
  const grip = async () => {
    const at = await sash.boundingBox();
    if (!at) throw new Error('there is no sash');
    return { x: at.x + 1, y: at.y + at.height / 2 };
  };
  const from = await grip();
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(from.x - 200, from.y, { steps: 4 });
  same('wider', await found(page));
  await page.mouse.move(from.x - 2000, from.y, { steps: 4 });
  const held = await grip();
  await page.mouse.move(held.x, held.y, { steps: 4 });
  await page.waitForFunction(() => document.querySelector('.editor.modified .find-widget .monaco-sash')?.classList.contains('hover'));
  same('back on the sash while held', { ...await found(page), sash: await sash.getAttribute('class') });
  await page.mouse.up();
  await page.mouse.move(2, 2);
  await sash.dblclick();
  same('a double click', await found(page));
  await sash.dblclick();
  same('and another', await found(page));
  await sash.dblclick();
  same('the widest again', await found(page));
  await size(page, 1500, 560);
  same('a narrower room', await found(page));
  await sash.dblclick();
  await size(page, 1300, 560);
  same('a narrower room for the usual width', await found(page));
  await page.keyboard.press('Control+f');
  await page.keyboard.press('Escape');
  await size(page, 900, 560);
  same('a new size after it was closed', await found(page));
});

test('another match added with a toggle on lights the toggles', async ({ page, same }) => {
  await open(page, { original, modified });
  await find(page);
  await page.keyboard.press('Alt+c');
  await into(page, 'modified', 8, 2);
  await page.keyboard.press('Control+d');
  same('the word', await found(page));
  await page.keyboard.press('Control+d');
  same('one more', await found(page));
  await page.keyboard.press('Control+d');
  same('and one more', await found(page));
});

test('an arrow with nothing earlier, and keys on the close button', async ({ page, same }) => {
  await open(page, { original, modified });
  await find(page);
  await page.keyboard.press('ArrowUp');
  same('nothing earlier', await found(page));
  await button(page, /^Close/).focus();
  await page.keyboard.press('ArrowRight');
  same('an arrow on the close button', await found(page));
});

test('the small toggles are pressed, and Escape on them does nothing', async ({ page, same }) => {
  // They would leave by themselves after a while.
  await page.clock.install();
  await open(page, { original, modified });
  await into(page, 'modified', 8, 1);
  await page.keyboard.press('Alt+c');
  const small = page.locator('.editor.modified .findOptionsWidget [aria-label^="Match Case"]');
  const at = await small.boundingBox();
  if (!at) throw new Error('no toggle');
  await page.mouse.click(at.x + at.width / 2, at.y + at.height / 2);
  same('pressed', await found(page));
  for (const key of ['Space', 'ArrowRight', 'Escape']) {
    await page.keyboard.press(key);
    same(key, await found(page));
  }
});

test('the next of nothing', async ({ page, same }) => {
  await open(page, { original: 'one\n\ntwo two', modified: 'one\n\ntwo two' });
  await into(page, 'modified', 2, 1);
  await page.keyboard.press('Control+F3');
  same('on an empty line', await found(page));
});

test.describe('a Mac', () => {
  test.use({ userAgent: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36' });

  test('a selection of two lines is looked for', async ({ page, same }) => {
    await open(page, { original, modified });
    await into(page, 'modified', 1, 1);
    await page.keyboard.press('Meta+f');
    await into(page, 'modified', 10, 4);
    await page.keyboard.down('Shift');
    await into(page, 'modified', 11, 8);
    await page.keyboard.up('Shift');
    await page.keyboard.press('Meta+e');
    same('two lines in the field', await found(page));
  });
});

test('the buttons say what they are', async ({ page, same }) => {
  await open(page, { original, modified });
  await find(page);
  await page.keyboard.type('count');
  await toggle(page, /^Match Case/).hover();
  await hintSays(page, /Match Case/);
  same('a toggle', await hint(page));
  await toggle(page, /^Match Whole Word/).hover();
  await hintSays(page, /Whole Word/);
  same('the next one', await hint(page));
  await button(page, /^Next Match/).hover();
  await hintSays(page, /Next/);
  same('one of another group', await hint(page));
  await button(page, /^Previous Match/).hover();
  await hintSays(page, /Previous/);
  same('the next one of that', await hint(page));
  // In one go, because the hint waits only a moment for the mouse to come back.
  await button(page, /^Previous Match/).evaluate((element) => {
    element.dispatchEvent(new MouseEvent('mouseleave'));
    element.dispatchEvent(new MouseEvent('mouseover', { bubbles: true }));
  });
  await page.waitForTimeout(500);
  same('the mouse left it and came back', await hint(page));
  const cross = await button(page, /^Close/).boundingBox();
  if (!cross) throw new Error('no cross');
  await page.mouse.move(cross.x + 8, cross.y + 8);
  // The first one comes without fading in, and those after it with that.
  same('at the right end', { ...await blinkingHint(page, /Close/), hover: null });
  await page.mouse.move(700, 500);
  await hintSays(page, null);
  same('gone', await hint(page));
  await button(page, /^Next Match/).hover();
  await hintSays(page, /Next/);
  await button(page, /^Next Match/).click();
  await hintSays(page, null);
  same('a press takes it away', await hint(page));
  await page.locator('.editor.modified .find-part textarea').hover();
  await hintSays(page, /Find/);
  same('the field', await hint(page));
  await page.mouse.click(700, 500);
  await hintSays(page, null);
  same('a press elsewhere', await hint(page));
});
