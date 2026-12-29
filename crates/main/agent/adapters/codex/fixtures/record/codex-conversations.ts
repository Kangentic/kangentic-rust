import * as verifier from '../../../../../../../src/main/agent/adapters/codex/command-injection-verifier';
import * as history from '../../../../../../../src/main/agent/adapters/codex/session-history-parser';
import { resetCodexRolloutHeadsForTests, statCodexSubagentTranscripts } from '../../../../../../../src/main/agent/adapters/codex/subagent-usage';
import * as transcript from '../../../../../../../src/main/agent/adapters/codex/transcript-parser';
import { codexHookToolName, codexTurnUsage } from '../../../../../../../src/main/agent/adapters/codex/transcript-usage';
import { toStoredCliTarget } from '../../../../../../../src/main/agent/shared/cli-target';
import { clearTranscriptTailCache } from '../../../../../../../src/main/agent/shared/transcript-tail-cache';
import { setParseWindowBytesForTests } from '../../../../../../../src/main/agent/shared/transcript-truncation';
import type { SubmissionContext } from '../../../../../../../src/shared/types';
import shape from '../../../../../../../tests/fixtures/codex-0.163.0-rollout-shape.jsonl';
import subagentMeta from '../../../../../../../tests/fixtures/codex-0.171.0-subagent-session-meta.jsonl';
import realRollout from '../../../../../../../tests/fixtures/codex-real-rollout.jsonl';
import backgroundSession from '../../../../../../../tests/fixtures/codex-rollout-background-session.jsonl';
import eventMessages from '../../../../../../../tests/fixtures/codex-rollout-event-msg.jsonl';
import turnEnds from '../../../../../../../tests/fixtures/codex-rollout-turn-ends.jsonl';
import noWindows from '../../../../../../../tests/fixtures/codex-token-count-no-windows.jsonl';
import { apply, each, HOME, inTypeOrder, onDisk, withLast, type Step } from './disk';
import { placeNamed, type PlaceName } from './places';

const NOW = '2026-01-01T00:00:00.000Z';
const NOW_MS = Date.parse(NOW);
const ID = '00000000-0000-4000-8000-000000000001';
const other = (number: number) => `00000000-0000-4000-8000-${String(number).padStart(12, '0')}`;
const SESSIONS = `${HOME}/.codex/sessions`;
const DISTRO_SESSIONS = '//wsl.localhost/Ubuntu/home/dev/.codex/sessions';
const TODAY = `${SESSIONS}/2026/01/01`;
const CWD = '/home/dev/project';
const plain = <Value>(value: Value): Value => JSON.parse(JSON.stringify(value)) as Value;
const at = (seconds: number) => new Date(NOW_MS + seconds * 1000).toISOString();
const line = (type: string, payload: unknown, timestamp: unknown = at(1)) => JSON.stringify({ timestamp, type, payload });
const lines = (...parts: string[]) => `${parts.join('\n')}\n`;
const item = (type: string, more: object, timestamp?: unknown) => line('response_item', { type, ...more }, timestamp);
const place = (name: PlaceName) => placeNamed(name);

/** Date.now stands still, and a wait is over at once. `waited` adds them up. */
const withoutWaiting = async <Answer>(work: () => Promise<Answer>): Promise<{ answer: Answer; waited: number }> => {
  const { setTimeout } = globalThis;
  let waited = 0;
  globalThis.setTimeout = ((done: () => void, delay: number) => { waited += delay; queueMicrotask(done); return 0; }) as unknown as typeof setTimeout;
  try {
    const answer = await work();
    return { answer, waited };
  } finally {
    globalThis.setTimeout = setTimeout;
  }
};

