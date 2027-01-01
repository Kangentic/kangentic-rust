// What the app keeps of a session while it runs, and how it pauses one.
import { EventEmitter } from 'node:events';
import { captureDesignAgentUsage } from '../../../../../../src/main/artifacts/design-agent-usage';
import { getProjectDb, projectDbs } from '../../../../../../src/main/db/database';
import * as snapshots from '../../../../../../src/main/ipc/handlers/metrics-snapshot-timer';
import * as ownCalls from '../../../../../../src/main/ipc/handlers/own-call-turn-wait';
import { registerProjectPausedTasksHandlers } from '../../../../../../src/main/ipc/handlers/project-paused-tasks';
import { persistPtyGrid } from '../../../../../../src/main/ipc/handlers/session-grid-persistence';
import { captureSessionMetrics, captureWorkflowAgentUsage } from '../../../../../../src/main/ipc/handlers/session-metrics';
import { pauseTaskSession } from '../../../../../../src/main/ipc/handlers/session-pause';
import { applySuspendDbWrites, reconcileTaskSessionRef } from '../../../../../../src/main/ipc/handlers/session-reconcile';
import * as resumes from '../../../../../../src/main/ipc/handlers/session-resume-controllers';
import * as transcripts from '../../../../../../src/main/ipc/handlers/session-transcript-path';
import * as moves from '../../../../../../src/main/ipc/handlers/task-move-controllers';
import { withTaskLock } from '../../../../../../src/main/ipc/task-lifecycle-lock';
import { isShuttingDown } from '../../../../../../src/main/shutdown-state';
import type { PtyResizeOrigin, Session, SuspendedBy } from '../../../../../../src/shared/types';
import { contextOf, Fake, openDatabases, replace, reportsTo, type World } from '../../../task-lifecycle/fixtures/record/world';
import { scenarios, type Call, type Log } from '../../../../automations/fixtures/record/steps';
import { EXECUTING, id as rowId, PLANNING, row, session as record, task } from '../../../../db/repositories/fixtures/record/harness';
import { task as taskOf } from '../../../../transition-engine/engine/fixtures/recordings/rows';
import { Messages } from './messages';

export const rowsOf = (project: string, query: string) => projectDbs.get(project)!.prepare(query).all();

/** The names a file keeps to itself. */
const inside = (module: object) => module as unknown as Record<string, unknown>;

export const live = (id: string, changes: Partial<Session> = {}): Session => ({
  id, taskId: 't', projectId: 'p', pid: null, status: 'running', shell: 'bash', cwd: '/p', startedAt: 't', exitCode: null, resuming: false, agentSessionId: null, ...changes,
});

/** Each task's work that can be called off. */
export class Signals {
  readonly byName = new Map<string, AbortController>();

  start(name: string): AbortController {
    const controller = new AbortController();
    this.byName.set(name, controller);
    return controller;
  }

  areCalledOff = () => [...this.byName].filter(([, controller]) => controller.signal.aborted).map(([name]) => name);
}

/** The lock and the rows of a task's session. */
export const taskSessions = (fake: Fake, signals: Signals): Record<string, unknown> => ({
  withTaskLock: async (taskId: string, work: () => Promise<unknown>) => {
    await fake.later('lock', taskId, signals.areCalledOff());
    try {
      return await work();
    } finally {
      fake.log(['unlock', taskId]);
    }
  },
  reconcileTaskSessionRef: (_context: unknown, projectId: string, taskId: string) => fake.ask('reconcile', projectId, taskId),
  applySuspendDbWrites: (_context: unknown, projectId: string, taskId: string, suspendedBy: string) => { fake.ask('write-suspend', projectId, taskId, suspendedBy); },
});

