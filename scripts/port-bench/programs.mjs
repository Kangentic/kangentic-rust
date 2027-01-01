/**
 * The programs scripts/port-bench.mjs can measure, and how each is started without touching the
 * user's data, logins or keyboard.
 *
 * Every program gets one throwaway home folder with everything in it: its data, its settings, a user
 * folder and the test project. The environment is a short list built from nothing, so no login, token
 * or `KANGENTIC_*` value of this session reaches it. The one exception is `DRIVEN_SWITCHES` below.
 * PATH holds Windows, Git and the folder of this Node only, so a search for agent programs finds a
 * real one only when it is installed beside Node.
 */
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { attachToPage, freePort, sleep } from './cdp.mjs';
import { isTestBox } from '../port-spec/box.mjs';
import {
  commandLineOf, endProcesses, foregroundPid, hasShownWindow, identify, programProcesses, readProcesses, sendWindowsToBack,
} from './system.mjs';
import { testProjectOfThisRun } from './test-project.mjs';

const partsFolder = path.dirname(fileURLToPath(import.meta.url));
export const repositoryRoot = path.resolve(partsFolder, '..', '..');

const PAGE_TIMEOUT_MS = 60_000;
const CLOSE_TIMEOUT_MS = 25_000;
/** Between two looks for the window. One takes a millisecond. */
const LOOK_FOR_WINDOW_MS = 10;

/**
 * What a terminal starts: shells, and the Node that runs the mock agent. Git is not here, because the
 * app runs it for its own work. Below a shell it still counts on the agents' side.
 */
const AGENT_HOSTS = ['powershell.exe', 'pwsh.exe', 'cmd.exe', 'bash.exe', 'node.exe', 'bash', 'sh', 'dash', 'node'];

/** A covered window keeps drawing, so nothing has to be in front of what the user is doing. */
export const KEEP_DRAWING = [
  '--disable-features=CalculateNativeWinOcclusion',
  '--disable-backgrounding-occluded-windows',
  '--disable-renderer-backgrounding',
];

/**
 * In the test container a browser has no graphics card and no right to a sandbox of its own. Both programs draw their
 * terminals with WebGL there too, on the processor. The rest of the page is not drawn that way: with `--use-angle` each
 * frame of the whole window kept five of the six processors busy, and the ladder would have measured only that.
 */
export const BOX_BROWSER = ['--no-sandbox', '--enable-unsafe-swiftshader'];

/** Where the pages of the port answer on Windows, when its browser was built with the feature `driven`, as in a checkout. */
export const DRIVEN_PORT = 'KANGENTIC_DRIVEN_PORT';
/** With `1` a page draws on where other windows cover it, as those of the person at the computer do. A minimized one rests all the same. */
export const DRAWS_COVERED = 'KANGENTIC_DRAWS_COVERED';

/** The same program as users have it: without the switches that keep a covered window drawing. */
export const asUsersHaveIt = (program) => (program.kind === 'port'
  ? { ...program, environmentFor: (home, port) => ({ ...program.environmentFor(home, port), [DRAWS_COVERED]: '0' }) }
  : { ...program, argumentsFor: (home, port) => program.argumentsFor(home, port).filter((word) => !KEEP_DRAWING.includes(word)) });

/** What such a browser is started with besides, one switch in a line and without its two dashes. */
export const DRIVEN_SWITCHES = 'KANGENTIC_DRIVEN_SWITCHES';

/** Where things are on the 0.74.0 screens. The port copies the screens, so it starts from the same. */
export const SCREEN = {
  card: '[data-swimlane-name] [data-task-id]',
  cardOf: (taskId) => `[data-swimlane-name] [data-task-id="${taskId}"]`,
  cardInLane: (taskId, lane) => `[data-swimlane-name="${lane}"] [data-task-id="${taskId}"]`,
  lane: (lane) => `[data-swimlane-name="${lane}"]`,
  dragging: '.drag-overlay, .flying-card',
  terminal: '[data-testid="terminal-session-pane"]',
  terminalTab: '[data-testid="terminal-session-tab"]',
  searchInput: '[data-testid="search-palette-input"]',
  searchResult: '[data-testid="search-palette-result"]',
  /** Ctrl+Shift+F, the default of `search.togglePalette`. */
  searchKey: { key: 'F', code: 'KeyF', keyCode: 70, modifiers: 2 | 8 },
  changesButton: '[data-testid="changes-toggle"]',
  diffLine: '[data-testid="diff-editor-area"] .view-line',
  /** The editor colors a changed line only once it has worked out the differences. */
  diffMark: '[data-testid="diff-editor-area"] .line-insert',
};

