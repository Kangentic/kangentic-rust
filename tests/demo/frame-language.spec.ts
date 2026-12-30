/**
 * The Settings scene that switches the language does so in place, because a page cannot restart.
 */
import { expect, type Page } from '@playwright/test';
import path from 'node:path';
import { readdirSync, readFileSync } from 'node:fs';
import { parsePoFile } from '@lingui/format-po';
import { test, collectUnexpectedErrors, gotoScene } from './demo-frame';

// The site frame's size, which every terminal recording was made for (demo/README.md,
// geometry): the window geometry in the scenes and the state blobs below is fractional, so this
// is what gives a default-rect window its recorded 154 by 37 grid (a fitted floating window takes
// its recording's grid at any display scale), and it is wide enough for the Changes panel's file
// tree and split diff to lay out side by side.
test.use({ viewport: { width: 1600, height: 1000 } });

// ---- the display language switch ---------------------------------------------------------------
// A page cannot restart, so Restart now on a display language switches the frame in place
// (demo/README.md, Display language). Its texts are a file that only the switch fetches. Then every
// component is drawn again, and one that is not would keep its English, which the scan below catches.

const GERMAN_CATALOG_DIR = path.resolve(__dirname, '..', '..', 'crates', 'shared', 'i18n', 'locales', 'de');

/**
 * The German renderer catalogs (main's src-main.po never loads in a window), as English message to
 * German text, for the messages with no context that German renders differently.
 */
function readGermanCatalog(): Map<string, string> {
  const catalog = new Map<string, string>();
  for (const file of readdirSync(GERMAN_CATALOG_DIR)) {
    if (!file.endsWith('.po') || file === 'src-main.po') continue;
    for (const item of parsePoFile(readFileSync(path.join(GERMAN_CATALOG_DIR, file), 'utf8')).items) {
      const translation = item.msgstr[0] ?? '';
      if (item.obsolete || item.msgctxt !== null || translation === '' || translation === item.msgid) continue;
      if (!catalog.has(item.msgid)) catalog.set(item.msgid, translation);
    }
  }
  return catalog;
}

/**
 * Visible text in the frame that is still an English message German translates: a component the
 * switch did not re-render. Only a message that renders as written is looked for, so none with a
 * placeholder, a tag, or an ICU quote. Agent text and persisted names stay English by design
 * (docs/architecture/i18n.md, What stays English), so terminals, cards and the board's column
 * names are skipped.
 */
