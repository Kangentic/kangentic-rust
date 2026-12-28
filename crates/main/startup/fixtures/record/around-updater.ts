// What stands around the updater: the restart, the shell's environment, and the updater's helpers.
import { mock } from 'node:test';
import { devRestartFileFrom, isRestartRequested, relaunchApp, resetRestartRequestedForTests } from '../../../../../src/main/app-relaunch';
import { buildShellCommand, mergePathSegments, parsePathFromEnvDump, parseVariablesFromEnvDump } from '../../../../../src/main/shell-env';
import { linuxInstallCommand } from '../../../../../src/main/updater-linux-command';
import { bundlePathFromExecutable, readRunningAppSigning } from '../../../../../src/main/updater-mac-signing';
import { parseGitHubReleases } from '../../../../../src/main/updater-release-history';
import { normalizeReleaseNotes, type RawReleaseNotes } from '../../../../../src/main/updater-release-notes';
import { RestartWaiter, shouldAutoRestart, type AutoRestartInputs } from '../../../../../src/main/updater-restart-waiter';
import { holdImmediates } from './electron';

interface Relaunch { isTest?: boolean; file?: string; inBackground?: boolean; hasUpdate?: boolean; refuses?: boolean }

function relaunch(options: Relaunch): unknown {
  resetRestartRequestedForTests();
  const done: unknown[] = [];
  let route: unknown;
  try {
    route = relaunchApp({
      isTest: options.isTest === true,
      devRestartFile: options.file ?? null,
      devRestartInBackground: options.inBackground,
      installPendingUpdateAndRelaunch: () => { done.push('update'); return options.hasUpdate === true; },
      relaunch: () => { done.push('relaunch'); },
      quit: () => { done.push('quit'); },
      writeFile: (path, contents) => {
        done.push(['write', path, contents]);
        if (options.refuses) throw new Error('EACCES');
      },
    });
  } catch (error) {
    route = { failed: (error as Error).message };
  }
  return { route, done, requested: isRestartRequested() };
}

async function signing(printed: string, fails: boolean): Promise<unknown> {
  let ran: unknown = null;
  const answer = await readRunningAppSigning(bundlePathFromExecutable('/Applications/App.app/Contents/MacOS/App'), 'TEAM123456', async (file, args, options) => {
    ran = [file, args, options.timeout];
    if (fails) throw Object.assign(new Error('Command failed'), { stderr: printed });
    return { stdout: '', stderr: printed };
  });
  return { signing: answer, ran };
}

function waiter(steps: Array<[action: string, value: number]>): unknown[] {
  const immediates = holdImmediates();
  mock.timers.enable({ apis: ['setTimeout'] });
  let working = 0;
  let counted = 0;
  let told: unknown[] = [];
  let listener: (() => void) | null = null;
  const waits = new RestartWaiter({
    agents: {
      countWorking: () => { counted += 1; return working; },
      subscribe: (onChange) => { listener = onChange; return () => { listener = null; }; },
    },
    onWorkingCount: (count) => { told.push(count); },
    onAllIdle: () => { told.push('idle'); },
  });
  try {
    return steps.map(([action, value]) => {
      if (action === 'start') waits.start();
      if (action === 'cancel') waits.cancel();
      if (action === 'working') working = value;
      if (action === 'events') for (let index = 0; index < value; index += 1) (listener as (() => void) | null)?.();
      if (action === 'pass') {
        immediates.run();
        // Each timer has to see its own moment as now.
        for (let passed = 0; passed < value; passed += 1) {
          mock.timers.tick(1);
          immediates.run();
        }
      }
      const seen = { told, counted, waiting: waits.isWaiting, subscribed: listener !== null };
      told = [];
      counted = 0;
      return seen;
    });
  } finally {
    waits.cancel();
    immediates.restore();
    mock.timers.reset();
  }
}

const START = '___KANGENTIC_ENV_BEGIN___';
const END = '___KANGENTIC_ENV_END___';
const NAMES = ['HOME_VAR', 'OTHER', 'NOSEPARATOR', ''];

const release = (tag: unknown, more: Record<string, unknown> = {}): Record<string, unknown> => ({ tag_name: tag, published_at: '2026-01-01T00:00:00Z', body: `Notes of ${String(tag)}`, ...more });
const RELEASES = [
  release('v0.73.0'), release('v0.75.0-beta.10', { prerelease: true }), release('v0.75.0-beta.2', { prerelease: true }), release('V0.74.0', { url: 'https://example.com' }),
  release('0.74.1', { body: null }), release('v0.76.0', { draft: true }), release('protocol-v1.2.0'), release('v1.2'), release('v1.2.3.4'), release('vv1.0.0'),
  release(5), release('v0.70.0', { published_at: null }), null, 'text', [], release('v0.9.0'), release('v0.10.0'), release('v0.1.0-'), release('v0.1.0-rc_1'), release('v0.74.0\n'),
];

