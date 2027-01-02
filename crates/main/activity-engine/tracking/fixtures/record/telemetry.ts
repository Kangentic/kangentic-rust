// What is known of the running sessions, over the original's own engine. A recording holds what each step
// answered, what the telemetry called back during it, and what the engine did (engine-trace.ts).
import { ActivitySnapshotWriter } from '../../../../../../src/main/activity-engine/engine';
import { SessionTelemetry } from '../../../../../../src/main/activity-engine/session-telemetry';
import type { AgentParser, SessionEvent, SessionUsage } from '../../../../../../src/shared/types';
import { traceEngine } from './engine-trace';
import { Dice, event, orderedUsage, rolled, usage, type Step } from './helpers';
import { settle, VirtualTime } from './virtual-time';

/** An agent's adapter, as far as the telemetry reads it. A missing part is `false` or `null`. */
interface ParserFacts {
  fromHook: boolean;
  follows: boolean;
  startHooks: boolean;
  confirms: boolean;
  kind: 'hooks' | 'pty' | 'hooks_and_pty' | null;
  idlePromptEnds: boolean;
}

/** What the owner of the telemetry answers. A story changes one with the step `set`. */
interface Facts {
  stopped?: string[];
  exempt?: string[];
  open?: string[];
  held?: string[];
  agentIds?: Record<string, string>;
  /** Whether a conversation moved to the background, or `fails` when nobody can tell. */
  moves?: boolean | 'fails';
  /** `null` is a terminal on a host, which 0.74.0 does not know. */
  roots?: Record<string, number | null>;
  processes?: Array<{ pid: number; ppid: number; comm: string }>;
  terminated?: string[];
  /** Sessions whose agent reports the end of each background shell. */
  reportsEnds?: string[];
  rejected?: string[];
  approves?: boolean;
  candidates?: string[];
  dumpFolder?: string;
  /** A step the owner takes in the middle of its next call of this name, once. */
  during?: { call: string; step: Step };
}

/** The hook's payload is the session's id in the one kind of hook, and a whole report in the other. */
const parserOf = (facts: ParserFacts): AgentParser => ({
  runtime: {
    ...(facts.kind ? { activity: { kind: facts.kind } } : {}),
    sessionId: {
      ...(facts.fromHook ? { fromHook: (context: string) => (context.startsWith('id ') ? context.slice(3) : context === '' ? 'agent-empty' : null) } : {}),
      followsSessionStartMoves: facts.follows,
    },
    statusFile: {
      ...(facts.startHooks ? { parseSessionStart: (context: string) => JSON.parse(context) } : {}),
      ...(facts.confirms ? { confirmsBackgroundMove: async () => true } : {}),
    },
    idlePromptEndsOpenTurn: facts.idlePromptEnds,
  },
}) as unknown as AgentParser;

const look = (telemetry: SessionTelemetry, sessionId: string, event: SessionEvent) => ({
  activity: telemetry.getSessionActivity(sessionId),
  reason: telemetry.getActivityReason(sessionId),
  workSerial: telemetry.getWorkSerial(sessionId),
  held: telemetry.isTurnHeldByBackgroundWork(sessionId),
  heldShells: telemetry.getHeldBackgroundShellIds(sessionId),
  openWork: telemetry.getOpenWork(sessionId),
  toolCalls: telemetry.getToolCallCount(sessionId),
  toolBreakdown: telemetry.getToolBreakdown(sessionId),
  compactions: telemetry.getCompactionCount(sessionId),
  effort: telemetry.getFirstReportedEffort(sessionId),
  transcriptPath: telemetry.getReportedTranscriptPath(sessionId),
  planMode: telemetry.reportedPlanMode(sessionId),
  leftPlanMode: telemetry.hadLeftPlanModeBy(sessionId, Date.now() - 1000),
  hasAgentId: telemetry.hasAgentSessionId(sessionId),
  readFromOutput: telemetry.isActivityReadFromOutput(sessionId),
  pendingPullRequest: telemetry.hasPendingPRCommand(sessionId),
  internal: telemetry.isInternalAgentEvent(sessionId, event),
  events: telemetry.getEventsForSession(sessionId).length,
  snapshot: telemetry.getActivityStatsSnapshot(sessionId),
  activities: telemetry.getActivityCache(),
  reasons: telemetry.getActivityReasonsCache(),
  idleTimeoutMinutes: telemetry.idleTimeoutMinutes,
  hasSweep: telemetry.hasAgentAbsenceSweep,
});

