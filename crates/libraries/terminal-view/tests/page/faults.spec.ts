/**
 * What a terminal says when the browser refuses what it asks of it, and that it goes on. Each case makes the browser refuse one
 * thing on the example page. xterm has no such words, so nothing is compared with it.
 */
import type { Page } from 'playwright/test';
import { expect, test } from '../../../../../scripts/port-page/test';

test.skip(Boolean(process.env.PORT_PAGE_RECORDS), 'xterm says nothing of this');
// The program and not the graphics card draws, so that every computer has WebGL2.
test.use({ launchOptions: { args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader'] } });

interface Shown {
  write(text: string, done?: () => void): void;
  useWebgl(isWanted: boolean): void;
  isWebgl(): boolean;
}

declare global {
  interface Window {
    shown: Shown;
    /** Each event the terminal told, with what came with it. */
    told: string[];
    /** How often a function of the browser was called since a test began to count. */
    calls: Record<string, number>;
    /** Puts back what a test made the browser refuse. */
    allow: () => void;
  }
}

/** A terminal of 40 by 10 cells. */
const open = (page: Page) => page.evaluate(() => {
  const parent = document.createElement('div');
  parent.id = 'box';
  document.body.append(parent);
  window.told = [];
  const { Shown } = window.part as unknown as { Shown: new (...given: unknown[]) => Shown };
  window.shown = new Shown(parent, 40, 10, { font: 'monospace', size: 15 }, (name: string, value?: string) => window.told.push(value ? `${name} ${value}` : name));
});

/** The browser gets two frames, in which a terminal draws what it has to. */
const drawn = (page: Page) => page.evaluate(() => new Promise<void>((done) => { requestAnimationFrame(() => requestAnimationFrame(() => done())); }));

async function write(page: Page, text: string): Promise<void> {
  await page.evaluate((given) => new Promise<void>((done) => { window.shown.write(given, () => done()); }), text);
  await drawn(page);
}

/** The words of the faults so far, each once, because the same one can come at every frame. */
const faults = (page: Page) => page.evaluate(() => [...new Set(window.told.filter((event) => event.startsWith('fault ')))].sort());

const size = (page: Page) => page.evaluate(() => {
  const canvas = document.querySelector<HTMLCanvasElement>('#box .xterm-screen canvas');
  return [canvas?.width ?? 0, canvas?.height ?? 0];
});

/** Makes a function of the browser fail until `window.allow()`. From then on its calls are counted. */
const refuse = (page: Page, on: 'WebGL2RenderingContext' | 'CanvasRenderingContext2D' | 'HTMLCanvasElement', name: string, how: 'throws' | 'gives nothing') =>
  page.evaluate(([made, method, way]) => {
    const prototype = (window as unknown as Record<string, { prototype: Record<string, (...given: unknown[]) => unknown> }>)[made].prototype;
    const real = prototype[method];
    window.calls ??= {};
    prototype[method] = way === 'throws' ? () => { throw new Error('refused'); } : () => null;
    window.allow = () => {
      window.calls[method] = 0;
      prototype[method] = function (this: unknown, ...given: unknown[]) {
        window.calls[method] += 1;
        return real.apply(this, given);
      };
    };
  }, [on, name, how] as const);

/** Lets the browser do it again, and gives how often the next drawing asks for it. */
async function callsAfter(page: Page, name: string, text: string): Promise<number> {
  await page.evaluate(() => window.allow());
  await write(page, text);
  return page.evaluate((method) => window.calls[method], name);
}

test('a terminal draws with the graphics card and on a canvas, and says nothing', async ({ page }) => {
  await open(page);
  await write(page, 'acme line\r\n');
  await page.evaluate(() => window.shown.useWebgl(true));
  await write(page, 'QWZ\r\n');
  expect(await page.evaluate(() => window.shown.isWebgl())).toBe(true);
  expect(await faults(page)).toEqual([]);
});

/** `texSubImage2D` fills a texture, and `texImage2D` makes it. */
for (const name of ['texSubImage2D', 'texImage2D']) {
  test(`glyphs that ${name} refuses are told, and the next drawing sends them again`, async ({ page }) => {
    await open(page);
    await page.evaluate(() => window.shown.useWebgl(true));
    await refuse(page, 'WebGL2RenderingContext', name, 'throws');
    await write(page, 'abc');
    await expect.poll(() => faults(page)).toEqual(['fault glyphs_refused']);
    // Letters the atlas has already, so only what the graphics card does not have is sent.
    expect(await callsAfter(page, name, '\r\ncab')).toBeGreaterThan(0);
    // All of it is there now.
    expect(await callsAfter(page, name, '\r\nbca')).toBe(0);
  });
}

test('a graphics card that gives no texture is told', async ({ page }) => {
  await open(page);
  await page.evaluate(() => window.shown.useWebgl(true));
  await refuse(page, 'WebGL2RenderingContext', 'createTexture', 'gives nothing');
  await write(page, 'abc');
  await expect.poll(() => faults(page)).toEqual(['fault glyphs_refused']);
  expect(await callsAfter(page, 'createTexture', '\r\ncab')).toBeGreaterThan(0);
});

test('a graphics card that is taken away while the glyphs are sent is no fault of theirs', async ({ page }) => {
  await open(page);
  await page.evaluate(() => {
    window.shown.useWebgl(true);
    const card = document.querySelector<HTMLCanvasElement>('#box .xterm-screen canvas')?.getContext('webgl2')?.getExtension('WEBGL_lose_context');
    // It goes away at the moment a texture is asked for.
    WebGL2RenderingContext.prototype.createTexture = () => {
      card?.loseContext();
      return null as unknown as WebGLTexture;
    };
  });
  await write(page, 'abc');
  expect(await faults(page)).toEqual([]);
});

test('a frame that the canvas does not take is told, and the next drawing tries again', async ({ page }) => {
  await open(page);
  await write(page, 'acme\r\n');
  expect(await faults(page)).toEqual([]);
  await refuse(page, 'CanvasRenderingContext2D', 'putImageData', 'throws');
  await write(page, 'QWZ');
  await expect.poll(() => faults(page)).toEqual(['fault frame_not_drawn']);
  expect(await callsAfter(page, 'putImageData', '\r\nZWQ')).toBeGreaterThan(0);
});

test('a new background that no canvas takes in is told', async ({ page }) => {
  await open(page);
  await write(page, 'acme\r\n');
  await refuse(page, 'HTMLCanvasElement', 'getContext', 'gives nothing');
  // A program in the terminal gives it another background, so every letter has to be made again.
  await write(page, '\x1b]11;#123456\x07');
  await expect.poll(() => faults(page)).toEqual(['fault not_restyled']);
});

test('a graphics card that does not come back leaves a canvas that draws', async ({ page }) => {
  await open(page);
  await page.evaluate(() => window.shown.useWebgl(true));
  await write(page, 'acme');
  await page.evaluate(() => {
    document.querySelector<HTMLCanvasElement>('#box .xterm-screen canvas')?.getContext('webgl2')?.getExtension('WEBGL_lose_context')?.loseContext();
  });
  // The terminal waits 3 s for it.
  await expect.poll(() => page.evaluate(() => window.told.includes('webgl lost')), { timeout: 10_000 }).toBe(true);
  expect(await page.evaluate(() => window.shown.isWebgl())).toBe(false);
  expect(await faults(page)).toEqual([]);
});

test('a lost graphics card and no canvas to go on with are told', async ({ page }) => {
  await open(page);
  await page.evaluate(() => window.shown.useWebgl(true));
  await write(page, 'acme');
  await page.evaluate(() => {
    const context = document.querySelector<HTMLCanvasElement>('#box .xterm-screen canvas')?.getContext('webgl2');
    HTMLCanvasElement.prototype.getContext = () => null;
    context?.getExtension('WEBGL_lose_context')?.loseContext();
  });
  await expect.poll(() => faults(page), { timeout: 10_000 }).toEqual(['fault no_canvas_left']);
  expect(await page.evaluate(() => window.told.includes('webgl lost'))).toBe(true);
});

/** Says what the browser says when the window moved to a screen with twice the pixels. */
const sharpen = (page: Page) => page.evaluate(() => {
  Object.defineProperty(window, 'devicePixelRatio', { configurable: true, get: () => 2 });
  window.dispatchEvent(new Event('resize'));
});

test('a screen with more pixels gives the canvas more, and nothing is told', async ({ page }) => {
  await open(page);
  await write(page, 'acme');
  const [width, height] = await size(page);
  expect(width).toBeGreaterThan(100);
  await sharpen(page);
  await expect.poll(async () => (await size(page))[0]).toBeGreaterThan(width * 1.8);
  expect((await size(page))[1]).toBeGreaterThan(height * 1.8);
  expect(await faults(page)).toEqual([]);
});

test('a screen with more pixels that the terminal cannot take in is told', async ({ page }) => {
  await open(page);
  await write(page, 'acme');
  await refuse(page, 'HTMLCanvasElement', 'getContext', 'gives nothing');
  await sharpen(page);
  await expect.poll(() => faults(page)).toEqual(['fault not_restyled']);
});

test('a font that could not be measured is measured when the terminal is seen again', async ({ page }) => {
  await page.evaluate(() => {
    const prototype = CanvasRenderingContext2D.prototype;
    const real = prototype.measureText;
    prototype.measureText = () => { throw new Error('refused'); };
    window.allow = () => { prototype.measureText = real; };
  });
  await open(page);
  await write(page, 'acme');
  // With no size there is nothing to draw, and that is no fault of a frame.
  expect((await size(page))[0]).toBeLessThan(2);
  expect(await faults(page)).toEqual([]);
  await page.evaluate(() => {
    window.allow();
    (document.querySelector('#box') as HTMLElement).style.display = 'none';
  });
  await drawn(page);
  await page.evaluate(() => { (document.querySelector('#box') as HTMLElement).style.display = 'block'; });
  await expect.poll(async () => (await size(page))[0]).toBeGreaterThan(100);
  expect(await faults(page)).toEqual([]);
});
