import { GROK_ACCOUNT_SUPPORT, identifyGrokAuthFile, parseGrokBilling } from '../../../../../../../src/main/agent/adapters/grok/accounts';
import { extractGrokUserTurn } from '../../../../../../../src/main/agent/adapters/grok/command-injection-verifier';
import { parseGrokVersion } from '../../../../../../../src/main/agent/adapters/grok/detector';
import { GrokAdapter, grokInitSessionId } from '../../../../../../../src/main/agent/adapters/grok/grok-adapter';
import { buildGrokHooks, GROK_BACKGROUND_COMMAND_SPEC } from '../../../../../../../src/main/agent/adapters/grok/hook-manager';
import { clearGrokModelsCacheMemo, grokCachedModelDisplayName, grokModelContextWindow, grokModelDisplayName, grokModelIdFromDisplayName } from '../../../../../../../src/main/agent/adapters/grok/session-history-parser';
import { cwdToSessionsDirName, grokAgentHostTranscriptPath, grokAgentHostUsageJsonPath, grokChatHistoryPath, grokHomeDir, grokSessionDir, grokUpdatesJsonlPath } from '../../../../../../../src/main/agent/adapters/grok/session-paths';
import { cleanGrokTranscript } from '../../../../../../../src/main/agent/adapters/grok/transcript-cleanup';
import { extractTextContent, unwrapUserQuery } from '../../../../../../../src/main/agent/adapters/grok/transcript-parser';
import { normalizeForCompare } from '../../../../../../../src/main/agent/adapters/grok/trust-manager';
import { resolveBridgeScript } from '../../../../../../../src/main/agent/shared/bridge-utils';
import type { CliPlace } from '../../../../../../../src/main/agent/shared/cli-target';
import { toForwardSlash } from '../../../../../../../src/main/shared/paths';
import { each, linux, on, ssh, windows, wsl } from '../../../gemini/fixtures/record/computer';
import { hooked } from '../../../gemini/fixtures/record/hook-programs';
import { inReadingOrder, inUsageOrder } from '../../../gemini/fixtures/record/plain';

const line = (value: unknown) => `${JSON.stringify(value)}\n`;
const lines = (...values: unknown[]) => values.map(line).join('');
const ID = '01a00b63-e666-71b3-8a30-a1829680cfdc';
const adapter = () => new GrokAdapter();

const versions = ['', 'grok 1.0.45', ' Grok  2.1.0-beta.3+x (abc)\n', 'grok', 'grok v1', 'x grok 1.0', 'grok\t0', 'grok 1.0\u00e9', 'grok-1.0'];
const inits: unknown[] = [
  '', '"init"', '{"init"', line({ type: 'system', subtype: 'init', session_id: ID }), { type: 'system', subtype: 'init' }, { type: 'system', subtype: 'init', session_id: 5 }, { type: 'system', subtype: 'init', session_id: '' }, { type: 'assistant', subtype: 'init', session_id: ID }, { type: 'system', subtype: 'end', session_id: 'x', more: 'init' }, { type: 'system', subtype: 'init', session_id: 'a b/..' }, '["init"]',
];

