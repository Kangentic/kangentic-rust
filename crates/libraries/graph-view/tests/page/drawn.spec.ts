/** What is on the canvas: each picture is the one of three.js, pixel for pixel. */
import type { Page } from 'playwright/test';
import { expect, test } from '../../../../../scripts/port-page/test';
import { addCanvas, frames, open, picture, SOFTWARE } from './page';

const faults = (page: Page) => page.evaluate(() => window.view.faults());

test.use({ launchOptions: SOFTWARE });

/** What is taken from the graphics card and not given back, by kind. */
function countOnCard(): void {
  const counts: Record<string, number> = {};
  const card = WebGL2RenderingContext.prototype as unknown as Record<string, (...values: unknown[]) => unknown>;
  for (const kind of ['Buffer', 'Program', 'Shader', 'VertexArray']) {
    for (const [verb, step] of [['create', 1], ['delete', -1]] as const) {
      const real = card[verb + kind];
      card[verb + kind] = function (...values) { counts[kind] = (counts[kind] ?? 0) + step; return real.apply(this, values); };
    }
  }
  Object.assign(window, { onCard: counts });
}

test('the program draws, and not the graphics card of this computer', async ({ page }) => {
  await open(page);
  const name = await page.evaluate(() => {
    const gl = window.canvas.getContext('webgl2');
    return String(gl?.getParameter(gl.getExtension('WEBGL_debug_renderer_info')?.UNMASKED_RENDERER_WEBGL ?? 0));
  });
  expect(name).toContain('SwiftShader');
});

test('a canvas gets WebGL with the same options', async ({ page, same }) => {
  await open(page);
  same('the options', await page.evaluate(() => {
    const { alpha, antialias, depth, stencil, premultipliedAlpha, preserveDrawingBuffer, powerPreference } = window.canvas.getContext('webgl2')?.getContextAttributes() ?? {};
    return { alpha, antialias, depth, stencil, premultipliedAlpha, preserveDrawingBuffer, powerPreference };
  }));
});

test('points and lines, each with its own blending, in any order', async ({ page, same }) => {
  await open(page);
  const both = await picture(page);
  expect(both.drawn).toBeGreaterThan(5000);
  same('both', both);
  for (const [name, order] of [['only the lines', [0]], ['only the points', [1]], ['the points first', [1, 0]], ['nothing', []]] as const) {
    await page.evaluate((layers) => window.view.show(new Uint32Array(layers)), order);
    same(name, await picture(page));
  }
});

test('a view from another side', async ({ page, same }) => {
  await open(page);
  await page.evaluate(() => window.view.look(new Float64Array([-30, 8, -20]), new Float64Array([0, 0, 0]), false));
  await frames(page, 1);
  same('from inside', await picture(page));
});

test('a number for all points or lines', async ({ page, same }) => {
  await open(page);
  await page.evaluate(() => window.view.shine(0.3, 1));
  same('darker points and brighter lines', await picture(page));
});

test('new numbers for each point, and nothing else moves', async ({ page, same }) => {
  await open(page);
  await page.evaluate(() => {
    window.view.write(1, 'tint', Float32Array.from({ length: 72 }, (_, index) => (index % 3 === 0 ? 1 : 0.1)));
    window.view.write(1, 'size', Float32Array.from({ length: 24 }, (_, index) => index));
    window.view.write(0, 'strength', Float32Array.from({ length: 36 }, (_, index) => (index % 4) / 3));
  });
  same('red points, some of them larger', await picture(page));
  if (!process.env.PORT_PAGE_RECORDS) expect(await faults(page)).toBe('');
});

test('numbers for what is not there change nothing', async ({ page, same }) => {
  await open(page);
  const before = await picture(page);
  // three.js has no such call: there one writes into the numbers themselves.
  if (!process.env.PORT_PAGE_RECORDS) {
    await page.evaluate(() => {
      window.view.write(1, 'none', new Float32Array(24));
      window.view.write(7, 'size', new Float32Array(24));
      window.view.write(1, 'size', new Float32Array(23));
      window.view.show(new Uint32Array([0, 7, 1]));
    });
    // Each of the three is told: no such numbers, no such layer, another count.
    expect(await faults(page)).toBe('numbers_refused numbers_refused numbers_refused');
  }
  const after = await picture(page);
  expect(after).toEqual(before);
  same('the picture', after);
});

test('a canvas gets another size', async ({ page, same }) => {
  await open(page);
  for (const [name, width, height, ratio] of [
    ['smaller', 300, 200, 1], ['sharper', 300, 200, 2], ['the view is one pixel larger', 301, 203, 1.25], ['one pixel', 1, 1, 1], ['nothing', 0.4, 0.4, 1], ['as before', 600, 400, 1],
  ] as const) {
    await page.evaluate((size) => window.view.resize(...size), [width, height, ratio] as [number, number, number]);
    same(name, await page.evaluate(() => [window.canvas.width, window.canvas.height, ...(window.canvas.getContext('webgl2')?.getParameter(WebGL2RenderingContext.VIEWPORT) ?? [])]));
    if (width > 1) same(`${name}, drawn`, await picture(page));
  }
});

test.describe('a shader that does not build', () => {
  test.use({ expected: [/THREE\.WebGLProgram: Shader Error|shader does not build/] });

  test('leaves its layer out, and the other one is drawn', async ({ page, same }) => {
    await open(page, { isBroken: true });
    same('the lines', await picture(page));
    if (!process.env.PORT_PAGE_RECORDS) expect(await faults(page)).toBe('shader_refused');
  });
});

