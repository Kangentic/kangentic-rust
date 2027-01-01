/** What a terminal tells, and what happens when its size, font, place or graphics card changes. xterm.js is the judge. */
import { expect, test } from '../../../../../scripts/port-page/test';
import type { Page } from 'playwright/test';
import { box, cell, classes, heard, hurry, open, oursAlone, picture, pretend, send, settle, SOFTWARE, styles, write } from './page';

test.use({ launchOptions: SOFTWARE });

const lose = (page: Page) => page.evaluate(() => {
  const canvas = [...document.querySelectorAll<HTMLCanvasElement>('.xterm-screen canvas')].find((one) => one.getContext('webgl2'))!;
  const extension = canvas.getContext('webgl2')!.getExtension('WEBGL_lose_context')!;
  Object.assign(window, { giveBack: () => extension.restoreContext() });
  extension.loseContext();
});
const giveBack = (page: Page) => page.evaluate(() => (window as unknown as { giveBack: () => void }).giveBack());

test('what it tells', async ({ page, same }) => {
  await open(page, { rows: 3 });
  await write(page, '\x07\x1b]2;a name\x07\x1b]52;c;aGk=\x07');
  same('a bell, a name and the clipboard', await heard(page));
  await write(page, '\x1b[c\x1b[6n\x1b]10;?\x07\x1b]4;1;?\x07\x1b[>q\x1b[?996n');
  same('answers to a program', await heard(page, 'send'));
  await write(page, '\x1b[?1049h');
  await write(page, '\x1b[?1049l');
  same('another screen and back', await heard(page, 'screen'));
  await page.evaluate(() => { window.terminal.resize(20, 4); window.terminal.resize(20, 4); });
  same('a new size', [await heard(page, 'resized'), await page.evaluate(() => window.terminal.size()), await box(page, '.xterm-screen')]);
  await write(page, '\r\n\r\n\r\n\r\nlast');
  await page.evaluate(() => window.terminal.scrollToLine(1));
  same('the line at the top', await page.evaluate(() => window.terminal.topLine()));
  await page.evaluate(() => window.terminal.reset());
  await settle(page);
  same('empty again', await page.evaluate(() => [window.terminal.topLine(), window.terminal.line(0)]));
});

test('its elements', async ({ page, same }) => {
  await open(page);
  same('the four that the app reads', await page.evaluate(() => [...window.terminal.elements()].map((element) => element && [element.tagName, [...element.classList].sort()])));
  for (const selector of ['.xterm', '.xterm-screen', '.xterm-viewport', '.xterm-helpers', '.xterm-helper-textarea', '.xterm-scrollable-element']) {
    same(selector, await styles(page, selector, 'position', 'cursor', 'user-select', 'overflow-y', 'opacity', 'z-index', 'background-color'));
  }
  same('the text box', await page.evaluate(() => [...document.querySelector('.xterm-helper-textarea')!.attributes].filter(({ name }) => name !== 'style').map(({ name, value }) => `${name}=${value}`).sort()));
});

test('finding', async ({ page, same }) => {
  await open(page, { rows: 4 });
  await write(page, 'cat dog cat\r\ndog cat');
  await page.evaluate(() => window.terminal.find('cat', false));
  await settle(page, 250);
  same('the first', [await heard(page, 'found'), await page.evaluate(() => window.terminal.selectedText())]);
  same('all are marked', await picture(page));
  await page.evaluate(() => window.terminal.find('cat', true));
  same('the one before', await heard(page, 'found'));
  await write(page, ' cat');
  await settle(page, 300);
  same('one more came', await heard(page, 'found'));
  await page.evaluate(() => window.terminal.closeFind());
  same('no marks', await picture(page));
});

