import { CODEX_ACCOUNT_SUPPORT, identifyCodexAuthFile, withoutSqliteHome } from '../../../../../../../src/main/agent/adapters/codex/accounts';
import { CodexAdapter } from '../../../../../../../src/main/agent/adapters/codex/codex-adapter';
import { CodexStatusParser } from '../../../../../../../src/main/agent/adapters/codex/status-parser';
import exitSummary from '../../../../../../../tests/fixtures/codex-0.174.0-exit-summary.txt';
import { each, onDisk } from './disk';
import { placeNamed, type PlaceName } from './places';

const ID = '019d60ac-b67c-7a22-8bcb-af55c1295c98';
const OTHER = '0199aaaa-bbbb-7ccc-8ddd-eeeeffff0000';

const facts = () => {
  const adapter = new CodexAdapter();
  const { runtime } = adapter;
  const { statusFile, sessionId, sessionHistory, streamOutput, longPasteShownAs } = runtime;
  return {
    name: adapter.name, displayName: adapter.displayName, sessionType: adapter.sessionType, processNames: adapter.processNames, hooksRunNode: adapter.hooksRunNode, reportsRateLimits: adapter.reportsRateLimits, reportsCompaction: adapter.reportsCompaction, supportsCallerSessionId: adapter.supportsCallerSessionId,
    resumePromptDelivery: adapter.resumePromptDelivery, supportsWslCli: adapter.supportsWslCli, remoteCliName: adapter.remoteCliName, capturesInteractiveSessionId: adapter.capturesInteractiveSessionId, kangenticMcp: adapter.kangenticMcp, permissions: adapter.permissions, defaultPermission: adapter.defaultPermission,
    launchOptions: adapter.launchOptions, scopesTranscriptReadsByTime: adapter.scopesTranscriptReadsByTime, fileChangeTools: adapter.fileChangeTools, backgroundCommands: adapter.backgroundCommands, pastedImages: adapter.pastedImageNativeExtensions, subagentSpawnTool: adapter.subagentSpawnToolName,
    answerCapabilities: adapter.answerCapabilities, exitSequence: adapter.getExitSequence(), firstOutput: ['', 'x', '\x1b[?25l', 'a\x1b[?25h'].map((data) => adapter.detectFirstOutput(data)), remoteFiles: adapter.remoteFiles(), canVerifySlash: adapter.canVerifySlashSubmission(),
    reportsTurnEnd: runtime.reportsTurnEnd, longPaste: [longPasteShownAs?.pattern.source, longPasteShownAs?.pattern.flags, longPasteShownAs?.overCharacters], activity: runtime.activity.kind, status: statusFile?.parseStatus('{}') ?? null,
    withinSpawnWindow: sessionId?.filesystemMatchWithinSpawnWindow, startsAtFirstPrompt: sessionId?.conversationStartsAtFirstPrompt, historyIsFullRewrite: sessionHistory?.isFullRewrite, historySuppresses: sessionHistory?.suppressesPtyFallback, streamSuppresses: streamOutput?.suppressesPtyFallback,
  };
};
const accountFacts = () => {
  const support = CODEX_ACCOUNT_SUPPORT;
  return {
    defaultHome: support.defaultHome(), accountEnv: support.accountEnv('/accounts/2', '/home/dev/.codex'), homeEnvVars: support.homeEnvVars, loginArgs: support.loginArgs, conversationsStayOnAccount: support.conversationsStayOnAccount, unproven: support.unproven, overriding: support.overridingCredentialEnvVars,
    entries: support.sharedEntries.map((entry) => ({ name: entry.name, how: entry.how, conversationBearing: 'conversationBearing' in entry ? entry.conversationBearing : null, holds: 'holds' in entry ? entry.holds : null, changed: 'transform' in entry && entry.transform !== undefined })),
    refusals: ['Encrypted content organization_id did not match', 'ENCRYPTED CONTENT', 'organization_id did not match', 'rate limit', ''].map((detail) => support.isConversationRefusal?.(detail)),
  };
};

