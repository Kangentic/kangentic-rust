// What Qwen's adapter reads and writes, over the recorder's files in memory.
import type { TranscriptPageReadRequest } from '../../../../../../../src/main/agent/agent-adapter';
import { buildHooks, removeHooks } from '../../../../../../../src/main/agent/adapters/qwen-code/hook-manager';
import { proveQwenConversationGone } from '../../../../../../../src/main/agent/adapters/qwen-code/conversation-gone';
import { migrateQwenProjectData } from '../../../../../../../src/main/agent/adapters/qwen-code/project-relocation';
import { QwenAdapter } from '../../../../../../../src/main/agent/adapters/qwen-code/qwen-adapter';
import { qwenHomeDir, qwenRuntimeDir } from '../../../../../../../src/main/agent/adapters/qwen-code/qwen-home';
import { qwenProjectSlug } from '../../../../../../../src/main/agent/adapters/qwen-code/session-history-parser';
import { qwenSubagentDir, statQwenSubagentDir } from '../../../../../../../src/main/agent/adapters/qwen-code/subagent-usage';
import { parseQwenTranscriptToolCounts, parseQwenTranscriptToolResultTokens, resetQwenToolCallCursorsForTests } from '../../../../../../../src/main/agent/adapters/qwen-code/transcript-metrics';
import { locateQwenTranscriptFile, parseQwenTranscript, parseQwenTranscriptWindow, readQwenTranscriptPage } from '../../../../../../../src/main/agent/adapters/qwen-code/transcript-parser';
import { ensureWorktreeTrust, removeWorktreeTrust } from '../../../../../../../src/main/agent/adapters/qwen-code/trust-manager';
import type { CliPlace } from '../../../../../../../src/main/agent/shared/cli-target';
import { setParseWindowBytesForTests } from '../../../../../../../src/main/agent/shared/transcript-truncation';
import session from '../../../../../../../tests/fixtures/qwen-0.25.2-session/chats/00000000-0000-4000-8000-000000000001.jsonl';
import realSession from '../../../../../../../tests/fixtures/qwen-real-session.jsonl';
import realTools from '../../../../../../../tests/fixtures/qwen-real-session-tools.jsonl';
import { appFiles, inApp, mcp, MODES, orThrows, placeOf, PROMPT, SHELLS, whole, withOpenFiles, withVariables, type Options, type PlaceName, type System } from '../../../antigravity/fixtures/record/app';

const json = JSON.stringify;
const ID = '6f0c1a52-4c1e-4b6e-9d7f-0a1b2c3d4e5f';
const NOW = '2026-12-24T12:00:00.000Z';
type Files = Record<string, string>;

