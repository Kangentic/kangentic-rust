import {
  CLAUDE_ACCOUNT_SUPPORT, claudePlanDisplayName, claudeSettingsParts, claudeStateLogin, claudeUserConfigParts, deriveClaudeAccountState, deriveClaudeSettings, isClaudePlanRefusal, parseClaudeAuthStatus,
  parseClaudePlanCheck, parseSettingsText, readClaudeCachedUsage,
} from '../../../../../../../../src/main/agent/adapters/claude/accounts';
import { UnreadableUsageError } from '../../../../../../../../src/main/accounts/account-support';
import authStatus from '../../../../../../../../tests/fixtures/claude-auth-status.json';
import claudeJson from '../../../../../../../../tests/fixtures/claude-json-realistic.json';
import settingsJson from '../../../../../../../../tests/fixtures/claude-settings-realistic.json';
import stateJson from '../../../../../../../../tests/fixtures/claude-state-oauth-account.json';
import { apply, each, HOME, onDisk, withLast, type Step } from './disk';

type Json = Record<string, unknown>;
const support = CLAUDE_ACCOUNT_SUPPORT;
const SITE = 'C:/Users/dev/Documents/GitHub/site';
const WORKTREE = `${SITE}/.kangentic/worktrees/task-1`;

// What an account's `.claude.json` takes from the home.
const trusted = { hasTrustDialogAccepted: true };
const server = (command: string) => ({ command });
const states: [Json, Json, string[]][] = [
  [
    { hasCompletedOnboarding: true, oauthAccount: { emailAddress: 'one@example.com' }, userID: 'default-user', cachedUsageUtilization: { five: 1 }, fullscreenBootPending: { 1234: true }, someCacheOfTheirs: 1, cachedThing: 2, passesSeen: 3, projects: { 'C:/repo': { ...trusted, allowedTools: ['Bash'] } }, mcpServers: { shared: server('npx') } },
    { oauthAccount: { emailAddress: 'two@example.com' }, userID: 'account-user', projects: { 'C:/own': trusted, 'C:/repo': trusted }, mcpServers: { mine: server('node') } }, [],
  ],
  [{ projects: { 'C:/repo': { hasTrustDialogAccepted: false, lastCost: 1 } } }, { projects: { 'C:/repo': trusted } }, []],
  [{ projects: { 'C:/repo': 'text', 'C:/new': { ...trusted } } }, { projects: { 'C:/repo': trusted, 'C:/new': 'text' } }, []],
  [{ mcpServers: { other: server('uvx') } }, { mcpServers: { shared: server('npx'), mine: server('node') } }, ['mcpServers/shared']],
  [{ numStartups: 3 }, { mcpServers: { shared: server('npx'), mine: server('node') } }, ['mcpServers/shared', 'config/diffTool']],
  [{ mcpServers: 'text', projects: ['x'] }, { mcpServers: { mine: server('node') }, projects: { a: trusted } }, ['mcpServers/mine']],
  [{ mcpServers: { a: 1 } }, { mcpServers: null }, ['mcpServers/a']],
  [{ projects: { [WORKTREE]: { ...trusted, allowedTools: ['Bash'] } } }, { projects: { [WORKTREE]: { allowedTools: ['Bash(npm test)'] } } }, []],
  [{ projects: { [SITE]: trusted } }, { projects: { [WORKTREE]: { allowedTools: ['Bash(npm test)'], enabledMcpjsonServers: ['kangentic', 'docs'], mcpServers: { a: {} } }, [`${WORKTREE}-2`]: 'text', 'C:/mine': {} } }, []],
  [claudeJson, {}, []], [claudeJson, stateJson, []],
];
const deriveState = (source: Json, current: Json, removed: string[]) => {
  const discardedParts = new Set<string>();
  return [deriveClaudeAccountState(source, current, { removedFromHome: new Set(removed), discardedParts }), [...discardedParts]];
};
const folder = (entry: unknown) => ({ projects: { [SITE]: entry } });
const userStates: Json[] = [
  claudeJson, { autoConnectIde: true, diffTool: null, numStartups: 4, copyOnSelect: false, mcpServers: { docs: server('npx'), odd: null } }, { mcpServers: [1], projects: 'x' },
  folder({ enabledMcpjsonServers: ['kangentic'] }), folder({ enabledMcpjsonServers: ['kangentic', 'docs'] }), folder({ disabledMcpjsonServers: ['kangentic'], disabledMcpServers: ['b', 'a'] }),
  folder({ allowedTools: ['b', 'a', '\u{1F600}', '\uFF5E', 'B'] }), folder({ allowedTools: ['b', 1, 'a'] }), folder({ allowedTools: [], mcpServers: {}, enabledMcpjsonServers: [], history: [1] }),
  folder({ allowedTools: 'all', mcpServers: null, enabledMcpjsonServers: 'kangentic', disabledMcpServers: false }), folder(null), folder([]),
];