// The account of a home.
const login = (more: object = {}) => ({ key: 'k', email: 'a@example.com', ...more });
const auths: (string | null)[] = [
  null, '', '{', '[]', '5', '{}', ...[{ one: login() }, { one: login({ key: '' }) }, { one: login({ key: 5 }) }, { one: login({ email: '' }) }, { one: login({ email: 5 }) }, { one: login({ email: undefined }), two: login({ email: 'b@example.com' }) }, { one: 5, two: [login()], three: null }, { b: login({ email: 'b@example.com' }), 1: login({ email: 'first@example.com' }) }, { one: { email: 'a@example.com' } }].map((value) => JSON.stringify(value)),
];
const config = (more: object = {}) => ({ config: { creditUsagePercent: 42.5, currentPeriod: { type: 'USAGE_PERIOD_TYPE_WEEKLY', start: '2026-10-20T00:00:00Z', end: '2026-10-27T00:00:00.500Z' }, ...more } });
const billings: unknown[] = [
  null, 5, 'x', [], {}, { config: null }, { config: [] }, { config: {} }, config(), config({ creditUsagePercent: -5 }), config({ creditUsagePercent: 140 }), config({ creditUsagePercent: '42' }), config({ currentPeriod: undefined }), config({ currentPeriod: 'x' }), config({ currentPeriod: { type: 'monthly' }, billingPeriodStart: '2026-10-01', billingPeriodEnd: '2026-11-01' }), config({ currentPeriod: { type: 'biweekly', start: '', end: 5 }, billingPeriodStart: '2026-10-01', billingPeriodEnd: '2026-11-01T10:00:00+02:00' }),
  config({ currentPeriod: { type: 5, start: '2026-10-27T00:00:00Z', end: '2026-10-20T00:00:00Z' } }), config({ currentPeriod: { start: 'never', end: '2026-10-20T00:00:00Z' } }), config({ currentPeriod: { start: '2026-10-20T00:00:00Z', end: 'never' } }), config({ currentPeriod: { start: '2026-10-20T00:00:00.000Z', end: '2026-10-20T00:00:01.499Z' } }), config({ currentPeriod: { start: '2026-10-20T00:00:00.000Z', end: '2026-10-20T00:00:01.500Z' } }), config({ currentPeriod: { end: '1969-12-31T23:59:59.500Z' } }),
];
const accountFacts = (home: string | null) => on(() => {
  const { kind, defaultHome, accountEnv, homeEnvVars, loginArgs, sharedEntries, unproven, overridingCredentialEnvVars, isUsageLimitFailure } = GROK_ACCOUNT_SUPPORT;
  const failures = ['', 'rate_limit', 'Error: INVALID_REQUEST', 'You are out of credits.', 'usage limit reached', 'credit limit', 'spending cap', 'spending-limit', 'usage-exhausted', 'spending limit', 'network error'];
  return { kind, defaultHome: defaultHome(), accountEnv: accountEnv('/accounts/2', '/home/dev/.grok'), homeEnvVars, loginArgs, sharedEntries, unproven, overridingCredentialEnvVars, limits: failures.map((detail): [string, boolean | undefined] => [detail, isUsageLimitFailure?.(detail)]) };
}, { env: home === null ? {} : { GROK_HOME: home } })();

// What it prints when nobody is signed in.
const sentences = [
  'Not signed in. Run `grok login` to authenticate (or `grok login --device-code` if no browser is available).', 'Headless mode requires a grok.com session. Run `grok login` to sign in, or use `grok agent stdio` for API-key access.', 'Your session has expired. Run `grok login` to sign in again.', 'Your auth token is invalid or expired. Run `grok login` to re-authenticate.', 'Your GROK_DEPLOYMENT_KEY is invalid or expired. Please contact a team admin.',
];
const failures = ['', 'hello', ...sentences, `\x1b[31m${sentences[0]}\x1b[0m\r\n`, `x\n${sentences[2]}\ny`, `${sentences[2]} Now.`, `He said: ${sentences[2]}`, sentences[2].toLowerCase(), sentences[2].slice(0, -1), 'You are not authenticated.'];

