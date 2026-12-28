import { DroidAdapter, DroidDetector } from '../../../../../../../../src/main/agent/adapters/droid';
import { droidBrowserServerNames } from '../../../../../../../../src/main/agent/adapters/droid/browser-servers';
import { parseDroidExecHelpModels } from '../../../../../../../../src/main/agent/adapters/droid/capability-discovery';
import { droidPermissionFlags } from '../../../../../../../../src/main/agent/adapters/droid/command-builder';
import { droidExecModelArgs } from '../../../../../../../../src/main/agent/adapters/droid/droid-adapter';
import { buildDroidHookSettings, droidBrowserPolicySpec, droidDesignEditSpec, parseDroidSessionIdFromHook, parseDroidSessionStart } from '../../../../../../../../src/main/agent/adapters/droid/hook-manager';
import { drawsDroidIdlePrompt } from '../../../../../../../../src/main/agent/adapters/droid/idle-prompt';
import { migrateDroidProjectData } from '../../../../../../../../src/main/agent/adapters/droid/project-relocation';
import { cwdToSessionSlug } from '../../../../../../../../src/main/agent/adapters/droid/session-id-capture';
import { cleanDroidTranscript } from '../../../../../../../../src/main/agent/adapters/droid/transcript-cleanup';
import { droidTranscriptFilePath, parseDroidTranscript, readDroidTranscriptPage } from '../../../../../../../../src/main/agent/adapters/droid/transcript-parser';
import type { SpawnCommandOptions, TranscriptPageReadRequest } from '../../../../../../../../src/main/agent/agent-adapter';
import type { CliPlace, CliTarget } from '../../../../../../../../src/main/agent/shared/cli-target';
import { PATHS } from '../../../../../../../../src/main/config/paths';
import type { AgentAdapter } from '../../../../../../../../src/main/agent/agent-adapter';
import type { PermissionMode } from '../../../../../../../../src/shared/types';
import execHelp from '../../../../../../../../tests/fixtures/droid-exec-help-0.218.0.txt';
import factoryMcp from '../../../../../../../../tests/fixtures/droid-factory-mcp.json';
import sessionStart from '../../../../../../../../tests/fixtures/droid-hooks/droid-0.218.0-session-start.json';
import clearHooks from '../../../../../../../../tests/fixtures/droid-hooks/droid-1.30.0-clear.jsonl';
import realSession from '../../../../../../../../tests/fixtures/droid-real-session.jsonl';
import { each, HOME, inTypeOrder, onDisk } from './disk';

type Files = Record<string, string>;
const plain = <Value>(value: Value): Value => JSON.parse(JSON.stringify(value)) as Value;

/** A CLI installed in a distro. */
export const wslTarget = (cli: string, networkingMode: 'nat' | 'mirrored' = 'nat'): CliTarget => ({
  kind: 'wsl', distro: 'Ubuntu', linuxCliPath: `/home/dev/.local/bin/${cli}`,
  facts: { distro: 'Ubuntu', homeLinux: '/home/dev', homeUnc: '\\\\wsl.localhost\\Ubuntu\\home\\dev', uncRoot: '\\\\wsl.localhost\\Ubuntu', interactivePath: '/usr/bin', env: {}, networkingMode },
});
const wsl = wslTarget('droid');

export const HOST_PROJECT = '/srv/my site';
/** A CLI on a host. Its project and its home are copied to folders here. */
export const sshTarget = (cli: string): CliTarget => ({
  kind: 'ssh', hostId: 'host-1', home: '/home/dev', shellName: 'bash', localHome: 'C:\\mirror\\host-1', roots: [{ local: 'C:\\Users\\dev\\site', host: HOST_PROJECT }], linuxCliPath: cli,
});

