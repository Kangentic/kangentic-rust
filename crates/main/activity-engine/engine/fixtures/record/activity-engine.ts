// Stories about sessions, told to the original's activity engine. A story is a list of steps: a call on the engine,
// `advance` for the clock, `jump` for a time of day that somebody sets, `held` for the sessions whose computer cannot be reached, and `during` for what the owner
// does in the middle of a callback. Each step records its answer, the callbacks and what changed in the states.
import { ActivityEngine } from '../../../../../../src/main/activity-engine/engine';
import type { ActivityEngineOptions, SessionEngineState } from '../../../../../../src/main/activity-engine/engine';
import type { SessionEvent } from '../../../../../../src/shared/types';
import { Dice, event, rolled, type Step } from '../../../tracking/fixtures/record/helpers';
import { withTime, type VirtualTime } from '../../../tracking/fixtures/record/virtual-time';

type View = Record<string, unknown>;

const plain = (value: unknown): unknown => JSON.parse(JSON.stringify(value ?? null));

/** The state with its maps and sets as plain values. The transitions are told apart, at the end of a story. */
function viewOf(state: Readonly<SessionEngineState>): View {
  const { recentTransitions: _transitions, recentPtyChunks: _chunks, ...rest } = state;
  const entries = Object.entries(rest).map(([key, value]) => {
    if (value instanceof Map) return [key, [...value]];
    if (value instanceof Set) return [key, [...value]];
    return [key, value];
  });
  return Object.fromEntries([...entries, ['pendingToolStack', state.pendingToolStack.map(({ id, name, launchesSubagent }) => [id ?? null, name, launchesSubagent === true])]]);
}

/** When the next timer runs. */
function nextTimer(time: VirtualTime): number | null {
  const { timers } = time as unknown as { timers: Array<{ runAt: number }> };
  return timers.length === 0 ? null : Math.min(...timers.map(({ runAt }) => runAt));
}

export function tell(options: ActivityEngineOptions, steps: Step[]): unknown {
  return withTime((time) => {
    let calls: unknown[] = [];
    let held: string[] = [];
    let during: { call: string; steps: Step[] } | null = null;
    const called = (name: string, ...values: unknown[]) => {
      calls.push(plain([name, ...values]));
      if (during?.call !== name) return;
      const { steps: inside } = during;
      during = null;
      for (const step of inside) calls.push(plain(['answer', perform(step)]));
    };
    const engine = new ActivityEngine({
      onActivityChange: (...values) => called('activity', ...values),
      onReasonChange: (...values) => called('reason', ...values),
      onSyntheticEvent: (...values) => called('synthetic', ...values),
      onTurnEnded: (...values) => called('ended', ...values),
      onTurnEndedHeld: (...values) => called('endedHeld', ...values),
      onTurnStarted: (...values) => called('started', ...values),
    }, {
      ...options,
      isHeld: (sessionId) => {
        called('isHeld', sessionId);
        return held.includes(sessionId);
      },
    });
    function perform([method, ...values]: Step): unknown {
      if (method === 'advance') return time.advance(values[0] as number);
      if (method === 'jump') return time.jump(values[0] as number);
      if (method === 'held') { held = values[0] as string[]; return null; }
      if (method === 'during') { during = { call: values[0] as string, steps: values[1] as Step[] }; return null; }
      // So many that their callbacks are only counted.
      if (method === 'subagents') {
        for (let index = 0; index < (values[0] as number); index += 1) perform(subStart(`s${index}`));
        return calls.splice(0).length;
      }
      if (method === 'setIdleTimestamp') {
        const state = engine.getState(values[0] as string);
        if (state) state.idleTimestamp = values[1] as number;
        return null;
      }
      if (method === 'getState' || method === 'getOrCreateState') {
        const state = engine[method](values[0] as string);
        return state ? viewOf(state) : null;
      }
      const given = values.map((value) => value ?? undefined);
      return (engine as unknown as Record<string, (...values: unknown[]) => unknown>)[method](...given);
    }
    let before: Record<string, View> = {};
    const told = steps.map((step) => {
      calls = [];
      const answer = plain(perform(step));
      const after: Record<string, View> = {};
      engine.forEachState((sessionId, state) => { after[sessionId] = plain(viewOf(state)) as View; });
      const changes = Object.entries(after).map(([sessionId, view]) => {
        const old = before[sessionId] ?? {};
        return [sessionId, Object.fromEntries(Object.entries(view).filter(([key, value]) => JSON.stringify(old[key]) !== JSON.stringify(value)))];
      }).filter(([, fields]) => Object.keys(fields as View).length > 0);
      before = after;
      const heldTurns = Object.keys(after).filter((sessionId) => engine.isTurnHeldByBackgroundWork(sessionId));
      return [answer, calls, Object.fromEntries(changes), Object.keys(after), heldTurns, nextTimer(time)];
    });
    return { told, stats: Object.keys(before).map((sessionId) => plain(engine.getStatsSnapshot(sessionId))) };
  });
}

