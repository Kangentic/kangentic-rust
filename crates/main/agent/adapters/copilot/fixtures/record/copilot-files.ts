import { CopilotAdapter } from '../../../../../../../src/main/agent/adapters/copilot/copilot-adapter';
import { copilotHomeDir } from '../../../../../../../src/main/agent/adapters/copilot/copilot-home';
import { resolveCopilotHistoryPath } from '../../../../../../../src/main/agent/adapters/copilot/command-injection-verifier';
import { migrateCopilotProjectData } from '../../../../../../../src/main/agent/adapters/copilot/project-relocation';
import { kangenticSessionFolders } from '../../../../../../../src/main/agent/adapters/copilot/session-state';
import { parseCopilotTranscript, readCopilotTranscriptPage } from '../../../../../../../src/main/agent/adapters/copilot/transcript-parser';
import type { AnswerFromContextOptions, SpawnCommandOptions, TranscriptPageReadRequest } from '../../../../../../../src/main/agent/agent-adapter';
import type { AnswerStreamEvent } from '../../../../../../../src/main/agent/shared/cli-answer';
import { toStoredCliTarget, type CliPlace } from '../../../../../../../src/main/agent/shared/cli-target';
import { setParseWindowBytesForTests } from '../../../../../../../src/main/agent/shared/transcript-truncation';
import type { SubmissionContext } from '../../../../../../../src/shared/types';
import failureLog from '../../../../../../../tests/fixtures/copilot-events/copilot-1.0.88-tool-failure-events.jsonl';
import successLog from '../../../../../../../tests/fixtures/copilot-events/copilot-1.0.88-tool-success-events.jsonl';
import documentedLog from '../../../../../../../tests/fixtures/copilot-events/doc-shaped-events.jsonl';
import { besideDistro, homeOf, linux, logging, memory, on, ssh, windows, withCli, withPrograms, wsl, type Answer, type Printed } from './computer';
import { hooked } from './hook-programs';
import { inCapabilityOrder, inEntryOrder, withToolInput } from './plain';

const NOW = '2026-01-01T00:00:00.000Z';
const ID = '11111111-2222-4333-8444-555555555555';
const line = (value: unknown) => `${JSON.stringify(value)}\n`;
const pretty = (value: unknown) => JSON.stringify(value, null, 2);

const homeFor = (set: string | null, place: CliPlace | null) => on(() => [copilotHomeDir(place), resolveCopilotHistoryPath(place)], { env: set === null ? {} : { COPILOT_HOME: set } })();
const setHomes = [null, '', '  ', '/data/copilot', ' /data/copilot/ ', '~/copilot', 'relative', 'D:\\copilot', 'D:/copilot/', '\\copilot', 'D:copilot'];

// Where a session's conversation is. All files have one time, so equal folders stay in the order they are listed.
const log = 'session-state';
const placed = (root: string, home: string): Record<string, string> => ({
  [`${root}/.kangentic/sessions/r1/copilot-config/${log}/a/events.jsonl`]: '', [`${root}/.kangentic/sessions/r2/copilot-config/${log}/a/events.jsonl`]: '',
  [`${root}/.kangentic/sessions/r1/copilot-config/${log}/b/other`]: '', [`${root}/.kangentic/sessions/r3/copilot-config/${log}/b/events.jsonl`]: '', [`${root}/.kangentic/sessions/r4/copilot-config/${log}/c/other`]: '',
  [`${root}/.kangentic/sessions/r1/copilot-config/${log}/../escape/events.jsonl`]: '', [`${root}/.kangentic/sessions/file`]: '', [`${root}/other/r1/copilot-config/${log}/a/events.jsonl`]: '',
  [`${home}/.copilot/${log}/a/events.jsonl`]: '', [`${home}/.copilot/${log}/c/events.jsonl`]: '', [`${home}/.copilot/${log}/d/events.jsonl`]: '', [`${home}/.copilot/${log}/e/other`]: '', '//wsl.localhost/Ubuntu/home/dev/.copilot/session-state/w/events.jsonl': '', 'C:/hosts/host-1/home/.copilot/session-state/s/events.jsonl': '', '/reported/x.jsonl': '',
});
const locations = ['a', 'b', 'c', 'd', 'e', 'w', 's', '../escape', '..', ''].map((id): [string, string | null] => [id, null]).concat([['a', '/reported/x.jsonl'], ['a', '/reported/none.jsonl'], ['', '/reported/x.jsonl'], ['a', '']]);
const locate = on(async (cwd: string, place: CliPlace | null) => {
  const found = [];
  for (const [id, reported] of locations) found.push(await new CopilotAdapter().locateSessionHistoryFile(id, cwd, place, reported));
  return found;
});
const folders = on((sessionsDirectory: string, exclude: string | null) => ['a', 'b', 'c', 'd'].map((id) => kangenticSessionFolders(sessionsDirectory, id, exclude)));
type Folders = [string, string | null];