/** What an adapter says about its CLI, in the order of the port's own type. */
export const declaration = (adapter: AgentAdapter) => ({
  name: adapter.name,
  displayName: adapter.displayName,
  sessionType: adapter.sessionType,
  processNames: adapter.processNames ?? [],
  remoteCliName: adapter.remoteCliName,
  keyEnvVars: adapter.accounts?.kind === 'key-file' ? adapter.accounts.keyEnvVars : null,
  kangenticMcp: adapter.kangenticMcp,
  supportsCallerSessionId: adapter.supportsCallerSessionId === true,
  capturesInteractiveSessionId: adapter.capturesInteractiveSessionId === true,
  resumePromptDelivery: adapter.resumePromptDelivery,
  reportsCompaction: adapter.reportsCompaction === true,
  reportsAgentStart: adapter.reportsAgentStart === true,
  takesSystemPrompt: adapter.takesSystemPrompt === true,
  supportsWslCli: adapter.supportsWslCli === true,
  reportsTurnEnd: adapter.runtime.reportsTurnEnd === true,
  idlePromptEndsOpenTurn: adapter.runtime.idlePromptEndsOpenTurn === true,
  followsSessionStartMoves: adapter.runtime.sessionId?.followsSessionStartMoves === true,
  activity: adapter.runtime.activity.kind,
  permissions: adapter.permissions.map(({ mode, label }) => [mode, label]),
  defaultPermission: adapter.defaultPermission,
  exitSequence: adapter.getExitSequence(),
});

const OUTPUTS = ['', 'x', '\x1b[?25l', 'a\x1b[?25lb', '\x1b[?25h'];
const texts = async (adapter: AgentAdapter) => ({ telemetry: adapter.liveTelemetryUnsupported, firstOutputs: OUTPUTS.map((output) => adapter.detectFirstOutput(output)) });

/** The sentence between a shell's own lines, as it is, in a prompt, and at the end of a typed line. */
export const failures = (sentences: string[]): [string][] => each([
  ...sentences.flatMap((sentence) => [`PS C:\\mock> agent\r\n\x1b[31m${sentence}\x1b[0m\r\nPS C:\\mock> `, `$ agent 'handle "${sentence}" better'\r\n$ `, `$ agent fix ${sentence}\r\n$ `]),
  '', 'Segmentation fault',
]);

const ID = '0a1b2c3d-0000-4000-8000-0123456789ab';
const id = (value: unknown, more: object = {}) => JSON.stringify({ session_id: value, ...more });
const hookContexts = [
  JSON.stringify(sessionStart), JSON.stringify(sessionStart).slice(0, 200), JSON.stringify(sessionStart).slice(0, 40), ...clearHooks.trim().split('\n'),
  id(ID), id(ID.toUpperCase()), id('not-a-uuid'), id(7), id(null), id(''), id(ID, { calling_session_id: ID }), id(ID, { calling_session_id: null }), '', '{}', '[]', 'null', 'text',
  ...['startup', 'resume', 'clear', 'compact', 'Clear', ''].map((source) => id(ID, { source })), `{"session_id" : "${ID}", "source" : "resume", "cut": `,
];

type HookOptions = NonNullable<Parameters<typeof buildDroidHookSettings>[2]>;
const matched = (command: string) => ({ matcher: `${command}-tools`, command });
const hookOptions: HookOptions[] = [{}, { capturePromptText: true, browserPolicy: matched('browser'), designEdit: matched('design') }, { browserPolicy: matched('browser') }, { designEdit: matched('design'), browserPolicy: null }];

// The models of the help.
const help = (...lines: string[]) => [...lines, ''].join('\n');
const detail = (name: string, levels: string, reasons = 'Yes') => `  - ${name}: supports reasoning: ${reasons}; supported: [${levels}]; default: low`;
const helps = [
  execHelp, execHelp.replace(/\n/g, '\r\n'), 'Usage: droid exec [options] [prompt]\n\nOptions:\n  -h, --help  display help\n', '',
  help('Available Models:', '  model-a  Model A', '', 'Model details:', detail('Model A', 'low, high', 'No')),
  help('Available Models:', '  shared-id  First Name', '', 'Custom Models:', '  shared-id  Second Name', '', 'Model details:', detail('First Name', 'low'), detail('Second Name', 'high')),
  help('Available Models:', '  opus-a  Opus 5', '  unique-id  Unique Model', '', 'Custom Models:', '  custom:opus  Opus 5', '', 'Model details:', detail('Opus 5', 'low, high'), detail('Unique Model', 'low, medium')),
  help('Available Models:', '  a  A (Default) ', '  b B', '  c  C', 'Model details:', detail('A', ' low ,, high,'), detail('C', ''), 'Other', detail('B', 'low')),
  help('Available Models: ', '  a  A'), help('  Available Models:', '  a  A', 'Model details:', detail('A (default)', 'low'), detail('a', 'off')),
  help('Available Models:', '  constructor  Built', '  b  B', 'Model details:', detail('Built', 'low'), detail('B', 'low')),
];