export async function run(watchesShells: boolean, steps: Step[]) {
  const time = new VirtualTime();
  const restore = time.install();
  const facts: Facts = {};
  let calls: unknown[] = [];
  const perform = ([method, ...given]: Step): unknown => {
    const values = structuredClone(given) as never[];
    switch (method) {
      case 'initSession': return telemetry.initSession(values[0], values[1] ? parserOf(values[1]) : undefined, values[2]);
      case 'ingestEvents': return telemetry.ingestEvents(values[0], values[1], values[2] === null ? undefined : { suppressesPtyTracker: values[2] });
      // The engine counts the terminal's output only in a development build.
      case 'printed': return void telemetry.activityEngine.getOrCreateState(values[0]).recentPtyChunks.push({ tsBucket: 0, count: 3 });
      case 'look': return look(telemetry, values[0], values[1]);
      case 'caches': return {
        events: telemetry.getEventsCache(),
        usage: Object.fromEntries(Object.entries(telemetry.getUsageCache()).map(([sessionId, held]) => [sessionId, orderedUsage(held)])),
      };
      default: return (telemetry as unknown as Record<string, (...values: unknown[]) => unknown>)[method](...values);
    }
  };
  /** Writes a call of the telemetry down, and lets the owner answer it with a step of its own. */
  const called = (name: string, ...values: unknown[]) => {
    calls.push(JSON.parse(JSON.stringify([name, ...values])));
    if (facts.during?.call !== name) return;
    const { step } = facts.during;
    facts.during = undefined;
    const answer = perform(step);
    calls.push(['during', JSON.parse(JSON.stringify(answer ?? null))]);
  };
  const note = (name: string) => (...values: unknown[]) => called(name, ...values);
  const has = (name: 'stopped' | 'exempt' | 'open' | 'held' | 'candidates') => (sessionId: string) => facts[name]?.includes(sessionId) ?? false;
  const isStopped = has('stopped');

  (ActivitySnapshotWriter.prototype as unknown as Record<string, unknown>).write = function (this: { dumpDir: string }, ...values: unknown[]) {
    called('snapshot', this.dumpDir, ...values);
  };
  const telemetry = new SessionTelemetry({
    onUsageChange: (sessionId, held) => called('usage', sessionId, orderedUsage(held)),
    onActivityChange: note('activity'),
    onReasonChange: note('reason'),
    onTurnEnded: note('turnEnded'),
    onTurnEndedHeld: note('turnEndedHeld'),
    onTurnStarted: note('turnStarted'),
    onEvent: note('event'),
    onIdleTimeout: note('idleTimeout'),
    onPlanExit: note('planExit'),
    onPRCandidate: note('pullRequest'),
    onBranchPushed: note('pushed'),
    onArtifactPublished: note('published'),
    onArtifactPublishedWithoutLink: note('publishedWithoutLink'),
    onAgentSessionId: (sessionId, agentSessionId, { source, conversationMoved = false, inferred = false }) => {
      facts.agentIds = { ...facts.agentIds, [sessionId]: agentSessionId };
      called('agentId', sessionId, agentSessionId, source, conversationMoved, inferred);
    },
    agentSessionIdOf: (sessionId) => facts.agentIds?.[sessionId] ?? null,
    onSessionStartTranscriptPath: note('transcriptPath'),
    confirmsBackgroundMove: (...values) => {
      called('confirmMove', ...values);
      return facts.moves === 'fails' ? Promise.reject(new Error('no answer')) : Promise.resolve(facts.moves === true);
    },
    requestSuspend: note('suspend'),
    isSessionRunning: (sessionId) => !isStopped(sessionId),
    isIdleTimeoutExempt: has('exempt'),
    isTaskOpen: has('open'),
    isActivityHeld: has('held'),
    ...(watchesShells ? { getSessionRootPid: (sessionId: string) => facts.roots?.[sessionId] } : {}),
    // A file's size is read from the disk, which a recording cannot do.
    resolveBackgroundShellOutputFile: () => null,
    reportTerminatedBackgroundShells: (_sessionId, shellIds) => shellIds.filter((shellId) => facts.terminated?.includes(shellId)),
    reportsBackgroundShellEnds: (sessionId: string) => facts.reportsEnds?.includes(sessionId) ?? false,
    reportRejectedPermissionTools: (sessionId, toolIds, sinceMs) => {
      called('rejected', sessionId, toolIds, sinceMs);
      return toolIds.filter((toolId) => facts.rejected?.includes(toolId));
    },
    approvesPlanAutomatically: () => facts.approves === true,
    mayApprovePlanTool: (_sessionId, tool) => tool.startsWith('mcp__'),
    isAgentAbsenceCandidate: has('candidates'),
    retireAgentlessSession: note('retire'),
  }, {
    processTreeProbe: {
      isAlive: (pid) => facts.processes?.some((info) => info.pid === pid) ?? false,
      listAllProcesses: async () => structuredClone(facts.processes ?? []),
      listDescendants: async () => [],
      dispose: () => {},
    },
    debugDumpDir: () => facts.dumpFolder,
  });
  const trace = traceEngine(telemetry.activityEngine);
  try {
    const answers: unknown[] = [];
    for (const step of steps) {
      calls = [];
      let answer: unknown = null;
      if (step[0] === 'advance') await time.advanceAsync(step[1] as number);
      else if (step[0] === 'jump') time.jump(step[1] as number);
      else if (step[0] === 'set') Object.assign(facts, { [step[1] as string]: structuredClone(step[2]) });
      else answer = perform(step);
      await settle();
      answers.push(JSON.parse(JSON.stringify([answer ?? null, calls])));
    }
    return { answers, trace };
  } finally {
    restore();
  }
}

const hookLine = (type: string, hookContext?: unknown) => JSON.stringify({ ts: 1, type, hookContext });
const sessionStart = (agentSessionId: string, fields: Record<string, unknown> = {}) => (
  hookLine('session_start', JSON.stringify({ agentSessionId, movesConversation: false, inBackgroundSession: false, ...fields }))
);

const TOOLS = ['Bash', 'Bash', 'Bash', 'Read', 'Task', 'ExitPlanMode', 'mcp__docs__search'];
const COMMANDS = ['ls', 'gh pr create --fill', 'git push origin feature/login', 'npm run dev # --kangentic-no-activity-hold', undefined];
const AGENT_IDS = ['agent-a', 'agent-b', 'agent-c', ''];
export const HOLD = 'background-work';

