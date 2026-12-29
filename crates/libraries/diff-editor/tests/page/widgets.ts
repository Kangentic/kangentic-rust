/**
 * What the tests read of the widgets over a text: the find widget, the box, the menu, hints and hovers. The same selectors read
 * monaco's page and ours.
 */
import type { Page } from 'playwright/test';
import { expect } from '../../../../../scripts/port-page/test';
import { settled } from './helpers';
import type { Side } from './helpers';

/** Waits until nothing slides or fades any more. A cursor that blinks does so for ever. */
export const faded = (page: Page) => page.evaluate(() => Promise.all(document.getAnimations()
  .filter((animation) => animation.effect?.getTiming().iterations !== Infinity)
  .map((animation) => animation.finished.catch(() => null))));

export async function still(page: Page) {
  await settled(page);
  await faded(page);
}

/** Which element has the focus, by what a person can tell of it. */
// Monaco counts its lists, and marks the one that had the focus last.
export const focused = async (page: Page) => (await page.evaluate(() => {
  let active = document.activeElement;
  while (active?.shadowRoot?.activeElement) active = active.shadowRoot.activeElement;
  if (!active || active === document.body) return 'the page';
  const side = active.closest('.editor.original') ? 'original ' : active.closest('.editor.modified') ? 'modified ' : '';
  const names = [...active.classList].filter((name) => !/^(focused|synthetic-focus)$/.test(name)).sort().join('.');
  return `${side}${active.localName}.${names} ${active.getAttribute('aria-label') ?? ''}`.trim();
}))?.replace(/\.last-focused|\.list_id(_\d+)?/g, '');

/** What was last said to a screen reader, alerts first. */
export const said = (page: Page) => page.evaluate(() =>
  [...document.querySelectorAll('.monaco-aria-container > div')].map((part) => part.textContent ?? '').filter(Boolean));

/** The find widget of one text, with all that it shows and lets be done. */
export const findWidget = (page: Page, side: Side = 'modified') => page.evaluate((name) => {
  const stage = document.querySelector('#stage');
  const editor = stage?.querySelector(`.editor.${name} .monaco-editor`);
  if (!stage || !editor) return null;
  const corner = stage.getBoundingClientRect();
  const round = (value: number) => Math.round(value) + 0;
  const box = (element: Element) => {
    const at = element.getBoundingClientRect();
    return [at.left - corner.left, at.top - corner.top, at.width, at.height].map(round).join(' ');
  };
  const classes = (element: Element) => [...element.classList].sort().join(' ');
  const marks = [...editor.querySelectorAll('.view-overlays [class*="ind"], .view-overlays [class*="selectionHighlight"]')]
    .map((mark) => `${box(mark)} ${classes(mark)}`).sort();
  const widget = editor.querySelector('.find-widget');
  const options = editor.querySelector('.findOptionsWidget');
  // Monaco keeps the parts for replacing in the page, and never shows them.
  const isShown = (part: Element) => !part.closest('.replace-part');
  const toggles = (root: Element) => [...root.querySelectorAll('.monaco-custom-toggle')].filter(isShown)
    .map((toggle) => `${toggle.getAttribute('aria-label')} ${toggle.getAttribute('aria-checked')} ${toggle.getAttribute('tabindex')} ${classes(toggle)}`);
  const sheet = stage.querySelector(`.editor.${name} .monaco-inputbox-message`);
  const sheetView = sheet?.closest<HTMLElement>('.context-view');
  const field = widget?.querySelector<HTMLTextAreaElement>('.find-part textarea');
  return {
    widget: widget && {
      classes: classes(widget), hidden: widget.getAttribute('aria-hidden'), box: getComputedStyle(widget).visibility === 'hidden' ? null : box(widget),
      value: field?.value, selected: [field?.selectionStart, field?.selectionEnd], placeholder: field?.placeholder,
      invalid: field?.getAttribute('aria-invalid') ?? null, disabled: field?.disabled, height: field?.offsetHeight,
      field: field ? classes(field) : '',
      frame: classes(widget.querySelector('.monaco-inputbox') ?? widget),
      lit: classes(widget.querySelector('.monaco-findInput') ?? widget),
      count: widget.querySelector('.matchesCount')?.textContent, title: widget.querySelector('.matchesCount')?.getAttribute('title'),
      toggles: toggles(widget),
      buttons: [...widget.querySelectorAll('.button:not(.toggle)')].filter(isShown)
        .map((button) => `${button.getAttribute('aria-label')} ${button.getAttribute('aria-disabled')} ${button.getAttribute('tabindex')} ${classes(button)}`),
    },
    options: options && getComputedStyle(options).display !== 'none' ? { box: box(options), toggles: toggles(options) } : null,
    message: sheet && sheetView && getComputedStyle(sheetView).display !== 'none' ? { says: sheet.textContent, box: box(sheet) } : null,
    marks,
    said: [...document.querySelectorAll('.monaco-aria-container > div')].map((part) => part.textContent ?? '').filter(Boolean),
  };
}, side);

