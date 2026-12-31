/**
 * An installed 0.74.0 that updates itself to the Rust app, as it does at a person: it finds the newer version, loads it, asks for
 * the password, and is started again by itself. What the person had is there afterwards.
 *
 *   node scripts/port-box/move.mjs <the program of 0.74.0> <the version it gets>
 *
 * `install.sh move` starts it, for `node scripts/port-box.mjs moves`, and looks at the packages before and after. The old app is the
 * one of `scripts/port-old-app.mjs`. It asks `FEED_PORT` of this computer for updates, and the files there have the names of a release.
 *
 * No agent of the Rust app starts here, so what was paused is compared and not taken up again. The link to a phone is off here as
 * well: its two files have to be the same ones.
 */
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { AppWindow, environmentOf, until } from '../port-bench/app-window.mjs';
import { attachToPage, freePort, PORT_PAGE } from '../port-bench/cdp.mjs';
import { processesOf } from '../port-bench/linux-window.mjs';
import { isInstallBox } from '../port-spec/box.mjs';
import { FEED_PORT } from '../port-old-app.mjs';
import { feedText, makeReleaseFiles } from '../port-release-files.mjs';
import { makePhone, startRelay } from '../port-tools/relay.mjs';
import { openKeyring } from './keyring.mjs';

const OLD_VERSION = '0.74.0';
const TOKEN = 'token-of-the-trial';
const WAITS = 'Add a search box';
const PAUSED = 'Mend the login';
const PHONE = 'Phone of the trial';
const PHONE_FILES = ['mobile-bridge-identity.json', 'mobile-bridge-roster.json'];
/** What the packages lie in. */
const PACKAGES = '/box/in';
const LONGEST_UPDATE_MS = 300_000;

if (!isInstallBox()) throw new Error('This installs a package, so it runs in its container only: node scripts/port-box.mjs moves');
const [program, version] = process.argv.slice(2);
const checkout = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const home = fs.mkdtempSync(path.join(os.tmpdir(), 'move-'));
const data = path.join(home, 'data');
const project = path.join(data, 'test-projects', 'web-shop');
const feed = path.join(home, 'feed');
const log = path.join(home, 'old-app.txt');
const say = (text) => console.log(text);

const listen = (server, port) => new Promise((resolve, reject) => {
  server.once('error', reject);
  server.listen(port, '127.0.0.1', () => resolve(server.address().port));
});

/** The files of a release, as their server gives them out. `asked` has each path. */
async function startFeed() {
  const asked = [];
  const server = http.createServer((request, response) => {
    const name = path.basename(new URL(request.url, 'http://localhost').pathname);
    const file = path.join(feed, name);
    const isThere = name !== '' && fs.existsSync(file);
    asked.push(`${isThere ? 200 : 404} ${name}`);
    if (!isThere) return response.writeHead(404).end();
    response.writeHead(200, { 'content-length': fs.statSync(file).size });
    return fs.createReadStream(file).pipe(response);
  });
  await listen(server, FEED_PORT);
  return { asked, close: () => server.close() };
}

/** A GitLab that knows one token. `tokens` has what each question came with. */
async function startGitLab() {
  const tokens = [];
  const answers = {
    '/api/v4/version': { version: '17.0.0' },
    '/api/v4/user': { id: 1, username: 'dev', name: 'Dev' },
    '/api/v4/personal_access_tokens/self': { id: 1, scopes: ['api'] },
  };
  const server = http.createServer((request, response) => {
    const { pathname } = new URL(request.url, 'http://localhost');
    tokens.push(request.headers.authorization ?? null);
    const isKnown = pathname === '/api/v4/version' || request.headers.authorization === `Bearer ${TOKEN}`;
    const answer = answers[pathname];
    response.writeHead(!isKnown ? 401 : answer ? 200 : 404, { 'content-type': 'application/json' });
    response.end(JSON.stringify(isKnown ? answer ?? { message: '404 Not Found' } : { message: '401 Unauthorized' }));
  });
  return { url: `http://127.0.0.1:${await listen(server, 0)}`, tokens, close: () => server.close() };
}

