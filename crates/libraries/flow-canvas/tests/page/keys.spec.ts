/** The keys on a card and on the canvas. */
import type { Page } from 'playwright/test';

import { expect, test } from '../../../../../scripts/port-page/test';
import { CARD, EMPTY, hold, press, seen, settle } from './steps';

test.beforeEach(async ({ page }) => {
  await expect(page.locator('#stage[data-ready=true]')).toBeVisible();
  await settle(page);
  // After the canvas has heard a key, this writes down whether it took the key from the browser.
  await page.evaluate(() => window.addEventListener('keydown', (event) => {
    const { dataset } = document.documentElement;
    dataset.told = `${dataset.told ?? ''}key ${event.key.replace(' ', 'Space')} ${event.defaultPrevented}\n`;
  }));
});

const focus = (page: Page, selector: string) => page.evaluate((name) => document.querySelector<HTMLElement>(name)?.focus(), selector);

test('the arrow keys move the chosen card', async ({ page, same }) => {
  await focus(page, CARD('one'));
  const push = async (name: string, ...keys: string[]) => {
    for (const key of keys) await page.keyboard.press(key);
    same(name, await seen(page));
  };
  await push('it is not chosen', 'ArrowRight');
  await press(page, 'choose');
  await push('right', 'ArrowRight');
  await push('left, below zero', 'ArrowLeft', 'ArrowLeft');
  await push('up', 'ArrowUp');
  await push('down, to zero', 'ArrowDown');
  await push('down', 'ArrowDown');
  await push('with Shift', 'Shift+ArrowRight');
  await push('with Ctrl', 'Control+ArrowDown');
  await push('other keys', 'a', 'Home', 'Tab');
  await focus(page, CARD('one'));
  await press(page, 'fix');
  await push('a fixed card', 'ArrowRight');
  await press(page, 'loosen');
  // A quarter of a pixel, which a drag on a canvas of another zoom leaves behind.
  await page.mouse.move(200, 150);
  await page.keyboard.down('Control');
  await page.mouse.wheel(0, 90);
  await page.keyboard.up('Control');
  const from = await hold(page, 'one');
  await page.mouse.move(from.x - 40, from.y - 33, { steps: 3 });
  await page.mouse.up();
  await focus(page, CARD('one'));
  await push('from between two pixels', 'ArrowLeft');
});

test('Enter, Space and Escape on a card', async ({ page, same }) => {
  for (const key of ['Enter', 'Space', 'Escape']) {
    await focus(page, CARD('one'));
    await page.keyboard.press(key);
    same(`${key}, not chosen`, await seen(page));
  }
  await press(page, 'choose');
  for (const key of ['Enter', 'Space', 'Escape']) {
    await focus(page, CARD('one'));
    await page.keyboard.press(key);
    same(`${key}, chosen`, await seen(page));
  }
});

test('the keys in what a card has in it', async ({ page, same }) => {
  await press(page, 'others', 'fit');
  await page.locator(CARD('fields')).click({ position: { x: 5, y: 5 } });
  same('chosen', await seen(page));
  for (const inside of ['input', '.inner', '.nokey']) {
    for (const key of ['ArrowRight', 'Space', 'Escape', 'Enter']) {
      await focus(page, `${CARD('fields')} ${inside}`);
      await page.keyboard.press(key);
      same(`${key} in ${inside}`, await seen(page));
    }
  }
});

/** With Ctrl the canvas moves only while it takes Space for held. */
async function dragWithCtrl(page: Page) {
  await page.evaluate(({ x, y }) => {
    const pane = document.querySelector('.react-flow__pane');
    const send = (target: EventTarget | null, type: string, right: number, buttons: number) => target?.dispatchEvent(new MouseEvent(type, {
      bubbles: true, cancelable: true, view: window, clientX: x + right, clientY: y, ctrlKey: true, buttons,
    }));
    send(pane, 'mousedown', 0, 1);
    send(pane, 'mousemove', 10, 1);
    send(pane, 'mouseup', 10, 0);
  }, EMPTY);
  return seen(page);
}

