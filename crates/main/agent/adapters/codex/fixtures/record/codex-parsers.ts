import * as config from '../../../../../../../src/main/agent/adapters/codex/config-toml';
import { catalogAcceptsEffort, modelCatalogOf, type CodexModelCatalog } from '../../../../../../../src/main/agent/adapters/codex/model-catalog';
import { codexModelCommand, takesModelCommandArguments } from '../../../../../../../src/main/agent/adapters/codex/model-command';
import { codexPermissions } from '../../../../../../../src/main/agent/adapters/codex/permissions';
import { CodexProgramStatusParser, codexOpenStartupDialog, codexRecordsEveryTurn } from '../../../../../../../src/main/agent/adapters/codex/program-status-parser';
import { parseCodexRateLimits } from '../../../../../../../src/main/agent/adapters/codex/rate-limits';
import * as startup from '../../../../../../../src/main/agent/adapters/codex/startup-failure';
import type { SettingsChangeSpec } from '../../../../../../../src/main/agent/agent-adapter';
import type { AgentStartupScreen, StartupScreenFacts } from '../../../../../../../src/shared/types';
import refusedConfig from '../../../../../../../tests/fixtures/codex-0.171.0-project-config-refused.txt';
import resumeMissing171 from '../../../../../../../tests/fixtures/codex-0.171.0-resume-missing.txt';
import exitSummary from '../../../../../../../tests/fixtures/codex-0.174.0-exit-summary.txt';
import resumeMissing from '../../../../../../../tests/fixtures/codex-0.174.0-resume-missing.txt';
import resumeUnreadable from '../../../../../../../tests/fixtures/codex-0.174.0-resume-unreadable.txt';
import approvalRing from '../../../../../../../tests/fixtures/codex-0.174.0-status-approval.txt';
import deniedRing from '../../../../../../../tests/fixtures/codex-0.174.0-status-denied.txt';
import hooksReviewRing from '../../../../../../../tests/fixtures/codex-0.174.0-status-hooks-review.txt';
import hooksSkippedRing from '../../../../../../../tests/fixtures/codex-0.174.0-status-hooks-review-skipped.txt';
import questionRing from '../../../../../../../tests/fixtures/codex-0.174.0-status-question.txt';
import exitWithoutTurnRing from '../../../../../../../tests/fixtures/codex-0.180.0-status-exit-without-turn.txt';
import modelList from '../../../../../../../tests/fixtures/codex-app-server-model-list.json';
import publishedScreens from '../../../../../../../tests/fixtures/codex-startup-screens.json';
import { each, onDisk } from './disk';
import { placeNamed, type PlaceName } from './places';

const headers = [
  "[projects.'C:\\Users\\dev\\p']", "  [projects.'/a']  \r", "[projects.'/a']\r\r", '[projects."C:\\\\Users\\\\dev"]', '[projects."a\\"b\\\\c"]', '[projects."a\\nb"]', "[projects.'\\\\?\\C:\\p']", '[projects."\\\\\\\\?\\\\C:\\\\p"]', '[projects."a"b"]', "[projects.'a'b']",
  '[projects.a]', '[projects]', "[projects.'a'] # note", "[ projects.'a']", "[projects.'a'", '[projects.""]', "[projects.'']", "[projects.'a\rb']", "\u00a0[projects.'a']\u2028", '', "x[projects.'a']", '[projects."a\\', '[projects."\\\\"]', '[projects."a\\\\"b"]',
];
const compared = [
  'C:\\Users\\Dev\\P\\', 'c:/users/dev/./p//', '\\\\?\\C:\\P', '\\\\?\\\\\\?\\C:\\P', '/home/Dev/p/', '/home/dev/../x//', '/', '\\', '', '.', 'a\\b/', 'C:', 'C:\\', '\\\\host\\Share\\x\\', '//host/Share/x', '/mnt/c/\u0130x', '/a\\b\\', '/a/b\\/\\', '../x/', '/home/dev/p/..',
];
const trustFile = [
  'model = "gpt"', "[projects.'/a']", 'trust_level = "trusted" # yes', '', "[projects.'/b/']", '# trust_level = "x"', "trust_level='untrusted'", '[projects."/c"]', 'other = 1', '[history]', 'trust_level = "trusted"', "[projects.'/d']", '  trust_level  =  "a\\"b"', "[projects.'/e']", 'trust_level = 5', "[projects.'/e']", "trust_level = ''", '[[tools]]',
  "[projects.'\\\\?\\/f']", 'trust_level = "trusted', 'trust_level = "later"', "[projects.'/G']", 'trust_level = "upper"', "[projects.'\\h\\i']", "trust_level = 'host'",
];