test('a history that gets shorter', async ({ page, same }) => {
  await open(page, { rows: 3, scrollback: 20 });
  await write(page, Array.from({ length: 40 }, (_, index) => `${index}`).join('\r\n'));
  same('twenty lines', await page.evaluate(() => [window.terminal.topLine(), window.terminal.line(0)]));
  await page.evaluate(() => window.terminal.configure({ scrollback: 5 }));
  same('five', await page.evaluate(() => [window.terminal.topLine(), window.terminal.line(0)]));
});

test('output that comes faster than it is read', async ({ page, same }) => {
  await open(page);
  const text = `${'0123456789 \u{1f600}'.repeat(12)}\r\n`.repeat(900);
  same('in the order it came', await page.evaluate(async (given) => {
    const order: string[] = [];
    window.terminal.write(given, () => order.push('first'));
    window.terminal.write('\r\nsecond', () => { order.push('second'); window.terminal.write('\r\nfrom inside', () => order.push('third')); });
    await new Promise<void>((done) => { window.terminal.write('', () => window.terminal.write('', done)); });
    const { terminal } = window;
    return [order, terminal.line(terminal.topLine() + 6), terminal.line(terminal.topLine() + 7)];
  }, text));
});

test('output that waits is read before a new size', async ({ page }) => {
  oursAlone('xterm changes the size first');
  await open(page, { columns: 10 });
  expect(await page.evaluate(() => {
    window.terminal.write('0123456789abc');
    window.terminal.resize(20, 8);
    return [window.terminal.line(0), window.terminal.line(1)];
    // The line with the cursor is not joined again. Read later, it would have fitted on one.
  })).toEqual(['0123456789', 'abc']);
});

test('the answer to a key is there at once', async ({ page }) => {
  oursAlone('xterm waits for its turn');
  await open(page);
  await page.evaluate(() => window.terminal.focus());
  await page.keyboard.press('a');
  expect(await page.evaluate(() => { window.terminal.write('a'); return window.terminal.line(0); })).toBe('a');
  expect(await page.evaluate(() => { window.terminal.write('b'); return window.terminal.line(0); })).toBe('a');
  await settle(page);
  await page.keyboard.press('c');
  // Only the first piece of a long answer.
  expect(await page.evaluate(() => { window.terminal.write('\x1b[H'.repeat(6000)); window.terminal.write('late'); return window.terminal.line(0); })).toBe('ab');
  await settle(page);
  expect(await page.evaluate(() => window.terminal.line(0))).toBe('late');
});

test('several terminals take turns', async ({ page }) => {
  oursAlone('xterm gives each its own time');
  await open(page);
  const seen = await page.evaluate(async () => {
    const all = Array.from({ length: 3 }, () => {
      const host = document.createElement('div');
      document.body.append(host);
      return new window.part.Shown(host, 80, 24, {}, () => {});
    });
    const text = '\x1b[31mcolor\x1b[0m and text\r\n'.repeat(20_000);
    let [frames, isDone] = [0, false];
    const count = () => { frames += 1; if (!isDone) requestAnimationFrame(count); };
    requestAnimationFrame(count);
    const read: number[][] = [];
    await Promise.all(all.map((one) => new Promise<void>((done) => { one.write(text, () => { read.push(all.map((other) => other.topLine())); done(); }); })));
    isDone = true;
    // One that is gone keeps no place.
    all[0].write(text);
    all[0].close();
    all[1].close();
    all[2].close();
    return { frames, read };
  });
  expect(seen.frames).toBeGreaterThan(3);
  // All of them had read something when the first one was done.
  expect(seen.read).toHaveLength(3);
  expect(Math.min(...seen.read[0])).toBeGreaterThan(0);
});

test('a page that nobody sees reads on', async ({ page }) => {
  oursAlone('it looks at the queue of our page');
  await open(page);
  expect(await page.evaluate(async () => {
    Object.defineProperty(document, 'hidden', { get: () => true });
    const frame = window.requestAnimationFrame;
    window.requestAnimationFrame = () => 0;
    await new Promise<void>((done) => { window.terminal.write('text\r\n'.repeat(60_000), done); });
    window.requestAnimationFrame = frame;
    return window.terminal.line(window.terminal.topLine());
  })).toBe('text');
});

