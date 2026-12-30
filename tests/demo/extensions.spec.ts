/**
 * What a visitor's browser extension adds stays out of the frame, and the stand-in for the webview tag runs the app's guest scripts.
 */
import { expect, type Page } from '@playwright/test';
import { test, collectUnexpectedErrors, gotoScene } from './demo-frame';

// The site frame's size, which every terminal recording was made for (demo/README.md,
// geometry): the window geometry in the scenes and the state blobs below is fractional, so this
// is what gives a default-rect window its recorded 154 by 37 grid (a fitted floating window takes
// its recording's grid at any display scale), and it is wide enough for the Changes panel's file
// tree and split diff to lay out side by side.
test.use({ viewport: { width: 1600, height: 1000 } });

/**
 * Run a script the way an extension's content script runs: in an isolated world of the frame, with
 * its own globals and its own DOM prototypes, so nothing it creates goes through the page's code.
 */
async function runAsExtension(page: Page, frameUrlPart: string | null, expression: string): Promise<void> {
  const client = await page.context().newCDPSession(page);
  type FrameTreeNode = { frame: { id: string; url: string }; childFrames?: FrameTreeNode[] };
  const { frameTree } = await client.send('Page.getFrameTree') as { frameTree: FrameTreeNode };
  const all: FrameTreeNode[] = [];
  const walk = (node: FrameTreeNode): void => { all.push(node); (node.childFrames ?? []).forEach(walk); };
  walk(frameTree);
  const target = frameUrlPart === null ? frameTree : all.find((node) => node.frame.url.includes(frameUrlPart));
  expect(target, `no frame whose URL holds ${frameUrlPart}`).toBeDefined();
  const world = await client.send('Page.createIsolatedWorld', { frameId: target!.frame.id, worldName: 'demo-extension-probe' });
  const result = await client.send('Runtime.evaluate', { expression, contextId: world.executionContextId });
  expect(result.exceptionDetails, 'the content script threw').toBeUndefined();
  await client.detach();
}

/** The opt-outs demo/boot.js stamps on every text field, as attribute and value. */
const FIELD_OPT_OUTS: Array<[string, string]> = [
  ['data-gramm', 'false'],
  ['data-gramm_editor', 'false'],
  ['data-enable-grammarly', 'false'],
  ['data-lt-active', 'false'],
  ['data-1p-ignore', ''],
  ['data-bwignore', 'true'],
  ['data-form-type', 'other'],
];

test('an extension\'s nodes are hidden and every text field carries the opt-outs', async ({ page }) => {
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await gotoScene(page, { view: 'new-task', embed: '1', still: '1' });
  await expect(page.locator('html')).toHaveAttribute('translate', 'no');
  const fields = await page.evaluate((optOuts) => Array.from(document.querySelectorAll('input, textarea, [contenteditable]:not([contenteditable="false"])'))
    .map((field) => ({
      field: field.getAttribute('data-testid') ?? field.getAttribute('placeholder') ?? field.localName,
      missing: optOuts.filter(([name, value]) => field.getAttribute(name) !== value).map(([name]) => name),
    })), FIELD_OPT_OUTS);
  // The dialog's title, description and labels fields at least, so the check cannot pass on none.
  expect(fields.length).toBeGreaterThanOrEqual(3);
  expect(fields.filter((entry) => entry.missing.length > 0), 'a text field without every opt-out').toEqual([]);

  // What Grammarly does: a hyphenated host element beside the field. What a floating widget does:
  // a plain element under body. Neither is the page's, and both must be hidden.
  await runAsExtension(page, null, `(() => {
    const description = document.querySelector('[data-testid="task-description"]');
    const host = document.createElement('grammarly-extension');
    host.id = 'probe-extension-host';
    host.textContent = 'G';
    description.insertAdjacentElement('afterend', host);
    const widget = document.createElement('div');
    widget.id = 'probe-extension-widget';
    widget.textContent = 'widget';
    document.body.appendChild(widget);
  })()`);
  for (const id of ['probe-extension-host', 'probe-extension-widget']) {
    await expect(page.locator(`#${id}`)).toHaveAttribute('data-demo-foreign', '');
    await expect(page.locator(`#${id}`)).toBeHidden();
  }
  // The page's own nodes in the same two places stay, including a hyphenated tag it never defined.
  await page.evaluate(() => {
    const own = document.createElement('x-page-own');
    own.id = 'probe-page-host';
    own.textContent = 'own';
    document.querySelector('[data-testid="task-description"]')?.insertAdjacentElement('afterend', own);
    const ownWidget = document.createElement('div');
    ownWidget.id = 'probe-page-widget';
    ownWidget.textContent = 'own';
    document.body.appendChild(ownWidget);
  });
  for (const id of ['probe-page-host', 'probe-page-widget']) {
    await expect(page.locator(`#${id}`)).toBeVisible();
    await expect(page.locator(`#${id}`)).not.toHaveAttribute('data-demo-foreign', '');
  }
  expect(getUnexpectedErrors()).toEqual([]);
});