// Conversations.
const FOLDER = '/home/dev/.factory/sessions/-home-dev-app';
const FILE = `${FOLDER}/c-1.jsonl`;
const line = (value: unknown) => `${JSON.stringify(value)}\n`;
const message = (role: string, content: unknown, more: object = {}) => line({ type: 'message', id: 'm-1', timestamp: '2026-04-09T00:00:00Z', message: { role, content }, ...more });
const text = (value: unknown) => ({ type: 'text', text: value });
const result = (content: unknown, more: object = {}) => ({ type: 'tool_result', tool_use_id: 't-1', content, ...more });
const call = { type: 'tool_use', id: 't-1', name: 'Bash', input: { command: 'ls' } };
const transcripts: Record<string, string | null> = {
  missing: null,
  empty: '',
  real: realSession,
  'no ids': line({ type: 'session_start', id: 's' }) + message('user', [text('first')], { id: undefined }) + message('user', [text('second')], { id: '' }) + message('assistant', [text('third')], { id: 7 }) + message('user', [result('x'), text('mixed')], { id: undefined }),
  'a tool': message('user', [text('list'), text('files')]) + message('assistant', [text('Let me check.'), call]) + message('user', [result('file1\nfile2')]),
  results: message('user', [result('boom', { is_error: true }), result([text('a'), { type: 'image' }, { type: 'other' }, null, 'text', text(7)]), result(null), result(42), result(undefined), result({}), result('x', { is_error: 'true' }), result('x', { tool_use_id: 7 }), result('x', { tool_use_id: undefined })]),
  thinking: message('assistant', [{ type: 'thinking', thinking: '', signature: 's' }]) + message('assistant', [{ type: 'thinking', thinking: 'hm' }, { type: 'thinking', thinking: 7 }, text('done')]) + message('assistant', [{ type: 'redacted' }]),
  'odd blocks': message('user', [text(''), text('  '), text(7), null, 7, 'text', []]) + message('user', [text('')]) + message('assistant', [text(''), text('  '), text(7), null, 'text', { type: 'tool_use', input: {} }, { type: 'tool_use', id: 7, name: 7, input: 'x' }, { type: 'tool_use', id: 'a', name: 'b', input: null }]),
  'odd records': [null, 7, 'text', [], {}, { type: 'system' }, { type: 'compaction_state' }].map(line).join('') + '{not valid\n\n  \n' + message('user', 'text') + message('user', undefined) + line({ type: 'message' }) + line({ type: 'message', message: [] }) + message('system', [text('x')]) + message('tool', [result('x')]) + message('user', [text('real')]),
  times: [1712620800000, 'soon', '', null, undefined, '2026-04-09', '2026-04-09T02:00:00+02:00'].map((timestamp) => message('user', [text('x')], { timestamp })).join(''),
  models: message('assistant', [text('x')], { model: 'top' }) + line({ type: 'message', id: 'm', timestamp: '2026-04-09T00:00:00Z', message: { role: 'assistant', model: 'inner', usage: { input_tokens: 1 }, content: [text('x')] } }),
  'no line end': message('user', [text('é漢')]) + message('user', [text('last')]).trimEnd(),
  // Written out, because JavaScript would put the keys and the numbers in its own form.
  'input as written': '{"type":"message","id":"m-1","timestamp":"2026-04-09T00:00:00Z","message":{"role":"assistant","content":[{"type":"tool_use","id":"t","name":"Bash","input":{"b":1.0,"2":12345678901234567890,"a":[1e21,-0.0,0.1,1e-7],"1":{"10":1,"9":2.50}}}]}}\n',
};
const turns = Array.from({ length: 12 }, (_, turn) => message('user', [text(`question ${turn} ${'é漢'.repeat(turn % 5)}`)], turn % 3 === 0 ? { id: undefined } : { id: `u-${turn}` }) + line({ type: 'todo_state' }) + message('assistant', [text(`answer ${turn}`)], { id: `a-${turn}` })).join('');
const pages = async (_text: string | null, requests: TranscriptPageReadRequest[]) => {
  const answers = [];
  for (const request of requests) answers.push(plain(await readDroidTranscriptPage('c-1', FILE, request)));
  return answers;
};
const oneFile = (value: string | null): Files => (value === null ? {} : { [FILE]: value });

