// The tools that steer another agent: a message to it, a resume, and the wait for its turn to end.
import { EventEmitter } from 'node:events';
import { mock } from 'node:test';
import type { DesignRole } from '../../../../../../src/main/artifacts/design-roles';
import { projectDbs } from '../../../../../../src/main/db/database';
import { createSessionSendCoordinator, type SessionSendCoordinator, type SessionSendDeliverWhen } from '../../../../../../src/main/agent/mcp-http/session-send';
import { heldMessageReply, registerSteeringTools, resumeTaskReply, type SteeringToolDependencies } from '../../../../../../src/main/agent/mcp-http/steering-tools';
import { clampTurnWaitTimeout, waitForTurnEnd, type TurnWaitResult } from '../../../../../../src/main/agent/mcp-http/turn-wait';
import { describeTurnWait, registerTurnWaitTools } from '../../../../../../src/main/agent/mcp-http/turn-wait-tools';
import { RefusalError } from '../../../../../../src/shared/error-reporting/refusal';
import type { ActivityState } from '../../../../../../src/shared/types';
import { callTool, collect, listTools, open, OTHER, OWN, plain, type World } from './world';

const NOON = '2026-08-04T12:00:00.000Z';
const NOW = Date.parse(NOON);

/** What the app knows of one running session. */
interface Session {
  task?: string; project?: string; closed?: boolean; state?: ActivityState | null; blocker?: string; slot?: string; designs?: string;
  /** The latest changes of its agent's state, with the time each happened after `NOW`. */
  changes?: [number, ActivityState, ActivityState][];
}
type Sessions = Record<string, Session>;

function manager(sessions: Sessions, live: Record<string, string> = {}): Record<string, unknown> & EventEmitter {
  return Object.assign(new EventEmitter(), {
    isWritable: (id: string) => id in sessions && !sessions[id].closed,
    getActivityCache: () => Object.fromEntries(Object.entries(sessions).flatMap(([id, { state }]) => (state ? [[id, state]] : []))),
    getActivityStatsSnapshot: (id: string) => (id in sessions ? { recentTransitions: (sessions[id].changes ?? []).map(([after, from, to]) => ({ ts: NOW + after, from, to })) } : null),
    automatedKeysBlocker: (id: string) => sessions[id]?.blocker ?? null,
    findLiveSessionByTaskId: (id: string) => (live[id] ? { id: live[id], cwd: '/' } : undefined),
    getSessionTaskId: (id: string) => sessions[id]?.task,
    getSessionProjectId: (id: string) => sessions[id]?.project,
    getCommandTerminalSlot: (id: string) => sessions[id]?.slot,
    getDesignAgentFor: (id: string) => sessions[id]?.designs,
  });
}
const settle = async (): Promise<void> => { for (let turn = 0; turn < 5; turn += 1) await new Promise((resolve) => { setImmediate(resolve); }); };

type Send = { to: string; from?: string; text?: string; when?: SessionSendDeliverWhen };
type Step =
  | ['send', Send] | ['set', string, Session] | ['activity', string, ActivityState | null] | ['exit', string] | ['tick', number]
  | ['hold', string] | ['end', string | null] | ['read', string] | ['sizes'] | ['dispose'];
interface Script {
  sessions: Sessions; steps: Step[];
  /** A paste lasts until a step ends it. */
  open?: boolean;
  recordFails?: boolean;
  limits?: { maxSendsPerWindow?: number; windowMs?: number; maxHopDepth?: number };
}

/** Each entry has the number of the step it belongs to. What happens within one step has no order here. */
async function sends({ sessions, steps, open: isOpen, recordFails, limits }: Script): Promise<unknown> {
  mock.timers.enable({ apis: ['Date'], now: NOW });
  const real = console.error;
  console.error = () => undefined;
  try {
    let step = 0;
    const log = { pastes: [] as unknown[], records: [] as unknown[], answers: [] as unknown[], reads: [] as unknown[] };
    const pasting: ((error: string | null) => void)[] = [];
    const sessionManager = manager(sessions);
    const coordinator = createSessionSendCoordinator({
      sessionManager: sessionManager as never,
      terminalSubmit: {
        submitContent: (id, text, options) => {
          log.pastes.push([step, id, text, options?.source, options?.automated, options?.clearanceTimeoutMs ?? null]);
          options?.onEntered?.();
          if (!isOpen) return Promise.resolve();
          return new Promise((resolve, reject) => { pasting.push((error) => (error === null ? resolve() : reject(new Error(error)))); });
        },
      },
    }, limits);
    for (const [kind, ...given] of steps) {
      const [name, value] = given as [string, never];
      if (kind === 'send') {
        const { to, from, text = 'Hello', when = 'now' } = given[0] as Send;
        const at = step;
        const recordSentMessage = (sent: object): void => { log.records.push([step, at, plain(sent)]); if (recordFails) throw new Error('disk I/O error'); };
        void coordinator.send({ targetSessionId: to, callerSessionId: from, message: text, deliverWhen: when, recordSentMessage }).then((answer) => log.answers.push([step, at, answer]));
      } else if (kind === 'set') Object.assign(sessions[name] ??= {}, value);
      else if (kind === 'activity') { sessions[name].state = value; sessionManager.emit('activity', name, value ?? undefined); }
      else if (kind === 'exit') { delete sessions[name]; sessionManager.emit('exit', name, 0); }
      else if (kind === 'tick') mock.timers.tick(given[0] as number);
      else if (kind === 'hold') log.reads.push([step, coordinator.reserveHoldSlot(name)]);
      else if (kind === 'end') pasting.shift()?.(given[0] as string | null);
      else if (kind === 'read') log.reads.push([step, coordinator.pendingFor(name), coordinator.lastEnteredAt(name)]);
      else if (kind === 'sizes') log.reads.push([step, coordinator._stateSizesForTesting()]);
      else coordinator.dispose();
      await settle();
      step += 1;
    }
    return log;
  } finally {
    console.error = real;
    mock.timers.reset();
  }
}

