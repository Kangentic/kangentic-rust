import { VirtualTime } from '../../../../activity-engine/tracking/fixtures/record/virtual-time';
import { initAnalytics } from '../../../../../../src/main/analytics/analytics';
import { UmamiClient } from '../../../../../../src/main/analytics/umami';
import { hostRequestWaitTags, isRemoteLinkRefusal, ptyHostRequestTags, resetLaunchReports, shellLabelOf } from '../../../../../../src/main/pty/agent-launch-report';
import { PtyHostExitedError, PtyHostTimeoutError, hostRequestCauseOf, noteTimeoutFacts } from '../../../../../../src/main/pty/host/pty-host-request-errors';
import type { ManagedSession } from '../../../../../../src/main/pty/session-registry';
import { diagnoseSpawnFailure, type RemoteSpawnStep } from '../../../../../../src/main/pty/spawn/pty-spawn';
import { handleSpawnFailure, type SpawnFailureContext } from '../../../../../../src/main/pty/spawn/spawn-failure-handler';
import { HostRequestUnansweredError, noteHostRequestWait, type HostRequestWait } from '../../../../../../src/main/remote/link/host-request-unanswered-error';
import { noteLiveRefusal, type LiveRefusalOutcome } from '../../../../../../src/main/remote/live-spawn-refusal';
import type { SpawnSessionInput } from '../../../../../../src/shared/types';

const START = 1_700_000_000_000;

export interface Failure {
  name: string;
  message: string;
  code?: string;
  errno?: number;
  cause?: Failure;
  wait?: HostRequestWait;
  /** What the request to the pty host saw when its time was up. */
  timedOut?: { timerLateMs: number; execQueue: { atSend: number; atTimeout: number } | null } | null;
  liveRefusal?: { outcome: LiveRefusalOutcome; ranForMs: number };
}

const REASONS = { HOST_LINK_STOPPED: 'link_stopped', HOST_LINK_DOWN: 'link_down', HOST_NO_ANSWER: 'no_answer', HOST_REPLY_LOST: 'reply_lost' } as const;

export function made(failure: Failure): Error {
  const { name, message, code, errno, cause, wait, timedOut, liveRefusal } = failure;
  let error: Error;
  if (name === 'PtyHostTimeoutError') {
    error = new PtyHostTimeoutError('spawn');
    if (timedOut) noteTimeoutFacts(error as PtyHostTimeoutError, { method: 'spawn', ...timedOut, hostHeld: () => null, lateAnswer: null });
  } else if (name === 'PtyHostExitedError') error = new PtyHostExitedError(message);
  else if (name === 'HostRequestUnansweredError') error = new HostRequestUnansweredError(message, REASONS[code as keyof typeof REASONS]);
  else error = Object.assign(new Error(message), { ...(code ? { code } : {}) });
  if (error.name !== name) error.name = name;
  if (errno !== undefined) Object.assign(error, { errno });
  if (cause) Object.assign(error, { cause: made(cause) });
  if (wait) noteHostRequestWait(error, wait);
  if (liveRefusal) noteLiveRefusal(error, liveRefusal);
  return error;
}

/** What the rest of the app answers about a failure. A test hands these to the port's fakes. */
export function answersOf(failure: Failure, shellExe: string) {
  const error = made(failure);
  return {
    hostCause: hostRequestCauseOf(error), refusedByLink: isRemoteLinkRefusal(error), wait: hostRequestWaitTags(error),
    request: ptyHostRequestTags(error), shellLabel: shellLabelOf(shellExe),
  };
}

/** A row with its keys in order, without what is empty or off. `isolatedSwimlaneId` tells null from missing. */
export function plainRow(row: ManagedSession): unknown {
  const { agentParser, pty, ptyDisposables, adapterAttachment, ...rest } = row;
  const entries = Object.entries(rest).filter(([key, value]) => value !== undefined && value !== false && (value !== null || key === 'isolatedSwimlaneId'));
  return { hasAgent: agentParser !== undefined, hasPty: pty !== null, ...Object.fromEntries(entries.sort(([left], [right]) => (left < right ? -1 : 1))) };
}

interface Attempt {
  input: Partial<SpawnSessionInput>;
  hasAgent?: boolean;
  shell?: string;
  shellExe?: string;
  previousScrollback?: string;
  remoteStep?: RemoteSpawnStep;
}

