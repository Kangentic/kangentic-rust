/**
 * Does the same things in the original's real window and in the port's, and compares the answers, the databases and the
 * files: columns, automations, prompts, profiles, settings, the backlog, projects and imports.
 *
 *   npm run build
 *   node scripts/port-chromium.mjs ready     (its browser, on Windows)
 *   cargo run -p kangentic-app -- screens
 *   cargo build -p kangentic-app
 *   node crates/app/drive/compare-columns.mjs [--control] [a section, or several]
 *
 * For each section both programs start on a copy of one home that the original made, are closed and started again, and
 * then each opens what the other wrote. It ends with 1 when something differs that `KNOWN` does not name. With `--control` the original plays both sides, which has to come out equal.
 *
 *   node crates/app/drive/compare-columns.mjs [--control] look [settings] [a start, or several] ["scene=a part of its name"]
 *
 * opens the screens of `compare-columns-look.mjs` in both, by mouse and by keyboard, and compares the layouts. With `settings` it opens
 * those of `compare-columns-settings.mjs`: every tab of the settings, workflows, search and usage. `LOOKS` has the starts. It needs
 * `cargo build -p kangentic-ui-kit --example look`.
 *
 * It starts the original as `scripts/port-bench` does, and not with `worktree-preview.js`, which hands on the whole
 * environment, so that the original could find real agent programs and their sign-ins. No card is moved, so no agent
 * starts. The trackers are played by a server on 127.0.0.1.
 */
