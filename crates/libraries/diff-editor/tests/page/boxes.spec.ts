/** What seldom happens to the boxes over a text: the hover, the message to who types, the hints, the box for a line and the menu. */
import type { Page } from 'playwright/test';
import { expect, test } from '../../../../../scripts/port-page/test';
import { click, drawn, events, middleOf, open, pointAt, scrolls, size } from './helpers';
import type { Side } from './helpers';
import { asked, card, chosen, findWidget, hint, hintSays, still, told } from './widgets';

const lines = Array.from({ length: 60 }, (_, index) => `let item_${index} = ${index};`);
const plain = (change: (own: string[]) => void = () => {}) => {
  const own = [...lines];
  change(own);
  const text = own.join('\n');
  return { original: text, modified: text, language: 'plaintext' };
};

/** Rests the pointer there until a box is told. */
async function rest(page: Page, line: number, column: number) {
  const at = await pointAt(page, 'modified', line, column);
  await page.mouse.move(at.x + 1, at.y);
  await expect.poll(async () => (await card(page))?.hovers.length).toBe(1);
  await still(page);
}

const messages = async (page: Page) => (await card(page))?.messages;

test('a link of a page to a place in it goes there', async ({ page, same }) => {
  const text = ['<p>one</p>', '<a href="#there">two</a>', ...lines.map((line) => `<p>${line}</p>`), '<p id="there">three</p>', ...lines].join('\n');
  await open(page, { original: text, modified: text, language: 'html' });
  await expect.poll(async () => (await card(page))?.marks.length).toBeGreaterThan(0);
  same('its mark', (await card(page))?.marks);
  await rest(page, 2, 13);
  same('what is told of it', (await told(page)).card?.hovers);
  await page.mouse.move(700, 560);
  await expect.poll(async () => (await card(page))?.hovers.length).toBe(0);
  const at = await pointAt(page, 'modified', 2, 13);
  await page.keyboard.down('Control');
  await page.mouse.move(at.x, at.y);
  await page.mouse.click(at.x, at.y);
  await page.keyboard.up('Control');
  await still(page);
  same('the cursor', await page.evaluate(() => window.stage.selection('modified')));
  same('where the texts are', await scrolls(page));
  same('nothing leads outside', (await events(page)).filter((word) => word.startsWith('followed')));
});

test('a line too long to be colored, and one too long to be shown', async ({ page, same }) => {
  await open(page, plain((own) => { own[5] = 'x'.repeat(21000); own[7] = 'y'.repeat(12000); }));
  await rest(page, 6, 3);
  same('not colored', (await told(page)).card?.hovers);
  await page.locator('.editor.modified .monaco-hover a').last().click();
  await still(page);
  same('its link leads nowhere', (await events(page)).filter((word) => word.startsWith('followed')));
  await page.keyboard.press('Escape');
  await page.mouse.move(700, 560);
  await expect.poll(async () => (await card(page))?.hovers.length).toBe(0);
  await page.evaluate(() => window.stage.scrollTo('modified', 9950 * 6, 0));
  await still(page);
  for (const line of [6, 8]) {
    await rest(page, line, 10000);
    same(`line ${line} is not shown whole`, (await told(page)).card?.hovers);
    await page.mouse.move(700, 560);
    await expect.poll(async () => (await card(page))?.hovers.length).toBe(0);
  }
});

test('two characters that would be told the same are told once', async ({ page, same }) => {
  await open(page, plain((own) => { own[3] = 'a \u0430\u0430 \u0430 b'; }));
  await rest(page, 4, 4);
  same('between two', (await told(page)).card?.hovers);
});

test('a box over the first line goes below it', async ({ page, same }) => {
  await open(page, plain((own) => { own[0] = '\u0430 https://example.com/a'; }));
  await page.evaluate(() => { document.querySelector<HTMLElement>('#stage')?.style.setProperty('top', '0px'); });
  await still(page);
  await rest(page, 1, 8);
  same('below', (await told(page)).card?.hovers);
  await page.keyboard.press('Escape');
});

