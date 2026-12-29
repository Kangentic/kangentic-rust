import { removeGeminiChat } from '../../../../../../../src/main/agent/adapters/gemini/answer-stream';
import { GeminiAdapter } from '../../../../../../../src/main/agent/adapters/gemini/gemini-adapter';
import { removeHooks } from '../../../../../../../src/main/agent/adapters/gemini/hook-manager';
import { clearDiscoveredSessionPaths, GeminiSessionHistoryParser } from '../../../../../../../src/main/agent/adapters/gemini/session-history-parser';
import { geminiSubagentDirectory, statGeminiSubagentTranscripts } from '../../../../../../../src/main/agent/adapters/gemini/subagent-usage';
import { parseGeminiTranscript, parseGeminiTranscriptWindow, readGeminiTranscriptPage } from '../../../../../../../src/main/agent/adapters/gemini/transcript-parser';
import { geminiTranscriptToolCounts, geminiTranscriptToolResultTokens, geminiTranscriptUsage, resetGeminiUsageCursorsForTests } from '../../../../../../../src/main/agent/adapters/gemini/transcript-usage';
import type { AnswerFromContextOptions, SpawnCommandOptions, TranscriptPageReadRequest } from '../../../../../../../src/main/agent/agent-adapter';
import type { AnswerStreamEvent } from '../../../../../../../src/main/agent/shared/cli-answer';
import { toStoredCliTarget, type CliPlace } from '../../../../../../../src/main/agent/shared/cli-target';
import { setParseWindowBytesForTests } from '../../../../../../../src/main/agent/shared/transcript-truncation';
import realRewind from '../../../../../../../tests/fixtures/gemini-real-rewind.jsonl';
import realSession from '../../../../../../../tests/fixtures/gemini-real-session.jsonl';
import { besideDistro, homeOf, JANUARY, linux, logging, memory, on, ssh, withCli, waiting, windows, withPrograms, wsl, type Answer, type Printed } from './computer';
import { hooked } from './hook-programs';
import { inCapabilityOrder, inEntryOrder, withToolInput } from './plain';

const NOW = '2026-01-01T00:00:00.000Z';
const ID = '7d21b8e4-5a63-4f0c-b19d-3e8a2c6f4b70';
const CHAT = 'session-2026-09-01T09-00-7d21b8e4';
const OTHER = 'session-2026-09-01T09-00-bbbbbbbb';
const line = (value: unknown) => `${JSON.stringify(value)}\n`;
const pretty = (value: unknown) => JSON.stringify(value, null, 2);
type Files = Record<string, string>;
const slashed = (path: string) => path.replaceAll('\\', '/');
const homeAt = (place: CliPlace | null) => slashed(place?.kind === 'wsl' ? place.facts.homeUnc : place?.kind === 'ssh' ? place.localHome : homeOf(process.platform));

