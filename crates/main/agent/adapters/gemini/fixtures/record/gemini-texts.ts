import { deriveGeminiAccountSettings, GEMINI_ACCOUNT_SUPPORT, identifyGeminiHome, parseGeminiSettings } from '../../../../../../../src/main/agent/adapters/gemini/accounts';
import { extractGeminiAnswer, geminiAnswerEvents } from '../../../../../../../src/main/agent/adapters/gemini/answer-stream';
import { GeminiAdapter } from '../../../../../../../src/main/agent/adapters/gemini/gemini-adapter';
import { geminiHomeDir } from '../../../../../../../src/main/agent/adapters/gemini/gemini-home';
import { buildHooks, GEMINI_BACKGROUND_COMMAND_SPEC, GEMINI_HOOK_SHELL, stripKangenticEntries } from '../../../../../../../src/main/agent/adapters/gemini/hook-manager';
import { geminiModelDisplayName, modelFromGeminiCommand } from '../../../../../../../src/main/agent/adapters/gemini/model-display-name';
import { computeGeminiProjectDirName, geminiChatsDir, geminiHostChatSearch, GeminiSessionHistoryParser } from '../../../../../../../src/main/agent/adapters/gemini/session-history-parser';
import { identifyRejectedHomeSettings } from '../../../../../../../src/main/agent/adapters/gemini/startup-failure';
import { cleanGeminiTranscript } from '../../../../../../../src/main/agent/adapters/gemini/transcript-cleanup';
import { reportedGeminiChatFile, turnUsageFromTokens } from '../../../../../../../src/main/agent/adapters/gemini/transcript-parser';
import { estimateResultTokens } from '../../../../../../../src/main/agent/adapters/gemini/transcript-usage';
import { resolveBridgeScript } from '../../../../../../../src/main/agent/shared/bridge-utils';
import type { CliPlace } from '../../../../../../../src/main/agent/shared/cli-target';
import { EVENTS_PATH_FROM_ENVIRONMENT } from '../../../../../../../src/main/agent/shared/hook-utils';
import { toForwardSlash } from '../../../../../../../src/main/shared/paths';
import realRewind from '../../../../../../../tests/fixtures/gemini-real-rewind.jsonl';
import realSession from '../../../../../../../tests/fixtures/gemini-real-session.jsonl';
import { each, linux, logging, mac, on, ssh, windows, wsl } from './computer';
import { hooked } from './hook-programs';
import { inReadingOrder, withoutUndefined } from './plain';

const line = (value: unknown) => `${JSON.stringify(value)}\n`;
const ID = '7d21b8e4-5a63-4f0c-b19d-3e8a2c6f4b70';
const adapter = () => new GeminiAdapter();

// What a run prints as `stream-json`.
const say = (content: unknown, role = 'assistant') => line({ type: 'message', role, content, delta: true });
const answers = [
  '', 'no json', '{', '[1]', 'null', '{}', say('Hello'), `${say(' The ')}${say('answer \u{1F680}\n')}`, `${say('I will look.')}${line({ type: 'tool_use', tool_name: 'read_file' })}${say('narration')}${line({ type: 'tool_result', status: 'success' })}${say(' It is \u6f22. ')}${line({ type: 'result', status: 'success' })}`.replaceAll('\n', '\r\n'),
  `${say('mine', 'user')}${say('')}${say(5)}${say('yes')}`, `${say('part')}${line({ type: 'result', status: 'error', error: { message: 'Quota exceeded' } })}`, line({ type: 'result', status: 'error' }), line({ type: 'result', status: 'error', error: { message: '' } }), line({ type: 'result', status: 'error', error: { message: 5 } }), line({ type: 'result', status: 'error', error: null }), line({ type: 'result', status: 'error', error: 'text' }),
  `${line({ type: 'result', status: 'error', error: { message: 'first' } })}${line({ type: 'result', status: 'success' })}${say('after')}`, `${line({ type: 'result', status: 'success', error: { message: 'kept' } })}${line({ type: 'result', status: 'error' })}`, ` ${say('indented')}`, '[{"type":"message"}]', line({ type: 'tool_use', tool_name: '' }), line({ type: 'tool_use', tool_name: 5 }), `${say('a')}torn {"type"`,
];

