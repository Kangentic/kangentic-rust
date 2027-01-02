import type { ErrorEvent, EventHint } from '@sentry/electron/main';
import {
  SENTRY_STACK_FRAME_LIMIT,
  beforeSendEvent,
  resolveErrorReportingEnabled,
} from '../../../../src/main/analytics/error-reporting';
import {
  CHROMIUM_NETWORK_CODES,
  DEFAULT_CHOKEPOINT_KEY_CAP,
  EXPECTED_FAILURE_NAMES,
  NETWORK_ERRNOS,
  azServerCodeOf,
  causeTagsOf,
  createChokepointReporter,
  fingerprintOf,
  firstFrameOf,
  gitBinaryOf,
  gitCauseOf,
  gitOsReasonOf,
  gitSubcommandOf,
  isDefectOrEnvironmentFailure,
  isEnvironmentFailure,
  isExpectedFailure,
  isNetworkFailure,
  isReported,
  markReported,
  pasteFactsOf,
  processExitTagsOf,
  ranForBucket,
  type ChokepointReportOptions,
} from '../../../../src/main/analytics/handled-report';
import { IPC_HANDLER_KEY_CAP, IPC_HANDLER_REPORT_SOURCE } from '../../../../src/main/analytics/ipc-handler-report';
import { redactEventPaths, redactEventText } from '../../../../src/main/analytics/redact-event-paths';
import {
  MAX_ANALYTICS_PROPERTY_KEY_LENGTH,
  SETTINGS_SNAPSHOT_ALLOWLIST,
  SNAPSHOT_OTHER,
  bucketConcurrentSessions,
  bucketDeviationCount,
  bucketIdleTimeoutMinutes,
  buildSettingsSnapshot,
  snapshotPropKey,
} from '../../../../src/main/analytics/settings-snapshot';
import { SQLITE_BUSY_REPORT_DELAY_MS } from '../../../../src/main/diagnostics/sqlite-busy-holders';
import { projectRoots } from '../../../../src/main/shared/project-roots';
import { UserConfigurationError } from '../../../../src/shared/error-reporting/user-configuration-error';
import { DEFAULT_CONFIG, type AppConfig } from '../../../../src/shared/types';

type Json = Record<string, unknown>;

// ---------------------------------------------------------------- caught errors

/** An error as plain data. Without a name it is a thrown text. */
interface CaughtFacts extends Json {
  name?: string;
  message: string;
  stack?: string;
  isUserConfiguration?: boolean;
  cause?: CaughtFacts;
}

const CLASSES: Record<string, new (message: string) => Error> = { TypeError, RangeError, ReferenceError };

export function caught(facts: CaughtFacts): unknown {
  const { name, message, isUserConfiguration, cause, ...fields } = facts;
  if (name === undefined) return message;
  const made = isUserConfiguration ? new UserConfigurationError(message) : new (CLASSES[name] ?? Error)(message);
  Object.assign(made, fields);
  if (made.name !== name) made.name = name;
  if (cause) (made as { cause?: unknown }).cause = caught(cause);
  return made;
}

/** An error made at one place, unless its fields say another. */
function thrown(name: string, message: string, fields: Json = {}): CaughtFacts {
  return { name, message, stack: `${name}: ${message}\n    at made (src/main/made.ts:1:1)\n    at called (src/main/called.ts:2:2)`, ...fields };
}

export const plain = (fields: Json = {}): CaughtFacts => thrown('Error', 'x', fields);
export const wrapping = (cause: CaughtFacts, fields: Json = {}): CaughtFacts => plain({ ...fields, cause });
const PASTE = {
  reason: 'no-signal', firstWindowTakesData: false, retried: true, pasteModeOff: false,
  settleOutput: true, firstWindowBytes: '1-9', retryWindowBytes: '0',
};
const paste = (code: string, fields: Json = {}): CaughtFacts => thrown('PasteSubmitError', 'paste for Fix Acme billing', { code, ...fields });

