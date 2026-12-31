/**
 * Opens the windows that belong to a task, in the real program: the whole task, its changes, one changed file, and the
 * changes of a finished task. Each shows its task and not the board, does what a person does there, and closes. What a
 * window has is not in the main window too, and what is done in one shows in the other. Then the app starts in German,
 * and such a window opens in German too.
 *
 *   node scripts/port-chromium.mjs ready     (its browser, on Windows)
 *   cargo run -p kangentic-app -- screens
 *   cargo build -p kangentic-app
 *   node crates/app/drive/drive-task-windows.mjs [the program]
 *
 * It runs on a new home of its own, with a project of its own. No column starts an agent and none has an automation.
 * What the pages show is compared with the original by `tests/app/screens`. This shows that the core opens them. The windows go
 * behind the others and none takes the keyboard. Windows only, because it asks Windows whose window is in front.
 */
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { Hand } from '../../../scripts/port-trials/board-both/hand.mjs';
import { sleep } from '../../../scripts/port-bench/cdp.mjs';
import { removeFolder } from '../../../scripts/port-bench/folders.mjs';
import { buildEnvironment, describeProgram, homeFolders, startProgram, stopRunningProgram } from '../../../scripts/port-bench/programs.mjs';
import { firstProject } from '../../../scripts/port-bench/test-project.mjs';
import { bridgeScript } from '../../../scripts/port-spec/page-bridge.mjs';
import { readTable } from '../../../scripts/port-spec/table.mjs';

const checkout = fileURLToPath(new URL('../../..', import.meta.url));
const executable = path.resolve(process.argv[2] ?? path.join(checkout, 'target', 'debug', 'kangentic-app.exe'));
const home = fs.realpathSync.native(fs.mkdtempSync(path.join(os.tmpdir(), 'drive-task-windows-')));
const folders = homeFolders(home);
const environment = buildEnvironment(home);
const bridge = bridgeScript({ ...readTable(checkout), platform: process.platform }, { takes: {}, types: {} });
const say = (text) => console.log(text);

const DIALOG = '[data-testid="task-detail-dialog"]';
const FILE_ROW = '[data-testid="changes-file-row"][data-path="src/one.ts"]';
const FILE_ROWS = '[data-testid="changes-file-row"]';
/** `maxInstances` of a window with one file. */
const MOST_FILE_WINDOWS = 8;
const DIFF = '[data-testid="diff-editor-area"][data-diff-state="laid-out"]';

function git(at, ...words) {
  execFileSync('git', ['-C', at, '-c', 'user.name=drive', '-c', 'user.email=drive@example.invalid', '-c', 'commit.gpgsign=false', ...words], { env: environment, stdio: 'ignore' });
}

function makeHome() {
  const inside = ['Roaming', 'Local'].map((one) => path.join(folders.user, 'AppData', one));
  for (const folder of [path.join(folders.project, 'src'), folders.temporary, ...inside]) fs.mkdirSync(folder, { recursive: true });
  saveSettings({
    hasCompletedFirstRun: true, displayLanguage: 'en', hasAnsweredLanguageSuggestion: true, autoUpdate: false, stayAwake: false,
    stopLeftoverProcesses: false, notifications: { muted: true }, git: { worktreesEnabled: true, autoFetch: false },
    windowBounds: { x: 60, y: 60, width: 1400, height: 900 }, windowMaximized: false,
  });
  fs.writeFileSync(path.join(folders.project, 'src', 'one.ts'), 'export const one = 1;\n');
  git(folders.project, 'init', '-b', 'main');
  git(folders.project, 'config', 'core.autocrlf', 'false');
  git(folders.project, 'add', '.');
  git(folders.project, 'commit', '-m', 'start');
}

function saveSettings(change) {
  const saved = fs.existsSync(folders.settings) ? JSON.parse(fs.readFileSync(folders.settings, 'utf8')) : {};
  fs.writeFileSync(folders.settings, JSON.stringify({ ...saved, ...change }));
}

async function until(what, find, longest = 20_000) {
  const deadline = Date.now() + longest;
  while (Date.now() < deadline) {
    const found = await find();
    if (found) return found;
    await sleep(50);
  }
  throw new Error(`waited for ${what}`);
}