import { execFileSync, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { fileURLToPath } from 'node:url';
import { sleep } from '../../../scripts/port-bench/cdp.mjs';
import { removeFolder } from '../../../scripts/port-bench/folders.mjs';
import { buildEnvironment, describeProgram, homeFolders, startProgram, stopRunningProgram } from '../../../scripts/port-bench/programs.mjs';
import { bridgeScript } from '../../../scripts/port-spec/page-bridge.mjs';
import { readTable } from '../../../scripts/port-spec/table.mjs';
import { SCENES, WELCOME, readScenes, seed } from './compare-columns-look.mjs';
import { PNG, SECTIONS as COLUMN_SECTIONS, makeVault, startTrackers } from './compare-columns-sections.mjs';
import { SETTINGS_SCENES, SETTINGS_SECTIONS, seedSettings, writeUsage } from './compare-columns-settings.mjs';
import { TASK_WINDOW_SECTIONS, commitsAmong, questionsOf, readArchive, repositoriesOf } from './compare-task-window-sections.mjs';

const SECTIONS = [...COLUMN_SECTIONS, ...TASK_WINDOW_SECTIONS, ...SETTINGS_SECTIONS];

const checkout = fileURLToPath(new URL('../../..', import.meta.url));
const name = 'kangentic-app.exe';
const portProgram = path.join(checkout, 'target', 'debug', name);
const lookProgram = path.join(checkout, 'target', 'debug', 'examples', 'look.exe');
/** Set for the program that does the work. The one that was called only waits for it. */
const WORK = 'COMPARE_COLUMNS_WORK';
/** What the worker ends on when the programs differ. Node uses 1 for an error, and Windows for a program that is ended. */
const DIFFERS = 10;
const work = process.env[WORK] ?? fs.mkdtempSync(path.join(os.tmpdir(), 'compare-columns-'));
/** The ids that every home has from its start. All others are made during a run. */
const shared = new Set();
const ID = /[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/gi;
const table = { ...readTable(checkout), platform: process.platform };
/** The bridge puts in what a spec left out. Here the port gets what the original gets. */
const NOTHING_FILLED = { takes: {}, types: {} };

/** Differences that are no fault, each with its reason. A difference is named by its place in the comparison. */
const KNOWN = [
  // `startProgram` writes the version each program shows, and the original from a bare build shows Electron's.
  [/lastWhatsNewShownVersion|lastSeenReleaseNotesVersion/, 'the version that the script itself writes'],
  [/files\/analytics-usage\.json$/, 'the port sends nothing, so it counts nothing'],
  [/files\/accounts-listed\.json$|agent-probe-cache\.json$/, 'the port looks for agents in the test container only'],
  [/^workflows: .*\/start one with no task\/refused$/, 'the port starts a workflow in the test container only'],
  // The project that was open last is opened again for the first time, which the original does to its own home too.
  [/^projects: .* opens the .*(onboardingBaseline|workspaceByProject)/, 'one more start than before'],
  // This section turns `restoreWindowPosition` off, and the original maximizes a window that has no saved place.
  [/^settings: .*\/windowMaximized$/, 'the port never maximizes a window that a script opened'],
  // Written by hand between the two runs. Both leave them in the file, and the page of the port gets only what its types know.
  [/^settings: (?!answers \/|disk after the first run ).*\/(cardDensity|notASetting)$/, 'the port gives the default for a value that no version writes'],
  // Each start reads the newest commit of a task's checkout, and these sections have made commits since the last one.
  [/^(changes|git-actions|gitlab|bitbucket|other-hosts): (?!answers \/|disk after the first run ).*head_sha$/, 'the start reads the newest commit of a branch'],
  [/^git-actions: .*outside.*\/refused$/, 'the guard of the port\'s test folders refuses it first, in its own words'],
  [/^(changes|git-actions|gitlab|bitbucket): .*\/memory_meta\/\d+(\/value)?$/, 'the index of commits is written when nothing else is'],
  [/^board-files: .*\/display$/, 'the port leaves out a key that nothing reads'],
];

const LARGE = { width: 1600, height: 1000 };
const SMALL = { width: 964, height: 600 };
/** In how many windows of each program the scenes are read, side by side. */
const PARTS = 3;
/** The starts of a look: a theme, a language and the size of the window. Each takes a minute or two, and two can run at once. */
const LOOKS = {
  night: { theme: 'dark', displayLanguage: 'en', size: LARGE },
  nightsmall: { theme: 'dark', displayLanguage: 'en', size: SMALL },
  light: { theme: 'light', displayLanguage: 'en', size: LARGE },
  lightsmall: { theme: 'light', displayLanguage: 'en', size: SMALL },
  japanese: { theme: 'dark', displayLanguage: 'ja', size: SMALL },
  german: { theme: 'light', displayLanguage: 'de', size: SMALL },
  // The other themes and languages, in the scenes that a card marks as `everyLook`. The order of the Tab key is the same in all.
  ...Object.fromEntries(['rust', 'clay', 'moon', 'forest', 'ocean', 'ember', 'sand', 'mint', 'sky', 'peach']
    .map((theme) => [theme, { theme, displayLanguage: 'en', size: LARGE, isShort: true }])),
  ...Object.fromEntries(['zh-CN', 'zh-TW', 'fr', 'it', 'es', 'ko', 'ru', 'pt-BR', 'tr', 'pl', 'cs', 'hu']
    .map((displayLanguage) => [displayLanguage, { theme: 'dark', displayLanguage, size: LARGE, isShort: true }])),
};
/** What `look` plays without a name. */
const WHOLE_LOOKS = Object.keys(LOOKS).filter((one) => !LOOKS[one].isShort);

const say = (text) => console.log(text);

const settings = {
  hasCompletedFirstRun: true,
  displayLanguage: 'en',
  hasAnsweredLanguageSuggestion: true,
  autoUpdate: false,
  stayAwake: false,
  // Neither program looks for processes to end on this computer.
  stopLeftoverProcesses: false,
  windowBounds: { x: 60, y: 60, width: 1600, height: 1000 },
  windowMaximized: false,
  notifications: { muted: true },
  // The queue looks at one pull request each 10 s, so how far it came would say only how long a program was open.
  git: { worktreesEnabled: false, autoFetch: false, prAutoRefresh: false },
  agent: { cliPaths: { claude: path.join(checkout, 'scripts', 'port-bench', 'mock-terminal-agent.cmd') } },
};

function makeProject(folder, environment) {
  fs.mkdirSync(path.join(folder, 'src'), { recursive: true });
  fs.writeFileSync(path.join(folder, 'README.md'), '# A project\n');
  fs.writeFileSync(path.join(folder, 'src', 'main.ts'), 'export const one = 1;\n');
  const git = (...words) => execFileSync('git', words, { cwd: folder, env: environment, stdio: 'ignore' });
  git('init', '-b', 'main');
  git('config', 'user.name', 'compare');
  git('config', 'user.email', 'compare@example.invalid');
  git('config', 'core.autocrlf', 'false');
  git('add', '.');
  git('commit', '-m', 'start');
}

/** The folders beside the open project that a section can name. */
function placesOf(home) {
  const beside = path.dirname(homeFolders(home).project);
  return {
    home,
    project: homeFolders(home).project,
    second: path.join(beside, 'second-project'),
    third: path.join(beside, 'third-project'),
    plain: path.join(beside, 'no-git-project'),
    moved: path.join(beside, 'moved-project'),
    vault: path.join(beside, 'vault'),
  };
}

async function start(program, home, log) {
  const running = await startProgram(program, home, { logFile: log });
  running.startedAt = performance.now();
  const { page } = running;
  try {
    if (program.kind === 'port') {
      await page.evaluateWhenReady(() => !!window.__TAURI__?.core && document.readyState === 'complete');
      await page.send('Runtime.evaluate', { expression: bridgeScript(table, NOTHING_FILLED) });
    }
    await page.evaluateWhenReady(() => typeof window.electronAPI?.projects?.list === 'function'
      && window.electronAPI.projects.list().then(Array.isArray));
    running.sendToBack();
  } catch (error) {
    await end(running, home);
    throw error;
  }
  return running;
}

/**
 * Both programs open the projects that are not shown some 5 s after a start, and claim their folders. A window that is closed
 * about then may have done it or not, so each stays open for longer.
 */
const OPENED_ALL = 9000;

/** Closes the window as its cross does. The port's core is asked to stop by its own command. */
async function end(running, home) {
  const { program, page } = running;
  await sleep(Math.max(0, running.startedAt + OPENED_ALL - performance.now()));
  if (program.kind !== 'port') {
    const { endedByForce } = await running.stop();
    return endedByForce;
  }
  await page.evaluate(() => { setTimeout(() => window.close(), 0); }).catch(() => {});
  await sleep(1500);
  execFileSync(program.executable, ['stop'], { env: buildEnvironment(home) });
  const { endedByForce } = await running.stop({ closes: false });
  return endedByForce;
}

/**
 * Runs a section's steps in the page. Each `ask` keeps the answer under its name, or the words of the refusal.
 * What the core pushes meanwhile is kept as a set, because two programs may send one push once more or less.
 */
async function run(page, steps, places) {
  const expression = `(async () => {
    const api = window.electronAPI;
    const answers = {};
    const heard = new Set();
    const pushes = ['boardConfig.onChanged', 'boardConfig.onWarnings', 'boardConfig.onLocalApplied',
      'boardConfig.onBoardProfilesChanged', 'boardConfig.onPromptsChanged', 'config.onChanged',
      'backlog.onLabelColorsChanged', 'projects.onListChanged', 'projects.onPathMissing'];
    const stops = pushes.map((method) => {
      const [group, name] = method.split('.');
      return api[group][name]((...values) => {
        // Opening a project sends an empty list a moment after the board is there, before or after this listens.
        if (method === 'boardConfig.onWarnings' && values[1].length === 0) return;
        heard.add(method + ' ' + JSON.stringify(values));
      });
    });
    const pause = (milliseconds) => new Promise((resolve) => setTimeout(resolve, milliseconds));
    const ask = async (name, work) => {
      if (name in answers) throw new Error('two answers are named ' + name);
      try {
        const answer = await work();
        answers[name] = answer === undefined ? null : JSON.parse(JSON.stringify(answer));
        return answer;
      } catch (error) {
        answers[name] = { refused: String(error.message) };
        return null;
      }
    };
    try {
      await (${steps})({ api, ask, pause, places: ${JSON.stringify(places)} });
    } catch (error) {
      const refused = Object.entries(answers).filter(([, answer]) => answer?.refused).map(([name, answer]) => name + ': ' + answer.refused);
      throw new Error(error.message + '. Refused before: ' + refused.join('; '));
    }
    await pause(1500);
    for (const stop of stops) stop();
    answers.heard = [...heard].sort();
    return answers;
  })()`;
  const { result, exceptionDetails } = await page.send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true });
  if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
  return result.value;
}