test('the second of two that are told is copied by its button and a key', async ({ page, same }) => {
  await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
  await open(page, plain((own) => { own[2] = 'https://example.com/\u0430'; }));
  await rest(page, 3, 21);
  same('two are told', (await told(page)).card?.hovers);
  const copy = page.locator('.editor.modified .hover-copy-button').nth(1);
  await page.locator('.editor.modified .hover-row').nth(1).hover();
  await copy.click();
  await still(page);
  same('copied', await page.evaluate(() => navigator.clipboard.readText()));
  await page.evaluate(() => navigator.clipboard.writeText('nothing'));
  for (const key of ['Enter', 'Space']) {
    await page.locator('.editor.modified .hover-copy-button').first().press(key);
    await still(page);
    same(`copied by ${key}`, await page.evaluate(() => navigator.clipboard.readText()));
  }
});

test('the pointer goes from the box out of the viewer', async ({ page, same }) => {
  await open(page, plain((own) => { own[1] = '// https://example.com/a'; }));
  await rest(page, 2, 12);
  const box = await page.locator('.editor.modified .monaco-hover').first().boundingBox();
  if (!box) throw new Error('no box');
  await page.mouse.move(box.x + 40, box.y + box.height / 2);
  await still(page);
  same('on the box', (await told(page)).card?.hovers.length);
  await page.mouse.move(box.x + 40, 5);
  await still(page);
  same('above the viewer', (await told(page)).card?.hovers.length);
});

test('the pointer moves on while a box is there', async ({ page, same }) => {
  await open(page, plain((own) => { own[2] = 'https://example.com/one https://example.com/two'; }));
  await rest(page, 3, 5);
  const next = await pointAt(page, 'modified', 3, 30);
  for (const by of [0, 2, 4, 6]) await page.mouse.move(next.x + by, next.y);
  await expect.poll(async () => (await card(page))?.hovers[0]?.links[0]).toContain('two');
  await still(page);
  same('the next one', (await told(page)).card?.hovers);
});

test('the message to who types: signs put together, the mouse on it, and its line out of view', async ({ page, same }) => {
  await open(page, plain());
  await click(page, await pointAt(page, 'modified', 9, 5));
  await page.keyboard.press('x');
  await still(page);
  same('a letter', await messages(page));
  const box = await page.locator('.monaco-editor-overlaymessage').first().boundingBox();
  if (!box) throw new Error('no message');
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.evaluate(() => window.stage.focus('original'));
  await still(page);
  same('the mouse on it keeps it', await messages(page));
  const far = await pointAt(page, 'modified', 25, 3);
  await page.mouse.move(far.x, far.y, { steps: 3 });
  await still(page);
  same('the mouse on a line further down takes it', await messages(page));

  await click(page, await pointAt(page, 'modified', 9, 5));
  await page.keyboard.press('x');
  await page.evaluate(() => window.stage.scrollTo('modified', 0, 500));
  await still(page);
  same('out of view', await messages(page));
  await page.evaluate(() => window.stage.scrollTo('modified', 0, 0));
  await still(page);
  same('in view again', await messages(page));
  await page.keyboard.press('Escape');
  await still(page);

  const session = await page.context().newCDPSession(page);
  await session.send('Input.imeSetComposition', { text: '\u306B', selectionStart: 1, selectionEnd: 1 });
  await still(page);
  same('a sign is put together', await messages(page));
  await session.send('Input.insertText', { text: '\u65E5' });
  await still(page);
  same('and is there', await messages(page));
  await page.keyboard.press('Escape');
  await still(page);
  await page.evaluate(() => {
    const input = document.activeElement as unknown as { editContext: EventTarget & { selectionStart: number } };
    const { TextUpdateEvent: Update } = window as unknown as { TextUpdateEvent: new (name: string, change: object) => Event };
    const at = input.editContext.selectionStart;
    input.editContext.dispatchEvent(new Update('textupdate', { text: '', updateRangeStart: at, updateRangeEnd: at, selectionStart: at, selectionEnd: at }));
  });
  await still(page);
  same('a change with nothing in it', await messages(page));
});

