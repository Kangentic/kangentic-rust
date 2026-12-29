/** The scrollbars, the bar between the texts, the marks beside them, and the wheel. */
import type { Page } from 'playwright/test';
import { expect, test } from '../../../../../scripts/port-page/test';
import { click, configure, drawn, events, middleOf, open, scrolls, seen, settled, size } from './helpers';

const lines = Array.from({ length: 200 }, (_, index) => `item_${index}(first, second);`);
lines[2] = `let long = "${'abcdefghi '.repeat(40)}";`;
const original = lines.join('\n');
const modified = [...lines.slice(0, 40), 'added();', ...lines.slice(40, 150), ...lines.slice(155)].join('\n');

const slider = (side: string, direction: string) => `.editor.${side} .editor-scrollable > .scrollbar.${direction} > .slider`;

async function hold(page: Page, at: { x: number; y: number }, button: 'left' | 'right' | 'middle' = 'left') {
  await page.mouse.move(at.x, at.y);
  await page.mouse.down({ button });
  await drawn(page);
}

async function goTo(page: Page, x: number, y: number) {
  await page.mouse.move(x, y);
  await drawn(page);
}

test('the bar down is dragged and pressed', async ({ page, same }) => {
  await open(page, { original, modified });
  await events(page);
  const at = await middleOf(page, slider('modified', 'vertical'));
  await hold(page, at);
  same('held', await seen(page));
  await goTo(page, at.x, at.y + 50);
  same('dragged', await scrolls(page));
  await goTo(page, at.x - 130, at.y + 60);
  same('dragged beside the bar', await scrolls(page));
  await goTo(page, at.x - 200, at.y + 70);
  same('dragged far from the bar', await scrolls(page));
  await goTo(page, at.x, at.y + 80);
  same('back at the bar', await scrolls(page));
  await goTo(page, at.x, at.y + 900);
  same('to the end', await scrolls(page));
  await page.mouse.up();
  await goTo(page, at.x, at.y);
  same('let go', await scrolls(page));
  same('told', await events(page));

  await hold(page, { x: at.x, y: 250 });
  same('pressed above the slider', await scrolls(page));
  await goTo(page, at.x, 270);
  same('and dragged on', await scrolls(page));
  await page.mouse.up();
  await click(page, { x: at.x, y: 560 }, { button: 'right' });
  same('the right button beside the slider', await scrolls(page));
  const now = await middleOf(page, slider('modified', 'vertical'));
  await hold(page, now, 'right');
  await goTo(page, now.x, now.y + 60);
  same('the right button on the slider', await scrolls(page));
  await page.mouse.up({ button: 'right' });

  const left = await middleOf(page, slider('original', 'vertical'));
  await hold(page, left);
  await goTo(page, left.x, left.y - 40);
  await page.mouse.up();
  await settled(page);
  same('the bar of the other text', await seen(page));
});

test('a slider is held with a second button', async ({ page, same }) => {
  await open(page, { original, modified });
  const at = await middleOf(page, slider('modified', 'vertical'));
  await hold(page, at);
  await goTo(page, at.x, at.y + 30);
  await page.mouse.down({ button: 'middle' });
  await goTo(page, at.x, at.y + 60);
  same('it is let go', await scrolls(page));
  await page.mouse.up({ button: 'middle' });
  await page.mouse.up();
});

test('the bar across', async ({ page, same }) => {
  await open(page, { original, modified });
  const at = await middleOf(page, slider('original', 'horizontal'));
  await hold(page, at);
  await goTo(page, at.x + 40, at.y);
  same('dragged', await scrolls(page));
  await goTo(page, at.x + 50, at.y - 150);
  same('dragged far from the bar', await scrolls(page));
  await page.mouse.up();
  await hold(page, { x: 380, y: at.y });
  same('pressed right of the slider', await seen(page));
  await page.mouse.up();
});

test('a finger on a bar', async ({ page, same }) => {
  await open(page, { original, modified });
  const at = await middleOf(page, slider('modified', 'vertical'));
  await page.evaluate(({ x, y }) => {
    const told = { bubbles: true, cancelable: true, composed: true, clientX: x, clientY: y, pointerId: 78, pointerType: 'touch' };
    document.elementFromPoint(x, y)?.dispatchEvent(new PointerEvent('pointerdown', { ...told, button: 2, buttons: 2 }));
  }, { x: at.x, y: 450 });
  await drawn(page);
  same('it scrolls there', await scrolls(page));
});

test('the marks beside both texts', async ({ page, same }) => {
  await open(page, { original, modified });
  await hold(page, { x: 945, y: 400 });
  same('pressed', await scrolls(page));
  await goTo(page, 945, 420);
  same('dragged', await seen(page));
  await page.mouse.up();
  await hold(page, { x: 945, y: 430 });
  same('pressed on the slider', await scrolls(page));
  await goTo(page, 945, 300);
  same('and dragged', await scrolls(page));
  await page.mouse.up();
  await click(page, { x: 945, y: 320 }, { button: 'right' });
  same('the right button on the slider', await scrolls(page));
  await page.mouse.wheel(0, 240);
  await settled(page);
  same('the wheel', await scrolls(page));
});

