import { KimiAdapter } from '../../../../../../../src/main/agent/adapters/kimi/kimi-adapter';
import { kimiCodeHome, kimiConfigPath, kimiCredentialsDir, kimiSessionIndexPath } from '../../../../../../../src/main/agent/adapters/kimi/kimi-home';
import { kimiProjectMcpConfigProblem, removeKimiProjectMcpConfig, writeKimiProjectMcpConfig } from '../../../../../../../src/main/agent/adapters/kimi/mcp-config';
import { KimiSessionHistoryParser, locateKimiWireFile } from '../../../../../../../src/main/agent/adapters/kimi/session-history-parser';
import { findKimiSessionDir, kimiSessionDeleted, kimiSessionsForWorkDir } from '../../../../../../../src/main/agent/adapters/kimi/session-index';
import { statKimiSubagentTranscripts } from '../../../../../../../src/main/agent/adapters/kimi/subagent-transcripts';
import { parseKimiTranscript, parseKimiTranscriptWindow, readKimiTranscriptPage } from '../../../../../../../src/main/agent/adapters/kimi/transcript-parser';
import type { SpawnCommandOptions, TranscriptPageReadRequest } from '../../../../../../../src/main/agent/agent-adapter';
import { toStoredCliTarget, type CliPlace } from '../../../../../../../src/main/agent/shared/cli-target';
import { setParseWindowBytesForTests } from '../../../../../../../src/main/agent/shared/transcript-truncation';
import type { SessionHistoryParseResult } from '../../../../../../../src/shared/types';
import upstreamCompaction from '../../../../../../../tests/fixtures/kimi-upstream-sample-compaction-wire.jsonl';
import upstreamMain from '../../../../../../../tests/fixtures/kimi-upstream-sample-main-wire.jsonl';
import recordedWire from '../../../../../../../tests/fixtures/kimi-2.5.1-wire.jsonl';
import backgroundFlagged from '../../../../../../../tests/fixtures/kimi-background/kimi-2.9.1-wire-flagged.jsonl';
import backgroundForeground from '../../../../../../../tests/fixtures/kimi-background/kimi-2.9.1-wire-foreground.jsonl';
import backgroundLaunch from '../../../../../../../tests/fixtures/kimi-background/kimi-2.9.1-wire-launch.jsonl';
import backgroundStopped from '../../../../../../../tests/fixtures/kimi-background/kimi-2.9.1-wire-stopped.jsonl';
import backgroundTimeout from '../../../../../../../tests/fixtures/kimi-background/kimi-2.9.1-wire-timeout.jsonl';
import { documented } from './kimi-texts';
import { inEntryOrder, inReadingOrder } from '../../../copilot/fixtures/record/plain';
import { besideDistro, each, JANUARY, linux, logging, on, ssh, windows, withCli, withPrograms, wsl, type Answer, type Printed } from '../../../copilot/fixtures/record/computer';

const NOW = '2026-01-01T00:00:00.000Z';
const HOME = '/home/dev/.kimi-code';
const line = (value: unknown) => `${JSON.stringify(value)}\n`;

const homes = (place: CliPlace | null) => [kimiCodeHome(place), kimiSessionIndexPath(place), kimiConfigPath(place), kimiCredentialsDir(place)];
const homeFor = (set: string | null, place: CliPlace | null) => on(() => homes(place), { env: set === null ? {} : { KIMI_CODE_HOME: set } })();
const setHomes = [null, '', '  ', '/data/kimi', ' /data/kimi ', '~', '~/kimi', '~\\kimi', '~kimi', 'relative/kimi', 'D:\\kimi', 'D:/kimi/', '\\kimi'];

