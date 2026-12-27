/**
 * An agent that runs beside a real page, in the port's real window on Linux: the tools that only such an agent has
 * (`port/e2e/session-page-steps.mjs`), and Send to the agent from the Browser pane, with a drawing and with agents that
 * swallow the Enter. The agents are the mocks of the specs, which stay as they are.
 *
 *   node scripts/port-box.mjs window agent
 *
 * The window of the specs (`crates/box-window`) opens no page, so these cases of `tests/e2e/browser-send-roundtrip`,
 * `browser-evidence-retry` and `browser-page-self-close` cannot play there. The original plays the same steps through
 * `port/e2e/session-page-tools.spec.ts`. It starts agents, so it runs in the test container only.
 */
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { askAboutPages, connectAsAgent, startSite } from '../../port/e2e/session-page-steps.mjs';
import { sleep } from '../../scripts/port-bench/cdp.mjs';
import { openWebKitWindow } from '../../scripts/port-bench/webdriver.mjs';
import { isTestBox } from '../../scripts/port-spec/box.mjs';
import { bridgeScript } from '../../scripts/port-spec/page-bridge.mjs';
import { readShapes } from '../../scripts/port-spec/shapes.mjs';
import { readTable } from '../../scripts/port-spec/table.mjs';

if (!isTestBox()) throw new Error('This starts agents, so it runs in the test container only: node scripts/port-box.mjs window agent');
const root = fileURLToPath(new URL('../..', import.meta.url));
const [program, results] = process.argv.slice(2).map((place) => path.resolve(place));
fs.mkdirSync(results, { recursive: true });
const table = readTable(root);
const bridge = bridgeScript({ ...table, platform: process.platform }, readShapes(root, table));
const { version } = JSON.parse(fs.readFileSync(path.join(root, 'package.json'), 'utf8'));
const TITLE = 'Works on a page';

async function until(what, find, timeoutMs = 20_000) {
  const deadline = Date.now() + timeoutMs;
  let last;
  while (Date.now() < deadline) {
    try {
      const found = await find();
      if (found) return found;
      last = undefined;
    } catch (error) {
      last = error;
    }
    await sleep(100);
  }
  throw new Error(`waited for ${what}`, { cause: last });
}