const historyOf = (chunks: string[]) => {
  history.resetCodexCallMemosForTests();
  return chunks.map((chunk) => {
    const { usage, events, activity } = history.CodexSessionHistoryParser.parse(chunk, 'append');
    const context = usage?.contextWindow && withLast(usage.contextWindow, 'usedPercentage', 'usedTokens', 'cacheTokens', 'totalInputTokens', 'totalOutputTokens', 'contextWindowSize');
    const ordered = usage && withLast({ ...usage, model: usage.model && withLast(usage.model, 'effort', 'reportedByAgent'), contextWindow: context }, 'model', 'rateLimits', 'contextWindow');
    return plain({ usage: ordered, events: events.map((event) => withLast(event, 'ts', 'type', 'tool', 'detail', 'toolId', 'noActivityHold')), activity });
  });
};
const call = (callId: unknown, name: unknown, args: unknown) => item('function_call', { call_id: callId, name, arguments: typeof args === 'string' ? args : JSON.stringify(args) });
const output = (callId: unknown, text: unknown) => item('function_call_output', { call_id: callId, output: text });
const RUNNING = 'Chunk ID: 1\nProcess running with session ID 88\nOutput:\nx\n';
const EXITED = 'Process exited with code 0\nOutput:\n';
const tokens = (input?: unknown, out?: unknown, cached?: unknown) => ({ input_tokens: input, output_tokens: out, cached_input_tokens: cached });
const manyCalls = Array.from({ length: 513 }, (_, index) => call(`c${index}`, 'other', {}));
const fixtures = [shape, subagentMeta, realRollout, backgroundSession, eventMessages, turnEnds, noWindows];
const chunks: string[][] = [
  ...fixtures.map((text) => [text]), ...fixtures.map((text) => text.split('\n')), [shape.replaceAll('\n', '\r\n')], [''], ['not json\n[]\n5\nnull\n{}\n{"type":5}\n{"type":"event_msg"}\n{"type":"event_msg","payload":{"type":5}}\n'],
  [line('turn_context', { model: 'm' })], [line('turn_context', { effort: 'high' })], [line('turn_context', { model: '', effort: 'low' }), line('turn_context', { model: 'm', effort: '' })], [lines(line('turn_context', { model: 'm', effort: 'low' }), line('turn_context', { model: 'n' }))],
  [line('event_msg', { type: 'turn_context', model: 'inside' })], [line('event_msg', { type: 'agent_message', model: 'x' })], [line('turn_context', [])], [line('turn_context', null)],
  [line('token_usage_record', { usage: tokens(10, 2, 1) })], [line('token_usage_record', { thread_id: 'a', session_id: 'b', usage: tokens(10, 2, 1) })], [line('token_usage_record', { thread_id: 'a', session_id: 'a', usage: tokens(10) })], [line('token_usage_record', { thread_id: 'a', session_id: 5, usage: tokens(10) })],
  [line('token_usage_record', { usage: tokens(undefined, undefined, 7) })], [line('token_usage_record', { usage: tokens('5', null, 7) })], [line('token_usage_record', { usage: tokens(0, 0, 0) })], [line('token_usage_record', { usage: 5 })],
  [lines(line('task_started', { model_context_window: 200 }), line('token_usage_record', { usage: tokens(50) }))], [line('task_started', { model_context_window: 0 })], [line('task_started', { model_context_window: -5 })], [line('task_started', { model_context_window: '9' })], [line('event_msg', { type: 'task_started', model_context_window: 1000.5 })],
  [line('token_count', { info: { last_token_usage: tokens(30, 3, 2), total_token_usage: tokens(999, 99, 9), model_context_window: 7 } })], [line('token_count', { info: { total_token_usage: tokens(999) } })], [line('token_count', { info: null, rate_limits: { limit_id: 'codex', primary: { used_percent: 5, window_minutes: 300, resets_in_seconds: 60 } } }, at(100))],
  [line('token_count', { rate_limits: { primary: { used_percent: 5, resets_in_seconds: 60 } } }, 'no date')], [lines(line('token_count', { rate_limits: { primary: { used_percent: 5 } } }), line('token_count', { rate_limits: null }))],
  [line('task_complete', { error: { message: 'x'.repeat(250) } })], [line('task_complete', { error: { message: `${'x'.repeat(199)}\u00e9\u00e9` } })], [line('task_complete', { error: { message: `${'x'.repeat(198)}\ud83d\ude42y` } })], [line('task_complete', { error: { message: 5 } })], [line('task_complete', { error: {} })], [line('task_complete', { error: 'text' })], [line('task_complete', {})], [line('event_msg', { type: 'task_complete', error: { message: '' } }, null)],
  [line('turn_aborted', null)], [line('turn_aborted', undefined, 5)], [line('event_msg', { type: 'turn_aborted', reason: 'interrupted' }, '2026-01-01T00:00:05')], [line('turn_aborted', [], '')],
  [call('a', 'exec_command', { cmd: 'npm run dev' }), output('a', RUNNING), output('a', RUNNING)], [lines(call('a', 'exec_command', { cmd: 'x --kangentic-no-activity-hold' }), output('a', RUNNING))], [call('a', 'exec_command', { cmd: 5 }), output('a', RUNNING)],
  [call('a', 'other', {}), output('a', RUNNING)], [call('a', undefined, {}), output('a', RUNNING)], [call('', 'other', {}), output('', RUNNING)], [call(5, 'other', {}), output(5, RUNNING)], [output('never', RUNNING)], [output(undefined, RUNNING)], [call('a', 'exec_command', 'no json'), output('a', RUNNING)], [call('a', 'exec_command', '[]'), output('a', RUNNING)],
  ...[88, '88', '', 1.5, -3, 1e21, null, true, undefined].map((sessionId) => [call('w', 'write_stdin', { session_id: sessionId }), output('w', EXITED)]), [call('w', 'write_stdin', { session_id: 88 }), output('w', RUNNING)], [call('w', 'write_stdin', { session_id: 88 }), output('w', 'Process exited with code -1\r\nOutput:\r\n')], [call('w', 'exec_command', { session_id: 88 }), output('w', EXITED)],
  ...['Output:\nProcess running with session ID 88\n', 'Process running with session ID 88\n', 'x\nProcess running with session ID 88 \nOutput:\n', 'Process running with session ID 88\r\nOutput:\r\n', 'Process running with session ID 88\nOutput: x\n', 'Process running with session ID 1\nProcess running with session ID 2\nOutput:\n', 'Process running with session ID 88\u2028Output:', '', 5, null].map((text) => [output('a', text)]),
  [lines(line('turn_context', { model: 'first' }), '{"type":"turn_context","payload":{"mod', line('some_new_record', { model: 'x' }), line('turn_context', { model: 'after' }))],
  [...manyCalls.slice(0, 512), output('c0', RUNNING)], [...manyCalls, output('c0', RUNNING), output('c1', RUNNING)], [...manyCalls.slice(0, 512), call('c0', 'other', {}), call('new', 'other', {}), output('c0', RUNNING), output('c1', RUNNING)],
];