// A conversation in all the ways a file can hold one.
const at = (second: number) => new Date(Date.UTC(2026, 9, 1, 9, 0, second)).toISOString();
const tokens = { input: 900, output: 60, cached: 500, thoughts: 20, total: 980 };
const call = (id: unknown, more: object = {}) => ({ id, name: 'read_file', args: { file_path: 'a', n: [1, null, 1.0] }, ...more });
const output = (value: unknown) => [{ functionResponse: { id: 'x', name: 'y', response: { output: value } } }];
const conversation = [
  { sessionId: ID, projectHash: '4c1e9a07', startTime: at(0), kind: 'main' }, { id: 's', timestamp: at(0), type: 'user', content: [{ text: '<session_context>\nx' }] }, { id: 'u1', timestamp: at(1), type: 'user', content: [{ text: ' Fix \u6f22' }, { text: ' it \u{1F680}\n' }, { other: 1 }, 5] }, { type: 'user', content: 'no id, no time' }, { id: '', type: 'user', timestamp: 'never', content: ' empty id ' }, { id: 'u2', type: 'user', content: '  ' }, { id: 'u3', type: 'user', content: 5 },
  { id: 'g1', timestamp: at(5), type: 'gemini', model: 'gemini-2.5-pro', content: '', tokens: { input: 10, output: 1 } }, { id: 'g1', timestamp: at(5), type: 'gemini', model: 'gemini-2.5-pro', content: ' Found it.\n', thoughts: [{ subject: ' S ', description: ' D ' }, { subject: 'only' }, { description: 'text' }, {}, null, { subject: 5 }], tokens, toolCalls: [call('c1', { status: 'success', result: output('caf\u00e9') }), call('c2'), call('c3', { status: 'error', resultDisplay: 'failed' }), call('c4', { status: 'cancelled' }), call('c5', { status: 'executing', args: undefined }), call(5, { name: 5, resultDisplay: { diff: 'x' } }), null, 'x', call('c6', { result: null, resultDisplay: null }), call('c7', { result: [{ functionResponse: { response: { output: { b: 1, '2': 0 } } } }, { functionResponse: { response: { error: 'e' } } }, 5] }), call('c8', { result: 'text', status: 'success' })] },
  { id: 'g2', timestamp: at(9), type: 'gemini', content: [{ text: 'a list' }, { text: ' of parts ' }], tokens: 'x', model: 5 }, { type: 'gemini', content: 'no id' }, { type: 'gemini', id: 'g3', content: ' ', thoughts: 'x', toolCalls: {} }, { type: 'info', id: 'i', content: 'info' }, { $set: { lastUpdated: 'x' } }, { $set: { messages: [{ type: 'user', content: 'seed' }, { type: 'gemini', id: 'seeded', content: 'seeded', timestamp: at(12) }, 5] } }, 5, [1], null, 'text',
  { $patch: { id: 'g1', toolCalls: [{ id: 'c2', result: output('late') }, { id: 'none', result: 1 }, { id: 'c5' }], updates: [{ id: 'g2', content: 'replaced' }, { id: 'unknown', toolCalls: [{ id: 'far', result: output('kept') }, { result: 1 }, 5] }, { id: '' }, 5] } }, { $patch: { removeIds: ['u3', 5, 'none'], orderIds: ['u1', 5, 'none'] } }, { $patch: { id: 'gone', toolCalls: [{ id: 'p1', result: output('one') }] } }, { id: 'half', type: 'user', content: 'half \ud83d', timestamp: at(20) }, { id: 'last', type: 'gemini', content: 'The end', timestamp: at(21), tokens: { input: 5, cached: 9, output: 1 } },
].map(line).join('') + 'not json\n\n';
const rewound = conversation + [{ $rewindTo: 'g2' }, { id: 'after', type: 'user', content: 'after', timestamp: at(30) }].map(line).join('');
const cleared = conversation + [{ $rewindTo: 'unknown' }, { id: 'after', type: 'user', content: 'after', timestamp: at(30) }].map(line).join('');
const legacy = JSON.stringify({ sessionId: ID, startTime: at(0), messages: [{ type: 'user', content: 'no id' }, { id: 'g1', type: 'gemini', timestamp: at(1), content: 'answer', tokens, toolCalls: [call('c1', { result: output('x') })] }, 5] });
/** Patches with no updates, of ids that are no text, and of an order that names a message twice. */
const patched = [
  { id: 'a', type: 'gemini', content: 'first', tokens, toolCalls: [call(5), call(undefined), call('t')] }, { id: 'b', type: 'user', content: 'second' }, { id: 'c', type: 'user', content: 'third' }, { type: 'gemini', content: 'no id', tokens }, { type: 'gemini', content: 'no id', tokens },
  { $patch: { id: 'b', content: 'changed', updates: [] } }, { $patch: { id: 'a', content: null, toolCalls: [{ id: 5, result: output('five') }, { result: output('no id') }, { id: 't', result: output('t') }], removeIds: ['c', 'c'], orderIds: ['b', 'a', 'b'] } }, { id: 'd', type: 'user', content: 'fourth' }, { $patch: { orderIds: ['d', 'a', 'none', 'd'] } },
].map(line).join('');
const texts: (string | null)[] = [null, '', '\n\n', realSession, realRewind, conversation, conversation.replaceAll('\n', '\r\n'), conversation.slice(0, -40), rewound, cleared, legacy, `${legacy}\n`, JSON.stringify(JSON.parse(legacy), null, 2), '{"messages":5}', '{"messages":[1}', line({ type: 'user', content: 'x'.repeat(5000) }) + conversation, `${JSON.stringify({ messages: [{ type: 'user', content: 'y'.repeat(5000) }] })}`, patched];
/** Times that name no zone. */
const unzoned = line({ id: 'u', type: 'user', content: 'x', timestamp: '2026-10-01T09:00:00' }) + line({ id: 'g', type: 'gemini', content: 'y', timestamp: '2026-10-01' });
const FILE = '/s/chat.jsonl';
const oneFile = (text: string | null): Files => (text === null ? { '/s/x': '' } : { [FILE]: text });
const shown = (entries: Parameters<typeof inEntryOrder>[0][]) => entries.map(inEntryOrder).map(withToolInput);
const withWindow = async <Result>(bytes: number | null, work: () => Promise<Result>) => {
  setParseWindowBytesForTests(bytes ?? undefined);
  try {
    return await work();
  } finally {
    setParseWindowBytesForTests();
  }
};
const whole = on((_text: string | null, bytes: number | null) => withWindow(bytes, async () => shown(await parseGeminiTranscript('c-1', FILE))));
const inWindows = on(async (_text: string | null, windows: [number, number][]) => {
  const answers = [];
  for (const [start, bytes] of windows) {
    const { entries, ...rest } = await parseGeminiTranscriptWindow('c-1', FILE, start, bytes);
    answers.push({ entries: shown(entries), ...rest });
  }
  return answers;
});
const inPages = on(async (_text: string | null, requests: TranscriptPageReadRequest[]) => {
  const pages = [];
  for (const request of requests) {
    const answer = await readGeminiTranscriptPage('c-1', FILE, request);
    pages.push(answer.status === 'ok' ? { ...answer, page: { ...answer.page, entries: answer.page.entries.map(withToolInput) } } : answer);
  }
  return pages;
});
const requestsFor = (text: string | null): TranscriptPageReadRequest[] => {
  const size = Buffer.byteLength(text ?? '');
  return [
    { direction: 'before', cursor: `j:${size}`, maxBytes: 900 }, { direction: 'after', cursor: 'j:0', maxBytes: 900 }, { direction: 'around', position: Math.floor(size / 2), maxBytes: 900 }, { direction: 'around', maxBytes: 900 }, { direction: 'after', cursor: 'x', maxBytes: 900 }, { direction: 'after', cursor: 'j:0', maxBytes: 1_000_000 },
  ];
};
const lineStarts = (text: string | null) => [...Buffer.from(text ?? '').entries()].filter(([, byte]) => byte === 0x0a).map(([index]) => index + 1);
const windowsFor = (text: string | null): [number, number][] => [[0, 1_000_000], [0, 700], ...lineStarts(text).filter((_, index) => index % 4 === 1).map((start): [number, number] => [start, 900]), [3, 1500], [1_000_000, 100]];

// What the calls and the tokens of it add up to.
type Between = [since: number | null, until: number | null];
const second = (value: number) => Date.UTC(2026, 9, 1, 9, 0, value);
const betweens: Between[] = [[null, null], [second(5), second(6)], [second(6), null], [null, second(5)], [second(0), second(60)]];
const totals = on(async (text: string | null, name: string, betweens: Between[], ...more: string[]) => {
  resetGeminiUsageCursorsForTests();
  const answers = [];
  for (const [index, next] of [text, ...more].entries()) {
    if (index > 0 && next !== null) memory().files.set(name, Buffer.from(next));
    const windows = [];
    for (const [since, until] of betweens) windows.push([await geminiTranscriptToolCounts(name, since, until), await geminiTranscriptToolResultTokens(name, since, until)]);
    answers.push({ usage: await geminiTranscriptUsage(name), windows });
  }
  return answers;
});
type Totals = Parameters<typeof totals>;
const totalFiles = (text: string | null, name: string): Files => (text === null ? { '/s/x': '' } : { [name]: text });