const CAUGHT: CaughtFacts[] = [
  plain(),
  { message: 'a thrown text' },
  { message: 'fetch failed' },
  thrown('TypeError', "Cannot read properties of undefined (reading 'id')"),
  thrown('RangeError', 'x'),
  thrown('my error', 'x'),
  // Where it was made.
  plain({ stack: '' }),
  plain({ stack: 'Error: x' }),
  plain({ stack: 'Error: x\nat C:\\Users\\dev\\fix-login\n    at real (a.ts:1:1)' }),
  plain({ stack: 'Error: x\n\n\ufeff at real (a.ts:1:1) \u00a0\r\n    at next' }),
  // What is expected.
  ...[...EXPECTED_FAILURE_NAMES].map((name) => thrown(name, 'x')),
  thrown('UserConfigurationError', 'x', { isUserConfiguration: true }),
  thrown('AgentCliNotFoundError', 'x', { isUserConfiguration: true }),
  wrapping(thrown('RefusalError', 'x', { isUserConfiguration: true })),
  wrapping(wrapping(thrown('RefusalError', 'x', { isUserConfiguration: true }))),
  wrapping(thrown('GhTransientError', 'x')),
  wrapping({ message: 'a thrown text' }),
  thrown('WorktreeSetupScriptError', 'x', { plainExit: true }),
  thrown('WorktreeSetupScriptError', 'x', { plainExit: false }),
  wrapping(thrown('WorktreeSetupScriptError', 'x', { plainExit: true })),
  plain({ plainExit: true }),
  // The network.
  ...[...NETWORK_ERRNOS].map((code) => plain({ code })),
  ...[...CHROMIUM_NETWORK_CODES].map((code) => thrown('Error', `net::${code}`)),
  ...['ERR_UNSAFE_PORT', 'ERR_FAILED', 'ERR_SOMETHING_NEW', 'ERR_TIMED_OUT ', ''].map((code) => thrown('Error', `net::${code}`)),
  thrown('Error', 'could not load: net::ERR_NAME_NOT_RESOLVED'),
  thrown('Error', 'net::ERR_NAME_NOT_RESOLVED', { code: 'EACCES' }),
  thrown('Error', 'net::ERR_NAME_NOT_RESOLVED', { code: 'not a code' }),
  thrown('TypeError', 'net::ERR_NAME_NOT_RESOLVED'),
  wrapping(thrown('Error', 'net::ERR_NAME_NOT_RESOLVED')),
  plain({ code: 'ERR_STREAM_DESTROYED' }),
  plain({ code: 'ERR_STREAM' }),
  thrown('TypeError', 'fetch failed'),
  thrown('Error', 'fetch failed'),
  thrown('TypeError', 'fetch failed', { cause: plain({ code: 'ENOTFOUND' }) }),
  thrown('TypeError', 'fetch failed', { cause: thrown('RangeError', 'bad') }),
  thrown('TypeError', 'fetch failed', { cause: thrown('TypeError', 'fetch failed') }),
  thrown('TypeError', 'fetch failed', { cause: { message: 'a thrown text' } }),
  // The computer.
  ...['EACCES', 'ENOSPC', 'EMFILE', 'E2BIG', 'E1', 'EX', 'EAI_FAIL', 'UNKNOWN', 'SQLITE_BUSY', 'SQLITE_', 'ERR_INVALID_ARG_TYPE', 'enoent'].map((code) => plain({ code, syscall: 'open' })),
  plain({ code: 'Unknown system error -102', errno: -102, syscall: 'open' }),
  wrapping(plain({ code: 'Unknown system error -102', errno: -102 })),
  wrapping(plain({ code: 'ENOSPC' })),
  // Git.
  ...['ref_lock', 'dubious_ownership', 'a'.repeat(40), 'a'.repeat(41), '', 'Fix', "bad object 'acme'", 'a-b'].map((gitCause) => plain({ gitCause })),
  wrapping(plain({ gitCause: 'dubious_ownership' })),
  wrapping(plain({ gitCause: 'missing_object' }), { gitCause: 'not a word' }),
  plain({ gitCause: 'other', osReason: 'filename_too_long' }),
  plain({ gitCause: 'other', osReason: 'Filename too long: acme' }),
  plain({ osReason: 'busy' }),
  wrapping(plain({ gitCause: 'other', osReason: 'busy' })),
  wrapping(plain({ gitCause: 'other', osReason: 'busy' }), { osReason: 'io_error' }),
  wrapping(plain({ gitCause: 'other', osReason: 'busy' }), { gitCause: 'first' }),
  ...['status', 'merge-base', '-x', 'x', `x${'-'.repeat(30)}`, `x${'-'.repeat(31)}`, 'status acme', ''].map((gitSubcommand) => plain({ gitSubcommand })),
  wrapping(plain({ gitSubcommand: 'diff' })),
  ...['exe', 'script_shim', 'other', 'missing', 'C:\\Users\\dev\\git.cmd', ''].map((gitBinary) => plain({ gitBinary })),
  wrapping(plain({ gitBinary: 'exe' }), { gitBinary: 'missing' }),
  // Azure DevOps.
  ...['TF51005', 'VS403691', 'TF1234', 'TF1234567', 'none', 'TF51005: Acme', 'AB12345', '51005', 'TF5100\u0665'].map((azServerCode) => plain({ azServerCode })),
  wrapping(plain({ azServerCode: 'TF51005' })),
  // How a program ended.
  plain({ exitCode: 128, timedOut: false }),
  plain({ signal: 'SIGKILL', timedOut: true }),
  plain({ code: 2, killed: false }),
  plain({ code: 25 }),
  plain({ code: 'ENOENT', killed: false }),
  plain({ exitCode: 3, code: 2, killed: true }),
  plain({ exitCode: 1.5, code: 2, killed: true }),
  plain({ exitCode: -1 }),
  plain({ exitCode: 0xE0434352 }),
  plain({ exitCode: 2 ** 53 }),
  ...['SIGX', 'SIGXX', 'SIGUSR1', 'SIGABCDEFGHIJ', 'SIGABCDEFGHIJK', 'SIGterm', 'TERM'].map((signal) => plain({ signal })),
  wrapping(plain({ exitCode: 1, signal: 'SIGTERM', timedOut: true })),
  wrapping(plain({ exitCode: 1, signal: 'SIGTERM', timedOut: true }), { timedOut: false, exitCode: 2 }),
  // A paste.
  ...['aborted', 'timeout', 'no-submission-evidence', 'held', 'Fix Acme billing'].map((code) => paste(code, { facts: PASTE })),
  paste('held'),
  paste('held', { facts: {} }),
  paste('timeout', { facts: { ...PASTE, reason: 'paste-mode-off', firstWindowBytes: '10-49', retryWindowBytes: '50+' } }),
  paste('timeout', { facts: { ...PASTE, reason: 'Fix Acme billing', firstWindowBytes: '7' } }),
  wrapping(paste('held', { facts: PASTE })),
  paste('Fix Acme billing', { facts: PASTE, cause: paste('held') }),
  plain({ code: 'timeout', facts: PASTE }),
];