// The list of sessions, as each place writes its folders.
const listed = (sessionId: string, sessionDir: string | null, workDir: string | null, more: object = {}) => line({ sessionId, sessionDir, workDir, ...more });
const index = [
  listed('a', '/s/a', '/w'), listed('b', '/s/b', '/w/'), listed('c', 'sessions/c', '/w'), listed('d', '/s/d', '/W'), listed('e', '/s/e', '/w'), listed('e', null, null, { deleted: true }), listed('f', '/s/f', '/w'), listed('f', null, null, { deleted: true }), listed('f', '/s/f2', '/w'), listed('g', '/s/g', null), listed('g', null, '/w'),
  listed('a', '/s/a2/../a3', '/w'), listed('h', '/home/dev/.kimi-code/sessions/h', '/home/dev/shop'), listed('i', 'C:\\s\\i', 'C:\\w'), listed('j', 'c:/s/./j', 'c:/W/'), listed('k', '\\\\server\\s\\k', '\\\\server\\w'), listed('l', '/elsewhere/l', '/mnt/c/w'), listed('b', null, '/w'),
].join('');
const ids = ['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i', 'j', 'k', 'l', 'none'];
const wires = ['/s/a3', '/home/dev/.kimi-code/sessions/c', 'C:/Users/dev/.kimi-code/sessions/c', 'C:/s/i', '//wsl.localhost/Ubuntu/s/b', 'C:/hosts/host-1/home/.kimi-code/sessions/h'].map((folder) => `${folder}/agents/main/wire.jsonl`);
const placed = Object.fromEntries([...['/home/dev', 'C:/Users/dev', '//wsl.localhost/Ubuntu/home/dev', 'C:/hosts/host-1/home'].map((home) => [`${home}/.kimi-code/session_index.jsonl`, index]), ...wires.map((wire) => [wire, ''])]);
const sessions = on((place: CliPlace | null, folders: string[][]) => ({
  found: ids.map((id) => [findKimiSessionDir(id, place), locateKimiWireFile(id, place), kimiSessionDeleted(id, place)]),
  inFolder: folders.map((folder) => kimiSessionsForWorkDir(folder, place)),
}));
const folders = [['/w'], ['/w', '/W'], ['C:/W'], ['\\\\SERVER\\w'], ['/mnt/c/w'], ['/home/dev/shop'], [], ['/none']];

