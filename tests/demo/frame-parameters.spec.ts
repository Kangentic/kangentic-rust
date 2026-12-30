/**
 * The words of a frame's address: embed, theme, the names of products and scenes, what the build serves beside the page, and what it asks for.
 */
import { expect } from '@playwright/test';
import { transformSync } from 'esbuild';
import { SCENES } from '../captures/scenes';
import { DemoBootGlobal, server, test, demoUrl, collectUnexpectedErrors, gotoScene, SCENE_MARKERS } from './demo-frame';

// The site frame's size, which every terminal recording was made for (demo/README.md,
// geometry): the window geometry in the scenes and the state blobs below is fractional, so this
// is what gives a default-rect window its recorded 154 by 37 grid (a fitted floating window takes
// its recording's grid at any display scale), and it is wide enough for the Changes panel's file
// tree and split diff to lay out side by side.
test.use({ viewport: { width: 1600, height: 1000 } });

test('scenes.json is served unhashed, matches the registry, and names the build version', async ({ page, request }) => {
  const response = await request.get(`${server.url}scenes.json`);
  expect(response.ok(), 'scenes.json is not served beside index.html').toBe(true);
  const manifest = await response.json() as { version: string; frame: { width: number; height: number }; scenes: Array<{ name: string; reach: string; alt: string; description: string }> };
  expect(manifest.frame).toEqual({ width: 1600, height: 1000 });
  expect(manifest.scenes.map((scene) => scene.name)).toEqual(Object.keys(SCENES));
  for (const scene of manifest.scenes) {
    expect(scene.reach, scene.name).toBe(SCENES[scene.name].reach);
    expect(scene.alt.trim(), `${scene.name}.alt`).not.toBe('');
  }
  // The version a docs page stamps on its figure is the one the frame itself reports.
  await gotoScene(page, { view: 'board', embed: '1', still: '1' });
  const frameVersion = await page.evaluate(() => (window as { __demoVersion?: string }).__demoVersion);
  expect(manifest.version).toBe(frameVersion);
});

test('embed=1 hides the OS window controls; without it they render', async ({ page }) => {
  await gotoScene(page, { view: 'board', embed: '1', still: '1' });
  await expect(page.locator('[data-testid="window-controls"]')).toBeHidden();

  await gotoScene(page, { view: 'board', still: '1' });
  await expect(page.locator('[data-testid="window-controls"]')).toBeVisible();
});

test('theme=sand adds theme-sand to <html>; theme=night leaves no theme- class', async ({ page }) => {
  await gotoScene(page, { view: 'board', theme: 'sand', embed: '1', still: '1' });
  await expect(page.locator('html')).toHaveClass(/(^|\s)theme-sand(\s|$)/);

  await gotoScene(page, { view: 'board', theme: 'night', embed: '1', still: '1' });
  const themeClasses = await page.evaluate(() =>
    Array.from(document.documentElement.classList).filter((className) => className.startsWith('theme-')),
  );
  expect(themeClasses).toEqual([]);
});

test('both product ids resolve, and every spelling the site may have written still lands', async ({ page }) => {
  // The site embeds this frame by URL, so these spellings are its contract: the ids, the bare
  // `kangentic` alias, and the pair's short-lived earlier ids. Nothing ties demo/boot.js's
  // APP_THEMES to ThemeMode in src/shared/types.ts, which makes this the only mechanical guard
  // that a theme added to the type is reachable from the web build at all.
  for (const [requested, expected] of [
    ['clay', 'theme-clay'],
    ['rust', 'theme-rust'],
    ['kangentic', 'theme-clay'],
    ['kangentic-light', 'theme-clay'],
    ['kangentic-dark', 'theme-rust'],
  ]) {
    await gotoScene(page, { view: 'board', theme: requested, embed: '1', still: '1' });
    const themeClasses = await page.evaluate(() =>
      Array.from(document.documentElement.classList).filter((className) => className.startsWith('theme-')),
    );
    expect(themeClasses, `?theme=${requested}`).toEqual([expected]);
  }
});

test('a scene the site embeds under its earlier name lands on the renamed one', async ({ page }) => {
  // The site's docs embed the Knowledge Graph tab as settings-memory, its name until the tab id
  // became knowledgeGraph. Without the alias that page shows the unknown-scene card.
  await gotoScene(page, { view: 'settings-memory', embed: '1', still: '1' });
  await expect(page.locator('html')).toHaveAttribute('data-demo-scene', 'settings-knowledgeGraph');
  await expect(page.locator('[data-testid="demo-error"]')).toHaveCount(0);
});

