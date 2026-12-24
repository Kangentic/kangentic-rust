// The debug panel: snapshots of the activity engine, and what its plain functions are asked.
import type { ActivityReason, ActivityStatsSnapshot, SessionEvent } from '../../../../src/shared/types';
import type { Scenario } from './draw';
import { ago, NOW } from './scenarios';

const counters = {
  staleThinking: 0, bgShellHatch: 0, stuckPendingTools: 0, forceThinking: 0, forceIdle: 0, unmatchedBgShellEnd: 0, ignoredInnerSubagentStop: 0,
  duplicateSubagentStop: 0, duplicateSubagentStart: 0, internalAgentToolEvent: 0, stuckSubagent: 0,
};
export const snapshot = (changes: Partial<ActivityStatsSnapshot> = {}): ActivityStatsSnapshot => ({
  sessionId: 'session-1', activity: 'idle', reason: { kind: 'idle', since: ago(60_000) }, pendingToolCount: 0, subagentDepth: 0, backgroundShellIds: [],
  anonymousBackgroundShellCount: 0, exemptBackgroundShellIds: [], turnActive: false, permissionPending: false, permissionAwaitedToolId: null,
  permissionWaitKind: null, msSinceLastSignal: null, lastSignalAt: null, lastPtyOutputAt: null, msSincePtyOutput: null, pendingIdleArmed: false,
  needsUserSince: ago(60_000), idleHintPending: false, retryFailurePending: false, recentTransitions: [], compensationCounters: counters, recentPtyChunks: [], ...changes,
});
type Transition = ActivityStatsSnapshot['recentTransitions'][number];
const step = (seconds: number, from: Transition['from'], to: Transition['to'], trigger: string, more: Partial<Transition> = {}): Transition => (
  { ts: ago(seconds * 1000), from, to, reasonKind: to === 'idle' ? 'idle' : to === 'permission' ? 'permission' : 'turn-active', trigger, ...more }
);
const steps = [
  step(130, 'idle', 'thinking', 'event:prompt', { counterDelta: 'turn yes' }), step(100, 'thinking', 'thinking', 'event:tool_start', { reasonKind: 'tool', counterDelta: 'tools +1' }),
  step(70, 'thinking', 'permission', 'event:idle:permission'), step(40, 'permission', 'thinking', 'timer:stability'), step(5, 'thinking', 'idle', 'event:idle:pty-silence'),
];
const thinking: Partial<ActivityStatsSnapshot> = { activity: 'thinking', needsUserSince: null, turnActive: true, reason: { kind: 'turn-active' }, lastSignalAt: ago(20_000), msSinceLastSignal: 20_000, lastPtyOutputAt: ago(400), msSincePtyOutput: 400 };
const chunks = [0, 3, 4, 5, 40, 90, 119, 121].map((seconds, index) => ({ tsBucket: ago(seconds * 1000), count: 1 + index * 7 }));
export const snapshots: ActivityStatsSnapshot[] = [
  snapshot(),
  snapshot({ ...thinking, recentTransitions: steps, recentPtyChunks: chunks }),
  snapshot({ ...thinking, recentTransitions: Array.from({ length: 14 }, (_, index) => step(60 - index * 4, index % 2 ? 'thinking' : 'idle', index % 2 ? 'idle' : 'thinking', `event:tool_${index}`)) }),
  snapshot({ ...thinking, reason: { kind: 'tool', pendingCount: 1, currentTool: 'Bash' }, pendingToolCount: 1 }),
  snapshot({ ...thinking, reason: { kind: 'tool', pendingCount: 3, currentTool: null }, pendingToolCount: 3, idleHintPending: true }),
  snapshot({ ...thinking, turnActive: false, reason: { kind: 'subagent', depth: 1 }, subagentDepth: 1 }),
  snapshot({ ...thinking, turnActive: false, reason: { kind: 'subagent', depth: 2 }, subagentDepth: 2, pendingToolCount: 1 }),
  snapshot({ ...thinking, turnActive: false, reason: { kind: 'background-shell', count: 1, ids: ['bash_1'] }, backgroundShellIds: ['bash_1'], exemptBackgroundShellIds: ['bash_7'] }),
  snapshot({ ...thinking, turnActive: false, reason: { kind: 'background-shell', count: 2, ids: [] }, anonymousBackgroundShellCount: 2 }),
  snapshot({ ...thinking, turnActive: false, reason: { kind: 'background-shell', count: 3, ids: ['bash_1', 'bash_2'] }, backgroundShellIds: ['bash_1', 'bash_2'], anonymousBackgroundShellCount: 1, retryFailurePending: true }),
  snapshot({ ...thinking, lastSignalAt: ago(170_000), msSinceLastSignal: 170_000, lastPtyOutputAt: null, msSincePtyOutput: null }),
  snapshot({ ...thinking, permissionPending: true }),
  snapshot({ activity: 'permission', permissionPending: true, permissionAwaitedToolId: 'toolu_1', reason: { kind: 'permission', since: ago(5000) } }),
  snapshot({ activity: 'permission', permissionPending: true, permissionWaitKind: 'question', reason: { kind: 'permission', since: ago(5000), waitKind: 'question' } }),
  snapshot({ activity: 'permission', permissionPending: true, permissionWaitKind: 'approval', reason: { kind: 'permission', since: ago(5000), waitKind: 'approval' } }),
  snapshot({ pendingIdleArmed: true, compensationCounters: { ...counters, staleThinking: 2, forceIdle: 1, duplicateSubagentStop: 4 }, msSinceLastSignal: 90_000, msSincePtyOutput: 61_000 }),
];
const events = [
  { ts: ago(118_000), type: 'prompt' }, { ts: ago(90_000), type: 'tool_start', tool: 'Bash', toolUseId: 'one' }, { ts: ago(60_000), type: 'tool_end', tool: 'Bash', toolUseId: 'one' },
  { ts: ago(30_000), type: 'idle' }, { ts: ago(20_000), type: 'interrupted' }, { ts: ago(500_000), type: 'prompt' },
] as SessionEvent[];
export const panels: Scenario[] = snapshots.flatMap((each, index) => [
  { component: 'ActivityTimeline', props: { snapshot: each, pollNow: NOW, ...(index % 2 ? { sessionEvents: events } : {}) } },
  { component: 'SnapshotRow', props: { snapshot: each, label: `#${index} Fix it`, pollNow: NOW }, session: index % 3 ? { sessionEvents: { 'session-1': events } } : {} },
]);