type Home = [variables: Files, distroVariables: Files, cwd: string, place: PlaceName, files: Files];
const place = (name: PlaceName, env: Files): CliPlace | null => {
  const at = placeOf(name);
  return at?.kind === 'wsl' ? { ...at, facts: { ...at.facts, env } } : at;
};
const output = (folder: unknown) => json({ advanced: { runtimeOutputDir: folder } });
const homes = (system: System): Home[] => {
  const here = (linux: string, windows: string) => (system === 'win32' ? windows : linux);
  const cwd = here('/work/My App', 'C:\\work\\My App');
  const root = cwd.replaceAll('\\', '/');
  const user = here('/home/dev', 'C:/Users/dev');
  const away = here('/data/qwen', 'D:\\data\\qwen');
  const values = [away, `  ${away} `, '', ' ', '~', '~/q', '~\\q', '~x', 'relative/q', here('/a/../b/', 'D:/a/../b')];
  const on = (variables: Files, files: Files = {}, folder = cwd): Home => [variables, {}, folder, 'here', files];
  const project = `${root}/.qwen/settings.json`;
  const own = `${user}/.qwen/settings.json`;
  const distroUser = '//wsl.localhost/Ubuntu/home/dev/.qwen/settings.json';
  const distro = (variables: Files, files: Files = {}, folder = 'C:\\shop\\My App'): Home => [{ QWEN_HOME: 'D:\\ignored' }, variables, folder, 'distro', files];
  return [
    ...values.map((QWEN_HOME) => on({ QWEN_HOME })), ...values.map((QWEN_RUNTIME_DIR) => on({ QWEN_RUNTIME_DIR }, { [own]: output('/user') })), on({}), on({}, {}, ''),
    ...[...values, 5, null].map((folder) => on({}, { [project]: output(folder), [own]: output(here('/user', 'E:\\user')) })), ...values.map((folder) => on({}, { [own]: output(folder) })), on({}, { [own]: output('relative/q') }, ''),
    ...['{', '[]', 'null', '{}', '{"advanced":null}', '{"advanced":[]}', '{"advanced":"x"}'].map((text) => on({}, { [project]: text, [own]: output(away) })), on({ QWEN_HOME: away }, { [`${away.replaceAll('\\', '/')}/settings.json`]: output('~/moved') }),
    ...(system === 'win32' ? [
      ...['/data/qwen', '~', '~/q', 'relative', '/mnt/d/q', ' ', ''].flatMap((value) => [distro({ QWEN_HOME: value }), distro({ QWEN_RUNTIME_DIR: value }), distro({}, { [distroUser]: output(value) }), distro({}, { 'C:/shop/My App/.qwen/settings.json': output(value) })]), distro({}, {}, '\\\\wsl.localhost\\Ubuntu\\home\\dev\\App'), [{ QWEN_HOME: away, QWEN_RUNTIME_DIR: away }, {}, 'C:\\shop\\My App', 'host', { 'C:/mirror/.qwen/settings.json': output('/x') }] as Home,
    ] : []),
  ];
};
const home = (variables: Files, distroVariables: Files, cwd: string, name: PlaceName) => inApp(() => withVariables(variables, () => {
  const at = place(name, distroVariables);
  return [qwenHomeDir(at), qwenRuntimeDir(null, at), qwenRuntimeDir(cwd, at), locateQwenTranscriptFile(ID, cwd, at), qwenSubagentDir(ID, cwd, at)];
}));
const recordHomes = (platform: System) => ({ platform, files: (...[, , , , files]: Home) => files, call: home, inputs: homes(platform) });

const own = (event: string) => ({ name: `kangentic-${event}`, type: 'command', command: `node event-bridge.cjs ../.kangentic/e.jsonl ${event}` });
const users = { name: 'mine', type: 'command', command: './notify.sh' };
const hooks: unknown[] = [
  {}, null, { Stop: [{ matcher: '*', hooks: [users] }] }, { Stop: [{ matcher: '*', hooks: [own('idle')] }], BeforeTool: [{ matcher: '*', hooks: [own('tool_start')] }, { matcher: 'x', hooks: [users] }], AfterAgent: [{ hooks: [own('idle')] }] }, { Stop: [{ matcher: 'both', hooks: [users, own('idle')] }] },
  { enabled: true, disabled: ['a', { hooks: [own('idle')] }], notifications: false, Extra: [] }, { Stop: 'text', PreToolUse: { a: 1 }, Other: null, More: 5 }, { SessionEnd: [{ matcher: 'late', hooks: [users] }], '7': [{ hooks: [users] }], '3': [] }, { Stop: [null, 5, 'x', {}, { hooks: null }, { hooks: [null, 5, {}, { command: 5 }] }] }, [], [{ hooks: [own('idle')] }], 'ab', 5,
];
const malformed: unknown[] = [{ Stop: [{ hooks: 'x' }] }, { Stop: [{ hooks: { a: 1 } }] }, { Other: [{ hooks: 5 }] }];
type Existing = Parameters<typeof buildHooks>[2];