// What an account's `settings.json` takes from the home.
const settings: Json[] = [
  settingsJson, {}, { model: 'opus', env: { FIRST: '1' }, enabledPlugins: {}, permissions: { allow: ['Bash(ls)', 'Read(//c/x/**)'], deny: [], defaultMode: 'auto' } }, { permissions: { allow: ['Bash(ls)', 3], ask: 'x', other: ['a'] } },
  { permissions: {}, env: 'x', enabledPlugins: ['a'], theme: null, 'a/b': 1 },
];
const own = (...parts: string[]) => parts;
const settingsPairs: [Json, Json, string[]][] = [
  [{ model: 'opus', permissions: { allow: ['Bash(ls)', 'Bash(ls)'] } }, { model: 'sonnet' }, []],
  [{ model: 'opus', permissions: { allow: ['Bash(ls)'], defaultMode: 'default' }, theme: 'dark' }, { model: 'sonnet', permissions: { allow: ['Bash(ls)', 'Read(//c/x/**)'], defaultMode: 'default' } }, own('model', 'permissions/allow/Read(//c/x/**)', 'theme')],
  [{ permissions: { allow: ['Bash(ls)', 'Bash(git status)'], defaultMode: 'default' } }, { permissions: { allow: ['Bash(ls)'], defaultMode: 'auto' } }, own('permissions/defaultMode')],
  [{ permissions: { allow: ['Bash(ls)'], defaultMode: 'default' } }, { permissions: { defaultMode: 'default' } }, own('permissions/allow/Bash(ls)')],
  [{ enabledPlugins: { 'docs@market': true } }, { enabledPlugins: { 'docs@market': true, 'tool@market/sub': true } }, own('enabledPlugins/tool@market/sub')],
  [{ permissions: { allow: ['Bash(ls)', 'Bash(ls)', 'Bash(git status)'] } }, { model: 'sonnet' }, own('model')],
  [settingsJson, { ...settingsJson, theme: 'light' }, own('theme')],
  // A whole map or list of the account beside parts of the home's.
  [{ env: { A: '1' }, permissions: { allow: ['a'], deny: ['b'] } }, { env: {}, permissions: {} }, own('env', 'permissions')],
  [{ env: {}, permissions: { allow: [] } }, { env: { A: '1' }, permissions: { allow: ['a', 'b'] } }, own('env/A', 'permissions/allow/a', 'permissions/allow/b')],
  [{ permissions: { allow: ['a', 'b'] } }, { permissions: { allow: ['a', 7] } }, own('permissions/allow')],
  [{ permissions: { allow: ['a', 7] } }, { permissions: { allow: ['a', 'b'] } }, own('permissions/allow/a', 'permissions/allow/b')],
  [{ env: 'text', permissions: 'text' }, { env: { A: '1' }, permissions: { allow: ['a'], defaultMode: 'x' } }, own('env/A', 'permissions/allow/a', 'permissions/defaultMode')],
  // A list, a whole list, and then a rule again.
  [{ permissions: { allow: ['a'] } }, { permissions: { allow: ['a'], 'allow/x': [], ask: ['c'] }, 'x/y': 1 }, own('permissions/allow/x', 'permissions/ask/c', 'x/y', 'gone')],
];

// The answers of the CLI.
const status = (value: unknown) => JSON.stringify(value);
const signedIn = { loggedIn: true, email: 'dev@example.com' };
const statusOutputs = [
  authStatus.signedIn, authStatus.signedOut, signedIn, { ...signedIn, authMethod: 'claude.ai', subscriptionType: 'max' }, { ...signedIn, orgId: 'org-a', subscriptionType: 'max', planTier: 'ultra' }, { ...signedIn, planTier: 'max_20x', authMethod: 'console' },
  { ...signedIn, planTier: '', subscriptionType: 'team_-_plus-' }, { ...signedIn, planTier: '_-', email: '', orgId: 7 }, { ...signedIn, planTier: ' a_ _b ', authMethod: null }, { ...signedIn, planTier: '\u00e9clair' }, { loggedIn: false, planTier: 'max' }, { loggedIn: 'false' }, { error: 'x' },
].map(status).concat(['not json', '', '[]', 'null', '{}', ' {"loggedIn":true} \n', 'Update\n{"loggedIn":true}']);
const account = (oauthAccount: unknown) => ({ oauthAccount });
const loginStates = [
  stateJson, account({ emailAddress: ' dev@example.com ', organizationUuid: '', planDisplayName: ' Ultra ' }), account({ emailAddress: '  ', planDisplayName: ' ' }), account({ emailAddress: 7, planDisplayName: 7 }), account({ organizationUuid: 'org-a' }), account({}), account([]), account(null), {}, [], null, 'text',
];

