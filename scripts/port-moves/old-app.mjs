/**
 * An installed app of Electron, `OLD_VERSION`, with what a person has in it, for the trials of an update to the Rust app: two tasks, one of them paused, a
 * changed setting, a board sign-in and a paired phone. `scripts/port-box/move.mjs` plays it on Linux, `windows.mjs` on Windows and
 * `mac.mjs` on a Mac, without the last two.
 *
 * The phone keeps its keys in the script, as a real one keeps them to itself. So one script lives from the pairing to the end.
 */
import assert from 'node:assert/strict';
import { execFile, execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import { until } from '../port-bench/app-window.mjs';
import { attachToPage } from '../port-bench/cdp.mjs';
import { OLD_VERSION } from '../port-old-app.mjs';
import { makeReleaseFiles } from '../port-release-files.mjs';
import { makePhone } from '../port-tools/relay.mjs';
import { listen, makeFeed } from './feed.mjs';

export const WAITS = 'Add a search box';
export const PAUSED = 'Mend the login';
const TOKEN = 'token-of-the-trial';
const PHONE = 'Phone of the trial';
const PHONE_FILES = ['mobile-bridge-identity.json', 'mobile-bridge-roster.json'];
const SIGN_IN = 'gitlab-credentials.json';
export const LONGEST_UPDATE_MS = 300_000;
const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');

export const projectIn = (data) => path.join(data, 'test-projects', 'web-shop');
export const phoneFiles = (data) => PHONE_FILES.map((name) => fs.readFileSync(path.join(data, name)));

/** A GitLab that knows one token. */
export async function startGitLab() {
  const answers = {
    '/api/v4/version': { version: '17.0.0' },
    '/api/v4/user': { id: 1, username: 'dev', name: 'Dev' },
    '/api/v4/personal_access_tokens/self': { id: 1, scopes: ['api'] },
  };
  const server = http.createServer((request, response) => {
    const { pathname } = new URL(request.url, 'http://localhost');
    const isKnown = pathname === '/api/v4/version' || request.headers.authorization === `Bearer ${TOKEN}`;
    const answer = answers[pathname];
    response.writeHead(!isKnown ? 401 : answer ? 200 : 404, { 'content-type': 'application/json' });
    response.end(JSON.stringify(isKnown ? answer ?? { message: '404 Not Found' } : { message: '401 Unauthorized' }));
  });
  const url = `http://127.0.0.1:${await listen(server, 0)}`;
  // The app asks for the sign-in that a link of a project needs.
  return { url, project: `${url}/dev/web-shop`, close: () => server.close() };
}

/** Makes the project, the settings, and a feed that has nothing newer. The agent is the mock of the specs. */
export function makeFolders({ data, feed }) {
  const project = projectIn(data);
  fs.mkdirSync(project, { recursive: true });
  const git = (...words) => execFileSync('git', ['-C', project, '-c', 'user.name=Test', '-c', 'user.email=test@example.com', ...words]);
  git('init', '--quiet', '--initial-branch=main');
  git('commit', '--quiet', '--allow-empty', '-m', 'start');
  const mock = path.join(ROOT, 'tests', 'fixtures', process.platform === 'win32' ? 'mock-claude.cmd' : 'mock-claude.js');
  fs.writeFileSync(path.join(data, 'config.json'), JSON.stringify({
    hasCompletedFirstRun: true, displayLanguage: 'en', hasAnsweredLanguageSuggestion: true, lastWhatsNewShownVersion: OLD_VERSION,
    autoUpdate: true, stayAwake: false, agent: { cliPaths: { claude: mock } }, git: { worktreesEnabled: false, autoFetch: false },
  }));
  makeFeed(feed, OLD_VERSION);
}

/** Starts it with its page on `port`. `ended` gives how it ended. */
export async function openOldApp({ program, data, env, log, port }) {
  const output = fs.openSync(log, 'a');
  const app = spawn(program, [`--remote-debugging-port=${port}`, `--user-data-dir=${data}`], { env, stdio: ['ignore', output, output] });
  const ended = new Promise((resolve) => { app.once('exit', (code, signal) => resolve(code ?? signal)); });
  const isAlive = () => app.exitCode === null && app.signalCode === null;
  const kill = () => { if (isAlive()) app.kill('SIGKILL'); };
  try {
    const page = await attachToPage(port, { timeoutMs: 60_000, isAlive });
    await page.evaluateWhenReady(() => typeof window.electronAPI?.projects?.list === 'function' && window.electronAPI.projects.list().then(Array.isArray));
    return { page, ended, kill };
  } catch (error) {
    kill();
    throw error;
  }
}

/** What a person had in the old app. */
const fill = async ([folder, waits, paused, site, token, relay]) => {
  const api = window.electronAPI;
  const project = await api.projects.openByPath(folder);
  const lanes = await api.swimlanes.list(project.id);
  const lane = (name) => lanes.find((one) => one.name === name).id;
  const make = (title) => api.tasks.create({ title, description: `About: ${title}`, swimlane_id: lane('To Do') }, project.id);
  await make(waits);
  const task = await make(paused);
  await api.tasks.move({ taskId: task.id, targetSwimlaneId: lane('Planning') }, project.id);
  const connected = site ? await api.backlog.gitlab.connectToken({ site, token }) : null;
  await api.config.set({ showTaskPriority: false, ...(relay ? { mobileBridge: { enabled: true, relayMode: 'custom', relayUrl: relay } } : {}) });
  const heard = { sas: [], confirmed: [] };
  window.moveHeard = heard;
  api.mobile.onPairingSas((payload) => heard.sas.push(payload));
  api.mobile.onPairingConfirmed((payload) => heard.confirmed.push(payload));
  return { project: project.id, task: task.id, connected };
};

async function pause(page, { project, task }) {
  const statusOf = () => page.evaluate((id) => window.electronAPI.sessions.list().then((all) => all.find(({ taskId }) => taskId === id)?.status), task);
  await until('the agent to run', async () => await statusOf() === 'running', 60_000);
  await page.evaluate(([id, of]) => window.electronAPI.sessions.suspend(id, of), [task, project]);
  await until('the agent to be paused', async () => await statusOf() === 'suspended', 60_000);
}

async function pair(page, protocol) {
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
  return phone;
}

/** Fills it with the tasks, the setting and, when there is a GitLab, the sign-in. Gives what has to be there after the update. */
export async function fillTasks(page, { data, gitLab, relay }) {
  const made = await page.evaluate(fill, [projectIn(data), WAITS, PAUSED, gitLab?.url ?? null, TOKEN, relay?.url ?? null]);
  if (gitLab) assert.equal(made.connected.ok, true, `GitLab: ${JSON.stringify(made.connected)}`);
  await pause(page, made);
  const session = await page.evaluate(() => window.electronAPI.sessions.list().then(([one]) => one.id));
  return { ...made, session };
}

/** All of that, and a phone. */
export async function fillOldApp(page, { data, gitLab, relay, protocol }) {
  const made = await fillTasks(page, { data, gitLab, relay });
  const phone = await pair(page, protocol);
  const account = await page.evaluate((link) => window.electronAPI.backlog.gitlab.authStatus(link), gitLab.project);
  assert.equal(account.connected, true, JSON.stringify(account));
  return { ...made, phone, account, phoneFiles: phoneFiles(data) };
}

const statusOf = (page) => page.evaluate(() => window.electronAPI.updater.getStatus());
const check = (page) => page.evaluate(() => window.electronAPI.updater.checkForUpdate('manual').then(() => true));

/** The feed has nothing newer first, and then the packages in `from`. The old app begins to load them. */
export async function offerUpdate(page, { from, feed }) {
  await check(page);
  await until('the old app to be the newest', async () => (await statusOf(page)).phase === 'up-to-date', 60_000);
  makeReleaseFiles({ from, to: feed, notes: 'The Rust app.' });
  await check(page);
}

/** Waits until the old app can install the version that its feed has. */
export async function updateIsReady(page, version) {
  try {
    await until('the update to be loaded', async () => (await statusOf(page)).phase === 'ready', LONGEST_UPDATE_MS);
  } catch (error) {
    throw new Error(`${error.message}: ${JSON.stringify(await statusOf(page))}`);
  }
  assert.equal((await statusOf(page)).version, version);
}

/** Lets the old app find the packages in `from` as a newer version, and waits until it can install it. */
export async function loadUpdate(page, { from, feed, version }) {
  await offerUpdate(page, { from, feed });
  await updateIsReady(page, version);
}

/** Has the old app end and install what it loaded, as Restart to update does it. */
export async function installUpdate({ page, ended }) {
  // It ends within this call.
  page.evaluate(() => { window.electronAPI.updater.installUpdate(); }).catch(() => {});
  return Promise.race([ended, until('the old app to end', () => false, LONGEST_UPDATE_MS)]);
}

/**
 * Lets the phone connect to the keys that lie in the data folder now, and opens the sign-in beside them. The installed app opens no
 * link in a trial, so `opener` does it, the example `phone_after_update` of `kangentic-mobile-bridge`.
 */
export async function phoneConnects({ opener, product, data, relay, phone, env }) {
  const opening = promisify(execFile)(opener, [product, data, relay.url, SIGN_IN], { env, encoding: 'utf8', timeout: LONGEST_UPDATE_MS });
  const [{ stdout }] = await Promise.all([opening, phone.connect(relay.url)]);
  phone.leave();
  assert.match(stdout, new RegExp(`^established ${phone.id}$`, 'm'), 'the phone');
  assert.ok(stdout.includes(TOKEN), 'the sign-in');
}