// The model a started command names.
const commands = [
  '', '   ', 'gemini', '&', '& gemini', 'gemini --model gemini-2.5-pro', "gemini --model 'gemini-2.5-pro' 'fix'", 'gemini --model "gemini-2.5-pro"', "& 'C:\\Program Files\\gemini.cmd' --approval-mode yolo --model auto", 'gemini --model', "gemini --model ''", 'gemini --model "  "', 'gemini --model " spaced "', "gemini 'use --model x'", 'gemini prompt --model x', 'gemini -p x --model y',
  `gemini --approval-mode plan --resume ${ID} --include-directories /a --include-directories '/b c' --model flash 'go'`, `gemini --session-id ${ID} "x"`, "gemini --include-directories '/it'\\''s here' --model m1", "gemini --include-directories '/it\\'s here' --model m2", "gemini --include-directories '/it\\' x' --model m3", 'gemini --include-directories "C:\\" --model m4', "gemini --include-directories 'C:\\' --model m5", 'gemini --include-directories "a \\"b\\" c" --model m6', 'gemini --include-directories "C:\\\\" --model m7',
  "gemini --include-directories 'C:\\' 'just a prompt'", 'gemini --include-directories /a\\ b --model m8', 'gemini "open --model x', "gemini 'open --model x", 'gemini --include-directories', '\tgemini\n--model\u00a0nbsp', 'gemini --model caf\u00e9-\u{1F680}', '/opt/gemini --model a\\', "gemini --model 'a'\"b\"c", 'gemini --model=x', '& & --model x',
];
const models = ['gemini-3.1-pro-preview', 'gemini-2.5-flash', 'auto', ' pro ', '', '-', '--a--b-', '2.5-pro', 'GEMINI-x', '\u00e9clair-x', 'a b-c', '\u{1F680}-go', 'gemini_x-1m'];

// A chat, by what its last answer used.
const reply = (more: object = {}) => ({ id: 'g1', type: 'gemini', model: 'gemini-2.5-pro', tokens: { input: 100, output: 20, cached: 40, thoughts: 5, total: 125 }, ...more });
const lines = (...records: unknown[]) => records.map(line).join('');
const histories = [
  '', '{', '[]', 'null', '{}', '{"messages":[]}', '{"messages":5}', JSON.stringify({ messages: [{ type: 'user' }, reply(), { type: 'info' }] }), JSON.stringify({ messages: [reply(), reply({ id: 'g2', model: 'gemini-9' }), null, 5] }, null, 2), JSON.stringify({ messages: [{ type: 'user' }] }), realRewind, realSession, realSession.replaceAll('\n', '\r\n'), realSession.slice(0, -40),
  lines(reply()), lines(reply({ tokens: undefined })), lines(reply({ tokens: null, model: 5 })), lines(reply({ tokens: { input: '5', output: -1, cached: 1.5 } })), lines(reply({ model: '' })), lines(reply(), reply({ tokens: { input: 7 } })), lines(reply(), { id: 'u', type: 'user' }, 5, 'x', null, [1], {}),
  lines(reply(), reply({ id: 'g2', model: 'two' }), { $rewindTo: 'g2' }), lines(reply(), reply({ id: 'g2', model: 'two' }), { $rewindTo: 'none' }), lines(reply(), reply({ id: 'g2', model: 'two' }), { $rewindTo: 'none' }, reply({ id: 'g2', model: 'three' })), lines(reply(), { $rewindTo: 5 }), lines(reply({ id: undefined }), reply({ id: 'x' }), { $rewindTo: 'x' }),
  lines(reply(), reply({ id: 'g2', model: 'two' }), { $patch: { removeIds: ['g2', 5, 'none'] } }), lines(reply(), reply({ id: 'g2', model: 'two' }), { $patch: { orderIds: ['g1', 5, 'none'] } }), lines(reply(), reply({ id: 'g2', model: 'two' }), { $patch: { removeIds: ['g1'], orderIds: ['g1'] } }), lines(reply(), reply({ id: 'g2', model: 'two' }), { $patch: { orderIds: ['g1'] } }, { $rewindTo: 'g1' }), lines(reply(), { $patch: {} }), lines(reply(), { $patch: 5, type: 'gemini', id: 'g3', model: 'odd' }),
  lines({ $set: { messages: [reply(), reply({ id: 'g2', model: 'two' }), 5] } }), lines({ $set: { messages: 5 }, type: 'gemini', model: 'odd' }), lines({ $set: { lastUpdated: 'x' } }), lines({ $set: { messages: [] } }), lines({ type: 5 }), `  ${line(reply())}\n\n  `, '{"type":"gemini","id":"g","tokens":{"input":1e300,"output":1.0}}',
  `${line(reply())}{"type":"gemini","id":"torn","mod\n${line({ type: 'some_new_record', model: 'x' })}${line(reply({ id: 'g2', model: 'after' }))}`,
];