// Lines of a session's file.
const loop = (event: Record<string, unknown>, time: unknown = 1_792_000_000_000) => line({ type: 'context.append_loop_event', agentId: 'main', event, time });
const call = (toolCallId: unknown, name: unknown, args: unknown) => loop({ type: 'tool.call', stepUuid: 's', toolCallId, name, args });
const result = (toolCallId: unknown, output: unknown, isError?: boolean) => loop({ type: 'tool.result', toolCallId, result: { output, ...(isError === undefined ? {} : { isError }) } });
const record = (type: string, more: object = {}, time: unknown = 1_792_000_001_000) => line({ type, ...more, time });
const typed = (text: unknown, more: object = {}) => record('turn.prompt', { input: [{ type: 'text', text }], ...more });
const usage = (values: unknown) => loop({ type: 'step.end', uuid: 'u', usage: values });
const chunks: string[][] = [
  [''], [recordedWire], [upstreamMain], [upstreamCompaction], [backgroundLaunch], [backgroundTimeout], [backgroundStopped], [backgroundFlagged], [backgroundForeground],
  [recordedWire.slice(0, recordedWire.indexOf('\n', recordedWire.length / 2) + 1), recordedWire.slice(recordedWire.indexOf('\n', recordedWire.length / 2) + 1)],
  [typed('hello')], [typed('hello').replace('\n', '\r\n') + typed('  ')], [record('turn.prompt', { input: 'plain' }) + record('turn.steer', { input: [{ type: 'image' }, { type: 'text', text: 'steer' }] }) + record('turn.prompt', {})],
  [record('turn.ended', { reason: 'completed' })], [record('turn.ended', { reason: 'cancelled' })], [record('turn.ended')],
  ...[undefined, null, 'x', {}, { name: 'N', code: 'C', message: 'M' }, { name: '', code: 'C', message: 'M' }, { name: 5, message: 'M' }, { message: '' }].map((error) => [record('turn.ended', { reason: 'failed', error })]),
  [record('turn.step.retrying') + record('turn.step.retrying', { errorName: '' }) + record('turn.step.retrying', { errorName: 'Overloaded' }) + record('turn.step.interrupted') + record('turn.step.interrupted', { reason: '' }) + record('turn.step.interrupted', { reason: 5 }) + record('turn.step.interrupted', { reason: 'user' })],
  [loop({ type: 'step.begin' })], [loop({ type: 'step.begin' }) + record('turn.ended')], [record('interaction.request', { kind: 'approval' })], [record('interaction.request', { kind: 'question' }) + record('interaction.resolved')], [typed('a') + record('interaction.request', { kind: 'other' }) + record('interaction.request')],
  [record('subagent.spawned', { subagentId: 'agent-0', subagentName: 'explore' }) + record('subagent.spawned') + record('subagent.spawned', { subagentId: '', subagentName: '' }) + record('subagent.completed', { subagentId: 'agent-0' }) + record('subagent.failed') + record('subagent.cancelled', { subagentId: 5 })],
  [record('full_compaction.begin') + record('plan_mode.enter') + record('plan_mode.exit')],
  [record('token_counting.measured', { tokens: 100 }) + record('token_counting.rebased', { tokens: 80 }) + record('token_counting.truncated', { tokens: '5' })], [record('token_counting.turn_recorded', { tokens: 0 })], [record('token_counting.measured', { tokens: -1.5 }) + record('llm.request', { modelAlias: 'kimi-code/k3' })],
  [record('llm.request', { modelAlias: 'kimi-code/k3', model: 'k3' }) + record('token_counting.measured', { tokens: 262_144 })], [record('llm.request', { modelAlias: 'gpt-4.1' })], [record('llm.request', { modelAlias: 'unknown', model: 'm' })], [record('llm.request', { model: 'kimi-code/k3' })], [record('llm.request', { modelAlias: '', model: '' })], [record('llm.request', { modelAlias: 'kimi-code/k3' }) + record('llm.request', { modelAlias: 'unknown' }) + record('token_counting.measured', { tokens: 9 })],
  [record('usage.record', { model: 'm' }) + record('usage.record', { model: 'n' })], [record('llm.request', { model: 'a' }) + record('usage.record', { model: 'm' })], [record('usage.record')],
  ...[{ inputOther: 10, output: 5, inputCacheRead: 3, inputCacheCreation: 2 }, { output: 5 }, { inputOther: 10 }, { inputCacheRead: 3 }, { inputCacheCreation: 2 }, {}, null, { inputOther: '10', output: null }, { inputOther: 0.1, inputCacheRead: 0.2 }].map((values) => [usage(values)]), [usage({ inputOther: 10, output: 5 }) + usage({ inputCacheRead: 3 })],
  [call('t1', 'Bash', { command: 'npm test' }) + result('t1', 'ok')], [call('t1', 'Read', { path: 'a' }) + call('t2', 'Bash', '{"command":"ls"}') + result('t1', 'x') + result('t2', 'x', true) + result('t1', 'again')],
  [call('t1', 'Bash', { command: `${'x'.repeat(1_999)}\u{1f600}tail` }) + call('t2', 'Bash', { command: '\u6f22'.repeat(2_500) })], [call('t1', 'Bash', { command: '  ' }) + call('t2', 'Bash', 'not json') + call('t3', 'Bash', '"text"') + call('t4', 'Bash', undefined) + call('t5', 'Bash', { command: 5 }) + call('t6', 'Read', { command: 'ls' })],
  [call(undefined, 'Read', {}) + call('', 'Read', {}) + call(5, undefined, {}) + call('t', '', {}) + result(undefined, 'x') + result('', 'x')],
  [call('p', 'ExitPlanMode', {}) + result('p', 'Exited plan mode. Go on.')], [call('p', 'ExitPlanMode', {}) + result('p', 'Plan rejected')], [call('p', 'Read', {}) + result('p', [{ type: 'text', text: '\n  Exited plan mode.' }])], [result('p', 'Exited plan mode.', true) + result('q', ' exited plan mode.') + result('r', '\uFEFFExited plan mode.')],
  [call('t1', 'Read', {}), result('t1', 'x')], [call('t1', 'Read', {}), record('turn.ended'), result('t1', 'x')], [loop({ type: 'tool.result', toolCallId: 't', result: 'x' }) + loop({ type: 'tool.result', toolCallId: 't' }) + loop({ type: 'other' }) + record('context.append_loop_event', { event: 'x' }) + record('context.append_loop_event')],
  ...['task.started', 'task.terminated'].map((type) => [undefined, 'x', { kind: 'process' }, { kind: 'agent', taskId: 't' }, { kind: 'process', taskId: '' }, { kind: 'process', taskId: 't', command: 'npm run dev' }, { kind: 'process', taskId: 't', command: 'npm run dev # --kangentic-no-activity-hold' }, { kind: 'process', taskId: 't', command: 5 }].map((info) => record(type, { info })).join('')).map((text) => [text]),
  [typed('t', { time: 5 }) + line({ type: 'turn.prompt', input: 'no time' }) + record('turn.prompt', { input: 'seconds' }, 1_792_000_000.5) + record('turn.prompt', { input: 'text time' }, '5') + record('turn.prompt', { input: 'negative' }, -5)],
  [`no json\n[1]\nnull\n"x"\n{"type":5}\n{"type":"other"}\n{"type":"toString"}\n${typed('after')}half {`], [typed('half an emoji \ud83d')],
  [record('llm.request', { modelAlias: 'sizeless' }) + record('token_counting.measured', { tokens: 9 })],
];
/** Only the case about it has the model with no size, so the config of every other case stays as it was recorded. */
const configOf = (parts: string[]) => documented + (parts.some((part) => part.includes('"sizeless"')) ? '\n[models.sizeless]\nprovider = "openai"\nmodel = "gpt-4.1"\ndisplay_name = "Sizeless"\n' : '');
const history = on(async (parts: string[], session: 'alone' | 'session' | 'background') => {
  const parse = session === 'alone' ? KimiSessionHistoryParser.parse : KimiSessionHistoryParser.createParse(session === 'background' ? { reportsBackgroundCommands: true } : {});
  const answers: SessionHistoryParseResult[] = [];
  for (const part of parts) answers.push(inReadingOrder(parse(part, 'append')));
  return answers;
});
type Session = Parameters<typeof history>[1];