function buildEntry() {
  const entry = path.join(repositoryRoot, '.vite', 'build', 'index.js');
  if (!fs.existsSync(entry)) throw new Error('There is no Electron build. Run "npm run build" first.');
  // scripts/dev.js writes its slow development bundle to the same place (scripts/drag-perf-rig.mjs).
  if (fs.readFileSync(entry, 'utf8').includes('/event-loop-lag')) {
    throw new Error('.vite/build holds a development bundle. Run "npm run build" again.');
  }
  return entry;
}

/**
 * Read a program from the command line:
 *   electron-build                 the production build in .vite/build, on this repo's Electron
 *   electron-packaged:<exe>        a packaged Electron app
 *   port:<exe>                     the Rust port
 *   port-empty:<exe>               an empty page in the port's window, the least an app with this web view takes
 */
export function describeProgram(argument) {
  const separator = argument.indexOf(':');
  const kind = separator === -1 ? argument : argument.slice(0, separator);
  const executable = separator === -1 ? null : path.resolve(argument.slice(separator + 1));
  if (executable !== null && !fs.statSync(executable, { throwIfNoEntry: false })?.isFile()) {
    throw new Error(`${executable} is not a program file`);
  }
  const requireFromHere = createRequire(import.meta.url);
  const appVersion = JSON.parse(fs.readFileSync(path.join(repositoryRoot, 'package.json'), 'utf8')).version;

  if (kind === 'electron-build' && executable === null) {
    return {
      kind,
      label: 'Electron build',
      executable: requireFromHere('electron'),
      argumentsFor: (home, port) => [
        ...KEEP_DRAWING,
        ...(isTestBox() ? BOX_BROWSER : []),
        `--remote-debugging-port=${port}`,
        '-r', path.join(partsFolder, 'electron-quiet-window.cjs'),
        buildEntry(),
        `--user-data-dir=${path.join(home, 'user-data')}`,
      ],
      environmentFor: () => ({}),
      // Started from a bare entry file, the app reports Electron's own version as its own.
      shownVersion: requireFromHere('electron/package.json').version,
      coreExecutable: null,
      screen: SCREEN,
    };
  }
  if (kind === 'electron-packaged' && executable !== null) {
    return {
      kind,
      label: 'Electron packaged',
      executable,
      argumentsFor: (home, port) => [
        ...KEEP_DRAWING,
        `--remote-debugging-port=${port}`,
        `--user-data-dir=${path.join(home, 'user-data')}`,
      ],
      environmentFor: () => ({}),
      shownVersion: appVersion,
      coreExecutable: null,
      screen: SCREEN,
    };
  }
  if ((kind === 'port' || kind === 'port-empty') && executable !== null) {
    const isEmpty = kind === 'port-empty';
    return {
      kind,
      isEmpty,
      label: isEmpty ? 'Empty page' : 'Rust port',
      executable,
      argumentsFor: () => (isEmpty ? ['empty'] : []),
      environmentFor: (home, port) => ({
        [DRIVEN_PORT]: String(port), [DRAWS_COVERED]: '1',
        // Set by hand, to try a switch of the browser with a bench. `port-first-functions.mjs` needs switches of its own and sets those.
        ...(process.env[DRIVEN_SWITCHES] ? { [DRIVEN_SWITCHES]: process.env[DRIVEN_SWITCHES] } : {}),
      }),
      shownVersion: appVersion,
      // Its core outlives the window, in a process of its own.
      coreExecutable: fs.realpathSync.native(executable),
      screen: SCREEN,
    };
  }
  throw new Error(`"${argument}" is not a program: use electron-build, electron-packaged:<exe>, port:<exe> or port-empty:<exe>`);
}

/**
 * Electron and the port, and with `against` an earlier build of the port too. `scripts/port-actions/agents-inside.mjs`
 * kept each build in a folder with the page that belongs to it, and `against` is the end of that folder's name.
 */