// Where a session's chat is, for each way the app asks.
const chatAt = (root: string, folder: string, name: string) => `${root}/.gemini/tmp/${folder}/chats/${name}`;
const brief = [conversation.split('\n')[2], conversation.split('\n')[8]].join('\n') + '\n';
const placed = (root: string): Files => ({ [chatAt(root, 'shop', `${CHAT}.jsonl`)]: brief, [chatAt(root, 'shop', `${OTHER}.json`)]: legacy, [chatAt(root, 'moved', `${CHAT}.jsonl`)]: line({ id: 'u', type: 'user', content: 'moved' }), [chatAt(root, 'odd', 'session-plain id.jsonl')]: '', [chatAt(root, 'odd', 'session-a-longer-id.jsonl')]: brief, [chatAt(root, 'shop', `${ID}/one.jsonl`)]: 'four', [chatAt(root, 'shop', `${ID}/two.jsonl`)]: 'sixsix', [chatAt(root, 'shop', `${ID}/notes.txt`)]: 'x', [chatAt(root, 'moved', `${ID}/three.jsonl`)]: 'x', [chatAt(root, 'odd', 'x/readme')]: '' });
const allPlaces = (): Files => Object.assign({}, ...[null, ...(process.platform === 'win32' ? [wsl(), ssh] : [])].map((place) => placed(homeAt(place))));
const page: TranscriptPageReadRequest = { direction: 'after', cursor: 'j:0', maxBytes: 65_536 };
type Look = [id: string, cwd: string, place: CliPlace | null, reported: string | null];
const looks = (cwds: string[], places: (CliPlace | null)[], root: (place: CliPlace | null) => string): Look[] => places.flatMap((place) => [
  ...[ID, 'bbbbbbbb-1', '', 'plain id', 'a-longer-id', 'x'].flatMap((id) => cwds.map((cwd): Look => [id, cwd, place, null])),
  ...[chatAt(root(place), 'moved', `${CHAT}.jsonl`), chatAt(root(place), 'moved', `${OTHER}.jsonl`), chatAt(root(place), 'gone', `${CHAT}.jsonl`), 'relative.jsonl', ''].flatMap((reported) => [cwds[0], '/nowhere'].map((cwd): Look => [ID, cwd, place, reported])),
]);
const reads = on(async (...[id, cwd, place, reported]: Look) => {
  resetGeminiUsageCursorsForTests();
  clearDiscoveredSessionPaths();
  const gemini = new GeminiAdapter();
  const { result: located, waits } = await waiting(() => gemini.locateSessionHistoryFile(id, cwd, place, reported));
  const parsed = await gemini.parseTranscript(id, cwd, place, reported);
  const window = await gemini.parseTranscriptWindow(id, cwd, 0, 1500, undefined, place, reported);
  const paged = await gemini.readTranscriptPage(id, cwd, page, place, reported);
  const input = { agentSessionId: id, cwd, place, transcriptPath: reported };
  return {
    located, waits, parsed: [parsed.sourcePath, parsed.entries.length], window: [window.sourcePath, window.entries.length, window.nextByteOffset, window.totalBytes, window.firstByteOffset, window.endByte], page: paged.status === 'ok' ? paged.page.entries.length : paged,
    usage: await gemini.transcriptUsage(input), counts: await gemini.transcriptToolCounts({ ...input, sinceMs: second(5), untilMs: second(6) }), tokens: await gemini.transcriptToolResultTokens(input), withoutId: await gemini.transcriptUsage({ transcriptPath: reported, cwd }), withoutFolder: await gemini.transcriptUsage({ agentSessionId: id, place, transcriptPath: reported }),
    subagents: [geminiSubagentDirectory(id, cwd, place, reported), statGeminiSubagentTranscripts(id, cwd, place, reported)],
  };
}, { fileTime: JANUARY });

// The session of a launch, by the start its chat names. Every file has one time: 2026-01-01.
const START = '2026-01-01T00:00:10.000Z';
const header = (sessionId: unknown, startTime: unknown) => ({ sessionId, startTime, projectHash: 'x' });
const starts: Record<string, Files> = {
  empty: { other: '' }, jsonl: { 'session-a.jsonl': line(header(ID, START)) + line({ type: 'user' }) }, crlf: { 'session-a.jsonl': `${line(header(ID, START)).trim()}\r\n{}` }, legacy: { 'session-a.json': pretty({ ...header(ID, START), messages: [] }) }, late: { 'session-a.jsonl': line(header(ID, '2026-01-01T00:01:00.000Z')) }, early: { 'session-a.jsonl': line(header(ID, '2025-12-31T23:59:00.000Z')) }, edges: { 'session-a.jsonl': line(header('a', '2025-12-31T23:59:29.999Z')), 'session-b.jsonl': line(header('b', '2026-01-01T00:00:30.001Z')), 'session-c.jsonl': line(header('c', '2026-01-01T00:00:30.000Z')) },
  names: { 'a.jsonl': line(header('a', START)), 'session-b.txt': line(header('b', START)), 'session-c.jsonlx': line(header('c', START)), 'Session-d.json': line(header('d', START)) }, broken: { 'session-a.jsonl': '{', 'session-b.jsonl': '', 'session-c.jsonl': line([1]), 'session-d.jsonl': line(header(5, START)), 'session-e.jsonl': line(header('e', 'never')), 'session-f.jsonl': line(header('', START)) },
};
const capture = (fileTime: number) => on(async (_name: string, spawnedAt: number, place: CliPlace | null, isPatient?: boolean) => {
  clearDiscoveredSessionPaths();
  const cliTarget = toStoredCliTarget(place) ?? null;
  const given = { cwd: '/work/Shop', cliTarget, ...(isPatient ? {} : { maxAttempts: 2 }) };
  return logging(() => waiting(async () => {
    const id = await GeminiSessionHistoryParser.captureSessionIdFromFilesystem({ ...given, spawnedAt: new Date(spawnedAt) });
    const located = id === null ? null : [await GeminiSessionHistoryParser.locate({ ...given, agentSessionId: id }), await GeminiSessionHistoryParser.locate({ ...given, agentSessionId: id })];
    return [id, located];
  }));
}, { fileTime });

const TMP = '/home/dev/.gemini/tmp';
const captured = (name: string, _spawnedAt: number, place: CliPlace | null): Files => (name === 'none' ? { '/x': '' } : Object.fromEntries(Object.entries(starts[name]).map(([file, text]) => [`${place?.kind === 'wsl' ? `${homeAt(place)}/.gemini/tmp` : TMP}/shop/chats/${file}`, text])));
type Capture = [name: string, spawnedAt: number, place: CliPlace | null, isPatient?: boolean];