test('the wheel', async ({ page, same }) => {
  await open(page, { original, modified });
  await page.mouse.move(200, 300);
  await page.mouse.wheel(0, 300);
  await settled(page);
  same('down on the left', await scrolls(page));
  await page.mouse.move(640, 300);
  await page.mouse.wheel(120, -60);
  await settled(page);
  same('across and up on the right', await scrolls(page));
  await page.keyboard.down('Shift');
  await page.mouse.wheel(0, 100);
  await settled(page);
  await page.keyboard.up('Shift');
  same('with Shift', await scrolls(page));
  await page.keyboard.down('Alt');
  await page.mouse.wheel(0, 100);
  await settled(page);
  await page.keyboard.up('Alt');
  same('with Alt', await seen(page));
  const kept = await page.evaluate(() => {
    const row = document.querySelector('#stage .editor.modified .view-line');
    const event = new WheelEvent('wheel', { bubbles: true, cancelable: true, deltaY: 100 });
    event.preventDefault();
    const other = new WheelEvent('wheel', { bubbles: true, cancelable: true, deltaY: 100 });
    window.addEventListener('wheel', (heard) => heard.preventDefault(), { capture: true, once: true });
    row?.dispatchEvent(other);
    return event.defaultPrevented;
  });
  expect(kept).toBe(true);
  await settled(page);
  same('one that somebody else took', await scrolls(page));
});

test('the bar between the texts', async ({ page, same }) => {
  await open(page, { original, modified });
  await page.evaluate(() => {
    const frame = document.createElement('iframe');
    frame.style.cssText = 'position: absolute; left: 0; top: 620px; width: 300px; height: 60px;';
    document.body.append(frame);
  });
  const look = () => page.evaluate(() => ({
    sash: [...(document.querySelector('.monaco-diff-editor > .monaco-sash')?.classList ?? [])].sort(),
    pointer: getComputedStyle(document.body).cursor,
    frame: document.querySelector('iframe')?.className,
  }));
  const at = await middleOf(page, '.monaco-diff-editor > .monaco-sash');
  await page.mouse.move(at.x, at.y);
  same('at first', await look());
  await expect.poll(async () => (await look()).sash).toContain('hover');
  same('after a while', await look());
  await page.mouse.move(at.x + 100, at.y);
  await drawn(page);
  same('left', await look());

  await hold(page, at);
  same('held', await look());
  await goTo(page, at.x + 120, at.y);
  same('dragged', { ...await look(), seen: await seen(page) });
  await goTo(page, at.x - 600, at.y);
  same('dragged to the left end', await seen(page));
  await goTo(page, at.x + 600, at.y);
  same('dragged to the right end', await seen(page));
  await goTo(page, at.x + 60, at.y);
  await page.mouse.up();
  same('let go', await look());
  await size(page, 1040, 560);
  same('in a wider room', await seen(page));
  await size(page, 940, 560);
  const now = await middleOf(page, '.monaco-diff-editor > .monaco-sash');
  await page.mouse.move(now.x, now.y);
  await page.mouse.dblclick(now.x, now.y);
  await settled(page);
  same('a double click', await seen(page));

  await hold(page, at);
  await goTo(page, at.x + 20, at.y);
  await page.evaluate(() => window.stage.close());
  same('closed while it is held', await page.evaluate(() => getComputedStyle(document.body).cursor));
  await page.mouse.up();
  same('and let go', await look());
});

test('rooms of all sizes', async ({ page, same }) => {
  await open(page, { original, modified });
  await events(page);
  for (const [width, height] of [[700, 400], [940, 400], [880, 300], [1000, 560]] as const) {
    await size(page, width, height);
    same(`${width} by ${height}`, await seen(page));
    same(`told of ${width}`, await events(page));
  }
  await configure(page, { wraps: true });
  same('wrapped', await seen(page));
  await size(page, 800, 500);
  same('narrow and wrapped', await seen(page));
  await size(page, 950, 500);
  same('wide and wrapped', await seen(page));
  await configure(page, { inlineWhenNarrow: false, wraps: false });
  await size(page, 200, 300);
  same('very narrow', await seen(page));
  await size(page, 3, 3);
  same('next to nothing', await seen(page));
});

test('wrapped from the start', async ({ page, same }) => {
  await open(page, { original, modified, options: { wraps: true } });
  same('at first', await seen(page));
  await size(page, 800, 500);
  same('narrow', await seen(page));
  await size(page, 950, 500);
  same('wide', await seen(page));
});