// A conversation, read whole, in windows and in pages.
const part = (text: unknown, type = 'text') => loop({ type: 'content.part', part: { type, text } });
const conversation = [
  line({ type: 'metadata', protocol_version: '1.5', created_at: 1 }), typed(' Hello \u6f22 '), loop({ type: 'step.begin' }), part('thinking', 'think'), part('One '), part('two.', undefined), part(''), part(5), loop({ type: 'step.end' }), call('t1', 'Bash', { command: 'ls', n: [1, null] }), result('t1', [{ type: 'text', text: 'a' }, { type: 'text', text: 'b' }]), '\n', 'no json\n', '[1]\n',
  part('  '), record('turn.ended'), typed('  '), typed('a summary', { origin: 'compaction_summary' }), record('turn.steer', { input: 'steer', origin: { kind: 'user' } }), part('cut off by a call'), call(undefined, '', undefined), result(undefined, undefined, true), loop({ type: 'tool.result', toolCallId: 't2', result: 'x' }), part('cut off by a prompt'), typed('next'),
  record('context.apply_compaction', { summary: ' the summary ' }), record('context.apply_compaction', { summary: 5, contextSummary: 'context' }), record('context.apply_compaction', { summary: '  ' }), record('context.apply_compaction'), loop({ type: 'tool.call', toolCallId: 't3', name: 'Read', args: null }), record('context.append_loop_event', { event: 'x' }), line({ type: 'turn.prompt', input: 'no time' }), part('the end'),
].join('');
const texts = [null, '', conversation, conversation.replaceAll('\n', '\r\n'), conversation.slice(0, -9), recordedWire, upstreamMain, upstreamCompaction];
const FILE = '/s/wire.jsonl';
const oneFile = (text: string | null): Record<string, string> => (text === null ? { '/s/x': '' } : { [FILE]: text });
const whole = on(async (_text: string | null, windowBytes: number | null) => {
  setParseWindowBytesForTests(windowBytes ?? undefined);
  try {
    return (await parseKimiTranscript('c-1', FILE)).map(inEntryOrder);
  } finally {
    setParseWindowBytesForTests();
  }
});
const inWindows = on(async (_text: string | null, maxBytes: number) => {
  const answers = [];
  let startByte = 0;
  for (let turn = 0; turn < 200; turn += 1) {
    const answer = await parseKimiTranscriptWindow('c-1', FILE, startByte, maxBytes);
    answers.push(answer);
    if (answer.nextByteOffset <= startByte) break;
    startByte = answer.nextByteOffset;
  }
  return answers;
});
const inPages = on(async (_text: string | null, requests: TranscriptPageReadRequest[]) => {
  const answers = [];
  for (const request of requests) answers.push(await readKimiTranscriptPage('c-1', FILE, request));
  return answers;
});
const size = Buffer.byteLength(conversation);
const requests: TranscriptPageReadRequest[] = [
  { direction: 'before', cursor: `j:${size}`, maxBytes: 600 }, { direction: 'after', cursor: 'j:0:0', maxBytes: 600 }, { direction: 'around', position: Math.floor(size / 2), maxBytes: 600 }, { direction: 'around', maxBytes: 600 }, { direction: 'after', cursor: 'x', maxBytes: 600 }, { direction: 'after', cursor: 'j:0', maxBytes: 1_000_000 },
];