// A screen, in the parts it arrives in. Each of the two parsers of a case has a state of its own.
const cache = (models: unknown) => JSON.stringify({ models });
const known = cache({ 'grok-4.6': { info: { name: 'Grok 4.6', context_window: 256_000 } }, 'fast-reasoner': { info: { name: 'Fast Reasoner', context_window: 1_000_000 } }, 'grok-fast': { info: { name: 'grok-4.6' } }, plain: { info: { context_window: 0 } }, text: { info: { name: '', context_window: '5' } }, torn: { info: 5 }, none: null, '7': { info: { name: 'Seven ' } } });
const caches: Record<string, string | null> = { none: null, known, torn: '{', list: '[]', empty: cache({}), array: cache([]) };
const withCache = (name: string): Record<string, string> => { const text = caches[name]; return { '/home/dev/x': '', ...(text === null ? {} : { '/home/dev/.grok/models_cache.json': text }) }; };
const bar = (text: string) => `Grok 4.6 \u00b7 ${text}`;
const screens: string[][] = [
  [], [''], ['Grok 4.6 ', '\u00b7 7.8%\n', bar('7.8%\n'), bar('9.1%\n')], [bar('7.8%'), ' ', bar('7.8 %')], ['Done \u00b7 50%\n'], ['Fast Reasoner \u00b7 12%\n', 'Fast Reasoner \u00b7 12%\n', 'Fast Reasoner \u00b7 13%\n'], ['fast reasoner \u00b7 12%\n'], ['\u00b7 5%'], [bar('140%')], [bar('0%')], [bar('-5%')], ['GROK \u00b7 3%'], ['Grokking \u00b7 3%'],
  ['Run the plan \u00b7 default\n'], ['17k / 256k\nCoverage \u00b7 always-approve\n'], ['17k / 256k\n', 'Grok 4.6 (high) \u00b7 always-approve\n', '17k / 256k\n', 'Grok 4.6 (high) \u00b7 always-approve\n', '18k / 256k\n'], ['1.2m / 2M\n'], ['300k / 256k\n'], ['1k / 31k'], ['1k / 32k'], ['0k/32K'], ['1.2345k / 256k'], [`${'x'.repeat(100)}\n117k / 256k`, ` ${'y'.repeat(85)}`, 'y'], ['17k / 256k 20k / 256k 5%'], ['x17k / 256k'], ['17k / 256kb'], ['17 / 256'],
  ...['bypass-permissions', 'bypassPermissions', 'accept-edits', 'acceptEdits', 'dont-ask', 'dontAsk', 'never-ask', 'default', 'plan', 'auto', 'AUTO', 'automatic', 'planned', 'other'].map((mode) => [`Grok 4.6 \u00b7 ${mode}`]), ...['(xhigh)', '(high)', 'medium', ' LOW', '(max)', 'high high'].map((effort) => [`Grok 4.6 ${effort} \u00b7 plan`, `Grok 4.6 ${effort} \u00b7 5%`]),
  [`\x1b[1mGrok 4.6\x1b[0m \x1b[2m\u00b7 5%\x1b[0m`], [`${'z'.repeat(200)} Grok 4.6 \u00b7 5%`], [`${'z'.repeat(90)}Grok 4.6`, ' \u00b7 5%'], [`${'z'.repeat(80)} Grok 4.6`, ' \u00b7 5%', ' \u00b7 6%'], [`${'Grok word '.repeat(12)}`, '\u00b7 5%'], ['Grok 4.6 \u00b7 5%\nFast Reasoner \u00b7 plan'], ['Fast Reasoner \u00b7 5%\nGrok 4.6 \u00b7 plan'], ['17k / 256k Grok 4.6 \u00b7 5%'], ['Grok 4.6 \u00b7 5% then 17k / 256k'], ['Grok 4.6 \u00b7 5%', '5% \u00b7 6%'], [`\u{1F680}${'\u6f22'.repeat(60)} Grok 4.6`, ' \u00b7 5%'], [`${'a'.repeat(95)}\u{1F680}`, 'Grok 4.6 \u00b7 5%'], [`a\u{1F680}${' '.repeat(87)}Grok 4.6`, ' \u00b7 5%'],
];
const tui = on((_cache: string, chunks: string[]) => {
  clearGrokModelsCacheMemo();
  const grok = adapter();
  const [first, second] = [0, 1].map(() => grok.runtime.streamOutput!.createParser());
  const shown = (reading: ReturnType<typeof first.parseTelemetry>) => (reading ? { ...reading, usage: reading.usage && inUsageOrder(reading.usage) } : reading);
  const whole = grok.usageFromOutput(chunks.join(''));
  return { apart: chunks.map((chunk) => shown(first.parseTelemetry(chunk))), last: shown(second.parseTelemetry(chunks.at(-1) ?? '')), whole: whole && inUsageOrder(whole) };
});

