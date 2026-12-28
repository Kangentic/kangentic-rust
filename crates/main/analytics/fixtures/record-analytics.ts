import { mock } from 'node:test';
import {
  HEARTBEAT_INTERVAL_MS,
  MAX_ANALYTICS_STRING_LENGTH,
  initAnalytics,
  sanitizeErrorMessage,
  setAnalyticsClientId,
  shouldEmitHeartbeat,
  umamiClient,
} from '../../../../src/main/analytics/analytics';
import { CLIENT_ID_LENGTH, deriveClientId } from '../../../../src/main/analytics/client-id';
import { WINDOW_RELOAD_ARM_MS, createCrashNoticeHolder, crashNoticeFromSentEvent } from '../../../../src/main/analytics/crash-notice';
import { lastAppBlurAt, noteAppBlur, noteAppFocus, resetFocusClockForTests } from '../../../../src/main/analytics/focus-clock';
import { linuxMachineIdSource, parseMacPlatformUuid, parseWindowsMachineGuid } from '../../../../src/main/analytics/machine-id';
import { buildOperatingSystemProps, macProductVersion, parseOsRelease } from '../../../../src/main/analytics/os-props';
import {
  markArtifactViewerWebContents,
  markBrowserGuestWebContents,
  rendererNameForReporting,
  resetRendererClassificationForTests,
} from '../../../../src/main/analytics/renderer-classification';
import { moduleBasename, reportableModuleName } from '../../../../src/main/analytics/reportable-module-name';
import {
  appUnfocusedSince,
  noteAppNapProcessFailure,
  registerThermalStateSource,
  runStateTags,
  setAppNapActivitySource,
  setRunStateSource,
  setThermalStateSource,
} from '../../../../src/main/analytics/run-state-tags';
import {
  RUN_UPTIME_CHECKPOINT_INTERVAL_MS,
  bucketUptimeSeconds,
  checkpointRunUptime,
  currentRunUptimeBucket,
  initRunUptimeTracking,
  peekPreviousRun,
  previousRunLastAliveAt,
  previousRunLaunchProps,
  previousRunLogLine,
  recordRunExit,
  resetRunUptimeForTests,
} from '../../../../src/main/analytics/run-uptime';
import {
  UMAMI_DEFAULT_URL,
  UMAMI_DESKTOP_HOSTNAME,
  UMAMI_DESKTOP_WEBSITE_ID,
  UMAMI_QUEUE_LIMIT,
  UmamiClient,
  buildUmamiPayload,
  buildUmamiUserAgent,
  hourKey,
  needsPageView,
  resolveUmamiUrl,
} from '../../../../src/main/analytics/umami';
import {
  ANALYTICS_FEATURES,
  ONBOARDING_MILESTONES,
  bucketTaskCount,
  claimArtifactDomainReport,
  firstRunAfterUpdate,
  initUsageAnalytics,
  isKnownAnalyticsFeature,
  resetUsageAnalyticsForTests,
  trackFeatureUsed,
  trackMilestone,
  trackUpdateOutcome,
  waitForUsageFlagWritesForTests,
} from '../../../../src/main/analytics/usage';
import { noteCpuSpeedLimit, resetCpuSpeedLimitForTests } from '../../../../src/main/browser/cpu-speed-limit';
import { noteWake, resetWakeClockForTests } from '../../../../src/main/browser/wake-clock';
import { noteQuitBy, resetQuitBy } from '../../../../src/main/quit-cause';

/** A step of a state machine: its name, then its arguments. */
type Step = [string, ...unknown[]];

const START = Date.parse('2026-01-01T23:30:00.000Z');
const FLAGS = '/data/analytics-usage.json';
const RUN = '/data/analytics-run.json';
/** Makes the folder exist, since the files in memory have no empty folders. */
const folder = { '/data/other.txt': '' };

/** What a throw reads as here: the port's sources answer with an error of their own. */
const THROWS = 'throws';
const orThrow = <Value>(value: Value | typeof THROWS): Value => {
  if (value === THROWS) throw new Error('Object has been destroyed');
  return value as Value;
};