const rounded = '\u2570\u2500\u2500\u256f';
const screens = [
  '', rounded, '\u2570\u256f', `\x1b[31m\u2570\x1b[0m\u2500\u256f`, `\x1b]0;title\x07${rounded}`, `\u2570\x1b]0;t\x1b\u2500\u256f`, "I'm ready.", 'I\u2019m ready.', "I'm ready", `x\n${rounded}\ny`, '\x1b[?25l', 'a\x1b[?25lb', '\x1b[?25h', `\u2570\u2500\x1b[1;2H\u2500\u256f`,
];
const contexts = [
  '', '{', 'null', '5', '[]', '"abc"', '{}', '{"session_id":"abc"}', '{"sessionId":"abc"}', '{"session_id":"a","sessionId":"b"}', '{"session_id":null,"sessionId":"b"}', '{"session_id":""}', '{"session_id":"","sessionId":"b"}', '{"session_id":5,"cwd":"x","2":1,"1":2}', '{"session_id":"7d21b8e4-5a63-4f0c-b19d-3e8a2c6f4b70","transcript_path":"/x"}', '{"session_id":"\\ud83d\\ude80\\ud83d\\ude80\\ud83d\\ude80 long enough"}', 'true', '[1,2]',
];
const outputs = [
  '', `gemini --resume ${ID}`, `gemini  --resume '${ID}'`, `Session ID:   ${ID}\n`, `Session ID: ${ID}\ngemini --resume '${ID.replace('7', '8')}'`, 'gemini --resume 7d21b8e4-5a63', `Session ID:${ID}`, ID, `gemini --resume ${ID.toUpperCase()}`, `Session ID:\u00a0${ID}`,
];
const events = ['', 'not json', '{"ts":1,"type":"idle"}', '{"ts":2,"type":"tool_start","tool":"read_file","detail":"/a"}'];