/** The same with the keys of each object in the order of the alphabet. */
const inOrder = (value) => (value === null || typeof value !== 'object' || Array.isArray(value)
  ? value : Object.fromEntries(Object.keys(value).sort().map((key) => [key, inOrder(value[key])])));

/** These columns hold an object whose keys the port writes in the order of its type. Everything reads them by name. */
const readObjects = (row) => {
  for (const column of ['config_json', 'payload', 'detail_view_state', 'draft_json']) if (typeof row[column] === 'string') row[column] = inOrder(JSON.parse(row[column]));
  return row;
};

const rowsOf = (file) => {
  const database = new DatabaseSync(file, { readOnly: true });
  try {
    const tables = database.prepare("SELECT name, sql FROM sqlite_master WHERE type = 'table' ORDER BY name").all()
      .filter((one) => !one.name.startsWith('sqlite_') && !/_fts|knowledge|chunk|vector|embedding|memory_index/i.test(one.name));
    return Object.fromEntries(tables.map((one) => {
      const order = /\bposition\b/.test(one.sql) ? 'position, rowid' : 'rowid';
      return [one.name, database.prepare(`SELECT * FROM "${one.name}" ORDER BY ${order}`).all().map((row) => readObjects({ ...row }))];
    }));
  } finally {
    database.close();
  }
};

/** Everything both programs wrote, read without them: every table but the search index, every file but Git's own and the logs. */
function stored(home) {
  const { data } = homeFolders(home);
  const index = rowsOf(path.join(data, 'index.db'));
  const projects = index.projects.map((project) => {
    const file = path.join(data, 'projects', `${project.id}.db`);
    return fs.existsSync(file) ? readArchive(rowsOf(file)) : 'no database';
  });
  const files = {};
  const walk = (folder) => {
    for (const entry of fs.readdirSync(folder, { withFileTypes: true })) {
      const full = path.join(folder, entry.name);
      const relative = path.relative(data, full).replaceAll('\\', '/');
      if (entry.isDirectory()) {
        if (entry.name === '.git') {
          const exclude = path.join(full, 'info', 'exclude');
          files[`${relative}/info/exclude`] = fs.existsSync(exclude) ? fs.readFileSync(exclude, 'utf8') : 'none';
        } else if (!/^(core|logs|crashes)$/.test(relative) && !fs.existsSync(path.join(full, 'HEAD'))) {
          walk(full);
        }
      } else if (!/\.(db|db-wal|db-shm|log)$|^core\.(lock|pipe)$|^Local State$/.test(entry.name)) {
        const bytes = fs.readFileSync(full);
        files[relative] = bytes.includes(0) ? `bytes ${createHash('sha1').update(bytes).digest('hex')}` : bytes.toString('utf8');
      }
    }
  };
  walk(data);
  // The script writes this file too, on one line. So its values count, and the order of its keys.
  const config = JSON.parse(files['config.json']);
  files['config.json'] = { ...config, order: Object.keys(config).join() };
  return { index, projects, files, repositories: repositoriesOf(home) };
}