let trackedEvents: unknown[] = [];
let analyticsStarted = false;
/** Turns the tracking on once in this process, and keeps what it would track. */
function startAnalytics(clientId?: string): void {
  trackedEvents = [];
  if (analyticsStarted) return;
  analyticsStarted = true;
  if (clientId !== undefined) setAnalyticsClientId(clientId);
  process.env.KANGENTIC_TELEMETRY = '1';
  initAnalytics();
  umamiClient!.track = (name, props) => { trackedEvents.push(props === undefined ? [name] : [name, props]); };
}

async function runUsage(clientId: string | null, steps: Step[]): Promise<unknown> {
  startAnalytics(clientId ?? undefined);
  resetUsageAnalyticsForTests();
  const answers: unknown[] = [];
  for (const [what, first, second] of steps) {
    if (what === 'init') initUsageAnalytics(FLAGS);
    if (what === 'feature') trackFeatureUsed(first as (typeof ANALYTICS_FEATURES)[number]);
    if (what === 'milestone') trackMilestone(first as (typeof ONBOARDING_MILESTONES)[number]);
    if (what === 'update') trackUpdateOutcome(first as string, { globalDbExistedAtLaunch: second as boolean });
    if (what === 'domain') answers.push(claimArtifactDomainReport(first as string));
    if (what === 'domains') for (let index = 0; index < (first as number); index += 1) claimArtifactDomainReport(`d${index}.example`);
    if (what === 'first-run') answers.push(firstRunAfterUpdate());
    if (what === 'wait') mock.timers.tick(first as number);
    await waitForUsageFlagWritesForTests();
  }
  return { events: trackedEvents, answers };
}

function runUptime(steps: Step[]): unknown {
  resetRunUptimeForTests();
  resetQuitBy();
  return steps.map(([what, first, second]) => {
    if (what === 'init') return initRunUptimeTracking((second as string | undefined) ?? RUN, START + (first as number)) ?? null;
    if (what === 'checkpoint') return checkpointRunUptime(START + (first as number)) ?? null;
    if (what === 'exit') return recordRunExit(second as 'clean' | 'failsafe', START + (first as number)) ?? null;
    if (what === 'quit-by') return noteQuitBy(first as 'update' | 'os') ?? null;
    if (what === 'restart') { resetRunUptimeForTests(); return null; }
    if (what === 'peek') return peekPreviousRun(RUN);
    if (what === 'bucket') return currentRunUptimeBucket(START + (first as number));
    return { props: previousRunLaunchProps(), lastAliveAt: previousRunLastAliveAt(), line: previousRunLogLine() };
  });
}

interface WindowReading { destroyed: boolean; minimized: boolean; visible: boolean }

function runState(steps: Step[]): unknown {
  resetWakeClockForTests();
  resetCpuSpeedLimitForTests();
  resetRunUptimeForTests();
  resetFocusClockForTests();
  setRunStateSource(null);
  setAppNapActivitySource(null);
  setThermalStateSource(null);
  const answers: unknown[] = [];
  for (const [what, first, second] of steps) {
    if (what === 'wake') noteWake(START + (first as number));
    if (what === 'cpu') noteCpuSpeedLimit(first);
    if (what === 'started') initRunUptimeTracking(RUN, START + (first as number));
    if (what === 'blur') noteAppBlur(START + (first as number));
    if (what === 'focus') noteAppFocus(START + (first as number));
    if (what === 'source') {
      setRunStateSource({
        mainWindow: () => {
          const reading = orThrow(first as WindowReading | null | typeof THROWS);
          return reading && { isDestroyed: () => reading.destroyed, isMinimized: () => reading.minimized, isVisible: () => reading.visible };
        },
        appFocused: () => orThrow(second as boolean | typeof THROWS),
      });
    }
    if (what === 'no-source') setRunStateSource(null);
    if (what === 'nap') setAppNapActivitySource(() => orThrow(first as 'held' | 'none' | 'failed'));
    if (what === 'no-nap') setAppNapActivitySource(null);
    if (what === 'nap-failed') noteAppNapProcessFailure();
    if (what === 'thermal') registerThermalStateSource({ getCurrentThermalState: () => orThrow(first as string) }, second as NodeJS.Platform);
    if (what === 'tags') answers.push(runStateTags(START));
    if (what === 'unfocused-since') answers.push(appUnfocusedSince(START + (first as number)));
    if (what === 'last-blur') answers.push(lastAppBlurAt());
  }
  return answers;
}

