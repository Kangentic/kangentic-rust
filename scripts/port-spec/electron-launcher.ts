/**
 * What an end to end spec gets for `_electron.launch`: the original's Electron or the port's window, on a home of its
 * own.
 *
 * Whichever it is, it starts only for a file `end-to-end.mjs` allows, never on the daily app's data, and with the
 * short environment of `scripts/port-bench/programs.mjs`: no login, no `KANGENTIC_*` of this session, and a `PATH`
 * with Windows, Git and Node, so no real agent program is found. In the test container the environment is
 * `boxEnvironment`, and the port's page is in Chromium, because its web view there has no debugging port.
 */
import { spawn, spawnSync, type ChildProcess } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { _electron, chromium, webkit, type BrowserContext, type ElectronApplication, type Page } from 'playwright/test';
import { attachToPage, freePort } from '../port-bench/cdp.mjs';
import { buildEnvironment, DRAWS_COVERED, DRIVEN_PORT, homeFolders, liveDataFolders, refuseLiveFolder } from '../port-bench/programs.mjs';
import { sendWindowsToBack } from '../port-bench/system.mjs';
import { boxPageScript, pageAddress } from './box-page.mjs';
import { boxEnvironment, isTestBox, startBoxWindow } from './box.mjs';
import { mayStartAgents, refuseOutsideVm } from './end-to-end.mjs';
import { breakOf, bridgeScript } from './page-bridge.mjs';
import { rewriteOlderSettings } from './older-settings.mjs';
import { startServer } from './serve.mjs';
import { readShapes } from './shapes.mjs';
import { readTable } from './table.mjs';

export type LaunchOptions = NonNullable<Parameters<typeof _electron.launch>[0]>;

const root = path.resolve(__dirname, '..', '..');
const PAGE_TIMEOUT_MS = 30_000;
/** Less than the 25 seconds after which `closeApp` of the specs ends a whole tree of processes. */
const CLOSE_TIMEOUT_MS = 12_000;

/** A covered window keeps drawing. */
const KEEP_DRAWING = [
  '--disable-features=CalculateNativeWinOcclusion',
  '--disable-backgrounding-occluded-windows',
  '--disable-renderer-backgrounding',
];

/**
 * What the spec itself put in the environment, beside what this process had `atStart`. A spec can set a `MOCK_*` in
 * `process.env` just before it starts the app. The specs give `NODE_ENV` too, and it counts whatever this process has.
 */
export function givenBySpec(environment: LaunchOptions['env'], atStart: NodeJS.ProcessEnv): Record<string, string> {
  return Object.fromEntries(Object.entries(environment ?? {})
    .filter((entry): entry is [string, string] => entry[1] !== undefined && (entry[0] === 'NODE_ENV' || atStart[entry[0]] !== entry[1])));
}

/**
 * Both programs with their tools for developers open minimized outside the container, by the option each has for a
 * preview in the background.
 */
const isMinimized = Boolean(process.env.PORT_SPEC_TOOLS) && !isTestBox();
const MINIMIZED = { original: '--kangentic-background-launch', port: '--minimized' };

interface Home {
  folder: string;
  data: string;
  environment: Record<string, string>;
}

function makeHome(options: LaunchOptions, atStart: NodeJS.ProcessEnv): Home {
  const given = givenBySpec(options.env, atStart);
  const data = given.KANGENTIC_DATA_DIR;
  if (!data) throw new Error('The spec named no data folder');
  if (!isTestBox()) refuseLiveFolder(fs.realpathSync(data), liveDataFolders());
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'port-spec-'));
  if (isTestBox()) return { folder, data, environment: boxEnvironment(options.env) };
  const folders = homeFolders(folder);
  const environment: Record<string, string> = buildEnvironment(folder, given);
  for (const one of [folders.temporary, environment.APPDATA, environment.LOCALAPPDATA]) fs.mkdirSync(one, { recursive: true });
  return { folder, data, environment };
}