// Whether a conversation is gone for good.
type Gone = [reported: string[], left: string[], place?: CliPlace];
const gone: Gone[] = [
  [[`${TMP}/shop/chats/${CHAT}.jsonl`], [`${TMP}/other/chats/${OTHER}.jsonl`]], [[`${TMP}/shop/chats/${CHAT}.jsonl`], [`${TMP}/shop/chats/${CHAT}.jsonl`]], [[`${TMP}/old/chats/${CHAT}.jsonl`], [`${TMP}/shop/chats/session-other-7d21b8e4.jsonl`]], [[`${TMP}/shop/chats/${CHAT}.jsonl`], [`${TMP}/other/chats/${CHAT}.json`]], [[], [`${TMP}/other/x`]], [[`chats/${CHAT}.jsonl`, `${TMP}/shop/chats/${OTHER}.jsonl`], [`${TMP}/other/x`]], [['x', `${TMP}/shop/chats/${CHAT}.jsonl`], [`${TMP}/bin/x`, `${TMP}/file`]],
  [[`${TMP}/shop/chats/${CHAT}.jsonl`], ['/elsewhere']], [[`${TMP}/shop/talks/${CHAT}.jsonl`], [`${TMP}/other/x`]], [[`/home/dev/.gemini/things/shop/chats/${CHAT}.jsonl`], ['/home/dev/.gemini/things/other/x']], [['/a/b.jsonl', `${TMP}/shop/chats/${CHAT}.jsonl`], [`${TMP}/other/x`]], [[`${TMP}/shop/chats/${CHAT}.jsonl`], Array.from({ length: 40 }, (_, index) => `${TMP}/p${String(index).padStart(2, '0')}/chats/${index === 35 ? CHAT : OTHER}.jsonl`)],
  [[`${TMP}/shop/chats/${CHAT}.jsonl`], [`${TMP}/shop/chats`, `${TMP}/other/chats/${OTHER}.jsonl`]],
];
const DISTRO_TMP = '//wsl.localhost/Ubuntu/home/dev/.gemini/tmp';
const goneInDistro = (): Gone[] => [OTHER, CHAT].flatMap((left) => ['shop', 'other'].map((project): Gone => [[`${TMP}/shop/chats/${CHAT}.jsonl`], [`${DISTRO_TMP}/${project}/chats/${left}.jsonl`], wsl()]));
const isGone = (cwd: string) => on((reportedPaths: string[], _left: string[], place?: CliPlace) => new GeminiAdapter().proveConversationGone({ agentSessionId: ID, reportedPaths, cwd, place }));
const leftFiles = (_reported: string[], left: string[]) => Object.fromEntries(left.map((file) => [file, '']));

// The hooks, the server and the exclude list of a launch.
const own = (event: string) => ({ name: `kangentic-${event}`, type: 'command', command: `node event-bridge.cjs ../.kangentic/e.jsonl ${event}` });
const users = { name: 'mine', type: 'command', command: './notify.sh' };
const saved = pretty({ theme: 'dark', hooks: { AfterAgent: [{ matcher: '*', hooks: [users, own('idle')] }, { matcher: '*', hooks: [users] }], Extra: [] }, mcpServers: { mine: { command: 'x' }, kangentic: { httpUrl: 'old' } }, last: 1 });
const settingsTexts = [
  null, '', '{', '[]', '"text"', '{}', saved, pretty({ hooks: 'ab', mcpServers: ['x'] }), pretty({ hooks: null, mcpServers: null }), pretty({ hooks: [], mcpServers: 'ab' }), pretty({ hooks: { AfterAgent: [{ hooks: [own('idle')] }] }, mcpServers: { kangentic: 1 } }), '{"10":1,"b":2,"1":3,"big":12345678901234567890,"n":1e21,"\\u00e9":"\\ud83d\\ude00"}', '// comment\n{"a":1}',
];
const options = (more: Partial<SpawnCommandOptions>): SpawnCommandOptions => ({ agentPath: '/usr/bin/gemini', taskId: 't', cwd: '/p', permissionMode: 'default', ...more }) as SpawnCommandOptions;
const elsewhere = (place: CliPlace | null): Partial<SpawnCommandOptions> => (place ? { cliTarget: { ...place, linuxCliPath: '/home/dev/my bin/gemini' } as SpawnCommandOptions['cliTarget'] } : {});
const build = on((given: Partial<SpawnCommandOptions>, place: CliPlace | null) => hooked(() => logging(() => {
  const gemini = new GeminiAdapter();
  const all = options({ ...given, ...elsewhere(place) });
  return { command: gemini.buildCommand(all), env: gemini.buildEnv(all) };
})));
type Build = [given: Partial<SpawnCommandOptions>, place: CliPlace | null, settings: string | null];
const directories = ['/a', '/b c', "/it's", 'C:\\', 'C:\\x y\\'];
const launches: Partial<SpawnCommandOptions>[] = [
  {}, ...(['plan', 'dontAsk', 'acceptEdits', 'auto', 'bypassPermissions'] as const).map((permissionMode) => ({ permissionMode })), { sessionId: ID }, { sessionId: 'a b', resume: true, prompt: 'go' }, { sessionId: '', resume: true }, { resume: true, nonInteractive: true }, { nonInteractive: true, prompt: 'go' }, { prompt: '' }, { model: ' gemini-2.5-pro ', effort: 'high' }, { model: '  ' }, { model: 'a b' }, { readableDirectories: directories, model: 'm', prompt: 'x' }, { agentPath: "C:\\Program Files\\it's\\gemini.exe" },
  { prompt: 'Fix the "login" page\nand `this` $HOME 100% it\'s \\ done!' }, { nonInteractive: true, prompt: '"q"' },
  { readableDirectories: ['/a', '/b', '/c', '/d', '/e', '/f', '/g'], prompt: 'x' }, { prompt: '--yolo' }, { nonInteractive: true, prompt: '--yolo' },
];
const shells = [undefined, '', 'bash', 'powershell', 'cmd', 'fish', 'nu', 'C:\\Program Files\\Git\\bin\\bash.exe', 'wsl -d Ubuntu'];
const builds = launches.flatMap((given) => shells.map((shell): Build => [shell === undefined ? given : { ...given, shell }, null, null]));
const session = '/p/.kangentic/sessions/r9';
const events = { eventsOutputPath: `${session}/events.jsonl` };
const server = { mcpServerEnabled: true, mcpServerUrl: 'http://127.0.0.1:4100/mcp/p/s', mcpServerToken: 'secret' };
const sessions: Partial<SpawnCommandOptions>[] = [
  events, { ...events, ...server }, { ...events, ...server, mcpServerEnabled: undefined }, { ...events, ...server, mcpServerEnabled: false }, { ...events, ...server, mcpServerToken: '' }, { ...events, ...server, mcpServerUrl: 'http://127.0.0.1:4100/mcp/p' }, server, { ...server, mcpServerUrl: '' }, { statusOutputPath: `${session}/status.json` }, { ...events, ...server, projectRoot: '/root' }, { ...events, projectRoot: '', model: 'm', prompt: 'x', permissionMode: 'plan' }, { ...events, eventsOutputPath: '' },
];
const rootSettings = pretty({ from: 'project', mcpServers: { shared: 1 } });
/** Hooks as a list, and hooks that are not in Gemini's shape. */
const oddHooks = [[[]], [[{ hooks: [own('idle')] }]], [[{ hooks: [own('idle')] }], [{ hooks: [users] }, { hooks: [own('idle')] }], []], [[{ hooks: [own('idle')] }], 5], [[null]], { AfterAgent: [null] }, { AfterAgent: [{ hooks: [null] }] }].map((hooks) => pretty({ hooks, mcpServers: { kangentic: {} } }));
/** The user's settings, and a repository to exclude the app's files in. */
const ownFiles = (_given: Partial<SpawnCommandOptions>, _place: CliPlace | null, settings: string | null): Files => {
  const [cwd, root] = process.platform === 'win32' ? ['C:/shop', 'C:/root'] : ['/p', '/root'];
  return { [`${cwd}/.git/HEAD`]: 'x', [`${cwd}/.git/info/exclude`]: '# mine', [`${root}/.gemini/settings.json`]: rootSettings, ...(settings === null ? {} : { [`${cwd}/.gemini/settings.json`]: settings }) };
};
const inside = (given: Partial<SpawnCommandOptions>): Partial<SpawnCommandOptions> => ({ cwd: 'C:\\shop', ...Object.fromEntries(Object.entries(given).map(([name, value]) => [name, value === '/root' ? 'C:\\root' : typeof value === 'string' && value.startsWith('/p') ? `C:\\shop${value.slice(2).replaceAll('/', '\\')}` : value])) });
const mirrored = (place: CliPlace): CliPlace => (place.kind === 'wsl' ? { ...place, facts: { ...place.facts, networkingMode: 'mirrored' } } : place);

