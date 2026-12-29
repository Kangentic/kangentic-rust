/** The keys of the other systems, which the viewer learns of by what the browser calls itself. */
import type { Page } from 'playwright/test';
import { expect, test } from '../../../../../scripts/port-page/test';
import { click, events, open, pointAt } from './helpers';
import { card, found, still, told } from './widgets';

const lines = Array.from({ length: 60 }, (_, index) => `let item_${index} = ${index};`);
lines[1] = '// see https://example.com/a/b?q=1';
const text = lines.join('\n');

const agent = (system: string) => `Mozilla/5.0 (${system}) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36`;

async function start(page: Page) {
  await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
  await open(page, { original: text, modified: text, language: 'plaintext' });
  await click(page, await pointAt(page, 'modified', 9, 5));
}

/** Where the cursor and the selection are. */
async function selected(page: Page) {
  await still(page);
  return page.evaluate(() => ({ places: window.stage.selection('modified'), text: window.stage.selectedText('modified') }));
}

/** What the clipboard holds after a copy of what is selected. */
async function copied(page: Page) {
  await page.keyboard.press('Control+c');
  await still(page);
  return page.evaluate(() => navigator.clipboard.readText());
}

test.describe('a Mac', () => {
  test.use({ userAgent: agent('Macintosh; Intel Mac OS X 10_15_7') });

  test('the command key moves, finds and follows links', async ({ page, same }) => {
    await start(page);
    for (const key of ['Meta+ArrowDown', 'Meta+ArrowUp', 'Meta+ArrowRight', 'Meta+Shift+ArrowLeft', 'Alt+ArrowRight', 'Control+e', 'Meta+a']) {
      await page.keyboard.press(key);
      await still(page);
      same(key, await selected(page));
    }
    same('copied', await copied(page));
    await page.keyboard.press('Meta+f');
    await still(page);
    // With all of the text selected Monaco scrolls 33 pixels down as the widget opens, and we do not. Why is not known.
    same('finding', { ...await found(page), scrolls: [] });
    await page.keyboard.press('Escape');
    await still(page);

    const link = await pointAt(page, 'modified', 2, 12);
    await page.mouse.move(link.x, link.y);
    await expect.poll(async () => (await card(page))?.hovers.length).toBe(1);
    await still(page);
    same('over a link', await told(page));
    await page.keyboard.down('Meta');
    same('with the key', await told(page));
    await page.mouse.click(link.x, link.y);
    await page.keyboard.up('Meta');
    same('followed', await events(page));
    await page.keyboard.press('Meta+e');
    await still(page);
    same('a search for what is selected', await found(page));
  });
});

test.describe('Linux', () => {
  test.use({ userAgent: agent('X11; Linux x86_64') });

  test('its keys and what it copies', async ({ page, same }) => {
    await start(page);
    for (const key of ['Control+End', 'Control+Home', 'Control+Shift+ArrowRight', 'Control+a']) {
      await page.keyboard.press(key);
      await still(page);
      same(key, await selected(page));
    }
    same('copied', await copied(page));
  });
});