// The usage it keeps.
const NOW = Date.UTC(2026, 0, 1);
const MINUTE = 60_000;
const week = { utilization: 1, resets_at: '2026-11-19T00:00:00.123456+00:00' };
const cached = (utilization: unknown, age = 0): unknown => ({ cachedUsageUtilization: { fetchedAtMs: NOW - age, utilization } });
const limit = (more: Json) => ({ seven_day: { ...week, utilization: 99 }, five_hour: { utilization: 99 }, limits: [null, { kind: 'weekly_all', percent: 100, is_active: true, scope: null, ...more }] });
const usages: [unknown, number?][] = [
  [cached({ seven_day: week, five_hour: null })], [cached({ five_hour: { utilization: 120.5, resets_at: 'soon' }, seven_day: { utilization: -3 } })], [cached({ five_hour: { utilization: '5' }, seven_day: 'x' })], [cached({ five_hour: week })],
  [cached({ seven_day: { utilization: 1, resets_at: '1969-12-31T23:59:59.500Z' } })], [cached({ seven_day: null, five_hour: null })], [cached({ weekly: week, limits: [] })], [cached({})], [cached(null)], [cached([])], [cached('x')], [{ cachedUsageUtilization: { fetchedAtMs: NOW, usage: {}, a: 1 } }],
  [{ cachedUsageUtilization: { fetchedAtMs: '1' } }], [{ cachedUsageUtilization: [] }], [{}], [[]], [null], [cached({ seven_day: week }, 10 * MINUTE)], [cached({ seven_day: week }, 10 * MINUTE + 1)], [cached({ seven_day: week }, 5), 4],
  [cached({ seven_day: week }, 60 * MINUTE - 1)], [cached({ seven_day: week }, 60 * MINUTE)], [cached({ seven_day: week }, 24 * 60 * MINUTE - 1)], [cached({ seven_day: week }, 24 * 60 * MINUTE)], [cached({ seven_day: week }, -MINUTE)],
  [cached(limit({}))], [cached(limit({ scope: 'opus' }))], [cached(limit({ is_active: false }))], [cached(limit({ percent: 99.9 }))], [cached(limit({ percent: '100' }))], [cached(limit({ kind: 'weekly_scoped' }))], [cached(limit({ kind: 'toString' }))], [cached({ ...limit({}), limits: 'x' })],
];
const usage = (state: unknown, maxAge?: number) => {
  try {
    const reading = readClaudeCachedUsage(state, NOW, maxAge);
    return 'empty' in reading ? { empty: reading.empty, cacheAge: reading.cacheAge ?? null } : { ...reading, windows: reading.windows.map((window) => withLast(window, 'windowDurationSeconds')) };
  } catch (error) {
    if (error instanceof UnreadableUsageError) return { unreadable: error.keys };
    throw error;
  }
};

// A check turn.
const refused = (more: Json = {}) => JSON.stringify({ type: 'result', is_error: true, api_error_status: 403, api_error_code: 'oauth_not_allowed_for_organization', result: 'Claude Code can\'t use your plan.', ...more });
const checks = [
  refused(), refused({ api_error_code: 'oauth_org_not_allowed' }), refused({ api_error_code: 'model_not_enabled' }), refused({ api_error_code: undefined }), refused({ is_error: false }), refused({ is_error: 'true' }), refused({ type: 'text' }),
  ...['A'.repeat(400), `${'B'.repeat(299)}.`, 'C'.repeat(300), 'Your plan has lapsed', 'Your plan has lapsed \u00b7 Renew at https://example.com/billing', ' Lapsed! ', 'Lapsed?', '   ', ' \u00b7 Renew', 'Lapsed\u00b7now', 42, null].map((result) => refused({ result })),
  ` ${refused()}\n`, 'not json', '', '[]', 'null',
  // The cut goes through an emoji, and half of one is in the answer.
  refused({ result: `${'D'.repeat(296)}\u{1F600} and more` }), refused({ result: 'Lapsed \ud83d' }), `${refused({ result: 'Lapsed \ud83d' })}\u00a0`,
];

// The login of a home, read again only when its file changed.
const login = (emailAddress: string) => JSON.stringify(account({ emailAddress, organizationUuid: 'org-a' }));
type Walk = (Step | 'ask')[];
const loginWalk = (state: string): Walk => ['ask', ['put', state, login('first@example.com'), 0], 'ask', ['put', state, login('other@example.com'), 0], 'ask', ['put', state, login('other@example.com'), 60], 'ask', ['put', state, '{"oauthAccount": {', 90], 'ask', ['put', state, '{}', 120], 'ask', ['remove', state], 'ask'];
const readLogins = async (home: string | null, walk: Walk) => {
  const answers: unknown[] = [];
  for (const step of walk) {
    if (step === 'ask') answers.push(await support.readHomeIdentity?.(home));
    else apply(step);
  }
  return answers;
};