// The updates of a session.
const update = (value: unknown, meta?: unknown) => ({ method: 'session/update', params: { sessionId: ID, update: value, ...(meta === undefined ? {} : { _meta: meta }) } });
const typed = (sessionUpdate: unknown, more: object = {}) => update({ sessionUpdate, ...more });
const done = (usage?: unknown) => typed('turn_completed', { usage });
const said = (modelId: unknown) => typed('user_message_chunk', { _meta: { modelId } });
const usage = { inputTokens: 100, outputTokens: 20, costUsdTicks: 12_345_678, apiDurationMs: 900 };
const histories = [
  '', '{', '[]', 'null', lines({}), lines({ params: 5 }), lines({ params: { update: 5 } }), ...['user_message_chunk', 'agent_message_chunk', 'agent_thought_chunk', 'tool_call', 'tool_call_update', 'turn_completed', 'retry_state', 'plan', 5, null].map((type) => lines(typed(type))), lines(typed('retry_state', { type: 'failed' })), lines(done(), typed('retry_state', { type: 'failed' })), lines(done(), typed('retry_state', { type: 'retrying' })), lines(typed('tool_call'), done(usage)),
  lines(update({}, { totalTokens: 64_000 })), lines(update(5, { totalTokens: 64_000 })), lines(update({}, { totalTokens: '5' })), lines(said('grok-4.6'), update({}, { totalTokens: 64_000 }), done(usage)), lines(said('grok-4.6'), done(usage), said('fast-reasoner')), lines(said(''), said(5)), lines(said('plain'), update({}, { totalTokens: 5 })), lines(said('unknown'), update({}, { totalTokens: 5 })), lines(said('grok-4.6'), said('')),
  lines(done({ ...usage, modelUsage: { a: 1, 'grok-4.6': 1 } })), lines(done({ ...usage, modelUsage: { b: 1, 5: 1 } })), lines(done({ ...usage, modelUsage: {} })), lines(done({ modelUsage: [1] })), lines(said('kept'), done({ modelUsage: { other: 1 } })), lines(done({ outputTokens: 5 })), lines(done({ outputTokens: 5, apiDurationMs: 6 })), lines(done({ costUsdTicks: 0 })), lines(done({ costUsdTicks: 1e10 })), lines(done({ costUsdTicks: '5', apiDurationMs: '6', outputTokens: '7' })), lines(said('m'), done({ apiDurationMs: 6 })), lines(done('x')), lines(done(usage), done({ outputTokens: 30 })),
  lines(said('grok-4.6'), done(usage)).replaceAll('\n', '\r\n'), lines(said('grok-4.6'), done(usage)).slice(0, -20), `not json\n\n  ${line(done(usage))}`, lines(update({}, { totalTokens: 1.5 }), said('7'), update({}, { totalTokens: 0 })),
];
const history = on((_cache: string, text: string) => { clearGrokModelsCacheMemo(); return inReadingOrder(adapter().runtime.sessionHistory!.parse(text, 'append')); });
const names = ['grok-4.6', 'fast-reasoner', 'Grok 4.6', '  grok 4.6 ', 'FAST REASONER', 'plain', 'none', '', ' ', 'seven', '7', 'torn', 'unknown'];
const modelNames = on((_cache: string, name: string) => { clearGrokModelsCacheMemo(); return [grokModelContextWindow(name) ?? null, grokModelDisplayName(name), grokCachedModelDisplayName(name), adapter().modelDisplayName(name), grokModelIdFromDisplayName(name)]; });