const said = (role: string, ...texts: string[]) => item('message', { role, content: texts.map((text) => ({ type: 'text', text })) });
const used = (more: object = {}, input = 10) => line('token_usage_record', { thread_id: ID, response_id: `r${input}`, usage: { input_tokens: input, output_tokens: 2, cached_input_tokens: 4, cache_write_input_tokens: 1 }, ...more });
const patch = '*** Begin Patch\n*** Update File: a.ts\n*** Move to: b.ts  \n*** Add File: a.ts\n*** Delete File: c d.ts\r\n*** End Patch';
const everyItem = lines(
  line('session_meta', { id: ID }), line('turn_context', { model: 'one' }), said('developer', 'x'), said('user', '<environment_context>x'), said('user', '<user_instructions>x'), said('user', ' <user_instructions>'), said('user', 'a', '', 'b'), said('user', ''), said('system', 'x'), said('assistant', 'reply'), used(),
  item('message', { role: 'user', content: 'text alone' }), item('message', { role: 'user', content: [5, null, { text: 5 }, 'x', { text: 'only' }] }), item('message', { role: 'assistant' }), 'torn {', '', '[]', '{}', line('turn_context', { model: '' }), line('turn_context', { model: 'two' }, 'x'),
  item('reasoning', { summary: [{ text: 'thought' }, { text: '' }, {}, 5, { text: 'more' }] }), item('reasoning', { summary: [] }), item('reasoning', { summary: 'x' }), item('reasoning', {}), used({}, 11), used({}, 12), said('assistant', 'takes both'), used({}, 0),
  call('c1', 'shell', { command: ['ls'] }), call(5, undefined, 'no json'), call('c2', 'shell', ''), call('c2b', 'shell', 'null'), call('c2c', 'shell', '0'), item('function_call', { call_id: 'c3', name: 'x', arguments: { a: 1 } }), used({}, 13), used({}, 13),
  item('custom_tool_call', { call_id: 'c4', name: 'apply_patch', input: patch }), item('custom_tool_call', { call_id: 'c5', name: 'apply_patch', input: 'no file' }), item('custom_tool_call', { name: 'apply_patch', input: { a: 1 } }), item('custom_tool_call', { input: 5 }), item('custom_tool_call', { input: null }), item('custom_tool_call', {}),
  item('local_shell_call', { call_id: 'c6', action: { type: 'exec', command: ['ls'] } }), item('web_search_call', { action: { query: 'x' } }), item('web_search_call', {}), item('local_shell_call', { action: null }), item('function_call_output', { call_id: 'c1', output: 'out' }), item('function_call_output', { output: { content: 'x', n: 1 } }), item('custom_tool_call_output', { call_id: 'c4', output: [{ type: 'text', text: 'y' }] }), item('custom_tool_call_output', { call_id: 'c5' }), item('function_call_output', { output: null }),
  said('assistant', 'other thread'), used({ thread_id: other(9) }, 14), used({ thread_id: 5 }, 15), said('assistant', 'no id'), used({ response_id: '' }, 16), said('assistant', 'no usage'), used({ usage: null }, 17), said('assistant', 'text usage'), used({ usage: { input_tokens: '5', output_tokens: 1 } }, 18), said('assistant', 'zero'), used({ usage: { input_tokens: 0 } }, 19), item('other', {}), line('response_item', null), said('user', '\u00e9\ud83d\ude42'), said('assistant', 'last'),
);
const outputsOf = (kind: string) => [[{ type: 'text', text: 'a' }, { type: 'text', text: 'b' }], [{ type: 'text', text: 'a' }, { type: 'input_image' }, 5, null, { text: 6 }, { text: '' }, { text: 'c' }], [{ type: 'input_image' }], [], '', {}].map((value, index) => item(kind, { call_id: `o${index}`, output: value }));
const timesAndOutputs = lines(
  line('session_meta', { id: ID }), line('turn_context', { model: 'one' }), ...['  hi  ', '\n', '\ttwo\nlines\n'].map((content) => item('message', { role: 'user', content })), item('message', { role: 'assistant', content: '  yes  ' }),
  ...[null, 'no date', '2026-01-01T00:00:05', '', 5, '2026-01-01', '2026-01-01T00:00:05+02:00'].flatMap((time) => [item('message', { role: 'user', content: 'x' }, time), item('message', { role: 'assistant', content: [{ text: 'y' }] }, time)]),
  JSON.stringify({ type: 'response_item', payload: { type: 'message', role: 'user', content: 'no time' } }), ...outputsOf('function_call_output'), ...outputsOf('custom_tool_call_output'),
);
const transcripts = [null, '', ...fixtures, shape.replaceAll('\n', '\r\n'), everyItem, everyItem.trimEnd(), timesAndOutputs];
const twoAnswers = lines(said('assistant', 'first'), used(), said('assistant', 'second'), used({}, 11));
const ROLLOUT = `${TODAY}/rollout-2026-01-01T00-00-00-${ID}.jsonl`;
const withRollout = (text: string | null): Record<string, string> => (text === null ? {} : { [ROLLOUT]: text });
const pagesOf = onDisk(async (_text: string | null, maxBytes: number) => {
  const pages: unknown[] = [];
  let cursor: string | undefined;
  while (pages.length < 60) {
    const read = await transcript.readCodexTranscriptPage(ID, ROLLOUT, cursor ? { direction: 'before', cursor, maxBytes } : { direction: 'around', position: 1e9, maxBytes });
    pages.push(read.status === 'ok' ? { status: 'ok', entries: inTypeOrder(read.page.entries), start: read.page.startCursor, end: read.page.endCursor, reachedStart: read.page.reachedStart } : read);
    if (read.status !== 'ok' || read.page.reachedStart) break;
    cursor = read.page.startCursor;
  }
  return plain(pages);
});

