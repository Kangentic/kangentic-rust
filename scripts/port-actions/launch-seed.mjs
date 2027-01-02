/**
 * The home folder of `launch.mjs`: a repository as large as a real one, with an origin on the same disk, a `node_modules`
 * that git ignores, and tasks with and without a worktree. Electron 0.74.0 makes the board, and both programs open it.
 */
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { sleep } from '../port-bench/cdp.mjs';
import { placeOf } from '../port-bench/page-probes.mjs';
import { buildEnvironment, homeFolders, startProgram } from '../port-bench/programs.mjs';

/** They are neighbors: a drag to a far column scrolls the board, and the card lands in another one. */
export const LANES = { agents: 'Planning', ownSession: 'Executing' };
/** How many tasks of each kind the board has. A measured start takes the next one that nobody used. */
export const TASKS = { plain: 80, tree: 60 };

const FOLDERS = 100;
const FILES_OF_EACH = 34;
const LINES = 60;
const MODULES = 300;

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
  // The regular fetch would come in between, and decide which start finds a fresh one.
  git: { worktreesEnabled: true, autoFetch: false, prAutoRefresh: false },
  agent: { permissionMode: 'acceptEdits', cliPaths: {} },
};

function makeRepository(home) {
  const { project } = homeFolders(home);
  const environment = buildEnvironment(home);
  const git = (...gitArguments) => execFileSync('git', gitArguments, { cwd: project, env: environment, stdio: 'ignore' });
  for (let folder = 0; folder < FOLDERS; folder += 1) {
    const inside = path.join(project, 'src', `area-${folder % 10}`, `part-${folder}`);
    fs.mkdirSync(inside, { recursive: true });
    for (let file = 0; file < FILES_OF_EACH; file += 1) {
      const lines = Array.from({ length: LINES }, (_unused, line) => `export const value${line} = compute(${folder}, ${file}, ${line});`);
      fs.writeFileSync(path.join(inside, `file-${file}.ts`), `${lines.join('\n')}\n`);
    }
  }
  const modules = path.join(project, 'node_modules', 'a-package');
  fs.mkdirSync(modules, { recursive: true });
  for (let file = 0; file < MODULES; file += 1) fs.writeFileSync(path.join(modules, `file-${file}.js`), 'module.exports = 1;\n');
  fs.writeFileSync(path.join(project, '.gitignore'), 'node_modules\nsetup-done\n');
  const origin = path.join(home, 'origin.git');
  git('init', '-b', 'main');
  git('config', 'user.name', 'port-bench');
  git('config', 'user.email', 'port-bench@example.invalid');
  git('add', '.');
  git('commit', '-m', 'start');
  git('init', '--bare', '-b', 'main', origin);
  git('remote', 'add', 'origin', origin);
  git('push', '-u', 'origin', 'main');
}

/** Runs in Electron's page: the tasks, and one column whose agents get a session of their own. */
async function fillBoard({ project, tasks, ownSession }) {
  const bridge = window.electronAPI;
  await bridge.projects.openByPath(project);
  const lanes = Object.fromEntries((await bridge.swimlanes.list()).map((lane) => [lane.name, lane.id]));
  await bridge.swimlanes.update({ id: lanes[ownSession], session_target: 'isolated', session_spawn_strategy: 'always_spawn_new' });
  const cards = {};
  for (const [kind, count] of Object.entries(tasks)) {
    cards[kind] = [];
    for (let index = 1; index <= count; index += 1) {
      const task = await bridge.tasks.create({
        title: `${kind} ${String(index).padStart(3, '0')}`, description: 'What this task is about.\nNothing special.', swimlane_id: lanes['To Do'], useWorktree: kind === 'tree',
      });
      cards[kind].push(task.id);
    }
  }
  return { cards, lanes };
}

/** Make the home. `agent` is the stand-in for the agent, and `mostAgents` more than any run starts, so none is queued. */
export async function seedLaunch(electron, home, logFile, { agent, mostAgents }) {
  const folders = homeFolders(home);
  for (const folder of [folders.project, folders.temporary, folders.user]) fs.mkdirSync(folder, { recursive: true });
  fs.writeFileSync(folders.settings, JSON.stringify({ ...settings, agent: { ...settings.agent, cliPaths: { claude: agent }, maxConcurrentSessions: mostAgents } }));
  fs.writeFileSync(folders.modeFile, 'quiet');
  makeRepository(home);
  const running = await startProgram(electron, home, { logFile });
  const { page } = running;
  try {
    await page.waitFor(() => typeof window.electronAPI?.projects?.openByPath === 'function', undefined, { what: 'the app' });
    await sleep(3000);
    const seeded = await page.evaluate(fillBoard, { project: folders.project, tasks: TASKS, ownSession: LANES.ownSession });
    await page.send('Page.reload');
    await sleep(2000);
    const skip = await page.waitFor(placeOf, { selector: '[data-testid="onboarding-skip"]' }, { timeoutMs: 5000 }).catch(() => null);
    if (skip) await page.click(skip);
    await sleep(8000);
    return { ...seeded, count: TASKS.plain + TASKS.tree };
  } finally {
    await running.stop();
  }
}

/**
 * Give every new worktree of a home a Post-Worktree Script. Nothing may run on the home. The project's own file, because
 * Electron copies the settings into it when it makes a project, and they win.
 */
export function addWorktreeScript(home, script) {
  changeGitSettings(home, { initScript: script });
}

/** Let origin wait before it answers, as one far away does, and turn on the setting that lets a drag fetch ahead. */
export function slowOrigin(home, milliseconds) {
  changeGitSettings(home, { autoFetch: true });
  const answer = `/usr/bin/sleep ${milliseconds / 1000}; git-upload-pack`;
  execFileSync('git', ['config', 'remote.origin.uploadpack', answer], { cwd: homeFolders(home).project, env: buildEnvironment(home) });
}

function changeGitSettings(home, change) {
  const file = path.join(homeFolders(home).project, '.kangentic', 'config.json');
  const saved = JSON.parse(fs.readFileSync(file, 'utf8'));
  saved.git = { ...saved.git, ...change };
  fs.writeFileSync(file, JSON.stringify(saved));
}
