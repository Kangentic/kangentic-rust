/** The mouse on the canvas, on its cards and on their ports. */
import { expect, test } from '../../../../../scripts/port-page/test';
import { CARD, EMPTY, hold, markup, placeOf, press, seen, settle, WAY_OUT } from './steps';

test.beforeEach(async ({ page }) => {
  await expect(page.locator('#stage[data-ready=true]')).toBeVisible();
  await settle(page);
});

test('the canvas is drawn in the markup of the library', async ({ page, same }) => {
  same('three cards', await markup(page));
  same('what it told', await seen(page));
  await press(page, 'choose', 'fix', 'dots', 'connectable');
  same('a chosen card that stays where it is, and no dots', await markup(page));
  await press(page, 'others', 'dots', 'fit');
  same('other cards', await markup(page));
  same('other cards, seen', await seen(page));
  await press(page, 'none');
  same('no cards', await markup(page));
  same('no cards, seen', await seen(page));
});

test('a press on a card and a move take the card along', async ({ page, same }) => {
  const from = await hold(page, 'one');
  await page.mouse.move(from.x + 4, from.y);
  same('as far as a click may go', await seen(page));
  await page.mouse.move(from.x + 3, from.y + 3);
  same('a little farther', await seen(page));
  await page.mouse.move(from.x + 40, from.y + 30, { steps: 5 });
  same('on the way', await seen(page));
  await page.mouse.move(from.x + 45, from.y + 35);
  await page.mouse.up();
  same('let go', await seen(page));
  await page.mouse.move(from.x + 100, from.y + 100);
  same('the mouse goes on', await seen(page));
});

test('a click on a card is told once, and one after a drag is not', async ({ page, same }) => {
  const from = await hold(page, 'one');
  await page.mouse.up();
  same('a click', await seen(page));
  await page.mouse.dblclick(from.x, from.y);
  same('a double click', await seen(page));
  await page.mouse.click(from.x, from.y, { button: 'right' });
  same('the other button', await seen(page));
  await page.mouse.click(from.x, from.y, { button: 'middle' });
  same('the middle button', await seen(page));
  await hold(page, 'one');
  await page.mouse.move(from.x + 50, from.y);
  await page.mouse.move(from.x + 5, from.y);
  await page.mouse.move(from.x + 50, from.y);
  await page.mouse.move(from.x, from.y);
  await page.mouse.up();
  same('out and back', await seen(page));
  await page.mouse.click(EMPTY.x, EMPTY.y);
  same('the empty canvas', await seen(page));
  await hold(page, 'two');
  const { x, y } = await placeOf(page, CARD('two'), [0, 0]);
  await page.mouse.move(x + 40, y - 2);
  await page.mouse.move(x + 38, y - 2);
  await page.mouse.up();
  same('a drag of a few pixels', await seen(page));
});

test('a click that began beside a card or ends beside it picks no card', async ({ page, same }) => {
  const { x, y } = await placeOf(page, CARD('one'), [0, 1]);
  await page.mouse.move(x + 30, y - 1);
  await page.mouse.down();
  await page.mouse.move(x + 30, y + 2);
  await page.mouse.up();
  same('ends beside it', await seen(page));
  await page.mouse.move(x + 30, y + 2);
  await page.mouse.down();
  await page.mouse.move(x + 30, y - 1);
  await page.mouse.up();
  same('begins beside it', await seen(page));
});

