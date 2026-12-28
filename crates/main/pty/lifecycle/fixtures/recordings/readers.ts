import { SessionFileManager } from '../../../../../../src/main/pty/lifecycle/session-file-manager';
import { dispatchSessionHistoryResult, type SessionHistoryReader } from '../../../../../../src/main/pty/readers/session-history-reader';
import type { StatusFileReader } from '../../../../../../src/main/pty/readers/status-file-reader';
import { oversizeAnswer, relayMcpMessage, setMcpRelayServer, type McpRelayServer } from '../../../../../../src/main/pty/readers/wsl-mcp-relay';
import { setWslTransportFailureSink } from '../../../../../../src/main/pty/readers/wsl-transport-report';
import type { SessionHistoryParseResult } from '../../../../../../src/shared/types';

const usage = {
  contextWindow: { usedPercentage: 25, usedTokens: 500, cacheTokens: 0, totalInputTokens: 500, totalOutputTokens: 50, contextWindowSize: 2000 },
  cost: { totalCostUsd: 0, totalDurationMs: 0 },
  model: { id: 'a-model', displayName: 'A model' },
};
const events = [{ ts: 1000, type: 'prompt', detail: 'go' }, { ts: 2000, type: 'idle' }];
const historyResults = [
  { usage: null, events: [], activity: null }, { usage, events: [], activity: null }, { usage: null, events, activity: null },
  { usage: null, events: [], activity: 'thinking' }, { usage: null, events: [], activity: 'idle' }, { usage, events, activity: 'thinking' },
] as SessionHistoryParseResult[];

const historyResult = (sessionId: string, result: SessionHistoryParseResult) => {
  const calls: unknown[] = [];
  const note = (name: string) => (...values: unknown[]) => { calls.push([name, ...values]); };
  dispatchSessionHistoryResult(sessionId, result, {
    onUsageUpdate: note('usage'), onEvents: note('events'), onActivity: note('activity'), onFirstTelemetry: note('first telemetry'),
  });
  return calls;
};

type FileStep = ['register', string, string | null] | ['detachPreservingFiles' | 'detachOnPtyExit' | 'detachAndDelete' | 'removeSession', string];
const fileStory = (steps: FileStep[]) => {
  let calls: string[] = [];
  const note = (name: string) => (sessionId: string) => { calls.push(`${name} ${sessionId}`); };
  const manager = new SessionFileManager(
    { detach: note('history.detach') } as unknown as SessionHistoryReader,
    { detach: note('status.detach'), detachWithoutCleanup: note('status.detachWithoutCleanup') } as unknown as StatusFileReader,
  );
  const disk = (globalThis as unknown as { portRecordFiles: { files: Map<string, unknown> } }).portRecordFiles;
  return steps.map((step) => {
    calls = [];
    if (step[0] === 'register') manager.register({ sessionId: step[1], statusOutputPath: step[2] });
    else manager[step[0]](step[1]);
    return { calls, files: [...disk.files.keys()].sort() };
  });
};
const sessionFiles = {
  '/p/s/one/settings.json': '{}', '/p/s/one/status.json': '{}', '/p/s/one/events.jsonl': '', '/p/s/one/deep/file': '',
  '/p/s/one-more/status.json': '{}', '/p/s/two/status.json': '{}', '/settings.json': '{}', '/keep': '',
};
const one: FileStep = ['register', 'one', '/p/s/one/status.json'];
const fileStories: FileStep[][] = [
  [one, ['detachAndDelete', 'one'], ['detachAndDelete', 'one']],
  [one, ['detachPreservingFiles', 'one'], ['detachAndDelete', 'one']],
  [one, ['detachPreservingFiles', 'one'], one, ['detachAndDelete', 'one']],
  [one, ['detachOnPtyExit', 'one'], ['detachAndDelete', 'one']],
  [one, ['removeSession', 'one'], ['detachAndDelete', 'one']],
  [['register', 'one', null], ['detachAndDelete', 'one']], [['register', 'one', ''], ['detachAndDelete', 'one']],
  [['register', 'one', '\\p\\s\\one\\status.json'], ['register', 'two', '/p/s/two/status.json'], ['detachAndDelete', 'one'], ['detachAndDelete', 'two']],
  [['register', 'one', '/status.json'], ['detachAndDelete', 'one']],
  [['detachPreservingFiles', 'x'], ['detachOnPtyExit', 'x'], ['detachAndDelete', 'x'], ['removeSession', 'x']],
];