const rollout = (time: string, id: string) => `rollout-${time}-${id}.jsonl`;
const folders = {
  [`${SESSIONS}/2025/12/31/${rollout('a', ID)}`]: 'x', [`${SESSIONS}/2025/12/31/${rollout('b', other(2))}`]: 'x', [`${SESSIONS}/2025/02/09/${rollout('a', other(2))}`]: 'x', [`${SESSIONS}/2026/01/01/${rollout('a', other(3))}.zst`]: 'x', [`${SESSIONS}/2026/01/01/${rollout('a', other(4))}`]: 'x', [`${SESSIONS}/2026/01/01/${rollout('b', other(4))}`]: 'x',
  [`${SESSIONS}/2026/01/02/${rollout('b', other(4))}`]: 'x', [`${SESSIONS}/2026/01/01/rollout-a-${other(3)}xjsonl`]: 'x', [`${SESSIONS}/2026/notes.txt`]: 'x', [`${SESSIONS}/2026/01/01/rollout-a-a+b.jsonl`]: 'x', [`${SESSIONS}/2026/01/01/rollout-a-aab.jsonl`]: 'x',
  [`${DISTRO_SESSIONS}/2026/01/01/${rollout('d', ID)}`]: 'x', [`${HOME}/hosts/host-1/.codex/sessions/0000/00/00/rollout-copy-${ID}.jsonl`]: 'x',
};
const foldersOnWindows = Object.fromEntries(Object.entries(folders).map(([file, text]) => [file.replace(HOME, 'C:/Users/dev'), text]));
const asked = [ID, other(2), other(3), other(4), 'a+b', 'none'].flatMap((id) => (['here', 'wsl', 'ssh'] as PlaceName[]).map((name): [string, PlaceName] => [id, name]));
const locate = onDisk(async (id: string, name: PlaceName) => {
  verifier.clearCodexRolloutPathCache();
  return { newest: transcript.locateCodexTranscriptFile(id, place(name)), found: await transcript.findCodexTranscriptFile(id, place(name)), recent: verifier.resolveCodexRolloutPath(id, place(name)), search: name === 'here' ? null : transcript.codexHostRolloutSearch(id, placeNamed(name)!) };
});
const stored = (name: PlaceName) => { const target = placeNamed(name); return target ? toStoredCliTarget(target) : null; };
const located = onDisk(async (id: string, name: PlaceName) => withoutWaiting(() => history.CodexSessionHistoryParser.locate({ agentSessionId: id, cwd: CWD, cliTarget: stored(name) })));