const statusUsage = (dice: Dice, outputTokens: number, now: number): SessionUsage => usage({
  contextWindow: {
    usedPercentage: 0, usedTokens: dice.pick([0, 100, 5000]), cacheTokens: 0, totalInputTokens: 10, totalOutputTokens: outputTokens,
    contextWindowSize: dice.pick([0, 0, 200_000]),
  },
  cost: { totalCostUsd: outputTokens / 7, totalDurationMs: now },
  model: { id: dice.pick(['claude-opus-4-8', 'claude-opus-4-8[1m]', 'claude-sonnet-4-6', '']), displayName: dice.pick(['Opus 4.8', '']), effort: dice.pick([undefined, 'high', 'low']) },
  sessionId: dice.pick([undefined, 'agent-a', 'agent-a', 'agent-a', 'agent-b', '']),
  firstCaptureSessionId: dice.pick([undefined, undefined, undefined, 'agent-c', '']),
  transcriptPath: dice.pick([undefined, '/home/dev/a.jsonl']),
  rateLimits: dice.chance(0.3) ? [{
    id: 'five_hour', label: 'Session (5h)', iconKind: 'session', usedPercentage: dice.pick([1, 40, 80]), resetsAt: dice.pick([18_000, 36_000]), agent: 'claude',
  }] : undefined,
});

/** One session after another does what an agent does: turns, tool calls, permission prompts, subagents and
 *  background shells, with the odd event that does not fit. */
class Story {
  readonly steps: Step[] = [];
  private now = 0;
  private serial = 0;
  private nextPid = 100;
  private readonly openTools: Record<string, Array<{ tool: string; toolId?: string }>> = {};
  private readonly shells: string[] = [];
  private readonly roots: Record<string, number> = {};
  private outputTokens = 10;
  private processes: Array<{ pid: number; ppid: number; comm: string }> = [];

  constructor(private readonly dice: Dice) {}

  advance(milliseconds: number): void {
    this.now += milliseconds;
    this.steps.push(['advance', milliseconds]);
  }

  open(sessionId: string): void {
    const { dice } = this;
    const [shell, agent] = [this.nextPid, this.nextPid + 1];
    this.nextPid += 2;
    this.processes.push({ pid: shell, ppid: 1, comm: 'pwsh' }, { pid: agent, ppid: shell, comm: 'claude' });
    this.roots[sessionId] = shell;
    this.openTools[sessionId] = [];
    this.steps.push(['set', 'processes', this.processes], ['set', 'roots', this.roots]);
    const parser: ParserFacts | null = dice.chance(0.9) ? {
      fromHook: dice.chance(0.5), follows: dice.chance(0.2), startHooks: dice.chance(0.7), confirms: dice.chance(0.7),
      kind: dice.pick(['hooks', 'pty', 'hooks_and_pty', null]), idlePromptEnds: dice.chance(0.6),
    } : null;
    this.steps.push(['initSession', sessionId, parser, dice.chance(0.4)]);
  }

  /** A session of a CLI nobody knows, whose terminal has no process. */
  openBare(sessionId: string): void {
    this.openTools[sessionId] = [];
    this.steps.push(['initSession', sessionId, null, false]);
  }

  private event(type: string, fields: Partial<SessionEvent> = {}): SessionEvent {
    return event(type, fields, this.now - this.dice.pick([0, 0, 0, 5]));
  }

  private toolStart(sessionId: string): SessionEvent {
    const { dice } = this;
    const tool = dice.pick(TOOLS);
    const toolId = dice.chance(0.85) ? `tool-${this.serial++}` : undefined;
    this.openTools[sessionId].push({ tool, toolId });
    return this.event('tool_start', {
      tool, detail: tool === 'Bash' ? dice.pick(COMMANDS) : undefined, toolId, planMode: dice.pick([undefined, undefined, true, false]),
      launchesSubagent: tool === 'Task' ? true : undefined,
    });
  }

  private toolEnd(sessionId: string): SessionEvent {
    const { dice } = this;
    const open = this.openTools[sessionId];
    const ended = open.splice(dice.below(open.length), 1)[0] ?? { tool: 'Read' };
    return this.event('tool_end', {
      ...ended, planMode: dice.pick([undefined, false]),
      ...(dice.chance(0.15) ? { urls: dice.pick([[], ['https://example.com/a']]), urlsTitle: dice.pick([undefined, 'A page']) } : {}),
      ...(dice.chance(0.1) ? { urlsMissing: true } : {}),
      costUsd: dice.pick([undefined, 0.25]),
    });
  }

  private shellStart(sessionId: string): SessionEvent[] {
    const { dice } = this;
    const named = dice.chance(0.75);
    const shellId = dice.chance(0.25) ? HOLD : `shell-${this.serial++}`;
    if (named && shellId !== HOLD) this.shells.push(shellId);
    if (sessionId in this.roots && dice.chance(0.7)) {
      this.processes.push({ pid: this.nextPid++, ppid: this.roots[sessionId] + 1, comm: 'bash' });
      this.steps.push(['set', 'processes', this.processes]);
    }
    const moved = dice.chance(0.4) ? this.openTools[sessionId].pop() : undefined;
    return [this.event('background_shell_start', {
      tool: 'Bash', detail: named ? shellId : 'npm run watch', toolId: moved?.toolId, noActivityHold: dice.pick([undefined, undefined, true]),
      expiresAfterMs: dice.pick([undefined, undefined, 2000]),
    })];
  }