function app(world: World, log: Log) {
  const fake = new Fake(world, log);
  openDatabases(world);
  const events = new EventEmitter();
  const find = (id: string) => ((fake.quiet('sessions') ?? []) as Session[]).find((session) => session.id === id);
  let boardChanged = () => {};
  const sessionManager = Object.assign(events, {
    listSessions: () => (fake.quiet('sessions') ?? []) as Session[],
    getSession: find,
    getSessionProjectId: (id: string) => find(id)?.projectId ?? fake.quiet('project-of', id),
    getActivityCache: () => fake.quiet('activity') ?? {},
    isTurnHeldByBackgroundWork: () => false,
    suspend: (id: string, options?: { suspendedBy?: string }) => fake.later('suspend', id, options?.suspendedBy ?? null),
  });
  const context = contextOf(fake, {}, {
    sessionManager,
    commandTerminalHistory: { recordGrid: (id: string, grid: object) => { fake.ask('record-grid', id, grid); } },
    boardEvents: { onBoardChanged: (listener: () => void) => { boardChanged = listener; } },
  });
  Object.assign(inside(snapshots).metricsSnapshotReporter as object, {
    report: (error: Error, options: { tags: object; level?: string }) => log(['report', 'metrics_snapshot', error.message, options.tags, options.level ?? 'error']),
  });
  Object.assign(inside(transcripts).transcriptPathReporter as object, { report: reportsTo(log, 'session_transcript_path') });
  (inside(transcripts).writtenPaths as Map<string, string>).clear();
  const signals = new Signals();
  const databaseOf = getProjectDb;
  const restore = replace({
    ...taskSessions(fake, signals),
    getProjectDb: (projectId: string) => {
      const code = fake.quiet('database-fails', projectId);
      if (code) throw Object.assign(new Error(String(code)), { code });
      return databaseOf(projectId);
    },
    captureSessionMetrics: (_sessions: unknown, _rows: unknown, _usage: unknown, ...values: unknown[]) => { fake.ask('capture', ...values); },
    captureWorkflowAgentUsage: (_sessions: unknown, _usage: unknown, session: Session) => { fake.ask('capture-workflow-agent', session.id); },
    captureDesignAgentUsage: (_sessions: unknown, _usage: unknown, session: Session) => { fake.ask('capture-design-agent', session.id); },
    isShuttingDown: () => fake.quiet('shutting-down') ?? false,
  }, () => ({
    withTaskLock, reconcileTaskSessionRef, applySuspendDbWrites, getProjectDb, captureSessionMetrics, captureWorkflowAgentUsage, captureDesignAgentUsage, isShuttingDown,
  }));
  const messages = new Messages(() => registerProjectPausedTasksHandlers(context));
  const marks: Array<() => void> = [];
  return {
    end: () => {
      snapshots.stopMetricsSnapshotTimer();
      for (const release of marks) release();
      for (const [name, controller] of signals.byName) {
        resumes.releaseResumeController(name.split(' ')[0], controller);
        moves.releaseMoveController(name.split(' ')[0], controller);
      }
      restore();
    },
    now: (name: string, answer: unknown) => { world.answers = { ...world.answers, [name]: answer }; },
    execute: (project: string, statement: string) => { projectDbs.get(project)!.exec(statement); },
    rows: rowsOf,
    // A session's own calls.
    mark: (id: string) => { marks.push(ownCalls.markOwnCallSession(id)); },
    release: (index: number) => { marks[index](); },
    'in-own-call': (id: string) => ownCalls.isSessionInOwnCall(id),
    'own-turn': (id: string, name?: string) => ownCalls.waitForOwnAgentTurn(sessionManager as never, id, 'moved its task', name ? (signals.byName.get(name) ?? signals.start(name)).signal : undefined),
    event: (event: string, ...values: unknown[]) => { events.emit(event, ...values); },
    // What can be called off. A name is the task's id and a word.
    resume: (name: string) => { resumes.registerResumeController(name.split(' ')[0], signals.start(name)); },
    'resume-over': (name: string) => { resumes.releaseResumeController(name.split(' ')[0], signals.byName.get(name)!); },
    'stop-resumes': (taskId: string) => { resumes.abortInFlightResume(taskId); return signals.areCalledOff(); },
    resuming: (taskId: string) => resumes.isResumeInFlight(taskId),
    move: (name: string) => { moves.registerMoveController(name.split(' ')[0], signals.start(name)); },
    'move-over': (name: string) => { moves.releaseMoveController(name.split(' ')[0], signals.byName.get(name)!); },
    'stop-move': (taskId: string) => { moves.abortInFlightMove(taskId); return signals.areCalledOff(); },
    moving: (taskId: string) => moves.isMoveInFlight(taskId),
    'call-off': (name: string) => { signals.byName.get(name)!.abort(); },
    // What is kept of a session.
    grids: (...grids: Array<[string, number, number, PtyResizeOrigin]>) => { for (const [id, cols, rows, origin] of grids) persistPtyGrid(context, id, { cols, rows }, origin); },
    start: () => snapshots.startMetricsSnapshotTimer(sessionManager as never),
    stop: () => snapshots.stopMetricsSnapshotTimer(),
    usage: (id: string, transcriptPath?: string) => transcripts.persistTranscriptPath(context, id, { transcriptPath }),
    hook: (id: string, transcriptPath: string) => transcripts.persistHookTranscriptPath(context, id, transcriptPath),
    forget: (id: string) => transcripts.forgetTranscriptPath(id),
    // The pause.
    pause: (taskId: string, { project, by, accepts, eligible }: { project?: string; by?: SuspendedBy; accepts?: boolean; eligible?: boolean }) => pauseTaskSession(context, taskId, {
      projectId: project, suspendedBy: by,
      onAccepted: accepts ? () => { fake.ask('accepted'); } : undefined,
      stillEligible: eligible === undefined ? undefined : (session) => { fake.ask('eligible', session.id); return eligible; },
    }),
    'paused-tasks': () => messages.send({ id: 1 }, 'project:pausedTasks'),
    'board-changed': () => boardChanged(),
  };
}