/** Takes out what differs between two runs of one program: folders, ports, ids by their first place, today's times. */
function plain(value, home, server) {
  let text = JSON.stringify(value);
  const escaped = (part) => part.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  for (const times of [8, 4, 2]) {
    text = text.replace(new RegExp(home.split('\\').map(escaped).join(`\\\\{${times}}`), 'gi'), '<home>');
  }
  text = text.replace(new RegExp(home.split('\\').map(escaped).join('/'), 'gi'), '<home>');
  // Claude names the folder of a conversation after the project's.
  text = text.replaceAll(home.replace(/[^a-zA-Z0-9]/g, '-'), '<home>');
  text = text.replaceAll(`127.0.0.1:${server}`, '<server>');
  // Made anew at each start: the port and the token of the tool server, and how long the program ran.
  text = text.replace(/127\.0\.0\.1:\d+\/mcp\//g, '<tools>/mcp/').replace(/\b[0-9a-f]{64}\b/g, '<token>');
  text = text.replace(/(uptimeSeconds\\*": )\d+/g, '$1<some>');
  // The port's agents have a home of their own in its data folder.
  text = text.replace(/<home>(\\+)data\1home\1/g, '<home>$1user$1');
  text = text.replace(/(127\.0\.0\.1 after )\d+ ms/g, '$1<some> ms');
  // Sealed by Windows, each time in another way. That each program opens the other's sign-ins shows what is in them.
  text = text.replace(/(encrypted\\*": \\*")[A-Za-z0-9+/=]+/g, '$1<sealed>');
  // The usage page counts up to this moment.
  text = text.replace(/("(?:rangeEndMs|generatedAtMs)":)\d+/g, '$1"<now>"');
  const ids = new Map();
  text = text.replace(ID, (id) => {
    if (shared.has(id)) return id;
    if (!ids.has(id)) ids.set(id, `<id ${ids.size + 1}>`);
    return ids.get(id);
  });
  // A worktree's folder is named after the first part of its task's id. The same figures inside a longer number are none.
  for (const [id, name] of ids) text = text.replaceAll(new RegExp(`(?<![0-9a-z])${id.slice(0, 8)}(?![0-9a-z])`, 'g'), name);
  // A commit made by a program has the time of it, and so another id. The same goes for its short form. The id of a tree, a
  // file or any other content stays, because it says what is in it.
  const hashes = [...new Set(text.match(/\b[0-9a-f]{40}\b/g) ?? [])];
  const commits = new Map(commitsAmong(home, hashes).map((id, at) => [id, `<commit ${at + 1}>`]));
  text = text.replace(/\b[0-9a-f]{40}\b/g, (id) => commits.get(id) ?? id);
  const short = new Map([...commits].flatMap(([id, name]) => [7, 8, 9, 10, 11, 12].map((length) => [id.slice(0, length), name])));
  text = text.replace(/\b[0-9a-f]{7,12}\b/g, (id) => short.get(id) ?? id);
  // Git writes the time of this computer, and in the evening that is another day than in UTC.
  const now = new Date();
  const days = [now, new Date(now.getTime() - now.getTimezoneOffset() * 60_000)].map((day) => day.toISOString().slice(0, 10)).join('|');
  // The form of a time stays: `.123Z` is what both programs write, and Git has the others.
  const result = JSON.parse(text.replaceAll(new RegExp(`(?:${days})T\\d\\d:\\d\\d:\\d\\d(\\.\\d+)?(Z|[+-][0-9:]+)`, 'g'),
    (_, part = '', zone) => (part.length === 4 && zone === 'Z' ? '<time>' : `<time, ${Math.max(part.length - 1, 0)} digits, ${zone}>`)));
  // Sorted once more, because an id decided the order before.
  for (const answers of [result.answers, result.again, result.mended, result.read]) answers?.heard?.sort();
  return result;
}

/** Every place where the two differ, with both values. */
function differences(one, other, place = '') {
  if (Object.is(one, other)) return [];
  const isGroup = (value) => value !== null && typeof value === 'object';
  if (!isGroup(one) || !isGroup(other) || Array.isArray(one) !== Array.isArray(other)) return [{ place, one, other }];
  const keys = new Set([...Object.keys(one), ...Object.keys(other)]);
  return [...keys].flatMap((key) => differences(one[key], other[key], `${place}/${key}`));
}

function report(what, one, other) {
  // A rate per hour counts up to this moment too, so it goes down while a window is open.
  const isSameRate = ({ place, one: first, other: second }) => /\/burnRate\w+$/.test(place) && Number.isFinite(first) && Number.isFinite(second)
    && Math.abs(first - second) <= 0.03 * Math.max(first, second);
  const all = differences(one, other).filter((difference) => !isSameRate(difference));
  const open = all.filter(({ place }) => !KNOWN.some(([pattern]) => pattern.test(`${what} ${place}`)));
  say(`${open.length === 0 ? 'equal  ' : 'DIFFERS'} ${what}${all.length > open.length ? ` (${all.length - open.length} known)` : ''}`);
  const short = (value) => {
    const text = value === undefined ? 'nothing' : JSON.stringify(value);
    return text.length > 600 ? `${text.slice(0, 600)}...` : text;
  };
  for (const { place, one: first, other: second } of open.slice(0, 40)) {
    // Of two long texts, the part where they begin to differ.
    let from = 0;
    if (typeof first === 'string' && typeof second === 'string') while (first[from] === second[from]) from += 1;
    const part = (value) => short(from > 200 ? `...${value.slice(from - 100)}` : value);
    say(`  ${place}\n    first:  ${part(first)}\n    second: ${part(second)}`);
  }
  if (open.length > 40) say(`  and ${open.length - 40} more`);
  return open.length;
}

/** One program does the section, is closed, starts again and reads. */
async function play(program, section, base) {
  const home = path.join(work, `${section.name}-${program.side}`);
  fs.cpSync(base, home, { recursive: true });
  const index = new DatabaseSync(path.join(homeFolders(home).data, 'index.db'));
  index.prepare('UPDATE projects SET path = ?').run(homeFolders(home).project);
  index.close();
  const log = path.join(work, `${section.name}-${program.side}.log`);
  const trackers = await (section.start ?? startTrackers)(placesOf(home));
  const places = { ...placesOf(home), server: `http://127.0.0.1:${trackers.port}`, picture: PNG };
  // What an opened project does by itself, such as its board file, comes at another moment in each program.
  const isOpen = async (page) => {
    await page.evaluateWhenReady(() => window.electronAPI.projects.getCurrent().then((project) => !!project));
    await sleep(2500);
  };

  let running = await start(program, home, log);
  await isOpen(running.page);
  const answers = await run(running.page, section.write, places);
  const force = [...await end(running, home)];
  const first = stored(home);
  if (section.between) section.between(places);

  running = await start(program, home, log);
  await isOpen(running.page);
  const mended = section.mend ? await run(running.page, section.mend, places) : {};
  const again = await run(running.page, section.read, places);
  force.push(...await end(running, home));
  const asked = (section.start ? questionsOf : (all) => all)(trackers.asked.splice(0));
  return { program, home, places, log, trackers, answers, first, mended, again, asked, second: stored(home), force, isOpen };
}

/**
 * Puts the key of the saved sign-ins where the next program looks. An installed app has one folder for its data and its
 * browser's. Here they are two: the original keeps the key in the second, and the port in the first.
 */
function handOverKey(home, isForPort) {
  const places = [path.join(home, 'user-data', 'Local State'), path.join(homeFolders(home).data, 'Local State')];
  const [from, to] = isForPort ? places : places.toReversed();
  if (!fs.existsSync(from)) return;
  const { os_crypt: key } = JSON.parse(fs.readFileSync(from, 'utf8'));
  const kept = fs.existsSync(to) ? JSON.parse(fs.readFileSync(to, 'utf8')) : {};
  fs.writeFileSync(to, JSON.stringify({ ...kept, os_crypt: key }));
}

/** A program opens what the other one wrote, in its place. */
async function openOther(program, played, section) {
  if (program.kind !== played.program.kind) handOverKey(played.home, program.kind === 'port');
  const running = await start(program, played.home, played.log);
  await played.isOpen(running.page);
  const read = await run(running.page, section.read, played.places);
  const force = await end(running, played.home);
  return { read, after: stored(played.home), force };
}

async function makeBase(original) {
  const home = path.join(work, 'base');
  const folders = homeFolders(home);
  for (const folder of [folders.temporary, path.join(folders.user, 'AppData', 'Roaming'), path.join(folders.user, 'AppData', 'Local')]) {
    fs.mkdirSync(folder, { recursive: true });
  }
  const places = placesOf(home);
  const environment = buildEnvironment(home);
  for (const folder of [places.project, places.second, places.third]) makeProject(folder, environment);
  makeVault(places.vault);
  fs.mkdirSync(places.plain);
  fs.writeFileSync(path.join(places.plain, 'notes.txt'), 'no repository\n');
  fs.writeFileSync(folders.settings, JSON.stringify(settings));
  fs.writeFileSync(folders.modeFile, 'quiet');
  const running = await start(original, home, path.join(work, 'base.log'));
  await running.page.evaluate((folder) => window.electronAPI.projects.openByPath(folder), places.project);
  await sleep(3000);
  await end(running, home);
  for (const [id] of JSON.stringify(stored(home)).matchAll(ID)) shared.add(id);
  return home;
}

async function compare(section, base, programs) {
  const started = performance.now();
  const [original, port] = await Promise.all(programs.map((program) => play(program, section, base)));
  const plainOf = (played, value) => plain(value, played.home, played.trackers.port);
  let open = 0;
  const parts = [['answers', 'answers'], ['disk after the first run', 'first'], ['changes after a restart', 'mended'], ['answers after a restart', 'again'],
    ['disk after the restart', 'second'], ['questions to the tracker', 'asked']];
  // The ids are counted over all of it, so that one id is the same everywhere.
  const all = [original, port].map((played) => plainOf(played, Object.fromEntries(parts.map(([, key]) => [key, played[key]]))));
  for (const [what, key] of parts) open += report(`${section.name}: ${what}`, all[0][key], all[1][key]);

  const [byPort, byOriginal] = await Promise.all([openOther(port.program, original, section), openOther(original.program, port, section)]);
  for (const [who, played, other] of [['the port opens the original\'s', original, byPort], ['the original opens the port\'s', port, byOriginal]]) {
    const before = plainOf(played, { read: played.again, disk: played.second });
    const after = plainOf(played, { read: other.read, disk: other.after });
    open += report(`${section.name}: ${who}: answers`, before.read, after.read);
    open += report(`${section.name}: ${who}: disk`, before.disk, after.disk);
  }
  // The program that opened the other's home is the other one.
  for (const [played, opened] of [[original, byOriginal], [port, byPort]]) {
    played.trackers.close();
    const force = [...played.force, ...opened.force];
    if (force.length === 0) continue;
    open += 1;
    say(`DIFFERS ${section.name}: ${played.program.label} was ended by force: ${force}`);
  }
  fs.writeFileSync(path.join(work, `${section.name}.json`), JSON.stringify(all, null, 2));
  say(`${section.name} took ${Math.round((performance.now() - started) / 1000)} s`);
  return open;
}

/** Opens every scene in both windows, and compares what each shows and where the keyboard goes. */
async function compareLook(name, base, programs, isSettings, only) {
  const started = performance.now();
  const look = LOOKS[name];
  const every = isSettings ? SETTINGS_SCENES : [...SCENES, WELCOME];
  const inLook = look.isShort ? every.filter((scene) => scene.everyLook).map((scene) => ({ ...scene, keyboard: 0 })) : every;
  const scenes = only ? inLook.filter((scene) => scene.name.includes(only)) : inLook;
  if (scenes.length === 0) throw new Error(`No scene has ${only} in its name.`);
  const partCount = look.isShort || only ? 1 : PARTS;
  const inPart = Math.ceil(scenes.length / partCount);
  const windows = programs.flatMap((program, place) => Array.from({ length: partCount }, (_, part) => ({ program, place, part })));
  // A program that ends looks for all that run from its file, so none ends before every window is read.
  const ends = [];
  const reading = await Promise.allSettled(windows.map(async ({ program, place, part }) => {
    // Names of one length, because some screens show the folder.
    const home = path.join(work, `look-${name}-${part + 1}-${place + 1}`);
    fs.cpSync(base, home, { recursive: true });
    const { data, settings: file, project } = homeFolders(home);
    const index = new DatabaseSync(path.join(data, 'index.db'));
    index.prepare('UPDATE projects SET path = replace(path, ?, ?)').run(path.dirname(homeFolders(base).project), path.dirname(project));
    index.close();
    fs.writeFileSync(file, JSON.stringify({ ...JSON.parse(fs.readFileSync(file, 'utf8')), theme: look.theme, displayLanguage: look.displayLanguage, agent: { cliPaths: { claude: path.join(work, 'no-agent.exe') } } }));
    const running = await start(program, home, path.join(work, `look-${name}-${part + 1}-${program.side}.log`));
    const prepare = (page) => (program.kind === 'port' ? page.send('Runtime.evaluate', { expression: bridgeScript(table, NOTHING_FILLED) }) : null);
    ends.push(() => end(running, home));
    return readScenes(running.page, scenes.slice(part * inPart, (part + 1) * inPart), look.size, prepare);
  }));
  for (const close of ends) await close();
  const failed = reading.find(({ status }) => status === 'rejected');
  if (failed) throw failed.reason;
  const parts = reading.map(({ value }) => value);
  const read = programs.map((_, place) => Object.assign({}, ...parts.filter((_, at) => windows[at].place === place)));
  let open = 0;
  const fileOf = (scene, side) => path.join(work, `${name}-${scene.replaceAll(/[^a-z]+/gi, '-')}-${side}`);
  for (const [place, seen] of read.entries()) {
    for (const [scene, { look: layout, picture }] of Object.entries(seen)) {
      fs.writeFileSync(`${fileOf(scene, programs[place].side)}.png`, picture);
      if (layout) fs.writeFileSync(`${fileOf(scene, programs[place].side)}.json`, layout);
    }
  }
  say(`look, ${name}: the windows took ${Math.round((performance.now() - started) / 1000)} s`);
  for (const scene of Object.keys(read[0])) {
    const [first, second] = read.map((seen) => seen[scene]);
    const files = programs.map(({ side }) => fileOf(scene, side));
    const words = [first.failed && `first: ${first.failed}`, second.failed && `second: ${second.failed}`].filter(Boolean);
    if (first.look && second.look) {
      for (const [place, layout] of evened(first.look, second.look).entries()) fs.writeFileSync(`${files[place]}.json`, layout);
      const { status, stdout, error } = spawnSync(lookProgram, files.map((file) => `${file}.json`), { encoding: 'utf8' });
      if (error) throw error;
      if (status !== 0) words.push(...stdout.trim().split('\n'));
    }
    // Each window has a home of its own.
    for (const seen of [first, second]) seen.words = seen.words?.map((line) => line.replaceAll(/(look-[a-z-]+-\d+)-\d(?=\W)/gi, '$1'));
    // A rate per hour counts up to now, so it moves while the windows are read. The section `search-usage` compares it.
    if (scene.startsWith('usage')) for (const seen of [first, second]) seen.words = seen.words?.map((line) => line.replace(/^[^\d\s]*[\d.,]+(?= ?\S+\/)/, '<rate>'));
    // Its change since the time before moves with it, by one percent at most.
    const isNear = (one, other) => scene.startsWith('usage') && /^[+-]\d+%$/.test(one) && /^[+-]\d+%$/.test(other) && Math.abs(parseInt(one, 10) - parseInt(other, 10)) <= 1;
    if (first.words && second.words) {
      const lines = Math.max(first.words.length, second.words.length);
      for (let place = 0; place < lines; place += 1) {
        const [one, other] = [first.words[place], second.words[place]];
        if (one !== other && !isNear(one ?? '', other ?? '')) words.push(`line ${place + 1}: ${one} and ${other}`);
      }
    }
    // A key that a script sends can leave the page of the port at its end, for one stop.
    const [stops, others] = [first, second].map(({ keyboard }) => keyboard.filter((stop) => stop !== 'body'));
    stops.slice(0, others.length).forEach((stop, place) => { if (stop !== others[place]) words.push(`Tab ${place + 1}: ${stop} and ${others[place]}`); });
    // More than that one stop is a keyboard that does not come back.
    const [isLost, isOtherLost] = [first, second].map(({ keyboard }) => keyboard.some((stop, place) => stop === 'body' && keyboard[place + 1] === 'body'));
    if (isLost !== isOtherLost) words.push(`Tab: the keyboard stays outside the page in the ${isLost ? 'first' : 'second'}`);
    if (words.length > 0) open += 1;
    say(`${words.length === 0 ? 'equal  ' : 'DIFFERS'} look, ${name}: ${scene}`);
    for (const line of words.slice(0, 12)) say(`  ${line.slice(0, 500)}`);
  }
  say(`look, ${name} took ${Math.round((performance.now() - started) / 1000)} s`);
  return open;
}

/**
 * Two layouts without what is known to differ and that nobody sees: how two versions of the browser name and preset a style,
 * and the last digits of a place that a part has moved to.
 */
function evened(...layouts) {
  const [first, second] = layouts.map((layout) => {
    // The newer browser gives these two values another name.
    const read = JSON.parse(layout.replaceAll(/"flow-(start|end)"/g, '"flex-$1"'));
    for (const style of [read.body, ...read.elements.map((element) => element.style)]) {
      for (const name of ['-electron-corner-smoothing', 'position-visibility', 'text-decoration-inset']) delete style[name];
      // The color of the ring is the browser's own. No ring is drawn here.
      if (style['outline-style'] === undefined || style['outline-style'] === 'none') delete style['outline-color'];
    }
    return read;
  });
  const numbers = /-?\d+(\.\d+)?/g;
  // Only a length or a matrix is a place. A time and a color have to be the same.
  const isPlace = (value) => /px|^matrix/.test(value) && !/rgb|color|gradient/.test(value);
  const isClose = (one, other) => one.replaceAll(numbers, '#') === other.replaceAll(numbers, '#')
    && one.match(numbers)?.every((number, at) => Math.abs(number - other.match(numbers)[at]) < 0.05);
  // The library of the port's screens has no title of a drawing. These are empty, and neither shows.
  for (const read of [first, second]) {
    // Where a chart measures its labels, far above the page.
    read.elements = read.elements.filter(({ tag, box }) => !(tag === 'span' && box[1] === -20000));
    for (const { tag, class: names, style } of read.elements) {
      if (tag === 'title') delete style.display;
      // The dashes of a link that waits run all the time.
      if (names.includes('workflow-link-flow')) delete style['stroke-dashoffset'];
    }
  }
  if (first.elements.length === second.elements.length) for (const [at, { style, box }] of first.elements.entries()) {
    const other = second.elements[at];
    // dnd-kit leaves `transition: transform 0s linear` on a row that rests. It stops the fade of the row's color.
    if (style['transition-property'] === 'transform' && !/[1-9]/.test(style['transition-duration'] ?? '')) {
      for (const name of Object.keys({ ...style, ...other.style })) if (name.startsWith('transition-')) { delete style[name]; delete other.style[name]; }
    }
    if (isClose(String(box), String(other.box))) other.box = box;
    for (const [name, value] of Object.entries(style)) if (isPlace(value) && isClose(value, other.style[name] ?? '')) other.style[name] = value;
  }
  return [first, second].map((layout) => JSON.stringify(layout));
}

/** The home that every look starts on: the base, with what the scenes show. */
async function makeLookBase(original, base, isSettings) {
  const home = path.join(work, 'look-base');
  fs.cpSync(base, home, { recursive: true });
  const index = new DatabaseSync(path.join(homeFolders(home).data, 'index.db'));
  index.prepare('UPDATE projects SET path = ?').run(homeFolders(home).project);
  index.close();
  const running = await start(original, home, path.join(work, 'look-base.log'));
  await running.page.evaluateWhenReady(() => window.electronAPI.projects.getCurrent().then((project) => !!project));
  await running.page.evaluate(`async (places) => (${seed})({ api: window.electronAPI, places })`, placesOf(home));
  if (isSettings) await running.page.evaluate(`async (places) => (${seedSettings})({ api: window.electronAPI, places })`, placesOf(home));
  await sleep(2500);
  await end(running, home);
  if (isSettings) {
    writeUsage(home);
    // The first steps have scenes of their own. Here their list would open over the first scene of each window.
    const { data, settings: file } = homeFolders(home);
    const known = new DatabaseSync(path.join(data, 'index.db'));
    const onboardedProjectIds = known.prepare('SELECT id FROM projects').all().map(({ id }) => id);
    known.close();
    fs.writeFileSync(file, JSON.stringify({ ...JSON.parse(fs.readFileSync(file, 'utf8')), onboardedProjectIds }));
  }
  // The list says how long ago an item was made.
  const { data } = homeFolders(home);
  for (const one of fs.readdirSync(path.join(data, 'projects')).filter((name) => name.endsWith('.db'))) {
    const board = new DatabaseSync(path.join(data, 'projects', one));
    board.exec("UPDATE backlog_tasks SET created_at = '2026-01-02T03:04:05.678Z', updated_at = '2026-01-02T03:04:05.678Z'");
    board.close();
  }
  return home;
}

async function main() {
  const isControl = process.argv.includes('--control');
  const only = process.argv.find((word) => word.startsWith('scene='))?.slice('scene='.length);
  const wanted = process.argv.slice(2).filter((word) => word !== '--control' && !word.startsWith('scene='));
  const isLook = wanted[0] === 'look';
  const isSettings = isLook && wanted[1] === 'settings';
  const named = wanted.slice(isSettings ? 2 : 1);
  const looks = named.length === 0 ? WHOLE_LOOKS : named;
  if (isLook && !fs.existsSync(lookProgram)) throw new Error('build the comparison first: cargo build -p kangentic-ui-kit --example look');
  if (isLook) for (const one of looks) if (!LOOKS[one]) throw new Error(`No start ${one}. There are: ${Object.keys(LOOKS).join(', ')}`);
  const short = looks.filter((one) => LOOKS[one]?.isShort);
  if (isLook && !isSettings && short.length > 0) throw new Error(`${short.join(', ')}: only "look settings" has scenes for it`);
  const sections = isLook ? [] : wanted.length === 0 ? SECTIONS : wanted.map((one) => {
    const found = SECTIONS.find((section) => section.name === one);
    if (!found) throw new Error(`No section ${one}. There are: ${SECTIONS.map((section) => section.name).join(', ')}`);
    return found;
  });
  let open = 0;
  try {
    const original = { ...describeProgram('electron-build'), side: 'original' };
    const programs = [original, { ...original, side: 'control' }];
    if (!isControl) {
      // A copy, so that a build can replace the program while this runs.
      const program = path.join(work, name);
      fs.copyFileSync(portProgram, program);
      programs[1] = { ...describeProgram(`port:${program}`), side: 'port' };
    }
    const base = await makeBase(original);
    for (const section of sections) open += await compare(section, base, programs);
    if (isLook) {
      const lookBase = await makeLookBase(original, base, isSettings);
      for (const one of looks) open += await compareLook(one, lookBase, programs, isSettings, only);
    }
    say(open === 0 ? 'Both programs did the same.' : `${open} differences.`);
  } finally {
    await stopRunningProgram();
    if (open > 0) say(`homes, logs and what was compared: ${work}`);
  }
  return open === 0 ? 0 : DIFFERS;
}

/**
 * Does the work in a program of its own, because Node 24.15 can end without a word while it connects to a page
 * (`findPage` in scripts/port-bench/cdp.mjs). The windows end with it, and the port's cores are made to outlive them.
 */
function watchOver() {
  const { status } = spawnSync(process.execPath, [fileURLToPath(import.meta.url), ...process.argv.slice(2)], {
    env: { ...process.env, [WORK]: work }, stdio: 'inherit',
  });
  if (status === 0) {
    // The browsers let go of their files a little later. What cannot go stays in the folder for temporary files.
    try { removeFolder(work); } catch { /* see above */ }
    return 0;
  }
  if (status === DIFFERS) return 1;
  say(`The work ended early with ${status === null ? 'no code' : `0x${(status >>> 0).toString(16)}`}. 0xc0000409 is a crash of Node itself: run it again.`);
  // The port opens the original's homes too, and a look names its homes by their place.
  const homes = fs.existsSync(path.join(work, name)) ? fs.readdirSync(work).filter((one) => /-(port|original)$|^look-.+-\d-2$/.test(one)) : [];
  for (const folder of homes) {
    try {
      execFileSync(path.join(work, name), ['stop'], { env: buildEnvironment(path.join(work, folder)), stdio: 'inherit' });
    } catch (error) {
      say(`the core of ${folder} may still run: ${error.message}`);
    }
  }
  return 2;
}

process.exitCode = process.env[WORK] === undefined ? watchOver() : await main();