// ---------------------------------------------------------------- one report for each failure

/** An error by its number, and what goes with it. An error with a number seen before is the same object. */
type ReportStep = [number, ChokepointReportOptions];

function runReporter(errors: CaughtFacts[], cap: number | null, steps: ReportStep[]): unknown {
  const objects = errors.map(caught);
  const reporter = createChokepointReporter('ipc', cap === null ? {} : { cap });
  return steps.map(([index, options]) => {
    if (index === -1) return reporter.reset() ?? null;
    if (options.fingerprint?.[0] === 'mark') return markReported(objects[index]) ?? null;
    return [reporter.report(objects[index], options), isReported(objects[index])];
  });
}

const channel = (name: string, more: ChokepointReportOptions = {}): ChokepointReportOptions => ({ tags: { channel: name }, ...more });
const at = (place: string): Json => ({ stack: `Error: x\n    at ${place}` });
const MARK: ChokepointReportOptions = { fingerprint: ['mark'] };

// ---------------------------------------------------------------- the user's folders

const WINDOWS_HOME = 'C:\\Users\\dev';
const POSIX_HOME = '/home/dev';
const ROOT = 'D:\\work\\client-app';

type RedactInput = [string, string, boolean, string[]];

const REDACTED: RedactInput[] = [
  ['at D:\\work\\client-app\\.kangentic\\sessions\\abc: ENOSPC and file:///D:/work/client-app/.kangentic/x and D:/work/client-app', WINDOWS_HOME, false, [ROOT]],
  ['d:\\WORK\\Client-App\\x D:/Work/CLIENT-APP/y', WINDOWS_HOME, true, [ROOT]],
  ['d:\\WORK\\Client-App\\x D:/Work/CLIENT-APP/y', WINDOWS_HOME, false, [ROOT]],
  ['/mnt/data/client-app/.kangentic/worktrees/12 and /mnt/data/client-app', POSIX_HOME, false, ['/mnt/data/client-app']],
  ['failed in C:\\Users\\dev\\projects\\client-app\\.kangentic and C:\\Users\\dev\\other', WINDOWS_HOME, true, ['C:\\Users\\dev\\projects\\client-app']],
  ['at ~\\Projects\\Client-App\\x.js and ~/projects/client-app-old/y.js', WINDOWS_HOME, true, ['C:\\Users\\dev\\projects\\client-app']],
  ['at ~\\Projects\\Client-App\\x.js', WINDOWS_HOME, false, ['c:\\users\\dev\\projects\\client-app']],
  ['D:\\work\\client-app\\.kangentic\\worktrees\\7\\x', WINDOWS_HOME, true, [ROOT, 'D:\\work\\client-app\\.kangentic\\worktrees\\7']],
  ['D:\\work\\client-app-old\\x and D:\\work\\client-app\\y', WINDOWS_HOME, true, [ROOT]],
  ['C:\\Users\\dev\\x and C:\\Users\\shared\\y', WINDOWS_HOME, true, ['C:\\Users', 'C:\\Users\\dev', 'c:\\users']],
  ['C:\\Users\\dev\\x and C:\\Users\\shared\\y', WINDOWS_HOME, false, ['c:\\users']],
  ['D:\\anything\\x and /var/log/y', WINDOWS_HOME, true, ['D:\\', '/', '']],
  ['/client-app/x and /client-app-old/y and /var/log/z', POSIX_HOME, false, ['/', '/client-app']],
  ['/a/x /b/x', '', false, ['/a', '/b/']],
  ['~/x and /home/dev/y', '/', false, ['/home/dev']],
  // The longest first, by UTF-16 units, and the first of two as long.
  ['/r/\u{1f600}\u{1f600}/abc/x', POSIX_HOME, false, ['/r/\u{1f600}\u{1f600}', '/r/\u{1f600}\u{1f600}/abc']],
  ['D:\\work\\client-app\\x and C:\\Users\\dev\\y', WINDOWS_HOME, true, [ROOT, ROOT]],
  // Names the app makes from a task's title.
  ['D:\\x\\.kangentic\\worktrees\\fix-the-login-1a2b\\src and /srv/.kangentic/worktrees/rename-9f8e', WINDOWS_HOME, false, []],
  ['~/app/.kangentic/worktrees/ship-it-0a1b: not a git repository', WINDOWS_HOME, false, []],
  ['file%3A%2F%2F%2FD%3A%2Fx%2F.kangentic%2Fworktrees%2Fmy%20task%20title-1a2b%2Findex.html', POSIX_HOME, false, []],
  ['x%5c.kangentic%5Cworktrees%5cmy%2eTask%2dx%5Fy%5cz %2F.kangentic%2fworktrees%2f%2G', POSIX_HOME, false, []],
  ['C:\\x\\.kangentic\\removed-worktrees\\fix-login-1a2b-1700000000-ab12\\file', POSIX_HOME, false, []],
  ['/x/.kangentic/set-aside/worktrees/client-1a2b/x /x/.kangentic/set-aside/a1/b', POSIX_HOME, false, []],
  ['/x/.KANGENTIC/Set-Aside/TASKS/client /x/.\u212aangentic/worktrees/a /x/.kangentic/workt\u017fees/a', POSIX_HOME, false, []],
  ['open C:\\Users\\dev\\.claude\\projects\\C--Users-dev-Documents-client-app\\abc.jsonl', WINDOWS_HOME, true, []],
  ['/x/.kangentic/worktrees/soci\u00e9t\u00e9\u{1f600}\u0085a\u00a0b /x/.kangentic//worktrees//a(b)c[d]e', POSIX_HOME, false, []],
  ['/x/.kangentic/worktrees/a"b /x/.kangentic/worktrees/a;b /x/.kangentic/worktrees/', POSIX_HOME, false, []],
  ['D:\\repo\\.kangentic\\worktrees\\slug-1a2b\\src and D:\\other\\.kangentic\\worktrees\\x-1', WINDOWS_HOME, false, ['D:\\repo\\.kangentic\\worktrees\\slug-1a2b']],
  ['', POSIX_HOME, false, [ROOT]],
];

