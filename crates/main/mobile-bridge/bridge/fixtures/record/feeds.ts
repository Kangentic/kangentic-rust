// What a phone's board is told while sessions, the queue and starting tasks change.
import { EventEmitter } from 'node:events';
import { mock } from 'node:test';
import type { QueueSnapshot, QueueTask, Session } from '../../../../../../src/shared/types';
import { mobileBridgeReporter } from '../../../../../../src/main/mobile-bridge/mobile-bridge-report';
import { QueuePlaceFeed } from '../../../../../../src/main/mobile-bridge/queue-place-feed';
import { SessionLifecycleBoardFeed } from '../../../../../../src/main/mobile-bridge/session-lifecycle-feed';
import { SpawnProgressFeed } from '../../../../../../src/main/mobile-bridge/spawn-progress-feed';
import { clearSpawnProgress, createProgressCallback } from '../../../../../../src/main/transition-engine/spawn-progress';

type Step = [string, unknown?, unknown?];

const START_MS = 1_000_000;

function runFeeds(steps: Step[]): unknown {
  mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'], now: START_MS });
  const log: unknown[] = [];
  const note = (entry: Record<string, unknown>): void => { log.push({ at: Date.now() - START_MS, ...entry }); };
  mobileBridgeReporter.report = (error, options) => {
    note({ report: (error as Error).name, tags: options?.tags ?? {} });
    return true;
  };
  const manager = new EventEmitter();
  let line: QueueSnapshot | null = { columns: [], global: [] };
  let held: Session[] = [];
  let owners: Record<string, string | null> = {};
  const sessionManager = Object.assign(manager, {
    getSession: (id: string) => held.find((session) => session.id === id),
    getSessionTaskId: (id: string) => held.find((session) => session.id === id)?.taskId,
    getSessionProjectId: (id: string) => held.find((session) => session.id === id)?.projectId,
  });
  const lifecycle = new SessionLifecycleBoardFeed({
    sessionManager: sessionManager as never,
    boardEvents: { emitBoardChanged: (event) => { note({ board: event }); } },
  });
  const queue = new QueuePlaceFeed({
    sessionManager: sessionManager as never,
    readSnapshot: () => {
      note({ reads: 'the line' });
      if (!line) throw new TypeError('the database is gone');
      return line;
    },
  });
  const progress = new SpawnProgressFeed({
    resolveProjectIdForTask: (taskId) => {
      note({ asks: taskId });
      if (owners[taskId] === 'throws') throw new TypeError('the database is gone');
      return owners[taskId] ?? null;
    },
  });
  const window = { isDestroyed: () => false, webContents: { isDestroyed: () => false, send: () => undefined } } as never;
  const ends = new Map<string, () => void>();
  const start = (): void => { lifecycle.start(); queue.start(); progress.start(); };
  start();
  for (const [what, first, second] of steps) {
    if (what === 'wait') for (let passed = 0; passed < (first as number); passed += 100) mock.timers.tick(100);
    else if (what === 'start') start();
    else if (what === 'line') line = first as QueueSnapshot | null;
    else if (what === 'held') held = first as Session[];
    else if (what === 'owners') owners = first as Record<string, string | null>;
    else if (what === 'queue') manager.emit('queue-changed');
    else if (what === 'exit') manager.emit('exit', first, 0, false);
    else if (what === 'changed' || what === 'removed') manager.emit(`session-${what}`, (first as Session).id, first);
    else if (what === 'words') createProgressCallback(window, first as string)(second as string);
    else if (what === 'words-end') clearSpawnProgress(window, first as string);
    else if (what === 'listen') {
      ends.set(first as string, first === 'places'
        ? queue.onQueuePlacesChanged((projectId, taskIds) => { note({ places: { projectId, taskIds } }); })
        : progress.onTaskSpawnProgressChanged((projectId, taskId) => { note({ words: { projectId, taskId } }); }));
    } else if (what === 'unlisten') ends.get(first as string)?.();
    else if (what === 'flush') queue.flush();
    else {
      lifecycle.dispose();
      queue.dispose();
      progress.dispose();
    }
  }
  lifecycle.dispose();
  queue.dispose();
  progress.dispose();
  for (const taskId of ['t1', 't2', 't3']) clearSpawnProgress(window, taskId);
  mock.timers.reset();
  return log;
}

const wait = (ms: number): Step => ['wait', ms];
const session = (id: string, more: Partial<Session> = {}): Session => ({
  id, taskId: `task-of-${id}`, projectId: 'p1', pid: 5, status: 'running', shell: 'bash', cwd: '/work', startedAt: '2026-01-01T00:00:00.000Z', exitCode: null, resuming: false, agentSessionId: null, ...more,
});
const terminal = (id: string, more: Partial<Session> = {}): Session => session(id, { transient: true, ...more });
const queued = (taskId: string, projectId = 'p1', title: string | null = `Task ${taskId}`): QueueTask =>
  ({ sessionId: `session-${taskId}`, taskId, projectId, projectName: 'Alpha', title, displayId: 1 });
const lineOf = (...global: QueueTask[]): Step => ['line', { columns: [], global }];
const column = (maxAgents: number, ...waiting: QueueTask[]): QueueSnapshot['columns'][number] =>
  ({ projectId: 'p1', swimlaneId: 'lane', columnName: 'Doing', maxAgents, holders: [queued('holder')], waiting });