test('the graphics card is taken away and comes back', async ({ page, same }) => {
  await open(page);
  // Here the view is one pixel larger than the canvas.
  await page.evaluate(() => window.view.resize(301, 203, 1.25));
  const before = await picture(page);
  const lost = await page.evaluate(async () => {
    const card = window.canvas.getContext('webgl2')?.getExtension('WEBGL_lose_context');
    const gone = new Promise<Event>((done) => { window.canvas.addEventListener('webglcontextlost', done, { once: true }); });
    card?.loseContext();
    const event = await gone;
    // Drawing and writing meanwhile is no error, and what was written is there afterwards.
    window.view.draw();
    window.view.write(1, 'size', new Float32Array(24).fill(9));
    window.view.draw();
    const back = new Promise((done) => { window.canvas.addEventListener('webglcontextrestored', done, { once: true }); });
    // The browser takes it back only after the event is over.
    setTimeout(() => card?.restoreContext(), 0);
    await back;
    return event.defaultPrevented;
  });
  same('it asks to get it back', lost);
  const after = await picture(page);
  same('the view', await page.evaluate(() => [...(window.canvas.getContext('webgl2')?.getParameter(WebGL2RenderingContext.VIEWPORT) ?? [])]));
  expect(after.sum).not.toBe(before.sum);
  same('before', before);
  same('after', after);
  if (!process.env.PORT_PAGE_RECORDS) expect(await faults(page)).toBe('');
});

/** Takes the graphics card away, lets `meanwhile` run, and gives it back. */
async function restore(page: Page, meanwhile: 'no program' | 'lost again'): Promise<void> {
  await page.evaluate(async (what) => {
    const card = window.canvas.getContext('webgl2')?.getExtension('WEBGL_lose_context');
    const gone = new Promise((done) => { window.canvas.addEventListener('webglcontextlost', done, { once: true }); });
    card?.loseContext();
    await gone;
    WebGL2RenderingContext.prototype.createProgram = () => {
      if (what === 'lost again') card?.loseContext();
      return null as unknown as WebGLProgram;
    };
    const back = new Promise((done) => { window.canvas.addEventListener('webglcontextrestored', done, { once: true }); });
    // The browser takes it back only after the event is over.
    setTimeout(() => card?.restoreContext(), 0);
    await back;
  }, meanwhile);
}

test.describe('a graphics card that comes back', () => {
  test.skip(Boolean(process.env.PORT_PAGE_RECORDS), 'three.js says nothing of this');

  test('and takes no drawing is told', async ({ page }) => {
    await open(page);
    await restore(page, 'no program');
    await expect.poll(() => faults(page)).toBe('not_rebuilt');
  });

  test('and is gone again at once is no fault', async ({ page }) => {
    await open(page);
    await restore(page, 'lost again');
    await frames(page, 1);
    expect(await faults(page)).toBe('');
  });
});

test('the place of a canvas is given back at once', async ({ page, same }) => {
  await open(page);
  same('it is lost', await page.evaluate(() => {
    const gl = window.canvas.getContext('webgl2');
    const before = gl?.isContextLost();
    window.view.lose();
    window.view.draw();
    return [before, gl?.isContextLost()];
  }));
});

test('losing it a second time is no error', async ({ page, same }) => {
  await open(page);
  same('it is lost', await page.evaluate(() => {
    window.view.lose();
    window.view.lose();
    return window.canvas.getContext('webgl2')?.isContextLost();
  }));
});

test.describe('no WebGL for a canvas', () => {
  test.use({ expected: [/THREE\.WebGLRenderer/] });

  const refused = () => {
    try {
      new window.part.View(window.canvas, false);
      return 'it starts';
    } catch (error) {
      return error instanceof Error ? 'it says so' : 'something else';
    }
  };

  test('that is drawn on in another way', async ({ page, same }) => {
    await addCanvas(page);
    await page.evaluate(() => { window.canvas.getContext('2d'); });
    same('a scene', await page.evaluate(refused));
  });

  test('that has lost its own already', async ({ page, same }) => {
    await addCanvas(page);
    await page.evaluate(() => { window.canvas.getContext('webgl2')?.getExtension('WEBGL_lose_context')?.loseContext(); });
    same('a scene', await page.evaluate(refused));
  });
});

test('a scene that goes gives everything back, and the next one draws on the same canvas', async ({ page, same }) => {
  await page.evaluate(countOnCard);
  await open(page);
  const before = await picture(page);
  const counts = () => page.evaluate(() => ({ ...(window as unknown as { onCard: Record<string, number> }).onCard }));
  if (!process.env.PORT_PAGE_RECORDS) expect(await counts()).toEqual({ Buffer: 6, Program: 2, Shader: 0, VertexArray: 2 });
  await page.evaluate(() => window.view.free());
  if (!process.env.PORT_PAGE_RECORDS) expect(await counts()).toEqual({ Buffer: 0, Program: 0, Shader: 0, VertexArray: 0 });
  await page.evaluate(() => {
    window.view = new window.part.View(window.canvas, false);
    window.view.resize(600, 400, 1);
    window.view.look(new Float64Array([60, 45, 110]), new Float64Array([2, -3, 5]), false);
    for (let count = 0; count < 3; count += 1) window.view.frame(1 / 60);
  });
  const after = await picture(page);
  expect(after).toEqual(before);
  same('the picture', after);
});