function fillFolders() {
  fs.mkdirSync(project, { recursive: true });
  fs.mkdirSync(feed);
  const git = (...words) => execFileSync('git', ['-C', project, '-c', 'user.name=Test', '-c', 'user.email=test@example.com', ...words]);
  git('init', '--quiet', '--initial-branch=main');
  git('commit', '--quiet', '--allow-empty', '-m', 'start');
  const mock = path.join(checkout, 'tests', 'fixtures', 'mock-claude.js');
  fs.writeFileSync(path.join(data, 'config.json'), JSON.stringify({
    hasCompletedFirstRun: true, displayLanguage: 'en', hasAnsweredLanguageSuggestion: true, lastWhatsNewShownVersion: OLD_VERSION,
    autoUpdate: true, stayAwake: false, agent: { cliPaths: { claude: mock } }, git: { worktreesEnabled: false, autoFetch: false },
  }));
  const nothing = { name: 'nothing', sha512: '', size: 0 };
  fs.writeFileSync(path.join(feed, 'latest-linux.yml'), feedText({ version: OLD_VERSION, files: [nothing], date: '2026-01-02T03:04:05.000Z' }));
}

/** What a person had in 0.74.0. */
const fill = async ([folder, waits, paused, site, token, relay]) => {
  const api = window.electronAPI;
  const project = await api.projects.openByPath(folder);
  const lanes = await api.swimlanes.list(project.id);
  const lane = (name) => lanes.find((one) => one.name === name).id;
  const make = (title) => api.tasks.create({ title, description: `About: ${title}`, swimlane_id: lane('To Do') }, project.id);
  await make(waits);
  const task = await make(paused);
  await api.tasks.move({ taskId: task.id, targetSwimlaneId: lane('Planning') }, project.id);
  const connected = await api.boards.gitlab.connectToken({ site, token });
  await api.config.set({ showTaskPriority: false, mobileBridge: { enabled: true, relayMode: 'custom', relayUrl: relay } });
  const heard = { sas: [], confirmed: [] };
  window.moveHeard = heard;
  api.mobile.onPairingSas((payload) => heard.sas.push(payload));
  api.mobile.onPairingConfirmed((payload) => heard.confirmed.push(payload));
  return { project: project.id, task: task.id, connected };
};

async function pause(page, { project: projectId, task }) {
  const statusOf = () => page.evaluate((id) => window.electronAPI.sessions.list().then((all) => all.find(({ taskId }) => taskId === id)?.status), task);
  await until('the agent to run', async () => await statusOf() === 'running', 60_000);
  await page.evaluate(([id, of]) => window.electronAPI.sessions.suspend(id, of), [task, projectId]);
  await until('the agent to be paused', async () => await statusOf() === 'suspended', 60_000);
}

async function pair(page) {
  const protocol = await import(pathToFileURL(path.join(checkout, 'protocol.mjs')).href);
  const phone = makePhone(protocol, PHONE);
  const heard = () => page.evaluate(() => window.moveHeard);
  await until('the link of the phone', () => page.evaluate(() => window.electronAPI.mobile.getStatus().then(({ enabled }) => enabled)));
  const { qrUri } = await page.evaluate(() => window.electronAPI.mobile.startPairing());
  const pairing = await phone.pair(qrUri);
  const { sas: [sas] } = await until('the digits', async () => { const all = await heard(); return all.sas.length > 0 && all; });
  assert.equal(sas.digits, pairing.digits);
  pairing.confirm();
  await until('the phone to be paired', async () => (await heard()).confirmed.length > 0);
  pairing.leave();
}

/** Asks for the update until it is there to be installed. */
async function loadUpdate(page) {
  const status = () => page.evaluate(() => window.electronAPI.updater.getStatus());
  const check = () => page.evaluate(() => window.electronAPI.updater.checkForUpdate('manual').then(() => true));
  await check();
  await until('the old app to be the newest', async () => (await status()).phase === 'up-to-date', 60_000);
  makeReleaseFiles({ from: PACKAGES, to: feed, notes: 'The Rust app.' });
  await check();
  try {
    await until('the update to be loaded', async () => (await status()).phase === 'ready', LONGEST_UPDATE_MS);
  } catch (error) {
    throw new Error(`${error.message}: ${JSON.stringify(await status())}`);
  }
  assert.equal((await status()).version, version);
}

const bytesOf = (name) => fs.readFileSync(path.join(data, name));

/** The end of each log, for the reader of a failure. */
function tellLogs() {
  const logs = fs.readdirSync(home, { recursive: true }).filter((name) => /\.(?:log|txt)$/.test(name) || name.includes('/logs/'));
  for (const name of logs) {
    const file = path.join(home, name);
    if (fs.statSync(file).isFile()) say(`--- ${name}\n${fs.readFileSync(file, 'utf8').split('\n').slice(-80).join('\n')}`);
  }
}

