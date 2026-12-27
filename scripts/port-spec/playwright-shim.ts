/**
 * What the specs get when they import `@playwright/test`. `tsconfig.json` beside this file points them here, so no
 * spec changes. It is Playwright itself, with three additions:
 *
 * - No browser shows a window, and what a page of the rig says is kept with the test that runs.
 * - `_electron.launch` starts the program of `electron-launcher.ts`, and only for a file that may run here.
 * - With `--webkit` a spec that asks for Chromium gets WebKit, which knows neither its switches nor its permissions.
 */
import fs from 'node:fs';
import path from 'node:path';
import {
  chromium, errors, test, webkit,
  type Browser, type BrowserContext, type ConsoleMessage, type ElectronApplication, type Page,
} from 'playwright/test';
import type { LaunchOptions } from './electron-launcher';

export * from 'playwright/test';

const NOTE = '[port-rig] ';
const DRAWN = '[port-rig-drawn] ';
const KEPT_PER_TEST = 30;
/** What an `expect` of the specs waits. */
const QUICK_STEP_MS = 5000;

function keep(type: string, description: string): void {
  let annotations: { type: string; description?: string }[];
  try {
    annotations = test.info().annotations;
  } catch {
    // Between two tests there is none to keep it with.
    return;
  }
  const isKnown = annotations.some((one) => one.type === type && one.description === description);
  const count = annotations.filter((one) => one.type === type).length;
  if (!isKnown && count < KEPT_PER_TEST) annotations.push({ type, description });
}

/** This process before any code of a spec ran in it, for `givenBySpec` of the launcher. A spec imports this file first. */
const AT_START: NodeJS.ProcessEnv = { ...process.env };

const drawnBefore = new Set<string>();

/** Adds the ids a page drew to one list for the whole run. */
function keepDrawn(ids: string[]): void {
  const added = ids.filter((id) => !drawnBefore.has(id));
  if (added.length === 0 || !process.env.PORT_SPEC_OUTPUT) return;
  for (const id of added) drawnBefore.add(id);
  fs.appendFileSync(path.join(process.env.PORT_SPEC_OUTPUT, 'drawn.txt'), `${added.join('\n')}\n`);
}

function hearConsole(message: ConsoleMessage): void {
  const text = message.text();
  if (text.startsWith(DRAWN)) {
    keepDrawn(JSON.parse(text.slice(DRAWN.length)) as string[]);
    return;
  }
  if (text.startsWith(NOTE)) keep('port-rig', text.slice(NOTE.length));
  else if (message.type() === 'error') keep('port-console', text.slice(0, 600));
}

/**
 * Most cases wait for the app's name before they do anything. Until the title bar has joined the app, a run can go on
 * without it (`--without-name`), so that a case says what else it lacks. The case keeps a note of it.
 */
function goOnWithoutName(page: Page): void {
  const wait = page.waitForSelector.bind(page);
  const patient = async (selector: string, options: Parameters<typeof wait>[1] = {}): Promise<unknown> => {
    if (selector !== 'text=Kangentic') return wait(selector, options);
    try {
      return await wait(selector, { ...options, timeout: 500 });
    } catch (error) {
      if (!(error instanceof errors.TimeoutError)) throw error;
      keep('port-rig', JSON.stringify({ kind: 'no-name', about: 'the page does not draw its name' }));
      return null;
    }
  };
  page.waitForSelector = patient as typeof page.waitForSelector;
}

function watchContext(context: BrowserContext): BrowserContext {
  // A click with no time of its own waits for the whole test, on a screen that has not joined the app yet.
  if (process.env.PORT_SPEC_QUICK) context.setDefaultTimeout(QUICK_STEP_MS);
  if (process.env.PORT_SPEC_WITHOUT_NAME) context.on('page', goOnWithoutName);
  context.on('console', hearConsole);
  context.on('weberror', (error) => keep('port-page-error', String(error.error()).slice(0, 600)));
  return context;
}

function watchBrowser(browser: Browser): Browser {
  const newContext = browser.newContext.bind(browser);
  // `newPage` makes its context through this one too.
  browser.newContext = async (options) => watchContext(await newContext(options));
  return browser;
}

/** The specs start the app through this, in `tests/e2e/helpers.ts`. */
export const _electron = {
  async launch(options: LaunchOptions): Promise<ElectronApplication> {
    const { file } = test.info();
    const { launchProgram } = await import('./electron-launcher');
    const app = await launchProgram(options, `e2e/${path.basename(file)}`, AT_START);
    if (process.env.PORT_SPEC_PROGRAM === 'port') {
      watchContext(app.context());
      if (process.env.PORT_SPEC_WITHOUT_NAME) for (const page of app.windows()) goOnWithoutName(page);
    }
    return app;
  },
};

/**
 * Playwright's WebKit calls itself a Mac on every system, and the page takes the keys of a Mac then. The WebKit of a
 * Linux system names Linux.
 */
const WEBKIT_ON_LINUX = 'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.2 Safari/605.1.15';

/** What Chromium's `--disable-webgl` does to a page. The specs that read a terminal's text start their browser with it. */
function hideWebgl(): void {
  const getContext = HTMLCanvasElement.prototype.getContext;
  HTMLCanvasElement.prototype.getContext = function without(this: HTMLCanvasElement, kind: string, ...rest: unknown[]) {
    return kind.includes('webgl') ? null : Reflect.apply(getContext, this, [kind, ...rest]);
  } as typeof getContext;
}

/** WebKit has no switches of Chromium's, and refuses the permissions it does not know. It reads the clipboard after a key. */
function withoutChromiumsOwn(browser: Browser, switches: string[] = []): Browser {
  const userAgent = process.platform === 'darwin' ? undefined : WEBKIT_ON_LINUX;
  const newContext = browser.newContext.bind(browser);
  browser.newContext = async (options) => {
    const context = await newContext({ userAgent, ...options, permissions: undefined });
    context.grantPermissions = async () => undefined;
    if (switches.includes('--disable-webgl')) await context.addInitScript(hideWebgl);
    return context;
  };
  return browser;
}

// In place, because Playwright's own `browser` and `page` fixtures launch through the same object.
const launch = chromium.launch.bind(chromium);
const launchWebKit = webkit.launch.bind(webkit);
chromium.launch = async (options) => {
  if (process.env.PORT_SPEC_BROWSER !== 'webkit') return watchBrowser(await launch({ ...options, headless: true }));
  return watchBrowser(withoutChromiumsOwn(await launchWebKit({ ...options, args: [], headless: true }), options?.args));
};
webkit.launch = chromium.launch;
