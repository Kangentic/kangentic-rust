// What the app cleans up when it quits, and how it is ended when that takes too long.
import { mock } from 'node:test';
import { answerSessionPool } from '../../../../../src/main/retrieval/answer-session-pool';
import { browserPaneRegistry } from '../../../../../src/main/browser/browser-pane-registry';
import { projectDbs } from '../../../../../src/main/db/database';
import { spareWorktreePool } from '../../../../../src/main/git/spare-worktree';
import { popOutWindowManager } from '../../../../../src/main/pop-out/pop-out-window-manager';
import { noteQuitBy, resetQuitBy } from '../../../../../src/main/quit-cause';
import { startHardShutdownFailsafe, syncShutdownCleanup } from '../../../../../src/main/shutdown';
import type { Session } from '../../../../../src/shared/types';
import { session } from '../../../ipc/task-lifecycle/fixtures/record/small';
import { openDatabases } from '../../../ipc/task-lifecycle/fixtures/record/world';
import { id as rowId, session as sessionRow, task as taskRow } from '../../../db/repositories/fixtures/record/harness';
import { replaceFunctions } from './electron';

interface Quit {
  sql?: Record<string, string[]>;
  sessions?: Session[];
  /** The steps that throw. */
  throws?: string[];
  neverRan?: string[];
  ephemeral?: boolean;
  restarts?: boolean;
  open?: string | null;
  allowGrace?: boolean;
  quitBy?: 'update' | 'os';
}

function cleanUp(quit: Quit): unknown {
  const done: unknown[] = [];
  /** A step that is noted, and throws when the case says so. */
  const step = (name: string, ...values: unknown[]): void => {
    done.push(values.length > 0 ? [name, ...values] : name);
    if (quit.throws?.includes(name)) throw new Error(`${name} failed`);
  };
  const steps = (name: string) => () => { step(name); };
  openDatabases({ sql: quit.sql ?? {} });
  Object.assign(browserPaneRegistry, { detachAll: steps('browserPaneRegistry.detachAll') });
  Object.assign(popOutWindowManager, { destroyAll: steps('popOutWindowManager.destroyAll') });
  Object.assign(answerSessionPool, { disposeAll: steps('answerSessionPool.disposeAll') });
  Object.assign(spareWorktreePool, { abortAllBuilds: steps('spareWorktreePool.abortAllBuilds') });
  const restore = replaceFunctions({
    stopMetricsSnapshotTimer: steps('stopMetricsSnapshotTimer'),
    stopIdleBrowserSweep: steps('stopIdleBrowserSweep'),
    stopAccounts: steps('stopAccounts'),
    destroyAllLanes: steps('destroyAllLanes'),
    stopAllCliRuns: steps('stopAllCliRuns'),
    recordAbandonedLaunches: (_file: string, launches: unknown) => { step('recordAbandonedLaunches', launches); },
    captureSessionMetrics: (...[, , , id, recordId, startedAt, type]: unknown[]) => { step('captureSession', id, recordId, startedAt, type); },
    captureWorkflowAgentUsage: (_manager: unknown, _history: unknown, of: Session) => { step('captureWorkflowAgent', of.id); },
    captureDesignAgentUsage: (_manager: unknown, _repos: unknown, of: Session) => { step('captureDesignAgent', of.id); },
    closeAll: steps('closeAll'),
  });
  const { log, error } = console;
  Object.assign(console, { log: () => {}, error: () => {} });
  resetQuitBy();
  if (quit.quitBy) noteQuitBy(quit.quitBy);
  const manager = {
    listSessions: () => quit.sessions ?? [],
    agentNeverRan: (id: string) => quit.neverRan?.includes(id) === true,
    abandonedLaunchTags: (_now: number, by: string) => [{ quit_by: by }],
    killAll: ({ allowGrace }: { allowGrace: boolean }) => { step('killAll', allowGrace); return { pids: [4242], killedCount: 2, deferredCount: 1 }; },
    dispose: steps('sessionManager.dispose'),
  };
  try {
    const report = syncShutdownCleanup({
      getSessionManager: () => manager,
      getBoardConfigManager: () => ({ detach: steps('boardConfigManager.detach') }),
      getDiffWatcher: () => ({ closeAll: steps('diffWatcher.closeAll') }),
      getTerminalSubmitScheduler: () => ({ cancelAll: steps('terminalSubmitScheduler.cancelAll') }),
      getCurrentProjectId: () => quit.open ?? null,
      deleteProjectFromIndex: (id: string) => { step('deleteEphemeralProject', id); },
      stopUpdaterTimers: steps('stopUpdaterTimers'),
      stopAnnouncementTimers: steps('stopAnnouncementTimers'),
      clearPendingTimers: steps('clearPendingTimers'),
      flushProjectSettings: steps('flushProjectSettings'),
      isEphemeral: quit.ephemeral === true,
      isRestartRequested: () => quit.restarts === true,
      allowGrace: quit.allowGrace === true,
      abandonedLaunchesFilePath: '/data/abandoned-launches.json',
    } as never);
    const rows = Object.keys(quit.sql ?? {}).map((project) => {
      const db = projectDbs.get(project)!;
      return [
        project,
        db.prepare('SELECT id, status, suspended_at, suspended_by, exited_at, agent_session_id, agent_never_ran_at FROM sessions ORDER BY id').all(),
        db.prepare('SELECT id, session_id FROM tasks ORDER BY id').all(),
      ];
    });
    return { done, report, rows };
  } finally {
    Object.assign(console, { log, error });
    restore();
    resetQuitBy();
    for (const [holder, name] of [[browserPaneRegistry, 'detachAll'], [popOutWindowManager, 'destroyAll'], [answerSessionPool, 'disposeAll'], [spareWorktreePool, 'abortAllBuilds']] as const) Reflect.deleteProperty(holder, name);
  }
}

