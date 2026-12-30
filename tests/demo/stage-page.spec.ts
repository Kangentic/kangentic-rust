/**
 * Opened directly, the page hosts the frame at the site's size.
 */
import { expect } from '@playwright/test';
import { server, test, collectUnexpectedErrors } from './demo-frame';

// The site frame's size, which every terminal recording was made for (demo/README.md,
// geometry): the window geometry in the scenes and the state blobs below is fractional, so this
// is what gives a default-rect window its recorded 154 by 37 grid (a fitted floating window takes
// its recording's grid at any display scale), and it is wide enough for the Changes panel's file
// tree and split diff to lay out side by side.
test.use({ viewport: { width: 1600, height: 1000 } });

test('opened directly, the page hosts the frame at the site size and scales it to the window', async ({ page }) => {
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await page.setViewportSize({ width: 1280, height: 720 });
  await page.goto(`${server.url}?view=board`);
  // Without embed=1 or stage=0 the page hands over to the host, which keeps the frame at 1600
  // by 1000 (the size every recording was made for) and scales it down to the window.
  await expect(page).toHaveURL(/stage\.html\?view=board$/);
  const frame = page.locator('iframe#stage');
  await expect(frame).toHaveAttribute('src', /[?&]stage=0/);
  await expect(page.frameLocator('iframe#stage').locator('html')).toHaveAttribute('data-demo-ready', '1', { timeout: 20_000 });
  const geometry = await page.evaluate(() => {
    const element = document.getElementById('stage') as HTMLIFrameElement;
    return { width: element.offsetWidth, height: element.offsetHeight, scale: Number(document.documentElement.getAttribute('data-stage-scale')) };
  });
  expect(geometry.width).toBe(1600);
  expect(geometry.height).toBe(1000);
  expect(geometry.scale).toBeCloseTo(Math.min(1280 / 1600, 720 / 1000), 2);
  // The host tells the frame its scale, which the pointer divides its sizes by (demo/README.md).
  // data-stage-scale is rounded to 3 places, the message carries the exact scale.
  const pointerScale = (): Promise<number> => page.frameLocator('iframe#stage').locator('html').evaluate(
    (root) => Number(root.style.getPropertyValue('--demo-pointer-scale')),
  );
  await expect.poll(async () => Math.abs((await pointerScale()) - geometry.scale), { message: 'the frame was told the stage scale' }).toBeLessThan(0.001);
  await page.setViewportSize({ width: 800, height: 900 });
  await expect.poll(() => page.evaluate(() => document.documentElement.getAttribute('data-stage-scale'))).toBe('0.5');
  await expect.poll(pointerScale, { message: 'a resize tells the frame its new scale' }).toBeCloseTo(0.5, 3);
  expect(getUnexpectedErrors()).toEqual([]);
});

test('opened directly, the page says that it is loading until the frame is ready', async ({ page }) => {
  let letThrough = (): void => undefined;
  const held = new Promise<void>((resolve) => { letThrough = resolve; });
  await page.route('**/*.wasm', async (route) => {
    await held;
    await route.continue();
  });
  await page.goto(`${server.url}?view=board`);
  const loading = page.getByRole('status').filter({ hasText: 'Loading the demo' });
  await expect(loading).toBeVisible();
  letThrough();
  await expect(page.frameLocator('iframe#stage').locator('html')).toHaveAttribute('data-demo-ready', '1', { timeout: 20_000 });
  await expect(loading).toHaveCount(0);
});

test('opened directly on a light theme, the page is toned light for the stage', async ({ page }) => {
  // The stage's margin around a scaled frame is dark by default and light for a light theme, so the
  // frame's edge does not read as a hole. clay is one of the light themes.
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await page.setViewportSize({ width: 1280, height: 720 });
  await page.goto(`${server.url}?view=board&theme=clay`);
  await expect(page).toHaveURL(/stage\.html\?/);
  await expect(page.locator('html')).toHaveAttribute('data-tone', 'light');
  await expect(page.frameLocator('iframe#stage').locator('html')).toHaveAttribute('data-demo-ready', '1', { timeout: 20_000 });
  expect(getUnexpectedErrors()).toEqual([]);
});