// The user's own settings, in every state the app may find them in.
const oldHook = 'node "C:/app/event-bridge.js" "C:/x/.kangentic/sessions/1/events.jsonl" tool_start tool:toolName';
const namesake = { command: 'node "C:/mine/event-bridge.js" x' };
const ownHook = { command: 'echo mine', timeout: 5 };
const settings: (string | null)[] = [
  null, '', '{}', '[]', 'null', 'no json', '{"model":"gpt-5","banner":"always","theme":"dark"}', `// Managed by Copilot\n  // another\r\n${pretty({ staff: true, url: 'https://x' })}`, `\uFEFF${pretty({ a: 1 })}`, '{\n// inside\n"a":1, "b":"// kept"}', '{"a":1} // after',
  pretty({ hooks: { preToolUse: [{ command: oldHook }, ownHook], postToolUse: [{ command: oldHook }], sessionEnd: [], agentStop: 'text', other: {} }, statusLine: { type: 'command', command: 'mine' }, defaultPermissionMode: 'manual' }), pretty({ hooks: { preToolUse: [{ command: oldHook }] }, last: 1 }), pretty({ hooks: {} }), pretty({ hooks: 'x' }), pretty({ hooks: [] }),
  pretty({ hooks: { a: [{ bash: oldHook }, { powershell: oldHook }, { command: 5, hooks: [{ command: oldHook }] }, { hooks: [{ hooks: [{ bash: oldHook }] }] }, { hooks: [ownHook] }, 'text', null, [oldHook], { prompt: oldHook }] } }),
  pretty({ hooks: { a: [{ command: 'sh \'/mnt/c/x/wsl-hooks/wsl-hook.sh\' event idle' }, namesake] } }), '{"10":1,"b":2,"1":3,"n":1e21,"big":12345678901234567890,"\\u00e9":"\\ud83d\\ude00"}',
];

const options = (more: Partial<SpawnCommandOptions>): SpawnCommandOptions => ({ agentPath: '/usr/bin/copilot', taskId: 't', cwd: '/p', permissionMode: 'default', ...more }) as SpawnCommandOptions;
const elsewhere = (place: CliPlace | null): Partial<SpawnCommandOptions> => (place ? { cliTarget: { ...place, linuxCliPath: '/home/dev/my bin/copilot' } as SpawnCommandOptions['cliTarget'] } : {});
const build = on((given: Partial<SpawnCommandOptions>, place: CliPlace | null) => hooked(() => logging(() => new CopilotAdapter().buildCommand(options({ ...given, ...elsewhere(place) })))));
type Build = Parameters<typeof build>;

const launches: Partial<SpawnCommandOptions>[] = [
  {}, { permissionMode: 'plan' }, { permissionMode: 'dontAsk', nonInteractive: true }, { permissionMode: 'acceptEdits' }, { permissionMode: 'auto' }, { permissionMode: 'auto', nonInteractive: true, prompt: 'go' }, { permissionMode: 'bypassPermissions' }, { nonInteractive: true }, { nonInteractive: true, prompt: '' },
  { sessionId: ID }, { sessionId: 'a b', resume: true, prompt: 'never given' }, { sessionId: ID, resume: true, nonInteractive: true, prompt: 'given' }, { sessionId: '' }, { model: ' gpt-5 ', effort: ' high ' }, { model: '  ', effort: '' }, { model: 'a b', effort: '$x' }, { agentPath: "C:\\Program Files\\it's\\copilot.exe" },
  { prompt: 'Fix the "login" page\nand `this` $HOME 100% it\'s \\ done!' }, { prompt: 'plain' },
];
const shells = [undefined, '', 'bash', 'powershell', 'cmd', 'fish', 'nu', 'C:\\Program Files\\Git\\bin\\bash.exe', 'wsl -d Ubuntu'];
const builds = launches.flatMap((given) => shells.map((shell): Build => [shell === undefined ? given : { ...given, shell }, null]));