const meta = (id: string, seconds: number, more: object = {}) => `${line('session_meta', { id, cwd: CWD, timestamp: at(seconds), source: 'cli', ...more })}\n`;
const file = (id: string, time = 'a', day = '2026/01/01') => `${SESSIONS}/${day}/${rollout(time, id)}`;
const made = (id: string, seconds: number, more: object = {}, changed = seconds): Step => ['put', file(id), meta(id, seconds, more), changed];
interface Scan { steps: Step[][]; claimed?: string[][]; ranAt?: (number | null)[]; doubted?: string[][]; attempts?: number; spawned?: number; place?: PlaceName; cwd?: string; ceilingPassed?: boolean }
/** Each pass has its own files, ids of others, time of the launch and doubts. */
const scan = onDisk(async ({ steps, claimed, ranAt, doubted, attempts, spawned = 0, place: name = 'here', cwd = CWD }: Scan) => {
  let pass = 0;
  const candidates: unknown[] = [];
  const ofPass = <Value>(values: Value[]): Value => values[Math.min(pass, values.length - 1)]!;
  steps[0]?.forEach(apply);
  const { answer, waited } = await withoutWaiting(() => history.CodexSessionHistoryParser.captureSessionIdFromFilesystem({
    spawnedAt: new Date(NOW_MS + spawned * 1000), cwd, cliTarget: stored(name), maxAttempts: attempts,
    shouldContinue: () => { pass += 1; steps[pass]?.forEach(apply); return pass < steps.length; },
    ...(claimed && { claimedSessionIds: () => new Set(ofPass(claimed)) }),
    ...(ranAt && { typedLineRanAt: () => { const seconds = ofPass(ranAt); return seconds === null ? null : new Date(NOW_MS + seconds * 1000); } }),
    ...(doubted && { mayBeAnotherSessions: (candidate) => { candidates.push({ pass, id: candidate.agentSessionId, startedAt: Number(new Date(candidate.startedAt)) }); return ofPass(doubted).includes(candidate.agentSessionId); } }),
  }));
  return { answer, waited, candidates };
});
const long = 'x'.repeat(70 * 1024);
const torn = meta(ID, 5).slice(0, 60);
const scans: Scan[] = [
  { steps: [[made(ID, 5)]] }, { steps: [[]] }, { steps: [[], [], [made(ID, 5)]] }, { steps: [[made(ID, -1)]] }, { steps: [[made(ID, -1.001)]] }, { steps: [[made(ID, 30)]] }, { steps: [[made(ID, 30.001)]] }, { steps: [[made(ID, 5, {}, -30)]] }, { steps: [[made(ID, 5, {}, -31)], [made(ID, 5)]] }, { steps: [[made(ID, 5, {}, 900)]] },
  { steps: [[made(ID, 5, { cwd: '/other' })], [made(ID, 5)]] }, { steps: [[made(ID, 5, { cwd: '\\home\\dev\\project' })]] }, { steps: [[made(ID, 5, { cwd: '/home/dev/Project' })]] }, { steps: [[made(ID, 5, { cwd: 5 })]] }, { steps: [[made(ID, 5, { id: other(7) })]] }, { steps: [[made(ID, 5, { timestamp: 'no date' })]] }, { steps: [[made(ID, 5, { timestamp: '2026-01-01T00:00:05' })]] },
  { steps: [[made(ID, 5, { parent_thread_id: 'x' })]] }, { steps: [[made(ID, 5, { parent_thread_id: null })]] }, { steps: [[made(ID, 5, { source: { subagent: null } })]] }, { steps: [[made(ID, 5, { source: { other: 1 } })]] }, { steps: [[made(ID, 5, { source: { subagent: { thread_spawn: {} } } })]] },
  { steps: [[made(ID, 5), made(other(2), 6)]], claimed: [[ID]] }, { steps: [[made(ID, 5)], []], claimed: [[ID], []] }, { steps: [[made(ID, 5), made(other(2), 6)], []], doubted: [[ID, other(2)], [other(2)]] }, { steps: [[made(ID, 5)], [], []], doubted: [[ID]], claimed: [[], [ID], []] }, { steps: [[made(other(2), 6)], [made(ID, 5)]], doubted: [[other(2)], [other(2)]] },
  { steps: [[made(ID, 100)], [], []], ranAt: [null, null, 90] }, { steps: [[made(ID, 100)]], ranAt: [60] }, { steps: [[made(ID, 25)]], ranAt: [-60] }, { steps: [[made(ID, 100)]], ranAt: [90], doubted: [[]] },
  { steps: [[['put', file(ID), torn, 5]], [['put', file(ID), meta(ID, 5), 5]]] }, { steps: [[['put', file(ID), meta(ID, 5).trimEnd(), 5]]] }, { steps: [[['put', file(ID), '', 5]], [['put', file(ID), meta(ID, 5), 5]]] }, { steps: [[['put', file(ID), 'torn\n', 5]], [['put', file(ID), meta(ID, 5), 5]]] }, { steps: [[['put', file(ID), line('turn_context', {}), 5]], [['put', file(ID), meta(ID, 5), 5]]] },
  { steps: [[made(ID, 5, { base_instructions: long })]] }, { steps: [[['put', `${TODAY}/${rollout('a', ID).toUpperCase()}`, meta(ID, 5), 5]]] }, { steps: [[['put', `${TODAY}/rollout-${ID}.jsonl`, meta(ID, 5), 5]]] }, { steps: [[['put', `${TODAY}/${ID}.jsonl`, meta(ID, 5), 5]]] },
  { steps: [[['put', file(ID, 'a', '2025/12/31'), meta(ID, 5), 5]]] }, { steps: [[['put', file(ID, 'a', '2026/01/02'), meta(ID, 5), 5]]] }, { steps: [[['put', file(ID, 'a', '2026/01/03'), meta(ID, 5), 5]]] }, { steps: [[made(other(2), 6), ['put', file(ID, 'a', '2025/12/31'), meta(ID, 5), 5]]] },
  { steps: [[], [], []], attempts: 1 }, { steps: [[], [], []], attempts: 2 }, { steps: [[], [made(ID, 5)]], attempts: 2 }, { steps: [[made(ID, 5)]], attempts: 0 }, { steps: [[], [], []], spawned: -20 }, { steps: [[], [], []], spawned: -299 }, { steps: [[], [], []], spawned: -300 }, { steps: [[], [], []], spawned: -900 },
  { steps: [[made(ID, 5)]], place: 'ssh' }, { steps: [[made(ID, 5)]], place: 'wsl' },
];