let cards = 0;
/** A task with its number, which the app always gives it. */
const card = (name: string, more: object = {}) => taskRow(`t-${name}`, { display_id: (cards += 1), session_id: name, ...more });
/** A task with a session of its own that is live. */
const live = (name: string, status: string, more: object = {}) => [
  card(name),sessionRow(name, `t-${name}`, { status, agent_session_id: `c-${name}`, ...more }),
];
const shown = (name: string, changes: Partial<Session> = {}): Session => session(name, { taskId: `t-${name}`, ...changes });
const queued = (name: string, changes: Partial<Session> = {}): Session => shown(name, { status: 'queued', ...changes });
const T = '2026-12-02T00:00:00.000Z';
const HOST = '{"kind":"ssh","hostId":"h"}';
const WSL = '{"kind":"wsl","distro":"Ubuntu"}';

const RUNNING: Quit = { sql: { p: live('a', 'running') }, sessions: [shown('a')] };
const STEPS = [
  'flushProjectSettings', 'clearPendingTimers', 'stopUpdaterTimers', 'stopAnnouncementTimers', 'stopMetricsSnapshotTimer', 'stopIdleBrowserSweep', 'stopAccounts', 'browserPaneRegistry.detachAll',
  'destroyAllLanes', 'popOutWindowManager.destroyAll', 'answerSessionPool.disposeAll', 'stopAllCliRuns', 'spareWorktreePool.abortAllBuilds', 'boardConfigManager.detach', 'diffWatcher.closeAll',
  'terminalSubmitScheduler.cancelAll', 'recordAbandonedLaunches', 'sessionManager.dispose', 'deleteEphemeralProject', 'closeAll',
];

