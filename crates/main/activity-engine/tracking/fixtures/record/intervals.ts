// The record of when each session worked, over a real project database in memory.
import { EventEmitter } from 'node:events';
import Database from 'better-sqlite3';
import { ActivityIntervalRecorder } from '../../../../../../src/main/activity-engine/activity-interval-recorder';
import { ActivityIntervalStore, type OpenIntervalInput } from '../../../../../../src/main/activity-engine/activity-interval-store';
import { runProjectMigrations } from '../../../../../../src/main/db/migrations';
import type { ActivityReason, ActivityState, Session } from '../../../../../../src/shared/types';
import { dispositionOf } from '../../../../../../src/shared/activity-engine/activity-state';
import { rolled, type Dice, type Step } from './helpers';
import { withTime } from './virtual-time';

const NOW = '2026-01-01T00:00:00.000Z';
const START = Date.parse('2026-01-02T10:00:00.000Z');
const SESSIONS = ['one', 'two', 'three', 'four'];
const STATES: ActivityState[] = ['thinking', 'idle', 'permission'];
const REASONS: Array<ActivityReason['kind']> = ['idle', 'permission', 'tool', 'subagent', 'background-shell', 'turn-active'];

function projectDatabase(): Database.Database {
  const database = new Database(':memory:');
  runProjectMigrations(database);
  database.pragma('foreign_keys = OFF');
  return database;
}

const interval = (dice: Dice): OpenIntervalInput => {
  const state = dice.pick(STATES);
  return {
    sessionId: dice.pick(SESSIONS),
    taskId: dice.pick(['task-a', 'task-a', 'task-b', null]),
    disposition: dispositionOf(state),
    state,
    previousState: dice.pick(STATES),
    enterTrigger: dice.pick(['event:idle', 'event:prompt', 'seed']),
    startedMs: START + dice.below(5) * 1000 + dice.pick([0, 0, 0.5]),
    reasonKind: dice.pick([null, ...REASONS]),
    ...(dice.chance(0.3) ? { agent: dice.pick(['task', 'design'] as const) } : {}),
  };
};

const END_TIMES = [null, null, '', 'soon', '2026-01-02T10:00:02.000Z', '2026-01-02T10:00:09.500Z', '2026-01-02T09:00:00.000Z'];

const storeStep = (dice: Dice): Step => {
  const roll = dice.below(100);
  if (roll < 45) return ['openInterval', interval(dice), NOW];
  if (roll < 60) return ['closeOpenInterval', dice.pick(SESSIONS), dice.pick([START + 4000, START + 9000.25, 9e15]), dice.pick(['event:idle', 'session-exit'])];
  if (roll < 68) return ['hasOpenInterval', dice.pick(SESSIONS)];
  if (roll < 74) return ['closeIntervalsLeftOpen', dice.pick([[], ['one'], ['one', 'two']])];
  if (roll < 82) return ['getForTask', dice.pick(['task-a', 'task-b', 'none']), dice.pick(['task', 'design'])];
  if (roll < 90) return ['getForSession', dice.pick(SESSIONS)];
  return ['getActivityTotals', dice.pick([null, START + 1000]), dice.pick([null, START + 3000])];
};

const storeScript = (dice: Dice): Step[] => [
  ...SESSIONS.slice(0, 3).map((sessionId): Step => ['session', sessionId, dice.pick(END_TIMES), dice.pick(END_TIMES)]),
  ...Array.from({ length: 30 }, () => storeStep(dice)),
  ['closeIntervalsLeftOpen', []],
  ...SESSIONS.map((sessionId): Step => ['getForSession', sessionId]),
  ['getActivityTotals', null, null],
];

/** Ends with no zone, or with no time at all. A session that began before its end is told from one that did not. */
const zonelessScript: Step[] = ['2026-01-02', '2026-01-02T05:00:02', '2026-01-02T10:00:02', '2026-01-02T05:00:02.250Z'].flatMap((end, index): Step[] => {
  const sessionId = `zoneless-${index}`;
  const opened = (startedMs: number): OpenIntervalInput => ({
    sessionId, taskId: null, disposition: 'idle', state: 'idle', previousState: 'thinking', enterTrigger: 'x', startedMs, reasonKind: null,
  });
  return [
    ['session', sessionId, index % 2 === 0 ? end : null, index % 2 === 0 ? null : end],
    ['openInterval', opened(Date.parse('2026-01-01T23:00:00.000Z')), NOW],
    ['closeIntervalsLeftOpen', []],
    ['getForSession', sessionId],
  ];
});

const runStore = (script: Step[]) => {
  const database = projectDatabase();
  const store = new ActivityIntervalStore(database);
  const insertSession = database.prepare(
    `INSERT INTO sessions (id, task_id, session_type, command, cwd, started_at, suspended_at, exited_at)
     VALUES (?, 'task-a', 'claude_agent', 'claude', '/home/dev', ?, ?, ?)`,
  );
  return script.map(([method, ...values]) => {
    if (method === 'session') {
      insertSession.run(values[0], NOW, values[1], values[2]);
      return null;
    }
    const given = method === 'closeIntervalsLeftOpen' ? [new Set(values[0] as string[])] : values;
    try {
      return (store as unknown as Record<string, (...values: unknown[]) => unknown>)[method](...given) ?? null;
    } catch (error) {
      return (error as Error).message;
    }
  });
};

