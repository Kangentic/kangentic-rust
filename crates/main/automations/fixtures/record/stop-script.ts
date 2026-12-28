// A project's Stop script: after a pause for being idle, and before a task's processes are ended for good.
import { EventEmitter } from 'node:events';
import { projectDbs } from '../../../../../src/main/db/database';
import { heldMessagesReporter, resetHeldMessagesForTests } from '../../../../../src/main/held-messages/held-messages';
import type { ProbedProcess, TaskProbeEntry } from '../../../../../src/main/pty/process-tag/tagged-reap';
import { setShuttingDown } from '../../../../../src/main/shutdown-state';
import { stopParkedTask, stoppedProcessesMessage, type ParkedStopDeps, type ParkedTaskFacts } from '../../../../../src/main/stop-script/parked-stop';
import { resetParkedStopsForTests, startParkedStop, tickHeldOffStops } from '../../../../../src/main/stop-script/parked-stop-service';
import { classifyStopScriptError, isStopScriptRunning, runStopScript, type StopScriptOutcome } from '../../../../../src/main/stop-script/run-stop-script';
import { resetStopScriptFailureReportsForTests } from '../../../../../src/main/stop-script/stop-script-failure';
import { stopBeforeReap } from '../../../../../src/main/stop-script/terminal-stop';
import { setOffMainCliSpawner } from '../../../../../src/main/utility-process/off-main-cli';
import { contextOf, RECORD, terminal, type GivenSession } from './messages';
import { database, reports, type Reply } from './runs';
import { scenarios, type Call, type Log, type Methods } from './steps';

const TARGET = { projectId: 'project', projectPath: '/repo', taskId: 'task' };
const TREE = '/repo/.kangentic/worktrees/t1';
const SERVER = { pid: 501, startKey: 'k-501', label: 'node (vite)' };
const SIDECAR = { pid: 502, startKey: 'k-502', label: 'python3 (http.server)' };
const found = (processes: ProbedProcess[], connected = false, taskId = 'task'): TaskProbeEntry => ({ taskId, processes, connected });

/** What the decision is told. A list is one answer after the other, and its last one stays. */
interface Told {
  script?: string | null;
  off?: boolean;
  quits?: boolean[];
  parked?: Array<ParkedTaskFacts | null>;
  running?: boolean;
  pages?: number;
  probes?: Array<TaskProbeEntry | null>;
  outcome?: StopScriptOutcome;
}

function decision(told: Told, log: Log): Methods {
  const next = <Item>(items: Item[]): Item => (items.length > 1 ? items.shift()! : items[0]);
  const { quits, parked, probes } = structuredClone({
    quits: told.quits ?? [false],
    parked: told.parked ?? [{ title: 'Fix login', worktreePath: TREE }],
    probes: told.probes ?? [found([SERVER]), found([])],
  });
  const deps: ParkedStopDeps = {
    scriptOf: () => (told.script === undefined ? 'npm run stop' : told.script),
    isStoppingEnabled: () => !told.off,
    isShuttingDown: () => next(quits),
    parkedTask: () => next(parked),
    isScriptRunning: () => told.running === true,
    probe: async (target, worktreePath, connections) => { log(['probe', target.projectPath, worktreePath, connections]); return next(probes); },
    closeOffscreenLanes: () => { log(['close pages']); return told.pages ?? 0; },
    folderOf: async (target, worktreePath) => worktreePath ?? target.projectPath,
    runScript: async (taskId, script, cwd) => { log(['script', taskId, script, cwd]); return told.outcome ?? { status: 'ok' }; },
    holdMessage: (target, message) => { log(['hold', target.taskId, message]); },
    reportFailure: (target, title, failure) => { log(['failure', target.taskId, title, failure]); },
    wait: (milliseconds) => { log(['wait', milliseconds]); return new Promise((resolve) => { setTimeout(resolve, milliseconds); }); },
    now: () => new Date(),
  };
  return { stop: () => stopParkedTask(deps, TARGET) };
}