test('view=nope renders the error card, logs the unknown scene, and never marks ready', async ({ page }) => {
  const consoleErrors: string[] = [];
  page.on('console', (message) => {
    if (message.type() === 'error') consoleErrors.push(message.text());
  });

  await page.goto(demoUrl({ view: 'nope', embed: '1', still: '1' }));
  const errorCard = page.locator('[data-testid="demo-error"]');
  await expect(errorCard).toBeVisible();
  await expect(errorCard).toContainText('Unknown scene "nope"');
  await expect.poll(() => consoleErrors.some((text) => text.includes('Unknown scene'))).toBe(true);

  // The app behind the card still boots (empty, by design). Once it has painted, the ready
  // flag must still be absent: nothing seeded means nothing to caption.
  await expect(page.locator('#root > *').first()).toBeAttached();
  await expect(page.locator('html')).not.toHaveAttribute('data-demo-ready');
  await expect(page.locator('html')).not.toHaveAttribute('data-demo-scene');
});

test('state= alone opens the task window with no registry scene involved', async ({ page }) => {
  const stateBlob = Buffer.from(JSON.stringify({ config: SCENES.task.config })).toString('base64url');
  const getUnexpectedErrors = collectUnexpectedErrors(page);

  await gotoScene(page, { state: stateBlob, embed: '1', still: '1' });
  await expect(page.locator('html')).toHaveAttribute('data-demo-scene', 'state');
  // boot.js leaves sceneName null when only state= is given: no registry lookup happened.
  const resolvedSceneName = await page.evaluate(() => {
    const boot = (window as DemoBootGlobal).__demoBoot;
    return boot === undefined ? 'boot-missing' : boot.sceneName;
  });
  expect(resolvedSceneName).toBeNull();
  await expect(page.locator('[data-testid="task-title-text"]')).toHaveText('Extract auth middleware');
  expect(getUnexpectedErrors()).toEqual([]);
});

test('the build carries production semantics: no dev badge, no dev-only store exposure', async ({ page }) => {
  await gotoScene(page, { view: 'board', embed: '1', still: '1' });
  // The "(dev)" wordmark suffix belongs to a build with the tools for developers. The stores on the window belong to the
  // page of the screen tests (crates/port-tools/spec-page), which draws the same root.
  await expect(page.locator('[data-testid="titlebar-dev-badge"]')).toHaveCount(0);
  const testHooks = await page.evaluate(() => ['__zustandStores', '__kangenticTestModules', '__portSpecFill'].filter((name) => name in window));
  expect(testHooks).toEqual([]);
});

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

test('the emitted config-shape guard omits a block with no populated default', async ({ page }) => {
  // nestedConfigShape() (demo/assets.mts) is what lets boot.js refuse a state= blob naming
  // only part of a nested config block ("a state= blob naming only part of a nested config block
  // is refused", above); nothing asserted its SKIP branches actually leave a block out rather than
  // emitting it empty. Read off the real built asset rather than re-implemented here: the function
  // is private to the build, and reaching it would need either exporting it (a production
  // change with no other motivation) or importing dist/demo from the unit tier, which breaks tier
  // isolation (web-demo-parity.md) - so this lives in the tier that already boots the real build.
  await gotoScene(page, { view: 'board', embed: '1', still: '1' });
  const shape = await page.evaluate(() => (window as { __demoConfigShape?: Record<string, string[]> }).__demoConfigShape ?? {});
  // A populated object block is kept, with every field named.
  expect(Object.keys(shape)).toContain('monitor');
  expect(shape.monitor).toContain('layout');
  // A zero-key object default (a project-keyed map with nothing in DEFAULT_CONFIG) is skipped.
  expect(Object.keys(shape)).not.toContain('workspaceByProject');
  // A primitive default is skipped.
  expect(Object.keys(shape)).not.toContain('theme');
  // A null default is skipped.
  expect(Object.keys(shape)).not.toContain('commandTerminalWorkspace');
});

test('the board scene makes no request off the serving origin', async ({ page }) => {
  const requestUrls: string[] = [];
  page.on('request', (request) => {
    requestUrls.push(request.url());
  });

  await gotoScene(page, { view: 'board', embed: '1', still: '1' });
  await SCENE_MARKERS.board(page);

  expect(requestUrls.length).toBeGreaterThan(0);
  const offOrigin = requestUrls.filter((url) => !url.startsWith(`${server.origin}/`));
  expect(offOrigin).toEqual([]);
});