// Starts and ends sessions. `ready` asks git about the settings first, as each launch of the app does.
type Step = { ready: string } | { start: string; cwd: string; root?: string; mcp?: boolean } | { end: string | null; cwd: string } | { write: string; text: string };
const life = on((steps: Step[], git: string) => hooked(() => withPrograms((): Answer => (git === 'untracked' ? { exitCode: 1 } : git === 'missing' ? { missing: true } : { stdout: git }), async () => {
  const gemini = new GeminiAdapter();
  for (const step of steps) {
    if ('ready' in step) await gemini.ensureTrust(step.ready);
    else if ('start' in step) gemini.buildCommand(options({ cwd: step.cwd, ptySessionId: step.start, projectRoot: step.root, ...(step.mcp ? server : { eventsOutputPath: `/p/.kangentic/sessions/${step.start}/events.jsonl` }) }));
    else if ('write' in step) memory().files.set(step.write, Buffer.from(step.text));
    else gemini.removeHooks(step.cwd, step.end ?? undefined);
  }
})));
const start = (name: string, cwd = '/p', more: object = {}): Step => ({ start: name, cwd, ...more });
const end = (name: string | null, cwd = '/p'): Step => ({ end: name, cwd });
const lives: [Step[], string][] = [
  [[start('one'), start('two'), end('one')], ''], [[start('one'), start('two'), end('one'), end('one'), end('two')], ''], [[start('one'), start('two', '/q'), end('one')], ''], [[start('one', '/p', { mcp: true }), start('two'), end('two')], ''], [[start('one', '/p', { mcp: true }), end('one')], ''], [[end('none'), end(null)], ''], [[{ write: '/p/.gemini/settings.json', text: saved }, end(null)], ''], [[{ write: '/p/.gemini/settings.json', text: saved }, start('one'), end('one', '/p/')], ''],
  // The user edits the settings between two starts.
  [[{ write: '/p/.gemini/settings.json', text: saved }, start('one'), { write: '/p/.gemini/settings.json', text: pretty({ from: 'the user', theme: 'light' }) }, start('two')], ''],
  ...['x\n', '', 'untracked', 'missing'].flatMap((git): [Step[], string][] => [[[{ write: '/w/.gemini/settings.json', text: pretty({ from: 'worktree' }) }, { ready: '/w' }, start('one', '/w', { root: '/root' })], git], [[{ ready: '/w' }, start('one', '/w', { root: '/root' })], git]]),
];

// Who trusts a folder.
type Trust = [folder: string, place: CliPlace | null, trusted: string | null];
const trusts = (folder: string, places: (CliPlace | null)[]): Trust[] => {
  const path = slashed(folder);
  const parent = path.slice(0, path.lastIndexOf('/'));
  const texts = [
    null, '{', '[]', 'null', '{}', ...['TRUST_FOLDER', 'TRUST_PARENT', 'DO_NOT_TRUST', 'other', 5].flatMap((level) => [JSON.stringify({ '/other': 'DO_NOT_TRUST', [path]: level, '5': 'TRUST_FOLDER' }), JSON.stringify({ [parent]: level, z: 1 })]), ...[['DO_NOT_TRUST'], [['TRUST_PARENT']], ['other'], ['TRUST_FOLDER', 1], []].map((level) => JSON.stringify({ [path]: level })), JSON.stringify({ [folder]: 'TRUST_FOLDER', [`${path}/`]: 'TRUST_FOLDER', [path.toLowerCase()]: 'TRUST_FOLDER', [`${path}x`]: 'TRUST_FOLDER', '/mnt/c/Shop/App/': 'TRUST_FOLDER', '/home/dev/shop/x': 'TRUST_PARENT' }),
    JSON.stringify({ [`${parent}/Ap`]: 'TRUST_FOLDER' }), JSON.stringify({ [parent]: 'TRUST_FOLDER', [path]: 'other' }), JSON.stringify({ '': 'TRUST_FOLDER' }), JSON.stringify({ '/mnt/c/shop': 'TRUST_FOLDER', '/mnt/c/Shop': 'DO_NOT_TRUST' }),
  ];
  return places.flatMap((place) => [...texts.map((text): Trust => [folder, place, text]), ...[`${path}/`, `${folder}2`, path.toLowerCase()].map((name): Trust => [name, place, texts[texts.length - 5]])]);
};
const trust = (action: 'ensure' | 'remove') => on(async (folder: string, place: CliPlace | null, _trusted: string | null) => { const gemini = new GeminiAdapter(); await (action === 'ensure' ? gemini.ensureTrust(folder, place) : gemini.onWorktreeRemoved(folder, place)); });
const trustFiles = (_folder: string, place: CliPlace | null, trusted: string | null): Files => ({ [`${homeAt(place)}/x`]: '', ...(trusted === null ? {} : { [`${homeAt(place)}/.gemini/trustedFolders.json`]: trusted }) });