type Launch = [options: Options, place: PlaceName, version: string | null, files: Files];
const launches = (system: System): Launch[] => {
  const here = (linux: string, windows: string) => (system === 'win32' ? windows : linux);
  const cwd = here('/work/my app', 'C:\\work\\my app');
  const root = cwd.replaceAll('\\', '/');
  const bare = here('/work/app', 'C:\\work\\app');
  const settings = `${root}/.qwen/settings.json`;
  const session = here('/sessions/s1', 'C:\\sessions\\s1');
  const sep = here('/', '\\');
  const base = { agentPath: here('/opt/my apps/qwen', 'C:\\Program Files\\qwen.exe'), cwd };
  const wired = { eventsOutputPath: session + sep + 'events.jsonl', statusOutputPath: session + sep + 'status.json' };
  const git = { [`${root}/.git/HEAD`]: 'ref: refs/heads/main\n' };
  const OLD = '0.15.3';
  const NEW = '0.25.2';
  const on = (options: Options, version: string | null = null, files: Files = {}, at: PlaceName = 'here'): Launch => [{ ...base, ...options }, at, version, files];
  const taskMcp = { ...mcp, mcpServerUrl: 'http://127.0.0.1:4100/mcp/project/11111111-2222-4333-8444-555555555555' };
  const servers: unknown[] = [undefined, null, {}, { mine: { command: 'x' } }, { kangentic: { httpUrl: 'old' } }, { z: 1, kangentic: { httpUrl: 'old' }, '2': 5 }, 'ab', ['x'], 0, ''];
  const saved = { theme: 'dark', hooks: { Stop: [{ matcher: '*', hooks: [users, own('idle')] }, { matcher: '*', hooks: [users] }] }, mcpServers: { mine: { command: 'x' }, kangentic: { httpUrl: 'old' } }, last: 1 };
  return [
    ...SHELLS.flatMap((shell) => [on({ shell, prompt: PROMPT, model: ' my model ', effort: 'low' }), on({ shell, sessionId: ID, resume: true, prompt: 'go', nonInteractive: true })]),
    ...MODES.flatMap((permissionMode) => [null, OLD, NEW].map((version) => on({ permissionMode }, version))),
    on({ sessionId: ID }), on({ sessionId: ID, resume: true, model: 'm', permissionMode: 'plan', prompt: 'x' }), on({ sessionId: '', resume: true, model: ' ', prompt: '' }), on({ resume: true, nonInteractive: true }),
    ...[OLD, NEW, null].flatMap((version) => [on({ ...wired, ...taskMcp, shell: 'bash' }, version, git), on({ ...wired, ...mcp, shell: 'powershell' }, version, { ...git, [settings]: json(saved) }), on({ ...taskMcp }, version, git), on({ ...mcp, statusOutputPath: wired.statusOutputPath }, version, git), on({ eventsOutputPath: wired.eventsOutputPath }, version, git)]),
    on({ ...wired, capturePromptText: true }), on({ statusOutputPath: wired.statusOutputPath }, null, { ...git, [settings]: json(saved) }), on({ ...wired, ...taskMcp, cwd: bare }, NEW), on({ ...wired, ...taskMcp, mcpServerUrl: 'http://127.0.0.1:4100/mcp/project/answer-1' }, NEW), on({ ...mcp, statusOutputPath: '', eventsOutputPath: wired.eventsOutputPath }, NEW), on({ ...mcp, eventsOutputPath: '', statusOutputPath: wired.statusOutputPath }, OLD),
    ...['not json {', '"text"', '[]', '{}', '{"big":1e999,"list":[-1e999,"1e999"]}'].map((text) => on(wired, null, { [settings]: text })), ...hooks.map((value) => on(wired, null, { [settings]: json({ a: 1, hooks: value, b: 2 }) })), ...malformed.map((value) => on(wired, null, { [settings]: json({ hooks: value }) })),
    ...servers.flatMap((mcpServers) => [OLD, NEW].map((version) => on({ ...wired, ...mcp }, version, { [settings]: json({ mcpServers, b: 2 }) }))),
    ...[{ mcpServerEnabled: false }, { mcpServerEnabled: true }, { mcpServerUrl: '' }, { mcpServerToken: undefined }].flatMap((options) => [OLD, NEW].map((version) => on({ ...mcp, statusOutputPath: wired.statusOutputPath, ...options }, version))),
    on({ ...wired, projectRoot: bare }, null, { [`${bare.replaceAll('\\', '/')}/.qwen/settings.json`]: json({ from: 'project' }) }), on({ ...wired, projectRoot: bare }, null, { [`${bare.replaceAll('\\', '/')}/.qwen/settings.json`]: json({ from: 'project' }), [settings]: json({ from: 'worktree' }) }),
    ...(system === 'win32' ? (['distro', 'host'] as PlaceName[]).flatMap((at) => [
      on({ ...wired, ...taskMcp, shell: 'bash', cwd: 'C:\\shop\\app' }, NEW, { 'C:/shop/app/.git/HEAD': '', 'C:/shop/app/.qwen/settings.json': json(saved) }, at), on({ ...wired, ...mcp, cwd: 'C:\\shop\\app', prompt: PROMPT, shell: 'bash' }, OLD, {}, at), on({ ...mcp, statusOutputPath: wired.statusOutputPath, cwd: 'C:\\shop\\app' }, NEW, {}, at), on({ ...mcp, cwd: 'C:\\shop\\app' }, NEW, {}, at), on({ ...mcp, cwd: 'C:\\shop\\app' }, OLD, {}, at),
      on({ ...wired, cwd: 'C:\\shop\\app', projectRoot: 'C:\\shop' }, NEW, { 'C:/shop/.qwen/settings.json': json({ from: 'project' }) }, at),
    ]) : []),
  ];
};
const launch = (options: Options, at: PlaceName, version: string | null) => inApp(() => {
  const adapter = new QwenAdapter();
  (adapter as unknown as { detector: { getCachedVersion: () => string | null } }).detector.getCachedVersion = () => version;
  return orThrows(() => adapter.buildCommand(whole(options, at, '/usr/bin/qwen')));
});
const recordLaunches = (platform: System) => ({ platform, files: (...[, , , files]: Launch) => ({ ...appFiles(platform), ...files }), call: launch, inputs: launches(platform) });

