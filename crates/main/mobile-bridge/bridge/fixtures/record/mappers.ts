// How the app's own values look to a phone, and what of a conversation it is sent.
import type { ActivityReason, SessionEvent, SessionUsage, SuspendedBy, TranscriptBlock, TranscriptEntry } from '../../../../../../src/shared/types';
import type { ResolvedTaskTranscript } from '../../../../../../src/main/agent/transcript-service';
import { deriveProjectAccentColor } from '../../../../../../src/main/mobile-bridge/handlers/project-color';
import { sliceTranscriptWindow, TranscriptSync } from '../../../../../../src/main/mobile-bridge/handlers/transcript-sync';
import {
  toActivityReasonWire, toPausedByWire, toSessionEventWire, toSessionUsageWire, toSpawnProgressLabelWire, toTranscriptEntryWire,
} from '../../../../../../src/main/mobile-bridge/handlers/wire-mappers';

/** Long texts are written here as `<length>x<text>`, so a recording stays short. */
function long(value: unknown): unknown {
  if (typeof value === 'string') {
    const [, count, text] = /^(\d+)x(.+)$/s.exec(value) ?? [];
    return count ? text.repeat(Number(count)) : value;
  }
  if (Array.isArray(value)) return value.map(long);
  if (typeof value === 'object' && value !== null) return Object.fromEntries(Object.entries(value).map(([key, inner]) => [key, long(inner)]));
  return value;
}
/** And their length stands for them in what comes back. */
function short(value: unknown): unknown {
  if (typeof value === 'string') return value.length > 3000 ? `${value.length} long` : value;
  if (Array.isArray(value)) return value.map(short);
  if (typeof value === 'object' && value !== null) return Object.fromEntries(Object.entries(value).map(([key, inner]) => [key, short(inner)]));
  return value;
}

const user = (uuid: string, text = `Message ${uuid}`): TranscriptEntry => ({ kind: 'user', uuid, ts: 1000, text });
const assistant = (uuid: string, ...blocks: TranscriptBlock[]): TranscriptEntry => ({ kind: 'assistant', uuid, ts: 2000, blocks });
const text = (words: string): TranscriptBlock => ({ type: 'text', text: words });
const tool = (input: unknown): TranscriptBlock => ({ type: 'tool_use', id: 'call', name: 'Write', input });
const system = (subtype: string): TranscriptEntry => ({ kind: 'system', uuid: subtype, ts: 3000, subtype, text: 'words' } as TranscriptEntry);

const entries: TranscriptEntry[] = [
  user('1'), { ...user('2'), tsPrecision: 'minute', origin: { conversationId: 'c', position: 9 }, interrupt: true } as TranscriptEntry,
  assistant('3'), { ...assistant('4', { type: 'thinking', text: 'Hm' }, text('Yes'), { type: 'tool_use', id: 't', name: 'AskUserQuestion', input: { a: [1, null, 'x'] }, asksUser: true }), model: 'opus', agentName: 'claude', usage: { inputTokens: 1, outputTokens: 2, cacheCreationInputTokens: 3, cacheReadInputTokens: 4 } } as TranscriptEntry,
  assistant('5', tool('16383xab')), assistant('6', tool('16384xab')), assistant('7', tool({ path: 'a', content: '9000x"\n\u00e9\ud83d\ude00' })), assistant('8', tool(null), tool(5)),
  // The size of all blocks: right at the most, one more, and one block that is too long alone.
  assistant('9', text('131044xa')), assistant('10', text('131045xa'), text('after')), assistant('11', text('70000xa'), text('70000xb'), text('c'), text('d')), assistant('12', ...Array.from({ length: 6 }, () => tool('17000xab'))),
  { kind: 'tool_result', uuid: '13', ts: 1.5, toolUseId: 't', content: 'done' }, { kind: 'tool_result', uuid: '14', ts: 1, toolUseId: 't', content: 'no', isError: true, plan: 'p' }, { kind: 'tool_result', uuid: '15', ts: 1, toolUseId: 't', content: '', isError: false },
  ...['compaction', 'command', 'command_output', 'session_boundary', 'truncated'].map(system),
];

