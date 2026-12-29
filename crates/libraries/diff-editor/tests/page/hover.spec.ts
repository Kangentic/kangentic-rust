/** What is told of the place the pointer rests on, and the links of a text. */
import type { Page } from 'playwright/test';
import { expect, test } from '../../../../../scripts/port-page/test';
import { click, events, middleOf, open, pointAt } from './helpers';
import { card, still, told } from './widgets';

const lines = Array.from({ length: 40 }, (_, index) => `let item_${index} = ${index};`);
lines[1] = '// see https://example.com/a/b?q=1 and file:///tmp/x';
lines[3] = 'const pаypal = 1;';
lines[5] = `const long = '${'x'.repeat(21000)}';`;
lines[7] = '// inmemory://model/1#L20,3 and inmemory://model/1#nothing';
const original = lines.join('\n');
const modified = lines.map((line, index) => (index === 9 ? 'let changed = 9;' : line)).join('\n');

/** Rests the pointer there, and waits for the box. */
async function rest(page: Page, line: number, column: number, shows = true) {
  const at = await pointAt(page, 'modified', line, column);
  await page.mouse.move(at.x, at.y);
  await expect.poll(async () => (await card(page))?.hovers.length).toBe(shows ? 1 : 0);
  await still(page);
}

async function start(page: Page) {
  await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
  // Not a language with a worker of its own, whose hover the app does not have.
  await open(page, { original, modified, language: 'plaintext' });
}

test('who wrote a line is told, and copied', async ({ page, same }) => {
  await start(page);
  const notes = Array.from({ length: 40 }, (_, index) => `abcdef1${index % 10} Ünï Şönmez      `);
  await page.evaluate((texts) => window.stage.annotate('modified', texts, true), notes);
  await still(page);
  const at = await middleOf(page, '.editor.modified .blame-gutter-annotation', 2);
  await page.mouse.move(at.x, at.y);
  await expect.poll(async () => (await card(page))?.hovers.length).toBe(1);
  same('over the note', await told(page));
  await page.locator('.editor.modified .monaco-hover .hover-row').first().hover();
  await page.locator('.editor.modified .hover-copy-button').click();
  await still(page);
  same('copied', await page.evaluate(() => navigator.clipboard.readText()));
  await page.keyboard.press('Escape');
  same('after Escape', await told(page));
  await page.mouse.move(700, 560);
  same('gone', await told(page));
});

test('a link says where it leads and follows a click with the key held', async ({ page, same }) => {
  await start(page);
  same('at first', await told(page));
  await rest(page, 2, 12);
  same('over a link', await told(page));
  await page.keyboard.down('Control');
  same('with the key', await told(page));
  await page.keyboard.up('Control');
  same('without it', await told(page));
  await page.keyboard.down('Control');
  const at = await pointAt(page, 'modified', 2, 12);
  await page.mouse.click(at.x, at.y);
  await page.keyboard.up('Control');
  same('followed', await events(page));
  await page.mouse.click(at.x, at.y);
  same('a plain press follows nothing', await events(page));
  await page.mouse.move(700, 560);
  await rest(page, 2, 12);
  await page.locator('.editor.modified .monaco-hover a').click();
  same('the link in the box', await events(page));
  await page.locator('.editor.modified .monaco-hover a').click({ button: 'middle' });
  same('with the middle button', await events(page));
  await page.mouse.move(700, 560);
  await still(page);
  await rest(page, 8, 8);
  // Monaco's search for a definition says that it found none. There is no such search here.
  same('over a place in the text', { ...await told(page), said: [] });
  await page.keyboard.down('Control');
  const place = await pointAt(page, 'modified', 8, 8);
  await page.mouse.click(place.x, place.y);
  await page.keyboard.up('Control');
  same('gone to the place', await told(page));
  same('the cursor there', await page.evaluate(() => window.stage.selection('modified')));
  // A press on a link whose button comes up on another line follows nothing.
  await page.keyboard.down('Control');
  const link = await pointAt(page, 'modified', 2, 12);
  await page.mouse.move(link.x, link.y);
  await page.mouse.down();
  const below = await pointAt(page, 'modified', 3, 12);
  await page.mouse.move(below.x, below.y);
  await page.mouse.up();
  await page.keyboard.up('Control');
  same('let go on another line', await events(page));
});

test('a character that looks like another, and a long line', async ({ page, same }) => {
  await start(page);
  await rest(page, 4, 8);
  same('the character', await told(page));
  await page.locator('.editor.modified .monaco-hover a').last().click();
  await still(page);
  same('asked what to do', await told(page));
  await page.keyboard.press('Escape');
  await page.mouse.move(700, 560);
  await still(page);
  await rest(page, 6, 3);
  same('the long line', await told(page));
});

test('the box stays, goes and keeps the pointer', async ({ page, same }) => {
  await start(page);
  await rest(page, 2, 12);
  const box = await page.getByRole('tooltip').first().boundingBox();
  if (!box) throw new Error('no box');
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  same('on the box', await told(page));
  await page.mouse.down();
  await page.mouse.up();
  same('pressed on the box', await told(page));
  await page.keyboard.press('Escape');
  same('after Escape in the box', await told(page));
  await page.mouse.move(700, 560);
  await rest(page, 2, 12);
  await page.mouse.down();
  same('a press on the text takes it', await told(page));
  await page.mouse.up();
  await page.mouse.move(700, 560);
  await rest(page, 2, 12);
  await page.keyboard.press('ArrowDown');
  same('a key takes it', await told(page));
  await page.mouse.move(700, 560);
  await rest(page, 2, 12);
  await page.mouse.move(300, 10);
  await expect.poll(async () => (await card(page))?.hovers.length).toBe(0);
  same('left the viewer', await told(page));
});

test('the sign of an open fold says what it does', async ({ page, same }) => {
  await open(page, { original, modified, options: { hideUnchanged: true } });
  await click(page, await middleOf(page, '.editor.modified .diff-hidden-lines .default-control', 1));
  const sign = await middleOf(page, '.editor.original .fold-unchanged');
  await page.mouse.move(sign.x, sign.y);
  await expect.poll(async () => (await card(page))?.hovers.length).toBe(1);
  same('over the sign', await told(page));
  await page.mouse.move(700, 500);
  await still(page);
  same('gone on the text', await told(page));
});