const quits: Quit[] = [
  {}, { allowGrace: true }, { quitBy: 'update' }, { quitBy: 'os' }, RUNNING,
  { ephemeral: true, open: 'p' }, { ephemeral: true, open: 'p', restarts: true }, { ephemeral: true }, { ephemeral: true, open: '' }, { open: 'p' },
  // Each state, and what stays as it was.
  {
    sql: { p: [
      ...live('run', 'running'), ...live('never', 'running'), ...live('host', 'running', { cli_target: HOST }), ...live('wsl', 'running', { cli_target: WSL }),
      ...live('resume', 'queued'), ...live('fresh', 'queued', { agent_never_ran_at: T }), ...live('unnamed', 'queued', { agent_session_id: null }),
      ...live('over', 'exited', { exited_at: T }), ...live('paused', 'suspended', { suspended_at: T, suspended_by: 'user' }), ...live('ended', 'running'),
    ] },
    sessions: [
      shown('run'), shown('never'), shown('host'), shown('wsl'), queued('resume'), queued('fresh'), queued('unnamed'), shown('over'), shown('paused'), shown('ended', { status: 'exited' }), shown('nobody'),
    ],
    neverRan: ['never', 'host', 'resume'],
  },
  // The row says whether it waits, not the session.
  { sql: { p: [...live('a', 'queued'), ...live('b', 'running')] }, sessions: [shown('a'), queued('b')] },
  // Agents without a record of their own.
  {
    sql: { p: [...live('w', 'running'), ...live('d', 'running'), ...live('a', 'running')] },
    sessions: [shown('w', { workflowId: 'flow', transient: true }), shown('d', { designAgentFor: 't-a', transient: true }), shown('a'), shown('both', { workflowId: 'flow', designAgentFor: 't-a' }), shown('empty', { workflowId: '', designAgentFor: '' })],
  },
  // One project after the other, in the order they are met. One whose tables are gone does not stop the next.
  {
    sql: { p: [...live('a', 'running'), ...live('c', 'running')], q: [card('b', { swimlane_id: rowId(8) }),sessionRow('b', 't-b', { status: 'running', agent_session_id: 'c-b' })] },
    sessions: [shown('a'), shown('lost', { projectId: 'nowhere' }), shown('b', { projectId: 'q' }), shown('c')],
  },
  // A task that is gone, and what is after it in its project.
  { sql: { p: [...live('a', 'running'), ...live('b', 'running')] }, sessions: [shown('a', { taskId: 'gone' }), shown('b')] },
  ...STEPS.map((name): Quit => ({ ...RUNNING, throws: [name], ephemeral: true, open: 'p', allowGrace: true })),
  { ...RUNNING, throws: STEPS, ephemeral: true, open: 'p' },
  { ...RUNNING, throws: ['killAll'], ephemeral: true, open: 'p' },
  { sql: { p: [...live('a', 'running'), ...live('b', 'running')] }, sessions: [shown('a'), shown('b')], throws: ['captureSession'] },
  // Its task has a newer session, which has ended.
  { sql: { p: [...live('a', 'running'), sessionRow('newer', 't-a', { status: 'exited', started_at: '2026-12-03T00:00:00.000Z', agent_session_id: 'c-newer' })] }, sessions: [shown('a')] },
];

/** `refuses` are the ends that fail. `after` is how long the app still runs. */
function failsafe(refuses: string[], after: number): unknown {
  const done: string[] = [];
  const end = (name: string): void => { done.push(name); if (refuses.includes(name)) throw new Error('kill EPERM'); };
  const real = { kill: process.kill, exit: process.exit, error: console.error };
  mock.timers.enable({ apis: ['setTimeout'] });
  Object.assign(process, { kill: (pid: number, signal: string) => { end(`${pid < 0 ? 'group' : 'self'} ${signal}`); return true; }, exit: (code: number) => { done.push(`exit ${code}`); } });
  Object.assign(console, { error: () => {} });
  try {
    startHardShutdownFailsafe(() => { end('told'); });
    mock.timers.tick(after);
    return done;
  } finally {
    mock.timers.reset();
    Object.assign(process, { kill: real.kill, exit: real.exit });
    Object.assign(console, { error: real.error });
  }
}

export default {
  'clean-up': { call: cleanUp, inputs: quits.map((quit): [Quit] => [quit]), now: '2026-12-23T09:08:07.654Z', files: {} },
  'failsafe-linux': {
    platform: 'linux',
    call: failsafe,
    inputs: [[[], 5999], [[], 6000], [['told'], 6000], [['group SIGKILL'], 6000], [['group SIGKILL', 'self SIGKILL'], 6000]] as Array<[string[], number]>,
  },
};