test('a terminal that waits for no frame of a window behind others', async ({ page }) => {
  oursAlone('it looks at the queue of our page');
  await open(page);
  expect(await page.evaluate(async () => {
    const frame = window.requestAnimationFrame;
    window.requestAnimationFrame = () => 0;
    await new Promise<void>((done) => { window.terminal.write('text\r\n'.repeat(60_000), done); });
    window.requestAnimationFrame = frame;
    return window.terminal.line(window.terminal.topLine());
  })).toBe('text');
});

test('more output than can wait', async ({ page }) => {
  await open(page);
  expect(await page.evaluate(() => {
    const text = ' '.repeat(26_000_000);
    try {
      for (let count = 0; count < 4; count += 1) window.terminal.write(text);
      return 'all taken';
    } catch (error) {
      window.terminal.close();
      return error instanceof Error ? 'refused' : 'no reason';
    }
  })).toBe('refused');
});

test('out of view it waits, and comes back complete', async ({ page, same }) => {
  await open(page);
  await write(page, 'before');
  await page.evaluate(() => { document.getElementById('host')!.style.display = 'none'; });
  await settle(page, 100);
  await page.evaluate(() => {
    Object.assign(window, { draws: 0 });
    for (const name of ['drawElementsInstanced', 'drawArraysInstanced', 'drawElements', 'drawArrays'] as const) {
      const own = WebGL2RenderingContext.prototype[name] as (...given: number[]) => void;
      Object.assign(WebGL2RenderingContext.prototype, { [name](this: WebGL2RenderingContext, ...given: number[]) { (window as unknown as { draws: number }).draws += 1; own.apply(this, given); } });
    }
  });
  const draws = () => page.evaluate(() => (window as unknown as { draws: number }).draws);
  await write(page, '\r\n\x1b[32mhidden');
  same('draws meanwhile', await draws());
  await page.evaluate(() => { document.getElementById('host')!.style.display = 'block'; });
  await settle(page, 100);
  same('all of it', await picture(page));
  expect(await draws()).toBeGreaterThan(0);
});

test('a font that cannot be measured yet', async ({ page, same }) => {
  await open(page);
  await write(page, 'text');
  await page.evaluate(() => { window.letterWidth = 0; window.terminal.configure({ font: 'Missing' }); });
  same('keeps the last size', await page.evaluate(() => window.terminal.cellSize()));
  await page.evaluate(() => { window.letterWidth = 0.6; window.terminal.refreshFont(); });
  await settle(page);
  same('and has its own once it is there', await page.evaluate(() => window.terminal.cellSize()));
  same('drawn again', await picture(page));
});

test('a font that was never measured', async ({ page }) => {
  oursAlone('xterm then measures an element, with the fonts of the system');
  await page.evaluate(() => {
    const measure = CanvasRenderingContext2D.prototype.measureText;
    Object.assign(window, { isMissing: true });
    CanvasRenderingContext2D.prototype.measureText = function measureText(text) {
      return (window as unknown as { isMissing: boolean }).isMissing ? { width: 0 } as TextMetrics : measure.call(this, text);
    };
  });
  await page.evaluate(() => {
    const host = document.createElement('div');
    host.id = 'host';
    document.body.append(host);
    window.heard = [];
    window.terminal = new window.part.Shown(host, 10, 2, { size: 16 }, () => {});
  });
  await write(page, 'text');
  expect(await page.evaluate(() => window.terminal.cellSize())).toBeUndefined();
  await page.evaluate(() => { document.getElementById('host')!.style.display = 'none'; Object.assign(window, { isMissing: false }); });
  await settle(page, 100);
  await page.evaluate(() => { document.getElementById('host')!.style.display = 'block'; });
  await settle(page, 100);
  const [width] = (await page.evaluate(() => window.terminal.cellSize()))!;
  expect(width).toBeGreaterThan(5);
  expect((await picture(page)).drawn).toBeGreaterThan(20);
});