// The project's MCP file, in every state the app may find it in.
const relay = { command: 'C:/app/agent-hook.exe', args: ['mcp-relay-bridge'] };
const other = { url: 'https://example.invalid' };
const pretty = (value: unknown) => JSON.stringify(value, null, 2);
const configs: (string | null)[] = [
  null, '', '{}', 'no json', '[]', 'null', '5', '{"mcpServers":null}', '{"mcpServers":[]}', '{"mcpServers":"x"}', '{"mcpServers":{}}',
  pretty({ mcpServers: { kangentic: relay } }), pretty({ mcpServers: { kangentic: { args: relay.args, command: relay.command } } }), pretty({ mcpServers: { kangentic: { ...relay, more: 1 } } }), pretty({ mcpServers: { kangentic: null } }), pretty({ mcpServers: { kangentic: other, mine: other } }), pretty({ mcpServers: { mine: other, kangentic: relay }, before: 1, after: [1.0, { b: 1, a: 2 }] }),
  '{"z":1,"mcpServers":{"b":{"url":"x"},"a":1},"a":"\\u00e9\\ud83d\\ude00","n":1e21,"big":12345678901234567890}', '{"10":1,"b":2,"1":3,"mcpServers":{"2":{},"z":{},"1":{}}}', `\uFEFF${pretty({ mcpServers: {} })}`, '{"mcpServers":{},"mcpServers":{"last":{}}}', '{"a":{},"mcpServers":{"kangentic":{}}}', '{"\\u0000":"\\u007f\\u2028"}',
];
const project = (config: string | null, setup = 'git'): Record<string, string> => ({
  ...(setup === 'git' ? { '/p/.git/HEAD': 'x' } : { '/p/a': '' }), ...(setup === 'folder-is-file' ? { '/p/.kimi-code': 'x' } : {}), ...(setup === 'config-is-folder' ? { '/p/.kimi-code/mcp.json/x': '' } : {}), ...(config === null ? {} : { '/p/.kimi-code/mcp.json': config }),
});
const projects = [...configs.map((config): [string | null, string] => [config, 'git']), [null, 'no-git'], [null, 'folder-is-file'], [null, 'config-is-folder']] as [string | null, string][];
const edit = (change: () => unknown) => on(() => logging(change));

// The CLI's command, with no MCP server: the relay the port starts is another program than the original's.
const options = (more: Partial<SpawnCommandOptions>): SpawnCommandOptions => ({ agentPath: '/usr/bin/kimi', taskId: 't', cwd: '/p', permissionMode: 'default', mcpServerEnabled: false, ...more }) as SpawnCommandOptions;
const launches: Partial<SpawnCommandOptions>[] = [
  {}, { permissionMode: 'plan' }, { permissionMode: 'auto' }, { permissionMode: 'bypassPermissions', model: 'kimi-code/k3' }, { permissionMode: 'acceptEdits', model: '  ' }, { sessionId: 'session_1', resume: true, model: ' a b ', permissionMode: 'dontAsk' }, { sessionId: '', prompt: 'never on the command line' }, { agentPath: "C:\\Program Files\\it's\\kimi.exe", model: '$x `y` "z"' }, { sessionId: 'a b' }, { mcpServerEnabled: true }, { mcpServerEnabled: true, mcpServerUrl: 'http://x', mcpServerToken: '' },
];
const shells = [undefined, 'bash', 'powershell', 'cmd', 'fish', 'nu'];
const build = on((given: Partial<SpawnCommandOptions>, onWsl: boolean) => new KimiAdapter().buildCommand(options({ ...given, ...(onWsl ? { cliTarget: { ...wsl(), linuxCliPath: '/home/dev/my bin/kimi' } as SpawnCommandOptions['cliTarget'] } : {}) })));
const builds = launches.flatMap((given) => shells.map((shell): [Partial<SpawnCommandOptions>, boolean] => [shell ? { ...given, shell } : given, false])).concat([[{ model: 'a b', shell: 'wsl' }, true]]);
const server = { mcpServerUrl: 'http://127.0.0.1:4100/mcp/p/s', mcpServerToken: 'secret' };
const environments: Partial<SpawnCommandOptions>[] = [{}, { effort: 'high' }, { effort: '  ' }, { effort: ' max ' }, { ...server, mcpServerEnabled: true }, { ...server, mcpServerEnabled: undefined, effort: 'low' }, { ...server }, { mcpServerEnabled: true, mcpServerUrl: 'x' }];