// What it prints when it cannot start.
const auth = 'Please set an Auth method in your /home/dev/.gemini/settings.json or specify one of the following environment variables before running: GEMINI_API_KEY, GOOGLE_GENAI_USE_VERTEXAI, GOOGLE_GENAI_USE_GCA';
const fix = 'Please fix the configuration file(s) and try again.';
const failures = (settings: string, other: string) => [
  '', 'hello', auth, `${auth}.`, `\x1b[31m${auth}\x1b[0m\r\n`, `x\n${auth}\ny`, 'When using Gemini API, you must specify the GEMINI_API_KEY environment variable.', 'Authentication consent could not be obtained.',
  'Manual authorization is required but the current session is non-interactive. Please run the Gemini CLI in an interactive terminal to log in, provide a GEMINI_API_KEY, or ensure Application Default Credentials are configured.',
  `Error in ${settings}: Unexpected token\n${fix}\n`, `Error in ${settings}:\r\n${fix}\r\n`, `Error in ${other}: bad\n${fix}`, `Error in ${settings} bad\n${fix}`, `Error in ${settings}: bad\n`, fix, `Error in ${settings.toUpperCase()}: bad\n${fix}`, `Error in ${settings.replaceAll('\\', '/')}: bad\n${fix}`, `Error in ${settings}: bad\nmore\n${fix}`, `Error in ${other}: bad\nError in ${settings}: bad\n${fix}`, `Error in ${settings}: bad\nError in ${other}: bad\n${fix}`,
  `Invalid configuration in ${settings}:`, `Invalid configuration in ${settings}:\n${fix}`,
];
const setupFailure = on((output: string, settingsPath: string) => [adapter().identifyUserSetupFailure(output), identifyRejectedHomeSettings(output, settingsPath)]);

// No line here is one of those every agent's cleanup drops, and no paragraph comes twice: another crate has those.
const logo = ' \u259d\u259c\u2584  Gemini CLI v0.66.0';
const screenLines = [
  logo, '\u2580\u2580\u2580\u2580\u2580\u2580\u2580\u2580\u2580\u2580\u2580', ' \u280b Thinking... (esc to cancel, 3s)', ' YOLO Ctrl+Y', ' >   Type your message or @path/to/file', ' workspace (/directory)', ' ~\\projects\\worktrees\\x', ' ~\\...\\x', ' no sandbox', ' branch main', ' sandbox none', ' Auto (Gemini 3)', ' /model', ' /model x', '? for shortcuts', '\u2139 Positional arguments now default', ' Authenticated with oauth-personal', 'Tips for getting started:', '1. Create GEMINI.md files', '2. /help for more', '3. Ask coding questions', '4. Be specific', '5. Other', 'Shift+Tab to accept edits', 'Tip: use it', 'branch', 'plain text',
];
const cleanups = [
  '', ' ', 'plain', screenLines.join('\n'), ' > first\n\n\n\n\u2726 one\n > second question\nnoise\n\u2726 two\n  more\n\n\n\nend', '\u2726 only an answer\nx', ' > a prompt\nno answer', '> q? for shortcuts\n\u2726 a ?  for shortcuts b', ' >  \n\u2726 x', 'a\r\n\u2726 crlf\r\nb', '\u2726x\n \u2726\ty', `${screenLines.join('\n')}\n > hello \u6f22\n${screenLines.join('\n')}\n\u2726 Hi \u{1F680}\n${screenLines.join('\n')}`,
];

const ids = [ID, '', '7d21b8e4', 'a', '.*', 'a+b(c)[d]{2}^$|\\', '\u{1F680}\u{1F680}\u{1F680}\u{1F680}x', '7D21B8E4'];
const names = ['session-2026-09-01T09-00-7d21b8e4.jsonl', 'session-2026-09-01T09-00-7d21b8e4.json', 'SESSION-x7D21B8E4.JSONL', 'session-7d21b8e4.jsonlx', 'x-session-7d21b8e4.json', 'session-7d21b8e4-x.json', 'session-a.json', 'session-.*.json', 'session-a+b(c)[d.json', 'session-\u{1F680}\u{1F680}\u{1F680}\u{1F680}.json', 'session-.json', 'session-x\ny7d21b8e4.json'];
const cwds = (sep: string) => ['', '/', `${sep}work${sep}My App`, `${sep}work${sep}app${sep}`, `${sep}work${sep}a${sep}..${sep}B`, 'relative', `${sep}\u00c9t\u00e9`, 'C:\\', 'C:\\Work\\App', 'C:/Work/App/', '..'];
const place = (kind: string | null, env: Record<string, string> = {}): CliPlace | null => (kind === 'wsl' ? wsl(env) : kind === 'ssh' ? ssh : null);
const homes = [null, '', '  ', '/data/gemini', ' /data/gemini/ ', '~/gemini', 'relative', 'D:\\gemini', 'D:/gemini/', '\\gemini', 'D:gemini', '/mnt/d/gemini'];
type HomeCase = [set: string | null, at: CliPlace | null, cwd: string];
const homeFor = (set: string | null, at: CliPlace | null, cwd: string) => on(() => [geminiHomeDir(at), computeGeminiProjectDirName(cwd), geminiChatsDir(cwd, at)], { env: set === null ? {} : { GEMINI_CLI_HOME: set } })();
const paths: (string | null)[] = [null, '', names[0], `/x/${names[0]}`, `/x/${names[3]}`, `C:\\x\\${names[0]}`, `C:/x/${names[1]}`, `/home/dev/.gemini/tmp/a/chats/${names[0]}`, `/home/dev/shop/${names[0]}`, `x/${names[0]}`, `/mnt/c/x/${names[0]}`];
const reported = on((at: CliPlace | null, id: string, paths: (string | null)[]) => paths.map((path) => reportedGeminiChatFile(id, path, at)));