interface Failure { name: string; message: string; cause?: Failure }
type Outcome = { status: number; contentType?: string; body: string } | { throws: Failure | string } | { status: number; bodyThrows: Failure };
const failed = ({ name, message, cause }: Failure): Error => Object.assign(new Error(message, cause ? { cause: failed(cause) } : {}), { name });
const answered = (outcome: Outcome) => {
  if ('throws' in outcome) throw typeof outcome.throws === 'string' ? outcome.throws : failed(outcome.throws);
  if ('bodyThrows' in outcome) return { ok: outcome.status < 300, status: outcome.status, headers: new Headers(), text: async () => { throw failed(outcome.bodyThrows); } };
  return new Response(outcome.body, { status: outcome.status, headers: outcome.contentType ? { 'Content-Type': outcome.contentType } : {} });
};

const relay = async (argument: string, body: string, server: McpRelayServer | null, outcome: Outcome, timeoutMs: number | null) => {
  const posts: unknown[] = [];
  const reports: string[] = [];
  setMcpRelayServer(() => server);
  setWslTransportFailureSink({ report: (error, options) => { reports.push(`report ${options?.tags?.stage} ${(error as Error).name}`); return true; } });
  try {
    const answer = await relayMcpMessage({
      argument, body, timeoutMs: timeoutMs ?? undefined,
      fetchImplementation: (async (url: string, init: RequestInit) => {
        posts.push([url, (init.headers as Record<string, string>)['X-Kangentic-Token'], init.body]);
        return answered(outcome);
      }) as unknown as typeof fetch,
    });
    return { answer, posts, reports };
  } finally {
    setMcpRelayServer(null);
    setWslTransportFailureSink(null);
  }
};

type RelayInput = [string, string, McpRelayServer | null, Outcome, number | null];
const URL_ONE = 'http://127.0.0.1:4100/mcp/project-1/session-1';
const REQUEST = '{"jsonrpc":"2.0","id":7,"method":"tools/list"}';
const NOTIFICATION = '{"jsonrpc":"2.0","method":"notifications/initialized"}';
const RUNNING = { baseUrl: 'http://127.0.0.1:55001/mcp', token: 'current-token' };
const RESULT = '{"jsonrpc":"2.0","id":7,"result":{}}';
const json = (body: string, status = 200): Outcome => ({ status, contentType: 'application/json', body });
const stream = (body: string): Outcome => ({ status: 200, contentType: 'text/event-stream; charset=utf-8', body });
const plain = (status: number, body = ''): Outcome => ({ status, body });
const ask = (outcome: Outcome, body = REQUEST, timeoutMs: number | null = null): RelayInput => [`token ${URL_ONE}`, body, null, outcome, timeoutMs];
const askAt = (argument: string, server: McpRelayServer | null = null): RelayInput => [argument, REQUEST, server, json(RESULT), null];
const timeout: Failure = { name: 'TimeoutError', message: 'The operation was aborted due to timeout' };
const refused: Failure = { name: 'TypeError', message: 'fetch failed', cause: { name: 'Error', message: 'connect ECONNREFUSED 127.0.0.1:4100' } };