test('an extension\'s node in the Browser pane\'s guest page is hidden', async ({ page }) => {
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await gotoScene(page, { view: 'browser', embed: '1', still: '1' });
  const guest = page.frameLocator('[data-testid="browser-webview"] iframe');
  // The shim shields the guest when it loads, which stamps its root.
  await expect(guest.locator('html')).toHaveAttribute('translate', 'no');
  await runAsExtension(page, '/guest/', `(() => {
    const widget = document.createElement('div');
    widget.id = 'probe-guest-widget';
    widget.textContent = 'widget';
    document.body.appendChild(widget);
  })()`);
  await expect(guest.locator('#probe-guest-widget')).toHaveAttribute('data-demo-foreign', '');
  await expect(guest.locator('#probe-guest-widget')).toBeHidden();
  expect(getUnexpectedErrors()).toEqual([]);
});

test('the webview shim runs scripts in the guest, answers a reload\'s pending call, and the layer is redrawn unswept', async ({ page }) => {
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await gotoScene(page, { view: 'browser-annotations', embed: '1' });
  const guestFrame = () => page.frames().find((frame) => frame.url().includes('contoso-web'));
  // A read of the guest that a document swap cannot fail. While the guest loads or reloads, its
  // execution context is destroyed under a running evaluate, which throws; expect.poll does not
  // retry a throw, so the read answers `whileSwapping` and the poll reads the next document.
  const readGuest = async <Result>(read: () => Result, whileSwapping: Result): Promise<Result> => {
    const frame = guestFrame();
    if (!frame) return whileSwapping;
    try {
      return await frame.evaluate(read);
    } catch {
      return whileSwapping;
    }
  };
  await expect.poll(() => readGuest(() => document.querySelector('[data-kangentic-annotations]') !== null, false)).toBe(true);
  // Stamp the first guest document so a reload is observable as the stamp going away.
  await guestFrame()!.evaluate(() => { (window as unknown as { __guestStamp?: boolean }).__guestStamp = true; });

  const results = await page.evaluate(async () => {
    const host = document.querySelector('[data-testid="browser-webview"]');
    const webview = (host?.tagName === 'WEBVIEW' ? host : host?.querySelector('webview')) as (HTMLElement & {
      executeJavaScript(code: string): Promise<unknown>;
      reload(): void;
    }) | null;
    if (!webview) throw new Error('no webview element under [data-testid="browser-webview"]');
    const sum = await webview.executeJavaScript('1 + 1');
    const awaited = await webview.executeJavaScript('Promise.resolve(5)');
    let thrown: string | null = null;
    try { await webview.executeJavaScript('throw new Error("boom")'); } catch (error) { thrown = (error as Error).message; }
    // A call whose promise never settles, then a reload: the call must answer undefined. A
    // regression leaves it pending, so the race against a timer turns a hang into a failure.
    const never = webview.executeJavaScript('new Promise(function () {})');
    webview.reload();
    const afterReload = await Promise.race([
      never.then((value) => ({ settled: true, value })),
      new Promise<{ settled: boolean; value?: unknown }>((resolve) => setTimeout(() => resolve({ settled: false }), 3000)),
    ]);
    return { sum, awaited, thrown, afterReload };
  });
  expect(results.sum).toBe(2);
  expect(results.awaited).toBe(5);
  expect(results.thrown).toBe('boom');
  expect(results.afterReload.settled, 'a call pending at reload never settled').toBe(true);
  expect(results.afterReload.value).toBeUndefined();

  // The reload made a new guest document, and the layer drew itself into it with its host not swept.
  await expect.poll(() => readGuest(() => {
    const stamped = (window as unknown as { __guestStamp?: boolean }).__guestStamp === true;
    const host = document.querySelector('[data-kangentic-annotations]');
    if (stamped) return 'still the first document';
    if (!host) return 'no layer host';
    return host.hasAttribute('data-demo-foreign') ? 'layer host swept' : 'drawn';
  }, 'guest document swapping')).toBe('drawn');
  expect(getUnexpectedErrors()).toEqual([]);
});