type Reading = { revision: number; entries: number[]; source?: string; degraded?: boolean };
const resolved = (pool: TranscriptEntry[], reading: Reading): ResolvedTaskTranscript =>
  ({ revision: reading.revision, entries: reading.entries.map((index) => pool[index]), source: reading.source ?? 'live', degraded: reading.degraded ?? false }) as unknown as ResolvedTaskTranscript;

/** Each reading names entries of `pool`: the same number is the same object. */
function sync(pool: TranscriptEntry[], steps: Array<['seed' | 'diff', Reading]>): unknown {
  const entriesOf = long(pool) as TranscriptEntry[];
  const phone = new TranscriptSync();
  return steps.map(([what, reading]) => {
    if (what === 'diff') return short(phone.diff(resolved(entriesOf, reading)));
    phone.seed(resolved(entriesOf, reading));
    return null;
  });
}
const reading = (revision: number, entryNumbers: number[], more: Partial<Reading> = {}): Reading => ({ revision, entries: entryNumbers, ...more });
// 0 to 3 are entries. 4 is 1 again, 5 is 1 with more in it, 6 to 9 are long.
const pool = [user('a'), assistant('b', text('One')), user('c'), user('d'), assistant('b', text('One')), assistant('b', text('One'), text('Two')), user('e', '100000xe'), user('f', '96000xf'), user('g', '96000xg'), user('h', '300000xh')];

/** An emoji has the length of two. */
const wide = [user('a'), ...['b', 'c', 'd'].map((uuid) => user(uuid, '48000x\ud83d\ude00'))];

const syncInputs: Array<[TranscriptEntry[], Array<['seed' | 'diff', Reading]>]> = [
  [pool, [['seed', reading(1, [0, 1])], ['diff', reading(1, [0, 1, 2])], ['diff', reading(2, [0, 1, 2])], ['diff', reading(3, [0, 4, 2])], ['diff', reading(4, [0, 5, 2, 3])], ['diff', reading(5, [0, 5, 2, 3])]]],
  [pool, [['diff', reading(0, [0, 1])], ['seed', reading(1, [0, 1, 2])], ['diff', reading(2, [0, 1, 2])]]],
  [pool, [['seed', reading(1, [])], ['seed', reading(2, [0])], ['diff', reading(2, [0])], ['diff', reading(1, [0])]]],
  // It shrank, or an entry is another one.
  [pool, [['seed', reading(1, [0, 1, 2])], ['diff', reading(2, [0, 1])], ['diff', reading(3, [0, 1, 2])], ['diff', reading(4, [0, 2, 1])], ['diff', reading(5, [0, 2, 1, 3])]]],
  // Entries without lasting ids.
  [pool, [['seed', reading(1, [0], { source: 'archive' })], ['diff', reading(2, [0, 1], { source: 'archive' })], ['diff', reading(3, [0, 1, 2], { source: 'index' })], ['diff', reading(4, [0, 1, 2], { source: 'none' })], ['diff', reading(5, [0, 1, 2, 3], { degraded: true })], ['diff', reading(6, [0, 1, 2, 3])]]],
  // More than one part.
  [pool, [['seed', reading(1, [0])], ['diff', reading(2, [0, 6, 7, 8, 9, 2, 3])]]],
  [pool, [['diff', reading(1, [9, 0])], ['diff', reading(2, [9, 0, 7, 8])]]],
  [wide, [['seed', reading(1, [0])], ['diff', reading(2, [0, 1, 2, 3])]]],
];

const slice = (many: number, long_: number[], revision: number, before: number | null, limit: number | null, words = '80000xy'): unknown => {
  const all = Array.from({ length: many }, (_, index) => user(String(index), long_.includes(index) ? words : 'z'));
  return short(sliceTranscriptWindow(resolved(long(all) as TranscriptEntry[], reading(revision, all.map((_, index) => index))), before ?? undefined, limit ?? undefined));
};
const sliceInputs: Array<Parameters<typeof slice>> = [
  [3, [], 4, null, null], [0, [], 0, null, null], [70, [], 1, null, null], [70, [], 1, 10, null], [70, [], 1, 500, 3], [70, [], 1, 5, 0], [250, [], 1, null, 1000], [70, [], 1, 0, 5],
  [10, [3, 4, 5, 6], 1, null, null], [10, [8, 9], 1, null, 2], [10, [3, 4, 5, 6], 1, null, null, '40000x\ud83d\ude00'],
];