function nested(depth: number): Json {
  let holder: Json = { text: 'C:\\Users\\dev\\x', list: ['C:\\Users\\dev\\x'] };
  for (let level = 1; level < depth; level += 1) holder = { child: holder };
  return { extra: holder };
}

// ---------------------------------------------------------------- a report on its way out

type Attachment = { attachmentType?: string; filename: string; data: string };

function beforeSend(event: Json, attachments: Attachment[] | null): unknown {
  process.env.HOME = POSIX_HOME;
  process.env.USERPROFILE = WINDOWS_HOME;
  projectRoots.clear();
  projectRoots.add(ROOT);
  const hint = attachments === null ? {} : { attachments: structuredClone(attachments) };
  const sent = beforeSendEvent(structuredClone(event) as unknown as ErrorEvent, hint as unknown as EventHint);
  return { sent, attachments: ((hint as { attachments?: Attachment[] }).attachments ?? []).map((attachment) => attachment.filename) };
}

const frames = (count: number): Json => ({ stacktrace: { frames: Array.from({ length: count }, (_unused, index) => ({ function: `f${index}` })) } });
const exceptions = (...values: Json[]): Json => ({ exception: { values } });
const TEXT_DUMP: Attachment = { attachmentType: 'event.minidump', filename: 'crash.dmp', data: 'MDMP' };
const SCREENSHOT: Attachment = { attachmentType: 'event.screenshot', filename: 'screenshot.png', data: 'x' };
const NO_TYPE: Attachment = { filename: 'view.json', data: 'x' };