for (const what of ['fix', 'hide', 'remove'] as const) {
  test(`a held card and then ${what}`, async ({ page, same }) => {
    const from = await hold(page, 'one');
    await press(page, what);
    await page.mouse.up();
    same('let go at once', await seen(page));
    await press(page, ...({ fix: ['loosen'], hide: ['show'], remove: ['none', 'others', 'fit'] } as const)[what]);
    if (what === 'remove') return;
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    await press(page, what);
    await page.mouse.move(from.x + 30, from.y + 30, { steps: 3 });
    same('before it moved', await seen(page));
    await page.mouse.up();
    same('before it moved, let go', await seen(page));
    await press(page, what === 'fix' ? 'loosen' : 'show');
    await hold(page, 'one');
    await page.mouse.move(from.x + 30, from.y + 30, { steps: 3 });
    await press(page, what);
    same('on the way', await seen(page));
    await page.mouse.move(from.x + 60, from.y + 60, { steps: 3 });
    same('on the way, and on', await seen(page));
    await page.mouse.up();
    same('on the way, let go', await seen(page));
    await press(page, what === 'fix' ? 'loosen' : 'show');
    same('and back again', await seen(page));
  });
}

test('a card that is taken away under the mouse is gone', async ({ page, same }) => {
  const from = await hold(page, 'one');
  await page.mouse.move(from.x + 30, from.y + 30, { steps: 3 });
  await press(page, 'remove');
  same('taken away', await seen(page));
  await page.mouse.move(from.x + 60, from.y + 60, { steps: 3 });
  same('the mouse goes on', await seen(page));
  await page.mouse.up();
  same('let go', await seen(page));
  await page.mouse.click(EMPTY.x, EMPTY.y);
  same('a click after it', await seen(page));
});

test('a card that is read again under the mouse goes on', async ({ page, same }) => {
  await press(page, 'reread');
  same('read again', await seen(page));
  const from = await hold(page, 'three');
  await page.mouse.move(from.x + 30, from.y + 30, { steps: 3 });
  await press(page, 'reread');
  await page.mouse.move(from.x + 40, from.y + 30, { steps: 3 });
  same('on the way', await seen(page));
  await page.mouse.up();
  same('let go', await seen(page));
  await press(page, 'tell');
  same('where the cards are', await seen(page));
});

test('a card that is read again after its last move stays where the mouse put it', async ({ page, same }) => {
  const from = await hold(page, 'three');
  await page.mouse.move(from.x + 30, from.y + 30, { steps: 3 });
  same('on the way', await seen(page));
  await press(page, 'reread');
  same('read again', await seen(page));
  await page.mouse.up();
  same('let go', await seen(page));
  await press(page, 'reread');
  const again = await hold(page, 'three');
  await page.mouse.up();
  same('a click', await seen(page));
  await page.mouse.move(again.x, again.y);
  await page.mouse.down();
  await page.mouse.move(again.x + 10, again.y);
  await press(page, 'reread');
  await page.mouse.up();
  same('a drag of one move', await seen(page));
});

test('a press on the empty canvas and a move take the canvas along', async ({ page, same }) => {
  await page.mouse.move(EMPTY.x, EMPTY.y);
  await page.mouse.down();
  await page.mouse.move(EMPTY.x + 4, EMPTY.y);
  same('as far as a click may go', await seen(page));
  await page.mouse.move(EMPTY.x + 3, EMPTY.y + 3);
  same('a little farther', await seen(page));
  await page.mouse.move(EMPTY.x + 60, EMPTY.y - 40, { steps: 4 });
  await page.mouse.move(1200, 900);
  same('out of the window', await seen(page));
  await page.mouse.move(EMPTY.x, EMPTY.y);
  same('back where it began', await seen(page));
  await press(page, 'choose');
  await page.mouse.up();
  same('let go', await seen(page));
  await page.mouse.click(EMPTY.x + 1, EMPTY.y);
  same('a click', await seen(page));
});

