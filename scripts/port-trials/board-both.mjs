/**
 * Does the same steps in the real window of the original and in the port's, each on a copy of one seeded home, and names
 * what differs after each: what the page shows, every row of both databases, the project's files, its branches.
 *
 *   npm run build
 *   cargo run -p kangentic-app -- screens
 *   cargo build -p kangentic-app
 *   node scripts/port-trials/board-both.mjs target/debug/kangentic-app.exe [--only <group,group>] [--app original|port] [--work <folder>]
 *
 *   node scripts/port-trials/board-both.mjs target/debug/kangentic-app.exe --look <pass,pass> [--app original|port] [--work <folder>]
 *
 * `--only many` plays a board of 500 cards, and `--two` opens two windows of the port on one board. `--only messages` asks by
 * message and as an agent, `--only cards` shows the links, issues, artifacts and settings of a card, and `--only checkouts` has
 * what stands in a worktree. `--only result` opens the window of a finished task.
 * `--only monitor,panel,agent-settings` has the terminals and agents, as far as no agent runs. `--only dictation` speaks a
 * recording into a field with each speech model, and `--only dictation-page` into the page of a link. Both are played only when
 * they are named.
 *
 * `--look` compares how both look instead, after `cargo build -p kangentic-ui-kit --example look`. The passes, each a
 * theme, a size and a language, are in `board-both/looks.mjs`. Two runs with a `--work` of their own can go side by side.
 *
 * It ends with 1 when a step or a look differs, or when an app did not do one.
 *
 * `--work` names the folder of an earlier run: its seed is used again, and with `--app` the results of the app that is not
 * played. Both run one after the other in the same folder, so no path differs between them. The seed is made by the original. It
 * switches the start of agents off in every column and removes every automation, and both apps get the short environment
 * of `scripts/port-bench/programs.mjs`, which holds no agent, login or setting of this computer. So nothing here starts
 * an agent or a shell. The steps are in `board-both/steps.mjs`.
 */
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { parseArgs } from 'node:util';
import { sleep } from '../port-bench/cdp.mjs';
import { buildEnvironment, describeProgram, homeFolders, liveDataFolders, refuseLiveFolder, startProgram, stopRunningProgram } from '../port-bench/programs.mjs';
import { bridgeScript } from '../port-spec/page-bridge.mjs';
import { readTable } from '../port-spec/table.mjs';
import { Hand } from './board-both/hand.mjs';
import { AGENT_GROUPS, agentPasses } from './board-both/agents.mjs';
import { ageCards, compareLooks, fillBoard, LOOKS, PASSES, takeLook } from './board-both/looks.mjs';
import { fillMany, finishSome, MANY, twoWindows } from './board-both/many.mjs';
import { ARTIFACTS, ARTIFACT_TOOLS, LINKS } from './board-both/artifacts.mjs';
import { artifactPasses } from './board-both/artifact-looks.mjs';
import { ARTIFACT_SAFETY } from './board-both/artifact-safety.mjs';
import { BROWSER_TOOLS, PANES } from './board-both/browser.mjs';
import { PAGE_RULES } from './board-both/page-rules.mjs';
import { CARDS } from './board-both/cards.mjs';
import { CHECKOUTS } from './board-both/checkouts.mjs';
import { DICTATION, DICTATION_PAGE, layOutModels, withRecordedSound } from './board-both/dictation.mjs';
import { MESSAGES } from './board-both/messages.mjs';
import { RESULT } from './board-both/result.mjs';
import { differences, readScreen, Recorder, takeNotes, watchPage } from './board-both/record.mjs';
import { GROUPS } from './board-both/steps.mjs';
import { fillTaskWindow, TASK_WINDOW_GROUPS, taskWindowPasses, workInTaskWindow } from './board-both/task-window.mjs';