const session = '/p/.kangentic/sessions/r9';
const paths = { eventsOutputPath: `${session}/events.jsonl`, statusOutputPath: `${session}/status.json` };
const server = { mcpServerEnabled: true, mcpServerUrl: 'http://127.0.0.1:4100/mcp/p/s', mcpServerToken: 'secret' };
const odd = "/p/it's $x `y` & \"z\"/s";
const sessions: Partial<SpawnCommandOptions>[] = [
  paths, { eventsOutputPath: paths.eventsOutputPath }, { statusOutputPath: paths.statusOutputPath }, { ...paths, capturePromptText: true, permissionMode: 'auto' }, { ...paths, ...server }, { ...paths, ...server, permissionMode: 'plan' }, { ...paths, ...server, permissionMode: 'auto' }, { ...paths, ...server, permissionMode: 'acceptEdits', mcpServerEnabled: undefined }, { ...paths, ...server, mcpServerEnabled: false }, { ...paths, ...server, mcpServerToken: '' }, { ...paths, ...server, mcpServerUrl: 'http://127.0.0.1:4100/mcp/p' },
  { ...server, cwd: '/p/shop' }, { ...paths, sessionId: ID, resume: true, prompt: 'x', model: 'gpt-5' }, { eventsOutputPath: `${odd}/events.jsonl`, statusOutputPath: `${odd}/status.json`, ...server },
];
/** The files of the user, in the folder of Copilot at that place. */
const ownFiles = (_given: Partial<SpawnCommandOptions>, place: CliPlace | null, own: string | null = null): Record<string, string> => {
  const home = place?.kind === 'wsl' ? place.facts.homeUnc : place?.kind === 'ssh' ? place.localHome : homeOf(process.platform);
  return { '/p/.git/HEAD': 'x', ...(own === null ? {} : { [`${home}/.copilot/settings.json`]: own, [`${home}/.copilot/config.json`]: own, [`${home}/.copilot/mcp-config.json`]: '{"mcpServers":{"mine":{}}}' }) };
};
const inside = (given: Partial<SpawnCommandOptions>): Partial<SpawnCommandOptions> => Object.fromEntries(Object.entries(given).map(([name, value]) => [name, typeof value === 'string' && value.startsWith('/p') ? `C:\\shop${value.slice(2).replaceAll('/', '\\')}` : value]));
const mirrored = (place: CliPlace): CliPlace => (place.kind === 'wsl' ? { ...place, facts: { ...place.facts, networkingMode: 'mirrored' } } : place);
const own = '{"theme":"dark"}';

// Starts sessions, and ends them as the app does.
const ending = on((given: string[], removals: [string, string | null][], more: Record<string, string>) => hooked(() => {
  const adapter = new CopilotAdapter();
  for (const name of given) {
    const [id, cwd] = name.split('@');
    adapter.buildCommand(options({ cwd, ptySessionId: id, eventsOutputPath: `/p/.kangentic/sessions/${id}/events.jsonl` }));
  }
  for (const [path, text] of Object.entries(more)) memory().files.set(path, Buffer.from(text));
  for (const [directory, id] of removals) adapter.removeHooks(directory, id ?? undefined);
}));
type Ending = Parameters<typeof ending>;
const kept = { '/p/.kangentic/sessions/one/copilot-config/session-state/a/events.jsonl': 'x' };