/** The window on a project whose one task has a mock agent that runs, with that task open. */
async function openTask(agent) {
  const home = fs.mkdtempSync(path.join(os.tmpdir(), 'agent-page-'));
  const data = path.join(home, 'data');
  const board = path.join(data, 'test-projects', agent);
  fs.mkdirSync(board, { recursive: true });
  const mock = path.join(root, 'tests', 'fixtures', `${agent}.js`);
  fs.chmodSync(mock, 0o755);
  fs.writeFileSync(path.join(data, 'config.json'), JSON.stringify({
    agent: { cliPaths: { claude: mock } },
    git: { worktreesEnabled: false },
    onboardedProjectIds: ['another'],
    lastWhatsNewShownVersion: version,
  }));
  const git = (...words) => execFileSync('git', ['-C', board, '-c', 'user.name=Test', '-c', 'user.email=test@example.com', ...words]);
  git('init', '--quiet', '--initial-branch=main');
  git('commit', '--quiet', '--allow-empty', '-m', 'start');

  const env = {
    ...process.env, KANGENTIC_DATA_DIR: data, KANGENTIC_TELEMETRY: '0', KANGENTIC_ERROR_REPORTING: '0', KANGENTIC_ANNOUNCEMENTS_URL: 'http://127.0.0.1:9/',
  };
  const window = await openWebKitWindow({ executable: program, args: ['--unfocused'], env });
  const { page } = window;
  const close = () => {
    window.kill();
    execFileSync(program, ['stop'], { env });
    fs.rmSync(home, { recursive: true, force: true });
  };
  /** Calls a method of `window.electronAPI`, as the specs do. */
  const api = (method, ...values) => page.evaluate(({ name, given }) => {
    const names = name.split('.');
    const last = names.pop();
    return names.reduce((group, one) => group[one], globalThis.electronAPI)[last](...given);
  }, { name: method, given: values });
  const ready = async () => {
    await page.waitFor(() => document.querySelectorAll('#root > *').length > 0 && Boolean(window.__TAURI__), undefined, { timeoutMs: 60_000, what: 'the page' });
    await page.ask('POST', '/execute/sync', { script: bridge, args: [] });
  };
  const again = async () => {
    await page.ask('POST', '/refresh');
    await ready();
    await page.waitFor(() => document.querySelectorAll('[data-swimlane-name]').length === 7, undefined, { timeoutMs: 60_000, what: 'the board' });
  };
  /** The middle of the element once it stands still, or a part of it. */
  const placeOf = async (selector, across = 0.5, down = 0.5) => {
    let before = '';
    return until(selector, async () => {
      const place = await page.evaluate(({ wanted, x, y }) => {
        const box = document.querySelector(wanted)?.getBoundingClientRect();
        return box?.width ? { x: box.x + box.width * x, y: box.y + box.height * y } : null;
      }, { wanted: selector, x: across, y: down });
      const now = JSON.stringify(place);
      const isStill = place && now === before;
      before = now;
      return isStill && place;
    });
  };
  const press = async (selector) => page.click(await placeOf(selector));

  try {
    await ready();
    await api('projects.openByPath', board);
    await again();
    await api('projects.setDefaultAgent', (await api('projects.getCurrent')).id, 'claude');
    const lanes = await api('swimlanes.list');
    const task = await api('tasks.create', { title: TITLE, description: 'with an agent', swimlane_id: lanes.find(({ name }) => name === 'To Do').id });
    await api('tasks.move', { taskId: task.id, targetSwimlaneId: lanes.find(({ name }) => name === 'Planning').id, targetPosition: 0 });
    const session = await until('the agent to run', async () => (await api('sessions.list')).find(({ taskId, status }) => taskId === task.id && status === 'running'));
    await until('the mock to start', async () => (await api('sessions.getScrollback', session.id)).includes('MOCK_CLAUDE_SESSION:'));
    // As Claude's hook does. A message to an agent that is still starting is held, and Send is refused.
    const files = path.join(board, '.kangentic', 'sessions', session.id);
    fs.mkdirSync(files, { recursive: true });
    fs.appendFileSync(path.join(files, 'events.jsonl'), `${JSON.stringify({ ts: Date.now(), type: 'session_start' })}\n`);
    await until('the program to read the start', async () => (await api('sessions.getEvents', session.id)).some(({ type }) => type === 'session_start'));
    await again();
    await press(`[data-task-id="${task.id}"]`);
    await page.waitFor(() => document.querySelector('[data-testid="task-detail-dialog"] .xterm'), undefined, { what: 'the task with its terminal' });
    return { page, api, press, placeOf, board, task, session, files, close };
  } catch (error) {
    await keepPicture(page, `${agent}-start`);
    close();
    throw error;
  }
}

async function keepPicture(page, name) {
  const picture = await page.screenshot().catch(() => null);
  if (picture) fs.writeFileSync(path.join(results, `${name}.png`), Buffer.from(picture, 'base64'));
}

/** Opens the Browser pane of the task on a page, by hand, and waits until the page is there. */
async function openPane({ page, api, press, task }, address) {
  await api('browser.setTaskUrl', task.id, address);
  await press('[data-testid="browser-toggle"]');
  await until('the page', () => page.evaluate(() => {
    const pane = document.querySelector('[data-testid="browser-pane"] [data-testid="browser-webview"]');
    return pane?.executeJavaScript('document.readyState + document.querySelectorAll("h1").length').then((said) => said === 'complete1');
  }));
}

const errorOf = ({ page }) => page.evaluate(() => [...document.querySelectorAll('[data-testid="browser-send-error"]')].map((one) => one.textContent).join());
const pictureCount = ({ files }) => {
  const folder = path.join(files, 'captures');
  return fs.existsSync(folder) ? fs.readdirSync(folder).filter((name) => name.endsWith('.png')).length : 0;
};
async function send(opened) {
  const isFree = () => opened.page.evaluate(() => document.querySelector('[data-testid="browser-send"]')?.disabled === false);
  await until('Send to be free', isFree);
  await opened.press('[data-testid="browser-send"]');
  await until('Send to begin', async () => !await isFree() || pictureCount(opened) > 0 || await errorOf(opened));
  await until('Send to end', isFree, 40_000);
}
const typedInto = ({ api, session }, words) => until(`${words} in the terminal`, async () => {
  const text = await api('sessions.getScrollback', session.id);
  return text.includes(words) && text;
});