type Trust = [action: 'ensure' | 'remove', folder: string, place: PlaceName, settings: string | null, trusted: string | null];
const on = json({ security: { folderTrust: { enabled: true, other: 1 } } });
const trusts = (system: System): Trust[] => {
  const folder = system === 'win32' ? 'C:\\Shop\\App' : '/shop/App';
  const slashed = folder.replaceAll('\\', '/');
  const variants = [folder, folder.toLowerCase(), `${slashed}//`, `${folder}x`, system === 'win32' ? '\\\\server\\share\\App' : '/shop/x/../App'];
  const settings = [null, '{', '[]', '{}', json({ security: null }), json({ security: { folderTrust: true } }), json({ security: { folderTrust: { enabled: false } } }), json({ security: { folderTrust: { enabled: 'true' } } })];
  const lists = [null, '{', '[]', 'null', '{}', ...['TRUST_FOLDER', 'TRUST_PARENT', 'DO_NOT_TRUST', 'other', 5].map((level) => json({ '/other': 'DO_NOT_TRUST', [slashed]: level, '5': 'TRUST_FOLDER' })), json({ [slashed.slice(0, -4)]: 'DO_NOT_TRUST' }), json({ [folder]: 'TRUST_FOLDER', [`${slashed}/`]: 'TRUST_FOLDER', [slashed.toLowerCase()]: 'TRUST_FOLDER', [`${slashed}x`]: 'TRUST_FOLDER', App: 'TRUST_FOLDER', '/mnt/c/Shop/App/': 'TRUST_FOLDER' }), '{"/other":1e999}'];
  const places: PlaceName[] = system === 'win32' ? ['here', 'distro', 'host'] : ['here'];
  return places.flatMap((at) => [
    ...settings.map((text): Trust => ['ensure', folder, at, text, null]), ...lists.map((text): Trust => ['ensure', folder, at, on, text]), ...variants.map((name): Trust => ['ensure', name, at, on, json({ [slashed]: 'TRUST_FOLDER' })]),
    ...lists.map((text): Trust => ['remove', folder, at, null, text]), ...variants.map((name): Trust => ['remove', name, at, on, lists[lists.length - 2]]),
  ]);
};
const qwenRoot = (at: PlaceName) => `${at === 'distro' ? '//wsl.localhost/Ubuntu/home/dev' : at === 'host' ? 'C:/mirror' : process.platform === 'win32' ? 'C:/Users/dev' : '/home/dev'}/.qwen`;
const trustFiles = (...[, , at, settings, trusted]: Trust): Files => ({ ...(settings === null ? {} : { [`${qwenRoot(at)}/settings.json`]: settings }), ...(trusted === null ? {} : { [`${qwenRoot(at)}/trustedFolders.json`]: trusted }) });
const trust = (...[action, folder, at]: Trust) => inApp(() => (action === 'ensure' ? ensureWorktreeTrust(folder, placeOf(at)) : removeWorktreeTrust(folder, placeOf(at))));

