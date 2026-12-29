/** The box over a text: going to a line or a character, the list of what it can do, its keys, its mouse and its end. */
import type { Page } from 'playwright/test';
import { test } from '../../../../../scripts/port-page/test';
import { click, open, pointAt, replace, size } from './helpers';
import { asked, quickBox, still } from './widgets';

const lines = Array.from({ length: 300 }, (_, index) => `let item_${index} = ${index};`);
lines[2] = 'let größe = "שלום";';
const original = lines.join('\n');
const modified = [...lines.slice(0, 50), 'added();', ...lines.slice(50)].join('\n');

async function into(page: Page, side: 'original' | 'modified' = 'modified', line = 1, column = 1) {
  await click(page, await pointAt(page, side, line, column));
}

async function goToLine(page: Page, side: 'original' | 'modified' = 'modified') {
  await into(page, side, 2, 3);
  await page.keyboard.press('Control+g');
  await still(page);
}

test('a line is typed, shown, and gone to', async ({ page, same }) => {
  await open(page, { original, modified });
  await goToLine(page);
  same('opened', await asked(page));
  await page.keyboard.type('120');
  same('a line', await asked(page));
  await page.keyboard.type(':9');
  same('and a column', await asked(page));
  await page.keyboard.press('Enter');
  same('accepted', await asked(page));
  await page.keyboard.press('Control+g');
  await page.keyboard.type('-1');
  same('from the end', await asked(page));
  await page.keyboard.press('Escape');
  same('closed', await asked(page));
});

/** Opens the box again with the list of what it can do, when what came before closed it. */
async function openAgain(page: Page) {
  if (await quickBox(page)) return;
  await page.keyboard.press('Control+g');
  await page.keyboard.press('Backspace');
  await still(page);
}

test('closing goes back to where the text was', async ({ page, same }) => {
  await open(page, { original, modified });
  await goToLine(page);
  await page.keyboard.type('200');
  same('shown far down', await asked(page));
  await page.keyboard.press('Escape');
  same('back after Escape', await asked(page));
  await page.keyboard.press('Control+g');
  await page.keyboard.type('200');
  await click(page, { x: 200, y: 150 });
  same('after a press on the other text', await asked(page));
  await click(page, { x: 700, y: 200 });
  await page.keyboard.press('Control+g');
  await page.keyboard.type('200');
  await click(page, { x: 700, y: 150 });
  same('after a press on the same text', await asked(page));
  await page.keyboard.press('Control+g');
  await page.keyboard.type('200');
  await page.mouse.click(300, 20);
  same('after a press outside the viewer', await asked(page));
});

test('what cannot be gone to', async ({ page, same }) => {
  await open(page, { original, modified });
  await goToLine(page);
  for (const [name, typed] of [['past the end', '9999'], ['nothing', '0'], ['no number', 'abc'], ['a column too far', '3:500'], ['letters outside ASCII', '١٢'], ['spaces', '  12  ']] as const) {
    await page.keyboard.press('Control+a');
    await page.keyboard.type(`:${typed}`);
    same(name, await asked(page));
  }
  await page.keyboard.press('Enter');
  same('accepted', await asked(page));
});

test('a character by its number, counted from one or from zero', async ({ page, same }) => {
  await open(page, { original, modified });
  await goToLine(page);
  await page.keyboard.type(':200');
  same('offset', await asked(page));
  const toggle = page.locator('.editor.modified .quick-input-widget [aria-label="Toggle Zero-Based Offset"]');
  await toggle.click();
  same('from zero', await asked(page));
  await page.keyboard.press('Shift+Tab');
  same('tabbed to the button', await asked(page));
  await page.keyboard.press('Space');
  same('switched by Space', await asked(page));
  await page.keyboard.press('Enter');
  same('switched by Enter', await asked(page));
  await page.keyboard.press('Escape');
  await page.keyboard.press('Control+g');
  await page.keyboard.type(':200');
  await toggle.click({ button: 'right' });
  same('the right button on it', await asked(page));
  await toggle.click();
  await page.keyboard.press('Escape');
  await into(page, 'original', 2, 1);
  await page.keyboard.press('Control+g');
  await page.keyboard.type(':10');
  same('the other text counts from zero too', await asked(page, 'original'));
  await page.locator('.editor.original .quick-input-widget [aria-label="Toggle Zero-Based Offset"]').click();
  await page.keyboard.press('Escape');
});