const commands = [
  '', 'grok', 'grok --model grok-4.6', "grok --model 'fast-reasoner' -- 'x'", 'grok --model "fast-reasoner"', 'grok --model', "grok --model ''", 'grok --model "  "', 'grok --model " spaced "', "grok '--' '--model x'", 'grok -- --model x', "grok --permission-mode plan -- 'use --model x'", 'grok --model a -- --model b', 'grok --model=x', 'grok --model\n\tx', 'grok --reasoning-effort high --model caf\u00e9-\u{1F680}', 'grok --model a --model b', "grok --model 'a", 'grok\u00a0--\u00a0--model x', 'grok --model "a b"',
];
const configured = on((_cache: string, command: string) => { clearGrokModelsCacheMemo(); return adapter().configuredModelFromCommand(command); });
const spec = (modelChanged: boolean, model: string | null, effortChanged = false, effort: string | null = null) => adapter().getInjectionSequence({ modelChanged, model, effortChanged, effort } as never);

// A message of the user, as each version writes it.
const query = (text: string) => `<user_query>\n${text}\n</user_query>`;
const clock = '<timestamp>Monday, Aug 24, 2026, 3:16 PM (UTC+8)</timestamp>\n';
const contents: unknown[] = [
  undefined, null, 5, '', 'plain', ' <user_query>\r\nspaced\r\n</user_query> ', query('/code-review'), query('one\r\ntwo'), '<user_query>\r\none\r\n\r\ntwo\r\n</user_query>', `${query('a')} b`, `${clock}${query('run the tests')}`, `${clock}typed`, query(''), query('<task>\ninner\n</task>'), '<other>x</other>', `<cursor_commands>\nx\n</cursor_commands>${query('y')}`, { type: 'text', text: query('one') }, { text: '' }, { text: 5 }, [], ['a', { text: 'b' }, { type: 'image' }, 5, null, { text: '' }], [{ type: 'text', text: '' }], [{ type: 'text', text: query('in a list') }], ['only text'],
];
const turns = ['', 'not json', '[]', '5', ...contents.flatMap((content) => [line({ type: 'user', content }), line({ role: 'user', message: { content } })]), line({ role: 'user', message: 5, type: 'user', content: 'old' }), line({ role: 'assistant', message: { content: 'x' } }), line({ type: 'assistant', content: 'x' }), ...['system_reminder', '', 5].map((reason) => line({ type: 'user', synthetic_reason: reason, content: 'x' }))];

// No line here is one of those every agent's cleanup drops, and no paragraph comes twice: another crate has those.
const screenLines = [
  ' Grok Build  1.0.45', 'Grok 4.6 is here', 'grok4.6ishere', 'Click here to Upgrade', 'Upgrade for more usage', 'New worktree   ctrl+w', 'Resume sessionctrl+s', ' Changelog ', 'Changelog of it', 'Quit ctrl+q', ' 5 \u280b\u2819 3 ', '\u280b text', 'Help improve Grok', '[Opt out] [Opt in]', 'Opt-in to allow SpaceXAI', 'OptintoallowSpaceXAI', 'Read Terms and Privacy Policy', '\u25c6 Thinking\u2026', 'Thinking...', 'Thixnking\u2026 3.5s', 'Thought for 3.5s', 'Responding\u2026 2s', 'Worked for 12s', 'Ctrl+x: shortcuts', 'Enter : send', 'Shift+Tab : mode', '[stable]', 'x [stable]', ' /model  Pick one', '/model pick one', '/ Not', 'Resume this session with:', 'grok --resume abc', 'grok --resume abc now', '  grok  --resume  a-b  ', 'plain text',
];
const cleanups = [
  '', ' ', 'plain', screenLines.join('\n'), ' > first\none\n\n\n\n > second question\ntwo\n  more\n\n\n\nend', '> only a prompt', '>no space', '>  \nx', ' >\tby tab\nanswer', 'a\r\n > crlf\r\nb', `${screenLines.join('\n')}\n > hello \u6f22\n${screenLines.join('\n')}\nHi \u{1F680}\n\nResume this session with:\n  grok --resume ${ID}\n`,
];