const visible: WindowReading = { destroyed: false, minimized: false, visible: true };
const minute = 60_000;
const tagsWith = (...steps: Step[]): [Step[]] => [[...steps, ['tags'], ['unfocused-since', -3 * minute], ['last-blur']]];

function runRenderers(marks: Step[], id: number | typeof THROWS, type: string): unknown {
  resetRendererClassificationForTests();
  for (const [what, marked] of marks) {
    if (what === 'guest') markBrowserGuestWebContents(marked as number);
    else markArtifactViewerWebContents(marked as number);
  }
  return rendererNameForReporting({ get id() { return orThrow(id); }, getType: () => orThrow(type) as 'webview' });
}

function runHolder(steps: Step[]): unknown {
  let now = START;
  let waiting = 0;
  const holder = createCrashNoticeHolder(() => now);
  holder.setOnWaiting(() => { waiting += 1; });
  return steps.map(([what, first, second]) => {
    if (what === 'arm') holder.armWindowReload();
    if (what === 'wait') now += first as number;
    if (what === 'sent') holder.onSentEvent(first as object, second as object);
    return { waiting, taken: what === 'take' ? holder.take() : null };
  });
}

const nativeCrash = (context: Record<string, unknown>, rest: Record<string, unknown> = {}) => ({ level: 'fatal', contexts: { native_crash: context }, ...rest });
const appCrash = nativeCrash({ crash_time: '2026-01-01T10:00:00.000Z', found_at_startup: true, previous_run_exit: 'abrupt' });
const windowCrash = nativeCrash({ crash_time: '2026-01-01T10:00:00.000Z', found_at_startup: false }, { tags: { 'event.process': 'renderer' } });
const accepted = { statusCode: 200 };

function runUmami(queueLimit: number | null, steps: Step[]): unknown {
  let now = START;
  const sent: unknown[] = [];
  const client = new UmamiClient({ send: (body) => sent.push(body), now: () => new Date(now), ...(queueLimit === null ? {} : { queueLimit }) });
  for (const [what, first, second] of steps) {
    if (what === 'track') client.track(first as string, second as Record<string, string>);
    if (what === 'track-many') for (let index = 0; index < (first as number); index += 1) client.track(`event_${index}`);
    if (what === 'start') client.start({ clientId: first as string, version: '0.74.0', language: 'en-US' });
    if (what === 'wait') now += first as number;
  }
  return sent;
}

const context = { clientId: 'abc', version: '0.74.0', language: 'de' };