const WINDOWS_CWD = 'C:\\Users\\dev\\Project';
const madeOnWindows = (cwd: string): Step => ['put', `C:/Users/dev/.codex/sessions/2026/01/01/${rollout('a', ID)}`, meta(ID, 5, { cwd }), 5];
const windowsFolders = [WINDOWS_CWD, 'c:\\users\\DEV\\project', 'C:/Users/dev/Project', 'C:\\Users\\dev\\Project\\', 'C:\\Users\\dev\\x\\..\\Project', 'C:\\Users\\dev\\Other', '/mnt/c/Users/dev/Project'];

interface Evidence { steps: Step[]; spawned?: number; claimed?: string[]; place?: PlaceName; cwd?: string }
const evidence = onDisk(({ steps, spawned, claimed, place: name = 'here', cwd = CWD }: Evidence) => {
  steps.forEach(apply);
  return history.CodexSessionHistoryParser.storeEvidence({ cwd, cliTarget: stored(name), spawnedAt: spawned === undefined ? undefined : new Date(NOW_MS + spawned * 1000), claimedSessionIds: claimed && new Set(claimed) } as never);
});
const metaOf171 = (changes: object) => { const record = JSON.parse(subagentMeta.split('\n')[1]!) as { payload: object }; return `${JSON.stringify({ ...record, payload: { ...record.payload, cwd: CWD, id: ID, timestamp: at(5), ...changes } })}\n`; };
const evidences: Evidence[] = [
  { steps: [] }, { steps: [made(ID, 5)] }, { steps: [], spawned: 0 }, { steps: [['put', TODAY, 'a file', 0]] }, { steps: [['put', TODAY, 'a file', 0]], spawned: 0 }, { steps: [made(ID, 5)], place: 'ssh' }, { steps: [made(ID, 5)], place: 'wsl' },
  ...([made(ID, 5), made(ID, -1), made(ID, -2), made(ID, 9000), made(ID, 5, {}, -31), made(ID, 5, { cwd: '/other' }), made(ID, 5, { id: other(2) }), ['put', file(ID), torn, 5], ['put', file(ID), 'x\n', 5], ['put', file(ID), metaOf171({}), 5], ['put', file(ID), metaOf171({ parent_thread_id: undefined }), 5], ['put', file(ID), metaOf171({ source: 'cli' }), 5], ['put', file(ID), metaOf171({ source: 'cli', parent_thread_id: undefined }), 5], ['put', file(ID, 'a', '2025/12/31'), meta(ID, 5), 5]] as Step[]).map((step) => ({ steps: [step], spawned: 0 })),
  { steps: [made(ID, 5)], spawned: 0, claimed: [ID] }, { steps: [made(ID, 5), made(other(2), 6)], spawned: 0, claimed: [ID] },
];

