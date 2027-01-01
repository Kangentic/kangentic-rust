import { VirtualTime } from '../../../../activity-engine/tracking/fixtures/record/virtual-time';
import type { SessionRecord, SpawnSessionInput } from '../../../../../../src/shared/types';
import { sessionManagerReporter } from '../../../../../../src/main/pty/session-manager-report';
import { SessionQueue, isColumnExempt, type GatedInput } from '../../../../../../src/main/pty/session-queue';
import {
  SessionRegistry, decideSuspendDbAction, filterCacheByProject, isSyntheticSessionEvent, toSession, type ManagedSession, type SuspendedPlaceholderInput,
} from '../../../../../../src/main/pty/session-registry';

const START = 1_700_000_000_000;

type Row = Partial<Omit<ManagedSession, 'pty'>> & { pty?: { pid: number | null } };

const row = (fields: Row): ManagedSession => ({
  id: 'one', taskId: 'task-one', projectId: 'project-one', pty: null, status: 'running', shell: '/bin/bash', cwd: '/home/dev/project', commandCwd: '/home/dev/project',
  startedAt: '2026-01-02T03:04:05.678Z', exitCode: null, resuming: false, transient: false, exitSequence: ['\x03'], ...fields,
} as ManagedSession);

/** Each step's name with what it takes. */
type Step = [string, ...unknown[]];