/** What the find widget shows once all is quiet, and where the text is. */
export async function found(page: Page, side: Side = 'modified') {
  await still(page);
  return {
    ...await findWidget(page, side),
    focus: await focused(page),
    selection: await page.evaluate((name) => ({ places: window.stage.selection(name), text: window.stage.selectedText(name) }), side),
    scrolls: await page.evaluate((name) => window.stage.sizes(name).slice(3, 6), side),
  };
}

/** A hint of a button, or nothing. */
export const hint = (page: Page) => page.evaluate(() => {
  const stage = document.querySelector('#stage');
  const hover = stage?.querySelector('.workbench-hover-container');
  if (!stage || !hover) return null;
  const corner = stage.getBoundingClientRect();
  const box = (element: Element) => {
    const at = element.getBoundingClientRect();
    return [at.left - corner.left, at.top - corner.top, at.width, at.height].map((value) => Math.round(value) + 0).join(' ');
  };
  const classes = (element: Element | null) => element ? [...element.classList].sort().join(' ') : null;
  return {
    says: hover.textContent, box: box(hover), hover: classes(hover.querySelector('.monaco-hover')),
    arrow: classes(hover.querySelector('.workbench-hover-pointer')), view: classes(hover.closest('.context-view')),
  };
});

/** Reads a hint that covers what it is of. Such a one goes and comes again as long as the mouse stays there, in Monaco too. */
export async function blinkingHint(page: Page, says: RegExp) {
  let seen = await hint(page);
  await expect.poll(async () => {
    seen = await hint(page);
    return seen?.says ?? '';
  }).toMatch(says);
  return seen;
}

/** Waits until a hint is there, or until it is gone. */
export async function hintSays(page: Page, says: RegExp | null) {
  if (says) await expect.poll(async () => (await hint(page))?.says ?? '').toMatch(says);
  else await expect.poll(() => hint(page)).toBeNull();
  await faded(page);
}

/** The box over one text, or nothing while there is none. */
export const quickBox = (page: Page, side: Side = 'modified') => page.evaluate((name) => {
  const stage = document.querySelector('#stage');
  const widget = stage?.querySelector(`.editor.${name} .monaco-editor .quick-input-widget`);
  if (!stage || !widget || getComputedStyle(widget).display === 'none') return null;
  const corner = stage.getBoundingClientRect();
  const box = (element: Element) => {
    const at = element.getBoundingClientRect();
    return [at.left - corner.left, at.top - corner.top, at.width, at.height].map((value) => Math.round(value) + 0).join(' ');
  };
  const attributes = (element: Element, ...names: string[]) => names.map((each) => `${each}=${element.getAttribute(each) ?? '-'}`).join(' ');
  const field = widget.querySelector('input');
  // Monaco has a tree beside the list, which is never seen.
  const list = widget.querySelector('.monaco-list[role="listbox"]');
  return {
    box: box(widget),
    // Monaco keeps an empty one, which takes no room.
    title: [...widget.querySelectorAll('.quick-input-title')].filter((title) => title.getBoundingClientRect().height > 0).map((title) => title.textContent).join(),
    value: field?.value,
    selected: [field?.selectionStart, field?.selectionEnd],
    field: field && attributes(field, 'aria-label', 'aria-haspopup', 'aria-autocomplete', 'placeholder'),
    // The number a list has in its ids differs, so only the row it names is compared.
    named: field?.getAttribute('aria-activedescendant')?.split('_').at(-1) ?? '-',
    list: list && {
      box: box(list),
      is: `${attributes(list, 'aria-label')} ${list.getAttribute('aria-activedescendant')?.split('_').at(-1) ?? '-'} ${list.classList.contains('element-focused')}`,
    },
    // Monaco draws one more, of which the free room below the rows shows a sliver.
    rows: [...list?.querySelectorAll('.monaco-list-row') ?? []].filter((row) => !list || row.getBoundingClientRect().top < list.getBoundingClientRect().bottom - 7).map((row) => ({
      box: box(row), focused: row.classList.contains('focused'), says: row.getAttribute('aria-label'), shows: row.textContent,
      bold: [...row.querySelectorAll('.highlight')].map((part) => part.textContent),
    })),
    count: widget.querySelector('.monaco-count-badge')?.textContent,
    buttons: [...widget.querySelectorAll('.quick-input-header .monaco-custom-toggle, .quick-input-filter .monaco-custom-toggle')]
      // Monaco has one for ticking all rows, which is never shown.
      .filter((button) => button.getBoundingClientRect().width > 0)
      .map((button) => `${button.getAttribute('aria-label')} ${button.getAttribute('aria-checked')} ${button.classList.contains('checked')}`),
  };
}, side);