  private events(sessionId: string): SessionEvent[] {
    const { dice } = this;
    const waiting = this.openTools[sessionId].at(-1);
    const roll = dice.below(100);
    if (roll < 12) return [this.event('prompt', { detail: dice.pick([undefined, 'pty-activity']) })];
    if (roll < 34) return [this.toolStart(sessionId)];
    if (roll < 52) return [this.toolEnd(sessionId)];
    if (roll < 60) return [this.event('idle', { tool: waiting?.tool, detail: 'permission', waitKind: dice.pick([undefined, 'approval', 'question']) })];
    if (roll < 68) return [this.event('idle', { detail: dice.pick([undefined, 'prompt']) })];
    if (roll < 78) return this.shellStart(sessionId);
    if (roll < 83) return [this.event('background_shell_end', { detail: dice.pick([undefined, HOLD, HOLD, ...this.shells.slice(-2)]) })];
    if (roll < 87) return [this.event(dice.pick(['subagent_start', 'subagent_stop']), { detail: dice.pick(['Explore', '']), subagentId: dice.pick(['sub-1', 'sub-2', undefined]) })];
    if (roll < 90) return [this.event('tool_start', { tool: 'Read', toolId: `tool-${this.serial++}`, subagentId: dice.pick(['sub-1', 'internal']) })];
    if (roll < 92) return [this.event('compact')];
    if (roll < 95) return [this.event(dice.pick(['interrupted', 'turn_failed', 'turn_retrying', 'idle_hint']))];
    if (roll < 97) return [this.event('plan_approval_sent'), this.event('tool_approval_sent', { tool: 'mcp__docs__search' })];
    return [this.event(dice.pick(['session_start', 'session_end', 'notification', 'plan_auto_approved', 'something_new']))];
  }

  /** A step the owner can take in the middle of a call. */
  private anyStep(sessionId: string): Step {
    const { dice } = this;
    const roll = dice.below(100);
    if (roll < 40) return ['ingestEvents', sessionId, Array.from({ length: 1 + dice.below(3) }, () => this.events(sessionId)).flat(), dice.pick([null, null, true, false])];
    if (roll < 55) {
      this.outputTokens += dice.pick([0, 5]);
      return ['processStatusUpdate', sessionId, statusUsage(dice, this.outputTokens, this.now)];
    }
    if (roll < 60) return ['notifyPtyData', sessionId];
    if (roll < 63) return ['notifyPtyIdle', sessionId];
    if (roll < 64) return ['notifyHookLines', sessionId];
    if (roll < 67) return ['notifyUserInterrupt', sessionId];
    if (roll < 69) return ['forceActivity', sessionId, dice.pick(['thinking', 'idle'])];
    if (roll < 71) return ['setSessionUsage', sessionId, dice.pick([{ contextWindow: { usedTokens: 900 } }, { model: { id: 'gpt-5', displayName: 'GPT-5' } }, { transcriptPath: '/home/dev/b.jsonl' }])];
    if (roll < 72) return ['hydrateKnownWindows', [{ modelId: 'claude-opus-4-8', contextWindowSize: 200_000 }, { modelId: 'gpt-5', contextWindowSize: 400_000 }]];
    if (roll < 73) return ['setEarlierToolCallCount', sessionId, dice.pick([0, 3, 8])];
    if (roll < 74) return ['restoreRunTotals', sessionId, [{ toolName: 'Bash', callCount: 2, totalDurationMs: 50, interruptedCount: 0 }], dice.below(2)];
    if (roll < 75) return ['seedModelIfUnreported', sessionId, { id: 'claude-haiku-5', displayName: 'Haiku 5' }];
    if (roll < 76) return ['seedOccupancyIfUnknown', sessionId, dice.pick([0, 12.5])];
    if (roll < 78) return ['markBackgroundShellsAsServices', sessionId, [...this.shells.slice(-1), 'shell-later']];
    if (roll < 79) return ['markIdleAuthoritative', sessionId];
    if (roll < 81) return ['restartIdleClock', sessionId];
    if (roll < 83) return ['noteLinkRestored', ['one', 'missing', 'two']];
    if (roll < 86) return ['noteSessionStartHooks', sessionId, [dice.pick(['{', hookLine('tool_start')]), sessionStart(dice.pick(AGENT_IDS), {
      movesConversation: dice.chance(0.8), inBackgroundSession: dice.chance(0.5), transcriptPath: dice.pick([undefined, '', '/home/dev/c.jsonl']),
    })]];
    if (roll < 88) return ['captureHookSessionIds', sessionId, ['[]', hookLine('prompt'), hookLine('session_start', dice.pick(['', 'id ', 'id agent-b', 'id agent-c'])), hookLine('x', 'id agent-a')]];
    if (roll < 89) return ['notifyAgentSessionId', sessionId, dice.pick(['agent-a', 'agent-b']), dice.pick(['output', 'scrollback', 'filesystem'])];
    if (roll < 90) return ['notifyInferredAgentSessionId', sessionId, 'agent-c'];
    if (roll < 92) return ['takePendingPushedBranch', sessionId];
    if (roll < 93) return ['clearPendingPRCommand', sessionId];
    if (roll < 94) return ['suppressPty', sessionId];
    if (roll < 95) return ['emitSessionEnd', sessionId];
    if (roll < 96) return ['clearSessionTracking', sessionId];
    if (roll < 97) return ['removeSession', sessionId];
    if (roll < 98) return ['requestAgentAbsenceCheck', sessionId];
    if (roll < 99) return ['cancelAgentAbsenceCheck', sessionId];
    return ['setIdleTimeout', dice.pick([0, 1, 1.5])];
  }