test('a second button while the canvas or a card is held', async ({ page, same }) => {
  await page.mouse.move(EMPTY.x, EMPTY.y);
  await page.mouse.down();
  await page.mouse.move(EMPTY.x + 20, EMPTY.y);
  await page.mouse.down({ button: 'middle' });
  same('both on the canvas', await seen(page));
  await page.mouse.move(EMPTY.x + 40, EMPTY.y);
  await page.mouse.up({ button: 'middle' });
  same('one on the canvas', await seen(page));
  await page.mouse.move(EMPTY.x + 60, EMPTY.y);
  await page.mouse.up();
  same('none on the canvas', await seen(page));
  const from = await hold(page, 'one');
  await page.mouse.move(from.x + 20, from.y);
  await page.mouse.down({ button: 'right' });
  await page.mouse.move(from.x + 40, from.y);
  await page.mouse.up({ button: 'right' });
  same('the other one is let go over the card', await seen(page));
  await page.mouse.move(from.x + 60, from.y);
  await page.mouse.up();
  same('none on the card', await seen(page));
});

test('which button moves the canvas from where', async ({ page, same }) => {
  const drag = async (selector: string | null, button: 'left' | 'middle' | 'right', keys: string[] = []) => {
    const { x, y } = selector ? await placeOf(page, selector) : EMPTY;
    for (const key of keys) await page.keyboard.down(key);
    await page.mouse.move(x, y);
    await page.mouse.down({ button });
    await page.mouse.move(x + 10, y + 7, { steps: 2 });
    await page.mouse.up({ button });
    for (const key of keys) await page.keyboard.up(key);
    return seen(page);
  };
  same('middle, a card', await drag(CARD('one'), 'middle'));
  same('middle, a line', await drag('.react-flow__edge path', 'middle'));
  same('left, a line', await drag('.react-flow__edge path', 'left'));
  same('middle, the canvas', await drag(null, 'middle'));
  same('right, the canvas', await drag(null, 'right'));
  same('right, a card', await drag(CARD('one'), 'right'));
  same('Ctrl, the canvas', await drag(null, 'left', ['Control']));
  same('Ctrl, a card', await drag(CARD('one'), 'left', ['Control']));
  same('Space and Ctrl, the canvas', await drag(null, 'left', ['Space', 'Control']));
  same('Shift, the canvas', await drag(null, 'left', ['Shift']));
  same('middle, a way out', await drag(WAY_OUT('one'), 'middle'));
  same('right, a way out', await drag(WAY_OUT('one'), 'right'));
  await press(page, 'fix');
  same('left, a fixed card', await drag(CARD('one'), 'left'));
  await press(page, 'others', 'fit');
  for (const inside of ['.nodrag', '.nopan.nodrag:not(.react-flow__handle)', 'input', '.inner', '.nokey']) same(`left, ${inside}`, await drag(`${CARD('fields')} ${inside}`, 'left'));
  same('left, a closed way out', await drag(WAY_OUT('closed'), 'left'));
});

test('the wheel moves the canvas and zooms it', async ({ page, same }) => {
  await page.mouse.move(300, 200);
  await page.mouse.wheel(0, 120);
  same('down', await seen(page));
  await page.mouse.wheel(-33, 0);
  same('left', await seen(page));
  await page.keyboard.down('Shift');
  await page.mouse.wheel(0, 50);
  await page.keyboard.up('Shift');
  same('with Shift', await seen(page));
  await page.keyboard.down('Control');
  await page.mouse.wheel(0, 150);
  same('with Ctrl', await seen(page));
  await page.mouse.wheel(0, 5000);
  same('as small as it goes', await seen(page));
  await page.mouse.wheel(0, 100);
  same('no smaller', await seen(page));
  await page.mouse.move(700, 500);
  await page.mouse.wheel(0, -5000);
  same('as large as it goes', await seen(page));
  await page.keyboard.up('Control');
  await page.mouse.wheel(0, 40);
  same('after Ctrl', await seen(page));
});