const modulePaths = [
  '/usr/bin/ssh-agent', '/System/Library/CoreServices/Finder.app/Contents/MacOS/Finder', '/opt/homebrew/bin/ffprobe', '/usr/local/bin/ffprobe',
  '/Library/Frameworks/Python.framework/Versions/3.12/bin/python3.12', '/Applications/Visual Studio Code.app/Contents/MacOS/Electron', '/bin/sh', '/sbin/launchd',
  '/nix/store/abc123-ripgrep-14.1.0/bin/rg', '/snap/node/current/bin/node', 'C:\\Windows\\System32\\conhost.exe', 'D:\\Program Files\\Git\\bin\\git.exe',
  'c:\\program files (x86)\\App\\app.exe', '/Users/dev/.cargo/bin/ripgrep', '/Users/dev/.rustup/toolchains/stable/bin/rustc', '/Users/dev/go/bin/gopls',
  '/Users/dev/.local/bin/ruff', '/home/dev/.local/share/mise/installs/node/bin/node', '/Users/dev/.bun/bin/bun', '/Users/dev/.deno/bin/deno', '/Users/dev/.volta/bin/node',
  '/Users/dev/.nvm/versions/node/v22.0.0/bin/node', '/home/dev/.fnm/node', '/home/dev/.asdf/shims/node', '/Users/dev/.pyenv/versions/3.13.0/bin/python3.13',
  '/home/dev/.rbenv/shims/ruby', '/home/dev/.sdkman/candidates/java', '/home/dev/.npm/_npx/tool', '/home/dev/.dotnet/dotnet', '/home/dev/.nix-profile/bin/rg',
  '/Users/dev/Library/pnpm/pnpm', '/Users/dev/.cache/puppeteer/chrome/chrome', '/home/dev/.cache/ms-playwright/chromium/chrome',
  '/Users/dev/Library/Caches/ms-playwright/chromium-1100/Chromium', '/Users/dev/Applications/Some Tool.app/Contents/MacOS/Some Tool',
  'C:\\Users\\dev\\AppData\\Local\\Programs\\Microsoft VS Code\\Code.exe', '/root/.local/bin/ruff', '/var/root/.cargo/bin/ripgrep',
  '/Users/dev/other-project/node_modules/electron/dist/Electron', '\\\\?\\C:\\Program Files\\Git\\usr\\bin\\ssh.exe', '//?/C:/Windows/x.exe', '/Users/dev/.CARGO/bin/RipGrep',
  '/Users/dev/work/acme/target/debug/deps/acme_search-0123', '/private/var/folders/xy/abc/T/go-build123/acme.test', '/tmp/acme-scratch', '/Volumes/Work/acme',
  '/Users/dev/acme', 'C:\\Users\\dev\\source\\Acme.Tests.exe', '/Users/dev/work/acme/.venv/bin/python3', '/var/root/project/app', '/usrlocal/bin/acme', '/optional/acme',
  '/Users/dev/projects/.cargo-like/bin/acme', '/Users/dev/work/acme/.cargo/bin/acme', '/Users/dev/work/acme/go/bin/acme', 'acme/bin/acme', '/usr/bin/', '', 'ssh',
  '/usr/bin/Ünïcode😀', '/USERS/İstanbul/.cargo/bin/x', 'C:Windows\\x.exe', '\\Windows\\x.exe', '/Users//.cargo/bin/x', '/home/a/b\\.cargo\\bin\\x',
];

const osReleases = [
  'PRETTY_NAME="Ubuntu 24.04.1 LTS"\nNAME="Ubuntu"\nVERSION_ID="24.04"\nVERSION="24.04.1 LTS"\n',
  'PRETTY_NAME="Ubuntu 24.04.1 LTS"\r\nNAME="Ubuntu"\r\nVERSION_ID="24.04"\r\n',
  'NAME="Arch Linux"\nID=arch\nBUILD_ID=rolling\n', '', 'NAME=\nVERSION_ID="1"\n', "NAME='Alpine Linux'\n", 'NAME="Mismatched\'\n', 'NAME="a"b"\n', 'NAME="\n',
  'NAME=""\nVERSION_ID=\'\'', 'NAME=" padded "\n', ' NAME=indented\nXNAME=x', 'NAME=first\nNAME=second', 'NAME=a\u2028VERSION_ID=9', 'NAME=a\rVERSION_ID=9', 'NAME=\uFEFFé😀\u0085\n',
  'NAME="a\u2028b"',
];

const sanitizeInputs = [
  'Error loading C:\\Users\\dev\\projects\\index.ts', 'open /home/dev/app/config.json', 'Module not found: /Users/dev/kangentic/node_modules/foo',
  'Failed at C:\\Users\\dev\\app.ts: Cannot read properties of undefined', 'A'.repeat(300), `${'a'.repeat(179)}😀tail`, `${'a'.repeat(178)}😀tail`, '',
  'z:\\x y:\\ q:\\a;b (d:\\tmp) /tmp/x, /var/log/y; /etc/passwd) /root/z /opt/a:b /usr/bin/x /users/dev/x', '/tmp/a\u0085b\uFEFFc\u00a0d', 'ſ:\\x K:\\y é:\\z', '/home/', '/home/ x', 'xc:\\a\nc:\\b',
];

const regOutput = '\r\nHKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Cryptography\r\n    MachineGuid    REG_SZ    1A2B3C4D-0000-4000-8000-ABCDEF012345\r\n\r\n';
const usageFile = (flags: unknown): string => (typeof flags === 'string' ? flags : JSON.stringify(flags));