const cwds = (sep: string) => ['', '/', `${sep}work${sep}My App`, `${sep}work${sep}app${sep}`, `${sep}work${sep}a'(b)*!~${sep}\u00c9\u{1F680}%20`, 'relative', 'C:\\', 'C:\\Work\\App', 'C:/Work/App/', '/mnt/c/Work/App', 'C:\\shop\\x', `${sep}work${sep}a${sep}..${sep}B//`];
const homes = [null, '', '  ', '/data/grok', ' /data/grok/ ', '~/grok', 'relative', 'D:\\grok', '/mnt/d/grok'];
type PathCase = [set: string | null, place: CliPlace | null, cwd: string];
/** Any other folder would be looked for in the one the recorder runs in. */
const isWhole = (cwd: string) => (process.platform === 'win32' ? /^[A-Za-z]:[\\/]/ : /^\//).test(cwd);
const paths = (set: string | null, place: CliPlace | null, cwd: string) => on(() => [
  grokHomeDir(place), cwdToSessionsDirName(cwd, place), grokSessionDir(cwd, ID, place), grokUpdatesJsonlPath(cwd, ID, place), grokChatHistoryPath(cwd, ID, place), grokAgentHostTranscriptPath(cwd, ID, place), grokAgentHostUsageJsonPath(ID, place), place || isWhole(cwd) ? normalizeForCompare(cwd, place) : null,
], { env: set === null ? {} : { GROK_HOME: set } })();
const remoteFiles = on((cwd: string, place: CliPlace) => adapter().remoteTranscriptFiles({ agentSessionId: ID, cwd, cliTarget: place as never }));

const facts = () => {
  const grok = adapter();
  const { name, displayName, reportsCompaction, sessionType, processNames, supportsCallerSessionId, resumePromptDelivery, kangenticMcp, backgroundCommands, supportsWslCli, remoteCliName, transcriptHasTimestamps, subagentSpawnToolName, permissions, defaultPermission, answerCapabilities, runtime } = grok;
  return {
    name, displayName, reportsCompaction, sessionType, processNames, supportsCallerSessionId, resumePromptDelivery, kangenticMcp, backgroundCommands, supportsWslCli, remoteCliName, transcriptHasTimestamps, subagentSpawnToolName, permissions, defaultPermission, answerCapabilities,
    remoteFiles: grok.remoteFiles(), statusIsFullRewrite: runtime.statusFile?.isFullRewrite, historyIsFullRewrite: runtime.sessionHistory?.isFullRewrite, suppressesPtyFallback: runtime.streamOutput?.suppressesPtyFallback, reportsTurnEnd: runtime.reportsTurnEnd, activity: runtime.activity?.kind, status: runtime.statusFile?.parseStatus('{}'), pasteVerifier: grok.getSubmissionVerifier('paste'), canVerifySlash: grok.canVerifySlashSubmission(), canEscalate: grok.canEscalateOnVerificationFailure(), exitSequence: grok.getExitSequence(), backgroundCommandSpec: GROK_BACKGROUND_COMMAND_SPEC,
  };
};

const cacheNames = Object.keys(caches);
const onCaches = (values: string[]): [string, string][] => [...values.map((value): [string, string] => ['known', value]), ...values.map((value): [string, string] => ['none', value])];

export default {
  'grok-version': { call: parseGrokVersion, inputs: each(versions) },
  'grok-init': { call: grokInitSessionId, inputs: each(inits.map((value) => (typeof value === 'string' ? value : JSON.stringify(value)))) },
  'grok-auth-file': { call: identifyGrokAuthFile, inputs: each(auths) },
  'grok-billing': { call: parseGrokBilling, inputs: each(billings) },
  'grok-billing-new-york': { timeZone: 'America/New_York', call: parseGrokBilling, inputs: each([config({ currentPeriod: { start: '2026-10-20T00:00:00', end: '2026-10-27T00:00:00' } }), config({ currentPeriod: { start: '2026-10-20', end: '2026-10-27T00:00:00' } })]) },
  'grok-account-facts-linux': { platform: linux, files: { '/x': '' }, call: accountFacts, inputs: each([null, '/data/grok']) },
  'grok-account-facts-win32': { platform: windows, files: { 'C:/x': '' }, call: accountFacts, inputs: each([null]) },
  'grok-setup-failure': { call: (text: string) => adapter().identifyUserSetupFailure(text), inputs: each(failures) },
  'grok-tui': { platform: linux, files: withCache, call: tui, inputs: [...screens.map((chunks): [string, string[]] => ['known', chunks]), ...screens.map((chunks): [string, string[]] => ['none', chunks])] },
  'grok-history': { platform: linux, files: withCache, call: history, inputs: [...onCaches(histories), ...cacheNames.map((name): [string, string] => [name, lines(said('grok-4.6'), update({}, { totalTokens: 64_000 }))])] },
  'grok-model-names': { platform: linux, files: withCache, call: modelNames, inputs: [...onCaches(names), ...cacheNames.map((name): [string, string] => [name, 'grok-4.6'])] },
  'grok-command-model': { platform: linux, files: withCache, call: configured, inputs: onCaches(commands) },
  'grok-injection': { call: spec, inputs: [[true, 'grok-4.6'], [false, 'x', true, 'high'], [true, 'a:b/c@d+e-f.g', true, 'high'], [true, 'a b', true, 'x;y'], [true, 'grok-4.6\n/quit', true, 'high\r/quit'], [true, 'grok-4.6\n', true, 'high\n'], [false, null], [true, null], [true, ''], [true, 'caf\u00e9']] as Parameters<typeof spec>[] },
  'grok-user-turn': { call: extractGrokUserTurn, inputs: each(turns) },
  'grok-text-content': { call: (content: unknown) => { const text = extractTextContent(content); return [text, text === null ? null : unwrapUserQuery(text)]; }, inputs: each(contents) },
  'grok-cleanup': { call: cleanGrokTranscript, inputs: each(cleanups) },
  'grok-first-output': { call: (text: string) => adapter().detectFirstOutput(text), inputs: each(['', '\x1b[?25l', 'a\x1b[?25lb', '\x1b[?25h']) },
  'grok-event-line': { call: (text: string) => adapter().runtime.statusFile?.parseEvent(text), inputs: each(['', 'not json', '{"ts":1,"type":"idle"}', '{"ts":2,"type":"tool_start","tool":"read_file","detail":"/a"}']) },
  'grok-paths-linux': { platform: linux, files: { '/x': '' }, call: paths, inputs: [...homes.map((set): PathCase => [set, null, '/work/App']), ...cwds('/').map((cwd): PathCase => [null, null, cwd])] },
  'grok-paths-win32': { platform: windows, files: { 'C:/x': '' }, call: paths, inputs: [...homes.map((set): PathCase => [set, null, 'C:\\App']), ...homes.map((set): PathCase => ['D:\\ignored', wsl(set === null ? {} : { GROK_HOME: set }), 'C:\\App']), ...cwds('\\').flatMap((cwd): PathCase[] => [[null, null, cwd], [null, wsl(), cwd], [null, ssh, cwd]])] },
  'grok-remote-files': { platform: windows, files: { 'C:/x': '' }, call: remoteFiles, inputs: [['C:\\shop\\x', ssh], ['C:\\shop\\x', wsl()]] as [string, CliPlace][] },
  'grok-hooks-build': { platform: linux, files: { '/x': '' }, call: () => hooked(() => buildGrokHooks(toForwardSlash(resolveBridgeScript('event-bridge')))), inputs: [[]] as [][] },
  'grok-facts': { call: facts, inputs: [[]] as [][] },
};