// The settings of an account.
const settingsTexts = [
  '', '{}', '[]', 'null', '{', '{\n  // a note\n  "a": "http://x/*y*/", /* block */ "b": 1\n}', '{"a":"x\\"// not a comment"}', '{"a":1}/* open', '{"a":1}//', '// first\r\n{"a":1}', '{"a":"\\\\"}// x', '{"a":"\\', '/', '{"a":/**/1}', '{"a":1/*/ x */}', '{"\u00e9":"\u{1F680} // y"}', '{"a":1,}',
];
const auths: unknown[] = [undefined, null, 'x', [], {}, { auth: null }, { auth: {} }, { auth: { selectedType: 'gemini-api-key' } }, { auth: { selectedType: null } }, { auth: { useExternal: true, selectedType: 'a' } }, { folderTrust: { enabled: true }, auth: { selectedType: 'a' } }, { folderTrust: {}, auth: 'x' }];
const withSecurity = (security: unknown) => ({ first: 1, ...(security === undefined ? {} : { security }), last: [2] });
type Identity = [own: boolean, credentials: string | null, accounts: string | null, settings: string | null];
const identities: Identity[] = [true, false].flatMap((own) => [
  ...[null, '{', '[]', '{}', '{"refresh_token":""}', '{"refresh_token":5}', '{"refresh_token":"x"}'].flatMap((credentials): Identity[] => [[own, credentials, '{"active":"a@example.com"}', null], [own, credentials, null, '{"security":{"auth":{"selectedType":"gemini-api-key"}}}']]),
  ...[null, '{', '{"active":""}', '{"active":null}'].map((accounts): Identity => [own, '{"refresh_token":"x"}', accounts, null]),
  ...['{', '{"security":[]}', '{"security":{"auth":{"selectedType":"oauth-personal"}}}', '// c\n{"security":{"auth":{"selectedType":"vertex-ai"}}}', '{"security":{"auth":{"selectedType":5}}}', '{"security":{"auth":{"selectedType":""}}}'].map((settings): Identity => [own, '{"refresh_token":"x"}', '{"active":"a@example.com"}', settings]),
]);
const identityFiles = (_own: boolean, ...texts: (string | null)[]): Record<string, string> => Object.fromEntries([['/h/x', ''], ...['oauth_creds.json', 'google_accounts.json', 'settings.json'].flatMap((name, index) => { const text = texts[index]; return text === null ? [] : [[`/h/${name}`, text]]; })]);