export const S = 'one';
const send = (type: string, fields: Partial<SessionEvent> = {}): Step => ['processEvent', S, event(type, fields)];
export const start = (toolId?: string, fields: Partial<SessionEvent> = {}): Step => send('tool_start', { tool: 'Bash', toolId, ...fields });
export const end = (toolId?: string, fields: Partial<SessionEvent> = {}): Step => send('tool_end', { tool: 'Bash', toolId, ...fields });
export const shell = (detail?: string, fields: Partial<SessionEvent> = {}): Step => send('background_shell_start', { detail, ...fields });
export const shellEnd = (detail?: string): Step => send('background_shell_end', { detail });
const subStart = (subagentId?: string): Step => send('subagent_start', { detail: 'Explore', subagentId });
const subStop = (subagentId?: string, detail: string | undefined = 'Explore'): Step => send('subagent_stop', { detail, subagentId });
const permission = (tool?: string, waitKind?: SessionEvent['waitKind']): Step => send('idle', { detail: 'permission', tool, waitKind });
export const stop = send('idle');
export const prompt = send('prompt');
const hint = send('idle_hint');
export const wait = (milliseconds: number): Step => ['advance', milliseconds];
const jump = (milliseconds: number): Step => ['jump', milliseconds];
const on = (method: string, ...values: unknown[]): Step => [method, S, ...values];
export const init = on('initSession', false);
const seeded = on('initSession', true);
const repeat = (count: number, make: (index: number) => Step | Step[]): Step[] => (
  Array.from({ length: count }, (_, index) => make(index)).flatMap((made) => (Array.isArray(made[0]) ? made as Step[] : [made as Step]))
);
export const FLAG = 'npm run dev # --kangentic-no-activity-hold';

/** What each watchdog waits for, to the millisecond. */
const LIMITS: Array<[Step[], number]> = [
  [[seeded], 180_000],
  [[init, start('t1')], 300_000],
  [[init, start()], 300_000],
  [[init, prompt, subStart('a')], 300_000],
  [[init, prompt, shell('bash_1'), stop], 300_000],
  [[init, prompt, shell('npm run watch'), stop], 30_000],
  [[init, prompt, shell('bash_1'), shell('npm run watch'), stop], 300_000],
  [[init, on('forceThinking', true)], 30_000],
  [[init, on('forceThinking', false)], 180_000],
  [[init, prompt, subStart('a'), hint], 180_000],
  [[init, start('t1'), hint], 180_000],
  [[init, prompt, send('turn_retrying', { detail: 'overloaded' })], 180_000],
  [[init, prompt, subStart('a'), send('turn_retrying')], 300_000],
  [[init, prompt, subStart('a'), send('turn_retrying'), hint], 180_000],
];