async function textStillInEnglish(page: Page, englishMessages: string[]): Promise<string[]> {
  return page.evaluate((messages) => {
    const english = new Set(messages.filter((message) => !/[{}<>']/.test(message)));
    const columnNames = new Set(Array.from(document.querySelectorAll('[data-swimlane-name]')).map((lane) => lane.getAttribute('data-swimlane-name')));
    const where = (element: Element): string => element.closest('[data-testid]')?.getAttribute('data-testid') ?? element.tagName.toLowerCase();
    const found: string[] = [];
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      const text = (node.textContent ?? '').trim();
      const parent = node.parentElement;
      if (!parent || !english.has(text) || columnNames.has(text) || parent.closest('.xterm, [data-task-id]')) continue;
      if (!parent.checkVisibility({ opacityProperty: true, visibilityProperty: true })) continue;
      found.push(`"${text}" in ${where(parent)}`);
    }
    for (const field of Array.from(document.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>('input[placeholder], textarea[placeholder]'))) {
      if (english.has(field.placeholder) && field.checkVisibility()) found.push(`placeholder "${field.placeholder}" of ${where(field)}`);
    }
    return found;
  }, englishMessages);
}

interface LanguageRequestsWindow { __mockLanguageRestartRequests?: string[] }

const readLanguageRequests = (page: Page): Promise<string[]> =>
  page.evaluate(() => (window as unknown as LanguageRequestsWindow).__mockLanguageRestartRequests ?? []);

test('settings-language: a still holds the Switch to Deutsch? prompt and switches nothing', async ({ page }) => {
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await gotoScene(page, { view: 'settings-language', embed: '1', still: '1' });
  await expect(page.locator('[data-testid="language-restart-confirm"] h3')).toHaveText('Switch to Deutsch?');
  await expect(page.locator('html')).toHaveAttribute('lang', 'en');
  expect(await readLanguageRequests(page)).toEqual([]);
  expect(getUnexpectedErrors()).toEqual([]);
});

test('settings-language: Restart now switches the whole frame to German in place, and back to English', async ({ page }) => {
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  const languageFiles: string[] = [];
  page.on('request', (request) => {
    const name = /\/assets\/texts-([\w-]+)-[0-9a-f]{8}\.txt$/.exec(new URL(request.url()).pathname)?.[1];
    if (name) languageFiles.push(name);
  });
  const germanCatalog = readGermanCatalog();
  const germanLanguageLabel = germanCatalog.get('Language');
  expect(germanLanguageLabel, 'the German settings catalog translates the Language tab').toBeTruthy();
  await gotoScene(page, { view: 'settings-language', embed: '1' });
  const html = page.locator('html');
  const languageTab = page.locator('[data-testid="settings-tab-language"]');
  const prompt = page.locator('[data-testid="language-restart-confirm"]');
  const restartNow = page.locator('[data-testid="language-restart-confirm-confirm"]');
  // The live frame boots to the pose: Deutsch picked, its prompt up, nothing switched yet.
  await expect(prompt).toBeVisible();
  expect(languageFiles, 'a frame loads no language before somebody picks one').toEqual([]);
  await expect(languageTab).toContainText('Language');
  // In English the scan finds the frame's own labels, so an empty answer after the switch means
  // they changed rather than that the scan read nothing.
  expect((await textStillInEnglish(page, [...germanCatalog.keys()])).length).toBeGreaterThan(20);

  await restartNow.click();
  await expect(html).toHaveAttribute('lang', 'de');
  await expect(prompt).toHaveCount(0);
  await expect(languageTab).toContainText(germanLanguageLabel ?? '');
  await expect.poll(() => textStillInEnglish(page, [...germanCatalog.keys()]), { timeout: 5000 }).toEqual([]);

  await page.locator('[data-testid="display-language-toggle"]').click();
  await page.locator('[data-testid="display-language-option-en"]').click();
  await restartNow.click();
  await expect(html).toHaveAttribute('lang', 'en');
  await expect(prompt).toHaveCount(0);
  await expect(languageTab).toContainText('Language');
  // The mock's own call ran under the switch both times: it saved each language as main would.
  expect(await readLanguageRequests(page)).toEqual(['de', 'en']);
  expect(languageFiles, 'English is in the program, and German came once').toEqual(['de']);
  expect(getUnexpectedErrors()).toEqual([]);
});

interface DemoLanguageLoaderWindow { __demoLoadLanguage?: unknown }

test('settings-language: a switch that cannot load surfaces the restart failure toast and leaves the frame in English', async ({ page }) => {
  // boot.js wraps the mock's setLanguageAndRestart. The mock runs first, then the switch loads. A
  // build without the switch (demo/core.mts) must throw, so the renderer's own failure
  // path runs. A wrapper that swallowed the error, or resolved before the switch landed, would
  // close the prompt in silence on a frame that is still English, and no toast would come.
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await gotoScene(page, { view: 'settings-language', embed: '1' });
  const html = page.locator('html');
  const prompt = page.locator('[data-testid="language-restart-confirm"]');
  await expect(prompt).toBeVisible();
  await expect(html).toHaveAttribute('lang', 'en');

  await page.evaluate(() => { delete (window as unknown as DemoLanguageLoaderWindow).__demoLoadLanguage; });
  await page.locator('[data-testid="language-restart-confirm-confirm"]').click();

  const failureToast = page.locator('[data-testid="toast"][data-variant="error"]');
  await expect(failureToast.locator('[data-testid="toast-title"]')).toHaveText("Couldn't restart");
  await expect(prompt).toHaveCount(0);
  await expect(html).toHaveAttribute('lang', 'en');
  // The mock ran first: it recorded the request before the missing loader failed the switch.
  expect(await readLanguageRequests(page)).toEqual(['de']);
  expect(getUnexpectedErrors()).toEqual([]);
});