fillFolders();
const [updates, gitLab, relay] = [await startFeed(), await startGitLab(), await startRelay()];
const keyring = await openKeyring('inherit');
const [oldPort, newPort] = [await freePort(), await freePort()];
const env = { ...environmentOf(data), KANGENTIC_BOX_DEBUGGING_PORT: String(newPort) };
let old;
let picture;
let passed = false;
try {
  const output = fs.openSync(log, 'a');
  old = spawn(program, [`--remote-debugging-port=${oldPort}`, `--user-data-dir=${data}`], { env, stdio: ['ignore', output, output] });
  const ended = new Promise((resolve) => { old.once('exit', (code, signal) => resolve(code ?? signal)); });
  const page = await attachToPage(oldPort, { timeoutMs: 60_000, isAlive: () => old.exitCode === null && old.signalCode === null });
  await page.evaluateWhenReady(() => typeof window.electronAPI?.projects?.list === 'function' && window.electronAPI.projects.list().then(Array.isArray));
  say('0.74.0 is open');

  const made = await page.evaluate(fill, [project, WAITS, PAUSED, gitLab.url, TOKEN, relay.url]);
  assert.equal(made.connected.ok, true, `GitLab: ${JSON.stringify(made.connected)}`);
  await pause(page, made);
  await pair(page);
  const session = await page.evaluate(() => window.electronAPI.sessions.list().then(([one]) => one.id));
  const account = await page.evaluate((site) => window.electronAPI.boards.gitlab.authStatus(site), gitLab.url);
  assert.equal(account.connected, true);
  const phoneFiles = PHONE_FILES.map(bytesOf);
  say('it has two tasks, one of them paused, a sign-in and a phone');

  await loadUpdate(page);
  say(`it loaded ${version}, and asked for: ${updates.asked.join(', ')}`);
  // It ends within this call.
  page.evaluate(() => { window.electronAPI.updater.installUpdate(); }).catch(() => {});
  const code = await Promise.race([ended, until('0.74.0 to end', () => false, LONGEST_UPDATE_MS)]);
  say(`0.74.0 ended with ${code}`);

  const isNew = ({ type, url }) => type === 'page' && url.startsWith(PORT_PAGE);
  const newPage = await attachToPage(newPort, { timeoutMs: 120_000, everyMs: 100, isAlive: () => true, choose: (targets) => targets.find(isNew) ?? null });
  const executable = fs.realpathSync(program);
  const isWindow = (words) => words.length === 0 || words[0].startsWith('--');
  const windows = () => processesOf(executable, isWindow);
  assert.equal(windows().length, 1, 'one window');
  const app = new AppWindow({ page: newPage });
  picture = () => app.picture(path.join(home, 'failed.png'));
  await app.boardIsThere();
  assert.equal(await app.ask('app:getVersion'), version);
  assert.deepEqual((await app.ask('project:list')).map(({ id }) => id).includes(made.project), true, 'the project');
  assert.equal(await app.cardOf(PAUSED), made.task, 'the task that was paused');
  assert.equal(await app.columnOf(made.task), 'Planning');
  await app.cardOf(WAITS);
  const sessions = await app.ask('session:list');
  assert.deepEqual(sessions.map(({ id, taskId, status }) => ({ id, taskId, status })), [{ id: session, taskId: made.task, status: 'suspended' }]);
  assert.equal((await app.ask('config:getGlobal')).showTaskPriority, false, 'the setting');
  assert.deepEqual(await app.ask('boards:gitlab:authStatus', { target: gitLab.url }), account, 'the sign-in');
  assert.deepEqual(PHONE_FILES.map(bytesOf), phoneFiles, 'the files of the phone');
  say('the Rust app opened by itself, and has the project, both tasks, the pause, the setting, the sign-in and the phone');

  await newPage.evaluate(() => { setTimeout(() => window.__TAURI__.core.invoke('window_close'), 0); });
  await until('the window to close', () => windows().length === 0);
  newPage.close();
  say(execFileSync(executable, ['stop'], { env, encoding: 'utf8', timeout: 30_000 }).trim());
  const left = fs.readdirSync('/proc').filter((name) => /^\d+$/.test(name)).filter((pid) => {
    try { return fs.readlinkSync(`/proc/${pid}/exe`).startsWith(path.dirname(program)); } catch { return false; }
  });
  assert.deepEqual(left, [], 'nothing of 0.74.0 runs');
  passed = true;
} catch (error) {
  await picture?.().catch(() => {});
  say(`the feed was asked for: ${updates.asked.join(', ')}`);
  tellLogs();
  throw error;
} finally {
  if (old && old.exitCode === null && old.signalCode === null) old.kill('SIGKILL');
  keyring.kill();
  for (const server of [updates, gitLab]) server.close();
  await relay.close();
  if (passed) fs.rmSync(home, { recursive: true, force: true });
}
// What a failed step left behind keeps nobody here.
process.exit();