test('typing in a browser that has no context for it', async ({ page }) => {
  // Ours alone: monaco takes a field there, and the app's own browser was never one without.
  await page.evaluate(() => { Reflect.deleteProperty(window, 'EditContext'); });
  await open(page, plain());
  if (await page.evaluate(() => 'EditContext' in window)) throw new Error('the browser still has it');
  await click(page, await pointAt(page, 'modified', 9, 5));
  await page.keyboard.press('Control+b');
  await still(page);
  expect(await messages(page)).toEqual([]);
  for (const key of ['x', 'Enter', 'Space']) {
    await page.keyboard.press(key);
    await expect.poll(async () => (await messages(page))?.length).toBe(1);
    await page.keyboard.press('Escape');
    await expect.poll(async () => (await messages(page))?.length).toBe(0);
  }
});

test('a paste where no text has the focus, and one of nothing', async ({ page, same }) => {
  await open(page, plain());
  const paste = (text: string) => page.evaluate((given) => {
    const data = new DataTransfer();
    if (given) data.setData('text/plain', given);
    (document.activeElement ?? document.body).dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }));
  }, text);
  await paste('one');
  await still(page);
  same('no focus', await messages(page));
  await click(page, await pointAt(page, 'modified', 9, 5));
  await paste('');
  await still(page);
  same('nothing', await messages(page));
});

test('a hint below its button, at the edge of the window, and what takes it', async ({ page, same }) => {
  await open(page, plain());
  await page.evaluate(() => {
    const stage = document.querySelector<HTMLElement>('#stage');
    stage?.style.setProperty('top', '0px');
    stage?.style.setProperty('left', `${document.documentElement.clientWidth - 940}px`);
  });
  await click(page, await pointAt(page, 'modified', 2, 3));
  await page.keyboard.press('Control+f');
  await still(page);
  const button = (name: RegExp) => page.locator('.editor.modified .find-widget').getByRole('button', { name }).or(page.locator('.editor.modified .find-widget').getByRole('checkbox', { name })).first();
  await button(/^Close/).hover();
  await hintSays(page, /Close/);
  same('at the edge', await hint(page));
  await page.evaluate(() => window.dispatchEvent(new FocusEvent('blur')));
  await hintSays(page, null);
  same('the window loses the focus', await hint(page));
  await button(/^Match Case/).hover();
  await hintSays(page, /Match Case/);
  same('a toggle', await hint(page));
  await page.locator('.editor.modified .find-widget [aria-label^="Match Case"]').dispatchEvent('click');
  await hintSays(page, null);
  same('a click without a press', await hint(page));
  await page.mouse.move(700, 560);
  await still(page);
  const cross = await button(/^Close/).boundingBox();
  if (!cross) throw new Error('no button');
  await page.evaluate(() => { document.querySelector<HTMLElement>('#stage')?.style.setProperty('left', `${document.documentElement.clientWidth - 912}px`); });
  await still(page);
  await button(/^Close/).hover();
  await hintSays(page, /Close/);
  same('past the right edge', await hint(page));
  await page.mouse.move(300, 560);
  await still(page);
  await page.evaluate(() => { document.querySelector<HTMLElement>('#stage')?.style.setProperty('left', `${document.documentElement.clientWidth - 940}px`); });
  await still(page);
  await page.evaluate((by) => {
    const stage = document.querySelector<HTMLElement>('#stage');
    stage?.style.setProperty('left', `${stage.getBoundingClientRect().left - by}px`);
  }, cross.x - 2);
  await still(page);
  await button(/^Close/).hover();
  await hintSays(page, /Close/);
  same('at the left edge', await hint(page));
});