const failed = [];
/** One start of the program with one mock, and the checks in it. */
async function play(name, agent, work) {
  let opened;
  try {
    opened = await openTask(agent);
    await work(opened);
    console.log(`passed  ${name}`);
  } catch (error) {
    failed.push(name);
    console.log(`FAILED  ${name}: ${error.stack}${error.cause ? `\n  because ${error.cause.stack ?? error.cause}` : ''}`);
    if (opened) await keepPicture(opened.page, name.replaceAll(/\W+/g, '-'));
  } finally {
    opened?.close();
  }
}

const site = await startSite();
await play('the tools of an agent that runs, about a real page', 'mock-claude', async ({ board, session }) => {
  const pictures = fs.mkdtempSync(path.join(os.tmpdir(), 'agent-page-pictures-'));
  const kept = [];
  const client = await connectAsAgent(board, session.id);
  try {
    await askAboutPages({ client, origin: site.origin, board, pictures, kept });
  } finally {
    fs.writeFileSync(path.join(results, 'session-page-tools.json'), `${JSON.stringify(kept, null, 2)}\n`);
    await client.close();
  }
});

await play('Send gives the page and a drawing with its note to the agent', 'mock-claude', async (opened) => {
  const { page, press, placeOf } = opened;
  await openPane(opened, `${site.origin}/`);
  await send(opened);
  assert.equal(await errorOf(opened), '');
  assert.ok(pictureCount(opened) >= 1, 'there is a picture of the page');
  assert.match(await typedInto(opened, '<browser_context>'), /<url>/);

  await press('[data-testid="browser-inspect-toggle"]');
  const from = await placeOf('[data-testid="browser-overlay"]', 0.2, 0.4);
  await page.mouse('mouseMoved', from);
  await page.mouse('mousePressed', from);
  for (let step = 1; step <= 6; step += 1) await page.mouse('mouseMoved', { x: from.x + 20 * step, y: from.y + 10 * step });
  await page.mouse('mouseReleased', { x: from.x + 120, y: from.y + 60 });
  await press('[data-testid="annotation-note-1"]');
  await page.insertText('a note beside the drawing');
  await placeOf('[data-testid="annotation-items-1"]');
  await send(opened);
  assert.equal(await errorOf(opened), '');
  const text = await typedInto(opened, '<drawing strokes="1"');
  assert.ok(text.includes('<annotation n="1">'), 'it has its number');
  assert.ok(text.includes('a note beside the drawing'), 'it has its note');
});

await play('Send presses Enter again for an agent that swallowed the first', 'mock-claude-eats-first-cr', async (opened) => {
  await openPane(opened, `${site.origin}/`);
  await send(opened);
  assert.equal(await errorOf(opened), '');
  assert.ok(pictureCount(opened) >= 1);
  await typedInto(opened, 'MOCK_CLAUDE_CR_COUNT:2');
});

await play('Send says that the Enter did not submit', 'mock-claude-eats-all-cr', async (opened) => {
  await openPane(opened, `${site.origin}/`);
  await send(opened);
  assert.match(await errorOf(opened), /Paste landed but Enter did not submit/);
});

await play('Send names a question that is open in the terminal, and presses Enter once', 'mock-claude-bracketed-paste-off', async (opened) => {
  await openPane(opened, `${site.origin}/`);
  await send(opened);
  assert.match(await errorOf(opened), /Resolve it in the terminal/);
  assert.equal(fs.readFileSync(path.join(opened.files, 'bracketed-paste-off.cr-count.txt'), 'utf8').trim(), '1');
});

await site.close();
if (failed.length > 0) {
  console.log(`${failed.length} failed: ${failed.join('; ')}`);
  process.exitCode = 1;
}