const written: Step[][] = [
  // Its life.
  [init, wait(10), on('initSession', true), wait(5), on('initSession', false), on('getActivityReason'), on('deleteSession'), on('getState'), on('getActivityReason'), on('getStatsSnapshot')],
  [init, ['initSession', 'two', true], ['getActivityCache'], ['deleteSession', S], init, ['getActivityCache'], wait(400_000), ['getActivityCache']],
  [seeded, ['dispose'], ['dispose'], wait(400_000), prompt, init, on('forceThinking', true), on('forceIdle'), on('markThinkingSignal'), on('markIdleAuthoritative'),
    on('restartIdleClock'), on('markBackgroundShellsAlive'), on('markPtyOutput'), on('markPtyChunk'), on('markBackgroundShellEnded', 'bash_1'),
    on('markBackgroundShellsAsServices', ['bash_1']), on('markPermissionRejected', 't1'), on('adoptAnonymousBackgroundShells', 2),
    on('discardInterruptedTurnWork'), ['getActivityCache'], on('getOrCreateState')],
  [on('markThinkingSignal'), on('markIdleAuthoritative'), on('restartIdleClock'), on('markBackgroundShellsAlive'), on('markPtyOutput'), on('markPtyChunk'),
    on('markBackgroundShellEnded', 'bash_1'), on('markBackgroundShellsAsServices', ['bash_1']), on('markPermissionRejected', 't1'), on('discardInterruptedTurnWork'),
    on('deleteSession'), on('setIdleTimestamp', 4), on('isTurnHeldByBackgroundWork'), on('adoptAnonymousBackgroundShells', 0), on('getState')],
  [on('getOrCreateState'), wait(70), on('getActivityReason'), on('restartIdleClock'), on('getActivityReason'), prompt, wait(5), on('restartIdleClock'), permission(), on('restartIdleClock')],
  [wait(50), prompt, wait(50), stop, wait(500), on('setIdleTimestamp', 7), on('restartIdleClock'), wait(50), on('restartIdleClock')],
  // The turn, and the time it takes until it counts as over.
  [init, wait(10), prompt, wait(10), stop, wait(399), wait(1), wait(10), prompt, stop, wait(100), start('t1'), wait(400), stop, wait(400)],
  [init, prompt, stop, wait(399), on('markThinkingSignal'), wait(1), wait(400)],
  [init, start('t1'), start('t2', { tool: 'Read' }), end('t1'), end('t2', { tool: 'Read' }), stop, wait(400), on('getStatsSnapshot')],
  [init, start('t1'), start('t2', { tool: 'Read' }), start('t3'), end('t2', { tool: 'Read' }), end('t9'), end('t9', { tool: undefined }), end(), end()],
  [init, start(), start(undefined, { tool: 'Read' }), start(), end(undefined, { tool: 'Read' }), send('tool_end'), send('tool_end'), send('tool_end')],
  [init, start('', { tool: 'Read' }), start('t2', { tool: '' }), end('', { tool: '' }), end('t2'), start('t1', { tool: 'Read' }), start('t1', { tool: 'Bash' }), end('t1', { tool: 'Bash' })],
  [init, prompt, send('compact'), stop, wait(400), send('compact'), send('worktree_create'), stop, wait(400)],
  [init, prompt, ...['session_start', 'session_end', 'notification', 'teammate_idle', 'task_completed', 'config_change', 'worktree_remove', 'model_start', 'model_end',
    'tool_selection_start', 'plan_approval_sent', 'tool_approval_sent', 'something_new'].flatMap((type) => [wait(3), send(type, { detail: 'x' })])],
  [init, prompt, hint, wait(400), prompt, start('t1'), hint, end('t1'), wait(1000), stop, wait(400), hint],
  [init, prompt, send('idle', { detail: 'timeout' }), wait(400), prompt, send('idle', { detail: 'prompt' }), wait(400)],
  // The session goes while its turn is about to count as over.
  [init, prompt, stop, wait(100), on('deleteSession'), wait(400)],
  [init, prompt, stop, wait(100), on('deleteSession'), init, wait(400), prompt, stop, wait(400)],
  // Stops.
  [init, prompt, start('t1'), shell('bash_1'), subStart('a'), permission('Bash'), wait(5), send('interrupted', { detail: 'user' }), subStop('a'), prompt],
  [init, prompt, subStart('a'), send('turn_failed', { detail: 'overloaded' }), wait(5), prompt, send('turn_failed'), send('turn_failed', { detail: '' })],
  [init, prompt, start('t1'), subStart('a'), shell('bash_1'), send('turn_retrying', { detail: 'overloaded' }), stop, hint, start('t2'), end('t2'), subStop('a'), stop, wait(400)],
  [init, prompt, hint, send('turn_retrying'), wait(400), send('turn_retrying', { detail: 'x' }), prompt, permission(), send('turn_retrying'), prompt],
  [init, prompt, start('t1'), permission('Bash'), hint, send('turn_retrying'), prompt, send('turn_retrying'), on('forceThinking'), send('turn_retrying'), on('forceIdle')],
  // Permission prompts.
  [init, prompt, start('t1'), start('t2', { tool: 'Read' }), permission('Bash', 'approval'), end('t2', { tool: 'Read' }), start('t3'), end('t3'), end('t1')],
  [init, prompt, start('t1', { tool: 'ExitPlanMode' }), permission('ExitPlanMode', 'question'), wait(50), end('t1', { tool: 'ExitPlanMode' }), stop, wait(400)],
  [init, prompt, start('t1'), permission('Read'), start('t1'), permission(), prompt, permission(), stop, permission(), hint, permission(undefined, 'approval')],
  [init, prompt, permission(), permission(undefined, 'question'), permission(undefined, 'approval'), start('t1'), permission(), start()],
  [init, prompt, subStart('a'), start('t1'), start('t2', { tool: 'Task', launchesSubagent: true }), permission('Task'), start('t4', { tool: 'Read' }), start(), subStart('b')],
  [init, prompt, subStart('a'), start('t1'), permission('Bash'), subStart('b'), end('t9'), end('t1'), stop, wait(400), subStop('a'), subStop('b'), wait(400)],
  [init, prompt, start('t1'), permission('Bash'), on('markPermissionRejected', 't9'), on('markPermissionRejected', 't1'), on('markPermissionRejected', 't1'), wait(400)],
  [init, prompt, start('t1'), permission('Bash'), stop, permission(), on('markPermissionRejected', 't1')],
  [init, prompt, subStart('a'), start('t0', { tool: 'Read' }), start('t1'), permission('Bash'), on('markPermissionRejected', 't1'), wait(300_000), wait(400)],
  [init, start('t1'), permission('Bash'), stop, permission('Bash'), start('t2'), permission('Bash'), wait(900_000), on('forceThinking'), permission(), on('forceIdle')],
  [init, wait(20), permission(), wait(20), stop, wait(20), permission(), wait(20), prompt, wait(20), permission(), wait(20), send('interrupted')],
  [init, prompt, send('plan_auto_approved'), stop, wait(400), send('plan_auto_approved')],
  [init, start('t1', { tool: '' }), permission(''), end('t1', { tool: '' }), permission('Read', 'other' as SessionEvent['waitKind']), prompt, permission('Read', '' as SessionEvent['waitKind'])],
  // The call it waits for is no longer among those that run.
  [init, prompt, permission('Bash'), start('t1'), permission('Bash'), end(), on('markPermissionRejected', 't1'), wait(400)],
  [init, prompt, start('t1'), permission('Bash'), on('discardInterruptedTurnWork'), on('markPermissionRejected', 't1'), wait(400)],
  // Who hears of the turn takes its time.
  [init, prompt, stop, wait(400), ['during', 'started', [wait(10)]], start('t1'), on('getStatsSnapshot')],
  // What a session went through is gone with it.
  [init, prompt, start('t1'), end('t1'), stop, wait(400), on('getStatsSnapshot'), on('deleteSession'), init, on('getStatsSnapshot')],
  // Subagents.
  [init, prompt, subStart('a'), subStart('a'), subStop('a'), subStop('a'), subStop('a', ''), subStart('a'), subStop('a'), subStart(), subStart(''), subStop(), subStop(''), subStop('')],
  [init, prompt, subStart('a'), subStart('b'), stop, subStop('a'), stop, subStop('b'), stop, wait(400)],
  [init, prompt, ...repeat(66, (index) => subStart(`s${index}`)), subStart('s0'), subStop('s1'), subStart('s70'), subStart('s2'), on('forceIdle'), subStop('s3')],
  [init, prompt, subStart('live'), ...repeat(70, (index) => [subStart(`s${index}`), subStop(`s${index}`)]), subStart('live'), subStop('live')],
  [init, prompt, subStart('a'), start('x1', { subagentId: 'a' }), start('x2', { subagentId: 'ghost' }), send('interrupted', { subagentId: 'ghost' }), subStart(),
    start('x3', { subagentId: 'ghost' }), on('isInternalAgentEvent', event('tool_end', { subagentId: 'ghost' })), subStop(), shell('bash_1', { subagentId: 'ghost' }),
    on('isInternalAgentEvent', event('prompt', { subagentId: 'ghost' })), on('isInternalAgentEvent', event('tool_end', { subagentId: '' })),
    on('isInternalAgentEvent', event('tool_end', { subagentId: 'ghost' })), ['isInternalAgentEvent', 'nobody', event('background_shell_end', { subagentId: 'ghost' })],
    ['isInternalAgentEvent', 'nobody', event('tool_start')]],
  // Only so many are remembered, and the first is forgotten first.
  [init, prompt, ['subagents', 1025], ...['s0', 's1', 's1024'].map((subagentId) => on('isInternalAgentEvent', event('tool_end', { subagentId }))), start('t1', { subagentId: 's0' })],
  // Background shells.
  [init, prompt, start('t1'), shell('bash_1', { toolId: 't1' }), stop, wait(10), shellEnd('bash_1'), wait(400), shellEnd('bash_1'), shellEnd()],
  [init, prompt, start('t0', { tool: 'Read' }), start('t1'), shell('bash_1', { toolId: 't1' }), shell('bash_1', { toolId: 't0' }), shell('npm run watch', { toolId: 't8' }), shellEnd(), shellEnd('bash_9')],
  [init, prompt, start('t1', { detail: FLAG }), shell('bash_1', { toolId: 't1' }), start('t2', { detail: FLAG }), end('t2'), shell('bash_2', { toolId: 't2' }), stop, shellEnd('bash_2'), wait(400), shellEnd('bash_1')],
  [init, prompt, shell(FLAG, { toolId: 't1' }), shell('bash_1', { toolId: 't1' }), shell(FLAG), shell('bash_2', { noActivityHold: true }), shell('bash_3'), shell('x'.repeat(200)), shell('')],
  [init, prompt, ...repeat(18, (index) => start(`f${index}`, { detail: FLAG })), start('f3', { detail: FLAG }), shell('bash_0', { toolId: 'f0' }), shell('bash_3', { toolId: 'f3' })],
  [init, on('markBackgroundShellsAsServices', repeat(18, (index) => [`bash_${index}`] as unknown as Step).flat()), shell('npm run watch'), shell('bash_17'), shell('bash_0'), stop, wait(400), on('forceIdle')],
  [init, prompt, shell('bash_1'), shell('bash_2'), stop, on('markBackgroundShellsAsServices', ['bash_1', 'bash_1', 'bash_7']), on('markBackgroundShellEnded', 'bash_1'), on('markBackgroundShellsAsServices', ['bash_2']), wait(400)],
  [init, prompt, shell('bash_1'), shell('npm run watch'), on('markBackgroundShellEnded', 'bash_9'), on('markBackgroundShellEnded'), on('markBackgroundShellEnded'), stop, wait(4),
    on('markBackgroundShellEnded', 'bash_1', { source: 'transcript' }), wait(400), on('markBackgroundShellEnded')],
  [init, prompt, shell('bash_1'), stop, on('markBackgroundShellEnded', 'bash_1', { source: 'expired' }), shell('bash_2'), wait(400), on('forceIdle', { keepBackgroundShells: true }), wait(5), on('markBackgroundShellEnded', 'bash_2'), wait(400)],
  [init, on('adoptAnonymousBackgroundShells', 2), on('markBackgroundShellEnded'), wait(20_000), on('markBackgroundShellsAlive'), wait(29_999), on('markBackgroundShellsAlive'), wait(30_000), wait(400)],
  [init, prompt, shell('npm run watch'), stop, wait(20_000), on('markThinkingSignal'), shell('npm test'), wait(9_999), wait(1), wait(400), on('getStatsSnapshot')],
  [init, prompt, shell('bash_1'), on('markBackgroundShellsAlive'), stop, wait(200_000), on('markBackgroundShellsAlive'), wait(299_999), wait(1), wait(400)],
  // A turn that ended while a shell goes on.
  [init, wait(5), prompt, shell('bash_1'), stop, on('isTurnHeldByBackgroundWork'), stop, send('notification'), wait(5), prompt, shell('bash_2'), stop, shellEnd('bash_1'), shellEnd('bash_2'), wait(400)],
  [init, prompt, shell('bash_1'), hint, wait(5), stop, wait(5), send('idle', { detail: 'timeout' }), permission(), prompt, stop, shellEnd('bash_1'), wait(200), prompt, wait(400)],
  // The turn ends between the start of a shell that holds nothing and its id. The flag inside a quoted argument counts too.
  [init, prompt, start('t1', { detail: FLAG }), send('interrupted'), shell('bash_1', { toolId: 't1' }), wait(5), prompt, stop, wait(400), wait(30_000)],
  [init, prompt, start('t1', { detail: FLAG }), on('forceIdle'), shell('bash_1', { toolId: 't1' }), prompt, stop, wait(400), wait(30_000)],
  ...['sh -c "npm run dev --kangentic-no-activity-hold"', "sh -c 'npm run dev # --kangentic-no-activity-hold'", 'echo "--kangentic-no-activity-hold"', 'npm run dev -- --kangentic-no-activity-holder'].map((command) => (
    [init, prompt, start('t1', { detail: command }), shell('bash_1', { toolId: 't1' }), shell(command), stop, wait(400), wait(30_000)])),
  // What the terminal prints.
  [seeded, ...repeat(4, () => [wait(100_000), on('markPtyOutput')]), wait(179_999), wait(1)],
  [seeded, hint, on('forceThinking', true), wait(20_000), on('markPtyOutput'), wait(9_999), wait(1)],
  [init, start('t1'), ...repeat(3, () => [wait(200_000), on('markPtyOutput')]), wait(299_999), wait(1), wait(400)],
  [init, prompt, subStart('a'), send('turn_retrying'), wait(200_000), on('markPtyOutput'), wait(99_999), wait(1), wait(400), subStop('a')],
  [init, prompt, subStart('a'), hint, wait(100_000), on('markPtyOutput'), wait(100_000), wait(80_000), wait(400)],
  [seeded, wait(100), on('markPtyOutput'), on('forceIdle'), wait(100), start('t1'), on('markPtyChunk')],
  [seeded, prompt, on('discardInterruptedTurnWork'), start('t1'), subStart('a'), on('discardInterruptedTurnWork'), wait(180_000), wait(400)],
  [init, on('markIdleAuthoritative'), prompt, on('markIdleAuthoritative'), stop, wait(400), on('forceIdle'), on('forceIdle', { keepBackgroundShells: false }), on('forceThinking', true), prompt, on('forceThinking', true), stop],
  // The session's computer cannot be reached.
  [['held', [S]], seeded, wait(180_000), wait(4_999), wait(1), ['held', []], wait(5_000)],
  [['held', [S]], init, start('t1'), wait(300_000), wait(5_000), start('t2'), ['held', []], wait(300_000), wait(400)],
  [init, prompt, ['held', [S]], wait(200_000), ['held', []], on('markThinkingSignal'), wait(5_000), wait(174_999), wait(1), wait(400)],
  // Somebody sets the clock, or it was wrong until the computer reached the network.
  ...[3_600_000, 170_000, -50_000, -3_600_000].flatMap((by): Step[][] => {
    const later = [wait(1), wait(5_000), wait(120_000), wait(300_000), wait(3_600_000), wait(400), on('getStatsSnapshot')];
    const first = wait(4_000_000);
    return [
      [first, seeded, wait(20_000), jump(by), ...later], [first, init, start('t1'), wait(20_000), jump(by), ...later], [first, init, prompt, subStart('a'), wait(20_000), jump(by), on('markPtyOutput'), ...later],
      [first, init, prompt, shell('bash_1'), stop, wait(20_000), jump(by), ...later], [first, init, prompt, shell('npm run watch'), stop, wait(10_000), jump(by), on('markBackgroundShellsAlive'), ...later],
      [first, init, prompt, stop, wait(100), jump(by), wait(299), ...later], [first, init, permission(), wait(20_000), jump(by), prompt, stop, ...later], [first, init, ['held', [S]], prompt, wait(200_000), jump(by), ['held', []], ...later],
    ];
  }),
  [init, ...repeat(60, (index) => [start(`t${index}`), end(`t${index}`)])],
  ...LIMITS.map(([steps, limit]) => [...steps, wait(limit - 1), wait(1), wait(399), wait(1)]),
];

