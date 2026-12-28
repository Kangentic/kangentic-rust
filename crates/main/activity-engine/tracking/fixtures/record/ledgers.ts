// What each session has under way, its usage windows, and its usage.
import { OpenWorkLedger } from '../../../../../../src/main/activity-engine/open-work-ledger';
import { RateLimitLedger, withRateLimitAgent } from '../../../../../../src/main/activity-engine/rate-limit-ledger';
import { isReplayableEvent } from '../../../../../../src/main/activity-engine/tool-breakdown-replay';
import { UsageAccumulator } from '../../../../../../src/main/activity-engine/usage-accumulator';
import type { PerToolStat, RateLimitWindow, SessionEvent, SessionUsage } from '../../../../../../src/shared/types';
import { drive, event, orderedUsage, orderedWindow, rolled, steps, type Dice, type Step } from './helpers';

const SESSIONS = ['one', 'one', 'two', 'three'];
const TOOLS = ['Bash', 'Read', 'mcp__docs__search', '', undefined];
const SHELLS = ['b1a2b3c4', 'bash_1', 'b9z8y7x6', 'npm run dev', '', undefined];

const WORK_TYPES = [
  'tool_start', 'tool_start', 'tool_start', 'tool_end', 'tool_end', 'background_shell_start', 'background_shell_start',
  'background_shell_end', 'subagent_start', 'subagent_start', 'subagent_stop', 'idle', 'idle', 'interrupted', 'turn_failed',
  'session_end', 'prompt', 'something_new',
];

const workEvent = (dice: Dice, index: number): SessionEvent => {
  const type = dice.pick(WORK_TYPES);
  const details = type === 'idle' ? ['permission', 'prompt', undefined] : SHELLS;
  return event(type, {
    tool: dice.pick(TOOLS),
    toolId: dice.pick(['t1', 't2', '', undefined]),
    detail: dice.pick(details),
    subagentId: dice.pick(type === 'idle' ? [undefined, undefined, undefined, 's1'] : ['s1', 's2', 's3', '', undefined]),
  }, index * 10_000);
};

const workStep = (dice: Dice, index: number): Step => {
  const sessionId = dice.pick(SESSIONS);
  const shell = () => dice.pick(['b1a2b3c4', 'bash_1', 'b9z8y7x6']);
  const roll = dice.below(100);
  if (roll < 60) return ['observe', sessionId, workEvent(dice, index)];
  if (roll < 80) return ['noteHoldingShell', sessionId, shell(), index * 10_000, dice.pick([undefined, undefined, 0, -5, 15_000, 40_000, 90_000])];
  if (roll < 84) return ['closeShells', sessionId, [shell(), shell()]];
  if (roll < 90) return ['expiredShellIds', sessionId, index * 10_000];
  if (roll < 94) return ['closeToolCallById', sessionId, dice.pick(['t1', 't2', ''])];
  if (roll < 98) return ['noteInterrupted', sessionId];
  return ['forget', sessionId];
};

/** Each step, and then what the ledger holds for every session. */
const workScript = (dice: Dice) => (
  steps(40, workStep)(dice).flatMap((step): Step[] => [step, ['get', step[1]]])
);

/** A subagent that starts in the moment the turn ends, and one that starts after it. */
const subagentsAtTheEnd: Step[] = [
  ['observe', 'one', event('subagent_start', { subagentId: 's1' }, 1000)],
  ['observe', 'one', event('subagent_start', { subagentId: 's2' }, 1001)],
  ['observe', 'one', event('idle', {}, 1000)],
  ['get', 'one'],
];

const RESETS = [1000, 1000, 1000, 1030, 1060, 1061, 1100, 5000, 0];

const window = (dice: Dice, id: string): RateLimitWindow => ({
  id,
  label: id,
  iconKind: 'session',
  usedPercentage: dice.pick([90, 88, 60, 60, 55, 54, 20, 3, 0, dice.next() * 100]),
  resetsAt: dice.pick(RESETS),
  ...(dice.chance(0.2) ? { accountId: dice.pick(['work', 'home', '']) } : {}),
}) as RateLimitWindow;

const windows = (dice: Dice): RateLimitWindow[] => {
  const ids = dice.pick([['five-hour'], ['five-hour', 'seven-day'], ['seven-day', 'five-hour'], ['seven-day'], [], ['five-hour', 'five-hour']]);
  return ids.map((id) => window(dice, id));
};

const windowStep = (dice: Dice): Step => {
  const sessionId = dice.pick(['one', 'two', 'three']);
  const roll = dice.below(20);
  if (roll < 15) return ['stamp', sessionId, windows(dice)];
  if (roll < 18) return ['currentGeneration', dice.pick(['five-hour', 'seven-day', 'work:five-hour', 'never'])];
  return ['removeSession', sessionId];
};