const IDLE: Sessions = { a: { state: 'idle' }, b: { state: 'thinking' }, c: { state: 'permission', blocker: 'a permission prompt is open' }, d: {}, e: { closed: true } };
const sessions = (): Sessions => structuredClone(IDLE);
const send = (to: string, more: Omit<Send, 'to'> = {}): Step => ['send', { to, ...more }];
const script = (steps: Step[], more: Partial<Script> = {}): [Script] => [{ sessions: sessions(), steps, ...more }];
const SENDS: [Script][] = [
  script([send('a'), ['read', 'a'], ['sizes'], send('b', { from: 'a', text: ' as is\n"x" ' }), send('d'), send('c'), send('e'), send('nobody')]),
  script([send('a', { from: 'a' }), send('a', { from: 'a' }), send('e'), send('e'), send('e', { from: 'e' }), ['tick', 299_999], send('e'), ['tick', 1], send('e'), ['sizes']]),
  script([send('a', { when: 'idle' }), send('d', { when: 'idle' }), send('b', { when: 'idle' }), send('c', { when: 'idle' }), ['read', 'b'], ['sizes'], ['activity', 'b', 'permission'], ['activity', 'b', 'thinking'], ['read', 'b'], ['activity', 'b', 'idle'], ['read', 'b'], ['activity', 'c', 'idle'], ['activity', 'a', 'idle'], ['sizes']]),
  script([send('b', { when: 'idle', text: '1' }), send('b', { when: 'idle', text: '2' }), send('b', { text: '3' }), ['read', 'b'], ['activity', 'b', 'idle'], ['read', 'b'], ['end', null], ['read', 'b'], ['tick', 5], ['end', null], ['read', 'b'], ['end', null], ['read', 'b'], ['sizes']], { open: true }),
  script([send('a', { text: '1' }), send('a', { text: '2' }), send('d', { text: '3' }), ['read', 'a'], ['end', 'paste failed'], ['read', 'a'], ['end', null], ['end', null], ['read', 'a'], ['sizes']], { open: true }),
  script([send('b', { when: 'idle' }), send('b', { when: 'idle', from: 'a' }), ['exit', 'b'], ['read', 'b'], ['sizes']]),
  script([send('b', { when: 'idle' }), ['set', 'b', { closed: true }], ['activity', 'b', 'idle'], ['read', 'b'], ['sizes']]),
  script([send('b', { when: 'idle' }), ['activity', 'b', null], ['activity', 'b', 'idle']]),
  script([send('b', { when: 'idle' }), ['activity', 'b', 'idle'], ['end', 'gone'], ['sizes']], { open: true }),
  script([send('a'), send('b', { from: 'a' }), send('d', { from: 'b' }), send('a', { from: 'd' }), send('a', { from: 'd' }), send('a'), send('b', { from: 'a' }), ['exit', 'a'], ['sizes']], { limits: { maxHopDepth: 3 } }),
  script([send('a', { from: 'b' }), send('a', { from: 'b' }), ['end', 'no'], ['end', 'no'], send('b', { from: 'a' }), ['end', null]], { open: true }),
  script([...Array.from({ length: 31 }, () => send('a')), send('d'), ['tick', 299_999], send('a'), ['tick', 1], send('a')]),
  script([send('a'), send('a'), send('a')], { limits: { maxSendsPerWindow: 2, windowMs: 90_000 } }),
  // All senders to one session count together, and another session has a count of its own.
  script([send('a', { from: 'b' }), send('a', { from: 'c' }), send('a', { from: 'd' }), send('a'), send('d', { from: 'b' })], { limits: { maxSendsPerWindow: 2 } }),
  script([['hold', 't1'], ['hold', 't1'], ['hold', 't1'], ['hold', 't2'], send('a'), ['sizes'], ['tick', 299_999], ['hold', 't1'], ['tick', 1], ['hold', 't3'], ['sizes'], ['hold', 't1']], { limits: { maxSendsPerWindow: 2 } }),
  script([send('a'), send('b', { when: 'idle' }), ['dispose'], ['sizes'], ['activity', 'b', 'idle'], ['read', 'a']]),
  script([send('a'), send('e'), send('b', { when: 'idle' }), ['activity', 'b', 'idle']], { recordFails: true }),
  script([['exit', 'a'], ['activity', 'b', 'idle'], ['sizes']]),
  script([send('a'), ['read', 'a'], ['exit', 'a'], ['read', 'a']]),
];