/** What is counted, logged and built for a report, in order. */
function watched<T>(calls: unknown[], body: () => T): T {
  const real = { Error: globalThis.Error, error: console.error, warn: console.warn, track: UmamiClient.prototype.track, arch: process.arch, telemetry: process.env.KANGENTIC_TELEMETRY };
  Object.defineProperty(process, 'arch', { value: 'x64', configurable: true });
  process.env.KANGENTIC_TELEMETRY = '1';
  console.error = (...parts: unknown[]) => { calls.push(parts.map(String).join(' ')); };
  console.warn = console.error;
  UmamiClient.prototype.track = (name?: string, props?: unknown) => { calls.push(['count', name, props]); };
  // A report goes nowhere here, so the error built for it is noted as it is made.
  const built: Error[] = [];
  globalThis.Error = new Proxy(real.Error, {
    construct: (target, values, called) => {
      const error = Reflect.construct(target, values, called) as Error;
      built.push(error);
      return error;
    },
  });
  try {
    initAnalytics();
    const answer = body();
    calls.push(['built', ...built.map((error) => [error.name, error.message])]);
    return answer;
  } finally {
    globalThis.Error = real.Error;
    UmamiClient.prototype.track = real.track;
    console.error = real.error;
    console.warn = real.warn;
    Object.defineProperty(process, 'arch', { value: real.arch, configurable: true });
    if (real.telemetry === undefined) delete process.env.KANGENTIC_TELEMETRY;
    else process.env.KANGENTIC_TELEMETRY = real.telemetry;
  }
}

const failedStart = (failure: Failure, attempt: Attempt, _answers: ReturnType<typeof answersOf>) => {
  const time = new VirtualTime();
  const restore = time.install();
  const calls: unknown[] = [];
  const error = made(failure);
  const { hasAgent = false, shell = 'pwsh', previousScrollback = '' } = attempt;
  const input = { taskId: 'task-0001-long', projectId: 'project-1', command: 'agent', cwd: '/project', startPath: 'board', ...attempt.input, ...(hasAgent ? { agentParser: {} } : {}) } as unknown as SpawnSessionInput;
  try {
    time.advance(START);
    resetLaunchReports();
    const context = {
      registry: { set: (id: string, row: ManagedSession) => { calls.push(['add', id, plainRow(row)]); } },
      host: { post: (command: unknown) => { calls.push(['host', command]); } },
      setBufferCols: (id: string, cols: number) => { calls.push(['cols', id, cols]); },
      emit: (event: string, id: string, ...values: unknown[]) => { calls.push([event, id, ...(event === 'exit' ? [values[0], values[1] === true] : [null])]); },
    } as unknown as SpawnFailureContext;
    const session = watched(calls, () => handleSpawnFailure(error, {
      id: 'session-0001', input, shell, shellExe: attempt.shellExe ?? shell, effectiveCwd: input.remote?.cwd ?? '/home', previousScrollback, ...(attempt.remoteStep ? { remoteStep: attempt.remoteStep } : {}),
    }, context));
    return { id: session.id, calls };
  } finally {
    restore();
  }
};

const plain = (message: string, more: Partial<Failure> = {}): Failure => ({ name: 'Error', message, ...more });
const unanswered = (code: keyof typeof REASONS, more: Partial<Failure> = {}): Failure => ({ name: 'HostRequestUnansweredError', message: 'no answer', code, ...more });
const TIMED_OUT = 'The pty host did not answer spawn in time';
const WAIT: HostRequestWait = { method: 'writeFiles', waitedMs: 30_400, linkState: 'connected' };
const LIVE = 'refused: task 0f3c9a7e already has a live PTY here (pid 48213)';
const refusedLive = (liveRefusal?: Failure['liveRefusal']): Failure => plain(LIVE, { code: 'SPAWN_REFUSED_LIVE', liveRefusal });