const working = (id: string) => ({ sessions: [live(id)] });
const OWN_CALLS: Array<[World, Call[]]> = [
  [{}, [
    ['mark', 'a'], ['mark', 'a'], ['mark', 'b'], ['in-own-call', 'a'], ['release', 0], ['in-own-call', 'a'], ['release', 1], ['in-own-call', 'a'], ['in-own-call', 'b'], ['release', 2], ['in-own-call', 'b'],
  ]],
  [{ answers: working('a') }, [
    ['own-turn', 'gone'], ['own-turn', 'a'], ['event', 'activity', 'b', 'idle'], ['event', 'activity', 'a', 'idle'], ['tick', 1499], ['event', 'output-seen', 'a'], ['tick', 1499], ['tick', 1],
    ['own-turn', 'a'], ['event', 'exit', 'a', 0], ['own-turn', 'a', 'one'], ['call-off', 'one'], ['own-turn', 'a', 'one'], ['own-turn', 'a'], ['tick', 29_999], ['tick', 1],
  ]],
  [{ answers: { sessions: [live('a', { status: 'suspended' }), live('b')], activity: { b: 'idle' } } }, [['own-turn', 'a'], ['own-turn', 'b'], ['tick', 1500]]],
];

const CONTROLLERS: Array<[World, Call[]]> = [
  [{}, [
    ['stop-resumes', 't'], ['resuming', 't'], ['resume', 't one'], ['resume', 't two'], ['resume', 'u one'], ['resuming', 't'], ['stop-resumes', 't'],
    ['resume-over', 't one'], ['resuming', 't'], ['resume-over', 't two'], ['resuming', 't'], ['resuming', 'u'], ['stop-resumes', 't'],
  ]],
  [{}, [
    ['stop-move', 't'], ['moving', 't'], ['move', 't one'], ['move', 't two'], ['move', 'u one'], ['stop-move', 't'], ['move-over', 't one'], ['moving', 't'], ['move-over', 't two'], ['moving', 't'], ['moving', 'u'],
    ['stop-move', 't'],
  ]],
];