/** The program that runs now, with its pages. */
class App {
  static async start() {
    const running = await startProgram(describeProgram(`port:${executable}`), home, { logFile: path.join(home, 'program.log'), environment: firstProject() });
    const app = new App();
    app.running = running;
    app.page = running.page;
    app.port = new URL(running.page.socket.url).port;
    await app.giveBridge(app.page);
    running.sendToBack();
    app.known = new Set((await app.targets()).map(({ id }) => id));
    return app;
  }

  async targets() {
    const listed = await (await fetch(`http://127.0.0.1:${this.port}/json/list`)).json();
    return listed.filter(({ type }) => type === 'page');
  }

  /** The original's names for the messages. What the page copies stays away from the clipboard. */
  async giveBridge(page) {
    await page.evaluateWhenReady(() => !!window.__TAURI__?.core && document.readyState === 'complete');
    await page.send('Runtime.evaluate', { expression: bridge });
    await page.evaluate(() => { Object.defineProperty(navigator.clipboard, 'writeText', { value: async () => {}, configurable: true }); });
  }

  open(kind, params) {
    return this.page.evaluate(([what, how]) => window.electronAPI.popOut.open(what, how), [kind, params]);
  }

  openKeys() {
    return this.page.evaluate(() => window.electronAPI.popOut.listOpen());
  }

  /** The window that was not there before. One that is built ahead shows an empty frame until it is taken. */
  async newWindow(selector) {
    const target = await until(`a window with ${selector}`, async () => {
      for (const one of await this.targets()) {
        if (this.known.has(one.id)) continue;
        const page = await this.page.constructor.connect(one.webSocketDebuggerUrl).catch(() => null);
        const shows = await page?.evaluate((wanted) => !!document.querySelector(wanted), selector).catch(() => false);
        page?.close();
        if (shows) return one;
      }
      return null;
    });
    this.known.add(target.id);
    const page = await this.page.constructor.connect(target.webSocketDebuggerUrl);
    await this.giveBridge(page);
    this.running.sendToBack();
    assert.equal(await page.evaluate(() => document.querySelectorAll('[data-swimlane-name]').length), 0, 'it does not show the board');
    const { width, height } = await page.evaluate(() => ({ width: innerWidth, height: innerHeight }));
    assert.ok(width < 1300 && height < 900, `it does not fill the screen: ${width} by ${height}`);
    return { id: target.id, page, hand: new Hand(page) };
  }

  /** Loads the main page again, so that its board has what was made behind its back. */
  async reload() {
    await this.page.send('Page.reload');
    await sleep(1000);
    await this.giveBridge(this.page);
    await this.page.waitFor(() => document.querySelectorAll('[data-swimlane-name]').length === 7, undefined, { what: 'the board', timeoutMs: 30_000 });
  }

  gone(id) {
    return until('the window to go', async () => !(await this.targets()).some((one) => one.id === id));
  }

  async stop() {
    assert.equal(this.running.tookForeground(), false, 'no window took the keyboard');
    await this.running.stop({ keepCore: true });
    execFileSync(executable, ['stop'], { env: environment });
  }
}

/** Runs in the page: the project, with no column that starts an agent and no automation. */
async function openProject(at) {
  const api = window.electronAPI;
  const { id } = await api.projects.openByPath(at);
  for (const lane of await api.swimlanes.list()) {
    await api.swimlanes.update({ id: lane.id, auto_spawn: false }, id);
    await api.automations.replaceForColumn(lane.id, [], id);
  }
  return id;
}

/** Runs in the page: a task with a worktree of its own. */
async function makeTask(title) {
  const api = window.electronAPI;
  const lanes = Object.fromEntries((await api.swimlanes.list()).map((lane) => [lane.name, lane.id]));
  const task = await api.tasks.create({ title, description: 'What to do', swimlane_id: lanes.Planning, useWorktree: false });
  await api.tasks.switchBranch({ taskId: task.id, newBaseBranch: 'main', enableWorktree: true });
  return (await api.tasks.list()).find((one) => one.id === task.id);
}