const labels: Array<[string | null]> = [
  [null], [''], ['   '], ['Creating worktree...'], ['  Two   spaces  '], ['One\r\n\tTwo\u2028\u2029Three\u0085\v\fFour'], ['\u001b[31mRed\u001b[0m \u001b]0;title\u0007words'], ['a\u200bb\u00adc\u202ed\u2066e\ufeff\u061c\u2064'],
  ['\u200b\u2060'], ['joined \ud83d\udc69\u200d\ud83d\udcbb and \u0645\u06cc\u200c\u062e\u0648\u0627\u0647\u0645'], ['Tag\u{e0041}\u{e0042}s'],
  ['\u{1f3f4}\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f} \u{1f3f4}\u{e0067}\u{e0062}\u{e0073}\u{e0063}\u{e0074}\u{e007f} \u{1f3f4}\u{e0067}\u{e0062}\u{e0077}\u{e006c}\u{e0073}\u{e007f} \u{1f3f4}\u{e0075}\u{e0073}\u{e007f}'],
  ['x'.repeat(120)], ['x'.repeat(121)], ['\ud83d\ude00'.repeat(120)], ['\ud83d\ude00'.repeat(121)], [`${'x'.repeat(116)} ${'y'.repeat(10)}`], [`${'x'.repeat(114)}\u{1f3f4}\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}yyy`], ['a \u200b b'], ['\u00a0trim\u00a0'],
];

const reasons: Array<[ActivityReason]> = [
  [{ kind: 'idle', since: 5 }], [{ kind: 'idle', since: 5, inOwnCall: true, stopped: true }], [{ kind: 'permission', since: 6 }], [{ kind: 'permission', since: 6, waitKind: 'approval' }], [{ kind: 'permission', since: 6, waitKind: 'question' }],
  [{ kind: 'tool', pendingCount: 2, currentTool: 'Bash' }], [{ kind: 'tool', pendingCount: 1, currentTool: null }], [{ kind: 'subagent', depth: 1 }], [{ kind: 'background-shell', count: 2, ids: ['a', 'b'] }], [{ kind: 'turn-active' }],
];

const usage: SessionUsage = {
  contextWindow: { usedPercentage: 12.5, usedTokens: 25_000, cacheTokens: 20_000, totalInputTokens: 30_000, totalOutputTokens: 900, contextWindowSize: 200_000 }, cost: { totalCostUsd: 0.42, totalDurationMs: 61_000 },
  model: { id: 'opus', displayName: 'Opus' },
};
const usages: Array<[SessionUsage]> = [[usage], [{ ...usage, toolCallCount: 0, model: { ...usage.model, effort: 'high', reportedByAgent: true }, sessionId: 's', transcriptPath: '/secret' }]];

const events: Array<[SessionEvent]> = [
  [{ ts: 1, type: 'tool_start' as never }], [{ ts: 2, type: 'tool_end' as never, tool: 'Bash', toolId: 't', detail: 'ls', subagentId: 'x', planMode: true, costUsd: 5 }], [{ ts: 3, type: 'prompt' as never, detail: '' }],
];

const suspendedBy: Array<[SuspendedBy | null]> = [['auto'], ['user'], ['low_memory'], ['system'], [null]];

export default {
  'project-color': { call: deriveProjectAccentColor, inputs: [[''], ['p1'], ['p2'], ['00000000-0000-4000-8000-000000000001'], ['00000000-0000-4000-8000-000000000002'], ['\u00e9\ud83d\ude00'], ['a much longer id of a project']] },
  'transcript-entries': { call: (entry: unknown) => short(toTranscriptEntryWire(long(entry) as TranscriptEntry)), inputs: entries.map((entry) => [entry]) },
  'transcript-sync': { call: sync, inputs: syncInputs },
  'transcript-window': { call: slice, inputs: sliceInputs },
  'spawn-progress-label': { call: toSpawnProgressLabelWire, inputs: labels },
  'activity-reason': { call: toActivityReasonWire, inputs: reasons },
  'session-usage': { call: toSessionUsageWire, inputs: usages },
  'session-event': { call: toSessionEventWire, inputs: events },
  'paused-by': { call: toPausedByWire, inputs: suspendedBy },
};
