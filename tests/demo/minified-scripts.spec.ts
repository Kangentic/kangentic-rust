/**
 * What a frame loads before its first picture has no comments and no spaces to spare. It stays in TypeScript, because esbuild is the
 * judge of it, and that is a program of Node.
 */
import { expect } from '@playwright/test';
import { transformSync } from 'esbuild';
import { test, gotoScene } from './demo-frame';

// The site frame's size, which every terminal recording was made for (demo/README.md,
// geometry): the window geometry in the scenes and the state blobs below is fractional, so this
// is what gives a default-rect window its recorded 154 by 37 grid (a fitted floating window takes
// its recording's grid at any display scale), and it is wide enough for the Changes panel's file
// tree and split diff to lay out side by side.
test.use({ viewport: { width: 1600, height: 1000 } });

test('the classic scripts every frame loads before first paint ship minified', async ({ page, request }) => {
  // The scripts ahead of the app's program are put there as they are, so nothing but
  // minifyClassicScript (demo/assets.mts) keeps boot.js and the mock from going out mostly as comments.
  // Minifying a shipped script again must gain next to nothing. A line-based look for comments
  // cannot tell: the seed carries diffs and terminal frames as strings, with their own indentation.
  await gotoScene(page, { view: 'board', embed: '1', still: '1' });
  const classicScripts = await page.evaluate(() => Array.from(document.querySelectorAll('head script[src]:not([type="module"])')).map((script) => (script as HTMLScriptElement).src));
  expect(classicScripts.length, 'the scenes, boot.js, the webview, the mock, the seed and the stand-in for the core').toBe(6);
  for (const url of classicScripts) {
    const source = await (await request.get(url)).text();
    const again = transformSync(source, { loader: 'js', minify: true, legalComments: 'none' }).code;
    expect(again.length / source.length, `${url.split('/').pop()} ships unminified`).toBeGreaterThan(0.98);
  }
});