export function programsToCompare(executable, { against, only } = {}) {
  const kept = (file, label) => ({ ...describeProgram(`port:${file}`), label, page: path.join(path.dirname(file), 'screens') });
  const programs = [describeProgram('electron-build'), kept(executable, 'Rust port')];
  if (against) programs.push(kept(path.join(path.dirname(executable), '..', `measured-${against}`, path.basename(executable)), 'Rust port before'));
  return programs.map((program) => ({ ...program, isMeasured: !only || program.kind.startsWith(only) }));
}

/** Every folder an installed Kangentic can keep its data in (crates/shared/run-guard has the same list). */
export function liveDataFolders(environment = process.env) {
  // It has no daily app, and Linux has the folder in one place.
  if (isTestBox()) return [path.join(os.homedir(), '.config', 'kangentic')];
  const folders = [];
  if (environment.APPDATA) folders.push(path.join(environment.APPDATA, 'kangentic'));
  if (environment.USERPROFILE) folders.push(path.join(environment.USERPROFILE, 'AppData', 'Roaming', 'kangentic'));
  if (folders.length === 0) throw new Error('cannot tell where the daily Kangentic keeps its data');
  return folders;
}

/** Throw when a folder is, holds or is inside the daily app's data. */
export function refuseLiveFolder(folder, liveFolders) {
  const holds = (parent, child) => {
    const relative = path.relative(parent.toLowerCase(), child.toLowerCase());
    return relative === '' || (!relative.startsWith('..') && !path.isAbsolute(relative));
  };
  for (const live of liveFolders) {
    if (holds(live, folder) || holds(folder, live)) throw new Error(`${folder} touches the daily Kangentic's data`);
  }
}

/**
 * Throw when a packaged Electron could update itself. Its installer would replace the user's real
 * app, so its settings must say no and its update address must be gone.
 */
export function refuseUpdatingPackage(executable, settings) {
  const updateFile = path.join(path.dirname(executable), 'resources', 'app-update.yml');
  if (fs.existsSync(updateFile)) throw new Error(`Delete ${updateFile} first, or this copy can update the installed app`);
  if (settings.autoUpdate !== false) throw new Error('autoUpdate has to be off in the seeded settings');
}

/** How `programProcesses` tells a program's processes from the rest. */
export function processOptions(program) {
  return { agentHosts: AGENT_HOSTS, coreExecutable: program.coreExecutable };
}

function findGitFolder() {
  const [git] = execFileSync('where.exe', ['git'], { encoding: 'utf8' }).split(/\r?\n/);
  return path.dirname(git);
}

/** The folders of one home. The project sits where crates/shared/run-guard allows the port to open it. */
export function homeFolders(home) {
  const data = path.join(home, 'data');
  return {
    data,
    project: path.join(data, 'test-projects', testProjectOfThisRun()),
    user: path.join(home, 'user'),
    temporary: path.join(home, 'temporary'),
    settings: path.join(data, 'config.json'),
    modeFile: path.join(home, 'agent-mode.txt'),
  };
}

export function buildEnvironment(home, extra = {}, { platform = process.platform, ...options } = {}) {
  const folders = homeFolders(home);
  return { ...(platform === 'linux' ? boxSystem(folders, options) : windowsSystem(folders, options)), ...throwaway(folders), ...extra };
}

/** What a program in the test container finds of its system. It has no login and no agent. */
function boxSystem(folders, { source = process.env }) {
  const kept = ['PATH', 'LANG', 'DISPLAY', 'XAUTHORITY', 'DBUS_SESSION_BUS_ADDRESS'].filter((name) => source[name] !== undefined);
  return { ...Object.fromEntries(kept.map((name) => [name, source[name]])), SHELL: '/bin/bash', TMPDIR: folders.temporary };
}