const CALLBACKS = ['activity', 'reason', 'synthetic', 'ended', 'endedHeld', 'started', 'isHeld'];

/** What the owner can do in the middle of a callback. */
const INSIDE: Step[][] = [
  [on('deleteSession')], [init], [seeded], [on('forceIdle')], [on('forceThinking', true)], [prompt], [stop], [permission('Bash')], [send('interrupted')], [['dispose']],
  [on('restartIdleClock')], [on('deleteSession'), init, start('t7')], [shell('bash_7'), on('markThinkingSignal')], [on('markBackgroundShellEnded', 'bash_1')],
];

/** Goes through every callback once. */
const eventful: Step[] = [
  init, prompt, start('t1'), shell('bash_1', { toolId: 't1' }), stop, shellEnd('bash_1'), wait(400), start('t2', { tool: 'ExitPlanMode' }), permission('ExitPlanMode'),
  end('t2', { tool: 'ExitPlanMode' }), wait(180_000), wait(180_000), wait(400), prompt, stop, wait(400), on('forceIdle', { keepBackgroundShells: true }),
];
const reentrant = CALLBACKS.flatMap((call) => INSIDE.flatMap((inside) => [0, 4, 9].map((after) => [
  ...eventful.slice(0, after), ['during', call, inside] as Step, ...eventful.slice(after),
])));

