// Long lists of random steps over the whole session manager. A seed makes the same list every time.
import { START, randomOf, type Random } from './app';
import type { Agent, Answer, Step, Story } from './manager';
import { AT_HOST, HOST, stream } from './manager-stories';

type Fields = Record<string, unknown>;

const TASKS = ['00000001-0000-0000-0000-000000000000', '00000002-0000-0000-0000-000000000000', '00000003-0000-0000-0000-000000000000'];
const SESSIONS = ['session-1', 'session-2', 'session-3', 'session-4', 'terminal', 'shell', 'there'];
const RENDERERS = [1, 2];

const AGENTS: Agent[] = [
  { activity: 'hooks', reportsStart: true },
  { activity: 'hooks', reportsStart: true, graceful: true },
  { activity: 'hooks', reportsStart: true, pauseLoses: true, endKeys: '\x05', holding: 'Allow?' },
  { activity: 'hooks_and_pty', reportsStart: true, queues: true },
  { activity: 'hooks' },
  { activity: 'pty' },
  { activity: 'hooks', reportsStart: true, approves: 'ExitPlanMode', usage: { model: { id: 'm-2', displayName: 'M2' } } as never },
];

/** What a session is started with, by its name. */
function startOf(id: string, random: Random): Fields {
  const base: Fields = { id, taskId: random.pick(TASKS), agentName: 'claude', openingPrompt: random.pick(['command_line', 'typed', 'none']), agentSessionId: `agent-${id}`, mintedAgentSessionId: random.chance(0.7) };
  if (random.chance(0.3)) base.exitSequence = ['\x03', { delayMs: 50 }, '/exit\r'];
  if (random.chance(0.3)) Object.assign(base, { resuming: true, resumedBy: random.pick(['user', 'recovery']) });
  if (random.chance(0.15)) base.hiddenUntilAdopted = true;
  if (random.chance(0.15)) base.isolatedSwimlaneId = 'lane-1';
  if (random.chance(0.15)) base.permissionMode = 'plan';
  if (random.chance(0.1)) base.inputInAlternateScreen = true;
  if (random.chance(0.1)) base.columnExempt = true;
  if (id === 'terminal') return { ...base, transient: true, commandTerminalSlot: 'slot-1', taskId: 'terminal-1' };
  if (id === 'shell') return { id, bare: true, taskId: 'shell-1', shellFor: { kind: 'task', taskId: random.pick(TASKS) } };
  if (id === 'there') return { ...base, ...AT_HOST };
  return base;
}

const TOOLS = ['Bash', 'Read', 'ExitPlanMode', 'AskUserQuestion', 'Task'];

/** What an agent's hooks tell. */
function eventsOf(random: Random): Fields[] {
  const tool = { tool: random.pick(TOOLS), toolId: `t-${random.between(1, 4)}`, ...(random.chance(0.3) ? { detail: random.pick(['git push origin work', 'gh pr create', 'npm test']) } : {}) };
  return random.pick<Fields[]>([
    [{ type: 'session_start' }], [{ type: 'prompt' }], [{ type: 'prompt' }, { type: 'tool_start', ...tool }], [{ type: 'tool_start', ...tool }], [{ type: 'tool_end', ...tool }], [{ type: 'idle' }], [{ type: 'idle' }],
    [{ type: 'interrupted' }], [{ type: 'compact' }], [{ type: 'subagent_start', detail: 'helper' }], [{ type: 'subagent_stop', detail: 'helper' }], [{ type: 'notification', detail: 'waits' }], [{ type: 'session_end' }],
  ]);
}