const at = Date.parse('2026-11-09T12:00:00.000Z');
const primary = (more: object) => ({ primary: { used_percent: 5, ...more } });
const limits: unknown[] = [
  { limit_id: 'codex', limit_name: null, primary: { used_percent: 42.6, window_minutes: 300, resets_at: at / 1000 + 3600 }, secondary: { used_percent: 12, window_minutes: 10080, resets_at: at / 1000 + 259_200 }, credits: null, plan_type: 'pro' },
  null, undefined, [], 'x', 5, {}, { limit_id: 'codex', primary: null, secondary: null }, { limit_id: 'gpt-max', secondary: { used_percent: 120, window_minutes: 300, resets_at: at / 1000 } }, { limit_id: '', ...primary({}) }, { limit_id: 7, ...primary({ window_minutes: null }) },
  primary({ window_minutes: 300, resets_in_seconds: 900 }), primary({ window_minutes: 300, resets_in_seconds: 0.7 }), primary({ resets_in_seconds: -1 }), primary({ resets_in_seconds: '9' }), primary({ resets_at: 0, resets_in_seconds: 9 }), primary({ resets_at: 1_800_000_000_500 }), primary({ resets_at: 1e12 }), primary({ resets_at: 1234.9 }), primary({ resets_at: -4 }),
  primary({ window_minutes: 0 }), primary({ window_minutes: -5 }), primary({ window_minutes: 45 }), primary({ window_minutes: 90.5 }), primary({ window_minutes: 60 }), primary({ window_minutes: 1440 }), primary({ window_minutes: 1441 }), primary({ window_minutes: 1500 }), primary({ window_minutes: 2880 }), primary({ window_minutes: 20160 }), primary({ window_minutes: 1e-7 }),
  { primary: { used_percent: '5' } }, { primary: { used_percent: -3 } }, { primary: [], secondary: { used_percent: 100.01 } }, { primary: { used_percent: 1 }, secondary: { used_percent: 2 } },
];