/** One usage case: what the flags file holds (`null` for no file), then the steps. */
const usageCases: [string | null, Step[]][] = [
  [null, [['feature', 'settings'], ['milestone', 'first_task'], ['update', '1.0.0', false], ['domain', 'a.example'], ['first-run']]],
  [null, [['init'], ['feature', 'settings'], ['feature', 'settings'], ['feature', 'backlog'], ['wait', 30 * minute], ['feature', 'settings'], ['feature', 'backlog']]],
  [null, [['init'], ['milestone', 'first_task'], ['milestone', 'first_task'], ['milestone', 'first_project']]],
  [null, [['init'], ['update', '0.74.0', false], ['first-run'], ['update', '0.74.0', false], ['first-run']]],
  [null, [['init'], ['update', '0.74.0', true], ['first-run']]],
  // The first field written comes first in the file.
  [null, [['init'], ['domain', 'a.example'], ['update', '0.74.0', true], ['domain', 'b.example']]],
  [null, [['init'], ['update', '0.74.0', true], ['domain', 'a.example']]],
  [null, [['init'], ['domain', 'a.example'], ['domain', 'a.example'], ['domains', 101], ['domain', 'late.example'], ['domain', 'd3.example']]],
  // A file that parses gives every member its place, whatever is in it.
  ...['{}', 'null'].map((file): [string, Step[]] => [file, [['init'], ['domain', 'a.example'], ['update', '0.74.0', false]]]),
  ['{ not json', [['init'], ['update', '0.74.0', false], ['milestone', 'first_task']]],
  ['null', [['init'], ['update', '0.74.0', false], ['domain', 'a.example']]], ['5', [['init'], ['milestone', 'first_task']]], ['[]', [['init'], ['milestone', 'first_task']]],
  [usageFile({ milestones: [], featureFirstUse: 'x', lastRunVersion: 7, reportedArtifactDomains: {} }), [['init'], ['update', '0.74.0', false], ['milestone', 'first_task'], ['feature', 'settings']]],
  // Names and values this version does not know stay. Other members go.
  [usageFile({ extra: 1, reportedArtifactDomains: ['a.example', 5, 'b.example'], milestones: { old_step: { deep: [1.5, 1e21, {}, []] }, first_task: false, first_spawn: 0, first_project: '' }, featureFirstUse: { settings: null, backlog: 'yes', dictation: -0 }, lastRunVersion: '0.73.0' }),
    [['init'], ['milestone', 'first_task'], ['milestone', 'first_spawn'], ['milestone', 'first_project'], ['feature', 'settings'], ['feature', 'backlog'], ['feature', 'dictation'], ['domain', 'b.example'], ['domain', 'c.example']]],
  ...['0.73.0', '0.74.0', '0.75.0', '0.74', '0.74.0.1', '1', '', 'x', '0.9.0', '0.74.0-beta', ' 0.74.0', '0.-1.0', '0.+80.0', '0.0x50.0', '0.1e9.0'].map((version): [string, Step[]] =>
    [usageFile({ milestones: {}, featureFirstUse: {}, lastRunVersion: version }), [['init'], ['update', '0.74.0', false], ['first-run']]]),
];
const usageInputs = (clientId: string | null) => usageCases.map(([file, steps]) => [clientId, steps, file]);
const usageFiles = (_clientId: unknown, _steps: unknown, file: string | null) => (file === null ? folder : { ...folder, [FLAGS]: file });

const runRecords: unknown[] = [
  '{ not json', 'null', '7', '[]', { uptimeSeconds: '3600', exit: 'clean' }, { uptimeSeconds: 3600, exit: 'clean' }, { uptimeSeconds: 42, exit: 'clean', at: 12345 },
  { uptimeSeconds: 42, exit: 'failsafe', at: '2026-01-01T00:00:00.000Z', quitBy: 'os' }, { uptimeSeconds: 42, exit: null, at: 'text', quitBy: 'update' },
  { uptimeSeconds: 42, exit: 'other', at: null }, { uptimeSeconds: 42, exit: 'clean', quitBy: 'signal' }, { uptimeSeconds: 42, exit: 'clean', quitBy: 7 },
  { uptimeSeconds: 90.75, exit: 'clean' }, { uptimeSeconds: -5, exit: 'clean' }, { uptimeSeconds: -0, exit: 'clean' }, { uptimeSeconds: 1e22, exit: 'clean' }, '{"uptimeSeconds":1e999}',
  { uptimeSeconds: 59, exit: 'clean' }, { uptimeSeconds: 725, exit: 'clean' }, { uptimeSeconds: 15120, exit: 'clean' }, '\uFEFF{"uptimeSeconds":5}',
];