const TOOLS = ['Bash', 'Bash', 'Read', 'Task', 'ExitPlanMode', ''];
const SHELLS = ['bash_1', 'bash_2', 'bash_3', 'npm run watch', FLAG, '', undefined];

function anyEvent(dice: Dice): SessionEvent {
  const roll = dice.below(100);
  const toolId = dice.pick(['t1', 't2', 't3', 't4', '', undefined]);
  const subagentId = dice.pick([undefined, undefined, undefined, 'a', 'b', 'ghost', '']);
  const tool = dice.pick(TOOLS);
  if (roll < 24) return event('tool_start', { tool, toolId, subagentId, detail: dice.pick([undefined, 'ls', FLAG]), launchesSubagent: tool === 'Task' ? dice.pick([true, undefined]) : undefined });
  if (roll < 42) return event('tool_end', { tool: dice.pick([tool, undefined]), toolId, subagentId });
  if (roll < 50) return event('idle', { detail: 'permission', tool: dice.pick([tool, undefined]), waitKind: dice.pick([undefined, 'approval', 'question']) });
  if (roll < 60) return event('idle', { detail: dice.pick([undefined, undefined, 'prompt', 'timeout', '']) });
  if (roll < 68) return event('prompt', { detail: dice.pick([undefined, 'pty-activity']) });
  if (roll < 74) return event('background_shell_start', { detail: dice.pick(SHELLS), toolId, subagentId, noActivityHold: dice.pick([undefined, undefined, true]) });
  if (roll < 79) return event('background_shell_end', { detail: dice.pick(SHELLS), subagentId });
  if (roll < 84) return event('subagent_start', { detail: 'Explore', subagentId });
  if (roll < 90) return event('subagent_stop', { detail: dice.pick(['Explore', 'Explore', undefined, '']), subagentId });
  return event(dice.pick(['interrupted', 'turn_failed', 'turn_retrying', 'turn_retrying', 'idle_hint', 'idle_hint', 'compact', 'plan_auto_approved', 'notification', 'something_new', 'worktree_create']), {
    detail: dice.pick([undefined, 'x']), toolId: dice.pick([undefined, toolId]),
  });
}