interface Waited { sessions?: Sessions; live?: string | null; arriving?: boolean; pending?: number; entered?: number | null; abort?: boolean }
type Change = [at: number, change: Waited, event: 'activity' | 'exit' | 'session-removed' | null, session?: string];
interface Wait extends Waited { since: number; timeoutMs: number; changes?: Change[] }

/** Times are milliseconds after `NOW`. */
async function waits({ since, timeoutMs, changes = [], ...at }: Wait): Promise<unknown> {
  mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'], now: NOW });
  try {
    const known = { live: 's', ...at };
    const all = { ...known.sessions };
    const engine = manager(all);
    const abort = new AbortController();
    if (known.abort) abort.abort();
    let result: TurnWaitResult | undefined;
    void waitForTurnEnd(engine as never, {
      currentSession: () => known.live, arriving: () => known.arriving ?? false, pendingSends: () => known.pending ?? 0,
      lastEnteredAt: () => (typeof known.entered === 'number' ? NOW + known.entered : null),
    }, { since: NOW + since, timeoutMs, signal: abort.signal }).then((answer) => { result = answer; });
    await settle();
    const left = [...changes];
    for (let now = 0; !result && now < 60_000;) {
      mock.timers.tick(1);
      now += 1;
      while (left.length > 0 && left[0][0] === now) {
        const [, change, event, session = 's'] = left.shift()!;
        Object.assign(known, change);
        Object.assign(all, change.sessions);
        if (event) engine.emit(event, session);
        if (change.abort) abort.abort();
      }
      await Promise.resolve();
      await Promise.resolve();
    }
    return { result: { ...result!, turnEndedAt: result!.turnEndedAt === null ? null : result!.turnEndedAt - NOW }, listeners: engine.eventNames().length };
  } finally {
    mock.timers.reset();
  }
}

const state = (now: ActivityState | null, ...changes: NonNullable<Session['changes']>): Waited => ({ sessions: { s: { state: now, changes } } });
const WAITS: [Wait][] = [
  [{ ...state('idle', [-9, 'thinking', 'idle']), since: 0, timeoutMs: 2000 }], [{ ...state('idle', [-9, 'thinking', 'idle']), since: -9, timeoutMs: 2000 }], [{ ...state('idle', [-9, 'thinking', 'idle']), since: -8, timeoutMs: 1500 }],
  [{ ...state('idle', [-9, 'thinking', 'idle'], [-5, 'idle', 'idle'], [-3, 'idle', 'permission'], [-2, 'permission', 'idle']), since: -20, timeoutMs: 1500 }],
  [{ ...state('permission', [-90_000, 'thinking', 'permission']), since: 0, timeoutMs: 2000 }], [{ ...state('idle'), abort: true, since: 0, timeoutMs: 2000 }],
  [{ ...state('thinking'), since: 0, timeoutMs: 3000 }], [{ ...state('idle', [-5, 'idle', 'thinking'], [-4, 'thinking', 'idle'], [-3, 'idle', 'thinking']), since: -3, timeoutMs: 1500 }], [{ ...state(null), since: 0, timeoutMs: 1500 }],
  [{ ...state('thinking'), since: 0, timeoutMs: 9000, changes: [[1500, state('idle', [1500, 'thinking', 'idle']), 'activity']] }], [{ ...state('thinking'), since: 0, timeoutMs: 9000, changes: [[1500, state('idle', [1500, 'thinking', 'idle']), null]] }],
  [{ ...state('thinking'), since: 0, timeoutMs: 9000, changes: [[1500, state('permission', [1500, 'thinking', 'permission']), 'activity']] }], [{ ...state('thinking'), since: 0, timeoutMs: 9000, changes: [[1500, state('idle', [1500, 'thinking', 'idle']), 'activity', 'other'], [1700, {}, 'activity']] }],
  [{ ...state('thinking'), since: 0, timeoutMs: 9000, changes: [[1500, { live: null }, 'exit']] }], [{ ...state('thinking'), since: 0, timeoutMs: 9000, changes: [[1500, { live: null }, 'session-removed']] }], [{ ...state('thinking'), since: 0, timeoutMs: 9000, changes: [[1500, { live: null }, null]] }],
  [{ live: null, since: 0, timeoutMs: 2000 }], [{ live: null, arriving: true, since: 0, timeoutMs: 2500 }], [{ live: null, arriving: true, since: 0, timeoutMs: 9000, changes: [[1500, { arriving: false }, null]] }],
  [{ live: null, arriving: true, since: 0, timeoutMs: 9000, changes: [[500, { ...state('thinking'), live: 's', arriving: false }, 'activity'], [700, state('idle', [700, 'thinking', 'idle']), 'activity']] }],
  [{ ...state('idle', [5, 'thinking', 'idle']), pending: 1, since: 0, timeoutMs: 9000, changes: [[1500, { pending: 0, entered: 1500, ...state('thinking', [5, 'thinking', 'idle'], [1600, 'idle', 'thinking']) }, 'activity'], [2700, state('idle', [5, 'thinking', 'idle'], [1600, 'idle', 'thinking'], [2700, 'thinking', 'idle']), 'activity']] }],
  [{ ...state('idle', [-5, 'thinking', 'idle']), entered: 0, since: -10, timeoutMs: 1500 }], [{ ...state('idle', [-5, 'thinking', 'idle']), entered: -20, since: -10, timeoutMs: 1500 }], [{ ...state('idle', [-5, 'thinking', 'idle']), pending: 2, since: -10, timeoutMs: 1500 }],
  [{ ...state('idle', [-5, 'thinking', 'idle']), arriving: true, since: -10, timeoutMs: 9000, changes: [[1500, { arriving: false }, null]] }],
  // The next turn starts at once.
  [{ ...state('thinking'), since: 0, timeoutMs: 9000, changes: [[1500, state('idle', [1500, 'thinking', 'idle']), 'activity'], [1500, state('thinking', [1500, 'thinking', 'idle'], [1500, 'idle', 'thinking']), 'activity']] }],
  [{ ...state('thinking'), since: 0, timeoutMs: 9000, changes: [[700, { abort: true }, null]] }], [{ ...state('idle', [-5, 'thinking', 'idle']), live: 't', since: -10, timeoutMs: 1500 }],
];