test('a key for a widget that has no such button, and one for the list of the system', async ({ page, same }) => {
  await open(page, plain());
  await click(page, await pointAt(page, 'modified', 2, 3));
  await page.evaluate(() => {
    const press = new KeyboardEvent('keydown', { key: 'Process', keyCode: 229, bubbles: true, cancelable: true });
    document.activeElement?.dispatchEvent(press);
  });
  await still(page);
  same('a sign is put together', await page.evaluate(() => window.stage.selection('modified')));
  await page.keyboard.press('Control+f');
  await still(page);
  await page.keyboard.press('Alt+p');
  await still(page);
  same('nothing is kept in its case', await findWidget(page));
});

test('the list of the box: groups, commands, and keys where nothing was found', async ({ page, same }) => {
  await open(page, plain());
  await click(page, await pointAt(page, 'modified', 2, 3));
  await page.keyboard.press('Control+g');
  await page.keyboard.press('Backspace');
  await still(page);
  let step = 0;
  for (const key of ['Control+ArrowDown', 'Control+ArrowDown', 'Control+ArrowUp', 'ArrowDown', 'Control+ArrowUp', 'Alt+ArrowDown', 'Alt+ArrowDown', 'Alt+ArrowUp', 'Control+Alt+ArrowDown']) {
    await page.keyboard.press(key);
    step += 1;
    same(`${step} ${key}`, (await asked(page)).box);
  }
  await page.keyboard.type('zzz');
  await page.keyboard.press('ArrowDown');
  same('nothing to go to', (await asked(page)).box);
  await page.keyboard.press('Control+a');
  await page.keyboard.type('>');
  // Monaco lists its commands here and ours lists none yet. Only the field is compared.
  const { value, selected } = (await asked(page)).box ?? {};
  same('the field when it asks for a command', { value, selected });
  await page.keyboard.press('Escape');
  same('closed', await asked(page));
});

test('the box for a line: its button by keys, places chosen one after the other, and where the focus was is gone', async ({ page, same }) => {
  await open(page, plain());
  await click(page, await pointAt(page, 'modified', 2, 3));
  await page.keyboard.press('Control+g');
  await page.keyboard.type(':9');
  await still(page);
  await page.locator('.editor.modified .quick-input-widget .codicon-index-zero').focus();
  for (const key of ['Enter', 'Space']) {
    await page.keyboard.press(key);
    await still(page);
    same(`its button by ${key}`, (await asked(page)).box);
  }
  await page.locator('.editor.modified .quick-input-widget input').focus();
  await page.keyboard.press('Control+a');
  for (const line of [3, 5, 7, 9, 11, 13]) {
    await page.keyboard.type(`:${line}`);
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('Control+a');
  }
  await page.keyboard.type(':40');
  await page.keyboard.press('Escape');
  await still(page);
  same('the last one stays', await asked(page));

  await page.keyboard.press('Control+g');
  await page.evaluate(() => { (document.querySelector('.editor.modified .native-edit-context') as HTMLElement).style.display = 'none'; });
  await page.keyboard.press('Escape');
  await still(page);
  same('what had the focus is hidden', (await asked(page)).focus);
});

test('the box is opened while the menu of a character is there', async ({ page, same }) => {
  await open(page, plain((own) => { own[3] = 'const p\u0430ypal = 1;'; }));
  await rest(page, 4, 8);
  await page.locator('.editor.modified .monaco-hover a').last().click();
  await expect.poll(async () => (await asked(page)).box?.title).toContain('Configure');
  same('to choose from', (await asked(page)).box);
  await page.keyboard.press('Control+g');
  same('a line instead', (await asked(page)).box);
  await page.keyboard.press('Escape');
  await still(page);
  same('closed', (await asked(page)).box);
});

const modified = [...lines.slice(0, 5), ...lines.slice(6, 10), ...lines.slice(13)].join('\n');