type Move = [oldPath: string, newPath: string, files: Files];
/** The recorder cannot rename a folder, so only what moves file by file is here. */
const moves = (system: System): Move[] => {
  const here = (linux: string, windows: string) => (system === 'win32' ? windows : linux);
  const [before, after] = [here('/shop/App', 'C:\\Shop\\App'), here('/shop/New App', 'C:\\Shop\\New App')];
  const slashed = (path: string) => path.replaceAll('\\', '/');
  const user = here('/home/dev/.qwen', 'C:/Users/dev/.qwen');
  const worktree = here('/.kangentic/worktrees/one', '\\.kangentic\\worktrees\\one');
  const chat = (path: string, name: string) => ({ [`${user}/projects/${qwenProjectSlug(path, system)}/chats/${name}.jsonl`]: `${name} of ${path}` });
  const trusted = (value: unknown) => ({ [`${user}/trustedFolders.json`]: typeof value === 'string' ? value : json(value) });
  const moved = { [`${slashed(after + worktree)}/.git`]: 'gitdir: x' };
  const lists = [
    '{', '[]', {}, { '/other': 'TRUST_FOLDER' }, { [slashed(before)]: 'TRUST_FOLDER', [`${slashed(before)}2`]: 'TRUST_PARENT', '4': 'x' }, { [slashed(before)]: 'TRUST_FOLDER', [slashed(after)]: 'DO_NOT_TRUST' },
    { [slashed(before + worktree)]: 'TRUST_FOLDER', [before]: 'TRUST_PARENT', [`${slashed(before)}/`]: 'DO_NOT_TRUST' },
  ];
  return [
    [before, after, {}], [before, after, { ...chat(before, 'a'), ...chat(before, 'b'), ...chat(after, 'b'), ...chat(after, 'c') }], ...lists.map((value): Move => [before, after, { ...trusted(value), ...moved }]),
    [before, before, trusted({ [slashed(before)]: 'TRUST_FOLDER' })], [`${slashed(before)}/`, after, trusted({ [slashed(before)]: 'TRUST_FOLDER' })],
  ];
};
const recordMoves = (platform: System) => ({ platform, files: (...[, , files]: Move) => files, call: (oldPath: string, newPath: string) => inApp(() => migrateQwenProjectData(oldPath, newPath)), inputs: moves(platform) });

const CHAT = '/s/chat.jsonl';
const record = (type: string, parts: unknown, members: object = {}) => json({ uuid: `u-${type}`, type, timestamp: '2026-12-24T10:00:00.500Z', message: { role: type, parts }, ...members });
const call = (id: unknown, name: unknown, args: unknown = {}) => ({ functionCall: { id, name, args } });
const response = (id: unknown, answer: unknown) => ({ functionResponse: { id, name: 'x', response: answer } });
const cost = { usageMetadata: { promptTokenCount: 10, cachedContentTokenCount: 4, candidatesTokenCount: 5, thoughtsTokenCount: 3, totalTokenCount: 18 } };
const conversation = [
  record('user', [{ text: ' Fix ' }, { text: 'it \u{1F680}\n' }]), record('user', [{ text: '  ' }]), record('assistant', [{ text: 'hm', thought: true }, { text: ' ', thought: true }, { text: 'I will\n' }, { text: '' }, call('c1', 'read_file', { b: 1, '2': 0, path: 'C:\\x' }), call(5, 5), null, 7], { model: 'qwen3-max', ...cost }),
  record('tool_result', [response('c1', { output: 'caf\u00e9 \u{1F680}' }), { text: 'never shown' }]), record('tool_result', [response('c1', 'second answer'), response(5, { error: 'x' })], { uuid: '' }), record('user', [response('c2', null), { text: 'typed too' }], { uuid: undefined, timestamp: 'never' }),
  record('assistant', [call('c2', 'shell'), call('c3', 'shell'), call('c2', 'other')], { uuid: undefined, timestamp: undefined }), record('assistant', [{ text: 'again' }], { uuid: 'u-assistant', usageMetadata: { promptTokenCount: 7, candidatesTokenCount: 1 } }), record('user', [response('c3', { output: 'x'.repeat(9) })], { timestamp: '2026-12-24T10:00:09.000Z' }), record('assistant', [{ text: ' ' }], cost), record('assistant', [{ text: 'no usage' }], { uuid: 'z', model: 5, usageMetadata: 'x' }),
  record('system', [{ text: 'x' }]), json({ type: 'user', message: null }), json({ type: 'user', message: { parts: 'x' } }), 'not json', '[1]', '', '{"type":"user","message":{"parts":[{"text":"half \\ud83d"}]}}', record('assistant', [call('c4', '')], { timestamp: '2026-12-24T10:00:20.000Z' }), json({ type: 'assistant', ...cost }), json({ type: 'assistant', ...cost }),
];
const chats: (string | null)[] = [null, '', '\n\n', session, realSession, realTools, conversation.join('\n') + '\n', conversation.join('\r\n'), json({ type: 'user' })];
const chatFile = (text: string | null): Files => (text === null ? {} : { [CHAT]: text });
const starts = (text: string | null) => (text === null ? [0] : [...Array.from(Buffer.from(text)).entries()].reduce((found, [index, byte]) => (byte === 0x0a ? [...found, index + 1] : found), [0]));
type Between = [since: number | null, until: number | null];
const second = (value: number) => Date.UTC(2026, 11, 24, 10, 0, value);
const betweens: Between[] = [[null, null], [second(0), second(1)], [second(15), null], [null, second(15)], [second(30), second(31)]];