const [T1, T2, T3] = [queued('t1'), queued('t2'), queued('t3', 'p2')];
const PLACES: Step = ['listen', 'places'];
const WORDS: Step = ['listen', 'words'];
const QUEUE: Step = ['queue'];
const OWNERS: Step = ['owners', { t1: 'p1', t2: 'p2' }];
const words = (taskId: string, text: string): Step => ['words', taskId, text];

const feedInputs: Array<[Step[]]> = [
  // A task's session, told at once and again a second later.
  [[['changed', session('a')], wait(500), ['changed', session('a')], ['removed', session('a')], ['changed', session('b')], wait(2000), ['changed', session('a')], wait(2000)]],
  [[['exit', 'a'], ['held', [session('a'), terminal('b'), session('c', { taskId: '' }), session('d', { projectId: '' })]], ['exit', 'a'], ['exit', 'b'], ['exit', 'c'], ['exit', 'd'], ['changed', session('c', { taskId: '' })], ['removed', session('d', { projectId: '' })], wait(1500)]],
  [[['start'], ['changed', session('a')], ['dispose'], wait(2000), ['changed', session('a')], ['start'], ['changed', session('a')], ['dispose']]],
  // A Command Terminal starts, gets a name and ends.
  [[['changed', terminal('a')], ['changed', terminal('a', { status: 'exited' })], ['changed', terminal('a', { commandTerminalLabel: null })], ['changed', terminal('a', { commandTerminalLabel: 'Fix' })], ['changed', terminal('a', { commandTerminalLabel: 'Fix' })], ['removed', terminal('a')], ['changed', terminal('a')], wait(2000)]],
  [[['changed', terminal('a', { status: 'exited' })], ['removed', terminal('a', { status: 'exited' })], ['changed', terminal('b', { projectId: '' })], ['changed', terminal('b')], ['removed', terminal('b', { projectId: '' })]]],
  // Nobody a phone sees.
  [[{ workflowId: 'w' }, { shellFor: { kind: 'task', taskId: 't1' } }, { designAgentFor: 't1' }].flatMap((owner): Step[] => [['changed', terminal('a', owner as Partial<Session>)], ['removed', terminal('a', owner as Partial<Session>)]])],
  [[['held', [session('a', { shellFor: { kind: 'task', taskId: 't1' } } as Partial<Session>)]], ['exit', 'a'], wait(2000)]],
  [[['changed', session('a', { workflowId: '', designAgentFor: null })], ['changed', terminal('b', { workflowId: null })]]],
  // The line moves up.
  [[PLACES, lineOf(T1, T2, T3), QUEUE, QUEUE, ['changed', terminal('x', { workflowId: 'w' })], wait(200), lineOf(T2, T3), QUEUE, wait(50), ['removed', terminal('x', { workflowId: 'w' })], wait(200), QUEUE, wait(200), lineOf(), QUEUE, wait(200)]],
  [[PLACES, lineOf(queued('terminal', 'p1', null), T1, { ...T2, sessionId: null }), QUEUE, wait(200)]],
  [[PLACES, ['line', { columns: [column(2, T1, T2)], global: [T1, T2, T3] }], QUEUE, wait(200), ['line', { columns: [column(3, T1, T2)], global: [T1, T2, T3] }], QUEUE, wait(200), lineOf(T1, T2, T3), QUEUE, wait(200)]],
  [[lineOf(T1), QUEUE, wait(200), ['flush'], PLACES, ['flush'], ['flush'], ['unlisten', 'places'], QUEUE, PLACES, ['flush'], QUEUE, ['unlisten', 'places'], wait(200), PLACES, ['flush']]],
  [[PLACES, lineOf(T1), ['flush'], ['line', null], QUEUE, wait(200), lineOf(T1, T2), QUEUE, wait(200), QUEUE, ['dispose'], wait(200), ['flush'], ['start'], QUEUE, wait(200)]],
  // The words on a starting task.
  [[OWNERS, WORDS, words('t1', 'Fetching...'), wait(200), words('t1', 'Creating worktree...'), words('t1', 'Starting agent...'), words('t2', 'Waiting (2 ahead)'), wait(1000), words('t1', 'Starting agent...'), wait(1500), words('t1', 'Starting agent...'), ['words-end', 't1'], wait(1500), words('t1', 'Fetching...'), ['words-end', 't1'], wait(1500)]],
  [[OWNERS, WORDS, words('t1', 'One'), wait(100), words('t1', 'Two'), words('t1', 'One'), wait(3000), ['words-end', 't3'], words('t1', ''), wait(3000)]],
  // Nobody listens, a task in no project, and a database that is gone.
  [[OWNERS, words('t1', 'One'), wait(1500), WORDS, words('t1', 'One'), words('t1', 'Two'), wait(1500), words('t1', 'Three'), wait(1500), ['unlisten', 'words'], words('t1', 'Four')]],
  [[['owners', { t1: null, t2: 'throws', t3: '' }], WORDS, words('t1', 'One'), words('t1', 'Two'), wait(3000), words('t1', 'Two'), words('t2', 'One'), wait(1500), OWNERS, words('t2', 'Two'), words('t3', 'One'), words('t1', 'Three'), wait(1500)]],
  // Words nobody touched for two minutes.
  [[OWNERS, WORDS, words('t1', 'One'), wait(120_100), words('t2', 'One'), words('t1', 'One'), wait(125_000), ['words-end', 't1'], ['words-end', 't2'], wait(2000)]],
  [[OWNERS, WORDS, words('t1', 'One'), wait(100), words('t1', 'Two'), ['dispose'], wait(2000), words('t1', 'Three'), ['start'], words('t1', 'Four')]],
];

export default { feeds: { call: runFeeds, inputs: feedInputs } };