function anyStep(dice: Dice): Step {
  const sessionId = dice.pick([S, S, S, 'two']);
  const roll = dice.below(100);
  if (roll < 60) return ['processEvent', sessionId, anyEvent(dice)];
  if (roll < 76) return wait(dice.pick([1, 100, 399, 400, 401, 5_000, 30_000, 100_000, 180_000, 300_000]));
  if (roll < 78) return ['forceThinking', sessionId, dice.pick([true, false])];
  if (roll < 80) return ['forceIdle', sessionId, dice.pick([null, { keepBackgroundShells: true }])];
  if (roll < 83) return ['markThinkingSignal', sessionId];
  if (roll < 86) return ['markPtyOutput', sessionId];
  if (roll < 88) return ['markBackgroundShellsAlive', sessionId];
  if (roll < 90) return ['markBackgroundShellEnded', sessionId, dice.pick([null, 'bash_1', 'bash_2']), dice.pick([null, { source: 'transcript' }])];
  if (roll < 92) return ['markBackgroundShellsAsServices', sessionId, dice.pick([['bash_1'], ['bash_2', 'bash_3']])];
  if (roll < 94) return ['markPermissionRejected', sessionId, dice.pick(['t1', 't2', 't3'])];
  if (roll < 95) return ['held', dice.pick([[], [], [S]])];
  if (roll < 96) return ['restartIdleClock', sessionId];
  if (roll < 97) return ['discardInterruptedTurnWork', sessionId];
  if (roll < 98) return ['markIdleAuthoritative', sessionId];
  if (roll < 99) return ['during', dice.pick(CALLBACKS), [anyStep(dice)].filter(([method]) => method !== 'advance' && method !== 'during')];
  return dice.pick<Step>([['deleteSession', sessionId], ['initSession', sessionId, true], ['initSession', sessionId, false]]);
}