const EVENTS: [Json, Attachment[] | null][] = [
  [{ message: 'uncaught' }, null],
  [{ message: 'Handled ipc_handler failure: TypeError', tags: { source: 'ipc_handler' }, level: 'error' }, null],
  [{ message: 'x', tags: { source: 'browser_driver', since_wake: 'under_30s', cpu_speed_limit: '<50' } }, []],
  [exceptions(frames(50)), null],
  [{ ...exceptions(frames(49)), tags: { a: 'b' } }, null],
  [{ ...exceptions(frames(3), {}, frames(50)), tags: { source: 'pty', stack_truncated: 'false', z: 'z' } }, null],
  [{ exception: {} }, null],
  [{ exception: { values: [] } }, [NO_TYPE, SCREENSHOT]],
  [{ level: 'fatal', message: "'GPU' process exited with 'launch-failed'" }, null],
  [{ message: `failed in ${WINDOWS_HOME}\\x and ${ROOT}\\y`, tags: { source: `${ROOT}\\.kangentic\\worktrees\\acme` }, breadcrumbs: [{ data: { cwd: WINDOWS_HOME } }] }, null],
  [{ level: 'fatal', platform: 'native', release: 'Kangentic@0.39.0' }, [TEXT_DUMP, SCREENSHOT]],
  [{ level: 'fatal', tags: { 'event.environment': 'native', 'event.process': 'unknown' }, contexts: { electron: { 'crashpad.process_type': 'renderer' } } }, null],
  [{
    level: 'fatal',
    tags: { 'event.process': 'browser-guest', 'exit.reason': 'oom' },
    exception: { values: [frames(50)] },
    contexts: { electron: { crashed_url: 'https://intranet.example/x', details: { reason: 'oom' }, 'crashpad.process_type': 'renderer' } },
  }, [NO_TYPE, TEXT_DUMP, SCREENSHOT, TEXT_DUMP]],
  [{ level: 'fatal', tags: { 'event.process': 'artifact-viewer', 'exit.reason': 'crashed' } }, null],
];

// ---------------------------------------------------------------- the settings

const BRIDGE_URL = 'wss://leak.example.internal:8443/token';