function removeHome({ folder }: Home): void {
  try {
    fs.rmSync(folder, { recursive: true, force: true, maxRetries: 3 });
  } catch {
    // The browser can hold a file a moment longer. It is in the temporary folder.
  }
}

interface Running {
  close(): Promise<void>;
  /** For the end of this process, when nothing can be waited for. */
  end(): void;
}

/** A launch that failed later on is given up by the spec without a close, so it is closed here. */
const running = new Set<Running>();
process.once('exit', () => {
  for (const one of running) one.end();
});

async function closeEarlier(): Promise<void> {
  for (const one of [...running]) await one.close();
}

export async function launchProgram(options: LaunchOptions, spec: string, atStart: NodeJS.ProcessEnv): Promise<ElectronApplication> {
  refuseOutsideVm(root, spec);
  const isVm = mayStartAgents(root);
  await closeEarlier();
  const executable = process.env.PORT_SPEC_EXECUTABLE;
  if (!executable) throw new Error('PORT_SPEC_EXECUTABLE is missing. Start this through scripts/port-spec.mjs.');
  const home = makeHome(options, atStart);
  if (process.env.PORT_SPEC_PROGRAM === 'original') return launchOriginal(options, home, executable, isVm);
  rewriteOlderSettings(home.data);
  return isTestBox() ? launchPortInBox(options, home, executable, spec) : launchPort(home, executable, isVm);
}

async function launchOriginal(options: LaunchOptions, home: Home, executablePath: string, isVm: boolean): Promise<ElectronApplication> {
  const quiet = isVm ? [] : ['-r', path.join(root, 'scripts', 'port-bench', 'electron-quiet-window.cjs')];
  const app = await _electron.launch({
    ...options,
    executablePath,
    // In the container it starts as its own CI starts it.
    args: isTestBox() ? options.args : [
      ...KEEP_DRAWING, ...quiet, ...(options.args ?? []), ...(isMinimized ? [MINIMIZED.original] : []), `--user-data-dir=${path.join(home.folder, 'user-data')}`,
    ],
    env: home.environment,
  }).catch((error: unknown) => {
    removeHome(home);
    throw error;
  });
  const child = app.process();
  const closeWindow = app.close.bind(app);
  const one: Running = {
    async close() {
      running.delete(one);
      await withinTime(closeWindow(), child);
      removeHome(home);
    },
    end() {
      child.kill();
      removeHome(home);
    },
  };
  running.add(one);
  app.close = () => one.close();
  if (!isVm) hideProcess(app);
  return app;
}

/** Waits for a close, and ends the one process this started when it hangs. */
async function withinTime(closing: Promise<unknown>, child: ChildProcess): Promise<void> {
  let timer: NodeJS.Timeout | undefined;
  const late = new Promise<'late'>((resolve) => {
    timer = setTimeout(() => resolve('late'), CLOSE_TIMEOUT_MS);
  });
  if (await Promise.race([closing.catch(() => undefined), late]) === 'late') child.kill();
  clearTimeout(timer);
}

/**
 * Outside the VM no spec gets the number of a process. `killAppProcess` of the specs ends a whole tree by it, and
 * without one it leaves the closing to this file.
 */
function hideProcess(app: ElectronApplication): void {
  app.process = () => null as unknown as ChildProcess;
}