// A project that moved. The recorder cannot rename a folder, so a name that changes has none here.
type Move = [before: string, after: string, files: Files];
const moves = (system: string): Move[] => {
  const here = (posix: string, win32: string) => (system === 'win32' ? win32 : posix);
  const [before, after, renamed] = [here('/shop/App', 'C:\\Shop\\App'), here('/new/App', 'C:\\New\\App'), here('/new/Other', 'C:\\New\\Other')];
  const user = `${slashed(homeOf(system))}/.gemini`;
  const worktree = here('/.kangentic/worktrees/One', '\\.kangentic\\worktrees\\One');
  const registry = (projects: unknown, more: object = {}): Files => ({ [`${user}/projects.json`]: pretty({ version: 1, projects, ...more }) });
  const trusted = (value: unknown): Files => ({ [`${user}/trustedFolders.json`]: typeof value === 'string' ? value : JSON.stringify(value) });
  const marker = (slug: string, text: string): Files => ({ [`${user}/tmp/${slug}/.project_root`]: text, [`${user}/history/${slug}/.project_root`]: text });
  const styles = [before, slashed(before), before.toLowerCase(), slashed(before).toLowerCase(), `${before}${here('/', '\\')}`];
  return [
    [before, after, {}], ...styles.map((style): Move => [before, after, { ...registry({ [style]: 'app', '/other': 'other' }), ...marker('app', `${style}\n`) }]), ...styles.map((style): Move => [before, after, trusted({ [style]: 'TRUST_FOLDER', [`${style}2`]: 'TRUST_PARENT', '4': 'x' })]),
    [before, after, { ...registry({ [before]: 'app', [before + worktree]: 'one', [`${before}2`]: 'app2', bad: 5 }), ...marker('app', before), ...marker('one', ` ${before + worktree} \n`) }], [before, after, { ...registry({ [before]: 'app', [after]: 'app-1' }), ...marker('app', before) }], [before, after, marker('app', '/elsewhere')], [before, after, marker('app', '')], [before, after, registry({ [before]: '' })], ...['{', '[]', '{}', '{"projects":[]}'].map((text): Move => [before, after, { [`${user}/projects.json`]: text, ...marker('app', before) }]),
    [before, renamed, { ...registry({ [before]: 'app' }), ...marker('app', before), [`${user}/tmp/other/x`]: '' }], [before, renamed, registry({ [before]: 'app' })], [before, renamed, { ...registry({ [before]: 'app' }), [`${user}/history/other/x`]: '' }], ...['{', '[]', {}, { '/other': 'TRUST_FOLDER' }, { [before]: 'TRUST_FOLDER', [after]: 'DO_NOT_TRUST' }, { [slashed(before)]: 'TRUST_FOLDER', [before]: 'TRUST_PARENT', [before + worktree]: 5 }].map((value): Move => [before, after, trusted(value)]), [before, before, trusted({ [before]: 'TRUST_FOLDER' })],
  ];
};
const move = on((before: string, after: string, _files: Files) => logging(() => new GeminiAdapter().onProjectRelocated(before, after)));

// What the CLI says about itself, and the models of the chats.
const helps: Answer[] = [
  { stdout: '  -m, --model  Model  [string]' }, { stdout: '--model <name>' }, { stdout: '-m <x>' }, { stdout: '-m Model' }, { stdout: '--model 5\n-m, --x' }, { stdout: '--model\n\n  <x>' }, { stdout: '' }, { stdout: '', stderr: '--model <x>' }, { exitCode: 1 }, { missing: true }, { timedOut: true },
];
const used = (root: string): Files => ({
  [chatAt(root, 'a', 'session-1.jsonl')]: line({ sessionId: 'x' }) + line({ type: 'gemini', model: 'gemini-2.5-pro' }) + line({ messages: [{ model: 'in-list' }, 5, { model: '' }] }) + '{"model":"torn', [chatAt(root, 'a', 'session-2.json')]: pretty({ model: 'top', messages: [{ type: 'gemini', model: 'gemini-2.5-flash' }, { model: 'gemini-2.5-pro' }] }), [chatAt(root, 'a', 'other.jsonl')]: line({ model: 'never' }), [chatAt(root, 'b', 'session-1.json')]: '{', [chatAt(root, 'b', 'session-2.json')]: '', [chatAt(root, 'b', 'session-3.json')]: '[{"model":"in-array"}]', [`${root}/.gemini/tmp/c/logs.json`]: '{"model":"never"}', [chatAt(root, 'd', 'session-1.jsonl')]: line({ model: '\u00c9' }) + line({ model: 'Z' }) + line({ model: 5 }) + line({ messages: 5 }),
});
const discover = on((_used: boolean, help: Answer, cliPath: string) => withPrograms(() => help, async () => inCapabilityOrder(JSON.parse(JSON.stringify(await new GeminiAdapter().discoverCapabilities(cliPath))))));
const discoveries = (cliPath: string) => [true, false].flatMap((has) => helps.map((help): [boolean, Answer, string] => [has, help, cliPath]));