const MODELS = ['claude-opus-4-8', 'claude-opus-4-8[1m]', 'Claude-Opus-4-8[1M]', 'gpt-6', 'odd[]', 'odd[a][b]', 'odd', ''];
const SIZES = [0, 0, 200_000, 1_000_000, 100_000];
const TOKENS = [0, 1, 50_000, 150_000, 250_000, 123_457];

const some = <Fields extends object>(dice: Dice, fields: Fields, probability: number): Partial<Fields> => (
  Object.fromEntries(Object.entries(fields).filter(() => dice.chance(probability))) as Partial<Fields>
);

const contextWindow = (dice: Dice) => ({
  usedPercentage: dice.below(100),
  usedTokens: dice.pick(TOKENS),
  cacheTokens: dice.pick(TOKENS),
  totalInputTokens: dice.pick(TOKENS),
  totalOutputTokens: dice.pick(TOKENS),
  contextWindowSize: dice.pick(SIZES),
});

const model = (dice: Dice) => ({
  id: dice.pick(MODELS),
  displayName: dice.pick(['Opus', 'GPT', '']),
  ...some(dice, { effort: dice.pick(['low', 'high', '']), reportedByAgent: dice.chance(0.5) }, 0.5),
});

const cost = (dice: Dice) => ({ totalCostUsd: dice.next(), totalDurationMs: dice.below(1000) });

const extras = (dice: Dice) => some(dice, {
  rateLimits: windows(dice),
  sessionId: dice.pick(['agent-a', 'agent-b']),
  transcriptPath: '/home/dev/log.jsonl',
  toolCallCount: dice.below(9),
  firstCaptureSessionId: 'agent-c',
}, 0.4);

const usageStep = (dice: Dice): Step => {
  const sessionId = dice.pick(SESSIONS);
  const roll = dice.below(100);
  if (roll < 35) {
    const parts = some(dice, { contextWindow: some(dice, contextWindow(dice), 0.5), cost: cost(dice), model: model(dice) }, 0.6);
    return ['setSessionUsage', sessionId, { ...parts, ...extras(dice) }];
  }
  if (roll < 60) return ['replaceSessionUsage', sessionId, { contextWindow: contextWindow(dice), cost: cost(dice), model: model(dice), ...extras(dice) }];
  if (roll < 70) return ['recordKnownWindow', dice.pick([undefined, ...MODELS]), dice.pick([...SIZES, -1])];
  if (roll < 75) return ['getKnownWindow', dice.pick([undefined, ...MODELS])];
  if (roll < 78) return ['hydrateKnownWindows', [0, 1, 2].map(() => ({ modelId: dice.pick(MODELS), contextWindowSize: dice.pick(SIZES) }))];
  if (roll < 88) return ['takeSessionsCaughtUpToReset'];
  if (roll < 94) return ['getFirstReportedEffort', sessionId];
  if (roll < 96) return ['getSessionUsage', sessionId];
  return dice.chance(0.6) ? ['removeSession', sessionId] : ['getSessionUsage', 'nobody'];
};

/** A context window that is exactly full, and one token over. */
const fullWindow: Step[] = [
  ['setSessionUsage', 'one', { model: { id: 'gpt-6', displayName: 'GPT' }, contextWindow: { usedTokens: 200_000, contextWindowSize: 200_000 } }],
  ['setSessionUsage', 'two', { model: { id: 'gpt-6', displayName: 'GPT' }, contextWindow: { usedTokens: 200_000 } }],
  ['recordKnownWindow', 'gpt-6', 200_000],
  ['setSessionUsage', 'one', { contextWindow: { usedTokens: 200_001 } }],
  ['recordKnownWindow', 'gpt-6', 200_000],
  ['setSessionUsage', 'one', { contextWindow: { usedTokens: 200_000 } }],
];

const TOOL_TYPES = [
  'tool_start', 'tool_start', 'tool_start', 'tool_start', 'tool_end', 'tool_end', 'tool_end', 'interrupted', 'idle', 'idle',
  'background_shell_start', 'compact', 'something_new',
];

const toolEvent = (dice: Dice, ts: number): SessionEvent => {
  const type = dice.pick(TOOL_TYPES);
  return event(type, {
    tool: dice.pick(['Bash', 'Read', 'read', 'Édit', '', undefined]),
    toolId: dice.pick(['t1', 't2', 't3', '', undefined, undefined]),
    ...(type === 'idle' ? { detail: dice.pick(['permission', 'permission', 'prompt', undefined]) } : {}),
    ...some(dice, { costUsd: dice.next(), inputTokens: dice.below(50), outputTokens: 0 }, 0.15),
  }, ts);
};

const stat = (dice: Dice): PerToolStat => ({
  toolName: dice.pick(['Bash', 'Read', 'Task']),
  callCount: dice.below(4),
  totalDurationMs: dice.next() * 1000,
  interruptedCount: dice.below(2),
  ...some(dice, { waitedCount: dice.below(3), costUsd: 0.1, inputTokens: 10, outputTokens: 20 }, 0.4),
});

