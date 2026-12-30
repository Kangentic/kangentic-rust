/** What the viewer says when the browser refuses what it asks of it, and that it shows both texts all the same. Monaco has no such words. */
import type { Page } from 'playwright/test';
import { expect, test } from '../../../../../scripts/port-page/test';
import { events, open } from './helpers';

test.skip(Boolean(process.env.PORT_PAGE_RECORDS), 'Monaco says nothing of this');
test.use({ expected: [/^fault (place_not_measured|sash_not_shown)$/] });

/** Letters of an uneven width, whose places the viewer has to measure. */
const texts = { original: 'const acme = "\u8a08\u753b 1";\n', modified: 'const acme = "\u8a08\u7b97 2";\n' };

/** The faults of the diff that is open, as they are told from now on, each once. */
async function faults(page: Page, heard: Set<string>): Promise<string[]> {
  for (const word of await events(page)) if (word.startsWith('fault ')) heard.add(word);
  return [...heard].sort();
}

/** Both texts are drawn, whatever was refused. */
async function bothDrawn(page: Page): Promise<void> {
  for (const side of ['original', 'modified']) await expect(page.locator(`#stage .editor.${side} .view-lines > .view-line`).first()).toContainText('const acme');
}

test('a character whose place the browser does not give is told', async ({ page }) => {
  await page.evaluate(() => { Range.prototype.setStart = () => { throw new Error('refused'); }; });
  await open(page, texts);
  const heard = new Set<string>();
  await expect.poll(() => faults(page, heard)).toEqual(['fault place_not_measured']);
  await bothDrawn(page);
});

test('a bar between the texts that does not come is told', async ({ page }) => {
  await page.evaluate(() => {
    const real = Node.prototype.appendChild;
    Node.prototype.appendChild = function <Child extends Node>(this: Node, child: Child): Child {
      if (child instanceof Element && child.classList.contains('monaco-sash')) throw new Error('refused');
      return real.call(this, child) as Child;
    };
  });
  await open(page, texts);
  const heard = new Set<string>();
  await expect.poll(() => faults(page, heard)).toEqual(['fault sash_not_shown']);
  await expect(page.locator('#stage .monaco-diff-editor > .monaco-sash')).toHaveCount(0);
  await bothDrawn(page);
});