// A question asked without a terminal. Its chat is removed after the run.
interface Asked { model?: string; listens?: boolean; inDistro?: boolean; runDirectory?: string }
const said = line({ type: 'init' }) + line({ type: 'message', role: 'assistant', content: 'Look.' }) + line({ type: 'tool_use', tool_name: 'read_file' }) + line({ type: 'message', role: 'assistant', content: ' Because. ' }) + line({ type: 'result', status: 'success' });
const ask = on((asked: Asked, printed: Printed) => {
  const heard: AnswerStreamEvent[] = [];
  const { model, listens, inDistro, runDirectory } = asked;
  const [cli, folder, home] = inDistro ? ['\\\\wsl.localhost\\Ubuntu\\usr\\bin\\gemini', 'C:\\Shop', '//wsl.localhost/Ubuntu/home/dev'] : ['/usr/bin/gemini', '/Shop', '/home/dev'];
  const run = () => withCli(printed, async () => {
    try {
      return { answer: await new GeminiAdapter().answerFromContext('Why?\n', cli, folder, model, { runDirectory, ...(listens ? { onEvent: (event) => { heard.push(event); } } : {}) } as AnswerFromContextOptions), events: heard };
    } catch (error) {
      return { failed: (error as Error).message, events: heard };
    }
  }, (args) => {
    memory().files.set(chatAt(home, 'Shop', `session-x-${args[args.indexOf('--session-id') + 1].slice(0, 8)}.jsonl`), Buffer.from('x'));
    return {};
  });
  return inDistro ? besideDistro(run).then(({ result, relays }) => ({ ...result, relays })) : run();
});
const summarizeWith = (cli: string, cwd: string) => (prompt: string, printed: Printed, model: string | null) => withCli(printed, async () => {
  try {
    return { title: await new GeminiAdapter().summarize(prompt, cli, cwd, model === null ? undefined : { model } as never) };
  } catch (error) {
    return { failed: (error as Error).message };
  }
});
const summarize = on(summarizeWith('/usr/bin/gemini', '/p'));
const summarizeInDistro = on((...named: [string, Printed, string | null]) => besideDistro(() => summarizeWith('\\\\wsl.localhost\\Ubuntu\\usr\\bin\\gemini', 'C:\\Shop')(...named)).then(({ result }) => result));

// The chat of such a run, whatever Gemini named its project.
type Removal = [cwd: string, id: string, place: CliPlace | null, projects: unknown];
const removals = (cwd: string, places: (CliPlace | null)[]): Removal[] => places.flatMap((place) => [
  ...[null, '{', {}, { projects: null }, { projects: { '/none': 'x' } }, { projects: { [cwd]: 'named' } }, { projects: { [`${slashed(cwd)}/`]: 'named' } }, { projects: { [cwd.toLowerCase()]: 'named' } }, { projects: { '/mnt/c/Shop': 'named' } }, { projects: { '/home/dev/shop': 'named' } }].map((projects): Removal => [cwd, ID, place, projects]), [`${cwd}2`, ID, place, null], [cwd, 'x', place, null],
]);
const removalFiles = (_cwd: string, _id: string, place: CliPlace | null, projects: unknown): Files => {
  const root = homeAt(place);
  const chats = ['Shop', 'named'].flatMap((folder) => [`${CHAT}.jsonl`, `${CHAT}-2.json`, `${OTHER}.jsonl`, `${ID}/one.jsonl`, `${ID}.jsonl`, 'other-7d21b8e4.jsonl', 'session-2026-09-01T09-00-7d21b8e5.jsonl'].map((name) => [chatAt(root, folder, name), 'x']));
  return { ...Object.fromEntries(chats), ...(projects === null ? {} : { [`${root}/.gemini/projects.json`]: typeof projects === 'string' ? projects : JSON.stringify(projects) }) };
};