// What Droid drew, one string a line.
const AUTO = ' Auto (Off) - all actions require approvalSonnet 4.5 [BYOK] [custom]';
const BUSY = ' ⣂ Streaming...  (Press ESC to stop)';
const drawings = [
  ['Say hello', '', '⛬  Hello!', '', BUSY], ['Tell me about birds', '⠁', ' ⡀⣿ ', '⛬  Birds.'], ['Test prompt', '', AUTO, '', ' >', '', '⛬  Test response.'],
  [' > Type "Review this code"', 'Real prompt', '⛬  Real response.'], [' ↓ Downloading update', ' ⟳ Verifying update..', ' ✓ v0.109.3 ready (restart to apply)', 'My prompt', '⛬  My response.'],
  ['Some prompt', 'IDE ◌', 'IDE ●', ' [⏱ 12s] on', '⛬  Some response.'], ['My question', '', '⛬  Hel', '', '⛬  Hello', '', '⛬  Hello world'],
  ['What is recursion?', '', '⛬  Recursion is when', 'a function calls itself.', '', ' ⛬  Recursion is when', 'a function calls itself.', 'It needs a base case.'],
  ['Tell me a joke', '⛬  Why?', '', '', '', '', '  Because!', '', AUTO], ['⛬  No prompt'], ['Only a prompt', '', '', '', 'and more'], ['Prompt', '⛬glued'], [''], ['   '], [BUSY, AUTO, ' >', 'IDE ◌'],
].map((lines) => lines.join('\n'));

// Moving a project. The recorder moves only files, so each has a new folder already.
const sessions = (slug: string, name: string) => `/home/dev/.factory/sessions/${slug}/${name}`;
const moves: Files[] = [
  {}, { [sessions('-p-old', 'a.jsonl')]: 'a', [sessions('-p-old', 'a.settings.json')]: '{}', [sessions('-p-old2', 'sibling.jsonl')]: 's', [sessions('-p-new', 'new.jsonl')]: 'n' },
  { [sessions('-p-old', 'old.jsonl')]: 'old', [sessions('-p-old', 'both.jsonl')]: 'old', [sessions('-p-new', 'both.jsonl')]: 'new' },
];

// The servers in the two files.
const servers = (...names: string[]) => JSON.stringify({ mcpServers: Object.fromEntries(names.map((name) => [name, { command: 'npx', args: ['@playwright/mcp@latest'] }])) });
const serverFiles: [Files, string][] = [
  [{ '/home/dev/app/.factory/mcp.json': JSON.stringify(factoryMcp) }, '/home/dev/app'], [{}, '/home/dev/app'],
  [{ '/home/dev/app/.factory/mcp.json': servers('own', 'both'), '/home/dev/.factory/mcp.json': servers('both', 'home') }, '/home/dev/app'],
  ...['[]', '{', '{"mcpServers":[1]}', '{"mcpServers":{"a":null,"playwright":{}}}'].map((value): [Files, string] => [{ '/home/dev/app/.factory/mcp.json': value }, '/home/dev/app']),
];

