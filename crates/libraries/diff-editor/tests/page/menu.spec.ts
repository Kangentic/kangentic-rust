/** The menu beside deleted lines: the sign that opens it, its keys and mouse, what it copies and how it ends. */
import type { Page } from 'playwright/test';
import { expect, test } from '../../../../../scripts/port-page/test';
import { drag, middleOf, open, size } from './helpers';
import { chosen, menu, still } from './widgets';

const lines = Array.from({ length: 60 }, (_, index) => `let item_${index} = ${index};`);
lines[11] = 'let größe = "שלום"; // Ünï';
lines[21] = '';
/** One line gone, three lines gone, an empty one gone, and one changed. */
const modified = [
  ...lines.slice(0, 5), ...lines.slice(6, 10), ...lines.slice(13, 21), ...lines.slice(22, 30), 'let changed = 0;', ...lines.slice(31),
].join('\n');
const original = lines.join('\n');

async function openInOne(page: Page, texts = { original, modified }) {
  await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
  await open(page, { ...texts, options: { sideBySide: false } });
  await page.evaluate(() => navigator.clipboard.writeText('nothing'));
}

/** Where the deleted lines with this number are, from the top. */
async function deleted(page: Page, index: number) {
  const zone = page.locator('.editor.modified .view-zones .view-lines.line-delete').nth(index);
  const box = await zone.boundingBox();
  if (!box) throw new Error(`there are no deleted lines ${index}`);
  return { x: box.x + 30, y: box.y + 9, height: box.height };
}

/** Puts the pointer on a deleted line and presses the sign that comes beside it. */
async function openMenu(page: Page, index: number, line = 0) {
  const at = await deleted(page, index);
  await page.mouse.move(at.x, at.y + line * 18);
  await still(page);
  const sign = await middleOf(page, '.lightbulb-glyph[style*="visibility: visible"]');
  await page.mouse.click(sign.x, sign.y);
  await still(page);
}

test('a sign comes beside deleted lines', async ({ page, same }) => {
  await openInOne(page);
  same('at first', await menu(page));
  const one = await deleted(page, 0);
  await page.mouse.move(one.x, one.y);
  await still(page);
  same('beside one line', await menu(page));
  const three = await deleted(page, 1);
  for (const line of [0, 1, 2]) {
    await page.mouse.move(three.x, three.y + line * 18);
    await still(page);
    same(`beside line ${line} of three`, await menu(page));
  }
  await page.mouse.move(700, 500);
  await still(page);
  same('gone on other lines', await menu(page));
  await page.mouse.move(three.x, three.y);
  await page.mouse.move(2, 2);
  await still(page);
  same('it stays outside the viewer', await menu(page));
});

test('the menu of one line, of three and of a changed one', async ({ page, same }) => {
  await openInOne(page);
  await openMenu(page, 0);
  same('one line', await chosen(page));
  await page.keyboard.press('Escape');
  same('closed by Escape', await chosen(page));
  await openMenu(page, 1, 1);
  same('three lines', await chosen(page));
  await page.keyboard.press('Escape');
  await openMenu(page, 2);
  same('an empty line', await chosen(page));
  await page.keyboard.press('Enter');
  same('the empty line copied', await chosen(page));
  await openMenu(page, 3);
  same('a changed line', await chosen(page));
  await page.keyboard.press('Enter');
  same('copied', await chosen(page));
});

test('the keys of the menu', async ({ page, same }) => {
  await openInOne(page);
  await openMenu(page, 1, 2);
  let step = 0;
  for (const key of ['ArrowDown', 'ArrowDown', 'ArrowUp', 'ArrowUp', 'End', 'Home', 'PageDown', 'PageUp', 'Tab', 'Shift+Tab', 'ArrowRight', 'a']) {
    await page.keyboard.press(key);
    step += 1;
    same(`${step} ${key}`, await chosen(page));
  }
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Enter');
  await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).not.toBe('nothing');
  same('the second line by Enter', await chosen(page));
  await openMenu(page, 1);
  await page.keyboard.press('Space');
  same('Space', await chosen(page));
  await page.keyboard.press('Escape');
});

test('the keys of a menu of one line', async ({ page, same }) => {
  await openInOne(page);
  await openMenu(page, 0);
  let step = 0;
  for (const key of ['ArrowDown', 'ArrowUp', 'End', 'Home', 'PageDown']) {
    await page.keyboard.press(key);
    step += 1;
    same(`${step} ${key}`, await chosen(page));
  }
  await page.keyboard.press('Enter');
  same('Enter', await chosen(page));
});