const START = Date.parse(NOW);
const typed = (more: object = {}): SubmissionContext => ({ type: 'command-injection', text: ' /model gpt-5 ', sentAt: START, ...more }) as SubmissionContext;
const history = (...commands: unknown[]) => JSON.stringify({ commandHistory: commands });
const confirm = on((cwds: string[], histories: Record<string, string>, context: SubmissionContext) => hooked(async () => {
  const adapter = new CopilotAdapter();
  for (const [index, cwd] of cwds.entries()) adapter.buildCommand(options({ cwd, ptySessionId: `s${index}`, eventsOutputPath: `/p/.kangentic/sessions/s${index}/events.jsonl` }));
  for (const [path, text] of Object.entries(histories)) memory().files.set(path, Buffer.from(text));
  return adapter.getSubmissionVerifier('command-injection')?.(context);
}), { fileTime: START });
type Confirm = Parameters<typeof confirm>;
const ownHistory = '/home/dev/.copilot/command-history-state.json';
const historyOf = (index: number) => `/p/.kangentic/sessions/s${index}/copilot-config/command-history-state.json`;
const confirms: Confirm[] = [
  [[], {}, typed()], [[], { [ownHistory]: history('/model gpt-5') }, typed()], [[], { [ownHistory]: history('a', 'b', 'c', 'd', ' /model gpt-5\n') }, typed()], [[], { [ownHistory]: history('a', 'b', 'c', 'd', 'e', '/model gpt-5') }, typed()], [[], { [ownHistory]: 'no json' }, typed()], [[], { [ownHistory]: history('/model gpt-5') }, typed({ text: '  ' })], [[], { [ownHistory]: history('') }, typed({ text: '' })],
  [[], { [ownHistory]: history('/model gpt-5') }, typed({ sentAt: START + 50 })], [[], { [ownHistory]: history('/model gpt-5') }, typed({ sentAt: START + 51 })], [[], { [ownHistory]: history('/model gpt-5') }, typed({ sentAt: undefined })], [[], { [ownHistory]: history('/model gpt-5') }, { type: 'paste' } as SubmissionContext],
  [['/a', '/b'], { [historyOf(1)]: history('/model gpt-5') }, typed({ cwd: '/b' })], [['/a', '/b'], { [historyOf(1)]: history('/model gpt-5') }, typed({ cwd: '/a' })], [['/a', '/b'], { [historyOf(1)]: history('/model gpt-5') }, typed()], [['/a', '/a'], { [historyOf(0)]: history('/model gpt-5') }, typed({ cwd: '/a/' })], [['/a'], { [historyOf(0)]: history('x'), [ownHistory]: history('/model gpt-5') }, typed({ cwd: '/a' })],
];

/** A command typed in the distro of `wsl()`, whose own history is the only one there is. */
const inDistro = { '//wsl.localhost/Ubuntu/home/dev/.copilot/command-history-state.json': history('/model gpt-5') };
const confirmsInDistro: Confirm[] = [[[], inDistro, typed({ cliTarget: toStoredCliTarget(wsl()) })], [[], inDistro, typed()]];

