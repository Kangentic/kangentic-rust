/**
 * Starts the original or the port for `scripts/port-tools-compare.mjs`, in the test container only: both start agents.
 *
 * A home holds all that one program has: its data folder, a home folder of its own, and the test projects. The two
 * programs play one after the other in a home at the same place, so no path differs between their answers.
 */
import { execFileSync, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { _electron, chromium } from 'playwright';
import { sleep } from '../port-bench/cdp.mjs';
import { boxPageScript, pageAddress } from '../port-spec/box-page.mjs';
import { boxEnvironment, isTestBox, startBoxWindow } from '../port-spec/box.mjs';
import { bridgeScript } from '../port-spec/page-bridge.mjs';
import { startServer } from '../port-spec/serve.mjs';
import { readTable } from '../port-spec/table.mjs';

export const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
/** The page of the port is as large as the last window of the original, because a terminal takes its columns from it. */
let viewport = { width: 1600, height: 1000 };
const START_MS = 45_000;
/** The page hands the port what it hands the original, and nothing is filled in for it. */
const NOTHING_FILLED = { takes: {}, types: {} };

/** Where everything of one home is. */
export function foldersOf(home) {
  const data = path.join(home, 'data');
  return {
    home,
    data,
    user: path.join(home, 'user'),
    // The port opens only projects in here.
    projects: path.join(data, 'test-projects'),
    config: path.join(data, 'config.json'),
    starts: path.join(home, 'starts.jsonl'),
  };
}

const VERSION = JSON.parse(fs.readFileSync(path.join(ROOT, 'package.json'), 'utf8')).version;

/**
 * What the mock agent needs around it. By itself it ends after two minutes, and never shows what it was told, so a
 * check could not see that a message arrived.
 */
export function aroundMock(script) {
  return `const later = setTimeout;
globalThis.setTimeout = (work, wait, ...given) => later(work, wait === 120000 ? 3600000 : wait, ...given);
${script}
require(${JSON.stringify(path.join(ROOT, 'tests', 'fixtures', 'mock-claude.js'))});
if (process.stdin.isTTY && !process.argv.includes('--version')) {
  process.stdin.on('data', (told) => process.stdout.write('\\x1b[14;1H\\x1b[2KTOLD ' + String(told).replace(/[^ -~]/g, ' ')));
}
`;
}

/** An agent that lives until it is ended, plays a turn for each line it gets, and writes down how it was started. */
function writeAgent(home) {
  const { starts } = foldersOf(home);
  const agent = path.join(home, 'claude.js');
  fs.writeFileSync(agent, `#!/usr/bin/env node
${aroundMock(`process.env.MOCK_CLAUDE_TUI_REPAINT = '1';
process.env.MOCK_CLAUDE_TURN_END = '1';
process.env.MOCK_CLAUDE_TURN_ON_INPUT = '1';
// As Claude names it. In any other folder a conversation is found by a list of all folders, which can be 30 s old.
process.env.MOCK_CLAUDE_TRANSCRIPT_FOLDER = process.cwd().replace(/[^a-zA-Z0-9]/g, '-');
require('node:fs').appendFileSync(${JSON.stringify(starts)}, JSON.stringify(process.argv.slice(2)) + '\\n');`)}`, { mode: 0o755 });
  return agent;
}

/** An empty home, with settings that ask nothing of the network and show nothing over the board. */
export function makeHome(home, settings = {}) {
  const folders = foldersOf(home);
  fs.mkdirSync(folders.projects, { recursive: true });
  fs.mkdirSync(path.join(folders.user, '.claude'), { recursive: true });
  const config = {
    hasCompletedFirstRun: true,
    displayLanguage: 'en',
    hasAnsweredLanguageSuggestion: true,
    autoUpdate: false,
    stayAwake: false,
    agent: { cliPaths: { claude: writeAgent(home) } },
    git: { worktreesEnabled: false, autoFetch: false },
    ...settings,
  };
  fs.writeFileSync(folders.config, JSON.stringify(config, null, 2));
  return folders;
}

export function git(folder, ...words) {
  return execFileSync('git', ['-c', 'user.name=compare', '-c', 'user.email=compare@example.invalid', ...words], { cwd: folder, encoding: 'utf8' }).trim();
}

/** A project with a commit. */
export function makeProject(home, name) {
  const folder = path.join(foldersOf(home).projects, name);
  fs.mkdirSync(path.join(folder, 'src'), { recursive: true });
  fs.writeFileSync(path.join(folder, 'README.md'), `# ${name}\n`);
  fs.writeFileSync(path.join(folder, 'src', 'main.ts'), 'export const one = 1;\n');
  git(folder, 'init', '-q', '-b', 'main');
  git(folder, 'add', '.');
  git(folder, 'commit', '-q', '-m', 'start');
  return folder;
}

function environmentOf(home, more = {}) {
  const { data, user } = foldersOf(home);
  const environment = {
    ...boxEnvironment({ ...process.env, NODE_ENV: 'test', HOME: user, CLAUDE_CONFIG_DIR: path.join(user, '.claude'), KANGENTIC_DATA_DIR: data }),
    ...more,
  };
  // `undefined` takes one out, the three that tell a program to send nothing included.
  return Object.fromEntries(Object.entries(environment).filter(([, value]) => value !== undefined));
}

/** Neither program shows its news over the board. */
function markNewsShown(home) {
  const { config } = foldersOf(home);
  const settings = JSON.parse(fs.readFileSync(config, 'utf8'));
  settings.lastWhatsNewShownVersion = VERSION;
  fs.writeFileSync(config, JSON.stringify(settings, null, 2));
}

export const portProgram = () => path.join(process.env.CARGO_TARGET_DIR ?? path.join(ROOT, 'target'), 'debug', 'kangentic-app');

/**
 * Starts `kind` (`original` or `port`) on a home, and gives its page once the app's own API answers there.
 * `environment` is added to the program's, and `preload` is a script the original loads before its own.
 */
export async function startProgram(kind, home, { environment, preload } = {}) {
  if (!isTestBox()) throw new Error('port-tools: this starts agents, so it runs in the test container only: node scripts/port-box.mjs tools');
  markNewsShown(home);
  const start = kind === 'original' ? startOriginal : startPort;
  const running = await start(environmentOf(home, environment), preload);
  try {
    await running.page.waitForFunction(() => typeof window.electronAPI?.projects?.list === 'function'
      && window.electronAPI.projects.list().then(Array.isArray), undefined, { timeout: START_MS });
  } catch (error) {
    const said = running.said();
    await running.close();
    throw new Error(`The ${kind} did not open: ${error.message}\n${said}`);
  }
  if (kind === 'original') viewport = await running.page.evaluate(() => ({ width: window.innerWidth, height: window.innerHeight }));
  return { kind, home, ...running };
}

/** A home the original has opened these projects in. The port makes a project of its own in one that has none. */
export async function openOnce(home, ...folders) {
  const program = await startProgram('original', home);
  try {
    for (const folder of folders) await openProject(program, folder);
  } finally {
    await program.close();
  }
}

async function startOriginal(environment, preload) {
  const app = await _electron.launch({
    executablePath: createRequire(path.join(ROOT, 'package.json'))('electron'),
    // The checkout and not its entry file. So it has its own version, and finds its program for hosts in `dist/host`.
    args: [...(preload ? ['-r', preload] : []), ROOT, '--no-sandbox'],
    env: environment,
    timeout: START_MS,
  });
  const child = app.process();
  const said = keepOutput(child);
  const ended = new Promise((resolve) => { child.once('exit', resolve); });
  const page = await app.firstWindow({ timeout: START_MS });
  return {
    page,
    pid: child.pid,
    said,
    async close() {
      const late = sleep(20_000).then(() => 'late');
      app.close().catch(() => undefined);
      const isLate = await Promise.race([ended, late]) === 'late';
      if (isLate) child.kill('SIGKILL');
      return { endedByForce: isLate };
    },
  };
}

async function startPort(environment) {
  const executable = portProgram();
  const window = await startBoxWindow(executable, environment);
  const said = keepOutput(window.child);
  const server = await startServer({ folder: path.join(ROOT, 'crates', 'app', 'screens') });
  // Without its scrollbars a terminal would have a column more than in the original.
  const browser = await chromium.launch({ ignoreDefaultArgs: ['--hide-scrollbars'] });
  const context = await browser.newContext({ viewport });
  const close = async () => {
    await browser.close();
    await server.close();
    window.end();
    // The core outlives its window, and only this ends the one of this data folder.
    const { status } = spawnSync(executable, ['stop'], { env: environment, timeout: 30_000, stdio: 'ignore' });
    return { endedByForce: status !== 0 };
  };
  await context.exposeBinding('__portBoxClose', () => undefined);
  const table = { ...readTable(ROOT), platform: process.platform };
  await context.addInitScript(boxPageScript(window.port));
  await context.addInitScript(bridgeScript(table, NOTHING_FILLED));
  const page = await context.newPage();
  openFurtherPages(context, window, server.port);
  await page.goto(`http://localhost:${server.port}/`);
  return { page, pid: window.child.pid, said, close };
}

/** A page for each window the core opens beside the main one. */
function openFurtherPages(context, window, server) {
  const pages = new Map();
  window.onAsk(({ open, close }) => {
    // One that fails does so because the browser is closing.
    if (close !== undefined) pages.get(close)?.then((page) => page.close()).catch(() => undefined);
    if (!open) return;
    const opening = context.newPage();
    pages.set(open.page, opening);
    opening.then(async (page) => {
      page.once('close', () => { window.closed(open.page); });
      await page.goto(pageAddress(server, open));
    }).catch(() => undefined);
  });
}

function keepOutput(child) {
  let said = '';
  for (const stream of [child.stdout, child.stderr]) stream?.on('data', (bytes) => { said = (said + bytes).slice(-200_000); });
  return () => said;
}

/** Opens a project by its folder, as a person does, and gives its record. */
export async function openProject(program, folder) {
  const project = await program.page.evaluate((path) => window.electronAPI.projects.openByPath(path), folder);
  await program.page.waitForFunction((id) => window.electronAPI.projects.getCurrent().then((current) => current?.id === id), project.id);
  return project;
}