const STOP: Call[] = [['stop'], ['tick', 1_000], ['tick', 1_000]];
const decisions: Array<[Told, Call[]]> = ([
  {},
  { script: null }, { script: '' }, { off: true }, { quits: [true] },
  { parked: [null] }, { running: true },
  { probes: [null] }, { probes: [found([])] },
  { parked: [{ title: 'Fix login', worktreePath: null }] },
  // Something is connected.
  { probes: [found([SERVER], true)] }, { probes: [found([SERVER], true)], pages: 1 },
  { probes: [found([SERVER], true), found([SERVER]), found([])], pages: 1 },
  { probes: [found([SERVER], true), null], pages: 2 }, { probes: [found([SERVER], true), found([])], pages: 1 },
  // It changed while the host looked.
  { parked: [{ title: 'Fix login', worktreePath: null }, null] }, { quits: [false, true] },
  // What the script did.
  { outcome: { status: 'aborted' } },
  { outcome: { status: 'failed', failure: { kind: 'exit-code', exitCode: 1, detail: 'not recognized' } } },
  { probes: [found([SERVER])] }, { probes: [found([SERVER]), null] },
  { probes: [found([SERVER, SIDECAR]), found([SIDECAR])] },
  { probes: [found([SERVER]), found([{ ...SERVER, startKey: 'k-reused' }])] },
  { probes: [found([SERVER]), found([{ ...SERVER, pid: 9 }])] },
] satisfies Told[]).map((told) => [told, STOP]);

interface World {
  replies?: Record<string, Reply[]>;
  sessions?: Record<string, GivenSession>;
  sql?: string[];
  script?: string | null;
  off?: boolean;
  /** Folders that are there. */
  folders?: string[];
  /** The projects and their folders, when not the one. */
  projects?: Array<[id: string, path: string]>;
}

interface Child extends EventEmitter { pid?: number; exitCode: number | null; stdout: EventEmitter; stderr: EventEmitter }

function app(world: World, log: Log): Methods {
  const made = terminal(world, log);
  const db = database(world.sql);
  projectDbs.clear();
  projectDbs.set('project', db);
  resetHeldMessagesForTests();
  resetParkedStopsForTests();
  resetStopScriptFailureReportsForTests();
  reports(log, heldMessagesReporter, 'held_messages');
  for (const folder of world.folders ?? []) (globalThis as unknown as { portRecordFiles: { folders: Set<string> } }).portRecordFiles.folders.add(folder);

  const children: Child[] = [];
  process.env.KANGENTIC_TASK_ID = 'the app itself';
  setOffMainCliSpawner(((command: string, args: string[], options: { cwd: string; env: Record<string, string | undefined> }) => {
    log(['script', command, options.cwd, options.env.KANGENTIC_TASK_ID !== undefined]);
    const stream = () => Object.assign(new EventEmitter(), { resume: () => undefined, end: () => undefined });
    const child: Child = Object.assign(new EventEmitter(), {
      pid: 4242, exitCode: null, signalCode: null, stdout: stream(), stderr: stream(), stdin: stream(), kill: () => true,
      stopTree: () => { log(['script stopped']); queueMicrotask(() => child.emit('close', null, 'SIGKILL')); },
    });
    children.push(child);
    return child;
  }) as never);

  let isWindowGone = false;
  let isListBroken = false;
  const context = contextOf({
    ...made.context,
    sessionManager: Object.assign(made.context.sessionManager, {
      probeTaskProcesses: async (projectPath: string, tasks: unknown[], options: { connections: boolean }) => (await made.ask('probe', [projectPath, tasks, options.connections])) ?? null,
    }),
    projectRepo: {
      getById: (id: string) => {
        if (id === 'broken') throw new Error('database closed');
        return id === 'gone' ? undefined : { id, path: '/repo' };
      },
      list: () => {
        if (isListBroken) throw new Error('database closed');
        return (world.projects ?? [['project', '/repo']]).map(([id, path]) => ({ id, path }));
      },
    },
    boardConfigManager: { getStopScriptForPath: () => (world.script === undefined ? 'npm run stop' : world.script) },
    configManager: { load: () => ({ stopLeftoverProcesses: !world.off }) },
    mainWindow: { isDestroyed: () => isWindowGone, webContents: { send: (_channel: string, event: unknown) => { log(['window', event]); } } },
  });
  const controllers: AbortController[] = [];
  const signal = () => {
    const controller = new AbortController();
    controllers.push(controller);
    return controller.signal;
  };
  return {
    ...made.methods,
    paused: (taskId: string, projectId: string) => { startParkedStop(context, projectId, taskId); },
    look: (times: number) => { for (let tick = 0; tick < times; tick += 1) tickHeldOffStops(context); },
    reap: (projectPath: string | null, tasks: never[], isMove: boolean) => stopBeforeReap(context, projectPath, tasks, isMove ? signal() : undefined),
    run: (taskId: string, timeoutMs: number, isMove: boolean) => runStopScript({ taskId, script: 'stop', cwd: '/repo', timeoutMs, signal: isMove ? signal() : undefined }),
    running: (taskId: string) => isStopScriptRunning(taskId),
    abort: (index: number) => { controllers[index].abort(); },
    ends: (index: number, code: number, stdout: string, stderr: string) => {
      children[index].exitCode = code;
      children[index].stdout.emit('data', Buffer.from(stdout));
      children[index].stderr.emit('data', Buffer.from(stderr));
      children[index].emit('close', code, null);
    },
    fails: (index: number, message: string) => {
      children[index].pid = undefined;
      children[index].emit('error', new Error(message));
    },
    'window-gone': (isGone: boolean) => { isWindowGone = isGone; },
    'list-breaks': () => { isListBroken = true; },
    sql: (statement: string) => { db.exec(statement); },
    held: () => db.prepare('SELECT task_id, message, status FROM session_messages_sent ORDER BY rowid').all(),
    quit: () => { setShuttingDown(); },
    end: () => { setOffMainCliSpawner(null); delete process.env.KANGENTIC_TASK_ID; },
  };
}