  next(sessionId: string, otherId: string): void {
    const { dice, steps } = this;
    const roll = dice.below(100);
    if (roll < 28) this.advance(dice.pick([1, 100, 500, 1500, 2000, 3000, 5000, 10_000]));
    else if (roll < 31) this.advance(dice.pick([31_000, 62_000, 185_000, 310_000]));
    else if (roll < 36) steps.push(['look', sessionId, this.event('tool_start', { subagentId: dice.pick(['sub-1', 'internal', undefined]) })]);
    else if (roll < 48) this.change(sessionId);
    else if (roll < 53) {
      const call = dice.pick(['usage', 'activity', 'activity', 'reason', 'turnEnded', 'turnStarted', 'event', 'event', 'suspend', 'agentId', 'planExit', 'rejected', 'snapshot']);
      steps.push(['set', 'during', { call, step: this.anyStep(dice.pick([sessionId, otherId])) }]);
    } else steps.push(this.anyStep(sessionId));
  }

  /** Changes one fact. */
  private change(sessionId: string): void {
    const { dice, steps } = this;
    const some = () => dice.pick([[], [], [sessionId]]);
    const roll = dice.below(12);
    if (roll < 4) steps.push(['set', ['stopped', 'exempt', 'open', 'held'][roll], some()]);
    else if (roll === 4) steps.push(['set', 'candidates', dice.pick([[], [sessionId]])]);
    else if (roll === 5) steps.push(['set', 'moves', dice.pick([true, false, 'fails'])]);
    else if (roll === 6) steps.push(['set', 'approves', dice.chance(0.7)]);
    else if (roll === 7) steps.push(['set', 'rejected', this.openTools[sessionId].flatMap(({ toolId }) => toolId ?? [])]);
    else if (roll === 8) steps.push(['set', 'terminated', this.shells.slice(-2)]);
    else if (roll === 9) steps.push(['set', 'dumpFolder', dice.pick([undefined, undefined, '', '/debug/a', '/debug/b'])]);
    else if (roll === 10) steps.push(['set', 'agentIds', dice.pick([{}, { [sessionId]: 'agent-c' }])]);
    else {
      // A shell ends, or now and then the agent or the terminal itself.
      const root = this.roots[sessionId];
      const ends = dice.pick(['bash', 'bash', 'bash', 'claude', 'pwsh']);
      this.processes = this.processes.filter((info) => info.comm !== ends || (ends === 'pwsh' ? info.pid !== root : info.ppid !== root && info.ppid !== root + 1));
      steps.push(['set', 'processes', this.processes]);
    }
  }
}

const story = (dice: Dice): Step[] => {
  const told = new Story(dice);
  // An idle that began at the moment 0 has no start, as far as the original can tell.
  if (dice.chance(0.8)) told.advance(1000);
  told.open('one');
  if (dice.chance(0.7)) told.open('two');
  else told.openBare('two');
  if (dice.chance(0.6)) told.steps.push(['setIdleTimeout', dice.pick([1, 2])]);
  for (let step = 0; step < 90; step += 1) {
    const [sessionId, otherId] = dice.chance(0.75) ? ['one', 'two'] : ['two', 'one'];
    told.next(sessionId, otherId);
    if (dice.chance(0.01)) told.open(sessionId);
  }
  const { steps } = told;
  steps.push(['look', 'one', event('prompt')], ['look', 'two', event('prompt')], ['caches'], ['dispose'], ['advance', 400_000], ['caches']);
  return steps;
};

export const STORIES = rolled(40, story).map(([steps], index): [boolean, Step[]] => [index % 10 !== 0, steps]);

export const PARSER: ParserFacts = { fromHook: false, follows: false, startHooks: true, confirms: true, kind: 'hooks', idlePromptEnds: true };
export const LOOK = ['look', 'one', event('prompt')] as Step;
const fiveHours = (usedPercentage: number, resetsAt: number) => (
  { id: 'five_hour', label: 'Session (5h)', iconKind: 'session' as const, usedPercentage, resetsAt, agent: 'claude' }
);
export const PROCESSES = [
  { pid: 100, ppid: 1, comm: 'pwsh' }, { pid: 101, ppid: 100, comm: 'claude' }, { pid: 102, ppid: 101, comm: 'bash' }, { pid: 103, ppid: 101, comm: 'bash' },
  { pid: 104, ppid: 101, comm: 'bash' },
];
const many = (count: number, detail: string) => Array.from({ length: count }, (_, index) => event('notification', { detail: `${detail} ${index}` }, index));

/** A conversation that goes on in the background, checked until the answer is there or the time is over. */
const backgroundMove = (answers: Step[]): Step[] => [
  ['advance', 1000], ['initSession', 'one', PARSER, true],
  ['processStatusUpdate', 'one', usage({ sessionId: 'agent-a' })],
  ['set', 'moves', false],
  ['noteSessionStartHooks', 'one', [sessionStart('agent-b', { movesConversation: true, inBackgroundSession: true, transcriptPath: '/home/dev/b.jsonl' })]],
  // Held, because no hook has said yet that the conversation moved.
  ['processStatusUpdate', 'one', usage({ sessionId: 'agent-b', transcriptPath: '/home/dev/b.jsonl' })],
  ['advance', 1499], ['advance', 1], ...answers, ['advance', 2500], ['advance', 6000], ['advance', 20_000], ['advance', 60_000], LOOK, ['caches'],
];