test('when Space is held', async ({ page, same }) => {
  const { keyboard } = page;
  same('it is not', await dragWithCtrl(page));
  await keyboard.down('Space');
  same('it is', await dragWithCtrl(page));
  await keyboard.down('Space');
  same('it goes on', await dragWithCtrl(page));
  await keyboard.up('Space');
  same('no more', await dragWithCtrl(page));
  for (const other of ['Shift', 'Alt', 'Control', 'a']) {
    await keyboard.down(other);
    await keyboard.down('Space');
    same(`${other} and then Space`, await dragWithCtrl(page));
    await keyboard.up(other);
    same(`${other} is let go`, await dragWithCtrl(page));
    await keyboard.up('Space');
    same(`${other}, Space is let go`, await dragWithCtrl(page));
    await keyboard.down('Space');
    await keyboard.down(other);
    same(`Space and then ${other}`, await dragWithCtrl(page));
    await keyboard.up('Space');
    await keyboard.up(other);
    same(`Space and then ${other}, let go`, await dragWithCtrl(page));
  }
  for (const name of ['blur', 'contextmenu']) {
    await keyboard.down('Space');
    await page.evaluate((type) => window.dispatchEvent(new Event(type)), name);
    same(`${name} lets go of it`, await dragWithCtrl(page));
    await keyboard.up('Space');
  }
  await press(page, 'others', 'fit');
  for (const inside of ['input', '.inner', '.nokey']) {
    await focus(page, `${CARD('fields')} ${inside}`);
    await keyboard.down('Space');
    same(`in ${inside}`, await dragWithCtrl(page));
    await keyboard.up('Space');
    same(`in ${inside}, let go`, await dragWithCtrl(page));
  }
});

test('Escape and a lost window while something is held', async ({ page, same }) => {
  const lose = async (name: string) => {
    await page.keyboard.press('Escape');
    same(`${name}: Escape`, await seen(page));
    await page.evaluate(() => { window.dispatchEvent(new Event('blur')); document.dispatchEvent(new Event('visibilitychange')); });
    same(`${name}: another window`, await seen(page));
  };
  const from = await hold(page, 'one');
  await page.mouse.move(from.x + 20, from.y + 20);
  await lose('a card');
  await page.mouse.move(from.x + 30, from.y + 20);
  await page.mouse.up();
  same('a card: let go', await seen(page));
  await page.mouse.move(EMPTY.x, EMPTY.y);
  await page.mouse.down();
  await page.mouse.move(EMPTY.x + 20, EMPTY.y);
  await lose('the canvas');
  await page.mouse.up();
  same('the canvas: let go', await seen(page));
  const port = await page.locator(`${CARD('one')} .way-out`).boundingBox();
  await page.mouse.move((port?.x ?? 0) + 3, (port?.y ?? 0) + 3);
  await page.mouse.down();
  await page.mouse.move(EMPTY.x, EMPTY.y);
  await lose('a link');
  // The mouse was let go in another window, so the canvas hears of it only with the next press.
  await page.evaluate(({ x, y }) => document.querySelector('.react-flow__pane')?.dispatchEvent(new MouseEvent('mousemove', { bubbles: true, view: window, clientX: x + 50, clientY: y, buttons: 0 })), EMPTY);
  same('a link: the mouse comes back', await seen(page));
  await page.mouse.up();
  same('a link: let go', await seen(page));
});

test('a press that no release followed', async ({ page, same }) => {
  const send = (selector: string, type: string, x: number, y: number) => page.evaluate((what) => {
    document.querySelector(what.selector)?.dispatchEvent(new MouseEvent(what.type, { bubbles: true, cancelable: true, composed: true, view: window, clientX: what.x, clientY: what.y }));
  }, { selector, type, x, y });
  const pane = '.react-flow__pane';
  await send(pane, 'mousedown', 500, 600);
  await send(pane, 'mousemove', 520, 600);
  await send(pane, 'mousedown', 600, 600);
  await send(pane, 'mousemove', 602, 600);
  same('a second press on the canvas', await seen(page));
  await send(pane, 'mousemove', 630, 600);
  await send(pane, 'mouseup', 630, 600);
  same('the canvas', await seen(page));
  const card = await page.locator(CARD('one')).boundingBox();
  const [x, y] = [(card?.x ?? 0) + 30, (card?.y ?? 0) + 10];
  await send(CARD('one'), 'mousedown', x, y);
  await send(CARD('one'), 'mousemove', x + 20, y);
  await send(CARD('one'), 'mousedown', x + 20, y);
  await send(CARD('one'), 'mousemove', x + 22, y);
  same('a second press on a card', await seen(page));
  await send(CARD('one'), 'mousemove', x + 60, y);
  await send(CARD('one'), 'mouseup', x + 60, y);
  same('a card', await seen(page));
});