const signIns: Record<string, Record<string, string>> = {
  nothing: { '/home/dev/x': '' }, credentials: { [`${HOME}/credentials/kimi.json`]: '{}' }, 'other-file': { [`${HOME}/credentials/kimi.lock`]: '' }, config: { [`${HOME}/config.toml`]: documented }, 'config-without-models': { [`${HOME}/config.toml`]: 'default_model = "x"' }, both: { [`${HOME}/credentials/x.txt`]: '', [`${HOME}/config.toml`]: '[models.a]' },
};
const help = 'Usage: kimi\n  --model TEXT\n';
const cliAnswers: Record<string, Answer> = { help: { stdout: help }, 'old-help': { stdout: 'Usage: kimi\n' }, failed: { exitCode: 1 }, missing: { missing: true } };
const discover = on((_config: string | null, answer: string, cliPath: string) => withPrograms(() => cliAnswers[answer], async () => JSON.parse(JSON.stringify(await new KimiAdapter().discoverCapabilities(cliPath)))));
const discoveries = (cliPath: string) => [documented, null].flatMap((config) => Object.keys(cliAnswers).map((answer): [string | null, string, string] => [config, answer, cliPath]));

const spoken = JSON.stringify({ role: 'assistant', content: 'Fix The Login' });
const summarize = on((prompt: string, printed: Printed, model: string | null) => withCli(printed, async () => {
  try {
    return { title: await new KimiAdapter().summarize(prompt, '/usr/bin/kimi', '/p', model === null ? undefined : { model } as never) };
  } catch (error) {
    return { failed: (error as Error).message };
  }
}));

const MINUTE = 60_000;
const START = JANUARY;
const captured = [listed('old', '/s/old', '/w'), listed('elsewhere', '/s/elsewhere', '/x'), listed('new', '/s/new', '/w')].join('');
/** Ten minutes after the launch, when the original looks once and stops. */
const capture = (spawnedAtMs: number, cwd: string, place: CliPlace | null, claimed: string[] | null, maxAttempts: number | null) => KimiSessionHistoryParser.captureSessionIdFromFilesystem({
  spawnedAt: new Date(spawnedAtMs), cwd, cliTarget: toStoredCliTarget(place), ...(claimed ? { claimedSessionIds: () => new Set(claimed) } : {}), ...(maxAttempts === null ? {} : { maxAttempts }),
});
type Capture = Parameters<typeof capture>;
const evidence = (spawnedAtMs: number | null, cwd: string, place: CliPlace | null, claimed: string[] | null) => KimiSessionHistoryParser.storeEvidence({
  agentSessionId: null, spawnedAt: spawnedAtMs === null ? null : new Date(spawnedAtMs), cwd, cliTarget: toStoredCliTarget(place), ...(claimed ? { claimedSessionIds: new Set(claimed) } : {}),
} as unknown as Parameters<typeof KimiSessionHistoryParser.storeEvidence>[0]);
type Evidence = Parameters<typeof evidence>;
const capturedFiles = { [`${HOME}/session_index.jsonl`]: captured, '/s/old/x': '', '/s/elsewhere/x': '', '/s/new/x': '' };
/** The newest session of a folder is listed, and its own folder is gone. */
const goneFiles = { [`${HOME}/session_index.jsonl`]: listed('kept', '/s/kept', '/w') + listed('gone', '/s/gone', '/w') + listed('gone-too', '/s/gone-too', '/x'), '/s/kept/x': '' };
const distroFiles = { '//wsl.localhost/Ubuntu/home/dev/.kimi-code/session_index.jsonl': listed('d', '/s/d', '/mnt/c/w'), '//wsl.localhost/Ubuntu/s/d/x': '' };
const atStart = { fileTime: START };