const agents: Files[] = [{}, { readme: 'x' }, { 'agent-a.jsonl': 'four', 'agent-b.jsonl': '', 'agent-b.meta.json': 'xx', 'agent-c.jsonl.stream': 'x', 'other.jsonl': 'y', 'agent-.jsonl': 'two' }];

const PROJECTS = '/home/dev/.qwen/projects';
const chat = `${ID}.jsonl`;
type Gone = [reported: string[], left: string[]];
const gone: Gone[] = [
  [[`${PROJECTS}/-work/chats/${chat}`], [`${PROJECTS}/-other/chats/x.jsonl`]], [[`${PROJECTS}/-work/chats/${chat}`], [`${PROJECTS}/-work/chats/${chat}`]], [[`${PROJECTS}/-old/chats/${chat}`], [`${PROJECTS}/-work/chats/${chat}`]], [[`${PROJECTS}/-work/chats/${chat}`], [`${PROJECTS}/-other/chats/${chat}`]],
  [[], [`${PROJECTS}/-other/chats/x.jsonl`]], [['relative/chats/' + chat, `${PROJECTS}/-work/chats/other.jsonl`], [`${PROJECTS}/-other/x`]], [['x.jsonl', `${PROJECTS}/-work/chats/${chat}`], [`${PROJECTS}/-other/x`]], [[`${PROJECTS}/-work/chats/${chat}`], ['/elsewhere']], [[`${PROJECTS}/-work/talks/${chat}`], [`${PROJECTS}/-other/x`]], [[`/home/dev/.qwen/things/-work/chats/${chat}`], ['/home/dev/.qwen/things/-other/x']],
];

/** The same in a distro, where a hook names the file as the distro does. */
const DISTRO = '//wsl.localhost/Ubuntu';
const goneInDistro: Gone[] = [
  [[`${PROJECTS}/-mnt-c-work/chats/${chat}`], [`${PROJECTS}/-other/chats/x.jsonl`]], [[`${PROJECTS}/-mnt-c-work/chats/${chat}`], [`${PROJECTS}/-other/chats/${chat}`]], [[`${PROJECTS}/-old/chats/${chat}`], [`${PROJECTS}/-mnt-c-work/chats/${chat}`]], [[`${PROJECTS}/-mnt-c-work/chats/${chat}`], []],
];