const TASK = '11111111-0000-4000-8000-000000000001';
const MATE = '22222222-0000-4000-8000-000000000002';
/** Of `task-1` in the caller's project, or of the task `of` names. Asked about another, the app knows nothing of one. */
interface Design { of?: string; unset?: boolean; refusal?: string; up?: boolean; live?: string; arriving?: boolean; throws?: string; refuses?: string }
interface App {
  sessions?: Sessions;
  /** The running session of each task. */
  live?: Record<string, string>;
  hold?: { refused?: string; throws?: string };
  /** What `resumeTaskForAgent` answers. `null` while the app starts. */
  resume?: Record<string, unknown> | null;
  design?: Design | null;
  pasteFails?: string;
}
interface Call { tool: string; args: Record<string, unknown>; from?: string; times?: number; before?: Record<string, unknown> }

function steering(app: App, from: string | undefined, log: unknown[]): SteeringToolDependencies & { engine: never } {
  const sessionManager = manager(app.sessions ?? {}, app.live);
  const coordinator: SessionSendCoordinator = createSessionSendCoordinator({
    sessionManager: sessionManager as never,
    terminalSubmit: {
      submitContent: async (id, text, options) => {
        log.push({ paste: id, text });
        if (app.pasteFails) throw new Error(app.pasteFails);
        options?.onEntered?.();
      },
    },
  });
  const { design, resume, hold = {} } = app;
  const isOf = (taskId: string, projectId = OWN): boolean => projectId === OWN && taskId === (design?.of ?? TASK);
  return {
    coordinator, sessions: sessionManager as never, engine: sessionManager as never, callerSessionId: from,
    holdTaskMessage: ({ admit, ...message }) => {
      log.push({ hold: message });
      if (hold.throws) throw new Error(hold.throws);
      if (hold.refused) return { status: 'refused', error: hold.refused };
      const refused = admit?.();
      return refused ? { status: 'refused', error: refused } : { status: 'held', displayId: 7, rowId: 'row' };
    },
    resumeTask: resume === null ? undefined : async ({ holdMessage, ...request }) => {
      log.push({ resume: { ...request, callerSessionId: request.callerSessionId ?? null }, hasMessage: holdMessage !== undefined });
      if (resume?.throws) throw new Error(resume.throws as string);
      const held = resume?.holds ? holdMessage?.() : undefined;
      if (held?.status === 'refused') return { kind: 'refused', displayId: 7, refusal: { reason: 'hold_refused', error: held.error } };
      const { holds: _holds, ...outcome } = resume ?? {};
      return { displayId: 7, ...outcome } as never;
    },
    designAgent: design ? {
      isSet: (projectId: string) => projectId === OWN && !design.unset, refusal: (projectId: string, taskId: string) => (isOf(taskId, projectId) ? design.refusal ?? null : 'It is not of that task.'),
      isUp: (taskId: string) => isOf(taskId) && (design.up ?? false), liveSession: (taskId: string) => (isOf(taskId) ? design.live ?? null : null), arriving: (projectId: string, taskId: string) => isOf(taskId, projectId) && (design.arriving ?? false),
      deliver: async (message: { message: string }, paste: (delivery: unknown) => Promise<unknown>) => {
        log.push({ design: message });
        if (design.refuses) throw new RefusalError(design.refuses);
        if (design.throws) throw new Error(design.throws);
        return paste({ sessionId: design.live ?? 'design-1', text: `[job] ${message.message}`, landed: () => log.push('landed') });
      },
    } as never : undefined,
  };
}