function hostStep(id: string, random: Random): Step {
  const told = random.pick<Fields>([
    { type: 'outputSeen', chunks: 1 }, { type: 'outputSeen', chunks: 1 }, { type: 'agentOutput' }, { type: 'agentOutput' }, { type: 'firstOutput', inAltScreen: random.chance(0.5) }, { type: 'altScreen', inAltScreen: random.chance(0.5) },
    { type: 'pasteMode', bracketed: random.chance(0.5) }, { type: 'promptDraft', draft: random.pick(['fix it', null]) }, { type: 'userInput', at: START + random.between(0, 100_000) }, { type: 'ptyIdle' }, { type: 'ptyData' }, { type: 'tap', data: 'hi', endOffset: 2 },
    { type: 'agentSessionId', capturedId: random.pick(['agent-8', 'agent-9', '../up']) }, { type: 'programStatus', facts: { working: random.pick(['yes', 'no', 'no_records']), lastScreen: 'unknown' } },
  ]);
  return ['host', { ...told, sessionId: id }];
}

/** The agent is up: its line ran and its hooks spoke. */
const up = (id: string): Step => ['host', { type: 'outputSeen', sessionId: id, chunks: 1 }, { type: 'agentOutput', sessionId: id }, stream(id, [{ type: 'session_start' }])];

function callOf(id: string, random: Random): Step {
  const some = (): string[] => SESSIONS.filter(() => random.chance(0.3));
  const by = random.pick([{}, { suspendedBy: 'user' }, { suspendedBy: 'system' }]);
  const calls: Array<() => unknown[]> = [
    () => ['resize', id, random.between(1, 160), random.between(1, 60), ...(random.chance(0.3) ? [random.pick(['mobile', 'park'])] : [])],
    () => ['resize', id, random.pick([80, 100, 120]), random.pick([24, 30])],
    () => ['setFocusedSessions', some(), random.pick(RENDERERS)], () => ['setMountedSessions', some(), random.pick(RENDERERS)], () => ['clearFocusedSessionsFor', random.pick(RENDERERS)], () => ['detachRendererPort', random.pick(RENDERERS)],
    () => ['write', id, random.pick(['hello', '\r', '\x03', '\x1b[A']), random.pick(['user', 'system'])], () => ['writeRaw', id, 'raw'], () => ['drain', id], () => ['markUserInput', id, ...(random.chance(0.5) ? [{ messageSent: true }] : [])], () => ['markSystemSubmit', id],
    () => ['signalUserInterrupt', id], () => ['markIdleAuthoritative', id], () => ['setStartStalled', id, random.chance(0.5)], () => ['readPendingDraft', id], () => ['automatedKeysScreenBlocker', id], () => ['resetTerminal', id],
    () => ['awaitAgentReady', id, random.pick([10, 5_000])], () => ['awaitAltScreen', id, random.pick([10, 5_000])], () => ['awaitInputReady', id, random.pick([10, 5_000])], () => ['awaitAgentLaunched', id, random.pick([10, 5_000])],
    () => ['adoptSession', id], () => ['hasAgentLeft', id], () => ['mayRetryLaunch', id], () => ['launchOutputClass', id], () => ['parkFailedLaunch', id], () => ['noteAgentExitedAtStart', id], () => ['retireAgentlessSession', id],
    () => ['currentTurnAnchor', id], () => ['reannounceOpenTurn', id], () => ['transcriptReadLanded', id], () => ['transcriptReadDropped', id], () => ['parkRestingGridForMobileSubscriber', id], () => ['reconsiderRestingGridAfterMobileRelease', id],
    () => ['setMaxConcurrent', random.pick([1, 2, 5, null])], () => ['setIdleTimeout', random.pick([0, 1])], () => ['drainQueue'], () => ['rebuildQueuedCommand', id, { model: 'opus', effort: null }],
    () => ['suspend', id, by], () => ['suspend', id, by], () => ['kill', id], () => ['kill', id, { immediate: true }], () => ['killByTaskId', random.pick(TASKS)], () => ['awaitExit', id], () => ['remove', id], () => ['removeByTaskId', random.pick(TASKS), random.pick([{}, { keepShellPanes: true }])],
    () => ['endShellPane', 'shell'], () => ['endCommandTerminal', 'terminal', random.pick([{}, { respawn: true }, { immediate: true }])], () => ['setCommandTerminalLabel', 'terminal', 'notes'], () => ['setCommandTerminalBranch', 'terminal', 'work'], () => ['listShellPanes', { kind: 'task', taskId: random.pick(TASKS) }],
    () => ['getScrollback', id], () => ['getSerializedFrame', id], () => ['getOutputPeek', id], () => ['openHistoryView', id], () => ['closeHistoryView', id], () => ['announceSessionEnded', id], () => ['markStartBlocked', id, 'host-terminal-live'], () => ['retireRefusedStart', id], () => ['registerSuspendedPlaceholder', { taskId: random.pick(TASKS), projectId: 'project-1', cwd: '/project' }],
  ];
  return ['call', ...random.pick(calls)()] as Step;
}