const PAUSED = [RECORD({ suspended_by: 'auto' })];
const task = (id: string, worktreePath: string | null, title?: string) => ({ id, worktree_path: worktreePath, ...(title === undefined ? {} : { title }) });
const running = (...ids: string[]) => ({ probe: [{ value: ids.map((id) => found([SERVER], false, id)) }] });
const stopped = { probe: [{ value: [found([SERVER])] }, { value: [found([])] }] };
const LONG_ID = '7a1f2c3d-4b5e-4f60-8a71-92b3c4d5e6f7';

const scripts: Array<[World, Call[]]> = [
  // After a pause.
  [{ sql: PAUSED, replies: stopped }, [['paused', 'task', 'project'], ['paused', 'task', 'project'], ['running', 'task'], ['tick', 5_000], ['ends', 0, 0, 'done', ''], ['running', 'task'], ['tick', 1_000], ['held']]],
  [{ sql: [...PAUSED, `UPDATE tasks SET worktree_path = '${TREE}'`], folders: [TREE], replies: stopped }, [['paused', 'task', 'project'], ['ends', 0, 0, '', ''], ['tick', 1_000], ['held']]],
  [{ sql: [...PAUSED, `UPDATE tasks SET worktree_path = '${TREE}'`], replies: stopped }, [['paused', 'task', 'project'], ['ends', 0, 1, 'out\r\n', 'one\r\n the last line \r\n\r\n'], ['held']]],
  [{ sql: PAUSED, replies: running('task') }, [['paused', 'task', 'project'], ['tick', 120_000], ['held']]],
  [{ sql: PAUSED, replies: { probe: [{ value: [found([SERVER], false, 'other')] }] } }, [['paused', 'task', 'project']]],
  [{ sql: PAUSED, replies: { probe: [{ fails: 'no host' }, { value: [found([])] }] } }, [['paused', 'task', 'project'], ['paused', 'task', 'project']]],
  [{ sql: PAUSED, script: null }, [['paused', 'task', 'project'], ['paused', 'task', 'gone'], ['paused', 'task', 'broken'], ['paused', 'task', 'closed']]],
  [{ sql: PAUSED, off: true }, [['paused', 'task', 'project']]],
  // Which pauses count.
  [{ sql: [] }, [['paused', 'task', 'project'], ['paused', 'task', 'closed']]],
  ...['low_memory', 'user', 'system', null].map((by): [World, Call[]] => [{ sql: [RECORD({ suspended_by: by })] }, [['paused', 'task', 'project']]]),
  [{ sql: [RECORD({ suspended_by: 'auto', status: 'exited' })] }, [['paused', 'task', 'project']]],
  [{ sql: [...PAUSED, "UPDATE tasks SET archived_at = 't'"] }, [['paused', 'task', 'project']]],
  [{ sql: PAUSED, sessions: { session: {} } }, [['paused', 'task', 'project']]],
  // Something is connected, so it is looked at again.
  [{ sql: PAUSED, replies: { probe: [{ value: [found([SERVER], true)] }, {}, { value: [found([SERVER], true)], after: 10 }, { value: [found([SERVER])] }, { value: [found([])] }] } }, [
    ['look', 15], ['paused', 'task', 'project'], ['look', 4], ['look', 1], ['look', 5], ['look', 7], ['tick', 10], ['look', 1], ['ends', 0, 0, '', ''], ['look', 5], ['tick', 1_000], ['held'], ['look', 10],
  ]],
  [{ sql: PAUSED, replies: { probe: [{ value: [found([SERVER], true)] }, { fails: 'no host' }] } }, [['paused', 'task', 'project'], ['look', 5], ['sql', 'DELETE FROM sessions'], ['look', 5], ['look', 10]]],
  // Before a task's processes are ended.
  [{ replies: running('a', 'b', 'd') }, [['reap', '/repo', [task('a', TREE), task('b', null), task('c', '/c'), task('d', '')], false], ['ends', 0, 0, '', '']]],
  [{ folders: ['/a', '/b', '/c', '/d'], replies: running('a', 'b', 'c', 'd') }, [
    ['reap', '/repo', [task('a', '/a'), task('b', '/b'), task('c', '/c'), task('d', '/d')], true], ['tick', 10_000], ['ends', 1, 0, '', ''], ['tick', 19_999], ['ends', 2, 0, '', ''], ['tick', 1], ['ends', 0, 0, '', ''],
  ]],
  [{ folders: ['/a', '/b', '/c'], replies: running('a', 'b', 'c') }, [['reap', '/repo', [task('a', '/a'), task('b', '/b'), task('c', '/c')], true], ['abort', 0]]],
  [{ folders: ['/a', '/b'], replies: running(LONG_ID, 'b') }, [['reap', '/repo', [task(LONG_ID, '/a'), task('b', '/b', 'Fix login')], false], ['ends', 1, 2, 'boom', ''], ['tick', 59_999], ['ends', 0, 2, '', '']]],
  [{ folders: ['/a'], replies: { probe: [{ value: [found([SERVER], false, LONG_ID)] }, { value: [found([SERVER], false, 'b')] }, { value: [found([SERVER], false, 'b')] }, { value: [found([SERVER], false, 'b')] }] } }, [
    ['window-gone', true], ['reap', '/repo', [task(LONG_ID, '/a')], false], ['fails', 0, 'spawn ENOENT'], ['window-gone', false], ['reap', '/repo', [task('b', '/a')], false], ['fails', 1, 'spawn ENOENT'],
    ['reap', '/repo', [task('b', '/a')], false], ['tick', 59_999 - 30_000], ['ends', 2, 1, '', ''], ['tick', 30_001], ['reap', '/repo', [task('b', '/a')], false], ['ends', 3, 1, 'x', ''],
  ]],
  [{ replies: running('a') }, [['reap', '/elsewhere', [task('a', null)], false], ['ends', 0, 1, '', '']]],
  [{ replies: running('a') }, [['list-breaks'], ['reap', '/repo', [task('a', null)], false]]],
  [{ replies: { probe: [{ value: [] }, {}, { fails: 'no host' }] } }, [['reap', '/repo', [task('a', null)], false], ['reap', '/repo', [task('a', null)], false], ['reap', '/repo', [task('a', null)], false], ['reap', '/repo', [], false], ['reap', null, [task('a', null)], false], ['reap', '', [task('a', null)], false]]],
  [{ script: '' }, [['reap', '/repo', [task('a', null)], false]]],
  [{ off: true }, [['reap', '/repo', [task('a', null)], false]]],
  // Nothing starts once the time is up.
  [{ folders: ['/a', '/b', '/c'], replies: running('a', 'b', 'c') }, [['reap', '/repo', [task('a', '/a'), task('b', '/b'), task('c', '/c')], false], ['tick', 29_999], ['tick', 1], ['tick', 30_000]]],
  // Each project has its own pause between notices.
  [{ projects: [['project', '/repo'], ['second', '/second']], replies: { probe: [1, 2, 3].map(() => ({ value: [found([SERVER], false, 'a')] })) } }, [
    ['reap', '/repo', [task('a', null)], false], ['ends', 0, 1, '', ''], ['reap', '/second', [task('a', null)], false], ['ends', 1, 1, '', ''], ['reap', '/repo', [task('a', null)], false], ['ends', 2, 1, '', ''],
  ]],
  // Two that something is connected to, and one of them has a script that runs.
  [{ sql: [...PAUSED, "INSERT INTO tasks (id, title, display_id, swimlane_id, position, created_at, updated_at) SELECT 'two', 'U', 2, swimlane_id, 1, 't', 't' FROM tasks WHERE id = 'task'", RECORD({ id: 'record-2', task_id: 'two', suspended_by: 'auto' })],
    replies: { probe: [{ value: [found([SERVER], true)] }, { value: [found([SERVER], true, 'two')] }, { value: [found([SERVER], false, 'two')] }, { value: [found([], false, 'two')] }, { value: [found([SERVER])] }, { value: [found([])] }] } }, [
    ['paused', 'task', 'project'], ['paused', 'two', 'project'], ['run', 'task', 20_000, false], ['look', 5], ['ends', 1, 0, '', ''], ['tick', 1_000], ['look', 5], ['ends', 0, 0, '', ''], ['look', 5], ['ends', 2, 0, '', ''], ['tick', 1_000], ['held'],
  ]],
  // One run for each task.
  [{}, [['run', 'a', 5_000, false], ['run', 'a', 9_000, false], ['run', 'b', 9_000, false], ['running', 'a'], ['ends', 0, 3, '', 'no'], ['running', 'a'], ['run', 'a', 5_000, false], ['ends', 2, 0, '', '']]],
  [{}, [['run', 'a', 20_000, false], ['run', 'a', 200, false], ['tick', 200], ['running', 'a']]],
  [{}, [['run', 'a', 20_000, false], ['run', 'a', 20_000, true], ['abort', 0], ['running', 'a'], ['run', 'a', 100, true], ['abort', 1]]],
  [{}, [['run', 'a', 20_000, true], ['run', 'a', 20_000, false], ['abort', 0], ['run', 'a', 300, true], ['tick', 300], ['running', 'a']]],
  // Quitting. The original cannot take it back, so this one is the last.
  [{ sql: PAUSED }, [['quit'], ['paused', 'task', 'project'], ['reap', '/repo', [task('a', null)], false]]],
];