const ROWS = 'SELECT session_id, task_id, agent, caller_session_id, caller_task_id, caller_project_id, message, status, error FROM session_messages_sent ORDER BY rowid';
async function called({ tool, args, from, times = 1, before }: Call, app: App, world: World): Promise<unknown> {
  const real = { log: console.log, warn: console.warn, error: console.error };
  Object.assign(console, { log: () => undefined, warn: () => undefined, error: () => undefined });
  try {
    const { resolver, log } = open(world);
    const dependencies = steering(app, from, log);
    const tools = collect((server) => { registerSteeringTools(server, resolver, dependencies); registerTurnWaitTools(server, resolver, dependencies); });
    if (before) await callTool(tools, 'kangentic_send_session_message', before);
    let result: unknown;
    for (let time = 0; time < times; time += 1) {
      log.length = 0;
      result = await callTool(tools, tool, args);
      await settle();
    }
    const database = world.sql?.[OWN]?.some((statement) => statement.includes('TABLE session_messages_sent')) ? undefined : projectDbs.get(OWN);
    const rows = database?.prepare(ROWS).all().slice(-3) ?? null;
    return { result, log, rows };
  } finally {
    Object.assign(console, real);
  }
}

const AT = '2026-01-01T00:00:00.000Z';
const taskRow = (id: string, number: number, session: string | null = null): string =>
  `INSERT INTO tasks (id, display_id, title, description, swimlane_id, position, session_id, created_at, updated_at) VALUES ('${id}', ${number}, 'Task ${number}', '', (SELECT id FROM swimlanes WHERE name = 'Executing'), 0, ${session ? `'${session}'` : 'NULL'}, '${AT}', '${AT}')`;
const sessionRow = (id: string, task: string): string =>
  `INSERT INTO sessions (id, task_id, session_type, agent_session_id, command, cwd, status, started_at) VALUES ('${id}', '${task}', 'claude_agent', 'cli-${id}', 'c', '/', 'running', '${AT}')`;
const sentRow = (id: string, session: string | null, status: string, more: { task?: string; agent?: string; caller?: string; at?: string } = {}): string =>
  `INSERT INTO session_messages_sent (id, session_id, task_id, agent, caller_session_id, caller_task_id, caller_project_id, message, status, error, created_at) VALUES ('${id}', ${session ? `'${session}'` : 'NULL'}, '${more.task ?? TASK}', '${more.agent ?? 'task'}', ${more.caller ? `'${more.caller}'` : 'NULL'}, NULL, NULL, 'Text of ${id}', '${status}', NULL, '${more.at ?? AT}')`;
const board = (...more: string[]): World => ({ sql: { [OWN]: [taskRow(TASK, 1), taskRow(MATE, 2, 'noted'), sessionRow('own', TASK), sessionRow('mate', MATE), sessionRow('old', MATE), ...more] } });
const BOARD = board();
const RUNNING: App = {
  sessions: { own: { task: TASK, project: OWN, state: 'thinking' }, mate: { task: MATE, project: OWN, state: 'idle' }, terminal: { task: 'transient', project: OWN, slot: 'slot-1' }, drawer: { task: TASK, project: OWN, designs: TASK }, away: { task: 'x', project: OTHER } },
  live: { [TASK]: 'own', [MATE]: 'mate' },
};
const ALONE: App = { ...RUNNING, live: { [TASK]: 'own' }, sessions: { own: RUNNING.sessions!.own, terminal: RUNNING.sessions!.terminal } };
const DESIGN: App = { ...RUNNING, design: { up: true, live: 'design-1' }, sessions: { ...RUNNING.sessions, 'design-1': { project: OWN, state: 'thinking', designs: TASK } } };
const STARTS: App = { ...DESIGN, design: {} };