const user = (content: unknown, timestamp?: unknown) => item('message', { role: 'user', content }, timestamp);
const userLines = [
  user([{ type: 'input_text', text: 'hi' }]), `  ${user([{ text: 'a' }, { text: 5 }, null, 'x', { text: 'b' }])}\r`, user('text'), user(''), user([]), user(5), user(null), user('<environment_context>'), user('<user_instructions>x'), user(' <user_instructions>'), user('x', 'no date'), user('x', 5), user('x', '2026-01-01T00:00:05'),
  line('event_msg', { type: 'user_message', message: 'hello' }), line('event_msg', { type: 'user_message', message: 5 }), line('event_msg', { type: 'user_message', message: '<environment_context>' }), line('event_msg', { type: 'agent_message', message: 'hello' }), line('response_item', { type: 'user_message', message: 'x' }), item('message', { role: 'assistant', content: 'x' }),
  '', '  ', '[]', '5', 'x{}', '{}', '{"payload":null}', line('response_item', []), line('response_item', 'x'), line('session_meta', { type: 'message', role: 'user', content: 'x' }),
];
const submitted = (more: object = {}): SubmissionContext => ({ type: 'command-injection', text: 'review it', cwd: CWD, agentSessionId: ID, sentAt: NOW_MS, mode: 'submitted', ...more }) as SubmissionContext;
const verifications: [string | null, SubmissionContext][] = [
  [lines(user('review it')), submitted()], [lines(user(' review it\n')), submitted()], [lines(user('review it now')), submitted()], [lines(user('review it'), user('later')), submitted()], [lines(line('event_msg', { type: 'user_message', message: 'review it' })), submitted()], [lines(user('review it', at(-60))), submitted()], [lines(user('review it', at(-60))), submitted({ sentAt: NOW_MS - 60_000 })], [lines(user('review it', 'x')), submitted()], [lines('{torn', user('review it')), submitted()], [user('review it'), submitted()],
  [null, submitted()], ['', submitted()], [lines(user('review it')), submitted({ agentSessionId: undefined })], [lines(user('review it')), submitted({ agentSessionId: other(5) })], [lines(user('review it')), submitted({ cwd: undefined })], [null, submitted({ cliTarget: stored('ssh') })], [lines(user('review it')), submitted({ cliTarget: stored('wsl') })], [null, { type: 'paste' } as SubmissionContext], [lines(user('review it')), submitted({ sentAt: undefined })],
];

const spawned = (id: string, more: object = {}, spawn: object = {}) => ({ id, session_id: ID, parent_thread_id: ID, source: { subagent: { thread_spawn: { parent_thread_id: ID, depth: 1, ...spawn } } }, ...more });
const child = (number: number, more: object = {}, time = `2026-01-01T01-00-0${number}`, day = '2026/01/01', changed = 60): Step => ['put', `${SESSIONS}/${day}/${rollout(time, other(number))}`, `${line('session_meta', spawned(other(number), more))}\n${'y'.repeat(number)}`, changed];
const parent: Step = ['put', `${TODAY}/${rollout('2026-01-01T01-00-00', ID)}`, meta(ID, 5), 60];
const signature = onDisk((steps: Step[], id: string, name: PlaceName) => { resetCodexRolloutHeadsForTests(); steps.forEach(apply); return statCodexSubagentTranscripts(id, place(name)); });
const families: Step[][] = [
  [], [parent], [parent, child(2)], [parent, child(2), child(3, {}, undefined, undefined, 90.5)], [child(2)], [parent, child(2, {}, '2026-01-01T00-59-59')], [parent, child(2, {}, '2025-12-31T01-00-00', '2025/12/31')], [parent, child(2, {}, '2026-01-02T00-00-00', '2026/01/02')], [parent, child(2, {}, '2026-01-03T00-00-00', '2026/01/03')], [[...parent.slice(0, 3), 90_000] as Step, child(2, {}, '2026-01-03T00-00-00', '2026/01/03')],
  [parent, child(2, { session_id: other(9), parent_thread_id: other(9), source: { subagent: { thread_spawn: { parent_thread_id: ID } } } })], [parent, child(2, { session_id: undefined }), child(3, { session_id: undefined, parent_thread_id: other(2) })], [parent, child(2, { session_id: undefined, parent_thread_id: undefined }), child(3, { session_id: undefined, parent_thread_id: other(8) })], [parent, child(3, { session_id: undefined, parent_thread_id: other(4) }), child(4)],
  [parent, child(2, { source: 'cli' })], [parent, child(2, { source: { subagent: null } })], [parent, child(2, { source: { subagent: 'review' } })], [parent, child(2, { source: { subagent: false } })], [parent, child(2, { id: ID })], [parent, child(2, { id: '' })], [parent, child(2, { base_instructions: long })],
  [parent, ['put', `${TODAY}/${rollout('2026-01-01T01-00-02', other(2))}`, line('session_meta', spawned(other(2))), 60]], [parent, ['put', `${TODAY}/${rollout('2026-01-01T01-00-02', other(2))}.zst`, 'x', 60]], [parent, ['put', `${TODAY}/${rollout('2026-01-01T01-00-02', 'ABCDEF00-0000-4000-8000-00000000000F')}`, `${line('session_meta', spawned('x'))}\n`, 60]], [parent, ['put', `${SESSIONS}/2026/01/01x/${rollout('2026-01-01T01-00-02', other(2))}`, `${line('session_meta', spawned(other(2)))}\n`, 60]],
];