/** Only the settings a case is about. The original reads a missing part of the config as unset. */
function settingsInputs(): Json[] {
  const inputs: Json[] = [
    DEFAULT_CONFIG as unknown as Json,
    {},
    {
      animationsEnabled: false,
      autoUpdate: false,
      windowLightDismiss: 'all',
      agent: { maxConcurrentSessionsEnabled: false, maxConcurrentSessions: 2, autoResumeSessionsOnRestart: false, idleTimeoutEnabled: false, idleTimeoutMinutes: 45, cliPaths: { claude: 'C:\\x' } },
      knowledgeGraph: { indexingEnabled: false, enabled: true, localModel: 'bge-small', acceleration: 'cpu' },
      browserAutomation: { enabled: false, allowEval: true, restrictNavigationToLocalhost: true, allowInteraction: false },
      mobileBridge: { enabled: true, relayMode: 'custom', relayUrl: BRIDGE_URL },
      dictation: { language: 'de' },
    },
    { agent: { maxConcurrentSessions: 6 } },
    { agent: { idleTimeoutMinutes: 0 } },
    { agent: 'text', knowledgeGraph: null, mobileBridge: [], windowLightDismiss: null },
    ...[
      { relayUrl: BRIDGE_URL }, { relayUrl: '' }, { relayUrl: 5 }, { relayUrl: [''] }, { relayUrl: [] }, { relayMode: 'local' }, { relayMode: 'local', relayUrl: BRIDGE_URL },
      { relayMode: '', relayUrl: BRIDGE_URL }, { relayMode: null }, { relayMode: 0, relayUrl: BRIDGE_URL }, { relayMode: 'hosted', relayUrl: BRIDGE_URL },
      { relayMode: 5 }, { relayMode: true },
    ].map((mobileBridge) => ({ mobileBridge })),
    ...['en', 'pt-BR', 'zh-Hant-TW', 'e', 'engl', 'EN', 'en-', 'en-123456789', 'en-12345678-12345', 'en-12345678-123456', 'en\n', 'd\u00e9', ''].map((language) => ({ dictation: { language } })),
  ];
  for (const { id } of SETTINGS_SNAPSHOT_ALLOWLIST) {
    for (const junk of [BRIDGE_URL, 'C:\\Users\\dev\\secret', { nested: BRIDGE_URL }, 7.5, true, null]) {
      inputs.push(id.split('.').reduceRight<unknown>((value, name) => ({ [name]: value }), junk) as Json);
    }
  }
  return inputs;
}