export default {
  'kimi-home-linux': { platform: linux, call: homeFor, inputs: setHomes.map((set): [string | null, CliPlace | null] => [set, null]) },
  'kimi-home-win32': { platform: windows, call: homeFor, inputs: [...setHomes.map((set): [string | null, CliPlace | null] => [set, null]), ...setHomes.map((set): [string | null, CliPlace | null] => ['D:\\kimi', wsl(set === null ? {} : { KIMI_CODE_HOME: set })]), [null, ssh]] },
  'kimi-sessions-linux': { platform: linux, files: placed, call: sessions, inputs: [[null, folders]] as [CliPlace | null, string[][]][] },
  'kimi-sessions-win32': { platform: windows, files: placed, call: sessions, inputs: [[null, folders], [wsl(), folders], [ssh, folders]] as [CliPlace | null, string[][]][] },
  'kimi-history': { platform: linux, now: NOW, files: (parts: string[]) => ({ [`${HOME}/config.toml`]: configOf(parts) }), call: history, inputs: chunks.flatMap((parts): [string[], Session][] => (['alone', 'session', 'background'] as const).map((session) => [parts, session])) },
  'kimi-transcript': { platform: linux, now: NOW, files: oneFile, call: whole, inputs: texts.flatMap((text): [string | null, number | null][] => [[text, null], [text, 700], [text, 50]]) },
  'kimi-transcript-windows': { platform: linux, now: NOW, files: oneFile, call: inWindows, inputs: texts.flatMap((text): [string | null, number][] => [[text, 1_500], [text, 1_000_000]]) },
  'kimi-transcript-pages': { platform: linux, now: NOW, files: oneFile, call: inPages, inputs: [[null, requests], [conversation, requests], ['', requests]] as [string | null, TranscriptPageReadRequest[]][] },
  'kimi-subagent-signature': {
    platform: linux,
    files: (setup: string): Record<string, string> => ({ none: { '/s/x': '' }, main: { '/s/agents/main/wire.jsonl': 'main' }, two: { '/s/agents/main/wire.jsonl': 'main', '/s/agents/agent-0/wire.jsonl': '12345', '/s/agents/agent-1/wire.jsonl': '1', '/s/agents/agent-2/other': '1', '/s/agents/file': '1' }, many: { '/s/agents/main/wire.jsonl': 'main', '/s/agents/agent-0/wire.jsonl': '1', '/s/agents/agent-10/wire.jsonl': '12', '/s/agents/agent-1/wire.jsonl': '123' } })[setup] ?? {},
    call: on(() => statKimiSubagentTranscripts('/s'), atStart),
    inputs: each(['none', 'main', 'two', 'many']),
  },
  'kimi-mcp-write': { platform: linux, files: project, call: edit(() => writeKimiProjectMcpConfig('/p', relay)), inputs: projects.filter(([, setup]) => setup !== 'folder-is-file' && setup !== 'config-is-folder') },
  'kimi-mcp-unusable': { platform: linux, files: project, call: edit(() => [writeKimiProjectMcpConfig('/p', relay), kimiProjectMcpConfigProblem('/p')]), inputs: projects.filter(([, setup]) => setup === 'folder-is-file' || setup === 'config-is-folder') },
  'kimi-mcp-problem': { platform: linux, files: project, call: on(() => new KimiAdapter().kangenticMcpBlockedReason('/p')), inputs: projects },
  'kimi-mcp-remove': { platform: linux, files: project, call: edit(() => removeKimiProjectMcpConfig('/p')), inputs: projects },
  'kimi-command-linux': { platform: linux, files: { '/p/a': '' }, call: build, inputs: builds.filter(([, onWsl]) => !onWsl) },
  'kimi-command-win32': { platform: windows, files: { 'C:/p/a': '' }, call: build, inputs: builds },
  'kimi-environment': { call: (given: Partial<SpawnCommandOptions>) => new KimiAdapter().buildEnv(options(given)), inputs: each(environments) },
  'kimi-signed-in': { platform: linux, files: (setup: string) => signIns[setup], call: on(() => new KimiAdapter().probeAuth('/usr/bin/kimi')), inputs: each(Object.keys(signIns)) },
  'kimi-signed-in-distro': {
    platform: windows, files: (setup: string): Record<string, string> => (setup === 'nothing' ? { 'C:/Users/dev/.kimi-code/credentials/kimi.json': '{}' } : { '//wsl.localhost/Ubuntu/home/dev/.kimi-code/credentials/kimi.json': '{}' }),
    call: on((_setup: string, reachable: boolean) => besideDistro(() => new KimiAdapter().probeAuth('\\\\wsl.localhost\\Ubuntu\\usr\\bin\\kimi'), undefined, () => reachable).then(({ result }) => result)),
    inputs: [['nothing', true], ['credentials', true], ['credentials', false]] as [string, boolean][],
  },
  'kimi-discover-linux': { platform: linux, files: (config: string | null) => (config === null ? { '/x': '' } : { [`${HOME}/config.toml`]: config }), call: discover, inputs: discoveries('/usr/bin/kimi') },
  'kimi-discover-win32': { platform: windows, files: (config: string | null) => (config === null ? { 'C:/x': '' } : { 'C:/Users/dev/.kimi-code/config.toml': config }), call: discover, inputs: discoveries('C:\\100% real\\kimi.cmd') },
  'kimi-summarize': {
    platform: linux, files: { '/p/a': '' }, call: summarize,
    inputs: [['Fix the login', { stdout: spoken }, null], ['Fix\n the \r\n\r\n login\n', { stdout: `${JSON.stringify({ role: 'tool', content: 'x' })}\n${spoken}\n` }, 'kimi-code/k3'], ['a', { stdout: spoken }, ''], ['a', { stdout: 'no json' }, null], ['a', { stdout: '', stderr: 'error: signed out', code: 1 }, null]] as [string, Printed, string | null][],
  },
  'kimi-capture': {
    platform: linux, now: new Date(START + 10 * MINUTE).toISOString(), files: capturedFiles, call: on(capture, atStart),
    inputs: [
      [START, '/w', null, null, null], [START + 5_000, '/w', null, null, null], [START + 5_001, '/w', null, null, null], [START, '/w/', null, ['new'], null], [START, '/w', null, ['new', 'old'], null], [START, '/x', null, null, null], [START, '/none', null, null, null], [START, '/w', null, null, 0], [START, '/w', ssh, null, null], [START + 10 * MINUTE, '/w', null, null, 0],
    ] as Capture[],
  },
  'kimi-capture-gone': { platform: linux, now: new Date(START + 10 * MINUTE).toISOString(), files: goneFiles, call: on(capture, atStart), inputs: [[START, '/w', null, null, null], [START, '/x', null, null, null]] as Capture[] },
  'kimi-capture-distro': { platform: windows, now: new Date(START + 10 * MINUTE).toISOString(), files: distroFiles, call: on(capture, atStart), inputs: [[START + 30_000, 'C:\\w', wsl(), null, null], [START + 30_001, 'C:\\w', wsl(), null, null], [START, 'C:\\x', wsl(), null, null]] as Capture[] },
  'kimi-evidence': {
    platform: linux, files: (_at: number | null, cwd: string) => (cwd === '/no-list' ? { '/x': '' } : cwd === '/list-is-folder' ? { [`${HOME}/session_index.jsonl/x`]: '' } : capturedFiles), call: on(evidence, atStart),
    inputs: [[null, '/w', null, null], [START, '/w', null, null], [START + 5_001, '/w', null, null], [START, '/none', null, null], [START, '/w', null, ['new', 'old']], [START, '/w', null, ['new']], [START, '/w', ssh, null], [null, '/no-list', null, null], [START, '/no-list', null, null], [START, '/list-is-folder', null, null]] as Evidence[],
  },
  'kimi-evidence-distro': { platform: windows, files: distroFiles, call: on(evidence, atStart), inputs: [[START + 30_000, 'C:\\w', wsl(), null], [START + 30_001, 'C:\\w', wsl(), null]] as Evidence[] },
  'kimi-remote': {
    platform: windows, files: placed,
    call: on((place: CliPlace, agentSessionId: string, cwd: string) => {
      const adapter = new KimiAdapter();
      const cliTarget = toStoredCliTarget(place) as NonNullable<ReturnType<typeof toStoredCliTarget>>;
      const list = adapter.remoteTranscriptIndex({ cwd, cliTarget });
      return { files: adapter.remoteTranscriptFiles({ agentSessionId, cliTarget }), index: list && { path: list.path, folder: list.folder, ids: list.sessionIdsIn(index) } };
    }),
    inputs: [[ssh, 'h', 'C:\\shop'], [ssh, 'none', 'C:\\shop\\packages'], [wsl(), 'h', 'C:\\shop']] as [CliPlace, string, string][],
  },
};