test('a window that moves to a screen with other pixels', async ({ page, same }) => {
  // A letter 7.5 wide has a cell of another width at each ratio.
  await open(page, { rows: 3, columns: 12, size: 15 });
  await write(page, 'text \u2500\u2502');
  const session = await page.context().newCDPSession(page);
  for (const ratio of [2, 1.5]) {
    await session.send('Emulation.setDeviceMetricsOverride', { width: 1000, height: 700, deviceScaleFactor: ratio, mobile: false });
    // Without a new size the browser asks its media queries again only once another feature changes. No `resize` comes, so the query alone tells.
    await session.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: ratio === 2 ? 'reduce' : 'no-preference' }] });
    await settle(page, 150);
    same(`${ratio}`, [await page.evaluate(() => window.terminal.cellSize()), await page.evaluate(() => { const canvas = document.querySelector<HTMLCanvasElement>('.xterm-screen canvas:last-child')!; return [canvas.width, canvas.height]; })]);
  }
  await page.setViewportSize({ width: 900, height: 600 });
  await settle(page);
  same('back on the first one, in a smaller window', await box(page, '.xterm-screen'));
});

test('a program that holds its frame back', async ({ page, same }) => {
  await open(page, { rows: 2, columns: 12 });
  await write(page, 'shown');
  await write(page, '\x1b[?2026h\x1b[Hlater');
  same('not yet', await picture(page));
  await write(page, '\x1b[?2026l');
  same('now', await picture(page));
});

test('a graphics card that comes back', async ({ page, same }) => {
  await open(page, { rows: 3, columns: 12 });
  await write(page, 'text \u2588');
  const before = await picture(page);
  await hurry(page, 3000, 500);
  await lose(page);
  await settle(page, 100);
  await giveBack(page);
  // Longer than the wait for a card that never comes back, which has ended.
  await settle(page, 700);
  await write(page, '\r\n');
  await write(page, '\x1b[A');
  same('is used again', [await page.evaluate(() => window.terminal.isWebgl()), await heard(page, 'webgl lost')]);
  expect((await picture(page)).drawn).toBeGreaterThan(before.drawn / 2);
});

test('a graphics card that is gone', async ({ page, same }) => {
  await open(page, { rows: 3, columns: 12 });
  await write(page, 'text \u2588');
  const before = await picture(page);
  await hurry(page, 3000, 100);
  await lose(page);
  await settle(page, 200);
  same('is given up', [await page.evaluate(() => window.terminal.isWebgl()), await heard(page, 'webgl lost')]);
  if (!process.env.PORT_PAGE_RECORDS) expect(await picture(page)).toEqual(before);
});

test('a graphics card that comes back broken', async ({ page }) => {
  oursAlone('xterm throws where nobody catches it');
  await open(page, { rows: 3, columns: 12 });
  await write(page, 'text');
  const before = await picture(page);
  await lose(page);
  await settle(page, 100);
  await page.evaluate(() => { WebGL2RenderingContext.prototype.getProgramParameter = () => false; });
  await giveBack(page);
  await settle(page, 100);
  expect(await page.evaluate(() => window.terminal.isWebgl())).toBe(false);
  expect(await heard(page, 'webgl lost')).toEqual(['webgl lost']);
  expect(await picture(page)).toEqual(before);
});

/** What the browser says of a program that is not linked yet. The questions are counted by their number. The program that draws in place of a
 *  graphics card cannot be asked, so the page is told that it can. */