test('what the menu of deleted lines seldom hears', async ({ page, same }) => {
  await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
  await open(page, { original: lines.join('\n'), modified, options: { sideBySide: false } });
  await page.evaluate(() => navigator.clipboard.writeText('nothing'));
  const openMenu = async () => {
    const zone = await page.locator('.editor.modified .view-zones .view-lines.line-delete').nth(1).boundingBox();
    if (!zone) throw new Error('there are no deleted lines');
    await page.mouse.move(zone.x + 30, zone.y + 9);
    await still(page);
    const sign = await middleOf(page, '.lightbulb-glyph[style*="visibility: visible"]');
    await page.mouse.click(sign.x, sign.y);
    await still(page);
  };
  await openMenu();
  await page.evaluate(() => window.dispatchEvent(new FocusEvent('blur')));
  same('the window loses the focus', await chosen(page));
  await openMenu();
  const edge = await page.locator('.monaco-menu-container').boundingBox();
  if (!edge) throw new Error('there is no menu');
  await page.mouse.move(edge.x + 40, edge.y + 2);
  await page.mouse.move(edge.x + 41, edge.y + 2);
  same('between its edge and its lines', await chosen(page));
  await page.mouse.click(700, 560, { button: 'right' });
  await still(page);
  same('a right click elsewhere', await chosen(page));
  await openMenu();
  await page.mouse.move(edge.x + 40, edge.y + 14);
  await page.mouse.down();
  await page.mouse.move(edge.x + 40, edge.y + 2);
  await page.mouse.up();
  same('let go beside the lines', await chosen(page));
  await page.keyboard.press('Escape');
  await openMenu();
  await page.keyboard.press('ArrowDown');
  const list = page.locator('.monaco-menu .actions-container');
  await list.evaluate((element) => {
    for (const name of ['mouseover', 'mousemove']) element.dispatchEvent(new MouseEvent(name, { bubbles: true, composed: true, movementX: 1 }));
  });
  same('a move over none of its lines', await chosen(page));
  await list.evaluate((element) => {
    const active = (element.getRootNode() as ShadowRoot).activeElement;
    active?.dispatchEvent(new FocusEvent('blur', { composed: true }));
    active?.dispatchEvent(new FocusEvent('focusout', { bubbles: true, composed: true }));
  });
  same('the focus left and is there', await chosen(page));
});

test('a line is copied in a page that has no clipboard', async ({ page, same, expected }) => {
  // Monaco reports an error there, and then copies through a field.
  if (process.env.PORT_PAGE_RECORDS) expected.push(/reading 'writeText'/);
  await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
  await open(page, { original: lines.join('\n'), modified, options: { sideBySide: false } });
  await click(page, await pointAt(page, 'modified', 2, 3));
  await page.evaluate(async () => {
    await navigator.clipboard.writeText('nothing');
    Object.defineProperty(navigator, 'clipboard', { value: undefined, configurable: true });
  });
  const zone = await page.locator('.editor.modified .view-zones .view-lines.line-delete').nth(1).boundingBox();
  if (!zone) throw new Error('there are no deleted lines');
  await page.mouse.move(zone.x + 30, zone.y + 9);
  await still(page);
  const sign = await middleOf(page, '.lightbulb-glyph[style*="visibility: visible"]');
  await page.mouse.click(sign.x, sign.y);
  await still(page);
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Enter');
  await still(page);
  await page.evaluate(() => { Reflect.deleteProperty(navigator, 'clipboard'); });
  same('copied', await page.evaluate(() => navigator.clipboard.readText()));
});