// Command lines.
const spawn = (more: Partial<SpawnCommandOptions> = {}): SpawnCommandOptions => ({ agentPath: '/opt/my droid/droid', taskId: 'task-1', cwd: '/home/dev/my app', permissionMode: 'default', ...more });
const command = (options: SpawnCommandOptions, cliTarget: CliTarget | null = null) => {
  // The original takes these from the computer it runs on.
  PATHS.configDir = 'C:\\data';
  const adapter = new DroidAdapter();
  return { command: adapter.buildCommand({ ...options, cliTarget }), environment: adapter.buildEnv({ ...options, cliTarget }) };
};
const modes: PermissionMode[] = ['plan', 'dontAsk', 'default', 'acceptEdits', 'auto', 'bypassPermissions'];
const localCommands: [SpawnCommandOptions][] = each([
  ...['bash', 'pwsh', 'cmd.exe', 'fish', undefined].map((shell) => spawn({ shell, prompt: 'Say "hi"\nthen `$x` stop', permissionMode: 'acceptEdits', resume: true, sessionId: ID, systemPrompt: "Don't stop", browserAutomationEnabled: true })),
  spawn({ shell: '', prompt: '"x"' }), spawn({ prompt: '', sessionId: ID, systemPrompt: '' }), spawn({ resume: true }), spawn({ resume: true, sessionId: '' }), spawn({ eventsOutputPath: '' }), spawn({ mcpServerEnabled: false, mcpServerUrl: 'http://x', mcpServerToken: 'x' }), spawn({ mcpServerUrl: 'http://x' }),
]);
const SITE = 'C:\\Users\\dev\\site';
const inDistro = (more: Partial<SpawnCommandOptions> = {}) => spawn({
  agentPath: '\\\\wsl.localhost\\Ubuntu\\home\\dev\\.local\\bin\\droid', cwd: SITE, shell: 'wsl -d Ubuntu', prompt: 'Fix the "login" race', eventsOutputPath: `${SITE}\\.kangentic\\sessions\\s 1\\events.jsonl`,
  mcpServerUrl: 'http://127.0.0.1:47123/mcp/project-1', mcpServerToken: 'x', ptySessionId: 'pty-1', ...more,
});
const distroCommands: [SpawnCommandOptions, CliTarget, Files][] = [
  [inDistro(), wsl, { 'C:/Users/dev/site/.git/HEAD': 'ref: refs/heads/main\n' }],
  [inDistro({ capturePromptText: true, editFolders: [`${SITE}\\.kangentic\\drawings\\1`], permissionMode: 'plan' }), wslTarget('droid', 'mirrored'), { 'C:/Users/dev/site/.git/info/exclude': '# mine', 'C:/Users/dev/site/.factory/mcp.json': servers('own') }],
  [inDistro({ eventsOutputPath: undefined }), wsl, {}],
  ...['[1]', '{"mcpServers":[1,"a"],"other":1}', '{"mcpServers":"ab"}', '{"mcpServers":null}', 'null', '{'].map((value): [SpawnCommandOptions, CliTarget, Files] => [inDistro(), wsl, { 'C:/Users/dev/site/.factory/mcp.json': value }]),
];
// From `droid-ssh-remote.test.ts`: the user's own servers, no file of theirs, and a resume.
const onHost = (more: Partial<SpawnCommandOptions> = {}) => inDistro({ agentPath: 'droid', shell: 'bash', mcpServerToken: 'not-for-disk', ...more });
const hostCommands: [SpawnCommandOptions, CliTarget, Files][] = [
  [onHost(), sshTarget('droid'), { 'C:/Users/dev/site/.git/HEAD': 'ref: refs/heads/main\n', 'C:/mirror/host-1/.factory/mcp.json': servers('of the home') }],
  [onHost({ resume: true, sessionId: ID, editFolders: [`${SITE}\\.kangentic\\drawings\\1`] }), sshTarget('droid'), { 'C:/Users/dev/site/.git/HEAD': 'ref: refs/heads/main\n', 'C:/Users/dev/site/.factory/mcp.json': JSON.stringify({ mcpServers: { docs: { type: 'http', url: 'https://docs.example.test/mcp' } } }) }],
  [onHost({ resume: true, sessionId: undefined }), sshTarget('/opt/droid cli/droid'), {}],
];
const mcpConfigs = [null, '{', '[]', '{}', '{"mcpServers":{}}', '{"mcpServers":{"kangentic":{}}}', '{"mcpServers":{"kangentic":{}},"other":1}', '{"mcpServers":{"mine":{},"kangentic":{}}}', '{"mcpServers":{"mine":{}}}', '{"mcpServers":["kangentic"]}'];