// The hooks of the user, in every state they can be in.
const ownHook = (event: string) => ({ name: `kangentic-${event}`, type: 'command', command: `node event-bridge.cjs ../.kangentic/e.jsonl ${event}` });
const users = { name: 'mine', type: 'command', command: './notify.sh' };
const hooks: unknown[] = [
  {}, { AfterAgent: [{ matcher: '*', hooks: [users] }] }, { AfterAgent: [{ matcher: '*', hooks: [ownHook('idle')] }], BeforeTool: [{ matcher: '*', hooks: [ownHook('tool_start')] }, { matcher: 'x', hooks: [users] }], Stop: [{ hooks: [ownHook('idle')] }] }, { AfterAgent: [{ matcher: 'both', hooks: [users, ownHook('idle')] }] },
  { enabled: true, disabled: ['a', { hooks: [ownHook('idle')] }], notifications: false, Extra: [] }, { SessionEnd: [{ matcher: 'late', hooks: [users] }], '7': [{ hooks: [users] }], '3': [] }, { AfterAgent: [5, 'x', {}, { hooks: null }, { hooks: [5, {}, { command: 5 }] }] }, { AfterAgent: false, BeforeTool: null, AfterTool: 0, BeforeAgent: '' }, [], [{ hooks: [ownHook('idle')] }], 'ab', 5,
];
const malformed: unknown[] = [{ AfterAgent: [null] }, { AfterAgent: [{ hooks: [null] }] }, { AfterAgent: [{ hooks: 'x' }] }, { AfterAgent: [{ hooks: { a: 1 } }] }, { Other: [{ hooks: 5 }] }, { AfterAgent: { a: 1 } }, { AfterAgent: 5 }];
/** The text of a `TypeError` is JavaScript's own, so only that there was one is recorded. */
const orRefused = <Result>(work: () => Result) => {
  try {
    return { result: work() };
  } catch {
    return { refused: true };
  }
};
const servers: unknown[] = [undefined, null, {}, { kangentic: {} }, { kangentic: null, mine: 1 }, { mine: 1 }, 'x', 5];

const spec = (modelChanged: boolean, model: string | null, effortChanged = false, effort: string | null = null) => adapter().getInjectionSequence({ modelChanged, model, effortChanged, effort } as never);
const facts = () => {
  const gemini = adapter();
  const { name, displayName, reportsCompaction, sessionType, processNames, supportsCallerSessionId, resumePromptDelivery, kangenticMcp, backgroundCommands, supportsWslCli, remoteCliName, permissions, defaultPermission, pastedImageNativeExtensions, supportsReadableDirectories, scopesTranscriptReadsByTime, fileChangeTools, answerCapabilities, runtime } = gemini;
  return {
    name, displayName, reportsCompaction, sessionType, processNames, supportsCallerSessionId, resumePromptDelivery, kangenticMcp, backgroundCommands, supportsWslCli, remoteCliName, permissions, defaultPermission, pastedImageNativeExtensions, supportsReadableDirectories, scopesTranscriptReadsByTime, fileChangeTools, answerCapabilities,
    remoteFiles: gemini.remoteFiles(), statusIsFullRewrite: runtime?.statusFile?.isFullRewrite, historyIsFullRewrite: runtime?.sessionHistory?.isFullRewrite, reportsTurnEnd: runtime?.reportsTurnEnd, activity: runtime?.activity?.kind, status: runtime?.statusFile?.parseStatus('{}'), verifiers: [gemini.getSubmissionVerifier('paste'), gemini.getSubmissionVerifier('command-injection')], exitSequence: gemini.getExitSequence(), hookShell: GEMINI_HOOK_SHELL, backgroundCommandSpec: GEMINI_BACKGROUND_COMMAND_SPEC,
  };
};
const accountFacts = (trusted: string | null) => on(() => {
  const { kind, defaultHome, accountDataSubfolder, accountEnv, homeEnvVars, loginArgs, loginIsInteractive, unproven, sharedEntries, overridingCredentialEnvVars } = GEMINI_ACCOUNT_SUPPORT;
  return { kind, defaultHome: defaultHome(), accountDataSubfolder, accountEnv: accountEnv('/accounts/2', '/home/dev/.gemini'), homeEnvVars, loginArgs, loginIsInteractive, unproven, overridingCredentialEnvVars, sharedEntries: sharedEntries.map(({ name, how, ...rest }) => ({ name, how, ...Object.fromEntries(Object.entries(rest).filter(([, value]) => typeof value !== 'function')) })) };
}, { env: trusted === null ? {} : { GEMINI_CLI_TRUSTED_FOLDERS_PATH: trusted } })();