const WAITS = [1, 50, 200, 500, 1_500, 3_000, 10_000, 60_000];

function stepsOf(random: Random, count: number): Step[] {
  const steps: Step[] = [['connect', 1], ['connect', 2], ['relay', { after: random.pick([0, 100]) }]];
  const spawn = (id: string): Step => ['spawn', startOf(id, random)];
  for (const id of SESSIONS) if (random.chance(0.5)) steps.push(spawn(id));
  while (steps.length < count) {
    const id = random.pick(SESSIONS);
    const kind = random.between(0, 100);
    if (kind < 12) steps.push(spawn(id));
    else if (kind < 20) steps.push(up(id));
    else if (kind < 34) steps.push(['host', stream(id, eventsOf(random))]);
    else if (kind < 46) steps.push(hostStep(id, random));
    else if (kind < 56) steps.push(['ends', id, random.pick([0, 0, 1, 137]), random.pick([null, null, 9])]);
    else if (kind < 70) steps.push(['wait', random.pick(WAITS)]);
    else if (kind < 71) steps.push(['down'], ['wait', random.pick(WAITS)], ['up', true]);
    else if (kind < 73) steps.push(['host', { type: 'remoteLink', hostId: HOST, state: random.pick(['reconnecting', 'connected', 'stopped']), detail: null }]);
    else if (kind < 75) steps.push(['phone', SESSIONS.filter(() => random.chance(0.2)), SESSIONS.filter(() => random.chance(0.3))]);
    else if (kind < 77) steps.push(['open', TASKS.filter(() => random.chance(0.5))]);
    else if (kind < 79) steps.push(['gate', TASKS.filter(() => random.chance(0.3))]);
    else if (kind < 81) steps.push(['trail', { anchor: { agentSessionId: `agent-${id}`, byteOffset: random.between(0, 90) }, pending: random.chance(0.3), reading: random.chance(0.3) }]);
    else steps.push(callOf(id, random));
    if (random.chance(0.2)) steps.push(['look', SESSIONS, TASKS]);
  }
  if (random.chance(0.3)) steps.push(['quit'], ['call', 'killAll', random.pick([{}, { allowGrace: true }])]);
  steps.push(['wait', 120_000], ['look', SESSIONS, TASKS]);
  return steps;
}

const FAILURES: Answer[] = [{ fails: 'timeout' }, { fails: 'exited' }, { value: { ok: false, error: { message: 'no such file', code: 'ENOENT' }, previousScrollback: '' } }];

/** Starts that take time or fail, on some lists. A pid is told to a host's terminal as well, and left out by the client. */
/** A real host answers from another process, one message at a time, so no start is answered at once. */
function answersOf(random: Random): Record<string, Answer[]> {
  const fails = random.chance(0.6) ? 0.15 : 0;
  const spawns = Array.from({ length: 12 }, (_, index): Answer => ({ ...(random.chance(fails) ? random.pick(FAILURES) : { value: { ok: true, pid: 5000 + index } }), after: random.pick([1, 1, 30, 400]) }));
  return { spawn: spawns, getSerializedFrame: [{ value: random.pick(['', 'Allow? yes no', 'done']), after: 5 }], getScrollback: [{ value: 'a screen', after: 5 }] };
}

export const listOf = (seed: number, count: number): Story => {
  const random = randomOf(seed);
  return { agent: random.pick(AGENTS), hostPid: random.chance(0.5) ? 77 : undefined, answers: answersOf(random), steps: stepsOf(random, count) };
};