const encoded = (claims: unknown) => Buffer.from(JSON.stringify(claims)).toString('base64url');
const token = (claims: unknown) => `header.${encoded(claims)}.signature`;
const auth = (plan: unknown) => ({ 'https://api.openai.com/auth': { chatgpt_plan_type: plan } });
const login = (idToken: unknown, more: object = {}) => JSON.stringify({ OPENAI_API_KEY: null, tokens: { id_token: idToken }, ...more });
const MAIL = 'dev@example.com';
const padded = Buffer.from(JSON.stringify({ email: 'a??>>~~é@example.com' })).toString('base64');
const authFiles = [
  login(token({ email: MAIL, ...auth('plus') })), login(token({ email: MAIL, ...auth('edu_plus') })), login(token({ email: MAIL, ...auth('PRO--x_') })), login(token({ email: MAIL, ...auth('unknown') })), login(token({ email: MAIL, ...auth('') })), login(token({ email: MAIL, ...auth('_') })), login(token({ email: MAIL, ...auth(7) })), login(token({ email: MAIL, ...auth('élan') })), login(token({ email: MAIL, ...auth('\u{10428}x_\u{10428}y') })),
  login(token({ 'https://api.openai.com/profile': { email: MAIL } })), login(token({ email: '', 'https://api.openai.com/profile': { email: MAIL } })), login(token({ email: 7, 'https://api.openai.com/profile': 'x', 'https://api.openai.com/auth': [] })), login(token({})), login(token([])), login(token(null)),
  login(`h.${padded}.s`), login(`h.${padded.slice(0, 8)}\n ${padded.slice(8)}.s`), login(`h.${padded}A`), login('h.%%%.s'), login('h..s'), login('h'), login(''), login(7), login(null), JSON.stringify({ tokens: {} }), JSON.stringify({ tokens: [] }), JSON.stringify({ tokens: 'x' }),
  JSON.stringify({ OPENAI_API_KEY: 'sk-x' }), JSON.stringify({ OPENAI_API_KEY: '' }), JSON.stringify({ OPENAI_API_KEY: 7 }), JSON.stringify({ OPENAI_API_KEY: 'sk-x', tokens: { id_token: 'h' } }), '{}', '[]', 'null', '', 'no json',
];
const configs = ['', 'a = 1', 'a = 1\n  sqlite_home = "x"\n[t]\nsqlite_home = "y"\n', 'sqlite_home="x"\r\nsqlite_home2 = 1\r\n', '\tsqlite_home\t= 1\n# sqlite_home = 2\nsqlite_home', 'a = [\n  "x",\n]\nsqlite_home = "x"', 'a = 1\n  [t]\nsqlite_home = "y"', 'sqlite_home = 1\nsqlite_home = 2'];

const contexts = [
  { session_id: ID }, { thread_id: ID }, { threadId: ID }, { session_id: null, thread_id: ID }, { session_id: ID, thread_id: OTHER, threadId: 'x' }, { thread_id: ID, threadId: OTHER }, { session_id: 7, thread_id: ID }, { session_id: '' }, { cwd: '/p' }, {}, [], 'x', 7, true, null,
].map((context) => JSON.stringify(context)).concat(['', 'no json', '{"session_id":', ...['\u00a0', '\ufeff', ' \r\n\t'].flatMap((blank) => [`${blank}{"session_id":"${ID}"}`, `{"session_id":"${ID}"}${blank}`, `{"session_id":"${ID}","half":"\\ud83d"}${blank}`])]);
const outputs = [
  `session id: ${ID}`, `model: x\r\nsession id:\r\n  ${ID}\r\nuser`, `Session ID: ${ID}`, `session id: ${ID.toUpperCase()}`, `session id: ${ID.slice(1)}`, `session id:${ID}`, `session id: ${ID}ff`, exitSummary, `To continue this session, run:\n  codex resume ${ID}`, `TO CONTINUE THIS SESSION, RUN: CODEX RESUME ${ID.toUpperCase()}`,
  `$ codex resume ${ID}`, 'codex resume thr_abc123', 'run codex\n resume  thr_a.b/c d', 'Codex resume thr_x', `codex resume thr_1\nsession id: ${ID}`, `To continue this session, run: codex resume ${OTHER}\nsession id: ${ID}`, 'codex resume thr_', '', 'nothing here',
];
const FLAG = '-c "check_for_update_on_startup=false"';
const commands = [
  `codex -C /p --model gpt-5 ${FLAG} "hi"`, `codex -C /p ${FLAG} "use --model x"`, `codex --model "gpt 5" ${FLAG}`, `codex --model 'gpt 5' ${FLAG}`, 'codex --model gpt-5', 'codex --model', 'codex', `codex --model "  " ${FLAG}`, `codex --model " a " ${FLAG}`, 'codex--model x', 'codex --model\n x --model y', 'codex --model "', 'codex --model "" x', '',
];
const lines = ['{"ts":1,"type":"idle"}', '{"ts":1,"type":"tool_start","tool":"Bash","detail":"ls"}\r', ' {"ts":1,"type":"prompt"} ', 'no json', '', '{"ts":1'];

export default {
  'codex-facts': { platform: 'linux', files: () => ({}), call: facts, inputs: [[]] as [][] },
  'codex-account-facts': { platform: 'linux', files: () => ({}), call: onDisk(accountFacts), inputs: [[]] as [][] },
  'codex-auth-file': { call: identifyCodexAuthFile, inputs: each(authFiles) },
  'codex-without-sqlite-home': { call: withoutSqliteHome, inputs: each(configs) },
  'codex-id-from-hook': { platform: 'linux', files: () => ({}), call: (context: string) => new CodexAdapter().runtime.sessionId?.fromHook?.(context) ?? null, inputs: each(contexts) },
  'codex-id-from-output': { platform: 'linux', files: () => ({}), call: (data: string) => new CodexAdapter().runtime.sessionId?.fromOutput?.(data) ?? null, inputs: each(outputs) },
  'codex-configured-model': { platform: 'linux', files: () => ({}), call: (command: string) => new CodexAdapter().configuredModelFromCommand(command), inputs: each(commands) },
  'codex-event-line': { call: CodexStatusParser.parseEvent, inputs: each(lines) },
  'codex-remote-transcript': {
    platform: 'win32', files: () => ({}),
    call: (id: string, place: PlaceName) => {
      const target = placeNamed(place);
      return new CodexAdapter().remoteTranscriptFiles({ agentSessionId: id, cliTarget: target as never });
    },
    inputs: [[ID, 'ssh'], [ID, 'wsl'], ['../x', 'ssh'], ['', 'ssh'], ['a_b-1', 'ssh']] as [string, PlaceName][],
  },
};