const results: unknown[] = [
  undefined, null, 'abcde', '', 5, {}, [], ['ab', 'cde'], [{ text: 'abcd' }], [{ functionResponse: { response: { output: 'x'.repeat(41) } } }], [{ functionResponse: { response: { error: 'no', a: [1, null] } } }], { functionResponse: { response: 'text' } }, [{ functionResponse: {} }], [{ functionResponse: { response: null } }], [{ text: '\u{1F680}', functionResponse: { response: { output: '\u6f22\u6f22' } } }, 5, null, [1]], [{ functionResponse: { response: { output: 5, b: '\u00e9' } } }],
];
const tokens: unknown[] = [
  null, undefined, 'x', 4, [1, 2], {}, { input: 10, output: 5, cached: 4, thoughts: 3, tool: 1, total: 20 }, { input: 5, cached: 9, output: 1 }, { input: -5, output: '3', cached: 2, thoughts: null }, { input: 1.5, cached: 0.5, output: 0.1, thoughts: 0.2 },
];
const hostSearch = on((id: string, cwd: string, at: CliPlace) => [geminiHostChatSearch(id, cwd, at), adapter().remoteTranscriptFiles({ agentSessionId: id, cwd, cliTarget: at as never })]);

export default {
  'gemini-answer-events': { call: (text: string) => text.split('\n').map(geminiAnswerEvents), inputs: each(answers) },
  'gemini-answer': { call: extractGeminiAnswer, inputs: each(answers) },
  'gemini-command-model': { call: (command: string) => [modelFromGeminiCommand(command), adapter().configuredModelFromCommand(command)], inputs: each(commands) },
  'gemini-model-name': { call: (id: string) => [geminiModelDisplayName(id), adapter().modelDisplayName(id)], inputs: each(models) },
  'gemini-history': { call: (text: string) => inReadingOrder(GeminiSessionHistoryParser.parse(text, 'full')), inputs: each(histories) },
  'gemini-idle': { call: (text: string) => { const activity = adapter().runtime?.activity as unknown as { detectIdle: (data: string) => boolean }; return [activity.detectIdle(text), adapter().detectFirstOutput(text)]; }, inputs: each(screens) },
  'gemini-hook-session': { call: (context: string) => logging(() => adapter().runtime?.sessionId?.fromHook?.(context)), inputs: each(contexts) },
  'gemini-output-session': { call: (data: string) => adapter().runtime?.sessionId?.fromOutput?.(data), inputs: each(outputs) },
  'gemini-event-line': { call: (text: string) => adapter().runtime?.statusFile?.parseEvent(text), inputs: each(events) },
  'gemini-setup-failure-linux': { platform: linux, files: { '/x': '' }, call: setupFailure, inputs: failures('/home/dev/.gemini/settings.json', '/p/.gemini/settings.json').map((text): [string, string] => [text, '/home/dev/.gemini/settings.json']) },
  'gemini-setup-failure-win32': { platform: windows, files: { 'C:/x': '' }, call: setupFailure, inputs: failures('C:\\Users\\dev\\.gemini\\settings.json', 'C:\\p\\.gemini\\settings.json').map((text): [string, string] => [text, 'C:/Users/dev/.gemini/settings.json']) },
  'gemini-cleanup': { call: cleanGeminiTranscript, inputs: each(cleanups) },
  'gemini-chat-name': { platform: linux, call: (id: string, paths: string[]) => paths.map((path) => reportedGeminiChatFile(id, path, null)), inputs: ids.map((id): [string, string[]] => [id, names.map((name) => `/x/${name}`)]) },
  'gemini-home-linux': { platform: linux, files: { '/x': '' }, call: homeFor, inputs: [...homes.map((set): HomeCase => [set, null, '/work/App']), ...cwds('/').map((cwd): HomeCase => [null, null, cwd])] },
  'gemini-home-mac': { platform: mac, files: { '/x': '' }, call: homeFor, inputs: [[null, null, '/Work/App']] as HomeCase[] },
  'gemini-home-win32': { platform: windows, files: { 'C:/x': '' }, call: homeFor, inputs: [...homes.map((set): HomeCase => [set, null, 'C:\\App']), ...homes.map((set): HomeCase => ['D:\\ignored', place('wsl', set === null ? {} : { GEMINI_CLI_HOME: set }), 'C:\\App']), ...cwds('\\').flatMap((cwd): HomeCase[] => [[null, null, cwd], [null, ssh, cwd]])] },
  'gemini-reported-linux': { platform: linux, files: { '/x': '' }, call: reported, inputs: [[null, ID, paths], [null, '', paths]] as Parameters<typeof reported>[] },
  'gemini-reported-win32': { platform: windows, files: { 'C:/x': '' }, call: reported, inputs: [[null, ID, paths], [wsl(), ID, paths], [ssh, ID, paths]] as Parameters<typeof reported>[] },
  'gemini-host-search': { platform: windows, files: { 'C:/x': '' }, call: hostSearch, inputs: ids.flatMap((id): [string, string, CliPlace][] => [[id, 'C:\\shop', ssh], [id, 'C:\\shop\\My App', wsl()]]) },
  'gemini-settings-text': { call: parseGeminiSettings, inputs: each(settingsTexts) },
  'gemini-account-settings': { call: deriveGeminiAccountSettings, inputs: auths.flatMap((source) => [undefined, { auth: { selectedType: 'oauth-personal' } }, { auth: { selectedType: null } }, { auth: 'x' }].map((current): [Record<string, unknown>, Record<string, unknown>] => [withSecurity(source), withSecurity(current)])) },
  'gemini-identity': { platform: linux, files: (...given: Identity) => identityFiles(...given), call: (own: boolean, ..._texts: (string | null)[]) => identifyGeminiHome('/h', own), inputs: identities },
  'gemini-account-facts-linux': { platform: linux, files: { '/x': '' }, call: accountFacts, inputs: each([null, '', '/own/trust.json']) },
  'gemini-account-facts-win32': { platform: windows, files: { 'C:/x': '' }, call: accountFacts, inputs: each([null]) },
  'gemini-hooks-build': { platform: linux, files: { '/x': '' }, call: (existing: never, hint: string | null) => hooked(() => orRefused(() => buildHooks(toForwardSlash(resolveBridgeScript('event-bridge')), EVENTS_PATH_FROM_ENVIRONMENT, existing, { backgroundShellHintCommand: hint }))), inputs: [...[...hooks, ...malformed].map((value) => [value, null]), [{}, 'hint'], [hooks[2], 'hint']] as [never, string | null][] },
  'gemini-hooks-strip': { call: (settings: never) => orRefused(() => { const copy = structuredClone(settings); return [stripKangenticEntries(copy), withoutUndefined(copy)]; }), inputs: [...[...hooks, ...malformed, undefined, null].map((value) => ({ a: 1, ...(value === undefined ? {} : { hooks: value }), b: 2 })), ...servers.map((mcpServers) => ({ ...(mcpServers === undefined ? {} : { mcpServers }), hooks: {} }))].map((value) => [value]) as [never][] },
  'gemini-injection': { call: spec, inputs: [[true, 'gemini-2.5-pro'], [false, 'x', true, 'high'], [true, 'a b', true, 'high'], [false, null], [true, null], [true, '']] as Parameters<typeof spec>[] },
  'gemini-facts': { call: facts, inputs: [[]] as [][] },
  'gemini-result-tokens': { call: estimateResultTokens, inputs: each(results) },
  'gemini-turn-usage': { call: turnUsageFromTokens, inputs: each(tokens) },
};