async function launchPort(home: Home, executable: string, isVm: boolean): Promise<ElectronApplication> {
  const port = await freePort();
  const environment = {
    ...home.environment,
    [DRIVEN_PORT]: String(port),
    // As `KEEP_DRAWING` does for the original.
    [DRAWS_COVERED]: '1',
  };
  const folder = path.dirname(executable);
  // The window opens without taking the keyboard, because its data folder is named.
  const child = spawn(executable, isMinimized ? [MINIMIZED.port] : [], { cwd: folder, env: environment, stdio: ['ignore', 'pipe', 'pipe'] });
  const ended = new Promise<void>((resolve) => { child.once('exit', () => resolve()); });
  let said = '';
  for (const stream of [child.stdout, child.stderr]) {
    stream?.on('data', (bytes: Buffer) => { said = (said + bytes.toString()).slice(-4000); });
  }
  const stopCore = (): void => endCore(executable, environment);
  let page: Page | undefined;
  let closeBrowser = async (): Promise<void> => {};
  const one: Running = {
    async close() {
      if (!running.delete(one)) return;
      // As its cross does. The page goes before the answer comes. With no page there is nothing to ask.
      if (page) page.evaluate(() => { window.close(); }).catch(() => undefined);
      else child.kill();
      await withinTime(ended, child);
      await closeBrowser();
      stopCore();
      removeHome(home);
    },
    end() {
      child.kill();
      stopCore();
      removeHome(home);
    },
  };
  running.add(one);
  child.once('error', (error) => { said += error.message; });
  // Behind the others as soon as it shows, and not only when its page answers.
  const hiding = isVm || isMinimized ? undefined : setInterval(() => {
    if (child.pid && sendWindowsToBack([child.pid]) > 0) clearInterval(hiding);
  }, 50);

  try {
    // Wait with the small client first: Playwright gives up on a port nobody listens on yet.
    const first = await attachToPage(port, { timeoutMs: PAGE_TIMEOUT_MS, isAlive: () => child.exitCode === null });
    first.close();
    if (child.pid && !isVm && !isMinimized) sendWindowsToBack([child.pid]);
    const browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`);
    closeBrowser = () => browser.close();
    const [context] = browser.contexts();
    page = context.pages()[0] ?? await context.waitForEvent('page');
    for (const script of await specScripts(context, home)) {
      await context.addInitScript(script);
      await page.evaluate(script);
    }
    return standIn({ page, context, child, isVm, close: () => one.close() });
  } catch (error) {
    await one.close();
    throw new Error(`rig: the port's window did not open: ${String(error)}\n${said}`);
  } finally {
    clearInterval(hiding);
  }
}

/** The core outlives the window, and only this command ends the one of this data folder. */
function endCore(executable: string, environment: Record<string, string>): void {
  spawnSync(executable, ['stop'], { env: environment, timeout: 10_000, windowsHide: true, stdio: 'ignore' });
}

/** What a page of the port runs for the specs, once it has its window. */
async function specScripts(context: BrowserContext, { data }: Home): Promise<string[]> {
  await context.exposeBinding('__portSpecProject', (_source, folder: string) => putInsideTestProjects(folder, data));
  const table = readTable(root);
  return [
    breakOf(process.env) + bridgeScript({ ...table, platform: process.platform }, readShapes(root, table)),
    `(${moveProjectsFirst.toString()})();`,
  ];
}

/**
 * Adds what the port's core logged to `logs.txt` beside the results. It has no terminal, and its folders go with the case.
 * Each line of a log starts with its time.
 */
function keepLogs(spec: string, { data }: Home): void {
  const output = process.env.PORT_SPEC_OUTPUT;
  if (!output) return;
  const inside = (folder: string): string[] => (fs.existsSync(folder) ? fs.readdirSync(folder).map((name) => path.join(folder, name)) : []);
  const projects = inside(path.join(data, 'test-projects')).map((project) => path.join(project, '.kangentic', 'logs'));
  const lines = [path.join(data, 'logs'), ...projects]
    .flatMap(inside)
    .filter((file) => file.endsWith('.log'))
    .flatMap((file) => fs.readFileSync(file, 'utf8').split('\n').filter(Boolean));
  fs.appendFileSync(path.join(output, 'logs.txt'), `== ${spec}\n${lines.sort().join('\n')}\n`);
}

/** A page for each window the core opens beside the main one, for as long as it wants it. The main one has the number 0. */
function openFurtherPages(context: BrowserContext, window: Awaited<ReturnType<typeof startBoxWindow>>, server: number, closeMain: () => void): void {
  const pages = new Map<number, Promise<Page>>();
  window.onAsk((told: { open?: { page: number; arguments: string[] }; close?: number }) => {
    const { open, close } = told;
    if (close === 0) closeMain();
    // One that fails does so because the browser is closing.
    if (close) void pages.get(close)?.then((page) => page.close()).catch(() => undefined);
    if (!open) return;
    const opening = context.newPage();
    pages.set(open.page, opening);
    void opening.then(async (page) => {
      page.once('close', () => { window.closed(open.page); });
      await page.goto(pageAddress(server, open));
    }).catch(() => undefined);
  });
}