const since = NOW;
const idle: ActivityReason = { kind: 'idle', since };
const reasons: ActivityReason[] = [
  idle, { kind: 'idle', since: since + 1 }, { kind: 'permission', since }, { kind: 'permission', since, waitKind: 'question' }, { kind: 'permission', since, waitKind: 'approval' },
  { kind: 'turn-active' }, { kind: 'tool', pendingCount: 1, currentTool: 'Bash' }, { kind: 'tool', pendingCount: 2, currentTool: 'Bash' }, { kind: 'tool', pendingCount: 1, currentTool: null },
  { kind: 'subagent', depth: 1 }, { kind: 'subagent', depth: 2 }, { kind: 'background-shell', count: 2, ids: ['a', 'b'] }, { kind: 'background-shell', count: 2, ids: ['b', 'a'] },
  { kind: 'background-shell', count: 2, ids: [] }, { kind: 'background-shell', count: 1, ids: ['a'] },
];
export const reasonPairs = reasons.flatMap((left) => reasons.map((right) => [left, right]));
const differing: ActivityStatsSnapshot[] = [
  ...snapshots, snapshot({ sessionId: 'session-2' }), snapshot({ exemptBackgroundShellIds: ['a'] }), snapshot({ backgroundShellIds: ['a'] }), snapshot({ exemptBackgroundShellIds: ['b'] }),
  snapshot({ lastSignalAt: NOW, msSinceLastSignal: 5, msSincePtyOutput: 6, lastPtyOutputAt: 7, needsUserSince: 8 }), snapshot({ recentPtyChunks: chunks }),
  snapshot({ idleHintPending: true }), snapshot({ retryFailurePending: true }), snapshot({ permissionAwaitedToolId: 'one' }),
  snapshot({ compensationCounters: { ...counters, duplicateSubagentStart: 1 } }), snapshot({ compensationCounters: { ...counters } }),
  snapshot({ recentTransitions: steps.slice(0, 2) }), snapshot({ recentTransitions: [steps[3], steps[1]] }), snapshot({ recentTransitions: [steps[0], { ...steps[1], trigger: 'other' }] }),
  snapshot({ recentTransitions: [steps[0], { ...steps[1], ts: 1 }] }),
];
export const snapshotPairs = differing.flatMap((left) => [snapshot(), ...differing.slice(-5), left].map((right) => [left, right]));
const kinds: ActivityReason['kind'][] = ['idle', 'permission', 'tool', 'subagent', 'background-shell', 'turn-active'];
export const triggers = (known: string[]) => [
  ...[...known, 'event:bg-shell-ended:bash_1', 'event:idle:pty-silence', 'event:idle:', 'event:tool_start', 'event:some:unknown:event', 'timer:unknown', 'a-new-trigger', ''].map((trigger) => [trigger, 'idle']),
  ...kinds.map((kind) => ['timer:stability', kind]), ...kinds.map((kind) => ['nothing', kind]),
];
export const ages = [null, 0, 500, 999, 1000, 1400, 1450, 30_000, 59_949, 59_999, 60_000, 90_000, 300_000].map((age) => [age]);
export const clocks = ['2026-01-02T03:05:07Z', '2026-01-02T00:00:00Z', '2026-01-02T23:59:59.999Z', '2026-07-02T12:34:56Z'].map((time) => [Date.parse(time)]);