const { values: wishes, positionals } = parseArgs({
  allowPositionals: true,
  options: { only: { type: 'string' }, app: { type: 'string' }, look: { type: 'string' }, two: { type: 'boolean' }, work: { type: 'string' } },
});
/** The bridge puts in what a spec left out. Here the port gets what the original gets. */
const NOTHING_FILLED = { takes: {}, types: {} };
const SIZE = { width: 1600, height: 1000 };
if (wishes.work) fs.mkdirSync(wishes.work, { recursive: true });
const work = fs.realpathSync.native(wishes.work ?? fs.mkdtempSync(path.join(os.tmpdir(), 'board-both-')));
refuseLiveFolder(work, liveDataFolders());
const out = path.join(work, 'out');
const home = path.join(work, 'run');
const seed = path.join(work, 'seed');
const lookSeed = path.join(work, 'look-seed');
const manySeed = path.join(work, 'many-seed');
const folders = homeFolders(home);
const projects = [folders.project, path.join(path.dirname(folders.project), 'other-project')];
const say = (text) => console.log(text);

const settings = {
  hasCompletedFirstRun: true,
  displayLanguage: 'en',
  hasAnsweredLanguageSuggestion: true,
  autoUpdate: false,
  stayAwake: false,
  stopLeftoverProcesses: false,
  windowBounds: { x: 60, y: 60, ...SIZE },
  windowMaximized: false,
  notifications: {
    muted: true,
    desktop: { onAgentIdle: false, onAgentCrash: false, onPlanComplete: false },
    toasts: { onAgentIdle: false, onAgentCrash: false, onPlanComplete: false, durationSeconds: 5, maxCount: 5 },
    cooldownSeconds: 60,
  },
  git: { worktreesEnabled: true, autoFetch: false },
  agent: { permissionMode: 'acceptEdits', maxConcurrentSessions: 8, cliPaths: {} },
};

function makeProject(project) {
  fs.mkdirSync(path.join(project, 'src'), { recursive: true });
  const git = (...words) => execFileSync('git', words, { cwd: project, env: { ...buildEnvironment(home), GIT_AUTHOR_DATE: '2026-01-01T00:00:00Z', GIT_COMMITTER_DATE: '2026-01-01T00:00:00Z' }, stdio: 'ignore' });
  fs.writeFileSync(path.join(project, 'readme.md'), '# A project to try things in\n');
  fs.writeFileSync(path.join(project, 'src', 'one.ts'), 'export const one = 1;\n');
  git('init', '-b', 'main');
  git('config', 'user.name', 'board-both');
  git('config', 'user.email', 'board-both@example.invalid');
  git('config', 'core.autocrlf', 'false');
  git('add', '.');
  git('commit', '-m', 'start');
  git('tag', 'v1');
  git('switch', '-c', 'feature');
  fs.writeFileSync(path.join(project, 'src', 'two.ts'), 'export const two = 2;\n');
  git('add', '.');
  git('commit', '-m', 'two');
  git('switch', 'main');
}

