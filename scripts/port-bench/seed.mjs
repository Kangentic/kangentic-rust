/**
 * The home folder every run starts from: settings, a project with a large change in it, and a board of
 * 100 tasks, or as many as `--cards` says. The Electron build makes it once. The port opens the same
 * files, because it reads 0.74.0's data.
 */
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { sleep } from './cdp.mjs';
import { placeOf } from './page-probes.mjs';
import { buildEnvironment, homeFolders, repositoryRoot, startProgram } from './programs.mjs';

/** The cards of each column, of 100. Planning stays empty: it is the column that starts agents. */
const CARDS_OF_100 = [['To Do', 40], ['Executing', 20], ['Code Review', 15], ['Testing', 15], ['Merge', 10]];

/** The same shares of another number of cards, which has to be a multiple of 20. */
export function cardsPerLane(count) {
  if (!Number.isInteger(count) || count < 20 || count % 20 !== 0) throw new Error('--cards has to be a multiple of 20');
  return CARDS_OF_100.map(([lane, share]) => [lane, (share * count) / 100]);
}
export const AGENT_LANE = 'Planning';
export const DRAG_LANES = ['To Do', 'Executing'];

/** One task's description holds this word, and nothing else does. */
export const SEARCH_WORD = 'zebrafinch';

const MOCK_AGENT = path.join(repositoryRoot, 'scripts', 'port-bench', 'mock-terminal-agent.cmd');

const LARGE_FILE = 'src/a-large-file.ts';
const LARGE_FILE_LINES = 12_000;
const OTHER_CHANGED_FILES = 150;
/** The first line of the large file differs, so the open diff shows this text near its top. */
export const CHANGED_TEXT = 'changedLine0';

const settings = {
  hasCompletedFirstRun: true,
  displayLanguage: 'en',
  hasAnsweredLanguageSuggestion: true,
  autoUpdate: false,
  stayAwake: false,
  windowBounds: { x: 60, y: 60, width: 1600, height: 1000 },
  windowMaximized: false,
  notifications: {
    muted: true,
    desktop: { onAgentIdle: false, onAgentCrash: false, onPlanComplete: false },
    toasts: { onAgentIdle: false, onAgentCrash: false, onPlanComplete: false, durationSeconds: 5, maxCount: 5 },
    cooldownSeconds: 60,
  },
  git: { worktreesEnabled: false, autoFetch: false },
  agent: { permissionMode: 'acceptEdits', cliPaths: {} },
};

function fileLine(index, isChanged) {
  return isChanged
    ? `export const changedLine${index} = compute(${index}, 'after');`
    : `export const originalLine${index} = compute(${index}, 'before');`;
}

function writeFiles(project, isChanged) {
  const lines = (count) => Array.from({ length: count }, (_unused, index) => fileLine(index, isChanged && index % 3 === 0));
  fs.mkdirSync(path.join(project, 'src', 'parts'), { recursive: true });
  fs.writeFileSync(path.join(project, LARGE_FILE), `${lines(LARGE_FILE_LINES).join('\n')}\n`);
  for (let file = 0; file < OTHER_CHANGED_FILES; file += 1) {
    fs.writeFileSync(path.join(project, 'src', 'parts', `part-${file}.ts`), `${lines(60).join('\n')}\n`);
  }
}

function makeProject(home) {
  const { project } = homeFolders(home);
  const environment = buildEnvironment(home);
  const git = (...gitArguments) => execFileSync('git', gitArguments, { cwd: project, env: environment, stdio: 'ignore' });
  writeFiles(project, false);
  git('init', '-b', 'main');
  git('config', 'user.name', 'port-bench');
  git('config', 'user.email', 'port-bench@example.invalid');
  git('config', 'core.autocrlf', 'false');
  git('add', '.');
  git('commit', '-m', 'start');
  writeFiles(project, true);
}

/**
 * Copy a seeded home that nothing uses. The database names the project by its whole path, so that moves too. A home that was
 * seeded for another task has the project under the name of that one, and the copy gets the name of this run.
 */
export function copyHome(from, to) {
  fs.cpSync(from, to, { recursive: true });
  const { data, project } = homeFolders(to);
  const database = new DatabaseSync(path.join(data, 'index.db'));
  try {
    const seeded = database.prepare('SELECT path FROM projects').get().path;
    const copied = path.join(path.dirname(project), path.basename(seeded));
    if (copied !== project) fs.renameSync(copied, project);
    database.prepare('UPDATE projects SET path = ?, name = ?').run(project, path.basename(project));
  } finally {
    database.close();
  }
}

/** The home without a board: settings that start `agent` for Claude, and the project. */
export function makeHome(home, { mostAgents = 20, agent = MOCK_AGENT } = {}) {
  const folders = homeFolders(home);
  for (const folder of [folders.project, folders.temporary, path.join(folders.user, 'AppData', 'Roaming'), path.join(folders.user, 'AppData', 'Local')]) {
    fs.mkdirSync(folder, { recursive: true });
  }
  const forAgents = { ...settings.agent, maxConcurrentSessions: mostAgents, cliPaths: { claude: agent } };
  fs.writeFileSync(folders.settings, JSON.stringify({ ...settings, agent: forAgents }));
  fs.writeFileSync(folders.modeFile, 'quiet');
  makeProject(home);
}

/** Make the home folder and return the ids the measurements use. */
export async function seedHome(program, home, logFile, count = 100, options = {}) {
  makeHome(home, options);
  const running = await startProgram(program, home, { logFile });
  const { page } = running;
  try {
    await page.waitFor(() => typeof window.electronAPI?.projects?.openByPath === 'function', undefined, { what: 'the app' });
    await sleep(3000);
    running.sendToBack();
    return await fillBoard(page, home, count);
  } finally {
    await running.stop();
  }
}

/** Opens the project in a running Electron 0.74.0, fills its board, and returns the ids of the cards. */
export async function fillBoard(page, home, count) {
  const lanes = cardsPerLane(count);
  const { project } = homeFolders(home);
  const seeded = await page.evaluate(async ({ project, lanes, word }) => {
    const bridge = window.electronAPI;
    await bridge.projects.openByPath(project);
    const laneIds = Object.fromEntries((await bridge.swimlanes.list()).map((lane) => [lane.name, lane.id]));
    for (const [name] of lanes) await bridge.swimlanes.update({ id: laneIds[name], auto_spawn: false });
    const cards = {};
    for (const [name, count] of lanes) {
      cards[name] = [];
      for (let index = 1; index <= count; index += 1) {
        const task = await bridge.tasks.create({
          title: `${name} card ${index}: check how the board behaves`,
          description: `A description of a few lines, as a real card has.\n${name === 'Merge' && index === 1 ? word : 'Nothing special.'}`,
          swimlane_id: laneIds['To Do'],
          useWorktree: false,
        });
        if (name !== 'To Do') {
          await bridge.tasks.move({ taskId: task.id, targetSwimlaneId: laneIds[name], targetPosition: 0 });
        }
        cards[name].push(task.id);
      }
    }
    return cards;
  }, { project, lanes, word: SEARCH_WORD });
  await page.send('Page.reload');
  await sleep(2000);
  const skip = await page.waitFor(placeOf, { selector: '[data-testid="onboarding-skip"]' }, { timeoutMs: 5000 }).catch(() => null);
  if (skip) await page.click(skip);
  // Let the search index and the first-run work finish, so no measured start pays for them.
  await sleep(8000);
  return { cards: seeded, count };
}