const status = (body: string, end = '\x1b\\') => `\x1b]7501;${body}${end}`;
const cutInto = (text: string, size: number) => Array.from({ length: Math.ceil(text.length / size) }, (_, index) => text.slice(index * size, (index + 1) * size));
const blocked = (more: string) => status(`state=blocked:app=codex:${more}`);
const rings = [approvalRing, deniedRing, questionRing, hooksReviewRing, hooksSkippedRing, exitWithoutTurnRing];
const statusChunks: string[][] = [
  ...rings.map((ring) => [ring]), cutInto(approvalRing, 700), cutInto(hooksSkippedRing, 64), [status('state=idle'), status('state=working:app=codex')],
  [blocked('kind=permission'), status('state=working', '\x07')], [blocked('kind=question'), status('state=idle')], [blocked('kind=question'), blocked('kind=permission'), status('state=done')], [blocked('kind=auth'), status('state=error')], [blocked('kind=permission'), status('state=clear')], [blocked('kind=permission:id=other'), status('state=working:id=other')],
  [blocked('kind=permission:id=startup/trust')], [blocked('id=startup/update')], [status('state=something-new')], [status('state=clear')], ['plain \x1b[32moutput\x1b[0m'], [status('state=blo'), 'cked'], ['\x1b]7501;state=blocked:kind=ques', 'tion\x1b\\', status('state=working')],
];
const drawn = (rows: readonly string[]) => `\x1b[?1049h${rows.map((row, index) => `\x1b[${index + 2};3H${row}`).join('')}`;
const expired = 'Your access token could not be refreshed because your refresh token has expired. Please log out and sign in again.';
const MISSING = '00000000-0000-4000-8000-000000000000';
const startupTexts = [
  refusedConfig, resumeMissing171, resumeMissing, resumeUnreadable, ...rings, exitSummary, '', 'PS C:\\repo> codex\r\nGoodbye!\r\nPS C:\\repo> ',
  'PS C:\\repo> codex\r\nError: Error parsing project config file C:\\Users\\dev\\repo\\.codex\\conf\r\nig.toml: TOML parse error at line 1, column 6\r\nPS C:\\repo> ', 'Error: Error parsing project config file ', 'Error loading config.toml: invalid type\r\n',
  `> codex\r\n${expired}\r\n> `, expired.replace('has expired', 'was already used'), expired.replace('has expired', 'was revoked'), 'Your access token could not be refreshed. Please log out and sign in again.', `x ${expired}`, expired.replace('has expired', 'was lost'),
  `ERROR: No saved session found with ID ${MISSING}. Run`, `ERROR: No saved session found with ID ${MISSING}x`, 'ERROR: No saved session found with ID 0123456.', 'ERROR: No saved session found with ID 01234567.', 'Error: thread/read failed: x', ' Error: thread/read failed: x', 'Error: thread/read failed:', `Error: thread/read failed: x\nERROR: No saved session found with ID ${MISSING}.`,
  ...publishedScreens.screens.flatMap(({ lines }) => [lines.join('\r\n'), drawn(lines)]),
  drawn(['› Reply with the single word ok.', 'gpt-6-luna · 100% left']), drawn(['› why does Codex ask "Trust this folder? Codex can read, edit, and run files here"']), drawn(['Codex just got an upgrade. Introducing GPT New.', 'enter/esc confirm · ctrl + c quit']), drawn(['Hooks need review', 'Trust all and continue']),
  `${blocked('id=startup/trust')}${blocked('id=startup/hooks')}${status('state=clear:id=startup/trust')}`, `${blocked('id=startup/trust')}${status('state=clear:id=startup/trust')}`, blocked('id=startup/other'), `${status('state=idle')}${status('id=startup/trust')}`,
  // `codex login status` prints this in a session that works.
  'PS C:\\repo> codex login status\r\nNot logged in\r\nPS C:\\repo> ', drawn(['Not logged in']),
];
const startupScreens: AgentStartupScreen[] = ['trust_prompt', 'hooks_review', 'model_migration'];
const trusts = ['confirmed', 'not_confirmed', 'unread', 'read_failed', 'stale', 'setup_failed', 'no_hooks', null] as StartupScreenFacts['hookTrust'][];

const entry = (model: unknown, more: object = {}) => ({ id: model, model, displayName: `The ${String(model)}`, hidden: false, supportedReasoningEfforts: [{ reasoningEffort: 'low' }, { reasoningEffort: 'high' }], ...more });
const pages: unknown[][] = [
  [modelList], [], [null], [{ items: [] }], [{ data: {} }], [[]], [{ data: [] }], [{ data: [entry('a'), entry('b', { supportedReasoningEfforts: [{ reasoningEffort: 'high' }, { reasoningEffort: 'xhigh' }] })] }], [{ data: [entry('a')], nextCursor: 'more' }, { data: [entry('b'), entry('a', { displayName: 'Other' })] }], [{ data: [entry('a')] }, { data: 5 }],
  [{ data: [entry('shown'), entry('secret', { hidden: true }), entry('odd', { hidden: 'true' })] }], [{ data: [{ model: 'bare' }, { displayName: 'No id' }, 'x', null, [], { id: 'only-id' }, { model: '', id: 'fallback' }, { model: 5, id: 'number' }, { model: '', id: '' }, entry('bare')] }],
  [{ data: [entry('n', { displayName: '  Spaced  ' }), entry('m', { displayName: ' ' }), entry('o', { displayName: 5 }), entry('p', { supportedReasoningEfforts: ['low', '', null, 5, {}, { reasoningEffort: '' }, { reasoningEffort: 6 }, ['x'], 'low', 'max'] }), entry('q', { supportedReasoningEfforts: { low: 1 } })] }], [{ data: [entry('constructor')] }],
];
const catalog: CodexModelCatalog = { models: ['model-a', 'model-b', '-flag', 'a b'], displayNames: {}, effortLevels: ['low', 'medium', 'high', '--x'], effortsByModel: { 'model-a': ['low', 'medium'], 'model-b': ['high'], '-flag': [], 'a b': ['low'] } };
const change = (model?: string | null, effort?: string | null, modelChanged = true, effortChanged = false) => [{ model, effort, modelChanged, effortChanged }, catalog] as [SettingsChangeSpec, CodexModelCatalog];

/** `$CODEX_HOME` of this computer, or of the distro. */
const homes: [PlaceName, string | null][] = [['here', null], ['here', ''], ['here', '  '], ['here', '/x/y/ '], ['here', 'D:\\codex\\'], ['wsl', null], ['wsl', '/opt/codex'], ['wsl', ' '], ['ssh', null], ['ssh', '/opt/codex']];
const configPath = onDisk((name: PlaceName, given: string | null) => {
  const before = process.env.CODEX_HOME;
  const set = (value: string | null | undefined) => { if (typeof value === 'string') process.env.CODEX_HOME = value; else delete process.env.CODEX_HOME; };
  set(name === 'wsl' ? null : given);
  try {
    return config.configTomlPath(placeNamed(name, given === null ? {} : { CODEX_HOME: given }));
  } finally {
    set(before);
  }
});
const compareBoth = (raw: string) => [config.normalizeForCompare(raw), config.normalizeForCompare(raw, true)];

export default {
  'codex-config-header': { call: (line: string) => { const parsed = config.parseHeaderLine(line); return { parsed, written: parsed && config.applyLongPathPrefix(config.stripLongPathPrefix(parsed.innerPath), parsed.hadLongPathPrefix) }; }, inputs: each(headers) },
  'codex-config-compare-win32': { platform: 'win32', call: compareBoth, inputs: each(compared) },
  'codex-config-compare-linux': { platform: 'linux', call: compareBoth, inputs: each(compared) },
  'codex-trust-level': { platform: 'linux', call: config.readTrustLevel, inputs: ['/a', '/b', '/c', '/d', '/e', '/f', '/g', '/G/', '/h/i', '/none'].flatMap((target) => [[trustFile, target, false], [trustFile, target, true]]) as [string[], string, boolean][] },
  'codex-config-path-win32': { files: {}, platform: 'win32', call: configPath, inputs: homes.filter(([, given]) => given !== '/x/y/ ') },
  'codex-config-path-linux': { files: {}, platform: 'linux', call: configPath, inputs: homes.filter(([, given]) => given !== 'D:\\codex\\') },
  'codex-permissions': { call: codexPermissions, inputs: each([true, false]) },
  'codex-rate-limits': { call: parseCodexRateLimits, inputs: limits.map((raw) => [raw, at]) },
  'codex-program-status': {
    now: '2026-01-01T00:00:00.000Z',
    call: (chunks: string[]) => { const parser = new CodexProgramStatusParser(); return { events: chunks.map((chunk) => parser.parseTelemetry(chunk)?.events ?? []), facts: parser.statusFacts() }; },
    inputs: each(statusChunks),
  },
  'codex-records-every-turn': { call: codexRecordsEveryTurn, inputs: each([null, '', '0.171.0', '0.170.9', '0.171.0-alpha.1', '0.180.1', '1.0.0', 'v0.180.0', '0.180', 'codex-cli 0.180.0', '0.180.0 ', '0.180.0+x', '0.180.0-alpha_1', 'unknown']) },
  'codex-startup-failure': {
    call: (text: string) => ({ dialog: codexOpenStartupDialog(text), screen: startup.codexNamesStartupScreen(text), setup: startup.identifyCodexUserSetupFailure(text), missing: startup.codexNamesMissingConversation(text, MISSING), notice: startup.describeCodexStartupFailure(text, 1) }),
    inputs: each(startupTexts),
  },
  'codex-startup-screen-waits': { call: (screen: AgentStartupScreen, hookTrust: StartupScreenFacts['hookTrust']) => startup.codexStartupScreenWaitsOnUser(screen, { hookTrust }), inputs: startupScreens.flatMap((screen) => trusts.map((trust) => [screen, trust])) as [AgentStartupScreen, StartupScreenFacts['hookTrust']][] },
  'codex-model-catalog': { call: modelCatalogOf, inputs: each(pages) },
  'codex-accepts-effort': { call: catalogAcceptsEffort, inputs: [['medium', 'model-a'], ['high', 'model-a'], ['high', ' model-b '], ['high', null], ['high', ''], ['low', 'typed'], ['max', undefined], ['low', 'constructor'], ['low', '-flag'], ['', 'model-a'], [' low', 'model-a']].map((asked) => [catalog, ...asked]) as [CodexModelCatalog, string, string | null | undefined][] },
  'codex-model-command-since': { call: takesModelCommandArguments, inputs: each([null, '', ' ', '0.164.0', '0.163.9', ' 0.164.0 ', '0.164', '1', '1.0', 'v0.170.0', '0.164.0-alpha.1', '0.170.0-alpha.1']) },
  'codex-model-command': {
    call: codexModelCommand,
    inputs: [change('model-a'), change(' model-a ', ' low '), change('model-a', 'high'), change('model-b', 'high'), change('model-c', 'low'), change('-flag'), change('a b', 'low'), change(null, 'low'), change('', 'low'), change('model-a', '--x'), change('model-a', 'low', false, true), change(null, 'high', false, true), change('model-a', 'high', false, true), change('typed', 'high', false, true), change(null, '--x', false, true), change('model-a', null, false, true), change('model-a', 'low', false), change('model-a', 'low', true, true)],
  },
};
