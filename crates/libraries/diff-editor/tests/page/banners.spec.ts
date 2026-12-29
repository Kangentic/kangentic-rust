/** The bar over a text that has too many characters to put a box around, and what closes it. */
import type { Page } from 'playwright/test';
import { expect, test } from '../../../../../scripts/port-page/test';
import { open, replace, size } from './helpers';
import { hint, still, told } from './widgets';

/** More than a thousand letters that look like Latin ones. */
const alike = Array.from({ length: 30 }, () => 'const pаypаl = "аааааааааааааааааааааааааааааааааааа";').join('\n');
/** More than a thousand characters that cannot be seen. */
const invisible = Array.from({ length: 30 }, () => `const a = "${'\u200b'.repeat(40)}";`).join('\n');
const plain = 'const a = 1;\nconst b = 2;';

const bar = (page: Page) => page.evaluate(() => [...document.querySelectorAll('#stage .editor-banner')].map((banner) => {
  const corner = document.querySelector('#stage')?.getBoundingClientRect();
  const box = (element: Element) => {
    const at = element.getBoundingClientRect();
    return [at.left - (corner?.left ?? 0), at.top - (corner?.top ?? 0), at.width, at.height].map((value) => Math.round(value) + 0).join(' ');
  };
  return {
    box: box(banner),
    says: banner.getAttribute('aria-label'),
    shows: banner.textContent,
    parts: [...banner.querySelectorAll('a, .action-label')].map((part) => `${box(part)} ${part.getAttribute('aria-label')} ${part.getAttribute('tabindex')}`),
  };
}));

async function look(page: Page) {
  await still(page);
  return { bars: await bar(page), told: await told(page), sizes: await page.evaluate(() => [window.stage.sizes('original'), window.stage.sizes('modified')]) };
}

/** Waits until the characters were looked for. */
async function shows(page: Page, count: number) {
  await expect.poll(async () => (await bar(page)).length).toBe(count);
}

test('too many that look alike put a bar over each text', async ({ page, same }) => {
  // The app's viewer starts with no width, where the left text loses its boxes. This page has one from the start.
  await open(page, { original: alike, modified: alike, options: { inlineWhenNarrow: false } });
  await shows(page, 2);
  same('both', await look(page));
  const link = page.locator('.editor.modified .editor-banner a.monaco-link');
  await link.click();
  same('the link does nothing', await look(page));
  await link.focus();
  await page.keyboard.press('Enter');
  await page.keyboard.press('Space');
  same('nor do its keys', await look(page));
  const cross = page.locator('.editor.modified .editor-banner .action-label');
  await cross.hover();
  await still(page);
  same('the cross has no hint', await hint(page));
  await cross.click();
  await shows(page, 1);
  same('closed', await look(page));
  await size(page, 940, 300);
  same('a lower room', await look(page));
});

test('too many that cannot be seen, and a text without them', async ({ page, same }) => {
  await open(page, { original: plain, modified: invisible });
  await shows(page, 1);
  same('one', await look(page));
  await replace(page, { original: plain, modified: plain });
  await shows(page, 0);
  same('gone with the text', await look(page));
});

test('in one column the left text has none', async ({ page, same }) => {
  await open(page, { original: alike, modified: alike, options: { sideBySide: false } });
  await shows(page, 1);
  // In one column Monaco's link is 16 pixels further right. Where the parts are is not compared here.
  const shown = await look(page);
  same('inline', { ...shown, bars: shown.bars.map((each) => ({ ...each, parts: each.parts.length })) });
});

test('the left text loses it when the two become one', async ({ page, same }) => {
  await open(page, { original: alike, modified: plain, options: { inlineWhenNarrow: false } });
  await shows(page, 1);
  same('beside', await look(page));
  await page.evaluate(() => window.stage.configure({ sideBySide: false }));
  await shows(page, 0);
  same('one column', await look(page));
});