export default {
  'droid-declaration': { call: () => declaration(new DroidAdapter()), inputs: [[]] },
  'droid-texts': { call: () => texts(new DroidAdapter()), inputs: [[]] },
  'droid-remote-files': { call: () => { const adapter = new DroidAdapter(); return [adapter.remoteFiles(), adapter.remoteSessionFiles(), adapter.fileChangeTools, adapter.answerCapabilities]; }, inputs: [[]] },
  'droid-version': { call: (output: string) => (Reflect.get(new DroidDetector(), 'config') as { parseVersion: (raw: string) => string | null }).parseVersion(output), inputs: each(['0.109.1', 'droid 0.109.1', 'Droid  1.30.0 ', ' droid 1', 'droid ', 'droid', '', '1.0 droid 2']) },
  'droid-setup-failure': {
    call: (output: string) => new DroidAdapter().identifyUserSetupFailure(output),
    inputs: failures([
      'Not authenticated. Please log in using /login or set a valid FACTORY_API_KEY environment variable.', 'Authentication failed. FACTORY_API_KEY is set but appears to be invalid. Unset it or replace it with a valid key.',
      'Authentication failed. Please log in using /login or set a valid FACTORY_API_KEY environment variable.', 'Authentication failed. Your login session may have expired. Please log in again using /login.', "Error: Not authenticated. Run 'droid headless login'.",
    ]),
  },
  'droid-idle-prompt': { call: drawsDroidIdlePrompt, inputs: each(['> \x1b[38;5;1m\x1b[7m \x1b[27m', '>\x1b[m\x1b[7m \x1b[27m x', '>  \x1b[m\x1b[7m \x1b[27m', '> \x1b[7m \x1b[27m', '> \x1b[m\x1b[7mx\x1b[27m', '> x', '']) },
  'droid-session-hooks': { call: (context: string) => [parseDroidSessionIdFromHook(context), parseDroidSessionStart(context)], inputs: each(hookContexts) },
  'droid-hook-settings': { call: (options: HookOptions) => buildDroidHookSettings('', '', { ...options, eventCommand: (event, ...directives) => [event, ...directives].join(' ') }), inputs: each(hookOptions) },
  'droid-event-command': { platform: 'linux', call: (events: string) => buildDroidHookSettings('/app/event-bridge.js', events).hooks.PreCompact[0].hooks[0].command.replace(/^.*?\.js" /, ''), inputs: each(['/s/events.jsonl', 'C:/a b/e.jsonl']) },
  'droid-browser-spec': { call: droidBrowserPolicySpec, inputs: [[['e2e-browser', 'x'], '/config/browser.json'], [[], 'C:\\x']] as [string[], string][] },
  'droid-design-spec': { platform: 'linux', files: { '/home/dev/app/.kangentic/drawings/1/a': 'x' }, call: onDisk((folders: string[]) => droidDesignEditSpec(folders, null)), inputs: each([['/home/dev/app/.kangentic/drawings/1', '/gone/2'], []]) },
  'droid-browser-servers': { platform: 'linux', files: (files: Files) => files, call: onDisk((_files: Files, cwd: string) => droidBrowserServerNames({ cwd, place: null })), inputs: serverFiles },
  'droid-models': { call: (value: string) => { const list = parseDroidExecHelpModels(value); return [list.models, list.modelDisplayNames, list.effortLevelsByModel]; }, inputs: each(helps) },
  'droid-flags': { call: droidPermissionFlags, inputs: each(modes) },
  'droid-exec-arguments': { call: droidExecModelArgs, inputs: [[null, null], ['m', null], [null, 'high'], ['m', 'high'], ['', '']] as [string | null, string | null][] },
  'droid-slug': { call: cwdToSessionSlug, inputs: each(['C:\\Users\\dev\\project', '/home/dev/project', 'C:\\\\a//b:c', 'relative', '', '-x', '/a b/é.c/']) },
  'droid-transcript-file-linux': { platform: 'linux', files: {}, call: onDisk((conversation: string, cwd: string) => droidTranscriptFilePath(conversation, cwd)), inputs: [['c-1', '/home/dev/app']] as [string, string][] },
  'droid-transcript-file-win32': { platform: 'win32', files: {}, call: onDisk((conversation: string, cwd: string, place: CliPlace | null) => droidTranscriptFilePath(conversation, cwd, place)), inputs: [['c-1', SITE, null], ['c-1', SITE, wsl], ['c-1', '\\\\wsl.localhost\\Ubuntu\\home\\dev\\app', wsl]] as [string, string, CliPlace | null][] },
  'droid-transcript': {
    now: '2026-01-01T00:00:00.000Z', platform: 'linux', files: oneFile,
    call: onDisk(async (_text: string | null, _name: string) => plain(inTypeOrder(await parseDroidTranscript('c-1', FILE)))),
    inputs: Object.entries(transcripts).map(([name, value]): [string | null, string] => [value, name]),
  },
  'droid-transcript-page': {
    platform: 'linux', files: oneFile, call: onDisk(pages),
    inputs: [
      [null, [{ direction: 'after', cursor: 'j:0', maxBytes: 100 }]],
      [turns, [{ direction: 'after', cursor: 'j:0', maxBytes: 700 }, { direction: 'before', cursor: `j:${Buffer.byteLength(turns)}`, maxBytes: 700 }, { direction: 'around', position: 900, maxBytes: 500 }, { direction: 'before', cursor: 'j:3', maxBytes: 400 }]],
    ] as [string | null, TranscriptPageReadRequest[]][],
  },
  'droid-cleanup': { call: cleanDroidTranscript, inputs: each(drawings) },
  'droid-relocation': { platform: 'linux', files: (files: Files) => files, call: onDisk((_files: Files) => migrateDroidProjectData('/p/old', '/p/new')), inputs: each(moves) },
  'droid-command-linux': { platform: 'linux', files: {}, call: onDisk((options: SpawnCommandOptions) => command(options)), inputs: localCommands },
  'droid-command-win32': { platform: 'win32', files: {}, call: onDisk((options: SpawnCommandOptions) => command(options)), inputs: localCommands },
  'droid-command-wsl': { platform: 'win32', files: (_options: SpawnCommandOptions, _target: CliTarget, files: Files) => files, call: onDisk((options: SpawnCommandOptions, target: CliTarget, _files: Files) => command(options, target)), inputs: distroCommands },
  'droid-command-ssh': { platform: 'win32', files: (_options: SpawnCommandOptions, _target: CliTarget, files: Files) => files, call: onDisk((options: SpawnCommandOptions, target: CliTarget, _files: Files) => command(options, target)), inputs: hostCommands },
  'droid-release-ssh': {
    platform: 'win32',
    files: (_options: SpawnCommandOptions, _target: CliTarget, files: Files) => files,
    call: onDisk((options: SpawnCommandOptions, cliTarget: CliTarget, _files: Files) => {
      PATHS.configDir = 'C:\\data';
      const adapter = new DroidAdapter();
      adapter.buildCommand({ ...options, cliTarget });
      adapter.removeHooks(SITE, 'pty-1');
    }),
    inputs: hostCommands,
  },
  'droid-remove-hooks': { platform: 'linux', files: (config: string | null): Files => (config === null ? {} : { [`${HOME}/app/.factory/mcp.json`]: config }), call: onDisk((_config: string | null) => new DroidAdapter().removeHooks(`${HOME}/app`)), inputs: each(mcpConfigs) },
};