const holdLinking = (page: Page, how: 'until told' | 'fails') => page.evaluate((way) => {
  const extension = WebGL2RenderingContext.prototype.getExtension as (this: WebGL2RenderingContext, name: string) => unknown;
  WebGL2RenderingContext.prototype.getExtension = function getExtension(this: WebGL2RenderingContext, name: string) {
    return name === 'KHR_parallel_shader_compile' ? {} : extension.call(this, name);
  } as typeof WebGL2RenderingContext.prototype.getExtension;
  const own = WebGL2RenderingContext.prototype.getProgramParameter;
  const state = { asked: {} as Record<number, number>, isHeld: true };
  WebGL2RenderingContext.prototype.getProgramParameter = function getProgramParameter(program, name) {
    state.asked[name] = (state.asked[name] ?? 0) + 1;
    // COMPLETION_STATUS_KHR
    if (name === 0x91b1) return way === 'until told' ? !state.isHeld : true;
    return way === 'fails' ? false : own.call(this, program, name);
  };
  Object.assign(window, { linking: state });
}, how);
type Linking = { linking: { asked: Record<number, number>; isHeld: boolean } };
const LINK_STATUS = 0x8b82;
const waitedFor = (page: Page) => page.evaluate((name) => (window as unknown as Linking).linking.asked[name] ?? 0, LINK_STATUS);

test('a new terminal does not wait for the programs of the graphics card', async ({ page }) => {
  oursAlone('xterm waits');
  await pretend(page);
  await holdLinking(page, 'until told');
  await open(page, { rows: 3, columns: 12 });
  await page.evaluate(() => window.terminal.write('text', () => {}));
  expect(await waitedFor(page)).toBe(0);
  await page.evaluate(() => { (window as unknown as Linking).linking.isHeld = false; });
  await settle(page);
  expect(await waitedFor(page)).toBe(2);
  expect(await page.evaluate(() => window.terminal.isWebgl())).toBe(true);
  const drawn = await picture(page);
  expect(drawn.drawn).toBeGreaterThan(50);
  // One that shows something gets a canvas that draws at once.
  await page.evaluate(() => { window.terminal.useWebgl(false); (window as unknown as Linking).linking.isHeld = true; });
  await settle(page);
  await page.evaluate(() => window.terminal.useWebgl(true));
  expect(await waitedFor(page)).toBe(4);
  expect(await picture(page)).toEqual(drawn);
});

test('programs of which the browser never says that they are linked', async ({ page }) => {
  oursAlone('xterm waits');
  await pretend(page);
  await holdLinking(page, 'until told');
  await open(page, { rows: 3, columns: 12 });
  await write(page, 'text');
  await expect.poll(() => waitedFor(page)).toBe(2);
  expect((await picture(page)).drawn).toBeGreaterThan(50);
});

test('a new terminal whose programs the graphics card refuses', async ({ page }) => {
  oursAlone('xterm throws');
  await pretend(page);
  await holdLinking(page, 'fails');
  await open(page, { rows: 3, columns: 12, webgl: false });
  await page.evaluate(() => {
    document.querySelector('#host')!.replaceChildren();
    window.terminal = new window.part.Shown(document.querySelector('#host')!, 12, 3, { font: 'Stage', size: 16 }, (name, value) => { window.heard.push(`${name} ${value}`.trim()); });
    window.terminal.useWebgl(true);
  });
  await write(page, 'text');
  expect(await heard(page, 'webgl lost')).toEqual(['webgl lost']);
  expect(await page.evaluate(() => window.terminal.isWebgl())).toBe(false);
  expect((await picture(page)).drawn).toBeGreaterThan(50);
});

const NOTHING: Record<string, string> = {
  createProgram: 'WebGL program', createShader: 'WebGL shader', createVertexArray: 'WebGL vertex array', createBuffer: 'WebGL buffer',
};