export default {
  'error-report-constants': {
    call: () => ({
      frames: SENTRY_STACK_FRAME_LIMIT,
      sqliteDelay: SQLITE_BUSY_REPORT_DELAY_MS,
      caps: [DEFAULT_CHOKEPOINT_KEY_CAP, IPC_HANDLER_KEY_CAP],
      source: IPC_HANDLER_REPORT_SOURCE,
      expected: [...EXPECTED_FAILURE_NAMES],
      errnos: [...NETWORK_ERRNOS],
      chromium: [...CHROMIUM_NETWORK_CODES],
    }),
    inputs: [[]],
  },
  'resolve-error-reporting-enabled': {
    call: resolveErrorReportingEnabled,
    inputs: [undefined, '0', 'false', '1', 'true', '', 'FALSE'].flatMap((telemetry) =>
      [undefined, '0', 'false', '1', 'true', '', 'TRUE'].flatMap((reporting) => [true, false].map((packaged) => [telemetry ?? null, reporting ?? null, packaged]))),
  },
  'caught-error-facts': {
    call: (facts: CaughtFacts) => {
      const error = caught(facts);
      return {
        expected: isExpectedFailure(error),
        network: isNetworkFailure(error),
        environment: isEnvironmentFailure(error),
        defect: isDefectOrEnvironmentFailure(error),
        words: [gitCauseOf(error), gitOsReasonOf(error), gitSubcommandOf(error), gitBinaryOf(error), azServerCodeOf(error)].map((word) => word ?? null),
        exit: processExitTagsOf(error),
        cause: causeTagsOf(error),
        paste: pasteFactsOf(error),
        fingerprints: [fingerprintOf(error) ?? null, fingerprintOf(error, 'warning') ?? null],
        frame: firstFrameOf(error),
      };
    },
    inputs: CAUGHT.map((facts) => [facts]),
  },
  'chokepoint-reporter': {
    call: runReporter,
    inputs: [
      [[plain(), plain(), wrapping(plain())], null, [[0, channel('a')], [0, channel('a')], [1, channel('a')], [1, channel('b')], [2, channel('a')], [-1, {}], [2, channel('a')]]],
      [[plain(), plain(at('one')), plain(at('two')), plain({ stack: 'none' })], null, [[0, {}], [1, {}], [2, {}], [3, {}]]],
      [[plain(), plain(at('one')), plain(at('two')), plain()], 2, [[0, {}], [1, {}], [2, {}], [2, {}], [3, {}]]],
      [[plain(), plain(at('one'))], 0, [[0, {}], [1, {}]]],
      [[plain(), wrapping(plain())], null, [[0, MARK], [0, {}], [1, {}]]],
      [[{ message: 'text' }, { message: 'other text' }], null, [[0, MARK], [0, {}], [0, {}], [1, {}]]],
      [[thrown('AbortError', 'x'), plain({ code: 'ECONNRESET' })], null, [[0, {}], [1, {}]]],
      [Array.from({ length: 4 }, () => plain()), null, [
        [0, { tags: { a: '1' }, detailTags: { d: '1' }, correlationTags: { c: '1' }, level: 'warning' }],
        [1, { tags: { a: '1' }, detailTags: { d: '2' }, correlationTags: { c: '2' }, contexts: { x: { y: 1 } } }],
        [2, { tags: { a: '1', b: '2' } }],
        [3, { tags: { b: '2', a: '1' } }],
      ]],
      [
        [...['status', 'diff', 'status'].map((gitSubcommand) => plain({ gitCause: 'other', gitSubcommand })), ...['busy', 'io_error'].map((osReason) => plain({ gitCause: 'locked', osReason }))],
        null, [0, 1, 2, 3, 4].map((index): ReportStep => [index, {}]),
      ],
      [
        [...['exe', 'script_shim', 'exe'].map((gitBinary) => plain({ gitBinary })), ...['TF51005', 'none', 'TF51005'].map((azServerCode) => plain({ azServerCode }))],
        null, [0, 1, 2, 3, 4, 5].map((index): ReportStep => [index, {}]),
      ],
      [
        [paste('no-submission-evidence', { facts: PASTE }), paste('no-submission-evidence', { facts: { ...PASTE, reason: 'paste-mode-off' } }), paste('held'), paste('no-submission-evidence', { facts: { ...PASTE, retried: false } })],
        null, [0, 1, 2, 3].map((index): ReportStep => [index, {}]),
      ],
      [['ENOENT', 'EACCES', 'ENOENT', 'not a code'].map((code) => plain({ code })), null, [0, 1, 2, 3].map((index): ReportStep => [index, {}])],
      [Array.from({ length: 27 }, (_unused, index) => plain(at(`place${index}`))), null, Array.from({ length: 27 }, (_unused, index): ReportStep => [index, {}])],
    ] as [CaughtFacts[], number | null, ReportStep[]][],
  },
  'ran-for-bucket': { call: ranForBucket, inputs: [[-5], [0], [999], [1000], [4999], [5000], [29999], [30000], [9e9]] },
  'redact-event-text': { call: redactEventText, inputs: REDACTED },
  'redact-event-paths': {
    call: (event: Json, home: string, caseInsensitive: boolean, roots: string[]) =>
      redactEventPaths(structuredClone(event) as unknown as ErrorEvent, home, caseInsensitive, roots),
    inputs: [
      [{
        message: 'failed in C:\\Users\\dev\\proj', level: 'error',
        extra: { 'C:\\Users\\dev': 'C:/Users/dev/extra', deep: ['C:\\Users\\dev\\a', 3, null, true, ['C:\\Users\\dev']] },
        contexts: { electron: { 'crashpad.gpu-url-chunk': 'file:///C:/Users/dev/AppData/index.html' } },
      }, WINDOWS_HOME, true, [ROOT]],
      ...[10, 22, 23, 24, 25, 40].map((depth) => [nested(depth), WINDOWS_HOME, true, []]),
      [{}, WINDOWS_HOME, true, []],
    ],
  },
  'before-send-event': {
    call: beforeSend,
    now: '2026-01-01T23:30:00.000Z',
    platform: 'win32',
    inputs: EVENTS,
  },
  'settings-snapshot-allowlist': {
    call: () => ({
      other: SNAPSHOT_OTHER,
      longest: MAX_ANALYTICS_PROPERTY_KEY_LENGTH,
      entries: SETTINGS_SNAPSHOT_ALLOWLIST.map((entry) => [entry.id, snapshotPropKey(entry), entry.kind, entry.defaultValue, entry.kind === 'enum' ? entry.values : null]),
    }),
    inputs: [[]],
  },
  'settings-snapshot-buckets': {
    call: (value: number) => [bucketConcurrentSessions(value), bucketIdleTimeoutMinutes(value), bucketDeviationCount(value)],
    inputs: [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 12, 13, 15, 16, 17, 29, 30, 31, 60, 61, 64].map((value) => [value]),
  },
  'build-settings-snapshot': {
    call: (config: Json) => buildSettingsSnapshot(config as unknown as AppConfig),
    inputs: settingsInputs().map((config) => [config]),
  },
};