const plain = () => ({
  kind: support.kind,
  accountEnv: support.accountEnv('/accounts/2', '/home/dev/.claude'),
  homeEnvVars: support.homeEnvVars,
  loginArgs: support.loginArgs,
  loginEmailArgs: support.loginEmailArgs?.('dev@example.com'),
  homeLoginsKeptApart: support.homeLoginsKeptApart,
  sharedEntries: support.sharedEntries.map((entry) => {
    const { how, name } = entry;
    if (how === 'link-dir' || how === 'hardlink-file') return [name, how, entry.conversationBearing];
    if (how === 'copy-file') return [name, how, entry.reportReplaced];
    if (how === 'derive-json') return [name, how, entry.keepAccountParts ?? false, entry.writeSource ?? null, entry.lock !== undefined, entry.parse !== undefined];
    return [name, how];
  }),
  usageWindows: support.usageWindows,
  overridingCredentialEnvVars: support.overridingCredentialEnvVars,
  isUsageLimitFailure: ['rate_limit', 'a rate_limit b', 'Rate limit', ''].map((detail) => support.isUsageLimitFailure?.(detail)),
});
const paths = (home: string) => support.sharedEntries.flatMap((entry) => (entry.how === 'derive-json' && entry.sourcePath && entry.targetPath ? [entry.sourcePath(home), entry.targetPath(home)] : [])).concat(support.loginFiles?.(home) ?? []);
const memory = (home: string) => support.sharedEntries.flatMap((entry) => (entry.how === 'text' ? [entry.text(home)] : []));

export default {
  'account-support': { call: plain, inputs: [[]] },
  'account-paths-linux': { platform: 'linux', files: () => ({}), call: onDisk(paths), inputs: each([`${HOME}/.claude`, '/accounts/2']) },
  'account-paths-win32': { platform: 'win32', files: () => ({}), call: onDisk(paths), inputs: each(['C:\\Users\\dev\\.claude', 'c:\\users\\DEV\\.claude', 'C:\\accounts\\2']) },
  'account-paths-darwin': { platform: 'darwin', files: () => ({}), call: onDisk(paths), inputs: each(['/accounts/2']) },
  'account-memory': { platform: 'linux', files: () => ({ '/accounts/2/CLAUDE.md': 'Mine\n', [`${HOME}/.claude/CLAUDE.md`]: 'Ours\n' }), call: onDisk(memory), inputs: each([`${HOME}/.claude`, '/accounts/2', '/accounts/3']) },
  'account-logins': { platform: 'linux', files: () => ({}), call: onDisk(readLogins), inputs: [['/accounts/logins', loginWalk('/accounts/logins/.claude.json')], [null, loginWalk(`${HOME}/.claude.json`)]] as [string | null, Walk][] },
  'account-state': { call: deriveState, inputs: states },
  'user-config-parts': { call: claudeUserConfigParts, inputs: each(userStates) },
  'settings-parts': { call: claudeSettingsParts, inputs: each(settings) },
  'account-settings': { call: (source: Json, current: Json, parts: string[]) => deriveClaudeSettings(source, current, { removedFromHome: new Set(), accountOwnParts: new Set(parts) }), inputs: settingsPairs },
  'settings-text': { call: parseSettingsText, inputs: each(['[]', '3', '"x"', 'null', '{"model": "op', 'not json', '', '{}', '\uFEFF{"theme":"dark"}', '\uFEFF\uFEFF{}', ' {"a":1}\r\n']) },
  'auth-status': { call: parseClaudeAuthStatus, inputs: each(statusOutputs) },
  'state-login': { call: (state: unknown) => [claudeStateLogin(state), claudePlanDisplayName(state)], inputs: each<unknown>(loginStates) },
  'cached-usage': { call: usage, inputs: usages.map(([state, age]) => (age === undefined ? [state] : [state, age])) as [unknown, number?][] },
  // A time without an offset is one of this computer.
  'cached-usage-zone': { timeZone: 'America/New_York', call: usage, inputs: each(['2026-11-19T00:00:00', '2026-11-19', '2026-11-19T00:00:00Z'].map((resetsAt) => cached({ seven_day: { utilization: 1, resets_at: resetsAt } }))) },
  'plan-refusal': { call: isClaudePlanRefusal, inputs: each(['oauth_org_not_allowed', ' account_on_hold\n', 'billing_error', 'rate_limit', '', 'billing_error x']) },
  'plan-check': { call: parseClaudePlanCheck, inputs: each(checks) },
};
