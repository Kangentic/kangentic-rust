/**
 * One short walk through the program that people get, as a person takes it: start it, open a project, create a task, move
 * it, look at its agent's terminal, open a page in its Browser pane, change a setting, close the window and open it again
 * over the agent that went on, quit, start again, and find all of it as it was.
 *
 *   cargo run -p kangentic-app -- package
 *   node crates/app/drive/drive-installed.mjs <the program> [a folder for pictures] [--with-agent]
 *
 * It runs on a new data folder of its own, with a project inside its test folder. An agent starts in the test container
 * only, so the last word is for `node scripts/port-box.mjs window installed`, and the agent is the mock of the specs.
 * Everywhere else the task moves without one, and the script says that it left the terminal and the Browser pane out: a task
 * offers its pane only while its agent runs. `drive-panes.mjs` opens panes without one.
 */
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { environmentOf, KEYS, openWindow, stopAtTheEnd, until } from '../../../scripts/port-bench/app-window.mjs';
import { removeFolder } from '../../../scripts/port-bench/folders.mjs';
import { testProjectName } from '../../../scripts/port-bench/test-project.mjs';
import { isTestBox } from '../../../scripts/port-spec/box.mjs';

const words = process.argv.slice(2);
const withAgent = words.includes('--with-agent');
if (withAgent && !isTestBox()) throw new Error('An agent starts in the test container only: node scripts/port-box.mjs window installed');
const [given, picturesGiven] = words.filter((word) => !word.startsWith('--'));
if (!given) throw new Error('drive-installed: name the program');
const program = path.resolve(given);
const home = fs.mkdtempSync(path.join(os.tmpdir(), 'drive-installed-'));
const pictures = path.resolve(picturesGiven ?? home);
const data = path.join(home, 'data');
const projectName = testProjectName('web-shop');
const project = path.join(data, 'test-projects', projectName);
const env = environmentOf(data);
const TITLE = 'Add a search box';
const say = (text) => console.log(text);
let passed = false;
let app = null;

fs.mkdirSync(pictures, { recursive: true });
fs.mkdirSync(project, { recursive: true });
const git = (...gitWords) => execFileSync('git', ['-C', project, '-c', 'user.name=Test', '-c', 'user.email=test@example.com', ...gitWords]);
git('init', '--quiet', '--initial-branch=main');
git('commit', '--quiet', '--allow-empty', '-m', 'start');
if (withAgent) {
  const mock = fileURLToPath(new URL('../../../tests/fixtures/mock-claude.js', import.meta.url));
  fs.chmodSync(mock, 0o755);
  fs.writeFileSync(path.join(data, 'config.json'), JSON.stringify({ agent: { cliPaths: { claude: mock } } }));
}

const site = http.createServer((request, response) => {
  response.setHeader('content-type', 'text/html');
  response.end(`<title>Shop</title><body style="background:#1a7f37"><h1>${request.url}</h1>`);
});
await new Promise((resolve) => { site.listen(0, '127.0.0.1', resolve); });
const address = `http://127.0.0.1:${site.address().port}/shop`;

const open = async () => { app = await openWindow({ program, env }); };
const close = async () => {
  await app.close();
  app = null;
};
const stopCore = () => execFileSync(program, ['stop'], { env, encoding: 'utf8' }).trim();

const isProjectOpen = () => app.page.waitFor(
  (name) => document.querySelector('[data-testid^="project-row-"][data-active="true"]')?.innerText.includes(name),
  projectName, { what: 'the project to be open' },
);

const PRIORITY = '[data-testid="setting-row-showTaskPriority"]';
const prioritySwitch = () => app.page.evaluate((wanted) => document.querySelector(wanted)?.getAttribute('aria-checked'), PRIORITY);
async function openTaskSettings() {
  await app.press('[data-testid="settings-button"]');
  await app.pressNamed('[data-testid="settings-tab-list"]', 'Task');
  await app.there(PRIORITY);
}
async function closeSettings() {
  await app.page.press(KEYS.Escape);
  await app.gone(PRIORITY);
}

const WINDOW = '[data-testid="task-detail-dialog"]';
const PANE = '[data-testid="browser-pane"] [data-testid="browser-webview"]';
const paneShows = () => until('the page in the pane', async () => await app.page.evaluate(
  ({ pane, script }) => document.querySelector(pane)?.executeJavaScript(script), { pane: PANE, script: 'document.querySelector("h1")?.textContent' },
) === '/shop', 30_000);