/** Sends turns of the wheel that no mouse here can, and says whether each was taken from the browser. */
test('the wheel as other computers send it', async ({ page, same }) => {
  await press(page, 'others', 'fit');
  const turn = (selector: string, init: WheelEventInit) => page.evaluate(({ on, wheel }) => {
    const event = new WheelEvent('wheel', { bubbles: true, cancelable: true, clientX: 320, clientY: 210, ...wheel });
    let isHeard = false;
    const hear = () => { isHeard = true; };
    window.addEventListener('wheel', hear);
    document.querySelector(on)?.dispatchEvent(event);
    window.removeEventListener('wheel', hear);
    return { isTaken: event.defaultPrevented, isHeard };
  }, { on: selector, wheel: init });
  const pane = '.react-flow__pane';
  for (const [name, on, init] of [
    ['in lines', pane, { deltaY: 3, deltaMode: 1 }],
    ['in pages', pane, { deltaY: 1, deltaX: 2, deltaMode: 2 }],
    ['a pinch on a touchpad', pane, { deltaY: -4.5, ctrlKey: true }],
    ['a pinch in lines', pane, { deltaY: 2, deltaMode: 1, ctrlKey: true }],
    ['the key of a Mac', pane, { deltaY: 30, metaKey: true }],
    ['over a card', CARD('closed'), { deltaY: 10 }],
    ['over what keeps the wheel', '.nowheel', { deltaY: 10 }],
    ['a pinch over what keeps the wheel', '.nowheel', { deltaY: 10, ctrlKey: true }],
    ['no way at all', pane, {}],
  ] as [string, string, WheelEventInit][]) {
    same(`${name}: taken`, await turn(on, init));
    same(name, await seen(page));
  }
});

test('the wheel while something is held', async ({ page, same }) => {
  await page.mouse.move(EMPTY.x, EMPTY.y);
  await page.mouse.down();
  await page.mouse.wheel(0, 60);
  await settle(page);
  same('the canvas, not moved yet', await seen(page));
  await page.mouse.move(EMPTY.x + 30, EMPTY.y + 10);
  await page.keyboard.down('Control');
  await page.mouse.wheel(0, 200);
  await settle(page);
  await page.keyboard.up('Control');
  same('the canvas', await seen(page));
  await page.mouse.move(EMPTY.x + 50, EMPTY.y + 10);
  same('the canvas, and on', await seen(page));
  await page.mouse.up();
  await press(page, 'fit');
  const from = await hold(page, 'one');
  await page.mouse.move(from.x + 30, from.y + 10);
  await page.mouse.wheel(0, 60);
  await settle(page);
  same('a card', await seen(page));
  await page.mouse.move(from.x + 50, from.y + 10);
  same('a card, and on', await seen(page));
  await page.mouse.up();
  await press(page, 'fit');
  const port = await placeOf(page, WAY_OUT('two'));
  await page.mouse.move(port.x, port.y);
  await page.mouse.down();
  await page.mouse.move(port.x + 30, port.y + 60);
  same('a link', await seen(page));
  await page.mouse.wheel(0, 60);
  await settle(page);
  same('a link after the wheel', await seen(page));
  await page.mouse.move(port.x + 50, port.y + 60);
  same('a link, and on', await seen(page));
  await page.mouse.up();
  same('nothing', await seen(page));
});

test('a link is drawn from a way out', async ({ page, same }) => {
  await press(page, 'choose');
  const port = await placeOf(page, WAY_OUT('one'));
  await page.mouse.move(port.x, port.y);
  await page.mouse.down();
  same('pressed', await seen(page));
  await page.mouse.move(port.x + 1, port.y);
  same('a pixel away', await seen(page));
  await page.mouse.move(port.x + 1, port.y + 1);
  same('farther', await seen(page));
  await page.mouse.move(EMPTY.x, EMPTY.y);
  same('over the empty canvas', await seen(page));
  same('the markup of it', await markup(page));
  const near = await placeOf(page, `${CARD('three')} .way-in`);
  await page.mouse.move(near.x - 15, near.y - 5);
  same('near a way in', await seen(page));
  await page.mouse.move(near.x + 40, near.y);
  same('over a card that takes it', await seen(page));
  same('the markup of a card that takes it', await markup(page));
  const refused = await placeOf(page, `${CARD('two')} .way-in`);
  await page.mouse.move(refused.x - 10, refused.y);
  same('near a card that refuses it', await seen(page));
  await page.mouse.move(refused.x + 40, refused.y);
  same('over a card that refuses it', await seen(page));
  await page.mouse.move(port.x - 30, port.y);
  same('over its own card', await seen(page));
  await page.mouse.move(port.x, port.y);
  same('back where it began', await seen(page));
  const out = await placeOf(page, WAY_OUT('two'));
  await page.mouse.move(out.x + 12, out.y);
  same('near a way out', await seen(page));
  await page.mouse.move(near.x + 40, near.y);
  await page.mouse.up();
  same('let go over a card that takes it', await seen(page));
});