/** Runs in the page. */
async function columnOf(id) {
  const api = window.electronAPI;
  const all = [...await api.tasks.list(), ...await api.tasks.listArchived()];
  const lane = all.find((one) => one.id === id)?.swimlane_id;
  return (await api.swimlanes.list()).find((one) => one.id === lane)?.name;
}

/** The whole text of the tab that begins with this word. A count can stand behind it. */
const tabThatSays = (page, word) => page.waitFor(
  (wanted) => [...document.querySelectorAll('[role="tab"]')].map((tab) => tab.innerText.replace(/\s+/g, ' ').trim()).find((name) => name.startsWith(wanted)),
  word, { what: `the tab ${word}` },
);

/** Runs in the page. */
async function moveTo([id, column, project]) {
  const api = window.electronAPI;
  const lane = (await api.swimlanes.list()).find((one) => one.name === column);
  await api.tasks.move({ taskId: id, targetSwimlaneId: lane.id, targetPosition: 0 }, project);
}

/** Runs in the page. */
const rename = ([id, title, project]) => window.electronAPI.tasks.update({ id, title }, project);

/** A card without a session opens on its form, which has no Changes button. Find opens the window of the task. */
async function openByFind(main, title) {
  await main.press('button', { text: 'Find' });
  await main.there('[data-testid="search-palette-input"]');
  await main.write(title);
  await main.page.waitFor((wanted) => document.querySelector('[data-testid="search-palette-result"]')?.innerText.includes(wanted), title, { what: `Find to show ${title}` });
  await main.press('[data-testid="search-palette-result"]');
  await main.there(DIALOG);
}

/** Two tasks of the board, one with a window of its changes and the other with one for each file. */
async function playTheBoard(projectId) {
  const gate = await app.page.evaluate(makeTask, 'Mend the gate');
  const fence = await app.page.evaluate(makeTask, 'Build the fence');
  change(gate.worktree_path);
  const names = Array.from({ length: MOST_FILE_WINDOWS + 1 }, (_, index) => `post-${index + 1}.txt`);
  for (const name of names) fs.writeFileSync(path.join(fence.worktree_path, name), `${name}\n`);
  await app.reload();
  const main = new Hand(app.page);
  const keysOf = async (task) => (await app.openKeys()).filter((key) => key.includes(task.id));
  const rowOf = (name) => `[data-testid="changes-file-row"][data-path="${name}"]`;

  await openByFind(main, gate.title);
  await main.press('[data-testid="changes-toggle"]');
  await main.there(FILE_ROW);
  await main.mouseWith('left', await main.place('[data-testid="pop-out-button-changes"]'), 2);
  const changes = await app.newWindow(FILE_ROW);
  await main.gone(FILE_ROWS);
  assert.deepEqual(await keysOf(gate), [`changes:${projectId}:${gate.id}`], 'a double click opened one window');
  say('the changes of a task moved to a window of their own, and are not in the main window too');

  await changes.hand.press('[data-testid="popout-close"]');
  await app.gone(changes.id);
  await until('no window of the changes', async () => (await keysOf(gate)).length === 0);
  await sleep(500);
  assert.equal(await main.has(FILE_ROWS), false, 'the changes stay closed in the main window');
  await main.press('[data-testid="changes-toggle"]');
  await main.there(FILE_ROW);
  say('that window closed, and one press on the button shows them in the main window again');

  await main.press('[data-testid="pop-out-button-changes"]');
  await app.newWindow(FILE_ROW);
  await main.gone(FILE_ROWS);
  await app.reload();
  await main.there(DIALOG);
  await sleep(500);
  assert.equal((await keysOf(gate)).length, 1, 'the window stays when the main page loads again');
  assert.equal(await main.has(FILE_ROWS), false, 'and the main page knows it');
  say('a main page that loads again knows the windows that are open');

  await app.open('task-detail', { taskId: gate.id, projectId, taskDisplayId: gate.display_id, taskTitle: gate.title });
  const whole = await app.newWindow(DIALOG);
  await whole.page.evaluate(rename, [gate.id, 'Paint the gate', projectId]);
  await main.inColumn('Paint the gate', 'Planning');
  await whole.page.evaluate(moveTo, [gate.id, 'Executing', projectId]);
  await main.inColumn('Paint the gate', 'Executing');
  // The other way round it does not, as in 0.74.0: a window of its own reads its task once.
  say('a title and a column changed in a window of its own show in the main window');

  await openByFind(main, fence.title);
  await main.press('[data-testid="changes-toggle"]');
  await main.there(rowOf(names[0]));
  const files = [];
  for (const name of names.slice(0, MOST_FILE_WINDOWS)) {
    const place = await main.place(rowOf(name));
    await main.mouseWith('left', place, 2);
    // The first is asked for twice, as by a hand that is too fast.
    if (files.length === 0) await main.mouseWith('left', place, 2);
    files.push(await app.newWindow(DIFF));
    assert.equal((await keysOf(fence)).length, files.length, `one window for ${name}`);
  }
  await main.mouseWith('left', await main.place(rowOf(names.at(-1))), 2);
  await app.page.waitFor(() => [...document.querySelectorAll('[data-testid="toast"]')].some((toast) => toast.innerText.includes('Window limit reached')),
    undefined, { what: 'the toast about too many windows' });
  assert.equal((await keysOf(fence)).length, MOST_FILE_WINDOWS);
  say(`${MOST_FILE_WINDOWS} files opened in windows of their own, and one more was refused with a toast`);

  fs.rmSync(path.join(fence.worktree_path, names[0]));
  await files[0].page.waitFor(() => document.body.innerText.includes('No changes for this file'), undefined, { what: 'the window to say that its change is gone' });
  say('the window of a file says when its change is gone');

  await app.page.evaluate(moveTo, [fence.id, 'To Do', projectId]);
  await until('the windows of the task to close', async () => (await keysOf(fence)).length === 0);
  for (const file of files) await app.gone(file.id);
  assert.equal((await keysOf(gate)).length, 2, 'the windows of the other task stay');
  say('a task that went back to To Do closed its windows, and no other');

  await app.page.evaluate(([id, project]) => window.electronAPI.tasks.delete(id, project), [gate.id, projectId]);
  await until('the windows of the deleted task to close', async () => (await app.openKeys()).length === 0);
  say('a task that was deleted closed its windows');
}