const GRID_ROWS = [task('t', { display_id: 1 }), record('s', 't'), row('workflows', { id: 'w', title: 'W', created_at: 't' })];
const GRIDS_LEFT: Call = ['rows', 'p', "SELECT last_pty_cols AS cols, last_pty_rows AS rows FROM sessions UNION ALL SELECT agent_pty_cols, agent_pty_rows FROM workflows"];
const GRID_SESSIONS = [
  live('s'), live('w-agent', { taskId: '', transient: true, workflowId: 'w' }), live('terminal', { taskId: '', transient: true }), live('pane', { taskId: '', transient: true, shellFor: { kind: 'task', taskId: 't' } as never }),
  live('designer', { taskId: 't', transient: true, designAgentFor: 't' }), live('w-settled', { taskId: '', workflowId: 'w' }), live('closed', { projectId: 'not-open' }), live('broken', { projectId: 'nowhere' }),
];
const GRIDS: Array<[World, Call[]]> = [
  [{ sql: { p: GRID_ROWS }, answers: { sessions: GRID_SESSIONS, 'project-of': { $by: { gone: 'p' } } } }, [
    ['grids', ['s', 80, 24, 'mobile']], GRIDS_LEFT, ['grids', ['s', 100, 30, 'desktop']], GRIDS_LEFT, ['grids', ['s', 90, 25, 'spawn']], GRIDS_LEFT,
    ['grids', ['s', 1, 1, 'spawn'], ['s', 110, 31, 'park']], GRIDS_LEFT, ['grids', ['s', 2, 2, 'spawn'], ['s', 3, 3, 'spawn']], GRIDS_LEFT, ['grids', ['s', 4, 4, 'spawn'], ['s', 5, 5, 'mobile']], GRIDS_LEFT,
    ['grids', ['w-agent', 70, 20, 'desktop'], ['terminal', 71, 21, 'desktop'], ['pane', 72, 22, 'desktop'], ['closed', 73, 23, 'desktop'], ['nobody', 74, 24, 'desktop'], ['gone', 75, 25, 'desktop']], GRIDS_LEFT,
    ['grids', ['designer', 60, 10, 'desktop']], GRIDS_LEFT, ['grids', ['w-settled', 61, 11, 'desktop']], GRIDS_LEFT,
    ['grids', ['broken', 1, 1, 'desktop'], ['broken', 1, 1, 'spawn']],
  ]],
  [{ sql: { p: GRID_ROWS }, answers: { sessions: GRID_SESSIONS, 'shutting-down': true } }, [['grids', ['s', 80, 24, 'desktop']], GRIDS_LEFT]],
  [{ sql: { p: GRID_ROWS }, answers: { sessions: GRID_SESSIONS, 'shutting-down': { $each: [false, true] } } }, [['grids', ['s', 80, 24, 'spawn']], GRIDS_LEFT]],
];

const USED = [task('t', { display_id: 1 }), record('s-row', 't', { agent_session_id: 's', status: 'running' }), record('b', 't', { status: 'running', session_type: 'codex_agent' }), record('done', 't', { status: 'exited' })];
const SNAPSHOTS: Array<[World, Call[]]> = [
  [{ sql: { p: USED, q: [] }, answers: {
    sessions: [
      live('b'), live('other', { projectId: 'q' }), live('done'), live('no-row'), live('waits', { status: 'queued' }), live('s'),
      live('w-agent', { taskId: '', transient: true, workflowId: 'w' }), live('designer', { taskId: '', transient: true, designAgentFor: 't' }), live('terminal', { taskId: '', transient: true }),
    ],
    capture: { $each: [{ $throws: 'The cache is gone' }, null] }, 'capture-workflow-agent': { $throws: 'The row is kept' },
  } }, [['tick', 45_000], ['start'], ['start'], ['tick', 44_999], ['tick', 1], ['tick', 45_000], ['stop'], ['tick', 90_000], ['stop'], ['start'], ['tick', 45_000]]],
  [{ sql: { p: USED }, answers: {
    sessions: [live('x', { projectId: 'busy' }), live('y', { projectId: 'odd' }), live('z', { projectId: 'nowhere' }), live('b')], 'database-fails': { $by: { busy: 'SQLITE_BUSY', odd: 'ODD' } },
  } }, [['start'], ['tick', 45_000]]],
];

const PATHS_LEFT: Call = ['rows', 'p', 'SELECT id, transcript_path FROM sessions'];
const TOLD: Array<[World, Call[]]> = [
  [{ sql: { p: [task('t', { display_id: 1 }), record('s', 't')] }, answers: { sessions: GRID_SESSIONS, 'project-of': { $by: { late: 'p' } } } }, [
    ['usage', 's'], ['usage', 's', ''], ['hook', 's', ''], ['hook', 's', '/a'], PATHS_LEFT, ['hook', 's', '/b'], PATHS_LEFT, ['usage', 's', '/c'], PATHS_LEFT,
    ['execute', 'p', "UPDATE sessions SET transcript_path = 'kept'"], ['usage', 's', '/c'], PATHS_LEFT, ['forget', 's'], ['usage', 's', '/c'], PATHS_LEFT, ['usage', 's', '/d'], PATHS_LEFT,
    ['usage', 'late', '/e'], ['execute', 'p', record('late', 't')], ['usage', 'late', '/e'], PATHS_LEFT,
    ['usage', 'designer', '/f'], ['usage', 'w-settled', '/f'], PATHS_LEFT, ['usage', 'w-agent', '/f'], ['usage', 'terminal', '/f'], ['usage', 'closed', '/f'], ['usage', 'nobody', '/f'], ['usage', 'broken', '/f'], ['usage', 'broken', '/f'], ['hook', 'broken', '/f'],
  ]],
  [{ sql: { p: [task('t', { display_id: 1 }), record('s', 't')] }, answers: { sessions: GRID_SESSIONS, 'shutting-down': true } }, [['usage', 's', '/a'], ['hook', 's', '/a'], PATHS_LEFT]],
];