export default {
  'gemini-transcript': { platform: linux, now: NOW, files: oneFile, call: whole, inputs: texts.flatMap((text): [string | null, number | null][] => [[text, null], [text, 2500], [text, 300]]) },
  'gemini-transcript-new-york': { platform: linux, now: NOW, timeZone: 'America/New_York', files: oneFile, call: whole, inputs: [[unzoned, null]] as [string | null, number | null][] },
  'gemini-transcript-windows': { platform: linux, now: NOW, files: oneFile, call: inWindows, inputs: texts.map((text): [string | null, [number, number][]] => [text, windowsFor(text)]) },
  'gemini-transcript-pages': { platform: linux, now: NOW, files: oneFile, call: inPages, inputs: texts.map((text): [string | null, TranscriptPageReadRequest[]] => [text, requestsFor(text)]) },
  'gemini-totals': {
    platform: linux, files: totalFiles, call: totals,
    inputs: [...texts.map((text): Totals => [text, FILE, betweens]), ...[legacy, conversation, '{', '', '[]'].map((text): Totals => [text, '/s/chat.json', betweens]), [conversation, FILE, betweens, conversation + line({ id: 'new', type: 'gemini', tokens, toolCalls: [call('n1', { timestamp: at(40), result: output('x') })] }), conversation.slice(0, 900), conversation.replaceAll('900', '100')], [conversation.slice(0, -300), FILE, betweens, conversation], [legacy, '/s/chat.json', betweens, legacy.replace('900', '901')], [legacy, '/s/chat.json', betweens, legacy.replace('900', '90'), '{'],
      ...[conversation.replaceAll('900', '100'), conversation.replaceAll('900', '100') + brief, conversation.replace('not json', 'NOT JSON') + brief].map((next): Totals => [conversation, FILE, betweens, next]), [patched, FILE, betweens, patched + patched]],
  },
  'gemini-reads-linux': { platform: linux, now: NOW, files: () => allPlaces(), call: reads, inputs: looks(['/work/Shop', '/work/odd', '/nowhere'], [null], () => '/home/dev') },
  'gemini-reads-win32': { platform: windows, now: NOW, files: () => allPlaces(), call: reads, inputs: [...looks(['C:\\work\\Shop', 'C:\\odd'], [null], () => 'C:/Users/dev'), ...looks(['C:\\work\\Shop'], [wsl()], () => '/home/dev'), ...looks(['C:\\work\\Shop'], [ssh], () => '/home/dev')] },
  'gemini-capture-old': { platform: linux, files: captured, call: capture(JANUARY - 30_001), inputs: [['jsonl', JANUARY, null]] as Capture[] },
  'gemini-capture-win32': { platform: windows, files: (...given: Capture) => ({ 'C:/x': '', ...captured(...given) }), call: capture(JANUARY), inputs: [['jsonl', JANUARY, wsl()], ['none', JANUARY, wsl()]] as Capture[] },
  'gemini-capture': { platform: linux, files: captured, call: capture(JANUARY), inputs: [...['none', ...Object.keys(starts)].map((name): [string, number, null] => [name, JANUARY, null]), ['jsonl', JANUARY + 30_000, null], ['jsonl', JANUARY + 30_001, null], ['jsonl', JANUARY, ssh], ['jsonl', JANUARY, null, true], ['none', JANUARY, null, true]] as Capture[] },
  'gemini-gone': { platform: linux, files: leftFiles, call: isGone('/work/shop'), inputs: gone },
  'gemini-gone-win32': { platform: windows, files: leftFiles, call: isGone('C:\\work\\shop'), inputs: goneInDistro() },
  'gemini-command-linux': { platform: linux, files: { '/p/a': '' }, call: build, inputs: builds as unknown as Parameters<typeof build>[] },
  'gemini-command-win32': { platform: windows, files: { 'C:/p/a': '' }, call: build, inputs: [...builds, [{ shell: 'bash', prompt: 'a "b"', readableDirectories: directories }, wsl(), null], [{ shell: 'bash', readableDirectories: ['C:\\shop\\x', 'D:\\y'] }, ssh, null]] as unknown as Parameters<typeof build>[] },
  'gemini-session-linux': { platform: linux, files: ownFiles as never, call: build, inputs: [...sessions.flatMap((given): Build[] => [[given, null, null], [given, null, saved]]), ...settingsTexts.map((text): Build => [{ ...events, ...server }, null, text])] as unknown as Parameters<typeof build>[] },
  'gemini-session-win32': { platform: windows, files: ownFiles as never, call: build, inputs: [...sessions.map((given): Build => [inside(given), null, saved]), ...sessions.flatMap((given) => [wsl(), mirrored(wsl()), ssh].map((place): Build => [{ ...inside(given), shell: 'bash' }, place, saved]))] as unknown as Parameters<typeof build>[] },
  'gemini-session-life': { platform: linux, files: { '/p/a': '', '/q/a': '', '/w/a': '', '/root/.gemini/settings.json': rootSettings }, call: life, inputs: lives },
  'gemini-hooks-remove': { platform: linux, files: (text: string | null) => (text === null ? { '/p/a': '' } : { '/p/.gemini/settings.json': text }), call: async (_text: string | null) => (await logging(() => removeHooks('/p'))).lines.map((line) => line.replace(/(?<=\.json): .*/s, '')), inputs: [...settingsTexts, 'null', '5', ...oddHooks].map((text): [string | null] => [text]) },
  'gemini-trust-ensure-linux': { platform: linux, files: trustFiles, call: trust('ensure'), inputs: trusts('/Shop/App', [null]) },
  'gemini-trust-ensure-win32': { platform: windows, files: trustFiles, call: trust('ensure'), inputs: trusts('C:\\Shop\\App', [null, wsl(), ssh]) },
  'gemini-trust-remove-linux': { platform: linux, files: trustFiles, call: trust('remove'), inputs: trusts('/Shop/App', [null]) },
  'gemini-trust-remove-win32': { platform: windows, files: trustFiles, call: trust('remove'), inputs: trusts('C:\\Shop\\App', [null, wsl(), ssh]) },
  'gemini-relocate-linux': { platform: linux, files: (...[, , files]: Move) => ({ '/x': '', ...files }), call: move, inputs: moves('linux') },
  'gemini-relocate-win32': { platform: windows, files: (...[, , files]: Move) => ({ 'C:/x': '', ...files }), call: move, inputs: moves('win32') },
  'gemini-discover-linux': { platform: linux, files: (has: boolean) => (has ? used('/home/dev') : { '/x': '' }), call: discover, inputs: discoveries('/usr/bin/gemini') },
  'gemini-discover-win32': { platform: windows, files: (has: boolean) => (has ? used('C:/Users/dev') : { 'C:/x': '' }), call: discover, inputs: discoveries('C:\\100% real\\gemini.cmd') },
  'gemini-ask': {
    platform: linux, now: NOW, files: { '/Shop/a': '', [chatAt('/home/dev', 'Shop', `${OTHER}.jsonl`)]: 'x' }, call: ask,
    inputs: [[{}, { stdout: said }], [{ model: 'gemini-2.5-pro', listens: true, runDirectory: '/run' }, { stdout: said }], [{ model: '' }, { stdout: said }], [{ listens: true }, { stdout: line({ type: 'result', status: 'error', error: { message: 'Quota' } }) }], [{}, { stdout: '', stderr: 'signed out', code: 1 }], [{}, { stdout: '' }], [{ listens: true }, { stdout: said.trimEnd() }]] as [Asked, Printed][],
  },
  'gemini-ask-distro': { platform: windows, now: NOW, files: { 'C:/Shop/a': '', [chatAt('//wsl.localhost/Ubuntu/home/dev', 'Shop', `${OTHER}.jsonl`)]: 'x' }, call: ask, inputs: [[{ inDistro: true, model: 'm' }, { stdout: said }]] as [Asked, Printed][] },
  'gemini-summarize': { platform: linux, now: NOW, files: { '/p/a': '' }, call: summarize, inputs: [['Fix\n the login', { stdout: said }, null], ['a', { stdout: said }, 'gemini-2.5-flash'], ['a', { stdout: 'no json' }, null]] as [string, Printed, string | null][] },
  'gemini-summarize-distro': { platform: windows, now: NOW, files: { 'C:/Shop/a': '' }, call: summarizeInDistro, inputs: [['a', { stdout: said }, 'm']] as [string, Printed, string | null][] },
  'gemini-remove-chat-linux': { platform: linux, files: removalFiles, call: on((cwd: string, id: string, place: CliPlace | null, _projects: unknown) => removeGeminiChat(cwd, id, place)), inputs: removals('/work/Shop', [null]) },
  'gemini-remove-chat-win32': { platform: windows, files: removalFiles, call: on((cwd: string, id: string, place: CliPlace | null, _projects: unknown) => removeGeminiChat(cwd, id, place)), inputs: removals('C:\\Shop', [null, wsl(), ssh]) },
};