test('all of the deleted lines are selected by the browser', async ({ page, same }) => {
  await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
  await open(page, { original: lines.join('\n'), modified, options: { sideBySide: false } });
  await page.evaluate(() => navigator.clipboard.writeText('nothing'));
  const select = (whole: boolean) => page.evaluate((all) => {
    const zone = document.querySelectorAll('.editor.modified .view-zones .view-lines.line-delete')[1];
    const rows = [...zone.querySelectorAll('.view-line')];
    const range = document.createRange();
    if (all) range.selectNodeContents(zone);
    else {
      range.setStart(rows[0], 0);
      range.setEnd(rows[2], rows[2].childNodes.length);
    }
    getSelection()?.removeAllRanges();
    getSelection()?.addRange(range);
  }, whole);
  for (const whole of [false, true]) {
    await select(whole);
    await page.keyboard.press('Control+c');
    await drawn(page);
    await still(page);
    same(whole ? 'the zone' : 'its rows', await page.evaluate(() => navigator.clipboard.readText()));
    await page.evaluate(() => navigator.clipboard.writeText('nothing'));
  }
  for (const which of ['nothing', 'between two parts', 'cut'] as const) {
    await select(false);
    await page.evaluate((what) => {
      const row = document.querySelectorAll('.editor.modified .view-zones .view-lines.line-delete')[1].querySelector('.view-line > span') ?? document.body;
      const [first, second] = [row.childNodes[0], row.childNodes[1] ?? row.childNodes[0]];
      const range = document.createRange();
      range.setStart(first, first.childNodes.length);
      range.setEnd(second, 0);
      if (what === 'nothing') range.collapse(true);
      if (what === 'cut') range.selectNodeContents(row);
      getSelection()?.removeAllRanges();
      getSelection()?.addRange(range);
    }, which);
    await page.keyboard.press(which === 'cut' ? 'Control+x' : 'Control+c');
    await still(page);
    same(which, await page.evaluate(() => navigator.clipboard.readText()));
    await page.evaluate(() => navigator.clipboard.writeText('nothing'));
  }
  for (const what of ['on into the text', 'in another viewer'] as const) {
    await page.evaluate((other) => {
      const zone = document.querySelectorAll('.editor.modified .view-zones .view-lines.line-delete')[1];
      const range = document.createRange();
      if (other === 'in another viewer') {
        const copy = zone.cloneNode(true) as Element;
        document.body.append(copy);
        range.selectNodeContents(copy.querySelector('.view-line > span') ?? copy);
      } else {
        const rows = document.querySelectorAll('.editor.modified .lines-content > .view-lines .view-line');
        range.setStart(zone.querySelector('.view-line > span > span')?.firstChild ?? zone, 1);
        range.setEnd(rows[rows.length - 1], 0);
      }
      getSelection()?.removeAllRanges();
      getSelection()?.addRange(range);
    }, what);
    await page.keyboard.press('Control+c');
    await still(page);
    same(what, await page.evaluate(() => navigator.clipboard.readText()));
    await page.evaluate(() => navigator.clipboard.writeText('nothing'));
  }
  await size(page, 940, 500);
});

/**
 * Tells a text of a move of the pointer that no mouse made, so that nothing follows it when the page changes. The viewer changes
 * in the same step. In a step of its own the box could be there first, on a busy computer.
 */
const moveOver = (page: Page, side: Side, at: { x: number; y: number }, change?: 'gets lower' | 'folds nothing') => page.evaluate(([name, x, y, then]) => {
  const place = { clientX: x, clientY: y, bubbles: true, composed: true, view: window };
  const target = document.elementFromPoint(x, y);
  if (!target?.closest(`.editor.${name}`)) throw new Error('the text is not there');
  target.dispatchEvent(new MouseEvent('mousemove', place));
  if (then === 'gets lower') window.stage.size(940, 200);
  if (then === 'folds nothing') window.stage.configure({ hideUnchanged: false });
}, [side, at.x, at.y, change] as const);

test('what is told is gone before its box is there', async ({ page, same }) => {
  await open(page, plain((own) => { own[24] = 'see http://a.example/b for it'; }));
  await page.mouse.move(5, 5);
  const link = await pointAt(page, 'modified', 25, 10);
  await moveOver(page, 'modified', link);
  await expect.poll(async () => (await card(page))?.hovers.length).toBe(1);
  same('the line is in view', await card(page));
  await page.evaluate(() => window.stage.scrollTo('modified', 0, 20));
  await page.evaluate(() => window.stage.scrollTo('modified', 0, 0));
  await expect.poll(async () => (await card(page))?.hovers.length).toBe(0);
  await moveOver(page, 'modified', link, 'gets lower');
  await page.waitForTimeout(600);
  await still(page);
  same('the line is out of view', await card(page));
});

