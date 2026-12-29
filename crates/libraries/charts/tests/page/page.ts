/** What the page tests of the charts do with a page, ours or the one of Recharts. */
import type { Page } from 'playwright/test';

/** Waits until nothing in the page has changed for five frames. */
export async function settled(page: Page): Promise<void> {
  await page.evaluate(() => new Promise<void>((done) => {
    let before = '';
    let calm = 0;
    const look = () => {
      const now = document.body.innerHTML;
      calm = now === before ? calm + 1 : 0;
      before = now;
      if (calm < 5) requestAnimationFrame(look);
      else done();
    };
    look();
  }));
}

export async function press(page: Page, tool: string): Promise<void> {
  await page.locator('#tools').getByRole('button', { name: tool, exact: true }).click();
  await settled(page);
}

/**
 * The elements of the chart, a line for each: its depth, its name, its attributes and styles in the order of the alphabet, and its text.
 * The numbers that make an id its own are left out, and so is the mark Dioxus puts on what listens. What is missing too is what a page draws by itself with the values of a line of one point.
 */
export async function markup(page: Page): Promise<string[]> {
  return page.evaluate(() => {
    const lines: string[] = [];
    const plain = (value: string) => value.replace(/(recharts(?:-bar-|-area-|-pie-|))(?:_r_\w+?_|\d+)(?:-\d+)?/g, '$1');
    const walk = (node: Node, depth: number) => {
      const start = ' '.repeat(depth);
      if (node instanceof Text) {
        if (node.data) lines.push(`${start}"${node.data}"`);
        return;
      }
      if (!(node instanceof HTMLElement || node instanceof SVGElement)) return;
      const attributes = [...node.attributes].filter(({ name }) => name !== 'style' && name !== 'data-dioxus-id').map(({ name, value }) => `${name}=${plain(value)}`);
      const styles = [...node.style].map((name) => `${name}:${node.style.getPropertyValue(name)}`);
      lines.push([start + node.localName, ...attributes.sort(), ...styles.sort()].join(' | '));
      if (!node.classList.contains('recharts-area-dots')) for (const child of node.childNodes) walk(child, depth + 1);
    };
    const chart = document.querySelector('#frame > *');
    if (chart) walk(chart, 0);
    return lines;
  });
}

/** The tooltip, the cursor, the dot and the lit part: all that a pointer changes. */
const SHOWN = /recharts-(tooltip-wrapper|tooltip-cursor|active-shape|active-dot)/;

/** The lines of those elements and of all in them. */
export function shown(lines: string[]): string[] {
  let inside = Infinity;
  return lines.filter((line) => {
    const depth = line.length - line.trimStart().length;
    if (depth <= inside) inside = SHOWN.test(line) ? depth : Infinity;
    return inside !== Infinity;
  });
}

/** A short text that is another one when `lines` differ, with the first of them to read. */
export function digest(lines: string[]): { count: number; first: string[]; sum: number } {
  let sum = 0;
  for (const letter of lines.join('\n')) sum = (Math.imul(sum, 31) + (letter.codePointAt(0) ?? 0)) >>> 0;
  return { count: lines.length, first: lines.slice(0, 40), sum };
}