test('a graphics card without memory says what is missing', async ({ page }) => {
  oursAlone('the words are ours');
  await open(page, { webgl: false });
  await write(page, 'text');
  const before = await picture(page);
  const use = () => page.evaluate(() => { try { window.terminal.useWebgl(true); return 'used'; } catch (error) { return String(error); } });
  for (const [name, missing] of Object.entries(NOTHING)) {
    await page.evaluate((method) => {
      const kind = WebGL2RenderingContext.prototype as unknown as Record<string, unknown>;
      const own = kind[method];
      kind[method] = () => null;
      Object.assign(window, { mend: () => { kind[method] = own; } });
    }, name);
    expect(await use()).toContain(missing);
    await page.evaluate(() => (window as unknown as { mend: () => void }).mend());
  }
  await page.evaluate(() => {
    const own = HTMLCanvasElement.prototype.getContext;
    Object.assign(window, { mend: () => { HTMLCanvasElement.prototype.getContext = own; } });
    HTMLCanvasElement.prototype.getContext = function getContext(this: HTMLCanvasElement, kind: string, ...rest: unknown[]) {
      return kind === 'webgl2' ? null : own.call(this, kind as '2d', ...rest as []);
    } as typeof own;
  });
  expect(await use()).toContain('WebGL2');
  await page.evaluate(() => (window as unknown as { mend: () => void }).mend());
  // It has two programs, and only the second one is refused.
  await page.evaluate(() => {
    const own = WebGL2RenderingContext.prototype.createProgram;
    let count = 0;
    WebGL2RenderingContext.prototype.createProgram = function createProgram() { count += 1; return count === 2 ? null as unknown as WebGLProgram : own.call(this); };
    Object.assign(window, { mend: () => { WebGL2RenderingContext.prototype.createProgram = own; } });
  });
  expect(await use()).toContain('WebGL program');
  await page.evaluate(() => (window as unknown as { mend: () => void }).mend());
  await page.evaluate(() => {
    const own = HTMLCanvasElement.prototype.getContext;
    Object.assign(window, { mend: () => { HTMLCanvasElement.prototype.getContext = own; } });
    HTMLCanvasElement.prototype.getContext = () => { throw new Error('no memory'); };
  });
  expect(await use()).toMatch(/the browser refused: .*no memory/);
  await page.evaluate(() => (window as unknown as { mend: () => void }).mend());
  expect(await page.evaluate(() => window.terminal.isWebgl())).toBe(false);
  expect(await picture(page)).toEqual(before);
  expect(await use()).toBe('used');
});

/** What the browser needs memory for while a terminal draws, with or without the graphics card. */
const DRAWN_WITH = { putImageData: false, drawImage: false, ImageData: false, createTexture: true } as const;

for (const [name, webgl] of Object.entries(DRAWN_WITH)) {
  test(`a browser that has no memory for ${name} once`, async ({ page }) => {
    oursAlone('xterm throws where nobody catches it');
    await open(page, { webgl, rows: 2, columns: 12, theme: 'paper' });
    await write(page, 'text \u2588');
    const paper = await picture(page);
    await page.evaluate(() => { window.terminal.useWebgl(false); window.terminal.setTheme('usual'); });
    const whole = await picture(page);
    await page.evaluate((refused) => {
      const [owner, own] = refused === 'ImageData' ? [window, window.ImageData]
        : refused === 'createTexture' ? [WebGL2RenderingContext.prototype, WebGL2RenderingContext.prototype.createTexture]
          : [CanvasRenderingContext2D.prototype, CanvasRenderingContext2D.prototype[refused as 'drawImage']];
      const refuses = refused === 'createTexture' ? () => null : function refuse() { throw new Error('no memory'); };
      Object.assign(owner, { [refused]: refuses });
      Object.assign(window, { mend: () => Object.assign(owner, { [refused]: own }) });
    }, name);
    // A new look has the browser copy all letters again.
    await page.evaluate((hasCard) => { window.terminal.configure({ theme: 'paper' }); window.terminal.useWebgl(hasCard); }, webgl);
    await settle(page);
    expect(await picture(page)).not.toEqual(paper);
    await page.evaluate(() => (window as unknown as { mend: () => void }).mend());
    await page.evaluate(() => window.terminal.setTheme('usual'));
    expect(await picture(page)).toEqual(whole);
  });
}