/** A placeholder's id is random. */
const named = (value: unknown): unknown => JSON.parse(JSON.stringify(value ?? null).replace(/"id":"0{8}-[^"]*"/g, '"id":"placeholder"'));

const registryStory = (steps: Step[]) => {
  const registry = new SessionRegistry();
  const ids = (rows: Iterable<ManagedSession>) => [...rows].map((each) => (each.id.startsWith('00000000-') ? 'placeholder' : each.id));
  const steppers: Record<string, (value: never) => unknown> = {
    set: (fields: Row) => { registry.set((fields.id ?? 'one'), row(fields)); },
    delete: (id: string) => registry.delete(id),
    has: (id: string) => registry.has(id),
    ids: () => ids(registry.values()),
    list: () => registry.listSessions(),
    summaries: () => registry.listManagedSummaries(),
    counts: () => [registry.getSessionCounts(), registry.countRunning()],
    task: (taskId: string) => [
      registry.findByTaskId(taskId)?.id, ids(registry.listByTaskId(taskId)), registry.findLiveSessionByTaskId(taskId)?.id, registry.hasSessionForTask(taskId), registry.hasLiveSessionForTask(taskId),
    ],
    session: (id: string) => [
      registry.isSessionTeardownInFlight(id), registry.getSessionProjectId(id), registry.getSessionTaskId(id), registry.getSessionAgentName(id), registry.getSessionPermissionMode(id), registry.getSession(id)?.status,
    ],
    placeholder: (input: SuspendedPlaceholderInput) => registry.registerSuspendedPlaceholder(input),
  };
  return steps.map(([name, value]) => named(steppers[name](value as never)));
};

interface Gate { holds?: string[]; throws?: string[] }
interface QueueScript {
  /** `null` is no limit. */
  max: number | null;
  active?: number;
  /** How long the start of a task takes, and what it fails with. */
  starts?: Record<string, [number, string?]>;
  /** So long after the start: a step's name with what it takes. */
  steps: Array<[number, string, ...unknown[]]>;
}

const input = (taskId: string, fields: Partial<SpawnSessionInput> = {}) => ({ id: `session-${taskId}`, taskId, projectId: 'project-one', command: `run ${taskId}`, cwd: '/home/dev', startPath: 'board' as const, ...fields });

const queueStory = async (script: QueueScript) => {
  const time = new VirtualTime();
  const restore = time.install();
  const real = { error: console.error, report: sessionManagerReporter.report };
  const calls: unknown[][] = [];
  const log = (...entry: unknown[]) => { calls.push([time.now - START, ...entry]); };
  const limit = (max: number | null) => max ?? Number.POSITIVE_INFINITY;
  try {
    time.now = START;
    time.advance(0);
    const text = (value: unknown) => (value instanceof Error ? `${value.name}: ${value.message}` : String(value));
    Object.assign(console, { error: (...values: unknown[]) => log('log', values.map(text).join(' ')) });
    Object.assign(sessionManagerReporter, {
      // The same failure goes out once.
      report: (error: Error, details: { tags: Record<string, string> }) => {
        const isFirst = real.report(error, details);
        if (isFirst) log('report', error.name, details.tags);
        return isFirst;
      },
    });
    sessionManagerReporter.reset();
    let active = script.active ?? 0;
    const queue = new SessionQueue({
      maxConcurrent: limit(script.max),
      getActiveCount: () => active,
      spawner: async (start) => {
        active += 1;
        log('starts', start.id, start.command);
        const [delay, failure] = script.starts?.[start.taskId] ?? [0];
        if (delay) await new Promise<void>((resolve) => { setTimeout(resolve, delay); });
        if (failure) { active -= 1; throw new TypeError(failure); }
        log('started', start.id);
      },
    });
    const gateOf = (gate: Gate) => {
      const check = (name: string) => { if (gate.throws?.includes(name)) throw new RangeError(`${name} failed`); };
      const isHeld = (start: GatedInput) => !isColumnExempt(start) && (gate.holds ?? []).includes(start.taskId);
      return {
        mustWait: (start: GatedInput, queued: readonly GatedInput[]) => { check('mustWait'); log('asked', start.taskId, queued.map((each) => each.taskId)); return isHeld(start); },
        pick: (queued: readonly GatedInput[]) => { check('pick'); return queued.findIndex((start) => !isHeld(start)); },
        countBlocked: (queued: readonly GatedInput[]) => { check('countBlocked'); return queued.filter(isHeld).length; },
      };
    };
    const steppers: Record<string, (...values: never[]) => unknown> = {
      add: (taskId: string, fields?: Partial<SpawnSessionInput>) => queue.enqueue(input(taskId, fields)),
      remove: (id: string) => queue.remove(id),
      replace: (id: string, command: string) => queue.replaceCommand(id, command),
      freed: () => queue.notifySlotFreed(),
      max: (max: number | null) => queue.setMaxConcurrent(limit(max)),
      gate: (gate: Gate) => queue.setGate(gateOf(gate)),
      active: (count: number) => { active = count; },
      ask: (taskId: string | null, fields?: Partial<SpawnSessionInput>) => queue.shouldQueue(taskId === null ? undefined : input(taskId, fields)),
      blocks: (taskId: string, fields?: Partial<SpawnSessionInput>) => queue.gateBlocks(input(taskId, fields)),
      clear: () => queue.clear(),
      look: () => [queue.length, queue.blockedCount, queue.entries.map((entry) => entry.id), Number.isFinite(queue.maxConcurrentSessions) ? queue.maxConcurrentSessions : null],
    };
    let now = 0;
    for (const [at, name, ...values] of script.steps) {
      if (at > now) await time.advanceAsync(at - now);
      now = Math.max(at, now);
      const answer = steppers[name](...values as never[]);
      if (answer !== undefined) log(name, answer);
    }
    await time.advanceAsync(10_000);
    log('ends', queue.length, active);
    return calls;
  } finally {
    Object.assign(console, { error: real.error });
    Object.assign(sessionManagerReporter, { report: real.report });
    restore();
  }
};

const shellPane = { kind: 'task', taskId: 'task-one' } as const;
const everything: Row = {
  pty: { pid: 4321 }, exitCode: -1, resuming: true, transient: true, workflowId: 'workflow', shellFor: { kind: 'command-terminal', slot: 'slot-3' }, designAgentFor: 'task-two', commandTerminalSlot: 'slot-2',
  commandTerminalBranch: 'feature/x', commandTerminalLabel: 'Fix the parser \u{1F600}', commandTerminalNamedByUser: true, commandTerminalRespawn: true, hasUserInput: true, startStalled: true, agentName: 'claude',
  designAgentTurnStartedAt: '2026-01-02T03:04:06.000Z', designAgentLastTurnMs: 1500, permissionMode: 'acceptEdits', startBlockedReason: 'folder-missing', suspendedBy: 'auto', isolatedSwimlaneId: 'lane', agentSessionId: 'conversation', accountId: 'work',
};
const nothing: Row = {
  workflowId: null, shellFor: null, designAgentFor: null, commandTerminalSlot: null, commandTerminalBranch: null, commandTerminalLabel: null, commandTerminalNamedByUser: false, commandTerminalRespawn: false, hasUserInput: false,
  startStalled: false, designAgentTurnStartedAt: null, designAgentLastTurnMs: null, permissionMode: null, startBlockedReason: null, suspendedBy: null, isolatedSwimlaneId: null, agentSessionId: null, accountId: null,
};
const statuses = ['running', 'queued', 'exited', 'suspended'] as const;
const rowsOf = (fields: Row[]): Step[] => fields.map((each) => ['set', each]);

const registrySteps: Step[][] = [
  [['ids'], ['list'], ['summaries'], ['counts'], ['task', 'task-one'], ['session', 'one'], ['has', 'one'], ['delete', 'one']],
  [
    ...rowsOf([
      { id: 'a', taskId: 'one' }, { id: 'b', taskId: 'two', status: 'queued', agentName: 'codex' }, { id: 'c', taskId: 'one', status: 'suspended', permissionMode: 'plan' }, { id: 'd', taskId: 'three', status: 'exited', projectId: 'project-two' },
      { id: 'e', taskId: 'four', shellFor: shellPane, transient: true }, { id: 'f', taskId: 'five', designAgentFor: 'one', transient: true }, { id: 'g', taskId: 'six', workflowId: 'six', transient: true }, { ...everything, id: 'h', taskId: 'seven' },
    ]),
    ['ids'], ['list'], ['summaries'], ['counts'], ...['one', 'two', 'three', 'none'].map((taskId): Step => ['task', taskId]), ...['a', 'b', 'c', 'd', 'h', 'none'].map((id): Step => ['session', id]),
    // A row that is set again keeps its place.
    ['set', { id: 'b', taskId: 'eight' }], ['ids'], ['task', 'two'], ['delete', 'b'], ['has', 'b'], ['set', { id: 'b', taskId: 'eight' }], ['ids'],
  ],
  [...rowsOf([{ id: 'a', intentionalExit: true }]), ['task', 'task-one'], ['session', 'a'], ['set', { id: 'b' }], ['task', 'task-one'], ['set', { id: 'c', intentionalExit: false }], ['session', 'c']],
  [...rowsOf([{ id: 'a', status: 'suspended' }, { id: 'b' }]), ['task', 'task-one']],
  [['placeholder', { taskId: 'one', projectId: 'project', cwd: '/work' }], ['list'], ['summaries'], ['placeholder', { taskId: 'one', projectId: 'project', cwd: '/work' }], ['ids']],
  [['placeholder', { taskId: 'one', projectId: 'project', cwd: 'C:\\work', startBlockedReason: 'worktree-missing', suspendedBy: 'auto' }], ['placeholder', { taskId: 'two', projectId: 'project', cwd: '', startBlockedReason: null, suspendedBy: null }], ['summaries']],
  ...statuses.map((status): Step[] => [['set', { id: 'a', taskId: 'one', status }], ['placeholder', { taskId: 'one', projectId: 'project', cwd: '/work' }], ['ids']]),
  [...rowsOf([{ id: 'a', taskId: 'one', status: 'exited' }, { id: 'b', taskId: 'one', status: 'exited' }, { id: 'c', taskId: 'two' }]), ['placeholder', { taskId: 'one', projectId: 'project', cwd: '/work' }], ['ids']],
  [...rowsOf([{ id: 'a', taskId: 'one', status: 'exited' }, { id: 'b', taskId: 'one' }]), ['placeholder', { taskId: 'one', projectId: 'project', cwd: '/work' }], ['ids']],
];

const slow: QueueScript['starts'] = { a: [100], b: [50], c: [10] };
const queueScripts: QueueScript[] = [
  { max: 2, steps: [[0, 'add', 'a'], [0, 'add', 'b'], [0, 'look'], [0, 'remove', 'session-a'], [0, 'remove', 'session-a'], [0, 'look'], [0, 'clear'], [0, 'look'], [0, 'freed']] },
  { max: 2, steps: [[0, 'add', 'a'], [0, 'add', 'b'], [0, 'replace', 'session-a', 'other'], [0, 'replace', 'session-none', 'other'], [0, 'look'], [0, 'freed'], [0, 'look']] },
  // Only one loop runs.
  { max: 2, starts: slow, steps: [[0, 'add', 'a'], [0, 'add', 'b'], [0, 'add', 'c'], [0, 'freed'], [0, 'freed'], [0, 'look'], [60, 'freed'], [100, 'look'], [200, 'active', 1], [200, 'freed'], [300, 'look']] },
  // A slot that frees while the last start runs.
  { max: 1, starts: slow, steps: [[0, 'add', 'a'], [0, 'freed'], [20, 'add', 'b'], [20, 'active', 0], [100, 'look']] },
  { max: 1, starts: slow, steps: [[0, 'add', 'a'], [0, 'freed'], [20, 'add', 'b'], [110, 'look'], [120, 'active', 0], [120, 'freed']] },
  { max: 5, starts: { a: [0, 'no shell'], b: [30, 'no host'] }, steps: [[0, 'add', 'a'], [0, 'add', 'b'], [0, 'add', 'c'], [0, 'freed']] },
  { max: 2, active: 40, steps: [[0, 'ask', null], [0, 'max', null], [0, 'ask', null], [0, 'look'], [0, 'add', 'a'], [0, 'freed']] },
  { max: 2, active: 2, steps: [[0, 'add', 'a'], [0, 'add', 'b'], [0, 'add', 'c'], [0, 'freed'], [10, 'look'], [20, 'max', null]] },
  { max: 10, active: 4, steps: [[0, 'max', 1], [0, 'ask', null], [0, 'add', 'a'], [0, 'freed'], [0, 'look']] },
  { max: 0, steps: [[0, 'ask', null], [0, 'add', 'a'], [0, 'freed'], [0, 'max', -1], [0, 'look']] },
  // The gate.
  { max: 2, active: 40, steps: [[0, 'gate', { holds: ['full'] }], [0, 'add', 'full'], [0, 'max', null], [0, 'look'], [0, 'ask', 'full'], [0, 'ask', 'other'], [0, 'blocks', 'full'], [0, 'blocks', 'other']] },
  { max: 5, steps: [[0, 'gate', { holds: ['full'] }], [0, 'add', 'full'], [0, 'add', 'free'], [0, 'add', 'too'], [0, 'freed'], [10, 'look'], [20, 'gate', {}], [30, 'look'], [40, 'freed']] },
  { max: 5, starts: slow, steps: [[0, 'gate', { holds: ['b'] }], [0, 'add', 'a'], [0, 'add', 'b'], [0, 'freed'], [50, 'gate', {}], [50, 'freed']] },
  { max: 5, steps: [[0, 'gate', { throws: ['pick', 'mustWait', 'countBlocked'] }], [0, 'ask', 'a'], [0, 'blocks', 'a'], [0, 'look'], [0, 'add', 'a'], [0, 'look'], [0, 'freed']] },
  { max: 3, active: 3, steps: [[0, 'gate', { holds: ['a'] }], [0, 'ask', 'a'], [0, 'active', 0], [0, 'ask', 'a'], [0, 'ask', null]] },
  // Whom no limit holds.
  {
    max: 0, steps: [
      [0, 'gate', { holds: ['a'] }], [0, 'ask', 'a', { transient: true, shellFor: shellPane }], [0, 'ask', 'a', { transient: true, designAgentFor: 'one' }], [0, 'ask', 'a', { transient: true }], [0, 'ask', 'a', { transient: true, workflowId: 'a' }],
      [0, 'blocks', 'a', { transient: true }], [0, 'blocks', 'a', { workflowId: 'w' }], [0, 'blocks', 'a', { shellFor: shellPane }], [0, 'blocks', 'a', { designAgentFor: 'one' }], [0, 'blocks', 'a', { workflowId: '' }],
    ],
  },
];

const events = [
  ['prompt', 'pty-activity'], ['prompt'], ['prompt', 'other'], ['idle', 'prompt'], ['idle', 'silence'], ['idle', 'timeout'], ['idle', 'permission'], ['idle'], ['tool_start', 'prompt'], ['session_end'],
].map(([type, detail]) => ({ ts: 1, type, detail }));

const record = (fields: Partial<SessionRecord>) => fields;

const asSession = (fields: Row) => toSession(row(fields));
/** What the page is told of a session. Since 0.74.0 also whether its start is slow. */
export const startSlow = {
  'to-session': {
    call: asSession,
    inputs: [
      ...[{}, everything, nothing, { pty: { pid: null } }, { designAgentFor: 'task' }, { designAgentFor: '', agentName: 'claude' }, { designAgentLastTurnMs: 0, commandTerminalLabel: '', accountId: '' }],
      ...[true, false].flatMap((isSlow) => [{}, { agentOutputAt: START }, { agentRanAt: START }, { status: 'exited' as const }].map((fields) => ({ ...fields, startSlow: isSlow }))),
    ].map((fields): [Row] => [fields as Row]),
  },
};

export const recordings = {
  'session-registry': { call: registryStory, now: '2026-01-02T03:04:05.678Z', inputs: registrySteps.map((steps) => [steps]) },
  'suspend-db-action': {
    call: (stored: SessionRecord | null) => decideSuspendDbAction(stored ?? undefined),
    inputs: [null, ...['running', 'exited', 'queued', 'suspended', 'orphaned'].flatMap((status) => ['id', null, ''].map((id) => record({ status: status as SessionRecord['status'], agent_session_id: id })))].map((stored) => [stored]),
  },
  'cache-by-project': {
    call: (cache: Record<string, number>, projects: Record<string, string>, projectId: string) => filterCacheByProject(cache, (id) => projects[id], projectId),
    inputs: [[{}, {}, 'p'], [{ c: 1, a: 2, b: 3 }, { a: 'p', b: 'q', c: 'p' }, 'p'], [{ gone: 1 }, {}, 'p']],
  },
  'synthetic-event': { call: (event: never) => isSyntheticSessionEvent(event), inputs: events.map((event) => [event]) },
  'session-queue': { call: queueStory, inputs: queueScripts.map((script) => [script]) },
};