/** A row another version wrote: its texts are kept as they are. */
const oddRow = () => {
  const database = projectDatabase();
  database.prepare(
    `INSERT INTO session_activity_intervals
       (session_id, task_id, disposition, state, previous_state, enter_trigger, started_ms, started_at, recorded_at, reason_kind, agent)
     VALUES ('one', NULL, 'paused', 'dreaming', 'idle', 'x', 5, 'a', 'b', 'new-kind', 'someone')`,
  ).run();
  // And one that a version from before the reason and agent columns wrote.
  database.prepare(
    `INSERT INTO session_activity_intervals
       (session_id, task_id, disposition, state, previous_state, enter_trigger, started_ms, started_at, recorded_at)
     VALUES ('one', NULL, 'idle', 'idle', 'thinking', 'x', 6, 'a', 'b')`,
  ).run();
  return new ActivityIntervalStore(database).getForSession('one');
};

const reasonOf = (kind: ActivityReason['kind']): ActivityReason => {
  switch (kind) {
    case 'idle': return { kind, since: 1 };
    case 'permission': return { kind, since: 1 };
    case 'tool': return { kind, pendingCount: 1, currentTool: 'Bash' };
    case 'subagent': return { kind, depth: 1 };
    case 'background-shell': return { kind, count: 1, ids: ['b1a2b3c4'] };
    default: return { kind };
  }
};

const session = (dice: Dice, id: string): Session => ({
  id,
  taskId: `task-of-${id}`,
  projectId: dice.pick(['project', 'project', 'project', '']),
  pid: 1,
  status: 'running',
  shell: 'bash',
  cwd: '/home/dev',
  startedAt: NOW,
  exitCode: null,
  resuming: false,
  agentSessionId: null,
  ...(dice.chance(0.4) ? { transient: dice.chance(0.7) } : {}),
  ...(dice.chance(0.4) ? { designAgentFor: dice.pick(['task-designed', '', null]) } : {}),
});

const RECORDED = ['one', 'one', 'one', 'two', 'three'];

const recorderStep = (dice: Dice, index: number): Step[] => {
  const id = dice.pick(RECORDED);
  const state = dice.pick(STATES);
  const kind = dice.pick(REASONS);
  const roll = dice.below(100);
  if (roll < 50) {
    const from = dice.pick(STATES);
    const ts = dice.chance(0.04) ? 9e15 : index * 1000;
    const transition = { ts, from, to: dice.chance(0.85) ? state : dice.pick(STATES), reasonKind: kind, trigger: `event:${kind}` };
    const older = { ts: 1, from: 'idle', to: 'thinking', reasonKind: 'tool', trigger: 'older' };
    return [['set', `transitions:${id}`, dice.pick([[older, transition], [transition], [transition], [transition], [], null])], ['activity', id, state]];
  }
  if (roll < 65) return [['reason', id, dice.pick(['thinking', 'thinking', 'thinking', state]), reasonOf(dice.pick(['background-shell', 'tool', kind]))]];
  if (roll < 80) return [['advance', dice.pick([1, 700, 5000])]];
  if (roll < 84) return [['set', `reason:${id}`, dice.pick([reasonOf(kind), null])]];
  if (roll < 88) return [['set', `session:${id}`, dice.chance(0.8) ? session(dice, id) : null]];
  if (roll < 91) return [['set', `project:${id}`, dice.pick(['project', 'project', 'broken', '', null])]];
  if (roll < 93) return [['set', `task:${id}`, dice.pick([`task-of-${id}`, null])]];
  if (roll < 97) return [['exit', id]];
  return [['removed', id, session(dice, id)]];
};

const recorderScript = (dice: Dice): Step[] => [
  ...['one', 'two', 'three'].flatMap((id): Step[] => [
    ['set', `session:${id}`, id === 'one' ? { ...session(dice, id), transient: false } : session(dice, id)],
    ['set', `project:${id}`, 'project'],
    ['set', `task:${id}`, `task-of-${id}`],
  ]),
  ...Array.from({ length: 50 }, (_, index) => recorderStep(dice, index)).flat(),
];

/** Runs the events of a script and returns every row they left. */
const runRecorder = (script: Step[]) => withTime((time) => {
  const store = new ActivityIntervalStore(projectDatabase());
  const facts: Record<string, unknown> = {};
  const fact = (name: string) => (id: string) => facts[`${name}:${id}`] ?? undefined;
  const manager = Object.assign(new EventEmitter(), {
    getSession: fact('session'),
    getSessionProjectId: fact('project'),
    getSessionTaskId: fact('task'),
    getActivityReason: fact('reason'),
    getActivityStatsSnapshot: (id: string) => {
      const recentTransitions = facts[`transitions:${id}`];
      return recentTransitions ? { recentTransitions } : undefined;
    },
  });
  const recorder = new ActivityIntervalRecorder({
    sessionManager: manager as unknown as ConstructorParameters<typeof ActivityIntervalRecorder>[0]['sessionManager'],
    getStore: (projectId) => {
      if (projectId !== 'project') throw new Error('cannot open');
      return store;
    },
  });
  recorder.start();
  const EVENTS: Record<string, string> = { activity: 'activity', reason: 'activity-reason', exit: 'exit', removed: 'session-removed' };
  for (const [method, ...values] of script) {
    if (method === 'set') facts[values[0] as string] = values[1];
    else if (method === 'advance') time.advance(values[0] as number);
    else manager.emit(EVENTS[method], ...values);
  }
  return ['one', 'two', 'three'].map((id) => store.getForSession(id));
});

export default {
  'interval-store': { call: runStore, now: NOW, inputs: rolled(30, storeScript) },
  'interval-store-new-york': { call: runStore, now: NOW, timeZone: 'America/New_York', inputs: [[zonelessScript]] },
  'interval-odd-row': { call: oddRow, now: NOW, inputs: [[]] },
  'interval-recorder': { call: runRecorder, inputs: rolled(60, recorderScript) },
};