const toolStep = (dice: Dice, index: number): Step => {
  const sessionId = dice.pick(['one', 'one', 'two']);
  const roll = dice.below(100);
  // Now and then a clock that goes back.
  if (roll < 80) return ['recordToolEvent', sessionId, toolEvent(dice, index * 100 - (dice.chance(0.1) ? 1500 : 0))];
  if (roll < 84) return ['restoreRunTotals', sessionId, [stat(dice), stat(dice)], dice.pick([0, 0, 2])];
  if (roll < 88) return ['getToolCallCount', sessionId];
  if (roll < 92) return ['getToolBreakdown', sessionId];
  if (roll < 95) return ['recordCompaction', sessionId];
  if (roll < 98) return ['getCompactionCount', sessionId];
  return dice.chance(0.4) ? ['removeSession', sessionId] : ['getToolBreakdown', 'nobody'];
};

const toolScript = (dice: Dice): Step[] => [
  ...steps(60, toolStep)(dice),
  ...['one', 'two'].flatMap((sessionId): Step[] => [['getToolBreakdown', sessionId], ['getToolCallCount', sessionId], ['getCompactionCount', sessionId]]),
];

/** More started calls than are kept: the oldest is forgotten, and its end adds no time. */
const manyCalls: Step[] = [
  ...Array.from({ length: 514 }, (_, index): Step => ['recordToolEvent', 'one', event('tool_start', { tool: 'Bash', toolId: `t${index}` }, index)]),
  ...[0, 1, 2, 513].flatMap((index): Step[] => [
    ['recordToolEvent', 'one', event('tool_end', { tool: 'Bash', toolId: `t${index}` }, 10_000)],
    ['getToolBreakdown', 'one'],
  ]),
];

const USAGE_ANSWERS = ['setSessionUsage', 'getSessionUsage'];

/** The original changes the report it is given, so it gets a copy. */
const driveUsage = (script: Step[]) => {
  const answers = drive(new UsageAccumulator(), structuredClone(script));
  return answers.map((answer, index) => (
    USAGE_ANSWERS.includes(script[index][0]) && answer ? orderedUsage(answer as SessionUsage) : answer
  ));
};

/** Each step, and then every session's usage. */
const driveUsageCache = (script: Step[]) => {
  const accumulator = new UsageAccumulator();
  return script.map((step) => [
    ...drive(accumulator, structuredClone([step])).map((answer) => (USAGE_ANSWERS.includes(step[0]) && answer ? orderedUsage(answer as SessionUsage) : answer)),
    Object.entries(accumulator.getUsageCache()).map(([sessionId, held]) => [sessionId, orderedUsage(structuredClone(held))]),
  ]);
};

const driveWindows = (script: Step[]) => drive(new RateLimitLedger(), script).map((answer) => (
  Array.isArray(answer) ? answer.map(orderedWindow) : answer
));

/** What a log can hold: every part of a record may be missing or of another kind. */
const logRecord = (dice: Dice, index: number): Record<string, unknown> => ({
  ts: dice.pick([index * 100, index * 100, index * 100, index * 100, index * 100, index * 100, '5', null]),
  type: dice.pick([...TOOL_TYPES, 7, null]),
  ...some(dice, {
    tool: dice.pick(['Bash', 'Read', null]),
    toolId: dice.pick(['t1', 't2', null]),
    detail: dice.pick(['permission', 'prompt', null, { nested: true }]),
    costUsd: dice.pick([0.5, '0.5', null]),
    inputTokens: dice.pick([5, null]),
    urls: 'not a list',
  }, 0.7),
});

const replay = (records: Array<Record<string, unknown>>) => {
  const accumulator = new UsageAccumulator();
  for (const record of records) if (isReplayableEvent(record)) accumulator.recordToolEvent('one', record);
  return accumulator.getToolBreakdown('one');
};

export default {
  'open-work': { call: (script: Step[]) => drive(new OpenWorkLedger(), script), inputs: [...rolled(30, workScript), [subagentsAtTheEnd]] },
  'rate-limits': { call: driveWindows, inputs: rolled(40, steps(40, windowStep)) },
  'rate-limit-agent': {
    call: (held: SessionUsage, agentName?: string, accountId?: string | null) => orderedUsage(withRateLimitAgent(held, agentName, accountId)),
    inputs: rolled(12, (dice) => ({ contextWindow: contextWindow(dice), cost: cost(dice), model: model(dice), ...extras(dice) })).map(([held], index) => (
      [held, ['claude', 'codex', '', undefined][index % 4], ['work', '', null, undefined, 'home'][index % 5]]
    )),
  },
  'usage-reports': { call: driveUsageCache, inputs: [...rolled(40, steps(30, usageStep)), [fullWindow]] },
  'tool-calls': { call: driveUsage, inputs: [...rolled(40, toolScript), [manyCalls]] },
  'replayed-tool-calls': { call: replay, inputs: rolled(40, (dice) => Array.from({ length: 30 }, (_, index) => logRecord(dice, index))) },
};