const change = (at) => fs.writeFileSync(path.join(at, 'src', 'one.ts'), 'export const one = 11;\n');

makeHome();
process.on('SIGINT', () => { stopRunningProgram().finally(() => process.exit(130)); });
let app = await App.start();
try {
  const projectId = await app.page.evaluate(openProject, folders.project);
  await app.reload();
  const task = await app.page.evaluate(makeTask, 'Paint the door');
  change(task.worktree_path);
  const params = { taskId: task.id, projectId };
  const label = { taskDisplayId: task.display_id, taskTitle: task.title };

  assert.equal(await app.open('task-detail', { ...params, ...label }), true);
  const whole = await app.newWindow(DIALOG);
  await whole.page.waitFor((title) => document.body.innerText.includes(title), task.title, { what: 'the title of the task' });
  assert.deepEqual(await app.openKeys(), [`task-detail:${projectId}:${task.id}`]);
  say('a task opened in a window of its own');

  await whole.hand.press('[data-testid="changes-toggle"]');
  await whole.hand.there(FILE_ROW);
  await whole.hand.mouseWith('left', await whole.hand.place(FILE_ROW), 2);
  const file = await app.newWindow(DIFF);
  await file.page.waitFor(() => document.body.innerText.includes('one.ts'), undefined, { what: 'the name of the file' });
  assert.equal((await app.openKeys()).filter((key) => key.startsWith('changes-file:')).length, 1);
  say('a double click there opened one file in a window');
  await file.hand.key('Escape');
  await app.gone(file.id);
  say('and Escape closed it');

  await app.open('changes', params);
  const changes = await app.newWindow(FILE_ROW);
  fs.writeFileSync(path.join(task.worktree_path, 'new.txt'), 'new\n');
  await changes.hand.there('[data-testid="changes-file-row"][data-path="new.txt"]', 20_000);
  say('the changes opened in a window, which follows the folder');
  await changes.hand.press('[data-testid="popout-close"]');
  await app.gone(changes.id);

  // The number of the task is copied by a click, and a toast says so in the window that was clicked.
  await whole.hand.press(`${DIALOG} button`, { text: `#${task.display_id}` });
  await whole.hand.there('[data-testid="toast"]');
  assert.equal(await app.page.evaluate(() => document.querySelectorAll('[data-testid="toast"]').length), 0, 'the main window shows no toast');
  say('a toast shows in the window that was clicked');

  await whole.page.evaluate(() => window.electronAPI.localArtifacts.openSettings());
  await app.page.waitFor(() => document.body.innerText.includes('Artifact versions'), undefined, { what: 'the settings of artifacts in the main window' });
  say('the settings of artifacts, asked for there, showed in the main window');

  git(task.worktree_path, 'add', 'src', 'new.txt');
  git(task.worktree_path, 'commit', '-m', 'Change one');
  await whole.hand.press(`${DIALOG} button[aria-label="Actions"], ${DIALOG} button[title="Actions"]`);
  await whole.hand.press('[role="menu"] button, [role="menuitem"]', { text: 'Archive' });
  await app.gone(whole.id);
  await until('the task in Done', async () => await app.page.evaluate(columnOf, task.id) === 'Done');
  assert.deepEqual(await app.openKeys(), []);
  say('Archive moved the task to Done and closed its window');

  await sleep(2000);
  await app.reload();
  const main = new Hand(app.page);
  await main.press(`[data-task-id="${task.id}"]`);
  await main.there('[data-testid="completed-task-view"]');
  await main.press('[data-testid="completed-task-view"] [role="tab"]', { text: await tabThatSays(app.page, 'Changes') });
  await main.there(FILE_ROW);
  await main.press('[data-testid="pop-out-button-changes"]');
  const finished = await app.newWindow(FILE_ROW);
  await main.there('[data-testid="completed-changes-popped-out"]');
  assert.equal(await main.has(FILE_ROWS), false, 'the tab does not show the files a second time');
  assert.equal(await finished.hand.has('[data-testid="changes-scope-select"]'), false, 'a finished task has no scope to pick');
  const filesOf = () => [...document.querySelectorAll('[data-testid="changes-file-row"]')].map((row) => row.dataset.path);
  await finished.page.waitFor(() => document.querySelectorAll('[data-testid="changes-file-row"]').length >= 2, undefined, { what: 'the files of its commit' });
  const files = await finished.page.evaluate(filesOf);
  assert.deepEqual(files.sort(), ['new.txt', 'src/one.ts'], 'the files of its commit');
  await finished.hand.press('[data-testid="popout-close"]');
  await app.gone(finished.id);
  await main.there(FILE_ROW);
  assert.equal(await main.has('[data-testid="completed-changes-popped-out"]'), false, 'the tab points to no window that is gone');
  say('the changes of a finished task opened in a window, to which its tab points until it closes');

  await playTheBoard(projectId);
  await app.stop();

  saveSettings({ displayLanguage: 'de' });
  app = await App.start();
  await app.page.waitFor(() => document.documentElement.lang === 'de', undefined, { what: 'the German page' });
  await app.open('task-detail', { ...params, ...label });
  const german = await app.newWindow('[data-testid="completed-task-view"]');
  assert.equal(await german.page.evaluate(() => document.documentElement.lang), 'de');
  await german.page.waitFor(() => document.body.innerText.includes('Beschreibung'), undefined, { what: 'its German words' });
  say('a window opened in German');
  await app.stop();
} catch (error) {
  const shown = await app.page.evaluate(() => document.body.innerText).catch(() => 'nothing any more');
  say(`the main window shows: ${shown.replace(/\s+/g, ' ').slice(-600)}`);
  const { data } = await app.page.send('Page.captureScreenshot', { format: 'png' }).catch(() => ({ data: '' }));
  fs.writeFileSync(path.join(home, 'failed.png'), Buffer.from(data, 'base64'));
  await stopRunningProgram();
  execFileSync(executable, ['stop'], { env: environment });
  say(`home: ${home}`);
  throw error;
}
removeFolder(home);
say('all of it worked');
process.exit(0);