/** The session of the task, once its agent has said that it runs. */
const agentRuns = (taskId) => until('the agent of the task', async () => {
  const session = (await app.ask('session:list')).find((one) => one.taskId === taskId && one.status === 'running');
  return session && JSON.stringify(await app.ask('session:getScrollback', { sessionId: session.id })).includes('MOCK_CLAUDE_') && session;
}, 40_000);

try {
  await open();
  say('started');

  // The folder of a project is picked in a dialog of the system. This is what the page asks once it is picked. The page did not
  // ask here, so it knows nothing of it until it opens again.
  await app.ask('project:openByPath', { path: project });
  await close();
  await open();
  await isProjectOpen();
  await app.page.waitFor(() => document.querySelectorAll('[data-swimlane-name]').length === 7 && !document.querySelector('[data-task-id]'), undefined, { what: 'its empty board' });
  say('opened a project');

  await app.beginTask(TITLE);
  const task = await app.createTask(TITLE);
  await app.dragTo(task, 'Planning');
  say('created a task and moved it to Planning');
  if (withAgent) await agentRuns(task);
  await app.press(`[data-task-id="${task}"]`);
  await app.there(withAgent ? `${WINDOW} .xterm` : WINDOW);
  await app.picture(path.join(pictures, 'task.png'));
  say(withAgent ? 'its agent runs, and its window shows the terminal' : 'left out: the terminal and the Browser pane. No agent may start here');

  if (withAgent) {
    await app.press('[data-testid="browser-toggle"]');
    await app.press('[data-testid="browser-empty-state-input"]');
    await app.write(address);
    await app.page.press(KEYS.Enter);
    await paneShows();
    await app.picture(path.join(pictures, 'pane.png'));
    say('opened a page in its Browser pane');
  }

  await openTaskSettings();
  assert.equal(await prioritySwitch(), 'true');
  await app.press(PRIORITY);
  await until('the switch to be off', async () => await prioritySwitch() === 'false');
  await closeSettings();
  say('changed a setting');

  if (withAgent) {
    const before = await agentRuns(task);
    await close();
    assert.doesNotThrow(() => process.kill(before.pid, 0), 'the agent goes on without a window');
    await open();
    await isProjectOpen();
    const after = await agentRuns(task);
    assert.deepEqual([after.id, after.pid], [before.id, before.pid], 'the same agent');
    say('closed the window, and the agent went on until it was opened again');
  }

  await close();
  say(stopCore());
  assert.equal(JSON.parse(fs.readFileSync(path.join(data, 'config.json'), 'utf8')).showTaskPriority, false, 'the setting is on the disk');

  await open();
  await isProjectOpen();
  assert.equal(await app.cardOf(TITLE), task, 'the same task');
  assert.equal(await app.columnOf(task), 'Planning');
  await openTaskSettings();
  assert.equal(await prioritySwitch(), 'false', 'the setting');
  await closeSettings();
  if (withAgent) await agentRuns(task);
  if (await app.page.evaluate((wanted) => !document.querySelector(wanted), WINDOW)) await app.press(`[data-task-id="${task}"]`);
  await app.there(WINDOW);
  if (withAgent) {
    if (await app.page.evaluate((wanted) => !document.querySelector(wanted), PANE)) await app.press('[data-testid="browser-toggle"]');
    await paneShows();
  }
  await app.picture(path.join(pictures, 'again.png'));

  if (withAgent) {
    const last = await agentRuns(task);
    await close();
    // The program that its terminal runs in. This is the test container, and the agent is the mock.
    process.kill(last.pid, 'SIGKILL');
    await until('the agent to be gone', async () => { try { process.kill(last.pid, 0); return false; } catch { return true; } });
    await open();
    await isProjectOpen();
    const now = (await app.ask('session:list')).find((one) => one.id === last.id);
    assert.ok(now, 'the reopened board still has the session');
    assert.notEqual(now.status, 'running', 'the reopened board knows that the agent has ended');
    say('an agent ended while no window was open, and the board did not show it as running');
  }

  await close();
  say(`quit, started again, and found the project, the task${withAgent ? ', the setting, the agent and the page' : ' and the setting'}`);
  passed = true;
} catch (error) {
  if (app) await app.picture(path.join(pictures, 'failed.png')).catch(() => {});
  throw error;
} finally {
  app?.kill();
  site.close();
  say(stopAtTheEnd(program, env));
  // The core runs from a copy of the program, of some 200 MB. The rest is of use only after a failure.
  try { removeFolder(passed ? home : path.join(data, 'core')); } catch (error) { say(`a part of ${home} stays: ${error.message}`); }
  if (!passed) say(`data: ${data}, pictures: ${pictures}`);
}