/** Where the tools for developers reach a page of the container's Chromium. */
async function toolsAddress(context: BrowserContext, page: Page, port: number): Promise<string> {
  const session = await context.newCDPSession(page);
  const { targetInfo } = await session.send('Target.getTargetInfo');
  await session.detach();
  return `ws://127.0.0.1:${port}/devtools/page/${targetInfo.targetId}`;
}

/** The language of the settings, which the real window reads too before its page loads (`crates/shared/app-link/src/window_arguments.rs`). */
function languageOf({ data }: Home): string[] {
  const file = path.join(data, 'config.json');
  const saved: unknown = fs.existsSync(file) ? JSON.parse(fs.readFileSync(file, 'utf8')).displayLanguage : null;
  return typeof saved === 'string' ? [`--kangentic-locale=${saved}`] : [];
}

/**
 * Lets each page save where its windows are, as the real window does before it closes (`crates/app/src/last_word.rs`). The
 * core reads messages in their order, so its answer to a later one says that it has the save. A dead core does not answer.
 */
async function hearLastWords(context: BrowserContext): Promise<void> {
  await Promise.all(context.pages().map(async (page) => {
    const told = page.evaluate(async () => {
      window.dispatchEvent(new Event('beforeunload'));
      await new Promise((resolve) => { setTimeout(resolve, 0); });
      await (window as unknown as { electronAPI: { projects: { list(): Promise<unknown> } } }).electronAPI.projects.list();
    }).catch(() => undefined);
    let timer: NodeJS.Timeout | undefined;
    await Promise.race([told, new Promise((resolve) => { timer = setTimeout(resolve, 1000); })]);
    clearTimeout(timer);
  }));
}

/** The port's real core and its real page, with `crates/port-tools/box-window` and Chromium where its window stands. */
async function launchPortInBox(options: LaunchOptions, home: Home, executable: string, spec: string): Promise<ElectronApplication> {
  let window: Awaited<ReturnType<typeof startBoxWindow>> | undefined;
  let closePage = async (): Promise<void> => {};
  const one: Running = {
    async close() {
      if (!running.delete(one)) return;
      await closePage();
      window?.end();
      endCore(executable, home.environment);
      keepLogs(spec, home);
      removeHome(home);
    },
    end() {
      window?.end();
      endCore(executable, home.environment);
    },
  };
  running.add(one);

  try {
    // It starts the core before it can fail, so `one` is there to end it.
    window = await startBoxWindow(executable, home.environment);
    const server = await startServer({ folder: path.join(root, 'crates', 'app', 'screens') });
    closePage = () => server.close();
    const toolsPort = process.env.PORT_SPEC_TOOLS ? await freePort() : null;
    const switches = [...KEEP_DRAWING, ...(toolsPort ? [`--remote-debugging-port=${toolsPort}`] : [])];
    const browser = await (process.env.PORT_SPEC_BROWSER === 'webkit' ? webkit.launch() : chromium.launch({ args: switches }));
    closePage = async () => {
      await browser.close();
      await server.close();
    };
    const context = await browser.newContext({ viewport: { width: 1920, height: 1080 }, colorScheme: options.colorScheme });
    closePage = async () => {
      await hearLastWords(context);
      await browser.close();
      await server.close();
    };
    let main: Page | undefined;
    // The main window takes the others with it.
    await context.exposeBinding('__portBoxClose', (source) => (source.page === main ? one.close() : source.page.close()));
    for (const script of [boxPageScript(window.port), ...await specScripts(context, home)]) await context.addInitScript(script);
    const page = await context.newPage();
    main = page;
    if (toolsPort) window.tools(await toolsAddress(context, page, toolsPort));
    openFurtherPages(context, window, server.port, () => { void one.close(); });
    const language = languageOf(home);
    await page.goto(language.length > 0 ? pageAddress(server.port, { page: 0, arguments: language }) : `http://localhost:${server.port}/`);
    return standIn({ page, context, child: window.child, isVm: true, close: () => one.close() });
  } catch (error) {
    await one.close();
    throw new Error(`rig: the port's page did not open: ${String(error)}`);
  }
}