export default {
  relaunch: {
    now: '2026-08-01T10:00:00.000Z',
    call: relaunch,
    inputs: [{}, { hasUpdate: true }, { isTest: true, file: '/tmp/restart', hasUpdate: true }, { file: '/tmp/restart' }, { file: '/tmp/restart', inBackground: true },
      { file: '/tmp/restart', refuses: true }, { file: '', hasUpdate: false }].map((options) => [options]),
  },
  'dev-restart-file': {
    call: devRestartFileFrom,
    inputs: [[], ['--other'], ['app', '--dev-restart-file=/tmp/a', '--dev-restart-file=/tmp/b'], ['--dev-restart-file='], ['--dev-restart-file=', '--dev-restart-file=/tmp/b'],
      ['--dev-restart-file', '/tmp/a'], ['--dev-restart-file=C:\\a b\\c=d']].map((argv) => [argv]),
  },
  'env-dump-command': { call: buildShellCommand, inputs: [[]] },
  'env-dump': {
    call: (printed: string, names: string[]) => [parsePathFromEnvDump(printed), parseVariablesFromEnvDump(printed, names)],
    inputs: [
      '', `PATH=/bin${END}`, `${START}PATH=/bin`, `${END}PATH=/a${START}`, `${START}${END}`, `${START}PATH=/bin${END}`,
      `Welcome\n${START}LANG=en\nPATH= /opt/bin:/usr/bin \t\nPATH=/second\nHOME_VAR=/first\nHOME_VAR=/second\n${END}\nbye PATH=/late`,
      `${START}HOME=/x\nMYPATH=/y${END}`, `${START}=/nameless\nNOSEPARATOR\nHOME_VAR=\nHOME_VAR= \nHOME_VAR=a=b\r\nOTHER=\u00a0x\ufeff${END}`,
      `${START}PATH=${END}`, `${START}PATH=/a${END}${START}PATH=/b${END}`,
    ].flatMap((printed) => [[printed, NAMES], [printed, []]]),
  },
  'merge-path': {
    call: mergePathSegments,
    inputs: [['/usr/bin:/bin', '/opt/homebrew/bin:/usr/bin'], ['/usr/bin::/bin', ':/opt/homebrew/bin:'], ['', ''], ['/usr/bin:/bin', ''], ['', '/opt/homebrew/bin'],
      ['/a:/a:/b', '/b:/c:/c'], ['/a/', '/a']],
  },
  'linux-install-command': {
    call: (file: string, commands: string[]) => linuxInstallCommand(file, (name) => commands.includes(name)),
    inputs: ['/tmp/app_1.0.0+x~1.deb', '/home/dev/My Cache/app-1.0.deb', "/tmp/it's.rpm", '/tmp/app.RPM', '/tmp/app.AppImage', '/tmp/deb', '/tmp/.deb', '/tmp/\u00e4.deb']
      .flatMap((file) => [['apt', 'dpkg', 'dnf', 'zypper', 'yum'], ['dpkg', 'zypper', 'yum'], ['yum'], []].map((commands) => [file, commands])),
  },
  ...Object.fromEntries((['darwin', 'linux'] as const).map((platform) => [`mac-signing-${platform}`, {
    platform,
    call: signing,
    inputs: [
      ['Executable=/A\nSignature=adhoc\nTeamIdentifier=not set\n', false], ['Signature size=9000\nTeamIdentifier=TEAM123456\n', false], ['TeamIdentifier=TEAM1234567', false],
      ['TeamIdentifier=OTHER', false], ['TeamIdentifier=not set', false], ['TeamIdentifier= TEAM123456 \r\n', false], ['TeamIdentifier=\nTeamIdentifier=TEAM123456', false],
      ['  TeamIdentifier=TEAM123456', false], ['Signature=adhoc2', false], ['', false], ['/A: code object is not signed at all', true], ['TeamIdentifier=TEAM123456', true], ['', true],
    ],
  }])),
  'github-releases': {
    call: parseGitHubReleases,
    inputs: [[RELEASES, '0.74.0'], [RELEASES, '0.75.0-beta.2'], [{ message: 'rate limit' }, '0.74.0'], [null, '0.74.0'], [[], '0.74.0']],
  },
  'release-notes': {
    call: normalizeReleaseNotes,
    inputs: ([null, '', 'Some notes\n', [], [{ version: '1', note: 'One' }, { version: '2', note: null }, { version: '3', note: '' }, { version: '4', note: 'Four' }]] as RawReleaseNotes[])
      .map((notes) => [notes]),
  },
  'restart-waiter': {
    call: waiter,
    inputs: [
      [['working', 2], ['start', 0], ['start', 0], ['working', 0], ['events', 1], ['pass', 0], ['pass', 2999], ['pass', 1], ['events', 1], ['pass', 9000]],
      [['start', 0], ['pass', 2990], ['working', 1], ['events', 1], ['pass', 9], ['pass', 6000], ['cancel', 0], ['pass', 9000]],
      [['working', 1], ['start', 0], ['cancel', 0], ['working', 0], ['events', 1], ['pass', 9000], ['start', 0], ['pass', 3000]],
      [['working', 3], ['start', 0], ['events', 50], ['pass', 0], ['working', 2], ['events', 2], ['pass', 1], ['working', 0], ['pass', 4998], ['pass', 1], ['pass', 1], ['pass', 3000]],
      [['start', 0], ['working', 1], ['pass', 3000], ['pass', 5000], ['working', 0], ['events', 1], ['cancel', 0], ['pass', 10]],
      [['working', 1], ['start', 0], ['pass', 4999], ['pass', 1], ['pass', 5001], ['pass', 5001]],
    ].map((steps) => [steps]) as Array<[Array<[string, number]>]>,
  },
  'auto-restart': {
    call: shouldAutoRestart,
    inputs: ([{}, { phase: 'waiting' }, { phase: 'downloading' }, { autoUpdateEnabled: false }, { passwordRequired: true }, { systemIdleSeconds: 899 }, { systemIdleSeconds: 901 }, { workingAgents: 1 }] as Array<Partial<AutoRestartInputs>>)
      .map((change): [AutoRestartInputs] => [{ phase: 'ready', autoUpdateEnabled: true, passwordRequired: false, systemIdleSeconds: 900, workingAgents: 0, ...change }]),
  },
};