/** The menu beside deleted lines, which lies in a part of the page that no style of it reaches, and the sign that opens it. */
export const menu = (page: Page) => page.evaluate(() => {
  const stage = document.querySelector('#stage');
  if (!stage) return null;
  const corner = stage.getBoundingClientRect();
  const box = (element: Element) => {
    const at = element.getBoundingClientRect();
    return [at.left - corner.left, at.top - corner.top, at.width, at.height].map((value) => Math.round(value) + 0).join(' ');
  };
  const signs = [...stage.querySelectorAll<HTMLElement>('.lightbulb-glyph')]
    .filter((sign) => getComputedStyle(sign).visibility === 'visible' && sign.getBoundingClientRect().height > 0).map(box);
  const roots = [...document.querySelectorAll('.shadow-root-host')].map((host) => host.shadowRoot).filter((root) => root !== null);
  const found = roots.map((root) => root.querySelector('.monaco-menu-container')).find((each) => each !== null);
  // Monaco keeps a closed one in the page, with nothing of it shown.
  const open = found && found.getBoundingClientRect().width > 0 && {
    box: box(found),
    view: [...found.classList].sort().join(' '),
    menu: found.querySelector('.monaco-menu')?.className.replace('monaco-menu', '').trim(),
    rows: [...found.querySelectorAll('.action-item')].map((row) => {
      const entry = row.querySelector<HTMLElement>('.action-menu-item');
      const look = entry && getComputedStyle(entry);
      return `${box(row)} ${[...row.classList].sort().join(' ')} ${row.getAttribute('tabindex')} ${entry?.textContent} ${look?.color} ${look?.backgroundColor}`;
    }),
  };
  return { signs, menu: open || null };
});

/** What the menu and the focus are, and what was copied last. */
export async function chosen(page: Page) {
  await still(page);
  return { ...await menu(page), focus: await focused(page), copied: await page.evaluate(() => navigator.clipboard.readText()) };
}

/** The box, the focus, the cursor, what is marked for the box and where the text is. */
export async function asked(page: Page, side: Side = 'modified') {
  await still(page);
  return {
    box: await quickBox(page, side),
    focus: await focused(page),
    said: await said(page),
    selection: await page.evaluate((name) => window.stage.selection(name), side),
    scrolls: await page.evaluate((name) => window.stage.sizes(name).slice(3, 5), side),
    marked: await page.evaluate((name) => {
      const corner = document.querySelector('#stage')?.getBoundingClientRect();
      return [...document.querySelectorAll(`#stage .editor.${name} .rangeHighlight`)]
        .map((mark) => Math.round(mark.getBoundingClientRect().top - (corner?.top ?? 0)));
    }, side),
  };
}

/** The box of what is told about a place or said to who types, what is marked for it, and the links. */
export const card = (page: Page) => page.evaluate(() => {
  const stage = document.querySelector('#stage');
  if (!stage) return null;
  const corner = stage.getBoundingClientRect();
  const box = (element: Element) => {
    const at = element.getBoundingClientRect();
    return [at.left - corner.left, at.top - corner.top, at.width, at.height].map((value) => Math.round(value) + 0).join(' ');
  };
  const seen = (element: Element) => getComputedStyle(element).visibility !== 'hidden' && element.getBoundingClientRect().height > 0;
  const all = (selector: string) => [...stage.querySelectorAll(selector)].filter(seen);
  return {
    hovers: all('.monaco-editor .monaco-hover').filter((hover) => !hover.classList.contains('workbench-hover')).map((hover) => ({
      box: box(hover),
      rows: [...hover.querySelectorAll('.hover-row')].filter(seen).map((row) => `${box(row)} ${row.querySelector('.hover-contents')?.textContent}`),
      links: [...hover.querySelectorAll('a')].map((link) => `${box(link)} ${link.textContent} | ${link.getAttribute('title')} | ${link.getAttribute('data-href')}`),
      code: [...hover.querySelectorAll('code')].map((code) => code.textContent),
    })),
    messages: all('.monaco-editor-overlaymessage').filter((message) => !message.classList.contains('fadeOut'))
      .map((message) => `${box(message)} ${message.classList.contains('below')} ${message.textContent}`),
    marks: all('.hoverHighlight, .detected-link, .detected-link-active').map((mark) => `${box(mark)} ${[...mark.classList].sort().join(' ')}`).sort(),
  };
});

/** The boxes, the focus, the cursors, where the text is, and what was told. */
export async function told(page: Page, side: Side = 'modified') {
  await still(page);
  return {
    card: await card(page),
    focus: await focused(page),
    said: await said(page),
    selection: await page.evaluate((name) => window.stage.selection(name), side),
    scrolls: await page.evaluate((name) => window.stage.sizes(name).slice(3, 5), side),
  };
}