export default {
  'qwen-home-linux': recordHomes('linux'),
  'qwen-home-win32': recordHomes('win32'),
  'qwen-launch-linux': recordLaunches('linux'),
  'qwen-launch-win32': recordLaunches('win32'),
  'qwen-trust-linux': { platform: 'linux' as const, files: trustFiles, call: trust, inputs: trusts('linux') },
  'qwen-trust-win32': { platform: 'win32' as const, files: (...given: Trust) => trustFiles(...given), call: trust, inputs: trusts('win32') },
  'qwen-relocate-linux': recordMoves('linux'),
  'qwen-relocate-win32': recordMoves('win32'),
  'qwen-hooks-build': {
    platform: 'linux' as const,
    call: (existing: Existing, hint: string | null, capturePromptText: boolean) => orThrows(() => buildHooks('/b', '/e', existing ?? {}, { backgroundShellHintCommand: hint, capturePromptText })),
    inputs: [...[...hooks, ...malformed].map((value) => [value, null, false]), [{}, 'hint', false], [hooks[2], null, true]] as [Existing, string | null, boolean][],
  },
  'qwen-hooks-remove': {
    platform: 'linux' as const,
    files: (settings: string | null) => (settings === null ? { '/work/readme': '' } : { '/work/.qwen/settings.json': settings }),
    call: (_settings: string | null) => removeHooks('/work'),
    inputs: [null, '{', '[]', 'null', '5', ...[...hooks, ...malformed].map((value) => json({ a: 1, hooks: value, b: 2 })), ...[{}, { kangentic: {} }, { kangentic: null, mine: 1 }, ['x'], 'x'].map((mcpServers) => json({ mcpServers, hooks: {} })), json({ hooks: { Stop: [{ hooks: [own('idle')] }] }, mcpServers: { kangentic: 1 } })].map((text): [string | null] => [text]),
  },
  'qwen-transcript': {
    files: chatFile,
    now: NOW,
    call: (_text: string | null, cap: number) => withOpenFiles(async () => {
      setParseWindowBytesForTests(cap);
      try {
        return await parseQwenTranscript(ID, CHAT);
      } finally {
        setParseWindowBytesForTests();
      }
    }),
    inputs: chats.flatMap((text) => [16 * 1024 * 1024, 1200].map((cap): [string | null, number] => [text, cap])),
  },
  'qwen-transcript-window': {
    files: chatFile,
    now: NOW,
    call: (_text: string | null, start: number, bytes: number) => withOpenFiles(() => parseQwenTranscriptWindow(ID, CHAT, start, bytes)),
    inputs: chats.flatMap((text) => starts(text).filter((_, index) => index % 3 === 0).map((start): [string | null, number, number] => [text, start, 900])),
  },
  'qwen-transcript-page': {
    files: chatFile,
    now: NOW,
    call: (_text: string | null, request: TranscriptPageReadRequest) => withOpenFiles(() => readQwenTranscriptPage(ID, CHAT, request)),
    inputs: chats.slice(3, 8).flatMap((text) => ([{ direction: 'after', cursor: 'j:0:0', maxBytes: 1500 }, { direction: 'around', position: 1000, maxBytes: 1500 }, { direction: 'before', cursor: `j:${starts(text)[5] ?? 0}`, maxBytes: 1500 }] as TranscriptPageReadRequest[]).map((request): [string | null, TranscriptPageReadRequest] => [text, request])),
  },
  'qwen-transcript-metrics': {
    files: chatFile,
    now: NOW,
    call: (_text: string | null, windows: Between[]) => withOpenFiles(async () => {
      resetQwenToolCallCursorsForTests();
      const answers = [];
      for (const [since, until] of windows) answers.push({ counts: await parseQwenTranscriptToolCounts(CHAT, since, until), tokens: await parseQwenTranscriptToolResultTokens(CHAT, since, until) });
      return answers;
    }),
    inputs: chats.map((text): [string | null, Between[]] => [text, betweens]),
  },
  'qwen-subagent-signature': {
    platform: 'linux' as const,
    files: (files: Files) => Object.fromEntries(Object.entries(files).map(([name, text]) => [`${PROJECTS}/-work/subagents/${ID}/${name}`, text])),
    call: (_files: Files) => inApp(() => statQwenSubagentDir(qwenSubagentDir(ID, '/work'))),
    inputs: agents.map((files): [Files] => [files]),
  },
  'qwen-gone': {
    platform: 'linux' as const,
    files: (_reported: string[], left: string[]) => Object.fromEntries(left.map((file) => [file, ''])),
    call: (reportedPaths: string[], _left: string[]) => inApp(() => proveQwenConversationGone({ agentSessionId: ID, reportedPaths, cwd: '/work' })),
    inputs: gone,
  },
  'qwen-gone-win32': {
    platform: 'win32' as const,
    files: (_reported: string[], left: string[]) => Object.fromEntries(left.map((file) => [DISTRO + file, ''])),
    call: (reportedPaths: string[], _left: string[]) => inApp(() => proveQwenConversationGone({ agentSessionId: ID, reportedPaths, cwd: 'C:\\work', place: placeOf('distro') })),
    inputs: goneInDistro,
  },
};