function windowsSystem(folders, { source = process.env, gitFolder = findGitFolder() }) {
  const windows = source.SystemRoot;
  const kept = {};
  for (const name of [
    'SystemRoot', 'windir', 'SystemDrive', 'ComSpec', 'PATHEXT', 'OS', 'NUMBER_OF_PROCESSORS',
    'PROCESSOR_ARCHITECTURE', 'PROCESSOR_IDENTIFIER', 'ProgramData', 'ProgramFiles', 'ProgramFiles(x86)',
    'ProgramW6432', 'CommonProgramFiles', 'PUBLIC', 'ALLUSERSPROFILE',
  ]) {
    if (source[name] !== undefined) kept[name] = source[name];
  }
  return {
    ...kept,
    Path: [
      path.join(windows, 'System32'),
      windows,
      path.join(windows, 'System32', 'WindowsPowerShell', 'v1.0'),
      gitFolder,
      path.dirname(process.execPath),
    ].join(path.delimiter),
    USERPROFILE: folders.user,
    APPDATA: path.join(folders.user, 'AppData', 'Roaming'),
    LOCALAPPDATA: path.join(folders.user, 'AppData', 'Local'),
    TEMP: folders.temporary,
    TMP: folders.temporary,
  };
}

function throwaway(folders) {
  return {
    HOME: folders.user,
    KANGENTIC_DATA_DIR: folders.data,
    KANGENTIC_TELEMETRY: '0',
    KANGENTIC_ERROR_REPORTING: '0',
    // The app fetches its news ten seconds after a start. Nothing answers here, so it reaches no server.
    KANGENTIC_ANNOUNCEMENTS_URL: 'http://127.0.0.1:9/',
    CLAUDE_CONFIG_DIR: path.join(folders.user, '.claude'),
    CODEX_HOME: path.join(folders.user, '.codex'),
    KIMI_CODE_HOME: path.join(folders.user, '.kimi-code'),
    GIT_CEILING_DIRECTORIES: path.dirname(folders.project),
    PORT_BENCH_MODE_FILE: folders.modeFile,
  };
}

/** Says in the settings that a person saw the news of this version, so no window with it opens. Gives the settings back. */
export function withoutNews(home, shownVersion) {
  const file = homeFolders(home).settings;
  const settings = { ...JSON.parse(fs.readFileSync(file, 'utf8')), lastWhatsNewShownVersion: shownVersion };
  fs.writeFileSync(file, JSON.stringify(settings));
  return settings;
}

let runningNow = null;

/** Close the program that runs now, for a script that is told to stop. */
export async function stopRunningProgram() {
  await runningNow?.stop();
}

/** The core of a program that runs, which goes on when its window closes. */
export function coreOf(running) {
  const { program: own } = programProcesses(readProcesses(), running.root, running.options);
  const core = own.find((entry) => entry.pid !== running.root.pid && / core [\da-f]+-/.test(commandLineOf(entry.pid)));
  if (!core) throw new Error(`${running.program.label} has no core`);
  return core;
}

/**
 * The hidden window that a core keeps for the next start, with the memory it and its browser hold, and
 * what they asked for. The second does not get smaller when the window rests. Null while there is none. */
export function findWaitingWindow(program, core) {
  const processes = readProcesses();
  const window = processes.find((entry) => entry.parentPid === core.pid && entry.startedAt > core.startedAt
    && commandLineOf(entry.pid).includes('waiting-window'));
  if (!window) return null;
  const { program: own } = programProcesses(processes, window, { ...processOptions(program), coreExecutable: null });
  const megabytesOf = (field) => own.reduce((total, entry) => total + entry[field], 0) / 1024 / 1024;
  return {
    root: { pid: window.pid, startedAt: window.startedAt },
    megabytes: megabytesOf('privateBytes'),
    askedMegabytes: megabytesOf('commitBytes'),
  };
}

/**
 * Start a program on a home folder and connect to its page. `waiting` is the hidden window that this start shows, with
 * the port of its page. The program that is started ends then, and everything after that is about the window.
 */