test('letters that the browser cannot read back stay empty', async ({ page }) => {
  oursAlone('xterm throws where nobody catches it');
  await pretend(page);
  await page.evaluate(() => { CanvasRenderingContext2D.prototype.getImageData = () => { throw new Error('no memory'); }; });
  await open(page, { rows: 2, columns: 12 });
  await write(page, '\x1b[?25ltext');
  expect((await picture(page)).drawn).toBe(0);
  expect(await page.evaluate(() => window.terminal.line(0))).toBe('text');
});

test('a ratio that only the size of the window tells of', async ({ page, same }) => {
  await open(page, { rows: 3, columns: 12, size: 15 });
  const pixels = () => page.evaluate(() => { const canvas = document.querySelector<HTMLCanvasElement>('.xterm-screen canvas:last-child')!; return [canvas.width, canvas.height]; });
  await page.evaluate(() => { window.dispatchEvent(new Event('resize')); });
  await settle(page);
  same('the same ratio', await pixels());
  await page.evaluate(() => {
    Object.defineProperty(window, 'devicePixelRatio', { get: () => 2 });
    window.dispatchEvent(new Event('resize'));
  });
  await settle(page);
  same('another one', await page.evaluate(() => window.terminal.cellSize()));
});

test('given back without a word', async ({ page }) => {
  oursAlone('a page in JavaScript gives nothing back');
  await open(page);
  expect(await page.evaluate(async () => {
    const { terminal } = window;
    terminal.write('waits', () => window.heard.push('done'));
    (terminal as unknown as { free: () => void }).free();
    await new Promise((done) => { setTimeout(done, 100); });
    return [document.getElementById('host')!.childElementCount, window.heard];
  })).toEqual([0, []]);
});

test('closed for good', async ({ page, same }) => {
  await open(page);
  await write(page, 'text');
  await page.evaluate(() => { window.terminal.focus(); window.terminal.write('waits', () => window.heard.push('done')); });
  await page.mouse.move(...await cell(page, 2, 2));
  await page.mouse.down();
  await heard(page);
  await page.evaluate(() => {
    window.terminal.close();
    window.terminal.close();
  });
  await page.mouse.move(200, 200);
  await page.mouse.up();
  await settle(page, 200);
  same('nothing is left', [await page.evaluate(() => document.getElementById('host')!.childElementCount), await heard(page)]);
});

test('a closed terminal does nothing more', async ({ page }) => {
  oursAlone('xterm throws at some of these');
  await open(page);
  expect(await page.evaluate(async () => {
    const { terminal } = window;
    terminal.close();
    terminal.write('more', () => window.heard.push('done'));
    terminal.useWebgl(true);
    terminal.scrollLines(1);
    terminal.find('more', false);
    await new Promise((done) => { setTimeout(done, 100); });
    return [terminal.isWebgl(), terminal.line(0), window.heard];
  })).toEqual([false, '', []]);
});

test('closed by its own answer', async ({ page }) => {
  oursAlone('a rule of ours: no answer after the end');
  await open(page);
  expect(await page.evaluate(async () => {
    const heard: string[] = [];
    const terminal = new window.part.Shown(document.getElementById('host')!, 10, 2, {}, (name) => {
      heard.push(name);
      if (name === 'bell') terminal.close();
    });
    terminal.write('\x07\x1b]2;a name\x07', () => heard.push('never'));
    terminal.write('y', () => heard.push('never'));
    await new Promise((done) => { setTimeout(done, 100); });
    return heard;
  })).toEqual(['bell']);
});

test('styles of the state', async ({ page, same }) => {
  await open(page);
  await write(page, '\x1b[?1000h');
  same('a mouse that a program reads', await classes(page, '.xterm'));
  await write(page, '\x1bc');
  same('a new start', await classes(page, '.xterm'));
  await page.keyboard.down('Alt');
  await send(page, '.xterm-screen', 'mouse', 'mousemove', { altKey: true, clientX: 60, clientY: 60 });
  same('a block can be selected', await classes(page, '.xterm'));
  await page.keyboard.up('Alt');
});