test('the list of what it can do, by the sign that is typed', async ({ page, same }) => {
  await open(page, { original, modified });
  await goToLine(page);
  await page.keyboard.press('Backspace');
  same('help', await asked(page));
  await page.keyboard.type('?sym');
  same('narrowed', await asked(page));
  await page.keyboard.press('Control+a');
  await page.keyboard.type('@');
  same('names', await asked(page));
  await page.keyboard.press('Control+a');
  await page.keyboard.type('zzz');
  same('nothing found', await asked(page));
  await page.keyboard.press('Control+a');
  await page.keyboard.press('Backspace');
  await page.keyboard.press('Enter');
  same('the first of help', await asked(page));
  await page.keyboard.press('Escape');
  same('closed', await asked(page));
});

test('the arrows and pages go along the list', async ({ page, same }) => {
  await open(page, { original, modified });
  await size(page, 940, 200);
  await goToLine(page);
  await page.keyboard.press('Backspace');
  same('a short room', await asked(page));
  let step = 0;
  for (const key of ['ArrowDown', 'ArrowDown', 'ArrowUp', 'ArrowUp', 'ArrowUp', 'PageDown', 'PageDown', 'PageUp', 'Control+End', 'Control+Home', 'End', 'Home']) {
    await page.keyboard.press(key);
    step += 1;
    same(`${step} ${key}`, await asked(page));
  }
});

test('the list scrolls with the wheel, and a row is pressed', async ({ page, same }) => {
  await open(page, { original, modified });
  await size(page, 940, 200);
  await goToLine(page);
  await page.keyboard.press('Backspace');
  const list = page.locator('.editor.modified .quick-input-widget .monaco-list[role="listbox"]');
  await list.hover();
  await page.mouse.wheel(0, 60);
  same('down', await asked(page));
  await page.mouse.wheel(0, -20);
  same('up', await asked(page));
  await page.mouse.wheel(0, -500);
  same('to the top', await asked(page));
  await page.locator('.editor.modified .quick-input-widget .quick-input-header').hover();
  await page.mouse.wheel(0, 60);
  same('beside the list the text scrolls', await asked(page));
  await page.locator('.editor.modified [role="listbox"] .monaco-list-row').nth(1).click({ button: 'middle' });
  same('a row with the middle button', await asked(page));
  await openAgain(page);
  // Whether the browser shows its own menu.
  await page.evaluate(() => window.addEventListener('contextmenu', (event) => Object.assign(window, { asked: event }), { capture: true, once: true }));
  await page.locator('.editor.modified [role="listbox"] .monaco-list-row').first().click({ button: 'right' });
  same('a row with the right button', { ...await asked(page), hasNoMenu: await page.evaluate(() => (window as unknown as { asked?: Event }).asked?.defaultPrevented) });
  await openAgain(page);
  await page.locator('.editor.modified [role="listbox"] .monaco-list-row').first().click();
  same('a row', await asked(page));
  await openAgain(page);
  await page.locator('.editor.modified .quick-input-widget .quick-input-header').click({ position: { x: 3, y: 3 } });
  same('a press on the box itself', await asked(page));
});

test('the focus goes back to what had it', async ({ page, same }) => {
  await open(page, { original, modified });
  await into(page, 'modified', 2, 3);
  await page.keyboard.press('Control+f');
  await still(page);
  await page.keyboard.press('Control+g');
  same('opened from the find field', await asked(page));
  await page.keyboard.press('Escape');
  same('back in the field', await asked(page));
  await page.keyboard.press('Control+g');
  await page.locator('.editor.modified .quick-input-widget input').press('Tab');
  same('Tab goes to the list', await asked(page));
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Control+g');
  same('asked again from the list', await asked(page));
});

test('rooms of all sizes, and new texts take it away', async ({ page, same }) => {
  await open(page, { original, modified });
  await goToLine(page);
  await page.keyboard.type('12');
  for (const [width, height] of [[900, 300], [560, 300], [300, 120], [940, 560]] as const) {
    await page.mouse.move(2, 2);
    await size(page, width, height);
    same(`${width} by ${height}`, await asked(page));
  }
  await replace(page, { original: modified, modified: original });
  same('other texts', await asked(page));
});

test('the right arrow at the end accepts and stays', async ({ page, same }) => {
  await open(page, { original, modified });
  await goToLine(page);
  await page.keyboard.type('77');
  await page.keyboard.press('ArrowLeft');
  await page.keyboard.press('ArrowRight');
  same('at the end again', await asked(page));
  await page.keyboard.press('ArrowRight');
  same('accepted and open', await asked(page));
  await page.keyboard.press('Escape');
  same('closed', await asked(page));
});