// A conversation, read whole and in pages.
const at = '2026-10-30T10:00:00.000Z';
const said = (type: string, data?: unknown, more: object = {}) => line({ type, timestamp: at, ...(data === undefined ? {} : { data }), ...more });
const result = (data: object) => said('tool.execution_complete', { toolCallId: 'call-1', ...data });
const conversation = [
  said('user.message', { content: ' Hello \u6f22 ' }, { id: 'u-1' }), said('user.message', { content: '  ' }), said('user.message', { content: 5 }), said('user.message'), said('user.message', []), said('user.message', { content: 'no time' }, { timestamp: undefined }), said('user.message', { content: 'bad time' }, { timestamp: 'not a date' }), said('user.message', { content: 'a number' }, { timestamp: 5, id: '' }), said('user.message', { content: 'a day' }, { timestamp: '2026-10-30' }),
  said('assistant.message', { reasoningText: ' think ', content: ' text ', toolRequests: [{ toolCallId: 'c', name: 'view', arguments: { path: 'a', n: [1, null, 1.0] } }, 'x', null, { name: 5, arguments: 'patch' }, {}] }, { id: 'a-1' }), said('assistant.message', { content: '', toolRequests: [] }), said('assistant.message', { reasoningText: ' ', content: '\u00a0', toolRequests: {} }), '\n', 'no json\n', '[1]\n', 'null\n',
  result({ success: true, result: { content: 'r' }, error: { message: 'e' } }), result({ success: false, result: { content: 'r' }, error: { message: 'e' } }), result({ success: false, result: { content: 'r' } }), result({ error: { message: 'e' } }), result({ success: 'false' }), said('tool.execution_complete', {}), result({ result: 'text', error: 'text' }),
  said('session.compaction_complete', { success: false, summaryContent: 'half' }), said('session.compaction_complete', { summaryContent: ' the summary ' }), said('session.compaction_complete', { success: true }), said('session.resume', {}), said('session.resume'), said('assistant.usage', { model: 'x' }), said('user.message', { content: 'half \ud83d' }), said('user.message', { content: 'the end' }),
].join('');
const texts = [null, '', conversation, conversation.replaceAll('\n', '\r\n'), conversation.slice(0, -9), documentedLog, successLog, failureLog];
const FILE = '/s/events.jsonl';
const oneFile = (text: string | null): Record<string, string> => (text === null ? { '/s/x': '' } : { [FILE]: text });
const whole = on(async (_text: string | null, windowBytes: number | null) => {
  setParseWindowBytesForTests(windowBytes ?? undefined);
  try {
    return (await parseCopilotTranscript('c-1', FILE)).map(inEntryOrder).map(withToolInput);
  } finally {
    setParseWindowBytesForTests();
  }
});
const inPages = on(async (_text: string | null, requests: TranscriptPageReadRequest[]) => {
  const pages = [];
  for (const request of requests) {
    const answer = await readCopilotTranscriptPage('c-1', FILE, request);
    pages.push(answer.status === 'ok' ? { ...answer, page: { ...answer.page, entries: answer.page.entries.map(withToolInput) } } : answer);
  }
  return pages;
});
const size = Buffer.byteLength(conversation);
const requests: TranscriptPageReadRequest[] = [
  { direction: 'before', cursor: `j:${size}`, maxBytes: 600 }, { direction: 'after', cursor: 'j:0', maxBytes: 600 }, { direction: 'around', position: Math.floor(size / 2), maxBytes: 600 }, { direction: 'around', maxBytes: 600 }, { direction: 'after', cursor: 'x', maxBytes: 600 }, { direction: 'after', cursor: 'j:0', maxBytes: 1_000_000 },
];

// What the CLI says about itself, and the models of its last sessions.
const helps: Record<string, Answer> = {
  current: { stdout: "  --model <model>  Set the AI model to use (use 'auto' to let Copilot pick)\n  --effort, --reasoning-effort <level>  Set the effort (choices: \"low\", \"medium\", 'high', x y, 5th, \"\")\n" },
  'no-auto': { stdout: '  --model <model> auto\n --reasoning-effort <level> (low, high)' }, 'no-model': { stdout: '--model\n--effort (CHOICES:  low)\nuse "auto"' }, 'no-effort': { stdout: '--model  <a b>\n--effort x\n(low)' }, empty: { stdout: '' }, failed: { exitCode: 1 }, missing: { missing: true },
};
const start = (selectedModel: unknown, more: object = {}) => line({ type: 'session.start', data: { selectedModel, ...more } });
const used = (root: string): Record<string, string> => Object.fromEntries([
  start('gpt-5'), line({ type: 'other' }) + start('claude-sonnet-4.6'), start('auto'), start(''), start(5) + start('never'), line({ type: 'session.start' }) + start('second'), line({ type: 'session.start', data: 'x' }) + line({ type: 'session.start', data: [] }) + start('no'), '', `${start('gpt-5')}{torn`,
].map((text, index) => [`${root}/.copilot/session-state/s${index}/events.jsonl`, text]));
/** More sessions than the original looks at, one of which names its model after the part it reads. */
const many = Object.fromEntries(Array.from({ length: 12 }, (_, index) => [`/home/dev/.copilot/session-state/s${String(index).padStart(2, '0')}/events.jsonl`, (index === 3 ? line({ type: 'other', text: 'x'.repeat(65_536) }) : '') + start(`model-${index}`)]));
const discover = on((_models: boolean, help: Answer, cliPath: string) => withPrograms(() => help, async () => inCapabilityOrder(JSON.parse(JSON.stringify(await new CopilotAdapter().discoverCapabilities(cliPath))))));
const discoveries = (cliPath: string) => [true, false].flatMap((models) => Object.values(helps).map((help): [boolean, Answer, string] => [models, help, cliPath]));

