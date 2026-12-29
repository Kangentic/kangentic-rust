/** What a page test asks of either page, the library's or ours. */
import type { Page } from 'playwright/test';

/** Two frames, so that all of what was asked for is drawn. */
export const settle = (page: Page) => page.evaluate(() => new Promise<void>((done) => { requestAnimationFrame(() => requestAnimationFrame(() => done())); }));

/** Presses hidden buttons by script, which works while the mouse is held. */
export async function press(page: Page, ...names: string[]) {
  for (const name of names) {
    await page.evaluate((id) => {
      const button = document.getElementById(id);
      if (!button) throw new Error(`the page has no button ${id}`);
      button.click();
    }, name);
    await settle(page);
  }
}

/** What an example page wrote down in `data-told` of its root since the last time, a line for each. */
export async function told(page: Page): Promise<string[]> {
  await settle(page);
  return page.evaluate(() => {
    const { dataset } = document.documentElement;
    const lines = (dataset.told ?? '').split('\n').filter(Boolean);
    dataset.told = '';
    return lines;
  });
}

/** An element with all in it: tags, attributes, styles and texts. The order of the attributes and of the styles does not count. */
export async function markupOf(page: Page, selector: string) {
  await settle(page);
  return markupNow(page, selector);
}

/** The same without a wait for the next frame, for a page whose time stands still. */
export function markupNow(page: Page, selector: string) {
  return page.evaluate((wanted) => {
    const read = (element: Element): unknown => ({
      tag: element.tagName,
      ...Object.fromEntries([...element.attributes].filter(({ name }) => name !== 'data-dioxus-id').map(({ name, value }): [string, unknown] => [name, name === 'style'
        ? Object.fromEntries([...(element as HTMLElement).style].map((property) => [property, (element as HTMLElement).style.getPropertyValue(property)]).sort())
        : name === 'class' ? value.split(/\s+/).filter(Boolean).join(' ') : value]).sort(([one], [other]) => (one < other ? -1 : 1))),
      inside: [...element.childNodes].filter((node) => node.nodeType === 1 || (node.nodeType === 3 && node.textContent)).map((node) => (node.nodeType === 1 ? read(node as Element) : node.textContent)),
    });
    return [...document.querySelectorAll(wanted)].map(read);
  }, selector);
}