const OPTIONS: ActivityEngineOptions[] = [
  {}, {}, {}, { idleStabilityWindowMs: 0 },
  { bgShellEscapeHatchMs: 1000, bgShellOnlyGraceMs: 20, staleThinkingTimeoutMs: 700, staleAfterIdleHintMs: 300, staleAfterHeartbeatForcedMs: 60, idleStabilityWindowMs: 5 },
];

const noDelay: Step[][] = [
  [init, prompt, stop, shell('bash_1'), prompt, stop, shellEnd('bash_1'), on('adoptAnonymousBackgroundShells', 3), wait(30_000)],
  [init, start('t1'), wait(300_000), prompt, subStart('a'), wait(300_000), seeded, wait(180_000)],
];

export default {
  'activity-engine': {
    call: tell,
    inputs: [
      ...written.map((steps) => [{}, steps]),
      ...noDelay.map((steps) => [{ idleStabilityWindowMs: 0 }, steps]),
    ],
  },
  'activity-engine-called-back': { call: tell, inputs: reentrant.map((steps) => [{}, steps]) },
  'activity-engine-any-story': {
    call: tell,
    inputs: rolled(120, (dice) => [init, ...Array.from({ length: 70 }, () => anyStep(dice))]).map(([steps], index) => [OPTIONS[index % OPTIONS.length], steps]),
  },
};