// A question asked without a terminal. Its session is removed after the run, and so is the file with the server's token.
interface Asked { model?: string; effort?: string; searches?: boolean; listens?: boolean; runDirectory?: string; inDistro?: boolean }
const CONFIG = 'copilot-answer-mcp.json';
const ask = on((asked: Asked, printed: Printed) => {
  const events: AnswerStreamEvent[] = [];
  const { model, effort, searches, listens, runDirectory, inDistro } = asked;
  const [cli, folder, home] = inDistro ? ['\\\\wsl.localhost\\Ubuntu\\usr\\bin\\copilot', 'C:\\p', '//wsl.localhost/Ubuntu/home/dev'] : ['/usr/bin/copilot', '/p', '/home/dev'];
  const given: AnswerFromContextOptions = { effort, runDirectory, ...(searches ? { retrieval: { url: 'http://127.0.0.1:4100/mcp/p/answer-1', token: 'secret' } } : {}), ...(listens ? { onEvent: (event) => { events.push(event); } } : {}) } as AnswerFromContextOptions;
  const run = () => withCli(printed, async () => {
    try {
      return { answer: await new CopilotAdapter().answerFromContext('Why?\n', cli, folder, model, given), events };
    } catch (error) {
      return { failed: (error as Error).message, events };
    }
  }, (args) => {
    memory().files.set(`${home}/.copilot/session-state/${args[args.indexOf('--session-id') + 1]}/events.jsonl`, Buffer.from('x'));
    return { config: [...memory().files].find(([path]) => path.endsWith(`/${CONFIG}`))?.[1].toString() ?? null };
  });
  return inDistro ? besideDistro(run).then(({ result, relays }) => ({ ...result, relays })) : run();
});
const spoken = line({ type: 'assistant.message_delta', data: { messageId: 'm', deltaContent: 'Be' } }) + line({ type: 'assistant.message', data: { messageId: 'm', content: ' Because. ' } }) + line({ type: 'result', exitCode: 0 });
const summarize = on((prompt: string, printed: Printed, model: string | null) => withCli(printed, async () => {
  try {
    return { title: await new CopilotAdapter().summarize(prompt, '/usr/bin/copilot', '/p', model === null ? undefined : { model, effort: 'low' } as never) };
  } catch (error) {
    return { failed: (error as Error).message };
  }
}));

const onHost = on((place: CliPlace, agentSessionId: string, sessionDirectory: string) => {
  const given = { agentSessionId, cliTarget: toStoredCliTarget(place) as NonNullable<ReturnType<typeof toStoredCliTarget>>, sessionDirectory };
  const adapter = new CopilotAdapter();
  return { files: adapter.remoteTranscriptFiles(given), seed: adapter.remoteResumeSeed(given) };
});

// A project that moved, and the paths the notes of its sessions hold.
const notes = (from: string) => [
  `cwd: ${from}\r\ngit_root: ${from}  \r\nbranch: main\r\n`, `  cwd:   '${from}'\n\tgit_root:"${from}"`, `cwd: "${from}'\n`, 'cwd: "\n', 'cwd: ""\n', 'cwd:\ngit_root: \n', `cwd: ${from.toUpperCase()}\n`, `cwd: ${from.replaceAll('\\', '/')}/a b/c\n`, `cwd: ${from}2\n`, `Cwd: ${from}\nother: ${from}\n`,
];
const relocate = on((from: string, to: string, _note: string) => logging(() => migrateCopilotProjectData(from, to)));
/** The note in the home of the user, and in that of a launch. */
const noted = (home: string) => (_from: string, to: string, note: string): Record<string, string> => ({ [`${home}/.copilot/session-state/a/workspace.yaml`]: note, [`${home}/.copilot/session-state/b/other`]: note, [`${to.replaceAll('\\', '/')}/.kangentic/sessions/r1/copilot-config/session-state/k/workspace.yaml`]: note });