type Input = [Call, App, World];
const message = (args: Record<string, unknown>, app: App = RUNNING, from: string | null = 'own', more: Partial<Call> & { world?: World } = {}): Input => {
  const { world = BOARD, ...call } = more;
  return [{ tool: 'kangentic_send_session_message', args: { message: 'Do it.', ...args }, ...(from ? { from } : {}), ...call }, app, world];
};
const MESSAGES: Input[] = [
  message({}), message({ taskId: '', sessionId: '' }), message({ taskId: '9' }), message({ taskId: '2' }), message({ taskId: MATE, deliverWhen: 'idle' }), message({ taskId: '2' }, RUNNING, null), message({ taskId: '2' }, RUNNING, 'terminal'), message({ taskId: '2' }, RUNNING, 'drawer'), message({ taskId: '2' }, RUNNING, 'away'), message({ taskId: '2' }, RUNNING, 'nobody'),
  message({ taskId: '1' }), message({ taskId: '1' }, { ...RUNNING, live: {} }), message({ sessionId: 'mate' }), message({ sessionId: 'mate', taskId: '2' }), message({ sessionId: 'mate', taskId: '1' }), message({ sessionId: 'away', taskId: '1' }), message({ sessionId: 'away' }), message({ sessionId: 'old', taskId: '1' }), message({ sessionId: 'cli-old', taskId: '2' }, ALONE), message({ sessionId: 'old' }, ALONE), message({ sessionId: 'gone', taskId: '2' }), message({ sessionId: 'gone' }),
  message({ taskId: '2' }, ALONE), message({ taskId: '2' }, ALONE, null), message({ taskId: '2' }, ALONE, 'terminal'), message({ taskId: '2' }, { ...ALONE, hold: { refused: 'Task #2 is in Done.' } }), message({ taskId: '2' }, { ...ALONE, hold: { throws: 'disk I/O error' } }), message({ taskId: '2' }, ALONE, 'own', { times: 31 }), message({ taskId: '2' }, { ...ALONE, hold: { refused: 'No.' } }, 'own', { times: 31 }),
  message({ taskId: '2' }, { ...ALONE, sessions: { ...ALONE.sessions, noted: { task: MATE } } }), message({ taskId: '2' }, { ...ALONE, sessions: { ...ALONE.sessions, noted: {} } }), message({ taskId: '2' }, { ...ALONE, sessions: { ...ALONE.sessions, noted: { task: TASK } } }), message({ taskId: '2' }, { ...RUNNING, sessions: { ...RUNNING.sessions, mate: { task: MATE, closed: true } } }),
  message({ taskId: '2' }, { ...RUNNING, pasteFails: 'the terminal is gone' }), message({ taskId: '2' }, { ...RUNNING, sessions: { ...RUNNING.sessions, mate: { task: MATE, project: OWN, state: 'permission', blocker: 'a question is open' } } }), message({ taskId: '2', deliverWhen: 'idle' }, { ...RUNNING, sessions: { ...RUNNING.sessions, mate: { task: MATE, project: OWN, state: 'permission', blocker: 'a question is open' } } }),
  message({ taskId: '2', project: 'website' }), message({ taskId: '2', project: 'nope' }), message({ taskId: '2' }, RUNNING, 'own', { world: board('DROP TABLE session_messages_sent') }), message({ taskId: '2', agent: 'task', forEvaluation: true }), message({ taskId: '2' }, RUNNING, 'own', { world: { ...BOARD, sql: { [OWN]: ['DROP TABLE tasks'] } } }),
  message({ agent: 'design' }), message({ agent: 'design', sessionId: 'mate' }, DESIGN), message({ agent: 'design' }, DESIGN, 'drawer'), message({ agent: 'design' }, DESIGN), message({ agent: 'design', taskId: ' NULL ' }, DESIGN), message({ agent: 'design', taskId: '1' }, DESIGN), message({ agent: 'design', deliverWhen: 'idle' }, DESIGN), message({ agent: 'design' }, DESIGN, null), message({ agent: 'design' }, DESIGN, 'terminal'),
  message({ agent: 'design', taskId: '9' }, DESIGN), message({ agent: 'design', taskId: '9' }, DESIGN, null), message({ agent: 'design', taskId: '2' }, DESIGN), message({ agent: 'design', taskId: '2', forEvaluation: true }, { ...DESIGN, design: { ...DESIGN.design, of: MATE } }), message({ agent: 'design', taskId: '1', forEvaluation: true }, DESIGN, null), message({ agent: 'design', project: 'website' }, DESIGN), message({ agent: 'design', taskId: '1', project: 'website' }, DESIGN), message({ agent: 'design' }, { ...DESIGN, design: { unset: true } }), message({ agent: 'design', taskId: '2' }, { ...DESIGN, design: { unset: true } }), message({ agent: 'design' }, { ...DESIGN, design: { refusal: 'Task #1 is done.' } }), message({ agent: 'design', project: 'nope' }, DESIGN),
  message({ agent: 'design' }, { ...DESIGN, design: { ...DESIGN.design, refuses: 'Its worktree is gone.' } }), message({ agent: 'design' }, { ...DESIGN, design: { ...DESIGN.design, throws: 'boom' } }), message({ agent: 'design' }, { ...DESIGN, pasteFails: 'gone' }), message({ agent: 'design' }, DESIGN, 'own', { world: board('DROP TABLE session_messages_sent') }),
  message({ sessionId: 'old', taskId: '2' }, { ...RUNNING, sessions: { ...RUNNING.sessions, old: { task: MATE, project: OWN } } }), message({ sessionId: 'old', taskId: '2' }),
  message({ sessionId: 'noted', taskId: '2' }, { ...ALONE, sessions: { ...ALONE.sessions, noted: {} } }), message({ sessionId: 'noted' }, { ...ALONE, sessions: { ...ALONE.sessions, noted: {} } }),
  message({ agent: 'design', taskId: 'none' }, DESIGN), message({ agent: 'design', taskId: 'undefined' }, DESIGN),
  message({ agent: 'design' }, STARTS), message({ agent: 'design' }, { ...STARTS, sessions: { ...STARTS.sessions, 'design-1': { closed: true } } }), message({ agent: 'design' }, { ...STARTS, design: { refuses: 'No folder.' } }), message({ agent: 'design' }, { ...STARTS, design: { throws: 'boom' } }), message({ agent: 'design' }, STARTS, 'own', { times: 31 }),
];