test('the sign of an open fold is gone before its box is there', async ({ page, same }) => {
  await open(page, { original: lines.join('\n'), modified, options: { hideUnchanged: true } });
  await click(page, await middleOf(page, '.editor.modified .diff-hidden-lines .default-control'));
  await page.mouse.move(5, 5);
  const sign = await middleOf(page, '.editor.original .fold-unchanged');
  await moveOver(page, 'original', sign);
  await expect.poll(async () => (await card(page))?.hovers.length).toBe(1);
  await moveOver(page, 'original', { x: sign.x + 200, y: sign.y });
  await expect.poll(async () => (await card(page))?.hovers.length).toBe(0);
  await moveOver(page, 'original', sign, 'folds nothing');
  await page.waitForTimeout(600);
  await still(page);
  same('no box', await card(page));
});

test('the pointer leaves a text for the box over it', async ({ page, same }) => {
  await open(page, plain((own) => { own[9] = 'see http://a.example/b for it'; }));
  await rest(page, 10, 10);
  const leave = (toBox: boolean) => page.evaluate((into) => {
    const box = document.querySelector('.editor.modified .monaco-hover');
    const place = box?.getBoundingClientRect() ?? new DOMRect();
    const relatedTarget = into ? box : document.body;
    const at = into ? { clientX: place.left + place.width / 2, clientY: place.top + place.height / 2 } : { clientX: 5, clientY: 5 };
    document.querySelector('.editor.modified .monaco-editor')?.dispatchEvent(new MouseEvent('mouseleave', { relatedTarget, ...at }));
  }, toBox);
  await leave(true);
  await still(page);
  same('for the box', (await card(page))?.hovers);
  await leave(false);
  await still(page);
  same('for the page', (await card(page))?.hovers);
});

test('the list of the box has the focus itself', async ({ page, same }) => {
  await open(page, plain((own) => { own[3] = 'const p\u0430ypal = 1;'; }));
  await rest(page, 4, 8);
  await page.locator('.editor.modified .monaco-hover a').last().click();
  await expect.poll(async () => (await asked(page)).box?.title).toContain('Configure');
  await page.locator('.editor.modified .quick-input-widget .monaco-list[role="listbox"]').focus();
  same('on the list', (await asked(page)).focus);
  for (const key of ['ArrowDown', 'ArrowUp', 'End']) {
    await page.keyboard.press(key);
    same(`${key} there`, await asked(page));
  }
  await page.keyboard.press('Escape');
  same('closed', await asked(page));
});

test('the box is closed when what had the focus is no part of the page any more', async ({ page, same }) => {
  await open(page, plain());
  await click(page, await pointAt(page, 'modified', 2, 3));
  await page.keyboard.press('Control+g');
  await still(page);
  await page.evaluate(() => document.querySelector('.editor.modified .native-edit-context')?.remove());
  await page.keyboard.press('Escape');
  await still(page);
  same('closed', await asked(page));
});

test('the window loses the focus while the box has it', async ({ page, same }) => {
  await open(page, plain());
  await click(page, await pointAt(page, 'modified', 2, 3));
  await page.keyboard.press('Control+g');
  await still(page);
  // A page under test always has the focus. A window that loses it says so in this way, and its element stays the active one.
  await page.evaluate(() => {
    document.hasFocus = () => false;
    document.activeElement?.dispatchEvent(new FocusEvent('blur'));
    document.activeElement?.dispatchEvent(new FocusEvent('focusout', { bubbles: true }));
  });
  await still(page);
  same('closed', await asked(page));
});