const analyticsRecordings = {
  'analytics-constants': {
    call: () => ({
      heartbeat: HEARTBEAT_INTERVAL_MS, stringLength: MAX_ANALYTICS_STRING_LENGTH, clientIdLength: CLIENT_ID_LENGTH, reloadArm: WINDOW_RELOAD_ARM_MS,
      checkpoint: RUN_UPTIME_CHECKPOINT_INTERVAL_MS, website: UMAMI_DESKTOP_WEBSITE_ID, url: UMAMI_DEFAULT_URL, host: UMAMI_DESKTOP_HOSTNAME, queue: UMAMI_QUEUE_LIMIT,
      features: ANALYTICS_FEATURES, milestones: ONBOARDING_MILESTONES,
    }),
    inputs: [[]],
  },
  'should-emit-heartbeat': { call: shouldEmitHeartbeat, inputs: [[{ active: 0 }], [{ active: 1 }], [{ active: 3 }]] },
  'sanitize-error-message': { call: sanitizeErrorMessage, inputs: sanitizeInputs.map((text) => [text]) },
  'derive-client-id': { call: deriveClientId, inputs: [['machine-a', '/home/alice'], ['machine-a', '/home/bob'], ['machine-b', '/home/alice'], ['', ''], ['é', 'C:\\Users\\é😀']] },
  'parse-windows-machine-guid': { call: parseWindowsMachineGuid, inputs: [[regOutput], ['ERROR'], ['a REG_SZ B\u00a0C REG_SZ D'], ['REG_SZ'], ['REG_SZ x\u0085\uFEFFÉİ']] },
  'parse-mac-platform-uuid': {
    call: parseMacPlatformUuid,
    inputs: [['x\n  "IOPlatformSerialNumber" = "C02"\n  "IOPlatformUUID" = "ABCDEF01-2345"\n  "manufacturer" = <"Apple Inc.">\n'], ['none'], ['IOPlatformUUID'], ['IOPlatformUUID = A IOPlatformUUID = B'], ['"IOPlatformUUID" = "A"\r\nB']],
  },
  'linux-machine-id-source': {
    call: linuxMachineIdSource,
    inputs: [[['0123ABCdef\n', '9999\n'], 'build-host'], [[null, 'ABCdef\n'], 'h'], [['', 'second\n'], 'h'], [[null, null], 'Build-Host'], [['abc', 'def\n'], 'h'], [['abc', null], 'build-host'], [['a b\r\nc', 'd'], 'h'], [['\n', 'x'], 'h']],
  },
  'parse-os-release': { call: parseOsRelease, inputs: osReleases.map((text) => [text]) },
  'mac-product-version': { call: macProductVersion, inputs: ['15.1', '15.1.0', '15.1.1', '15.0.0', '15.0', '1.15.1.0', '15.1.0\n', '١.١.0', ''].map((text) => [text]) },
  'operating-system-props': {
    call: buildOperatingSystemProps,
    inputs: (['win32', 'darwin', 'linux'] as const).flatMap((platform) => [[platform, '10.0.26200', '15.1.0', { name: 'Ubuntu', versionId: '24.04' }], [platform, '6.8.0', '15.1.1', { name: null, versionId: null }]]),
  },
  'module-basename': { call: moduleBasename, inputs: modulePaths.map((text) => [text]) },
  'reportable-module-name': { call: reportableModuleName, inputs: [[undefined], ...modulePaths.map((text) => [text])] },
  'renderer-name': {
    call: runRenderers,
    inputs: [[], [['guest', 7]], [['viewer', 7]], [['guest', 7], ['viewer', 7]], [['guest', 8], ['viewer', 9]]].flatMap((marks) => [7, THROWS].flatMap((id) => ['webview', 'window', THROWS].map((type) => [marks, id, type]))),
  },
  'run-uptime-bucket': { call: bucketUptimeSeconds, inputs: [-1, 0, 59, 59.9, 60, 299, 300, 1799, 1800, 7199, 7200, 28_799, 28_800, 500_000].map((seconds) => [seconds]) },
  'run-uptime': {
    call: runUptime,
    files: folder,
    inputs: [
      [[['previous'], ['checkpoint', 0], ['exit', 0, 'clean'], ['bucket', 0]]],
      [[['init', 0], ['previous'], ['checkpoint', 90_400], ['peek'], ['bucket', 90_400]]],
      [[['init', 0], ['checkpoint', 90_500], ['peek'], ['checkpoint', 90_499], ['peek'], ['checkpoint', -10_000], ['peek']]],
      [[['init', 0], ['exit', 10_000, 'clean'], ['checkpoint', 70_000], ['peek']]],
      [[['init', 0], ['exit', 100_000, 'clean'], ['exit', 106_000, 'failsafe'], ['restart'], ['init', 9e7], ['previous']]],
      [[['init', 0], ['checkpoint', 120_000], ['restart'], ['init', 9e7], ['previous'], ['restart'], ['init', 9.1e7], ['previous']]],
      [[['quit-by', 'update'], ['quit-by', 'os'], ['init', 0], ['exit', 60_000, 'clean'], ['peek'], ['restart'], ['init', 9e7], ['previous']]],
      [[['quit-by', 'os'], ['init', 0], ['exit', 60_000, 'failsafe'], ['peek']]],
      [[['init', 0, '/missing/run.json'], ['checkpoint', 60_000], ['exit', 120_000, 'clean'], ['previous'], ['bucket', 120_000]]],
      ...[59_499, 59_500, 299_499, 299_500, 28_800_000].map((elapsed) => [[['init', 0], ['bucket', elapsed]]]),
    ],
  },
  'run-uptime-records': {
    call: () => runUptime([['peek'], ['init', 0], ['previous']]),
    files: (record: unknown) => ({ [RUN]: usageFile(record) }),
    inputs: runRecords.map((record) => [record]),
  },
  'run-state': {
    call: runState,
    files: folder,
    inputs: [
      tagsWith(),
      tagsWith(['wake', -10_000], ['cpu', 60], ['started', -10 * minute], ['source', { ...visible, minimized: true }, true], ['nap', 'held']),
      ...[visible, { ...visible, visible: false }, { ...visible, destroyed: true }, null, THROWS].map((window) => tagsWith(['source', window, false])),
      tagsWith(['source', visible, THROWS], ['blur', -10_000], ['focus', -5_000]),
      ...[-10_000, -59_999, -minute, -3 * minute, -4 * minute, -5 * minute, -30 * minute + 1, -30 * minute].flatMap((at) => [
        tagsWith(['blur', at], ['source', visible, false]), tagsWith(['focus', at], ['source', visible, true]), tagsWith(['blur', at], ['source', visible, true]), tagsWith(['focus', at], ['source', visible, false]),
      ]),
      ...[999, 1_000, 20].map((gap) => tagsWith(['focus', -20 * minute], ['blur', -3_000], ['focus', -3_000 + gap], ['source', visible, true])),
      tagsWith(['blur', -60_350], ['focus', -60_150], ['focus', -59_850], ['source', visible, true]),
      tagsWith(['focus', -20 * minute], ['focus', -2_000], ['source', visible, true]),
      tagsWith(['focus', -20 * minute], ['blur', -20 * minute], ['focus', -20 * minute + 5], ['source', visible, true], ['no-source']),
      ...['held', 'none', 'failed', THROWS].map((state) => tagsWith(['nap', state])),
      tagsWith(['nap', 'held'], ['nap-failed']), tagsWith(['nap-failed']), tagsWith(['nap-failed'], ['no-nap'], ['nap', 'held']),
      ...['nominal', 'fair', 'serious', 'critical', 'unknown', 'Users/someone', THROWS].map((state) => tagsWith(['thermal', state, 'darwin'])),
      tagsWith(['thermal', 'serious', 'win32']), tagsWith(['thermal', 'serious', 'darwin'], ['thermal', 'serious', 'linux']),
    ],
  },
  'crash-notice': {
    call: crashNoticeFromSentEvent,
    inputs: [
      ...[undefined, {}, { statusCode: 199 }, { statusCode: 200 }, { statusCode: 299 }, { statusCode: 300 }, { statusCode: 429 }].map((response) => [appCrash, response, { windowReloadPending: false }]),
      ...[{}, { level: 'fatal' }, { ...appCrash, level: 'warning' }, { level: 'fatal', contexts: { native_crash: null } }, { level: 'fatal', contexts: { native_crash: 'x' } }, { ...windowCrash, contexts: { native_crash: [] } },
        nativeCrash({ found_at_startup: true, previous_run_exit: 'clean' }), nativeCrash({ found_at_startup: true, previous_run_exit: 'abrupt', crash_time: 5 }), nativeCrash({ found_at_startup: 'true' }),
        windowCrash, { ...windowCrash, tags: { 'event.process': 'browser' } }].flatMap((event) => [true, false].map((windowReloadPending) => [event, accepted, { windowReloadPending }])),
    ],
  },
  'crash-notice-holder': {
    call: runHolder,
    inputs: [
      [[['take'], ['sent', appCrash, accepted], ['take'], ['take'], ['sent', appCrash, accepted], ['take']]],
      [[['sent', windowCrash, accepted], ['take'], ['arm'], ['wait', WINDOW_RELOAD_ARM_MS], ['sent', windowCrash, accepted], ['take']]],
      [[['arm'], ['wait', WINDOW_RELOAD_ARM_MS + 1], ['sent', windowCrash, accepted], ['arm'], ['sent', windowCrash, { statusCode: 500 }], ['sent', windowCrash, accepted], ['sent', windowCrash, accepted], ['take']]],
    ],
  },
  'resolve-umami-url': { call: resolveUmamiUrl, inputs: [[{}], ...['', '  ', 'http://127.0.0.1:3000', ' http://127.0.0.1:3000/// ', '\uFEFFhttp://x\u00a0', '/', 'http://x/a/'].map((url) => [{ KANGENTIC_UMAMI_URL: url }])] },
  'umami-user-agent': { call: buildUmamiUserAgent, inputs: (['win32', 'darwin', 'linux'] as const).flatMap((platform) => ['x64', 'arm64', 'ia32'].map((arch) => [platform, arch, '142.0.0.0'])) },
  'umami-payload': {
    call: buildUmamiPayload,
    inputs: [[context], [context, 'app_launch'], [context, '', {}], [context, 'a', { clientId: 'x' }], [context, 'a', { clientId: 'x', text: 'é😀', count: 1.5, whole: 3, on: true }], [context, undefined, { a: 1 }]],
  },
  'umami-hour': { call: (time: string, last: string | null) => ({ key: hourKey(new Date(time)), needed: needsPageView(last, new Date(time)) }), inputs: [['2026-01-01T23:59:59.999Z', null], ['2026-01-01T23:59:59.999Z', '2026-01-01T23'], ['2026-01-02T00:00:00.000Z', '2026-01-01T23']] },
  'umami-client': {
    call: runUmami,
    inputs: [
      [null, [['track', 'early', { a: 1 }], ['track', 'second'], ['start', 'id-1'], ['track', 'third', { clientId: 'x', b: 'c' }]]],
      [null, [['start', 'id-1'], ['track', 'a'], ['wait', 29 * minute], ['track', 'b'], ['wait', minute], ['track', 'c'], ['wait', 24 * 60 * minute], ['track', 'd']]],
      [2, [['track-many', 4], ['start', 'id-1'], ['track-many', 3], ['start', 'id-2'], ['track', 'e']]],
      [null, [['track-many', 55], ['start', 'id-1']]],
      [null, [['start', 'id-1']]], [null, [['track', 'never']]],
    ],
  },
  'known-analytics-feature': { call: isKnownAnalyticsFeature, inputs: ['settings', 'Settings', '', 'toString'].map((text) => [text]) },
  'bucket-task-count': { call: bucketTaskCount, inputs: [0, 1, 9, 10, 49, 50, 199, 200, 5000].map((count) => [count]) },
  usage: { call: runUsage, now: new Date(START).toISOString(), files: usageFiles, inputs: usageInputs(null) },
  // The client id is set once in a process, and each platform runs in its own.
  'usage-with-client-id': { call: runUsage, now: new Date(START).toISOString(), platform: 'linux', files: usageFiles, inputs: usageInputs('0123456789abcdef0123456789abcdef').slice(0, 4) },
};

export default analyticsRecordings;