const known = (liveSession?: Session) => ({ task: taskOf({ id: 't' }), liveSession });
const open = { id: 'p', path: '/p' };
const PAUSES: Array<[World, Call[]]> = [
  [{ open, answers: { reconcile: known(live('s')) } }, [
    ['resume', 't one'], ['pause', 't', { eligible: true, by: 'auto', accepts: true }], ['pause', 't', { eligible: false }], ['pause', 't', {}], ['pause', 't', { project: 'q', by: 'system' }],
  ]],
  [{ open, answers: { reconcile: known(), lock: { $after: 100 } } }, [['resume', 't one'], ['pause', 't', { accepts: true, eligible: true }], ['tick', 100], ['pause', 't', {}], ['tick', 100]]],
  [{ answers: { reconcile: known(live('s')) } }, [['pause', 't', {}], ['pause', 't', { project: 'p' }]]],
  [{ open, answers: { reconcile: known(live('s')), accepted: { $throws: 'The phone is gone' } } }, [['pause', 't', { accepts: true }]]],
  [{ open, answers: { reconcile: known(live('s')), 'write-suspend': { $each: [{ $throws: 'The rows are kept' }, null] }, suspend: { $after: 50, $value: { $throws: 'The host is gone' } } } }, [
    ['pause', 't', { accepts: true }], ['pause', 't', { accepts: true }], ['tick', 50],
  ]],
  [{ open, answers: { reconcile: { $throws: 'Task t not found' } } }, [['pause', 't', { eligible: true }]]],
];

const paused = (id: string, taskId: string, changes: Partial<Session> = {}) => live(id, { taskId, status: 'suspended', suspendedBy: 'user', ...changes });
const CARDS = [task('t', { display_id: 1, title: 'One', swimlane_id: EXECUTING }), task('u', { display_id: 2, title: 'Two', swimlane_id: PLANNING, position: 1 })];
const BOARD: World = { sql: { p: CARDS, q: [task('v', { display_id: 1, title: 'Other', swimlane_id: rowId(8) })] } };
const CHANGED: Call = ['event', 'session-changed'];
const PAUSED: Array<[World, Call[]]> = [
  [{ ...BOARD, answers: { sessions: [] } }, [
    ['paused-tasks'], CHANGED, ['tick', 250], ['now', 'sessions', [paused('a', 't'), paused('b', 'u', { suspendedBy: 'auto' })]], CHANGED, ['tick', 200], ['event', 'session-removed'], ['tick', 49], ['tick', 1], ['tick', 1000],
    CHANGED, ['tick', 250], ['now', 'sessions', [paused('a', 't'), paused('c', 'v', { projectId: 'q' })]], ['event', 'exit', 'b', 0], ['tick', 250],
    ['now', 'sessions', [paused('c', 'v', { projectId: 'q' }), paused('a', 't')]], CHANGED, ['tick', 250], ['execute', 'p', "UPDATE tasks SET title = 'New'"], CHANGED, ['tick', 250], ['board-changed'], ['tick', 250], ['paused-tasks'],
    ['execute', 'p', 'ALTER TABLE swimlanes RENAME TO moved'], ['board-changed'], ['tick', 250], ['now', 'sessions', []], CHANGED, ['tick', 250],
  ]],
  [{ ...BOARD, answers: { sessions: [] } }, [CHANGED, ['tick', 250]]],
  [{ ...BOARD, windowGone: true, answers: { sessions: [paused('a', 't')] } }, [CHANGED, ['tick', 250], ['paused-tasks']]],
];

export default {
  'own-calls': scenarios(app, OWN_CALLS),
  'work-in-flight': scenarios(app, CONTROLLERS),
  'terminal-grids': scenarios(app, GRIDS),
  'metrics-snapshots': scenarios(app, SNAPSHOTS),
  'transcript-paths': scenarios(app, TOLD),
  'session-pauses': scenarios(app, PAUSES),
  'paused-tasks': scenarios(app, PAUSED),
};