const relayInputs: RelayInput[] = [
  // Where it posts to.
  askAt(`secret-token ${URL_ONE}`), askAt(URL_ONE), askAt(` ${URL_ONE}`), askAt(`a b ${URL_ONE}`), askAt(`token  ${URL_ONE}`), askAt(''),
  ...['https://127.0.0.1:4100/mcp/x', 'http://localhost:4100/mcp/x', 'http://192.168.1.20:4100/mcp/x', 'http://127.0.0.1:4100/admin', 'not a url',
    'http://127.0.0.1:4100/mcp', 'http://127.0.0.1:4100/mcp/../admin', 'http://127.1:4100/mcp/x', 'HTTP://127.0.0.1:4100/mcp/x', 'http://127.0.0.1/mcp/x',
    'http://127.0.0.1:4100/mcp/a%20b?caller=\u00e9#part', 'http://127.0.0.1:99999/mcp/x', 'http:\\\\127.0.0.1:4100\\mcp\\x', 'http://127.0.0.1.evil.example/mcp/x']
    .flatMap((url) => [askAt(`token ${url}`), askAt(`token ${url}`, RUNNING)]),
  askAt(`stale ${URL_ONE}?caller=abc`, RUNNING), askAt(`stale ${URL_ONE}`, { baseUrl: 'http://127.0.0.1/mcp', token: 't' }), askAt(`stale ${URL_ONE}`, { baseUrl: 'http://127.0.0.1:80/mcp', token: '' }),
  // What the server answered.
  ask(json(JSON.stringify({ jsonrpc: '2.0', id: 7, result: { text: 'two\nlines' } }, null, 2))), ask(plain(202), NOTIFICATION), ask(plain(202)), ask(plain(200, '  \n')),
  ask(json(`[${RESULT},${NOTIFICATION}]`)), ask(json('[]')), ask(json('[{"jsonrpc":"2.0"},{"id":1}]')), ask(json('{"id":7,"result":{}}')), ask(json('null')), ask(json('"2.0"')), ask(json('not json')),
  ask(json('{"jsonrpc":"2.0","id":7,"result":{"b":1.0,"10":1e21,"2":12345678901234567890,"a":-0,"c":0.1e-7,"d":"\\ud83d\\ude00","e":"\\u2028\\u00e9\\/"}}')), ask(json(`\ufeff${RESULT}`)), ask(plain(200, RESULT)),
  ask(stream(`event: message\ndata: ${NOTIFICATION}\n\nevent: message\ndata: ${RESULT}\n\n`)), ask(stream(`data:${RESULT}\r\n\r\ndata:  ${RESULT}\r\n\r\n`)),
  ask(stream('data: {"jsonrpc":"2.0",\ndata: "id":7}\n\n: ping\n\ndata: [DONE]\n\n')), ask(stream('id: 1\nretry: 5\n\n')), ask(stream(RESULT)), ask(stream(`data: ${RESULT}\r`)),
  ask({ status: 200, contentType: 'TEXT/EVENT-STREAM', body: `data: ${RESULT}\n\n` }),
  ask(json('{"jsonrpc":"2.0","error":{"code":-32700,"message":"Parse error"},"id":null}', 400)),
  ...[199 + 101, 400, 401, 403, 404, 409, 499, 500, 503, 599].flatMap((status) => [ask(plain(status)), ask(plain(status, ' boom\n'))]),
  ask(plain(500), NOTIFICATION),
  // What the caller asked.
  ...['not json', '', '[]', `[${REQUEST},${NOTIFICATION},{"jsonrpc":"2.0","id":"b","method":"x"}]`, `[${NOTIFICATION}]`, `[${REQUEST}]`, '{"id":null,"method":"x"}', '{"id":7}', '{"id":7,"method":1}',
    '{"id":"","method":""}', '{"id":1.0,"method":"x"}', '{"id":12345678901234567890,"method":"x"}', '{"id":true,"method":"x"}', 'null', '7', '[null,[1]]', '{"id":"\u00e9\\n","method":"x"}']
    .map((body) => ask(plain(500, 'boom'), body)),
  // No answer.
  ask({ throws: refused }), ask({ throws: { name: 'TypeError', message: 'fetch failed' } }), ask({ throws: { name: 'TypeError', message: 'same', cause: { name: 'Error', message: 'same' } } }),
  ask({ throws: { name: 'TypeError', message: 'fetch failed', cause: { name: 'AggregateError', message: '' } } }), ask({ throws: 'offline' }), ask({ throws: refused }, NOTIFICATION),
  ask({ throws: timeout }), ask({ throws: timeout }, REQUEST, 20), ask({ throws: timeout }, REQUEST, 1500), ask({ throws: timeout }, REQUEST, 2499),
  ask({ throws: { name: 'AbortError', message: 'aborted', cause: timeout } }), ask({ throws: { name: 'AbortError', message: 'aborted' } }), ask({ throws: { name: 'Error', message: 'x', cause: timeout } }),
  ask({ status: 200, bodyThrows: { name: 'TypeError', message: 'terminated', cause: { name: 'Error', message: 'other side closed' } } }), ask({ status: 500, bodyThrows: { name: 'TypeError', message: 'terminated' } }),
  ask({ status: 200, bodyThrows: timeout }), ask({ status: 200, bodyThrows: timeout }, REQUEST, 3000), ask({ status: 200, bodyThrows: { name: 'TypeError', message: 'terminated' } }, NOTIFICATION),
];

const answers = [
  '{"jsonrpc":"2.0","id":"call-9","result":{"content":[{"type":"image"}]}}\n', '{"jsonrpc":"2.0","method":"notifications/progress"}\n', 'not json', '', '[{"id":3},{"id":4}]\n', '[]', '[null]', 'null', '5',
  '{"id":null}', '{"id":0}', '{"id":""}', '{"id":true}', '{"id":1}\n{"id":2}\n', '\n{"id":2}', '{"id":12345678901234567890}', '[[1]]', '[{"method":"x"},{"id":4}]',
];

export const recordings = {
  'history-result': { call: historyResult, inputs: historyResults.map((result) => ['session-1', result] as [string, SessionHistoryParseResult]) },
  'session-files': { call: fileStory, inputs: fileStories.map((steps) => [steps] as [FileStep[]]), files: sessionFiles },
  'mcp-relay': { call: relay, inputs: relayInputs },
  'mcp-oversize': {
    call: (answer: string, size: number, limit: number) => oversizeAnswer(answer, size, limit),
    inputs: [...answers.map((answer) => [answer, 3_000_000, 1_000_000]), [answers[0], 511, 512], [answers[0], 1536, 2560], [answers[0], 0, 1535]] as Array<[string, number, number]>,
  },
};