/** Makes the home with the original: two projects, no column that starts an agent, no automation. */
async function makeSeed(original) {
  for (const folder of [...projects, folders.temporary, path.join(folders.user, 'AppData', 'Roaming'), path.join(folders.user, 'AppData', 'Local')]) {
    fs.mkdirSync(folder, { recursive: true });
  }
  fs.writeFileSync(folders.settings, JSON.stringify(settings));
  for (const project of projects) makeProject(project);
  const running = await startProgram(original, home, { logFile: path.join(out, 'seed.log') });
  try {
    const { page } = running;
    await page.evaluateWhenReady(() => typeof window.electronAPI?.projects?.openByPath === 'function');
    await sleep(3000);
    running.sendToBack();
    const left = await page.evaluate(async (paths) => {
      const bridge = window.electronAPI;
      const automations = [];
      for (const at of [paths[1], paths[0]]) {
        const { id } = await bridge.projects.openByPath(at);
        await new Promise((done) => { setTimeout(done, 1500); });
        for (const lane of await bridge.swimlanes.list()) {
          await bridge.swimlanes.update({ id: lane.id, auto_spawn: false }, id);
          await bridge.automations.replaceForColumn(lane.id, [], id);
        }
        automations.push(...await bridge.automations.list(id));
        for (const lane of await bridge.swimlanes.list()) {
          if (lane.auto_spawn) throw new Error(`${lane.name} would still start an agent`);
        }
        // kangentic.json is written a moment after the board.
        await new Promise((done) => { setTimeout(done, 3000); });
      }
      return automations;
    }, projects);
    if (left.length > 0) throw new Error('an automation is left');
    await page.send('Page.reload');
    await sleep(3000);
    const hand = new Hand(page);
    if (await hand.has('[data-testid="onboarding-skip"]')) await hand.press('[data-testid="onboarding-skip"]');
    await sleep(6000);
  } finally {
    await running.stop();
  }
  for (const project of projects) {
    const shared = fs.readFileSync(path.join(project, 'kangentic.json'), 'utf8');
    if (/"autoSpawn": true|"automations": \[\s*\{/.test(shared)) throw new Error(`${project} would still start an agent`);
  }
  fs.renameSync(home, seed);
}

class Run {
  constructor(program, name, steps) {
    this.program = program;
    this.name = name;
    this.home = home;
    this.projects = projects;
    this.project = folders.project;
    this.recorder = new Recorder({ data: folders.data, projects, home });
    this.environment = buildEnvironment(home);
    this.steps = steps;
    this.size = SIZE;
    this.thrown = [];
  }

  async open(environment = {}) {
    this.running = await startProgram(this.program, home, { logFile: path.join(out, `${this.name}.log`), environment });
    const { page } = this.running;
    this.page = page;
    page.socket.on('message', (text) => {
      const message = JSON.parse(text.toString());
      if (message.method !== 'Runtime.exceptionThrown') return;
      const { exception, text: words } = message.params.exceptionDetails;
      this.thrown.push((exception?.description ?? words).split('\n')[0]);
    });
    await page.send('Runtime.enable');
    await page.send('Page.enable');
    await page.send('Page.addScriptToEvaluateOnNewDocument', { source: `(${watchPage})()` });
    await this.resize(this.size);
    await page.evaluateWhenReady(() => document.querySelectorAll('[data-swimlane-name]').length > 0 && performance.getEntriesByName('first-contentful-paint').length > 0);
    await page.evaluate(watchPage);
    this.running.sendToBack();
    this.hand = new Hand(page);
    await sleep(1500);
  }

  /** Gives the port's page the original's names for the messages. */
  async giveBridge() {
    if (this.program.kind === 'port') await this.page.send('Runtime.evaluate', { expression: bridgeScript({ ...readTable(process.cwd()), platform: process.platform }, NOTHING_FILLED) });
  }

  resize(size) {
    this.size = size;
    return this.page.send('Emulation.setDeviceMetricsOverride', { ...size, deviceScaleFactor: 1, mobile: false });
  }

  /** Closes the window, and what runs behind it, as a person's quit does. */
  async close() {
    // It never started, or `startProgram` has ended it.
    if (!this.running) return;
    const { running } = this;
    this.running = null;
    await running.stop({ keepCore: true });
    if (this.program.coreExecutable !== null) {
      say(`   ${execFileSync(this.program.coreExecutable, ['stop'], { env: this.environment, encoding: 'utf8' }).trim()}`);
    }
  }

  async restart() {
    await this.close();
    await this.open();
  }

  /** The state once nothing changes any more. */
  async settled() {
    let last = '';
    let state;
    for (let turn = 0; turn < 40; turn += 1) {
      await sleep(350);
      state = { screen: await this.page.evaluate(readScreen), disk: this.recorder.readDisk() };
      const now = JSON.stringify(state);
      if (now === last) break;
      last = now;
    }
    return state;
  }

  async step(name, work) {
    this.recorder.begin();
    const record = { name };
    try {
      record.said = await work(this.hand, this);
    } catch (error) {
      record.error = error.message;
      say(`   ${name}: ${error.message}`);
    }
    const state = await this.settled();
    // Answers name the same ids as the databases.
    if (record.said?.answers) {
      state.said = record.said;
      delete record.said;
    }
    const { thrown, ...notes } = await this.page.evaluate(takeNotes);
    record.notes = { ...notes, thrown: [...new Set([...this.thrown.splice(0), ...thrown])] };
    if (record.error) await this.picture(`${this.steps.length + 1}-failed`);
    record.state = this.recorder.comparable(state);
    this.steps.push(record);
    fs.writeFileSync(path.join(out, `${this.name}.json`), JSON.stringify(this.steps));
  }

  async picture(file) {
    const { data } = await this.page.send('Page.captureScreenshot', { format: 'png' });
    fs.writeFileSync(path.join(out, `${this.name}-${file}.png`), Buffer.from(data, 'base64'));
  }

  /** Closes what a failed step can have left open, so the next group starts on the board. */
  async calm() {
    await this.page.mouse('mouseReleased', { x: 5, y: 5 }).catch(() => {});
    for (let turn = 0; turn < 8; turn += 1) {
      if (!(await this.hand.has('[data-base-dialog], [data-testid="task-detail-dialog"], [data-dismissable-layer], [role="dialog"]'))) break;
      if (await this.hand.has('[data-testid="task-detail-close"]') && turn > 2) await this.hand.press('[data-testid="task-detail-close"]', { timeoutMs: 1000 }).catch(() => {});
      else await this.hand.key('Escape');
      await sleep(300);
    }
  }
}

/** The groups that open a page beside the app's own. */
const PAGE_GROUPS = new Set(['artifacts', 'artifact-tools', 'artifact-links', 'artifact-safety', 'browser-tools', 'panes', 'page-rules', 'dictation-page']);
/**
 * The bench names one folder for every browser of the port, as it needs one window only. The window and the panes start
 * theirs with other options, and WebView2 refuses the second in one folder. Without the name each has its own, as a person's.
 */
const withBrowsersApart = (program) => ({
  ...program,
  environmentFor: (at, port) => {
    const { WEBVIEW2_USER_DATA_FOLDER, ...environment } = program.environmentFor(at, port);
    return environment;
  },
});

/** Copies the port's program, with the files of `crates/main/program/src/shipped.rs` that it opens beside it as an installed one has them. */
function layOutProgram(from, to) {
  fs.copyFileSync(from, to);
  const beside = path.dirname(to);
  const folders = {
    'artifact-viewer': [[path.join(path.dirname(from), 'artifact-viewer'), 'target/debug/artifact-viewer'].find((folder) => fs.existsSync(folder)), ['index.html', 'viewer.css', 'viewer.js']],
    speech: [`node_modules/sherpa-onnx-win-${process.arch}`, ['sherpa-onnx-c-api.dll', 'onnxruntime.dll', 'onnxruntime_providers_shared.dll']],
    search: [`node_modules/onnxruntime-node/bin/napi-v6/win32/${process.arch}`, ['onnxruntime.dll', 'DirectML.dll']],
  };
  if (process.platform !== 'win32') delete folders.speech, delete folders.search;
  for (const [name, [source, files]] of Object.entries(folders)) {
    fs.mkdirSync(path.join(beside, name), { recursive: true });
    for (const file of files) fs.copyFileSync(path.join(source, file), path.join(beside, name, file));
  }
}

/** Each group starts from the seed, so it can be played alone. */
async function play(program, name, groups) {
  const steps = [];
  for (const group of groups) {
    say(`${name}: ${group}`);
    freshHome(group === 'many' ? manySeed : seed);
    const speaks = group.startsWith('dictation');
    if (speaks) layOutModels(program, home);
    const shown = PAGE_GROUPS.has(group) ? withBrowsersApart(program) : program;
    const run = new Run(speaks ? withRecordedSound(shown, home) : shown, name, steps);
    try {
      await run.open();
      await run.step(`${group}: started`, async () => {});
      for (const [title, work] of GROUPS[group]) await run.step(`${group}: ${title}`, work);
      await run.calm();
      await run.step(`${group}: started again`, async () => {
        await run.restart();
        // The index is a few seconds behind.
        await sleep(6000);
      });
    } finally {
      await run.close();
    }
  }
  return steps;
}

const freshHome = (from) => {
  if (fs.existsSync(home)) fs.rmSync(home, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
  fs.cpSync(from, home, { recursive: true });
};

/** The seed with cards in its first project. */
async function makeFilledSeed(program, to, fill, finish) {
  freshHome(seed);
  const run = new Run(program, path.basename(to), []);
  try {
    await run.open();
    await fill(run.page);
    await sleep(3000);
  } finally {
    await run.close();
  }
  finish(folders.data);
  fs.renameSync(home, to);
}

async function playLooks(program, name, pass) {
  const { theme, language, size, looks = LOOKS, seed: from = path.basename(lookSeed), without, hasPages } = PASSES[pass];
  say(`${name}: ${pass}`);
  freshHome(path.join(work, from));
  const saved = JSON.parse(fs.readFileSync(folders.settings, 'utf8'));
  fs.writeFileSync(folders.settings, JSON.stringify({ ...saved, theme, displayLanguage: language }));
  // A project keeps a theme of its own, which wins over the one of the app.
  for (const project of projects) {
    const own = path.join(project, '.kangentic', 'config.json');
    if (fs.existsSync(own)) fs.writeFileSync(own, JSON.stringify({ ...JSON.parse(fs.readFileSync(own, 'utf8')), theme }));
  }
  const folder = path.join(out, 'look', pass);
  fs.mkdirSync(folder, { recursive: true });
  for (const file of fs.readdirSync(folder)) if (file.includes(`.${name}.`)) fs.rmSync(path.join(folder, file));
  const run = new Run(hasPages ? withBrowsersApart(program) : program, `${name}-${pass}`, []);
  run.size = size;
  const failed = [];
  try {
    await run.open();
    const shown = await run.page.evaluate(() => document.documentElement.classList.contains('theme-light') ? 'light' : 'dark');
    if (shown !== theme) throw new Error(`${name} shows the theme ${shown} in the pass ${pass}`);
    for (const [at, [title, work, isEnglish]] of looks.entries()) {
      if (isEnglish && language !== 'en') continue;
      const file = path.join(folder, `${String(at + 1).padStart(looks.length > 99 ? 3 : 2, '0')} ${title}.${name}`);
      try {
        // Some looks have nothing to show in one language or size.
        if (await work(run.hand, run) === false) continue;
      } catch (error) {
        say(`   ${title}: ${error.message}`);
        // The screen before it still shows, in both apps, so a picture of that would count as equal.
        failed.push(`FAILED ${pass}, ${title}, ${name}: ${error.message}`);
        continue;
      }
      await takeLook(run.page, file, without);
    }
  } finally {
    await run.close();
  }
  return failed;
}

/** What each step of the port has that the original's has not, without what was there after the step before. A step that an app did not do is never equal. */
function report(original, port) {
  const lines = [];
  let before = new Set();
  let equal = 0;
  const shown = (words) => (words.length > 400 ? `${words.slice(0, 400)}...` : words);
  // How long ago a card was made, which moves with the clock.
  const still = (record) => {
    const shown = JSON.parse(JSON.stringify(record).replace(/"(now|just now|\d+ ?(s|m|sec|min) ago)"/g, '"<ago>"'));
    if (!record.name?.endsWith('started again')) for (const project of Object.values(shown.state?.disk.projects ?? {})) delete project.search;
    return shown;
  };
  original.forEach((record, at) => {
    const found = differences(still(record), still(port[at] ?? {}));
    const fresh = found.filter((line) => !before.has(line));
    before = new Set(found);
    if (fresh.length === 0 && !record.error && !port[at]?.error) {
      equal += 1;
      return;
    }
    lines.push(`== ${record.name}`);
    if (record.error) lines.push(`   the original did not do it: ${record.error}`);
    if (port[at]?.error) lines.push(`   the port did not do it: ${port[at].error}`);
    for (const line of fresh) lines.push(`   ${shown(line)}`);
  });
  if (port.length !== original.length) lines.push(`the original played ${original.length} steps, and the port ${port.length}`);
  lines.push(`${equal} of ${original.length} steps are equal, ${original.filter((record) => record.error).length} failed in the original, ${port.filter((record) => record.error).length} in the port`);
  return { words: lines.join('\n'), isEqual: equal === original.length && port.length === original.length };
}

if (positionals.length !== 1) throw new Error('name the program of the port');
fs.mkdirSync(out, { recursive: true });
process.on('SIGINT', () => { stopRunningProgram().finally(() => process.exit(130)); });
const original = describeProgram('electron-build');
// A core is told apart by the path of its program, so a run beside this one needs a copy of its own.
const ownProgram = path.join(work, path.basename(positionals[0]));
layOutProgram(positionals[0], ownProgram);
const port = describeProgram(`port:${ownProgram}`);
const apps = [['original', original], ['port', port]].filter(([name]) => !wishes.app || wishes.app === name);
GROUPS.many = MANY;
GROUPS.messages = MESSAGES;
Object.assign(GROUPS, TASK_WINDOW_GROUPS);
Object.assign(GROUPS, AGENT_GROUPS);
Object.assign(PASSES, { ...taskWindowPasses(PASSES), ...agentPasses(PASSES), ...artifactPasses(PASSES) });
GROUPS.cards = CARDS;
GROUPS.result = RESULT;
GROUPS.checkouts = CHECKOUTS;
GROUPS.artifacts = ARTIFACTS;
GROUPS['browser-tools'] = BROWSER_TOOLS;
GROUPS.panes = PANES;
GROUPS['page-rules'] = PAGE_RULES;
GROUPS['artifact-tools'] = ARTIFACT_TOOLS;
GROUPS['artifact-links'] = LINKS;
GROUPS['artifact-safety'] = ARTIFACT_SAFETY;
const groups = wishes.only?.split(',') ?? Object.keys(GROUPS);
// It needs models of 3 GB, which not every computer has.
GROUPS.dictation = DICTATION;
GROUPS['dictation-page'] = DICTATION_PAGE;
for (const group of groups) if (!GROUPS[group]) throw new Error(`there is no group ${group}: ${Object.keys(GROUPS)}`);
say(`everything of this run is in ${work}, and its results in ${out}`);
if (!fs.existsSync(seed)) await makeSeed(original);
if (wishes.look) {
  const passes = wishes.look.split(',');
  for (const pass of passes) if (!PASSES[pass]) throw new Error(`there is no pass ${pass}: ${Object.keys(PASSES)}`);
  const look = path.resolve('target/debug/examples/look.exe');
  if (!fs.existsSync(look)) throw new Error('build it first: cargo build -p kangentic-ui-kit --example look');
  const seeds = { [path.basename(lookSeed)]: [fillBoard, ageCards], 'task-window-seed': [fillTaskWindow, (data) => { workInTaskWindow(data); ageCards(data); }] };
  for (const one of new Set(passes.map((pass) => PASSES[pass].seed ?? path.basename(lookSeed)))) {
    if (!fs.existsSync(path.join(work, one))) await makeFilledSeed(original, path.join(work, one), ...seeds[one]);
  }
  const failed = [];
  for (const pass of passes) for (const [name, program] of apps) failed.push(...await playLooks(program, name, pass));
  const found = [...passes.flatMap((pass) => compareLooks(look, path.join(out, 'look', pass))), ...failed];
  fs.writeFileSync(path.join(out, 'looks.txt'), `${found.join('\n')}\n`);
  say(found.join('\n'));
  process.exit(found.some((line) => /^(== |FAILED)/.test(line)) || apps.length < 2 ? 1 : 0);
}
if (wishes.two) {
  freshHome(seed);
  const first = new Run(port, 'first', []);
  const second = new Run(port, 'second', []);
  let found = [];
  try {
    await first.open();
    // WebView2 gives a folder to programs with the same arguments only, and each window listens on a port of its own.
    await second.open({ WEBVIEW2_USER_DATA_FOLDER: path.join(home, 'user-data-2') });
    found = await twoWindows({ first, second, say });
    fs.writeFileSync(path.join(out, 'two.txt'), `${found.join('\n')}\n`);
  } finally {
    // A window that is still open starts the core again when somebody stops it.
    if (second.running) await first.running?.stop({ keepCore: true });
    await (second.running ? second : first).close();
  }
  process.exit(found.some((line) => line.startsWith('FAILS')) ? 1 : 0);
}
if (groups.includes('many') && !fs.existsSync(manySeed)) await makeFilledSeed(original, manySeed, fillMany, finishSome);
const results = {};
for (const [name, program] of [['original', original], ['port', port]]) {
  const file = path.join(out, `${name}.json`);
  if (wishes.app && wishes.app !== name && fs.existsSync(file)) results[name] = JSON.parse(fs.readFileSync(file, 'utf8'));
  if (!wishes.app || wishes.app === name) results[name] = await play(program, name, groups);
}
const { words, isEqual } = !results.original || !results.port ? { words: 'only one app was played', isEqual: false } : report(results.original, results.port);
fs.writeFileSync(path.join(out, 'differences.txt'), `${words}\n`);
say(words);
process.exitCode = isEqual ? 0 : 1;