const sessionFiles = { platform: 'linux', now: NOW, files: () => ({}) };
export default {
  'codex-history-parse': { now: NOW, call: historyOf, inputs: each(chunks) },
  'codex-transcript': {
    platform: 'linux', now: NOW, files: (text: string | null) => withRollout(text),
    call: onDisk(async (_text: string | null, bytes: number | null) => {
      setParseWindowBytesForTests(bytes ?? undefined);
      const entries = await transcript.parseCodexTranscript(ID, ROLLOUT);
      setParseWindowBytesForTests();
      return plain(inTypeOrder(entries));
    }),
    // In the last one the read begins inside the first answer, so the first record is of a response that was left out.
    inputs: [...transcripts.flatMap((text) => [null, 3000, 700].map((bytes) => [text, bytes])), [twoAnswers, Buffer.byteLength(twoAnswers) - 40]] as [string | null, number | null][],
  },
  'codex-transcript-pages': { platform: 'linux', now: NOW, files: (text: string | null) => withRollout(text), call: pagesOf, inputs: [null, '', shape, backgroundSession, everyItem].flatMap((text) => [900, 100_000].map((bytes) => [text, bytes])) as [string | null, number][] },
  'codex-patch-paths': { call: transcript.patchFilePaths, inputs: each([patch, '', '*** Update File: ', '*** Update File:  a', ' *** Update File: a', '*** Update File: a\r*** Add File: b', '*** Move to: x\u2028*** Add File: y', '*** Rename File: a', '*** Update File: a\n\n\n']) },
  'codex-hook-tool-name': { call: codexHookToolName, inputs: ['shell', 'exec_command', 'write_stdin', 'apply_patch', 'local_shell', 'shell_command', 'container.exec', 'spawn_agent', 'x', '', '_list', '__a_'].flatMap((name) => [null, '', 'mcp__a', 'mcp__a__', 'mcp__', 'multi_agent_v1', 'collaboration', 'functions'].map((namespace) => [name, namespace])) as [string, string | null][] },
  'codex-turn-usage': { call: codexTurnUsage, inputs: each<unknown>([null, 5, [], {}, { input_tokens: 10, output_tokens: 2, cached_input_tokens: 4, cache_write_input_tokens: 1 }, { input_tokens: 3, cached_input_tokens: 5 }, { input_tokens: 5, cached_input_tokens: 3, cache_write_input_tokens: 4 }, { input_tokens: '5', output_tokens: null, cached_input_tokens: 2 }, { input_tokens: -5, output_tokens: 1.5 }]) },
  'codex-locate-rollout-linux': { platform: 'linux', now: NOW, files: folders, call: locate, inputs: asked },
  'codex-locate-rollout-win32': { platform: 'win32', now: NOW, files: foldersOnWindows, call: locate, inputs: asked },
  'codex-recent-folders': { platform: 'linux', files: {}, call: onDisk((name: PlaceName) => history.codexRecentSessionsDirs(place(name))), now: '2026-03-01T00:00:00.000Z', inputs: each<PlaceName>(['here', 'wsl', 'ssh']) },
  'codex-locate-running': { platform: 'linux', now: NOW, files: folders, call: located, inputs: asked },
  'codex-capture-scan': { ...sessionFiles, call: scan, inputs: each(scans) },
  'codex-store-evidence': { ...sessionFiles, call: evidence, inputs: each(evidences) },
  'codex-capture-scan-win32': { ...sessionFiles, platform: 'win32', call: scan, inputs: each(windowsFolders.map((cwd): Scan => ({ steps: [[madeOnWindows(cwd)]], cwd: WINDOWS_CWD }))) },
  'codex-store-evidence-win32': { ...sessionFiles, platform: 'win32', call: evidence, inputs: each(windowsFolders.map((cwd): Evidence => ({ steps: [madeOnWindows(cwd)], spawned: 0, cwd: WINDOWS_CWD }))) },
  'codex-user-turn': { call: verifier.extractCodexUserTurn, inputs: each(userLines) },
  'codex-command-submitted': {
    platform: 'linux', now: NOW, files: (text: string | null) => withRollout(text),
    call: onDisk((_text: string | null, context: SubmissionContext) => { clearTranscriptTailCache(); verifier.clearCodexRolloutPathCache(); return verifier.createCodexCommandInjectionVerifier()(context); }),
    inputs: verifications,
  },
  'codex-subagent-signature': { ...sessionFiles, call: signature, inputs: [...families.map((steps) => [steps, ID, 'here']), [[parent, child(2)], ID, 'wsl'], [[parent, child(2)], ID, 'ssh'], [[parent, child(2)], other(2), 'here']] as [Step[], string, PlaceName][] },
};