const failures: Failure[] = [
  plain('File not found: '), plain('posix_spawnp failed: EACCES'), plain('posix_spawnp failed.', { code: 'EACCES', errno: -13 }), plain('no code', { errno: -4058 }), plain('zero', { errno: 0 }), plain(''),
  plain('first\nsecond\r\nthird\rfourth'), plain('cannot open C:\\Users\\dev\\My Project\\agent.exe, or /Users/dev/bin/agent: gone'), plain(`long ${'x\u00e9\u{1F600}'.repeat(80)}`),
  plain('Terminal output never connected after 5012 ms (ConPTY error code: -1)', { code: 'PTY_OUTPUT_NOT_CONNECTED' }), plain('posix_spawnp', { code: 'PTY_OUTPUT_NOT_CONNECTED' }),
  { name: 'HostUnreachableError', message: 'Lab box is not connected.' }, plain('failed', { cause: { name: 'UnsupportedOnHostError', message: 'no' } }),
  { name: 'PtyHostExitedError', message: 'The pty host exited' }, plain('wrapped', { cause: { name: 'PtyHostExitedError', message: 'The pty host exited' } }),
  { name: 'PtyHostTimeoutError', message: TIMED_OUT }, { name: 'PtyHostTimeoutError', message: TIMED_OUT, timedOut: { timerLateMs: 7_200, execQueue: { atSend: 1, atTimeout: 6 } } },
  unanswered('HOST_NO_ANSWER', { wait: WAIT }),
];
const hostFailures: Failure[] = [
  plain('ENOENT: no such file or directory, mkdir', { code: 'ENOENT' }), refusedLive(), ...(['still_live', 'retry_refused', 'retry_skipped', 'not_settled'] as const).map((outcome) => refusedLive({ outcome, ranForMs: 5_200 })), refusedLive({ outcome: 'could_not_ask', ranForMs: 999 }),
  plain('refused: this program is exiting', { code: 'SPAWN_REFUSED_RETIRING' }),
  unanswered('HOST_NO_ANSWER', { wait: WAIT }), unanswered('HOST_NO_ANSWER'), plain('registration failed', { cause: unanswered('HOST_NO_ANSWER', { wait: { method: 'write files', waitedMs: 10 } }) }),
  unanswered('HOST_REPLY_LOST', { wait: { method: 'spawn', waitedMs: 1_400, linkState: 'dropped', hostGap: 'yes', hostTookRequest: 'yes' } }), unanswered('HOST_LINK_DOWN'), unanswered('HOST_LINK_STOPPED'),
  { name: 'PtyHostTimeoutError', message: TIMED_OUT, timedOut: { timerLateMs: 0, execQueue: null }, cause: unanswered('HOST_NO_ANSWER', { wait: WAIT }) },
  plain('Terminal output never connected', { code: 'PTY_OUTPUT_NOT_CONNECTED' }), plain('Terminal output never connected', { code: 'HOST_NO_ANSWER' }),
];
const remote = { hostId: 'host-a', cwd: '/home/dev/api', shellName: 'bash' };
const ssh = { kind: 'ssh', hostId: 'host-a', home: '/home/dev', shellName: 'bash', localHome: '', roots: [] } as unknown as SpawnSessionInput['cliTarget'];
const fullInput: Partial<SpawnSessionInput> = {
  agentName: 'claude', startPath: 'retry', resuming: true, transient: true, workflowId: 'workflow-1', shellFor: { kind: 'command-terminal', slot: 'slot-2' }, designAgentFor: 'task-2',
  commandTerminalSlot: 'slot-2', commandTerminalBranch: 'main', isolatedSwimlaneId: 'lane-1', exitSequence: ['\x1b', { delayMs: 50 }, '/exit\r'], permissionMode: 'plan', agentCliVersion: '2.1.302',
};
const attempts: Attempt[] = [
  { input: fullInput, hasAgent: true, previousScrollback: 'carried bytes' }, { input: { isolatedSwimlaneId: null } }, { input: { cwd: '/gone' }, shell: '/bin/sh' }, { input: {}, shell: '/opt/tools/My Shell' }, { input: {}, shell: 'wsl -d Ubuntu', shellExe: 'wsl.exe', hasAgent: true },
  { input: { cliTarget: { kind: 'wsl', distro: 'Ubuntu' } as never } }, { input: { cliTarget: ssh } }, { input: { remote, cliTarget: ssh }, shell: 'bash', shellExe: '$LOGIN_SHELL' },
];

export const recordings = {
  'spawn-failure-diagnosis': {
    call: (failure: Failure, remote: boolean | undefined) => diagnoseSpawnFailure({ err: made(failure), shellExe: '/bin/sh', effectiveCwd: '/home', originalCwd: '/project', remote }),
    files: { '/project/file': '' },
    inputs: [...failures, ...hostFailures].flatMap((failure) => [[failure, undefined], [failure, true]] as [Failure, boolean | undefined][]),
  },
  'spawn-failure': {
    call: failedStart,
    files: { '/project/file': '', '/bin/sh': '' },
    platform: 'win32' as const,
    inputs: [
      ...failures.map((failure) => [failure, { input: {} }] as [Failure, Attempt]),
      ...hostFailures.flatMap((failure) => (['register', 'spawn'] as const).map((remoteStep) => [failure, { input: { remote, cliTarget: ssh }, hasAgent: true, shell: 'bash', shellExe: '$LOGIN_SHELL', remoteStep }] as [Failure, Attempt])),
      ...attempts.map((attempt) => [failures[0], attempt] as [Failure, Attempt]),
    ].map(([failure, attempt]) => [failure, attempt, answersOf(failure, attempt.shellExe ?? attempt.shell ?? 'pwsh')] as [Failure, Attempt, ReturnType<typeof answersOf>]),
  },
};