/** What 0.74.0 does in them, and in the rolled stories, is no longer compared: `newer/record.ts` has them. */
export const NEWER_SCENES: Step[][] = [
  // Idle since the moment 0, which counts as no moment.
  [
    ['initSession', 'one', PARSER, false], ['restartIdleClock', 'one'], ['processStatusUpdate', 'one', usage({ sessionId: 'agent-a' })], ['advance', 5000],
    ['processStatusUpdate', 'one', usage({ sessionId: 'agent-a', contextWindow: { ...usage().contextWindow, totalOutputTokens: 20 } })], LOOK,
    ['noteLinkRestored', ['one']], ['setIdleTimeout', 1], ['advance', 180_000],
  ],
  // The link to a session's computer is back in the middle of a turn, and the silence before it does not count.
  [
    ['advance', 1000], ['initSession', 'one', PARSER, true], ['ingestEvents', 'one', [event('prompt', {}, 1000)], null], ['set', 'held', ['one']], ['advance', 200_000], LOOK,
    ['set', 'held', []], ['noteLinkRestored', ['one']], ['advance', 5000], LOOK, ['advance', 174_000], LOOK, ['advance', 6000], LOOK,
  ],
  // The terminal ends with a shell under way, which only the ledger still knows. A mark leaves it there.
  [
    ['advance', 1000], ['set', 'roots', { one: 100 }], ['set', 'processes', [{ pid: 100, ppid: 1, comm: 'pwsh' }]], ['initSession', 'one', PARSER, true],
    ['ingestEvents', 'one', [event('background_shell_start', { detail: 'shell-1' }, 1000)], null], ['set', 'processes', []], ['advance', 10_000], LOOK,
    ['markBackgroundShellsAsServices', 'one', ['shell-1']], LOOK,
  ],
];