test('the mouse in the menu', async ({ page, same }) => {
  await openInOne(page);
  await openMenu(page, 1, 1);
  const rows = page.locator('.monaco-menu-container .action-item');
  await rows.nth(1).hover();
  same('over the second', await chosen(page));
  await rows.nth(0).hover();
  same('over the first', await chosen(page));
  await page.mouse.down();
  same('held', await chosen(page));
  await page.mouse.move(700, 500);
  same('left while held', await chosen(page));
  await page.mouse.up();
  same('let go outside', await chosen(page));
  await rows.nth(1).hover();
  await page.mouse.click(...await middle(page, rows.nth(1)));
  same('a row is chosen', await chosen(page));
  await openMenu(page, 1);
  await rows.nth(0).hover();
  await rows.nth(0).click({ button: 'right' });
  same('chosen with the right button', await chosen(page));
  await openMenu(page, 1);
  await rows.nth(1).dblclick();
  same('a double click', await chosen(page));
});

async function middle(page: Page, locator: ReturnType<Page['locator']>): Promise<[number, number]> {
  const box = await locator.boundingBox();
  if (!box) throw new Error('it is not there');
  return [box.x + box.width / 2, box.y + box.height / 2];
}

test('what closes the menu', async ({ page, same }) => {
  await openInOne(page);
  await openMenu(page, 0);
  await page.mouse.click(700, 500);
  same('a press on the text', await chosen(page));
  await openMenu(page, 0);
  await page.mouse.click(400, 10);
  same('a press outside the viewer', await chosen(page));
  await openMenu(page, 0);
  await page.mouse.click(700, 500, { button: 'right' });
  same('the right button elsewhere', await chosen(page));
  await page.evaluate(() => window.dispatchEvent(new FocusEvent('blur')));
  same('the window loses the focus', await chosen(page));
  await openMenu(page, 0);
  await page.evaluate(() => window.stage.focus('original'));
  same('something else gets the focus', await chosen(page));
  await openMenu(page, 0);
  await openMenu(page, 1);
  same('another menu takes its place', await chosen(page));
  await page.keyboard.press('Escape');
  await openMenu(page, 1);
  const padding = await middle(page, page.locator('.monaco-menu-container .actions-container'));
  await page.mouse.click(padding[0], padding[1] - 30);
  same('a press on the menu beside its lines', await chosen(page));
  await openMenu(page, 1);
  const box = await page.locator('.monaco-menu').boundingBox();
  if (!box) throw new Error('there is no menu');
  await page.mouse.click(box.x + box.width / 2, box.y + 2);
  same('a press on its edge', await chosen(page));
});

test('a low room puts the menu above', async ({ page, same }) => {
  await openInOne(page);
  await page.setViewportSize({ width: 1000, height: 300 });
  await openMenu(page, 1);
  same('low', await chosen(page));
  await page.keyboard.press('Escape');
  await page.setViewportSize({ width: 280, height: 620 });
  await size(page, 250, 560);
  await openMenu(page, 1);
  same('narrow', await chosen(page));
});

test('what the browser selects in deleted lines is copied as it is in the text', async ({ page, same }) => {
  await openInOne(page);
  const three = await deleted(page, 1);
  await drag(page, { x: three.x, y: three.y }, { x: three.x + 90, y: three.y + 36 });
  await page.keyboard.press('Control+c');
  await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).not.toBe('nothing');
  same('three rows', await page.evaluate(() => navigator.clipboard.readText()));
  await page.evaluate(() => navigator.clipboard.writeText('nothing'));
  await page.keyboard.press('Control+x');
  await still(page);
  same('a cut copies nothing', await page.evaluate(() => navigator.clipboard.readText()));
  await page.mouse.click(three.x, three.y);
  await page.keyboard.press('Control+c');
  await still(page);
  same('nothing selected', await page.evaluate(() => navigator.clipboard.readText()));
  same('selected', await page.evaluate(() => window.getSelection()?.toString()));
});

test('a browser that will not write the clipboard copies through a field', async ({ page, same, expected }) => {
  // Monaco reports that it could not, and then copies the other way.
  if (process.env.PORT_PAGE_RECORDS) expected.push(/not allowed/);
  await openInOne(page);
  await page.evaluate(() => {
    navigator.clipboard.writeText = () => Promise.reject(new Error('not allowed'));
  });
  await openMenu(page, 1);
  await page.keyboard.press('Enter');
  await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).not.toBe('nothing');
  same('copied', await chosen(page));
});