const RESUMED = { kind: 'resumed', holds: true, held: true };
const resume = (args: Record<string, unknown>, app: App = { ...ALONE, resume: RESUMED }, from: string | null = 'terminal', times = 1): Input => [{ tool: 'kangentic_resume_task', args: { taskId: '2', ...args }, ...(from ? { from } : {}), times }, app, BOARD];
const RESUMES: Input[] = [
  resume({}), resume({ message: 'Go on.' }), resume({ message: 'Go on.' }, undefined, null), resume({ message: 'Go on.' }, undefined, 'own'), resume({ taskId: '1' }, undefined, 'own'), resume({}, undefined, 'drawer'), resume({ taskId: '9' }), resume({}, { ...RUNNING, resume: RESUMED }, 'drawer'), resume({}, { ...ALONE, resume: null }), resume({ project: 'website' }), resume({ project: 'nope' }),
  resume({}, { ...RUNNING, resume: { kind: 'live', sessionId: 'mate' } }), resume({ message: 'Go on.' }, { ...RUNNING, resume: { kind: 'live', sessionId: 'mate' } }), resume({ message: 'Go on.' }, { ...RUNNING, resume: { kind: 'live', sessionId: 'away' } }), resume({ message: 'Go on.' }, { ...RUNNING, resume: { kind: 'live', sessionId: 'gone' } }),
  resume({ message: 'Go on.' }, { ...ALONE, resume: RESUMED, hold: { refused: 'Nothing is held there.' } }), resume({ message: 'Go on.' }, { ...ALONE, resume: RESUMED, hold: { throws: 'disk I/O error' } }), resume({ message: 'Go on.' }, undefined, 'terminal', 31), resume({}, { ...ALONE, resume: { throws: 'boom' } }),
  resume({}, { ...ALONE, resume: { kind: 'failed', held: false, error: 'No CLI.' } }), resume({}, { ...ALONE, resume: { kind: 'refused', refusal: { reason: 'not_owner' } } }), resume({}, { ...ALONE, resume: { kind: 'queued', held: false } }),
];

const LOG = board(sentRow('m1', 'mate', 'delivered', { task: MATE, caller: 'own' }), sentRow('m2', 'mate', 'refused', { task: MATE, at: '2026-01-02T00:00:00.000Z' }), sentRow('m3', 'old', 'delivered', { task: MATE }), sentRow('m4', null, 'held', { task: MATE, at: '2026-01-03T00:00:00.000Z' }), sentRow('m5', null, 'queued', { agent: 'design' }), sentRow('m6', 'own', 'odd'));
const read = (args: Record<string, unknown>, world: World = LOG): Input => [{ tool: 'kangentic_get_session_messages_sent', args }, RUNNING, world];
const READS: Input[] = [
  read({}), read({ taskId: '', sessionId: '' }), read({ taskId: '1', sessionId: 'own' }), read({ taskId: '9' }), read({ taskId: '2' }), read({ taskId: '1' }), read({ sessionId: 'mate' }), read({ sessionId: 'gone' }), read({ taskId: '2', status: 'delivered' }), read({ taskId: '2', status: 'cleared' }),
  read({ taskId: '2' }, board(...Array.from({ length: 101 }, (_, index) => sentRow(`n${index}`, 'mate', 'delivered', { task: MATE, at: new Date(NOW + index).toISOString() })))),
  read({ taskId: '2', tail: 2 }), read({ taskId: '2', tail: 1, status: 'delivered' }), read({ sessionId: 'mate', project: 'website' }), read({ sessionId: 'mate' }, board('DROP TABLE session_messages_sent')),
];