test('a link that is let go elsewhere is none', async ({ page, same }) => {
  await press(page, 'choose');
  const letGo = async (name: string, to: { x: number; y: number }, from = 'one') => {
    const port = await placeOf(page, WAY_OUT(from));
    await page.mouse.move(port.x, port.y);
    await page.mouse.down();
    await page.mouse.move(to.x, to.y, { steps: 2 });
    await page.mouse.up();
    same(name, await seen(page));
  };
  const port = await placeOf(page, WAY_OUT('one'));
  await letGo('not moved', port);
  await letGo('on the empty canvas', EMPTY);
  await page.mouse.click(EMPTY.x, EMPTY.y);
  same('a click on the empty canvas after it', await seen(page));
  await letGo('on a card that refuses it', await placeOf(page, CARD('two')));
  await letGo('on its own card', await placeOf(page, CARD('one')));
  await letGo('out of the window', { x: -20, y: -20 });
  await letGo('near a way in', await placeOf(page, `${CARD('one')} .way-in`, [-1, 0.5]), 'three');
  await press(page, 'others', 'fit');
  await letGo('on a closed card', await placeOf(page, CARD('closed')), 'fields');
  await letGo('near a closed way in', await placeOf(page, `${CARD('closed')} .way-in`, [-1, 0.5]), 'fields');
  await letGo('on a card with odd letters in its name', await placeOf(page, '.react-flow__node:nth-child(3)'), 'fields');
});

test('a link while the cards change', async ({ page, same }) => {
  const begin = async () => {
    const port = await placeOf(page, WAY_OUT('one'));
    await page.mouse.move(port.x, port.y);
    await page.mouse.down();
    await page.mouse.move(EMPTY.x, EMPTY.y);
  };
  await begin();
  await press(page, 'connectable');
  same('no line is drawn where nothing can be linked', await seen(page));
  await press(page, 'connectable');
  same('and again', await seen(page));
  await press(page, 'hide');
  same('its card is hidden', await seen(page));
  await page.mouse.move(EMPTY.x + 10, EMPTY.y);
  same('its card is hidden, and on', await seen(page));
  await press(page, 'show', 'remove');
  await page.mouse.move(EMPTY.x + 20, EMPTY.y);
  same('its card is gone', await seen(page));
  const near = await placeOf(page, `${CARD('three')} .way-in`);
  await page.mouse.move(near.x + 40, near.y);
  same('its card is gone, over another', await seen(page));
  await page.mouse.up();
  same('let go', await seen(page));
});

test('a second button while a link is drawn', async ({ page, same }) => {
  const port = await placeOf(page, WAY_OUT('one'));
  await page.mouse.move(port.x, port.y);
  await page.mouse.down();
  await page.mouse.move(EMPTY.x, EMPTY.y);
  await page.mouse.down({ button: 'middle' });
  await page.mouse.move(EMPTY.x + 20, EMPTY.y);
  same('both', await seen(page));
  await page.mouse.up({ button: 'middle' });
  same('one', await seen(page));
  await page.mouse.move(EMPTY.x + 40, EMPTY.y);
  await page.mouse.up();
  same('none', await seen(page));
});