export default {
  'copilot-home-linux': { platform: linux, call: homeFor, inputs: setHomes.map((set): [string | null, CliPlace | null] => [set, null]) },
  'copilot-home-win32': { platform: windows, call: homeFor, inputs: [...setHomes.map((set): [string | null, CliPlace | null] => [set, null]), ...setHomes.map((set): [string | null, CliPlace | null] => ['D:\\copilot', wsl(set === null ? {} : { COPILOT_HOME: set })]), [null, ssh]] },
  'copilot-locate-linux': { platform: linux, files: placed('/p', '/home/dev'), call: locate, inputs: [['/p', null], ['/p/.kangentic/worktrees/7', null], ['/q', null], ['', null]] as [string, CliPlace | null][] },
  'copilot-locate-win32': { platform: windows, files: placed('C:/p', 'C:/Users/dev'), call: locate, inputs: [['C:\\p', null], ['C:\\p\\.kangentic\\worktrees\\7', wsl()], ['C:\\q', wsl()], ['C:\\q', ssh]] as [string, CliPlace | null][] },
  'copilot-session-folders-linux': { platform: linux, files: placed('/p', '/home/dev'), call: folders, inputs: [['/p/.kangentic/sessions', null], ['/p/.kangentic/sessions', '/p/.kangentic/sessions/r1/../r1/copilot-config/'], ['/p/.kangentic/sessions', ''], ['/p/other', null], ['/none/.kangentic/sessions', null], ['/p/.kangentic/sessions/', null]] as Folders[] },
  'copilot-session-folders-win32': { platform: windows, files: placed('C:/p', 'C:/Users/dev'), call: folders, inputs: [['C:\\p\\.kangentic\\sessions', null], ['C:/p/.kangentic/sessions', 'C:/p/.kangentic/sessions/r1/copilot-config']] as Folders[] },
  'copilot-on-host': { platform: windows, files: placed('C:/p', 'C:/Users/dev'), call: onHost, inputs: ['a', 'b', 'c', 'd', '../escape', ''].flatMap((id) => [ssh, wsl()].map((place): [CliPlace, string, string] => [place, id, 'C:\\p\\.kangentic\\sessions\\r1'])) },
  'copilot-command-linux': { platform: linux, files: { '/p/a': '' }, call: build, inputs: builds },
  'copilot-command-win32': { platform: windows, files: { 'C:/p/a': '' }, call: build, inputs: [...builds, [{ shell: 'wsl -d Ubuntu', prompt: 'a "b"', sessionId: ID }, wsl()], [{ shell: 'bash', ...server }, ssh]] as Build[] },
  'copilot-session-linux': { platform: linux, files: ownFiles, call: build, inputs: [...sessions.map((given): Build => [given, null]), ...settings.map((text): [Partial<SpawnCommandOptions>, null, string | null] => [{ ...paths, permissionMode: 'auto' }, null, text]), ...settings.map((text): [Partial<SpawnCommandOptions>, null, string | null] => [{ eventsOutputPath: paths.eventsOutputPath }, null, text])] as unknown as Build[] },
  'copilot-session-win32': {
    platform: windows, files: ownFiles, call: build,
    inputs: [...sessions.map((given) => [inside(given), null, own]), ...sessions.flatMap((given) => [wsl(), mirrored(wsl()), ssh].map((place) => [{ ...inside(given), shell: 'bash' }, place, own]))] as unknown as Build[],
  },
  // The user's settings cannot be read, because a folder has their name.
  'copilot-session-refused': { platform: linux, files: { '/p/.git/HEAD': 'x', '/home/dev/.copilot/settings.json/x': '', '/home/dev/.copilot/config.json': own }, call: build, inputs: [[paths, null]] as Build[] },
  'copilot-relocate-linux': { platform: linux, files: noted('/home/dev'), call: relocate, inputs: notes('/old/shop').map((note): [string, string, string] => ['/old/shop', '/new/shop', note]) },
  'copilot-relocate-win32': { platform: windows, files: noted('C:/Users/dev'), call: relocate, inputs: notes('C:\\old\\shop').map((note): [string, string, string] => ['C:\\old\\shop', 'D:\\new\\shop', note]) },
  'copilot-session-end': {
    platform: linux, files: { '/p/a': '' }, call: ending,
    inputs: [
      [['one@/p', 'two@/p'], [], {}], [['one@/p', 'two@/p'], [['/p', 'one']], {}], [['one@/p', 'two@/p', 'three@/q'], [['/p/', null]], {}], [['one@/p'], [['/p', 'none'], ['/q', null]], {}], [['one@/p'], [['/p', 'one']], kept], [['one@/p'], [['/p', 'one'], ['/p', 'one']], {}], [['one@/p'], [['/p', '']], {}],
    ] as Ending[],
  },
  'copilot-confirm': { platform: linux, now: NOW, files: { '/p/a': '' }, call: confirm, inputs: confirms },
  'copilot-confirm-distro': { platform: windows, now: NOW, files: { 'C:/p/a': '' }, call: confirm, inputs: confirmsInDistro },
  'copilot-transcript': { platform: linux, now: NOW, files: oneFile, call: whole, inputs: texts.flatMap((text): [string | null, number | null][] => [[text, null], [text, 700], [text, 50]]) },
  'copilot-transcript-zone': { platform: linux, now: NOW, timeZone: 'America/New_York', files: oneFile, call: whole, inputs: [[said('user.message', { content: 'no zone' }, { timestamp: '2026-10-30T10:00:00' }), null]] as [string | null, number | null][] },
  'copilot-transcript-pages': { platform: linux, now: NOW, files: oneFile, call: inPages, inputs: [[null, requests], [conversation, requests], ['', requests]] as [string | null, TranscriptPageReadRequest[]][] },
  'copilot-discover-linux': { platform: linux, files: (models: boolean) => (models ? used('/home/dev') : { '/x': '' }), call: discover, inputs: discoveries('/usr/bin/copilot') },
  'copilot-discover-many': { platform: linux, files: many, call: discover, inputs: [[true, helps.current, '/usr/bin/copilot']] as [boolean, Answer, string][] },
  'copilot-discover-win32': { platform: windows, files: (models: boolean) => (models ? used('C:/Users/dev') : { 'C:/x': '' }), call: discover, inputs: discoveries('C:\\100% real\\copilot.cmd') },
  'copilot-ask': {
    platform: linux, now: NOW, files: { '/p/a': '', '/home/dev/.copilot/session-state/other/events.jsonl': 'x' }, call: ask,
    inputs: [
      [{}, { stdout: spoken }], [{ model: 'gpt-5', effort: 'high', listens: true }, { stdout: spoken }], [{ model: '', effort: '' }, { stdout: spoken }], [{ searches: true, listens: true }, { stdout: spoken }], [{ searches: true, runDirectory: '' }, { stdout: spoken }],
      [{ searches: true }, { stdout: '', stderr: 'error: signed out', code: 1 }], [{}, { stdout: line({ type: 'session.error', data: { message: 'Rate limited' } }) + line({ type: 'result', exitCode: 1 }) }], [{}, { stdout: '' }], [{ listens: true }, { stdout: spoken.trimEnd() }],
      // It speaks, and then the run fails.
      [{ listens: true }, { stdout: line({ type: 'assistant.message', data: { messageId: 'm', content: 'Half' } }), stderr: 'error: lost', code: 1 }],
    ] as [Asked, Printed][],
  },
  'copilot-ask-distro': {
    platform: windows, now: NOW, files: { 'C:/p/a': '', '//wsl.localhost/Ubuntu/home/dev/.copilot/session-state/other/events.jsonl': 'x' }, call: ask,
    inputs: [[{ inDistro: true }, { stdout: spoken }], [{ inDistro: true, searches: true }, { stdout: spoken }], [{ inDistro: true, searches: true, runDirectory: '' }, { stdout: spoken }]] as [Asked, Printed][],
  },
  'copilot-summarize': { platform: linux, now: NOW, files: { '/p/a': '' }, call: summarize, inputs: [['Fix\n the login', { stdout: spoken }, null], ['a', { stdout: spoken }, 'gpt-5'], ['a', { stdout: 'no json' }, null]] as [string, Printed, string | null][] },
};