const SCENES: Step[][] = [
  backgroundMove([]),
  backgroundMove([['set', 'moves', true]]),
  backgroundMove([['set', 'moves', 'fails']]),
  backgroundMove([['removeSession', 'one']]),
  backgroundMove([['set', 'moves', true], ['noteSessionStartHooks', 'one', [sessionStart('agent-c', { movesConversation: true })]], ['processStatusUpdate', 'one', usage({ sessionId: 'agent-c' })]]),
  // The log keeps the last 500 events, and only a batch of the agent's own cuts it.
  [
    ['initSession', 'one', PARSER, false], ['ingestEvents', 'one', many(498, 'first'), null],
    ['forceActivity', 'one', 'thinking'], ['forceActivity', 'one', 'idle'], ['forceActivity', 'one', 'thinking'], LOOK,
    ['ingestEvents', 'one', many(3, 'second'), null], LOOK, ['caches'],
  ],
  // A batch that comes in the middle of another cuts the log the outer one still writes to.
  [
    ['initSession', 'one', PARSER, false], ['ingestEvents', 'one', many(499, 'first'), null],
    ['set', 'during', { call: 'event', step: ['ingestEvents', 'one', many(4, 'inner'), null] }],
    ['ingestEvents', 'one', many(3, 'outer'), null], ['caches'],
    ['set', 'during', { call: 'event', step: ['removeSession', 'one'] }],
    ['ingestEvents', 'one', many(3, 'removed'), null], ['caches'],
  ],
  // The pause of one session removes the next, and the sweep passes over it.
  [
    ['advance', 1000], ['initSession', 'one', PARSER, false], ['initSession', 'two', PARSER, false], ['initSession', 'three', PARSER, false], ['setIdleTimeout', 1],
    ['set', 'open', ['three']], ['advance', 60_000],
    ['set', 'during', { call: 'suspend', step: ['removeSession', 'two'] }], ['advance', 60_000], ['set', 'open', []], ['set', 'exempt', ['one']],
    ['advance', 60_000], ['advance', 60_000], ['advance', 60_000], ['setIdleTimeout', 0], ['advance', 120_000], LOOK,
  ],
  // The pause of one session starts another, whose task the user looks at. The same sweep sees that.
  [
    ['advance', 1000], ['initSession', 'one', PARSER, false], ['setIdleTimeout', 1], ['set', 'open', ['two']],
    ['set', 'during', { call: 'suspend', step: ['initSession', 'two', PARSER, false] }], ['advance', 60_000], ['advance', 60_000],
    ['set', 'open', []], ['set', 'exempt', ['one']], ['advance', 60_000], ['advance', 60_000], ['advance', 60_000], ['advance', 60_000],
  ],
  // Work with a time limit of its own, whose end nobody reports.
  [
    ['advance', 1000], ['set', 'roots', { one: 100 }], ['set', 'processes', [{ pid: 100, ppid: 1, comm: 'pwsh' }, { pid: 101, ppid: 100, comm: 'claude' }]],
    ['initSession', 'one', PARSER, false],
    ['ingestEvents', 'one', [event('prompt', {}, 1000), event('background_shell_start', { detail: HOLD, expiresAfterMs: 5000 }, 1000), event('idle', {}, 1000)], null],
    LOOK, ['advance', 60_000], LOOK, ['advance', 10_000], LOOK,
    ['ingestEvents', 'one', [event('background_shell_end', { detail: HOLD }, 71_000)], null], ['caches'],
  ],
  // The agent has ended, and its terminal has not.
  [
    ['advance', 1000], ['set', 'roots', { one: 100 }], ['set', 'processes', [{ pid: 100, ppid: 1, comm: 'pwsh' }]], ['set', 'candidates', ['one']],
    ['initSession', 'one', PARSER, false], ['requestAgentAbsenceCheck', 'one'], ['advance', 60_000], ['advance', 60_000], ['advance', 60_000], LOOK,
  ],
  // Its terminal has ended too, with a shell still tracked.
  [
    ['advance', 1000], ['set', 'roots', { one: 100 }], ['set', 'processes', [{ pid: 100, ppid: 1, comm: 'pwsh' }, { pid: 101, ppid: 100, comm: 'claude' }, { pid: 102, ppid: 101, comm: 'bash' }]],
    ['initSession', 'one', PARSER, false],
    ['ingestEvents', 'one', [event('prompt', {}, 1000), event('background_shell_start', { detail: 'shell-1' }, 1000), event('background_shell_start', { detail: 'npm run watch' }, 1000)], null],
    ['advance', 30_000], ['set', 'terminated', ['shell-1']], ['advance', 30_000], LOOK, ['set', 'processes', []], ['advance', 60_000], LOOK,
  ],
  // An agent whose hook alone says that the conversation goes on under another id.
  [
    ['advance', 1000], ['initSession', 'one', { ...PARSER, follows: true, fromHook: true }, true],
    ['captureHookSessionIds', 'one', [hookLine('session_start', 'id agent-a')]],
    ['noteSessionStartHooks', 'one', [sessionStart('agent-a', { movesConversation: true }), sessionStart('agent-b', { movesConversation: true, transcriptPath: '/home/dev/b.jsonl' })]],
    ['processStatusUpdate', 'one', usage({ sessionId: 'agent-b' })], LOOK, ['caches'],
  ],
  // A plan's report is held, and the session ends or is no longer followed before it goes on.
  ...['emitSessionEnd', 'clearSessionTracking'].map((method): Step[] => [
    ['advance', 1000], ['set', 'approves', true], ['initSession', 'one', PARSER, true],
    ['ingestEvents', 'one', [event('tool_start', { tool: 'ExitPlanMode', toolId: 'tool-1' }, 1000), event('idle', { tool: 'ExitPlanMode', detail: 'permission' }, 1000)], null],
    [method, 'one'], [method, 'one'], ['advance', 3000], ['caches'],
  ]),
  // A removed session leaves nothing behind for the next one of its id.
  [
    ['advance', 1000], ['initSession', 'one', PARSER, true], ['processStatusUpdate', 'one', usage({ sessionId: 'agent-a' })],
    ['processStatusUpdate', 'one', usage({ sessionId: 'agent-b' })],
    ['ingestEvents', 'one', [event('tool_start', { tool: 'Bash', detail: 'git push origin feature/login' }, 1000), event('tool_start', { tool: 'Bash', detail: 'gh pr create --fill' }, 1000)], null], LOOK,
    ['removeSession', 'one'], ['initSession', 'one', PARSER, true], LOOK, ['takePendingPushedBranch', 'one'], ['processStatusUpdate', 'one', usage({ sessionId: 'agent-a' })],
    ['noteSessionStartHooks', 'one', [sessionStart('agent-b', { movesConversation: true })]], ['caches'],
  ],
  // The user looked at the task of an earlier session with this id.
  [
    ['advance', 1000], ['initSession', 'one', PARSER, false], ['setIdleTimeout', 2], ['set', 'open', ['one']], ['advance', 60_000],
    ['clearSessionTracking', 'one'], ['initSession', 'one', PARSER, false], ['set', 'open', []], ['advance', 180_000], ['advance', 60_000],
  ],
  // The user sets the clock while a session waits to be paused for its silence.
  ...[3_600_000, 90_000, -90_000, -3_600_000].map((by): Step[] => [
    ['advance', 4_000_000], ['initSession', 'one', PARSER, false], ['initSession', 'two', PARSER, true], ['setIdleTimeout', 3], ['advance', 60_000], ['jump', by],
    ...[1, 2, 3, 4].flatMap((): Step[] => [['advance', 60_000], LOOK]), ['restartIdleClock', 'one'], ['advance', 240_000], LOOK, ['advance', 4_000_000], LOOK,
  ]),
  // Tokens show that an idle agent works, but not in its first second, and not while a hint says it rests.
  [
    ['advance', 1000], ['initSession', 'one', PARSER, false], ['restartIdleClock', 'one'], ['processStatusUpdate', 'one', usage({ sessionId: 'agent-a' })], ['advance', 500],
    ['processStatusUpdate', 'one', usage({ sessionId: 'agent-a', contextWindow: { ...usage().contextWindow, totalOutputTokens: 20 } })], LOOK, ['advance', 1500],
    ['processStatusUpdate', 'one', usage({ sessionId: 'agent-a', contextWindow: { ...usage().contextWindow, totalOutputTokens: 30 } })], LOOK,
    ['ingestEvents', 'one', [event('prompt', {}, 3000), event('idle_hint', {}, 3000)], null],
    ['processStatusUpdate', 'one', usage({ sessionId: 'agent-a', contextWindow: { ...usage().contextWindow, totalOutputTokens: 40, usedTokens: 100, contextWindowSize: 200_000 } })], LOOK,
    ['seedOccupancyIfUnknown', 'one', 12.5], ['setEarlierToolCallCount', 'one', 3], ['setEarlierToolCallCount', 'one', 3], ['caches'],
  ],
  // The one hold for all of an agent's work: a process that started under it leaves, and the hold stays.
  [
    ['advance', 1000], ['set', 'roots', { one: 100 }], ['set', 'processes', PROCESSES.slice(0, 2)], ['initSession', 'one', PARSER, true],
    ['ingestEvents', 'one', [event('prompt', {}, 1000), event('background_shell_start', { detail: HOLD, expiresAfterMs: 1_800_000 }, 1000), event('idle', {}, 1000)], null],
    ['advance', 2000], ['set', 'processes', PROCESSES.slice(0, 3)], ['advance', 4000], LOOK,
    ['set', 'processes', PROCESSES.slice(0, 2)], ['advance', 2000], LOOK, ['advance', 10_000], LOOK,
  ],
  // One session learns that a usage window began again, and the other's report is out of date.
  [
    ['initSession', 'one', PARSER, true], ['initSession', 'two', PARSER, true], ['processStatusUpdate', 'one', usage({ rateLimits: [fiveHours(80, 18_000)] })],
    ['setSessionUsage', 'two', { rateLimits: [fiveHours(1, 18_000)] }], ['caches'],
  ],
  // An agent whose clock is far behind the app's: leaving plan mode is dated by the app's clock.
  [
    ['advance', 100_000], ['initSession', 'one', PARSER, true],
    ['ingestEvents', 'one', [event('prompt', { planMode: true }, 1000), event('tool_start', { tool: 'Read', toolId: 'tool-1', planMode: false }, 1000)], null],
    LOOK, ['advance', 2000], LOOK,
  ],
  // Exactly one event too many.
  [['initSession', 'one', PARSER, false], ['ingestEvents', 'one', many(501, 'first'), null], ['caches']],
  // Esc during a tool: no hook says that the turn ended, and the idle prompt alone ends it.
  [
    ['advance', 1000], ['initSession', 'one', PARSER, true], ['suppressPty', 'one'],
    ['ingestEvents', 'one', [event('prompt', {}, 1000), event('tool_start', { tool: 'Bash', detail: 'ls', toolId: 'tool-1' }, 1000)], null], LOOK,
    ['notifyPtyIdle', 'one'], ['advance', 5000], LOOK,
  ],
  // After Ctrl+C, a prompt the app made up from the output is no new prompt of the user.
  [
    ['advance', 1000], ['initSession', 'one', PARSER, true],
    ['ingestEvents', 'one', [event('prompt', {}, 1000), event('tool_start', { tool: 'Bash', detail: 'ls', toolId: 'tool-1' }, 1000)], null], ['notifyUserInterrupt', 'one'],
    ['advance', 100], ['ingestEvents', 'one', [event('prompt', { detail: 'pty-activity' }, 1100)], null], LOOK, ['advance', 5000], LOOK,
  ],
  // An idle prompt on the screen ends the turn, unless a hook writes something first.
  [
    ['advance', 1000], ['initSession', 'one', PARSER, true], ['suppressPty', 'one'], ['ingestEvents', 'one', [event('prompt', {}, 1000)], null],
    ['notifyPtyIdle', 'one'], ['advance', 1000], ['notifyHookLines', 'one'], ['advance', 5000], LOOK, ['notifyPtyIdle', 'one'], ['advance', 5000], LOOK,
  ],
  // A tool call that runs moves to the background, and its process is known from then on.
  [
    ['advance', 1000], ['set', 'roots', { one: 100 }], ['set', 'processes', PROCESSES.slice(0, 2)], ['initSession', 'one', PARSER, true],
    ['ingestEvents', 'one', [event('prompt', {}, 1000), event('background_shell_start', { detail: 'shell-1' }, 1000)], null], ['advance', 2000],
    ['set', 'processes', PROCESSES.slice(0, 3)], ['advance', 4000],
    ['ingestEvents', 'one', [event('tool_start', { tool: 'Bash', detail: 'npm test', toolId: 'tool-2' }, 7000)], null], ['set', 'processes', PROCESSES.slice(0, 4)], ['advance', 10_000],
    ['ingestEvents', 'one', [event('background_shell_start', { detail: 'shell-2', toolId: 'tool-2' }, 17_000)], null], ['set', 'processes', PROCESSES], ['advance', 4000], LOOK,
    ['set', 'processes', PROCESSES.filter(({ pid }) => pid !== 103)], ['advance', 2000], LOOK, ['advance', 10_000], LOOK,
  ],
  // The conversation moved on to a third id before the check of the second one answered.
  [
    ['advance', 1000], ['initSession', 'one', PARSER, true], ['processStatusUpdate', 'one', usage({ sessionId: 'agent-a' })], ['processStatusUpdate', 'one', usage({ sessionId: 'agent-c' })],
    ['set', 'moves', true],
    ['noteSessionStartHooks', 'one', [sessionStart('agent-b', { movesConversation: true, inBackgroundSession: true }), sessionStart('agent-c', { movesConversation: true })]],
    ['processStatusUpdate', 'one', usage({ sessionId: 'agent-b' })], LOOK, ['caches'],
  ],
  // A hook with no payload, and one with an empty id.
  [
    ['initSession', 'one', { ...PARSER, fromHook: true }, true],
    ['captureHookSessionIds', 'one', [hookLine('session_start', '')]], ['captureHookSessionIds', 'one', [hookLine('session_start', 'id ')]], LOOK,
    ['captureHookSessionIds', 'one', [hookLine('session_start', 'id agent-a')]],
  ],
  // A debug snapshot leaves out the count of the terminal's output.
  [['set', 'dumpFolder', '/debug/a'], ['initSession', 'one', PARSER, false], ['printed', 'one'], ['ingestEvents', 'one', [event('prompt')], null], LOOK],
  // The user refuses a tool call, and only the transcript says so.
  [
    ['advance', 1000], ['initSession', 'one', PARSER, true],
    ['ingestEvents', 'one', [event('tool_start', { tool: 'Bash', detail: 'ls', toolId: 'tool-1' }, 1000), event('idle', { tool: 'Bash', detail: 'permission', waitKind: 'approval' }, 1000)], null],
    ['advance', 4000], ['set', 'rejected', ['tool-1']], LOOK, ['advance', 2000], LOOK, ['advance', 4000],
  ],
];

export default {
  'session-telemetry': {
    call: run,
    inputs: SCENES.map((steps): [boolean, Step[]] => [true, steps]),
  },
};