test('a canvas of another size', async ({ page, same }) => {
  await press(page, 'small');
  same('smaller', await seen(page));
  await press(page, 'fit');
  same('smaller and fitted', await seen(page));
  await press(page, 'gone', 'fit');
  same('not shown', await seen(page));
  await press(page, 'whole');
  same('shown again', await seen(page));
  await press(page, 'fit');
  same('shown again and fitted', await seen(page));
  await page.setViewportSize({ width: 640, height: 480 });
  await settle(page);
  await press(page, 'fit');
  same('a smaller window', await seen(page));
});

test('a canvas without a size', async ({ page, same }) => {
  await press(page, 'flat', 'fit');
  same('flat', await seen(page));
  await press(page, 'whole', 'fit');
  same('whole again', await seen(page));
});

test('a canvas that shrinks while something is held', async ({ page, same }) => {
  const from = await hold(page, 'one');
  await page.mouse.move(from.x + 20, from.y + 20);
  await press(page, 'small');
  await page.mouse.move(from.x + 30, from.y + 20);
  same('a card', await seen(page));
  await page.mouse.up();
  await press(page, 'whole', 'fit');
  await page.mouse.move(EMPTY.x, EMPTY.y);
  await page.mouse.down();
  await page.mouse.move(EMPTY.x + 20, EMPTY.y);
  await press(page, 'small');
  await page.mouse.move(EMPTY.x + 30, EMPTY.y);
  await page.mouse.up();
  same('the canvas', await seen(page));
});

test('a workflow of 100 cards', async ({ page, same }) => {
  await press(page, 'many', 'fit');
  same('fitted', await seen(page));
  const from = await hold(page, 'n44');
  await page.mouse.move(from.x + 30, from.y + 20, { steps: 3 });
  await page.mouse.up();
  same('one is moved', await seen(page));
  const port = await placeOf(page, WAY_OUT('n44'));
  await page.mouse.move(port.x, port.y);
  await page.mouse.down();
  const to = await placeOf(page, CARD('n57'));
  await page.mouse.move(to.x, to.y, { steps: 3 });
  await page.mouse.up();
  same('one is linked', await seen(page));
  await page.mouse.move(300, 300);
  await page.keyboard.down('Control');
  await page.mouse.wheel(0, -300);
  await page.keyboard.up('Control');
  same('nearer', await seen(page));
});

test('a canvas that goes away lets go of all', async ({ page, same }) => {
  const again = async (name: string) => {
    await press(page, 'away');
    await page.mouse.move(EMPTY.x + 60, EMPTY.y - 100, { steps: 2 });
    await page.mouse.up();
    same(`${name}: gone`, await page.locator('.react-flow').count());
    await press(page, 'away');
  };
  await page.mouse.move(EMPTY.x, EMPTY.y);
  await page.mouse.down();
  await page.mouse.move(EMPTY.x + 20, EMPTY.y);
  await again('the canvas');
  const from = await hold(page, 'one');
  await page.mouse.move(from.x + 20, from.y + 20);
  await again('a card');
  expect(await page.locator('.react-flow__node').count()).toBe(3);
});

test('a canvas that is scrolled by the browser goes back', async ({ page, same }) => {
  const scrolled = await page.evaluate(async () => {
    const canvas = document.querySelector('.react-flow');
    const inside = document.createElement('div');
    inside.style.cssText = 'position: absolute; top: 3000px; left: 3000px; width: 10px; height: 10px;';
    canvas?.append(inside);
    canvas?.scrollTo(200, 300);
    const before = [canvas?.scrollLeft, canvas?.scrollTop];
    await new Promise((done) => { setTimeout(done, 100); });
    const after = [canvas?.scrollLeft, canvas?.scrollTop];
    inside.remove();
    return { before, after };
  });
  same('where it is', scrolled);
});