const ended = (at: number): App => ({ ...RUNNING, sessions: { ...RUNNING.sessions, mate: { task: MATE, project: OWN, state: 'idle', changes: [[at, 'thinking', 'idle']] } } });
const wait = (args: Record<string, unknown>, app: App = RUNNING, from: string | null = 'own', more: Partial<Call> & { world?: World } = {}): Input => {
  const { world = BOARD, ...call } = more;
  return [{ tool: 'kangentic_wait_for_turn', args: { timeoutMs: 1, ...args }, ...(from ? { from } : {}), ...call }, app, world];
};
const landed = (at: number, caller?: string, design = false): World => board(sentRow('m1', design ? null : 'mate', 'delivered', { task: design ? TASK : MATE, agent: design ? 'design' : 'task', caller, at: new Date(NOW + at).toISOString() }));
const DREW: App = { ...DESIGN, sessions: { ...DESIGN.sessions, 'design-1': { project: OWN, state: 'idle', designs: TASK, changes: [[-50, 'thinking', 'idle']] } } };
const TURN_WAITS: Input[] = [
  wait({}), wait({ agent: 'design' }, DESIGN, null), wait({ taskId: '' }), wait({ taskId: '9' }), wait({ taskId: '1' }), wait({ taskId: '2' }), wait({ taskId: '2' }, ended(0)), wait({ taskId: '2' }, ended(-1)), wait({ taskId: '2', since: NOW - 1 }, ended(-1)), wait({ taskId: '2' }, ALONE), wait({ taskId: '2' }, ALONE, 'mate'),
  wait({ taskId: '2' }, ended(-50), 'own', { world: landed(-60, 'own') }), wait({ taskId: '2' }, ended(-50), 'own', { world: landed(-40, 'own') }), wait({ taskId: '2' }, ended(-50), 'own', { world: landed(-60, 'mate') }), wait({ taskId: '2' }, ended(-50), null, { world: landed(-60, 'mate') }),
  wait({ taskId: '2' }, ended(0), 'own', { before: { taskId: '2', message: 'Go.' } }), wait({ taskId: '2', since: NOW - 60 }, ended(-50), 'own', { before: { taskId: '2', message: 'Go.' } }), wait({ taskId: '1' }, RUNNING, 'mate', { before: { taskId: '1', message: 'Go.', deliverWhen: 'idle' } }),
  wait({ agent: 'design' }), wait({ agent: 'design' }, DESIGN), wait({ agent: 'design' }, DESIGN, 'design-1'), wait({ agent: 'design', taskId: '1' }, DESIGN, 'design-1'), wait({ agent: 'design', taskId: '1' }, DREW, 'own', { world: landed(-60, 'own', true) }), wait({ agent: 'design' }, DREW), wait({ agent: 'design', taskId: '2' }, STARTS), wait({ agent: 'design' }, { ...STARTS, design: { arriving: true } }),
  wait({ taskId: '2' }, ended(0), 'own', { before: { taskId: '2', message: 'Go.' }, world: landed(40, 'own') }), wait({ agent: 'design', taskId: '' }, DREW),
  wait({ taskId: '2', project: 'website' }), wait({ taskId: '2' }, RUNNING, 'own', { world: board('DROP TABLE session_messages_sent') }),
];

const describeAs = (result: Partial<TurnWaitResult>): [string, TurnWaitResult] => ['Task #1\'s agent', { outcome: 'idle', state: 'idle', sessionId: 's', turnEndedAt: NOW, turnStarted: false, pendingSends: 0, waitedMs: 12, aborted: false, ...result }];
const ends = (kind: string): Record<string, unknown>[] => [{ kind, displayId: 7, held: true, error: 'E.' }, { kind, displayId: 7, held: false, error: 'E.' }];
const refusals = [{ reason: 'not_owner' }, { reason: 'column', column: 'todo' }, { reason: 'column', column: 'done' }, { reason: 'column', column: 'archived' }, { reason: 'not_paused' }, { reason: 'workflow_paused' }, { reason: 'workflow_recovery' }, { reason: 'hold_refused', error: 'As it is.' }];

export default {
  'session-sends': { call: sends, inputs: SENDS },
  'turn-waits': { call: waits, inputs: WAITS },
  'turn-wait-timeouts': { call: clampTurnWaitTimeout, inputs: [[undefined], [0], [-1], [0.5], [1], [1999.9], [45_000], [45_001], [1e12]] },
  'turn-wait-texts': {
    call: describeTurnWait,
    inputs: [
      describeAs({}), describeAs({ turnEndedAt: null, state: null }), describeAs({ outcome: 'permission', state: 'permission' }), describeAs({ outcome: 'exited', sessionId: null }), describeAs({ outcome: 'not_running' }),
      describeAs({ outcome: 'timeout' }), describeAs({ outcome: 'timeout', turnStarted: true, state: 'thinking', pendingSends: 2 }), describeAs({ outcome: 'timeout', turnStarted: true, aborted: true }),
    ],
  },
  'resume-replies': { call: resumeTaskReply, inputs: [...['resumed', 'queued', 'in_flight', 'superseded', 'failed'].flatMap(ends), ...refusals.map((refusal) => ({ kind: 'refused', displayId: 7, refusal }))].map((outcome) => [outcome]) },
  'held-replies': { call: heldMessageReply, inputs: [[7]] },
  'steering-lists': {
    call: (designRole: DesignRole | null) => listTools((server) => {
      const dependencies = { ...(designRole ? { designRole } : {}) } as never;
      registerSteeringTools(server, {} as never, dependencies);
      registerTurnWaitTools(server, {} as never, dependencies);
    }),
    inputs: [[null], ['unset'], ['outside'], ['task_agent'], ['drawer']],
  },
  'steering-calls': { call: called, inputs: [...MESSAGES, ...RESUMES, ...READS, ...TURN_WAITS], now: NOON },
};