const errors: Array<[string, number, boolean]> = [
  ['spawn ENOENT', 1_000, false], ['spawn ENOENT', 1_000, true], [`stop script exited with code 1: ${'x'.repeat(2_000)}`, 1_000, false], ['x'.repeat(301), 1_000, false],
  ['stop script exited with code -1073741510:\n\n one \r\n two \n\n', 1_000, false], ['stop script exited with code 7:', 1_000, false], ['stop script exited with code null: x', 1_000, false], ['stop script exited with code 1', 1_000, false],
  ['stop script aborted (timeout after 1500ms) (child process killed)', 1_500, false], ['stop script killed by signal SIGKILL', 1_000, false], ['stop script exited with code 2: a\rb', 1_000, false],
];

const messages: Array<[string[], string]> = [
  [['node (vite)', 'python3 (http.server)'], '2026-01-05T09:15:42.000Z'], [['a', 'b', 'c', 'd', 'e'], '2026-01-05T09:15:42.000Z'], [['a', 'b', 'c', 'd', 'e', 'f', 'g'], '2026-12-31T23:59:59.999Z'],
];

export default {
  'stop-script-error': {
    call: (message: string, timeoutMs: number, isAborted: boolean) => {
      const controller = new AbortController();
      if (isAborted) controller.abort();
      return classifyStopScriptError(new Error(message), timeoutMs, controller.signal);
    },
    inputs: errors,
  },
  'stopped-processes': { call: (labels: string[], stoppedAt: string) => stoppedProcessesMessage(labels, new Date(stoppedAt)), inputs: messages },
  'parked-stop': scenarios(decision, decisions),
  'stop-scripts': scenarios(app, scripts),
};