export async function startProgram(program, home, { environment = {}, logFile, lookForPageMs, port: ownPort, waiting = null }) {
  const folders = homeFolders(home);
  refuseLiveFolder(fs.realpathSync(home), liveDataFolders());
  const settings = withoutNews(home, program.shownVersion);
  if (program.kind === 'electron-packaged') refuseUpdatingPackage(program.executable, settings);

  const port = ownPort ?? await freePort();
  const inFront = foregroundPid();
  const log = fs.openSync(logFile, 'a');
  const env = buildEnvironment(home, { ...program.environmentFor(home, port), ...environment });
  // Not before the environment, which takes some 65 ms because it looks for Git.
  const spawnedAt = Date.now();
  const inBox = isTestBox() && program.kind === 'port'
    ? await (await import('./box-window.mjs')).startPortInBox(program, env, port, log)
    : null;
  const child = inBox?.child ?? spawn(program.executable, program.argumentsFor(home, port), {
    cwd: folders.project, env, stdio: ['ignore', log, log],
  });
  fs.closeSync(log);
  let ended = false;
  if (!waiting) child.once('exit', () => { ended = true; });
  if (!inBox) {
    await new Promise((resolve, reject) => {
      child.once('spawn', resolve);
      child.once('error', reject);
    });
  }
  const root = waiting?.root ?? identify(child.pid);
  if (!root) {
    await inBox?.close();
    throw new Error('the program ended at once');
  }

  const options = { ...processOptions(program), alsoRoot: inBox?.browserPid ?? null };
  const running = {
    program,
    root,
    spawnedAt,
    options,
    page: null,
    /** When a window of the program was first seen on the screen, with or without a page in it. */
    windowShownAt: null,
    /** Whether the window in front changed to one of the program's. */
    tookForeground: () => {
      const now = foregroundPid();
      if (now === inFront) return false;
      const { program: own } = programProcesses(readProcesses(), root, options);
      return own.some((entry) => entry.pid === now);
    },
    sendToBack: () => {
      const { program: own } = programProcesses(readProcesses(), root, options);
      return sendWindowsToBack(own.map((entry) => entry.pid));
    },
    stop: async (how) => {
      // A window that waited can be gone before it showed, and then nothing else ends this.
      clearInterval(forWindow);
      const hasEnded = waiting ? () => identify(root.pid)?.startedAt !== root.startedAt : () => ended;
      const closing = stopProgram(running, hasEnded, how);
      await inBox?.close();
      return closing;
    },
  };
  runningNow = running;
  const forWindow = isTestBox() ? null : setInterval(() => {
    if (!hasShownWindow(root.pid)) return;
    running.windowShownAt = Date.now();
    clearInterval(forWindow);
  }, LOOK_FOR_WINDOW_MS);
  if (!waiting) child.once('exit', () => clearInterval(forWindow));
  try {
    running.page = await attachToPage(port, { timeoutMs: PAGE_TIMEOUT_MS, isAlive: () => !ended, everyMs: lookForPageMs });
  } catch (error) {
    await running.stop();
    throw error;
  }
  return running;
}

/**
 * Close the window as a user does, wait for every process to go, and end only what is left.
 * `keepCore` leaves the port's core running, as closing the window does for a user. A page that cannot
 * close its window, such as the empty one, says `closes: false`, and nobody waits for it.
 */
async function stopProgram(running, hasEnded, { keepCore = false, closes = true } = {}) {
  const seen = new Map();
  const note = () => {
    const { program, agents } = programProcesses(readProcesses(), running.root, running.options);
    const isCore = (entry) => entry.pid !== running.root.pid
      && running.program.coreExecutable !== null
      && entry.name === path.basename(running.program.coreExecutable).toLowerCase();
    const all = [...program, ...agents];
    // What a core started stays with it, such as the window that waits for the next start.
    const kept = new Set(keepCore ? all.filter(isCore).map((entry) => entry.pid) : []);
    for (let size = -1; size !== kept.size;) {
      size = kept.size;
      for (const entry of all) if (kept.has(entry.parentPid)) kept.add(entry.pid);
    }
    for (const entry of all) if (!kept.has(entry.pid)) seen.set(`${entry.pid}:${entry.startedAt}`, entry);
  };
  note();
  if (running.page && closes) {
    // The answer never comes when the page goes first.
    running.page.send('Runtime.evaluate', { expression: 'window.close()' }).catch(() => {});
  }
  const deadline = Date.now() + (running.page && closes ? CLOSE_TIMEOUT_MS : 0);
  const isLeft = () => {
    const current = new Set(readProcesses().map((entry) => `${entry.pid}:${entry.startedAt}`));
    return [...seen.keys()].some((key) => current.has(key));
  };
  while (Date.now() < deadline && (!hasEnded() || isLeft())) {
    note();
    await sleep(200);
  }
  running.page?.close();
  const ended = endProcesses([...seen.values()]);
  if (ended.length > 0) await sleep(1000);
  // Not before the sleep. A core that was kept still runs then, and Ctrl+C has to find it.
  runningNow = null;
  return { endedByForce: ended.map((entry) => entry.name) };
}