/**
 * The port opens only a project inside `test-projects` of its data folder (`crates/main/run-guard`), and the specs make
 * theirs in `tests/.tmp`. So the folder moves in there, and a link stays where it was: the spec still finds its files.
 * Only a folder of the specs is ever moved.
 */
function putInsideTestProjects(folder: string, data: string): string {
  const madeBySpecs = fs.realpathSync(path.join(root, 'tests', '.tmp'));
  const about = fs.lstatSync(folder, { throwIfNoEntry: false });
  if (!about?.isDirectory() || about.isSymbolicLink()) return folder;
  const real = fs.realpathSync(folder);
  if (!real.startsWith(madeBySpecs + path.sep)) return folder;
  const inside = path.join(data, 'test-projects', path.basename(real));
  fs.mkdirSync(path.dirname(inside), { recursive: true });
  fs.rmSync(inside, { recursive: true, force: true });
  fs.renameSync(real, inside);
  fs.symlinkSync(inside, folder, 'junction');
  return folder;
}

/** Runs in the page, around the methods that open a project by its folder. */
function moveProjectsFirst(): void {
  type Method = (...values: unknown[]) => unknown;
  const page = window as unknown as {
    electronAPI?: { projects?: Record<string, Method> };
    __portSpecProject(folder: string): Promise<string>;
  };
  const projects = page.electronAPI?.projects;
  if (!projects) return;
  const openByPath = projects.openByPath;
  projects.openByPath = async (folder, ...more) => {
    await page.__portSpecProject(String(folder));
    return openByPath(folder, ...more);
  };
  const create = projects.create;
  projects.create = async (input, ...more) => {
    const folder = (input as { path?: string } | undefined)?.path;
    if (folder) await page.__portSpecProject(folder);
    return create(input, ...more);
  };
}

/**
 * A page of the original has run its program when its `load` event comes, and the specs count on it: after a `reload`
 * `dismissOnboardingChecklist` looks for the list for 1.5 seconds. The port's page loads its WebAssembly after that event.
 */
export function reloadUntilDrawn(page: Page): void {
  const reload = page.reload.bind(page);
  page.reload = async (options) => {
    const response = await reload(options);
    await page.locator('#root > *').first().waitFor({ state: 'attached', timeout: PAGE_TIMEOUT_MS });
    return response;
  };
}

interface Parts {
  page: Page;
  context: BrowserContext;
  child: ChildProcess;
  isVm: boolean;
  close(): Promise<void>;
}

/** The members of Playwright's `ElectronApplication` the specs use, for a program that is not Electron. */
function standIn({ page, context, child, isVm, close }: Parts): ElectronApplication {
  reloadUntilDrawn(page);
  const members = {
    close,
    firstWindow: async () => page,
    windows: () => context.pages(),
    context: () => context,
    process: () => (isVm ? child : null),
    waitForEvent: (_event: 'window') => context.waitForEvent('page'),
    // Electron's own main process has a console. The port's has none a spec reads.
    on: () => members,
    async evaluate(inMain: unknown): Promise<unknown> {
      const code = String(inMain);
      // `launchApp` makes the window large, and puts it out of sight. It is behind the others already.
      if (code.includes('setPosition(-2000, -2000)')) return page.setViewportSize({ width: 1920, height: 1080 });
      // `watchProcessDeaths` of the helpers only prints why Electron's processes died.
      if (code.includes('render-process-gone')) return undefined;
      // The Linux display Electron was started for.
      if (code.includes('ozone-platform')) return '';
      throw new Error('rig: this case runs code in Electron\'s main process, and the port has none');
    },
  };
  return members as unknown as ElectronApplication;
}
