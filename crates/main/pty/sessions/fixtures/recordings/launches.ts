import { recordDetectedCliIdentity, resetDetectedCliIdentities } from '../../../../../../src/main/agent/shared/cli-identity';
import fs from 'node:fs';
import type { BatchShimGiveUpDetail } from '../../../../../../src/main/agent/shared/npm-shim-target';
import { GitCommandError } from '../../../../../../src/main/git/git-command-error';
import { WorktreeSetupScriptError } from '../../../../../../src/main/git/worktree-errors';
import { recordAbandonedLaunches, reportAbandonedLaunches } from '../../../../../../src/main/pty/abandoned-launches';
import {
  LAUNCH_ABANDON_MS, classifiedOutputOf, countStopBeforeShellsUsualLine, exitFactTags, folderTrustTagsOf, hasAgentOwnRunEvidence, hasAgentRunEvidence, hookTrustTagsOf, isIdentifiedFailureClass, isLaunchRetryPointless, isUserSetupFailureClass,
  launchNeverStarted, launchRetryReporterOf, launchTagsOf, launcherTag, logLaunchStep, noteSessionIdCaptureWindowOpened, noteSessionIdCaptureWindowPassed, noteTypedLineRan, placeTagOf, preflightTagsOf, reportLaunchRecovered,
  reportPreflightFailure, reportPtyPortFailure, reportSessionIdCaptureOutcome, reportSessionLaunchFailure, reportStalledStart, resetLaunchReports, shellLabelOf, stoppedBeforeShellsUsualLine,
  type LaunchEndedBy, type LaunchOutputReader, type LaunchRetryOutcome, type LaunchStage, type LaunchStep,
} from '../../../../../../src/main/pty/agent-launch-report';
import * as launchReport from '../../../../../../src/main/pty/agent-launch-report';
import { reportUnrecognizedHistoryView, resetHistoryViewReports } from '../../../../../../src/main/pty/history-view-report';
import { PtyHostExitedError, PtyHostTimeoutError, noteTimeoutFacts, type PtyHostLateAnswer } from '../../../../../../src/main/pty/host/pty-host-request-errors';
import { networkStateIfKnown, networkStateNow, resetNetworkState } from '../../../../../../src/main/pty/launch-network-state';
import type { SessionIdCaptureOutcome } from '../../../../../../src/main/pty/lifecycle/session-id-manager';
import type { ManagedSession } from '../../../../../../src/main/pty/session-registry';
import { AgentBatchShimUnresolvedError, AgentCommandTooLongError, AgentCwdMissingError, type AgentStartRefusedError, type BatchShimRefusedFor } from '../../../../../../src/main/pty/spawn/agent-start-refused';
import { HostRequestUnansweredError, noteHostRequestWait, type HostRequestWait } from '../../../../../../src/main/remote/link/host-request-unanswered-error';
import { UserConfigurationError } from '../../../../../../src/shared/error-reporting/user-configuration-error';
import type { LaunchStartPath, SessionIdHookLoadEvidence, SessionIdLoginEvidence, SessionIdStoreEvidence } from '../../../../../../src/shared/types';
import { START, aroundSteps, randomOf, rest, scene, type Random } from './app';
import { agentOf, type Agent } from './outputs';
import { casesAt, casesBesides } from './places';

type Row = Partial<Omit<ManagedSession, 'agentParser'>> & { agentParser?: Agent };
type Step = [string, ...unknown[]];

/** What a read of the output gives, and after how long. A read without a text fails. */
type Read = { text?: string; after?: number } | null;
/** One read for every time the output is asked for, or a read for each time in turn. The last one stays. */
type Reads = Read | Read[];

const pause = (milliseconds: number | undefined) => (milliseconds ? new Promise<void>((resolve) => { setTimeout(resolve, milliseconds); }) : Promise.resolve());
const readerOf = (reads: Reads | undefined, asked: () => void): LaunchOutputReader => {
  if (!reads) return null;
  const left = Array.isArray(reads) ? [...reads] : [reads];
  return async () => {
    asked();
    const read = left.length > 1 ? left.shift()! : left[0];
    await pause(read?.after);
    if (read?.text === undefined) throw new Error('no output');
    return read.text;
  };
};

/** The answers a check gives in turn, each after its time. The last one stays, and `fails` is a failure. */
type Answers = Array<[string, number?]>;
const checkOf = <T extends string>(answers: Answers | undefined, asked: (phase?: string) => void) => {
  if (!answers) return null;
  let count = 0;
  return async (phase?: string): Promise<T> => {
    asked(phase);
    const [answer, after] = answers[Math.min(count, answers.length - 1)];
    count += 1;
    await pause(after);
    if (answer === 'fails') throw new Error('no answer');
    return answer as T;
  };
};

interface Checks { store?: Answers; login?: Answers; hookLoad?: Answers; atFirstPrompt?: boolean; read?: Reads }

export interface Thrown {
  kind?: 'abort' | 'cwd' | 'too_long' | 'shim' | 'user' | 'script' | 'git' | 'unanswered' | 'timeout' | 'exited';
  name?: string;
  message?: string;
  code?: string | number;
  stack?: string;
  cause?: Thrown;
  agentName?: string;
  detail?: BatchShimGiveUpDetail;
  refusedFor?: BatchShimRefusedFor;
  /** Of a script. */
  exitCode?: number;
  signal?: string;
  timedOut?: boolean;
  /** Of git. */
  args?: string[];
  stderr?: string;
  worktreeLeft?: string;
  reason?: 'link_stopped' | 'link_down' | 'no_answer' | 'reply_lost';
  wait?: HostRequestWait;
  facts?: { method: string; timerLateMs: number; execQueue: { atSend: number; atTimeout: number } | null; held: boolean | null; late?: [PtyHostLateAnswer, number] };
}

function errorOf(thrown: Thrown): Error {
  const { kind, name, message = 'it failed', code, stack, cause, facts } = thrown;
  const wrapped = cause ? errorOf(cause) : undefined;
  const made = (): Error => {
    if (kind === 'abort') return new DOMException(message, 'AbortError');
    if (kind === 'cwd') return new AgentCwdMissingError(message);
    if (kind === 'too_long') return new AgentCommandTooLongError();
    if (kind === 'shim') return new AgentBatchShimUnresolvedError(thrown.detail!, thrown.refusedFor);
    if (kind === 'user') return new UserConfigurationError(message);
    if (kind === 'script') return new WorktreeSetupScriptError(message, { cause: { code, exitCode: thrown.exitCode, signal: thrown.signal, timedOut: thrown.timedOut } });
    if (kind === 'git') return new GitCommandError({ args: thrown.args, stderr: thrown.stderr ?? '', stdout: '', exitCode: thrown.exitCode ?? 128 } as unknown as ConstructorParameters<typeof GitCommandError>[0]);
    if (kind === 'unanswered') return new HostRequestUnansweredError(message, thrown.reason!);
    if (kind === 'exited') return new PtyHostExitedError();
    if (kind === 'timeout') {
      const error = new PtyHostTimeoutError(facts?.method ?? 'spawn');
      if (facts) {
        const { late, held, ...rest } = facts;
        noteTimeoutFacts(error, { ...rest, hostHeld: () => held, lateAnswer: late ? pause(late[1]).then(() => late[0]) : null });
      }
      return error;
    }
    return Object.assign(new Error(message), code === undefined ? {} : { code });
  };
  const error = made();
  if (name !== undefined) error.name = name;
  if (stack) error.stack = stack;
  if (wrapped && kind !== 'script') Object.assign(error, { cause: wrapped });
  if (thrown.agentName) (error as AgentStartRefusedError).agentName = thrown.agentName;
  if (thrown.worktreeLeft) Object.assign(error, { worktreeLeft: thrown.worktreeLeft });
  if (thrown.wait) noteHostRequestWait(error, thrown.wait);
  return error;
}

interface Preflight { cause: string; error?: Thrown | string; agent?: string | null; agentCliVersion?: string | null; startPath: LaunchStartPath; alreadyCounted?: boolean }

const launchStory = (rows: Record<string, Row>, steps: Step[], _files: Record<string, string>) => scene(async ({ time, log }) => {
  resetLaunchReports();
  resetNetworkState();
  resetDetectedCliIdentities();
  resetHistoryViewReports();
  process.env.PATH = 'C:\\bin';
  process.env.PATHEXT = '.EXE';
  const reads = () => log('reads the output');
  const session = Object.fromEntries(Object.entries(rows).map(([id, fields]) => [id, {
    taskId: 'task-one', projectId: 'project-one', pty: null, status: 'running', shell: '/bin/bash', cwd: '/home/dev/project', commandCwd: '/home/dev/project', startedAt: new Date(START).toISOString(), exitCode: null, resuming: false,
    transient: false, exitSequence: ['\x03'], ...fields, id, agentParser: agentOf(fields.agentParser),
  } as unknown as ManagedSession]));
  const errors: Record<string, Error> = {};
  const retries: Record<string, (outcome: LaunchRetryOutcome) => void> = {};
  const steppers: Record<string, (...values: never[]) => unknown> = {
    ...aroundSteps as never,
    write: (file: string, text: string) => { fs.writeFileSync(file, text); },
    delete: (file: string) => { fs.unlinkSync(file); },
    detected: (file: string) => { recordDetectedCliIdentity(file); },
    set: (id: string, fields: Row) => { Object.assign(session[id], fields); },
    step: (id: string, step: LaunchStep) => { logLaunchStep(session[id], step); },
    tags: (id: string) => launchTagsOf(session[id]),
    look: (id: string) => {
      const row = session[id];
      return [
        launcherTag(row), placeTagOf(row), hasAgentRunEvidence(row), hasAgentOwnRunEvidence(row), launchNeverStarted(row), exitFactTags(row), { ...hookTrustTagsOf(row), ...folderTrustTagsOf(row) }, row.launchFailureNoted === true,
      ];
    },
    // Which signs of its agent a launch still owes. 0.74.0 does not ask so.
    owes: (id: string) => ['launchShowedNoAgent', 'launchOwesAgentSign', 'typedLineUnseen'].map((name) => (launchReport as unknown as Record<string, (row: ManagedSession) => boolean>)[name](session[id])),
    classified: (id: string, text: string) => { const { outputClass, readTags } = classifiedOutputOf(session[id], text); return [outputClass, readTags]; },
    launch: (id: string, stage: LaunchStage, read: Read, more: { extraTags?: Record<string, string>; onlyWhenIdentified?: boolean; agentProcess?: [string, number?]; unwatched?: boolean } = {}) => {
      const { agentProcess, ...rest } = more;
      reportSessionLaunchFailure({ session: session[id], stage, readOutput: readerOf(read, reads), ...rest, ...(agentProcess ? { agentProcess: pause(agentProcess[1]).then(() => agentProcess[0] as 'present') } : {}) });
    },
    stalled: (id: string, read: Read, unwatched: boolean) => { reportStalledStart(session[id], readerOf(read, reads), unwatched); },
    read: (id: string) => { void session[id].launchOutputRead?.then((outputClass) => log('was', id, outputClass)); },
    recovered: (id: string) => { reportLaunchRecovered(session[id]); },
    retry: (id: string) => { retries[id] = launchRetryReporterOf(session[id]); },
    retried: (id: string, outcome: LaunchRetryOutcome) => { retries[id](outcome); },
    port: () => { reportPtyPortFailure(); },
    preflight: (name: string, { error, ...failure }: Preflight) => {
      if (error !== undefined && typeof error !== 'string') errors[name] ??= errorOf(error);
      reportPreflightFailure({ ...failure, error: typeof error === 'string' ? error : errors[name] });
    },
    opened: (id: string) => { noteSessionIdCaptureWindowOpened(session[id]); },
    window: (id: string, checks: Checks) => {
      noteSessionIdCaptureWindowPassed(
        session[id], checkOf<SessionIdStoreEvidence>(checks.store, () => log('asks the store')), checkOf<SessionIdLoginEvidence>(checks.login, () => log('asks the login')),
        checkOf<SessionIdHookLoadEvidence>(checks.hookLoad, (phase) => log('asks the hooks', phase)), { conversationStartsAtFirstPrompt: checks.atFirstPrompt, readOutput: readerOf(checks.read, reads) },
      );
    },
    settled: (id: string, outcome: SessionIdCaptureOutcome, status: string | null, read?: Reads) => { reportSessionIdCaptureOutcome(id, outcome, status, () => readerOf(read, reads)); },
    line: (id: string) => { noteTypedLineRan(session[id]); },
    usual: (id: string) => stoppedBeforeShellsUsualLine(session[id]),
    stopped: (id: string, endedBy: LaunchEndedBy) => { countStopBeforeShellsUsualLine(session[id], endedBy); },
    history: (id: string) => { reportUnrecognizedHistoryView(session[id]); },
    record: (launches: Array<Record<string, string>>) => { recordAbandonedLaunches('/config/abandoned.json', launches); },
    abandoned: () => {
      try {
        reportAbandonedLaunches('/config/abandoned.json');
      } catch {
        log('was not deleted');
      }
    },
    // From now on no file can be deleted.
    locked: () => {
      const { files } = (globalThis as unknown as { portRecordFiles: { files: Map<string, Buffer> } }).portRecordFiles;
      files.delete = () => { throw Object.assign(new Error('EBUSY: resource busy or locked, unlink'), { code: 'EBUSY' }); };
    },
    asks: (name: string) => { void networkStateNow().then((state) => log('network', name, state)); },
    known: () => networkStateIfKnown(),
    wait: (milliseconds: number) => time.advanceAsync(milliseconds),
  };
  for (const [name, ...values] of steps) {
    const answer = steppers[name](...values as never[]);
    if (name === 'wait') await answer;
    else if (answer !== undefined) log(name, answer);
    await rest();
  }
  await time.advanceAsync(60_000);
  await rest();
});

const clear = '\x1b[2J\x1b[H';
const texts = {
  backAtPrompt: `dev@host:~$ clear; claude\r\n${clear}dev@host:~$ `,
  neverTyped: 'Welcome to the shell',
  answered: `dev@host:~$ clear; claude\r\n${clear}hello there`,
  notFound: `dev@host:~$ clear; claude\r\n${clear}sh: claude: not found\r\ndev@host:~$ `,
  nodeNotFound: `C:\\dev>cls & claude\r\n${clear}'"C:\\npm\\\\node_modules\\agent\\bin\\agent.exe"' is not recognized as an internal or external command,\r\noperable program or batch file.\r\n\r\nC:\\dev>`,
  otherNotFound: `C:\\dev>cls & claude\r\n${clear}'starship' is not recognized as an internal or external command,\r\noperable program or batch file.\r\n\r\nC:\\dev>`,
  noSuchFile: 'zsh: exec format error: claude',
  inUse: 'The process cannot access the file because it is being used by another process.',
  denied: 'bash: /x: Permission denied',
  tooLong: 'The command line is too long.',
  empty: '',
};
const allTexts = Object.values(texts);

const at = (milliseconds: number) => START + milliseconds;
const words = <T>(...values: T[]) => values;

const npm = 'C:\\npm\\agent.cmd';
const shimOf = (program: string) => `@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n${program}\r\n`;
const disks: Record<string, Record<string, string>> = {
  nothing: {},
  resolves: { 'C:/npm/agent.cmd': shimOf('"%dp0%\\node_modules\\agent\\bin\\agent.exe"   %*'), 'C:/npm/node_modules/agent/bin/agent.exe': 'MZ', 'C:/bin/node.exe': 'MZ', '/opt/agent/claude': 'x', '/tmp/launch.sh': 'x' },
  gone: { 'C:/npm/agent.cmd': shimOf('"%dp0%\\node_modules\\agent\\bin\\agent.exe"   %*'), 'C:/bin/node.exe': 'MZ' },
  strange: { 'C:/npm/agent.cmd': '@echo off\r\nset NOW=%TIME%\r\npowershell -File agent.ps1 %1 %2\r\n' },
};

const rowOf = (random: Random, isWindows: boolean): Row => {
  const { chance, pick } = random;
  const maybe = <T>(share: number, name: string, values: readonly T[]) => (chance(share) ? { [name]: pick(values) } : {});
  return {
    shell: isWindows ? pick(['cmd.exe', 'C:\\Windows\\System32\\cmd.exe', 'pwsh.exe', 'wsl -d Ubuntu', 'C:\\Program Files\\Git\\bin\\bash.exe']) : pick(['/bin/bash', '/bin/zsh', '/usr/bin/fish', '/opt/my shell']),
    ...maybe(0.9, 'agentName', words('claude', 'codex', 'claude', 'My Agent', '')),
    ...maybe(0.7, 'agentCliVersion', words('2.1.302', '2.1.302 (Claude Code)', 'nonsense', null)),
    ...maybe(0.8, 'agentCliPath', isWindows ? words(npm, npm, 'C:\\npm\\agent', 'C:\\bin\\node.exe', 'agent.ps1', 'C:\\x\\agent.PS1') : words('/opt/agent/claude', 'claude', './claude', '/gone')),
    ...maybe(0.7, 'typedLine', ['clear; claude', 'cls & claude']), ...maybe(0.5, 'typedLineBytes', [0, 13, 8100]), ...maybe(0.5, 'typedRoute', words('typed', 'launcher', 'shim_direct')),
    ...maybe(0.3, 'launcherPath', words('/tmp/launch.sh', '/tmp/none.sh', '')), ...maybe(0.1, 'launcherAtEnd', words('present', 'missing', 'none')),
    ...maybe(0.8, 'startPath', words('board', 'resume', 'retry', 'startup_recovery')), ...maybe(0.1, 'hostId', ['host-a']), ...maybe(0.07, 'cliTarget', [{ kind: 'wsl', distro: 'Ubuntu' }]),
    ...maybe(0.6, 'permissionMode', words('plan', 'acceptEdits', 'strange', null)), ...maybe(0.4, 'accountKind', words('subscription', 'strange', null)),
    ...maybe(0.6, 'hooksRunNode', [true, false]), ...maybe(0.5, 'nodeOnPathAtSpawn', words('yes', 'no', 'login_shell', 'unknown')),
    ...maybe(0.5, 'hookTrust', words('confirmed', 'confirmed', 'not_confirmed', 'no_hooks', null)), ...maybe(0.3, 'folderTrust', words('written', 'unknown', null)), ...maybe(0.3, 'pluginMajor', words('1', '2', 'none')),
    ...maybe(0.8, 'openingPrompt', words('command_line', 'typed', 'none', 'none')), ...maybe(0.4, 'sessionIdCreation', words('ok', 'timeout', 'not_asked')),
    ...maybe(0.5, 'reportsAgentStart', [true]), ...maybe(0.2, 'transient', [true]), ...maybe(0.2, 'hasUserInput', [true]), ...maybe(0.2, 'hasSystemSubmit', [true]),
    ...(chance(0.3) ? { resuming: true, agentSessionId: pick(['conversation', null]) } : {}),
    ...(chance(0.3) ? {
      resumeEvidence: {
        turns: pick(['yes', 'no']), agentReport: pick(['status', 'session_start', 'none']), transcript: pick(['on_disk', 'missing', 'not_reported', 'unknown']), cwd: pick(['same', 'moved', 'unknown']),
        ...maybe(0.5, 'account', words('same', 'changed', 'none')), ...maybe(0.5, 'transcriptFolder', words('cwd', 'other', 'unknown')), ...maybe(0.5, 'transcriptMessages', words('yes', 'no', 'unknown')),
        ...maybe(0.3, 'goneCheck', words('no_path', 'recorded_path', 'error')), ...maybe(0.5, 'previousEnd', words('exited', 'exited_ok', 'paused_user')),
      } as ManagedSession['resumeEvidence'],
    } : {}),
    ...(chance(0.7) ? {
      agentParser: {
        ...maybe(0.15, 'setup', [{ failure: 'login_required', line: 'Log in' }, { failure: 'bad_configuration', line: 'Bad' }]), ...maybe(0.2, 'missing', ['conversation']), ...maybe(0.35, 'screen', words('trust_prompt', 'sign_in')),
        ...maybe(0.6, 'waits', [true]), ...maybe(0.5, 'recordsTurns', [true]),
      } as Agent,
    } : {}),
  } as Row;
};

/** What becomes known of a session up to `now`. */
const evidenceOf = (random: Random, now: number): Row => {
  const { chance, between, pick } = random;
  const some = (share: number, name: string) => (chance(share) ? { [name]: at(between(0, now + 1)) } : {});
  return {
    ...some(0.5, 'firstOutputAt'), ...some(0.5, 'agentOutputAt'), ...some(0.2, 'altScreenEnteredAt'), ...some(0.2, 'agentStartObservedAt'), ...some(0.1, 'agentEndSignaledAt'), ...some(0.25, 'agentHookObservedAt'), ...some(0.2, 'agentHookLineAt'),
    ...some(0.1, 'agentOwnEventAt'), ...some(0.1, 'agentIdReportedAt'), ...some(0.45, 'agentRanAt'), ...some(0.2, 'readyCeilingAt'), ...some(0.3, 'promptObservedAt'), ...some(0.3, 'lastOutputAt'), ...some(0.1, 'launchFailureIdentifiedAt'),
    ...(chance(0.4) ? { agentRanBy: pick(['alt_screen', 'hook', 'synthetic_event', 'session_id'] as const) } : {}),
    ...(chance(0.5) ? { programStatus: { working: pick(['yes', 'no', 'no', 'no_records', 'no_records']), lastScreen: pick(['trust_prompt', 'sign_in', 'startup_dialog', 'done', 'idle', 'working', 'error', 'unknown']) } as ManagedSession['programStatus'] } : {}),
    ...(chance(0.15) ? { launchFailureNoted: true } : {}), ...(chance(0.15) ? { hasUserInput: true } : {}), ...(chance(0.15) ? { hasSystemSubmit: true } : {}),
  };
};
const endOf = (random: Random, now: number): Row => {
  const { chance, pick, between } = random;
  return {
    status: 'exited', exitedAt: at(between(Math.max(0, now - 60_000), now + 1)), exitCode: pick([0, 1, -1, 3221225786, null]),
    ...(chance(0.3) ? { intentionalExit: true, ...(chance(0.6) ? { overrideExitCode: pick([0, 0, 1]) } : {}) } : {}),
  } as Row;
};
const readOf = (random: Random): Read => {
  const { chance, pick } = random;
  if (chance(0.15)) return null;
  return { ...(chance(0.9) ? { text: pick(allTexts) } : {}), ...(chance(0.4) ? { after: pick([7, 311, 1777]) } : {}) };
};
const answersOf = (random: Random, choices: readonly string[]): Answers | undefined => {
  const { chance, pick } = random;
  if (chance(0.2)) return undefined;
  const one = (): [string, number?] => [chance(0.07) ? 'fails' : pick(choices), ...(chance(0.4) ? [pick([13, 911, 2_600, 26_000])] : []) as [number?]];
  return chance(0.5) ? [one()] : [one(), one()];
};
const checksOf = (random: Random): Checks => {
  const store = answersOf(random, ['present', 'absent', 'absent', 'unknown']);
  const login = answersOf(random, ['signed_in', 'signed_in', 'signed_in', 'signed_out', 'unknown']);
  const hookLoad = answersOf(random, ['events', 'setup', 'none', 'replaced', 'unknown']);
  return { ...(store ? { store } : {}), ...(login ? { login } : {}), ...(hookLoad ? { hookLoad } : {}), ...(random.chance(0.5) ? { atFirstPrompt: true } : {}), read: readOf(random) };
};

const networks = [{}, {}, { offline: true }, { lookups: [['ENOTFOUND', 0]] }, { lookups: [['EACCES', 40]] }, { lookups: [[null, 5_000]] }, { offline: 'throws', lookups: [[null, 21], ['ETIMEOUT', 3]] }];
const aroundOf = (random: Random): Step[] => [
  ...(random.chance(0.6) ? [['network', random.pick(networks)] as Step] : []), ...(random.chance(0.7) ? [['gap', random.pick(['no', 'no', 'yes', 'unknown'])] as Step] : []),
];

/** One session whose id is late, or never comes. */
const captureStory = (random: Random, isWindows: boolean): Step[] => {
  const { chance, pick, between } = random;
  const steps: Step[] = [...aroundOf(random), ['opened', 'one'], ['step', 'one', 'spawned'], ['wait', 30_000], ['set', 'one', evidenceOf(random, 30_000)], ['window', 'one', checksOf(random)]];
  let now = 30_000;
  const wait = (milliseconds: number) => { steps.push(['wait', milliseconds]); now += milliseconds; };
  wait(between(1, 20_000));
  if (chance(0.35)) steps.push(['set', 'one', { agentOutputAt: at(now) }], ['line', 'one']);
  wait(between(1, 50_000));
  if (chance(0.4)) steps.push(['set', 'one', evidenceOf(random, now)]);
  if (chance(0.15)) steps.push(['gap', pick(['yes', 'no', null])]);
  const scan = pick(['none', 'pending', 'found', 'empty', 'empty', 'empty', 'dropped', 'failed'] as const);
  if (chance(0.4)) {
    const late = between(0, 4_000);
    steps.push(['settled', 'one', { kind: 'late', capturedAfterMs: now - late, capturedAt: at(now - late), capturedBy: pick(['hook', 'status', 'output', 'filesystem', 'index', 'status_first', 'scrollback']), filesystemScan: scan }, 'running', readOf(random)]);
    // A prompt or a line that was seen just after the id.
    if (chance(0.4)) steps.push(['wait', 700], ['set', 'one', pick([{ promptObservedAt: at(now + 700) }, { agentOutputAt: at(now + 700) }])]);
  } else {
    const isOver = chance(0.55);
    if (isOver) steps.push(['set', 'one', endOf(random, now)]);
    const settledBy = pick(['ceiling', 'ceiling', 'ceiling', 'removed'] as const);
    steps.push(['settled', 'one', { kind: 'never', settledBy, settledAt: at(now), filesystemScan: scan }, settledBy === 'removed' ? pick([null, 'exited']) : isOver ? 'exited' : pick(['running', 'running', 'suspended']), readOf(random)]);
  }
  if (chance(0.05)) steps.push(['quit']);
  if (isWindows && chance(0.1)) steps.push(['delete', 'C:/bin/node.exe']);
  steps.push(['wait', 40_000], ['look', 'one']);
  return steps;
};

/** One session whose start fails, and what comes of the second try. */
const failureStory = (random: Random): Step[] => {
  const { chance, pick, between } = random;
  const steps: Step[] = [...aroundOf(random), ...(chance(0.4) ? [['detected', pick([npm, '/opt/agent/claude'])] as Step] : [])];
  if (chance(0.8)) steps.push(['step', 'one', 'spawned']);
  let now = between(1, 130_000);
  steps.push(['wait', now], ['set', 'one', evidenceOf(random, now)]);
  if (chance(0.3)) steps.push(['set', 'one', endOf(random, now)]);
  if (chance(0.3)) steps.push(['line', 'one']);
  steps.push(['tags', 'one'], ['look', 'one']);
  if (chance(0.6)) {
    steps.push(['launch', 'one', pick(['shell_exit', 'never_started', 'agent_exited', 'abandoned', 'start_stalled']), readOf(random), {
      ...(chance(0.3) ? { extraTags: { ended_by: 'kill', attempt: '3' } } : {}), ...(chance(0.25) ? { onlyWhenIdentified: true } : {}), ...(chance(0.4) ? { agentProcess: [pick(['present', 'absent', 'unknown']), ...(chance(0.5) ? [470] : [])] } : {}), ...(chance(0.3) ? { unwatched: true } : {}),
    }]);
  } else steps.push(['stalled', 'one', readOf(random), chance(0.3)]);
  steps.push(['read', 'one']);
  if (chance(0.5)) {
    steps.push(['retry', 'one']);
    if (chance(0.5)) steps.push(['wait', between(1, 900)]);
    steps.push(['retried', 'one', pick(['made', 'start_failed', 'refused', 'resume_miss', 'stopped'])]);
  }
  if (chance(0.1)) steps.push(['quit']);
  if (chance(0.3)) steps.push(['wait', (now = between(5_000, 20_000))], ['recovered', 'one'], ['recovered', 'one']);
  return steps;
};

type Story = [Record<string, Row>, Step[], Record<string, string>];
const randomStories = (count: number, first: number, isWindows: boolean): Story[] => Array.from({ length: count }, (_, index) => {
  const random = randomOf(first + index);
  const row = rowOf(random, isWindows);
  const files = disks[random.pick(['nothing', 'resolves', 'resolves', 'gone', 'gone', 'strange'])];
  const steps = index % 3 === 2 ? failureStory(random) : captureStory(random, isWindows && 'C:/bin/node.exe' in files);
  // A start on Windows can only have found a file that is there.
  return [{ one: row }, steps, files];
});

const claude: Row = { agentName: 'claude', agentCliVersion: '2.1.302', startPath: 'board', shell: '/bin/bash' };
const captured = (after: number, more: object = {}) => ({ kind: 'late', capturedAfterMs: after, capturedAt: at(after), capturedBy: 'hook', filesystemScan: 'none', ...more });
const never = (after: number, more: object = {}) => ({ kind: 'never', settledBy: 'ceiling', settledAt: at(after), filesystemScan: 'empty', ...more });
const everyRead: Checks = { store: [['absent']], login: [['signed_in']], hookLoad: [['events']], read: { text: texts.answered } };

const madeStories: Story[] = [
  // Once for each kind, agent and attempt.
  [{ a: claude, b: claude, c: { ...claude, startPath: 'retry' }, d: { ...claude, agentName: 'codex' } }, ['a', 'a', 'b', 'c', 'd'].flatMap((id): Step[] => [['launch', id, 'never_started', { text: texts.notFound }], ['wait', 100]]), {}],
  [{ a: claude, b: claude, c: claude }, [['launch', 'a', 'never_started', null], ['launch', 'b', 'never_started', null, { unwatched: true }], ['launch', 'c', 'never_started', null, { unwatched: true }]], {}],
  [{ a: claude }, [['port'], ['port'], ['step', 'a', 'first_output'], ['step', 'a', 'typed_line_ran'], ['step', 'a', 'agent_ran'], ['step', 'a', 'exited'], ['retry', 'a'], ['retried', 'a', 'made'], ['retried', 'a', 'made'], ['wait', 5], ['retried', 'a', 'overtaken']], {}],
  // The latches for late and missing ids, and a pending session that is told of twice.
  [{ a: claude, b: claude, c: claude }, [
    ['window', 'a', everyRead], ['settled', 'a', captured(100_000), 'running'], ['wait', 5_000], ['window', 'b', everyRead], ['settled', 'b', captured(100_000), 'running'], ['wait', 5_000], ['settled', 'b', captured(100_000), 'running'],
    ['window', 'c', everyRead], ['window', 'c', everyRead], ['settled', 'c', never(110_000, { settledBy: 'removed' }), null], ['wait', 5_000], ['window', 'a', everyRead], ['settled', 'a', never(120_000, { settledBy: 'removed' }), null],
  ], {}],
  // A shell that takes its line late gets the whole wait again.
  [{ a: claude }, [
    ['wait', 30_000], ['window', 'a', { ...everyRead, read: { text: texts.neverTyped } }], ['wait', 10_000], ['set', 'a', { agentOutputAt: at(40_000) }], ['line', 'a'], ['line', 'a'], ['wait', 30_001], ['settled', 'a', never(120_000), 'running', null],
  ], {}],
  [{ a: claude }, [['wait', 30_000], ['window', 'a', everyRead], ['set', 'a', { agentOutputAt: at(30_000) }], ['line', 'a'], ['wait', 1_000], ['window', 'a', everyRead], ['wait', 40_000], ['settled', 'a', never(120_000), 'running', null]], {}],
  [{ a: claude }, [['wait', 30_000], ['window', 'a', everyRead], ['set', 'a', { agentOutputAt: at(30_000) }], ['line', 'a'], ['quit'], ['wait', 40_000], ['settled', 'a', never(120_000), 'running', null]], {}],
  // How long a shell takes its line.
  [{ a: claude, b: claude, c: { ...claude, hostId: 'host-a' }, d: { ...claude, startedAt: 'nonsense' } }, [
    ['usual', 'b'], ['set', 'a', { agentOutputAt: at(4_000) }], ['line', 'a'], ['usual', 'a'], ['usual', 'b'], ['usual', 'c'], ['usual', 'd'], ['set', 'a', { agentOutputAt: at(2_000) }], ['line', 'a'], ['wait', 3_999], ['usual', 'b'], ['wait', 1], ['usual', 'b'],
    ['set', 'a', { agentOutputAt: at(119_999) }], ['line', 'a'], ['usual', 'b'], ['set', 'c', { agentOutputAt: at(120_000) }], ['line', 'c'], ['set', 'c', { agentOutputAt: null }], ['usual', 'c'], ['line', 'c'], ['set', 'd', { agentOutputAt: at(1) }], ['line', 'd'], ['tags', 'd'],
    ['stopped', 'b', 'pause'], ['stopped', 'b', 'kill'], ['stopped', 'd', 'quit'],
  ], {}],
  // A terminal nobody typed to, with no id by the end of the wait: an agent that makes its conversation at the first
  // prompt has none to miss, and another agent is reported.
  ...[true, false].map((atFirstPrompt): Story => [{ a: { ...claude, openingPrompt: 'none', transient: true } }, [
    ['opened', 'a'], ['set', 'a', { agentOutputAt: at(1_000), agentRanAt: at(2_000) }], ['wait', 30_000], ['window', 'a', { ...everyRead, store: [['present']], atFirstPrompt }],
    ['wait', 90_000], ['settled', 'a', never(120_000), 'running', { text: texts.answered }],
  ], {}]),
  // The app quits while the end of the output is still being read, so nothing is sent after it.
  ...([
    [{ status: 'exited', exitCode: 1, exitedAt: at(121_000) }, 'exited'], [{ status: 'exited', exitCode: 0, exitedAt: at(121_000), agentRanAt: at(2_000) }, 'exited'], [{}, 'running'],
  ] as Array<[Row, string]>).flatMap(([end, status]) => [texts.notFound, texts.answered].map((text): Story => [{ a: claude }, [
    ['opened', 'a'], ['wait', 30_000], ['window', 'a', everyRead], ['wait', 90_000], ['set', 'a', end], ['settled', 'a', never(120_000), status, { text, after: 5_000 }], ['wait', 1_000], ['quit'], ['wait', 10_000],
  ], {}])),
  // How an id came that nobody noted the way of, and an agent of a session that no longer runs and has no time of its end.
  [{ a: claude }, [['window', 'a', everyRead], ['settled', 'a', captured(100_000, { capturedBy: 'unknown' }), 'running'], ['wait', 5_000]], {}],
  [{ a: claude }, [
    ['opened', 'a'], ['wait', 30_000], ['window', 'a', everyRead], ['wait', 90_000], ['set', 'a', { status: 'suspended', agentRanAt: at(2_000) }], ['settled', 'a', never(120_000), 'suspended', { text: texts.answered }], ['wait', 10_000],
  ], {}],
  // A history view nobody knows.
  [{ a: claude, b: { ...claude, shell: 'wsl -d Ubuntu' }, c: { hostId: 'host-a' }, d: { agentName: 'My Agent', agentCliVersion: 'x' } }, [['history', 'a'], ['history', 'b'], ['history', 'c'], ['history', 'd'], ['history', 'd']], {}],
  // Starts that a quit cut short.
  [{}, [['record', []], ['abandoned'], ['record', Array.from({ length: 10 }, (_, index) => ({ agent: `agent-${index}`, output_class: ['command_not_found', 'login_required', 'nonsense', 'unreadable'][index % 4] }))], ['abandoned'], ['abandoned']], {}],
  ...['nonsense', '{}', '[1, null, "x", [], {}]', '[{"agent":"claude","attempt":2}]', '[{"Agent":"claude"}]', '[{"agent":"C:\\\\x"}, {"agent":""}, {"agent":"ok","output_class":"exec_format","attempt":"2"}]', `[{"agent":"${'x'.repeat(65)}"},{"agent":"${'x'.repeat(64)}"}]`]
    .map((text): Story => [{}, [['abandoned']], { '/config/abandoned.json': text }]),
  // A file that stays is not reported, or every start would tell of it again.
  [{}, [['locked'], ['abandoned'], ['abandoned']], { '/config/abandoned.json': '[{"agent":"claude"}]' }],
  // What an agent may be called.
  [Object.fromEntries(['qwen-code', 'agent2', 'a'.repeat(32), 'a'.repeat(33), '-x', 'Agent'].map((agentName, index) => [`r${index}`, { ...claude, agentName }])), Array.from({ length: 6 }, (_, index): Step => ['tags', `r${index}`]), {}],
  // A second try that worked is told of once.
  [{ a: claude }, [['wait', 5_000], ['recovered', 'a']], {}],
  // No id, and no sign that the agent ran.
  ...([
    [{}, {}], [{}, {}, { store: [['present']] }], [{}, {}, { read: { text: texts.answered } }], [{}, {}, { read: { text: texts.notFound } }], [{}, {}, { read: { text: texts.backAtPrompt } }], [{ reportsAgentStart: true }, {}],
    [{}, { launchFailureIdentifiedAt: at(1) }], [{}, { launchFailureNoted: true }], [{}, { agentOutputAt: at(50_000) }], [{}, {}, {}, 'suspended'], [{}, {}, {}, null],
  ] as Array<[Row, Row, Checks?, (string | null)?]>).map(([row, evidence, checks, status = 'running']): Story => {
    const read = checks?.read ?? { text: texts.neverTyped };
    return [{ a: { ...claude, ...row } }, [['opened', 'a'], ['wait', 30_000], ['window', 'a', { ...everyRead, ...checks, read }], ['wait', 20_000], ['set', 'a', evidence], ['wait', 70_000], ['settled', 'a', never(120_000), status, read]], {}];
  }),
  // After the one report of the agent, another session of it dies at its start, never ran, or is only missing its id.
  ...([
    [{ status: 'exited', exitCode: 1, exitedAt: at(125_000) }, 'exited', texts.notFound], [{ status: 'exited', exitCode: 1, exitedAt: at(125_000) }, 'exited', texts.answered], [{}, 'running', texts.backAtPrompt], [{}, 'running', texts.neverTyped], [{ agentOutputAt: at(121_000) }, 'running', texts.answered],
  ] as Array<[Row, string, string]>).map(([evidence, status, text]): Story => [{ a: claude, b: claude }, [
    ['opened', 'a'], ['wait', 30_000], ['window', 'a', everyRead], ['set', 'a', { agentOutputAt: at(1_000), agentRanAt: at(2_000), promptObservedAt: at(3_000) }], ['wait', 90_000], ['settled', 'a', never(120_000), 'running', { text: texts.answered }], ['wait', 5_000],
    ['window', 'b', { ...everyRead, read: { text } }], ['set', 'b', evidence], ['wait', 5_000], ['settled', 'b', never(130_000), status, { text }],
  ], {}]),
  // What it had printed by the window, after its line and at the end is not the same, or cannot be read any more.
  ...([
    [[{ text: texts.answered }, { text: texts.notFound }], { text: texts.notFound }], [[{ text: texts.notFound }, { text: texts.answered }], { text: texts.answered }], [[{ text: texts.answered }, {}], {}], [[{ text: texts.notFound }, {}], {}], [[{ text: texts.notFound }, null], null], [[{}, { text: texts.answered }], { text: texts.backAtPrompt }],
  ] as Array<[Read[], Read]>).flatMap(([read, last]) => [false, true].map((isLineSeen): Story => [{ a: claude }, [
    ['wait', 30_000], ['window', 'a', { ...everyRead, read }], ['wait', 10_000], ...(isLineSeen ? [['set', 'a', { agentOutputAt: at(40_000) }], ['line', 'a'], ['wait', 31_000]] as Step[] : []), ['settled', 'a', never(120_000), 'running', [last]],
  ], {}])),
  // It ends after the wait for its id was over, and it was removed before or after that.
  ...([[110_000, 'ceiling'], [130_000, 'ceiling'], [110_000, 'removed'], [130_000, 'removed']] as Array<[number, string]>).map(([exited, settledBy]): Story => [{ a: claude }, [
    ['wait', 30_000], ['window', 'a', everyRead], ['wait', 90_000], ['set', 'a', { status: 'exited', exitCode: 0, agentOutputAt: at(5_000), agentRanAt: at(100_000), promptObservedAt: at(101_000), exitedAt: at(exited) }], ['settled', 'a', never(120_000, { settledBy }), settledBy === 'removed' ? null : 'exited', { text: texts.answered }],
  ], {}]),
  // Two sessions of an agent behind a screen their user answers, on a computer that did not run the host, and stalled on one screen.
  [{ a: { ...claude, openingPrompt: 'typed', agentParser: { screen: 'sign_in', waits: true } }, b: { ...claude, openingPrompt: 'typed', agentParser: { screen: 'sign_in', waits: true } }, c: { ...claude, openingPrompt: 'typed', agentParser: { screen: 'trust_prompt', waits: true } } }, ['a', 'b', 'c'].flatMap((id): Step[] => [
    ['window', id, { ...everyRead, read: { text: 'Trust this folder?' } }], ['settled', id, never(120_000), 'running', { text: 'Trust this folder?' }], ['wait', 5_000],
  ]), {}],
  [{ a: claude, b: claude, c: { ...claude, agentName: 'codex' } }, [['gap', 'yes'], ...['a', 'b', 'c'].flatMap((id): Step[] => [['opened', id], ['window', id, everyRead], ['settled', id, captured(100_000), 'running'], ['wait', 5_000]])], {}],
  [{ a: { ...claude, agentParser: { screen: 'sign_in' } }, b: { ...claude, agentParser: { screen: 'sign_in' } }, c: { ...claude, agentParser: { screen: 'trust_prompt' } } }, ['a', 'b', 'c'].flatMap((id): Step[] => [['stalled', id, { text: 'Trust this folder?' }, false], ['wait', 100]]), {}],
  // An id just inside and just outside of the time it has after the first prompt.
  ...[30_000, 30_001].map((after): Story => [{ a: { ...claude, openingPrompt: 'none' } }, [['wait', 30_000], ['window', 'a', everyRead], ['wait', 70_000], ['set', 'a', { promptObservedAt: at(100_000 - after) }], ['settled', 'a', captured(100_000), 'running']], {}]),
  // An agent that ended just inside and just outside of its first minute.
  ...([[70_000, {}], [69_999, {}], [80_000, { intentionalExit: true, overrideExitCode: 0, lastOutputAt: at(10_000) }], [80_000, { intentionalExit: true, overrideExitCode: 0, lastOutputAt: at(9_999) }]] as Array<[number, Row]>).map(([exited, more]): Story => [
    { a: claude }, [['wait', 30_000], ['window', 'a', everyRead], ['wait', 90_000], ['set', 'a', { status: 'exited', exitCode: 0, agentRanAt: at(10_000), exitedAt: at(exited), ...more }], ['settled', 'a', never(120_000), 'exited', { text: texts.answered }]], {},
  ]),
  // An id that comes with the first prompt, twice.
  [{ a: claude, b: claude }, ['a', 'b'].flatMap((id): Step[] => [['window', id, everyRead], ['set', id, { promptObservedAt: at(100_000) }], ['settled', id, captured(100_000), 'running'], ['wait', 5_000]]), {}],
  // The agent's own screen held it back, unless the prompt was there before that screen was read.
  ...[false, true].flatMap((isSeenFirst) => [texts.notFound, 'Trust this folder?'].map((text): Story => {
    const prompt: Step = ['set', 'a', { promptObservedAt: at(29_500) }];
    const window: Step = ['window', 'a', { ...everyRead, read: { text } }];
    return [{ a: { ...claude, openingPrompt: 'typed', agentParser: { screen: 'sign_in' } } }, [['wait', 29_500], ...(isSeenFirst ? [prompt, window] : [window, prompt]), ['wait', 500], ['settled', 'a', captured(30_000), 'running']], {}];
  })),
  // The disk.
  [{ a: { ...claude, agentCliPath: '/opt/agent/claude', launcherPath: '/tmp/launch.sh' } }, [['tags', 'a'], ['detected', '/opt/agent/claude'], ['tags', 'a'], ['write', '/opt/agent/claude', 'another'], ['tags', 'a'], ['delete', '/opt/agent/claude'], ['delete', '/tmp/launch.sh'], ['tags', 'a'], ['detected', '/opt/agent/claude'], ['tags', 'a']], disks.resolves],
  // Nobody is signed in, and the agent ran and drew the screen where its user does that. Its id comes after that, or never.
  ...[captured(100_000), never(120_000)].map((outcome): Story => [{ a: { ...claude, openingPrompt: 'typed', agentParser: { screen: 'sign_in' } } }, [
    ['opened', 'a'], ['set', 'a', { agentOutputAt: at(1_000), agentRanAt: at(2_000) }], ['wait', 30_000], ['window', 'a', { ...everyRead, login: [['signed_out']], read: { text: 'Sign in' } }], ['wait', 90_000], ['settled', 'a', outcome, 'running', { text: 'Sign in' }],
  ], {}]),
];
const script = 'C:\\npm\\agent.ps1';
const windowsStories: Story[] = [
  // A shim that is no batch file.
  ...[disks.nothing, disks.gone, { 'C:/npm/agent.ps1': '& "$basedir/node_modules/agent/bin/agent.exe" $args' }, { 'C:/npm/agent.ps1': '& "$basedir/node_modules/agent/bin/agent.exe" $args', 'C:/npm/node_modules/agent/bin/agent.exe': 'MZ' }].map((disk): Story => [
    { a: { ...claude, shell: 'cmd.exe', agentCliPath: script, typedLine: 'cls & claude' } }, [['launch', 'a', 'agent_exited', { text: texts.nodeNotFound }], ['wait', 50], ['set', 'a', { launchFailureNoted: false }], ['launch', 'a', 'shell_exit', { text: texts.inUse }]], disk,
  ]),
  ...['nothing', 'resolves', 'gone', 'strange'].flatMap((disk) => [npm, 'C:\\npm\\agent', 'C:\\bin\\node.exe'].flatMap((agentCliPath) => ['cmd.exe', 'wsl -d Ubuntu'].map((shell): Story => [
    { a: { ...claude, shell, agentCliPath, typedLine: 'cls & claude', ...(disk === 'strange' ? { adapterEnv: { AGENT_HOME: 'C:\\x' } as never } : {}) } },
    [['classified', 'a', texts.nodeNotFound], ['classified', 'a', texts.otherNotFound], ['launch', 'a', 'agent_exited', { text: texts.nodeNotFound }], ['wait', 50], ['set', 'a', { launchFailureNoted: false }], ['launch', 'a', 'shell_exit', { text: texts.inUse }], ['set', 'a', { launchFailureNoted: false }], ['launch', 'a', 'abandoned', { text: texts.inUse }]],
    disks[disk],
  ]))),
];

const failed = (error: Thrown | string | undefined, more: Partial<Preflight> = {}): Preflight => ({ cause: 'board_move', agent: 'claude', agentCliVersion: '2.1.302', startPath: 'board', ...(error === undefined ? {} : { error }), ...more });
const recordedStack = 'TypeError: secret text\n    at recorded (C:\\Users\\dev\\project\\file.ts:1:2)\n    at recorded (/Users/dev/app/file.ts:3:4)';
const shimDetail = { gaveUp: 'unparsed', shape: 'other', ps1: 'no_program', target: 'missing', targetKind: 'exe', variable: 'pipe', variableName: 'path', launcherArguments: 'numbered', launcherStarts: 'powershell', launcherLines: '1-9' } as BatchShimGiveUpDetail;
const held = (more: object) => ({ method: 'exec', timerLateMs: 0, execQueue: null, held: null, ...more });
const thrown: Array<Thrown | string | undefined> = [
  undefined, 'a text', {}, { name: 'TypeError', message: 'secret text', stack: recordedStack }, { name: 'not a name', code: 'ENOENT' }, { name: '', code: 'lower' }, { code: -4058 }, { code: 12345678901 }, { code: 'E'.repeat(65) }, { name: 'x'.repeat(65) }, { kind: 'abort' }, { stack: 'one line' },
  { kind: 'cwd', message: 'C:\\x\\.kangentic\\worktrees\\1' }, { kind: 'cwd', message: '/home/dev/x', agentName: 'codex' }, { kind: 'too_long' }, { kind: 'too_long', agentName: 'codex' }, { kind: 'shim', detail: shimDetail, agentName: 'codex' }, { kind: 'shim', detail: { gaveUp: 'unreadable' }, refusedFor: 'cmd_operator' },
  { kind: 'user', message: 'secret', stack: recordedStack }, { message: 'wrapped', cause: { kind: 'user' } },
  { kind: 'script', exitCode: 3 }, { kind: 'script', exitCode: 0 }, { kind: 'script', exitCode: -4058, code: 'ENOENT' }, { kind: 'script', exitCode: 3221225786 }, { kind: 'script', signal: 'SIGKILL', timedOut: true }, { kind: 'script', signal: 'SIG kill', timedOut: false }, { message: 'wrapped', cause: { kind: 'script', exitCode: 3 } }, { message: 'wrapped', cause: { kind: 'script', timedOut: true } },
  { kind: 'git', args: ['worktree', 'add'], stderr: 'fatal: not a git repository', exitCode: 128 }, { message: 'wrapped', cause: { kind: 'git', args: ['fetch'], stderr: 'error: unable to create file: Permission denied', exitCode: 1, worktreeLeft: 'partial' } }, { kind: 'git', args: ['status'], stderr: '', worktreeLeft: 'nonsense' },
  ...(['link_stopped', 'link_down', 'no_answer', 'reply_lost'] as const).flatMap((reason): Thrown[] => [{ kind: 'unanswered', reason, wait: { method: 'spawn', waitedMs: 31_000, linkState: 'dropped', hostGap: 'yes', hostTookRequest: 'no' } }, { message: 'wrapped', cause: { kind: 'unanswered', reason, wait: { method: 'write files', waitedMs: 10 } } }]),
  { kind: 'unanswered', reason: 'no_answer' }, { name: 'HostUnreachableError' }, { message: 'wrapped', cause: { name: 'UnsupportedOnHostError' } }, { kind: 'exited' }, { message: 'wrapped', cause: { kind: 'exited' } },
  { kind: 'timeout' }, { kind: 'timeout', facts: held({ held: true }) }, { kind: 'timeout', facts: held({ method: 'two words', timerLateMs: 7_200, held: false, execQueue: { atSend: 0, atTimeout: 1 }, late: [{ outcome: 'late', answeredAfterMs: 35_000 }, 4_321] }) },
  { message: 'wrapped', cause: { kind: 'timeout', facts: held({ timerLateMs: 1_100, execQueue: { atSend: 4, atTimeout: 5 }, late: [{ outcome: 'none', answeredAfterMs: null }, 0] }) } },
];
/** A start that git ended. Its report also says what kind of text git wrote. */
const isOfGit = (error: Thrown | string | undefined): boolean => typeof error === 'object' && (error.kind === 'git' || error.cause?.kind === 'git');
const preflightStoriesOf = (thrown: Array<Thrown | string | undefined>): Story[] => [
  ...thrown.map((error): Story => [{}, [['preflight', 'x', failed(error)], ['wait', 10_000], ['preflight', 'x', failed(error, { cause: 'other' })], ['wait', 10_000]], {}]),
  ...thrown.map((error): Story => [{}, [['preflight', 'x', failed(error, { alreadyCounted: true, agent: null, agentCliVersion: null, startPath: 'retry' })]], {}]),
  ...thrown.map((error): Story => [{}, [['quit'], ['preflight', 'x', failed(error)]], {}]),
];
const preflightStories: Story[] = [
  ...preflightStoriesOf(thrown.filter((error) => !isOfGit(error))),
  // The app quits while a report waits.
  [{}, [['preflight', 'x', failed(thrown[thrown.length - 1])], ['wait', 500], ['quit']], {}],
];

const networkStories: Story[] = ([
  [['asks', 'a'], ['known'], ['wait', 10_000], ['known'], ['wait', 1], ['known'], ['asks', 'b']], [['network', { offline: true }], ['known'], ['asks', 'a'], ['known']], [['network', { offline: 'throws' }], ['asks', 'a']],
  ...['ENOTFOUND', 'EAI_AGAIN', 'EAI_FAIL', 'EAI_NONAME', 'ENODATA', 'ESERVFAIL', 'ETIMEOUT', 'EACCES', '', 'throws'].map((code) => [['network', { lookups: [[code, 25]] }], ['asks', 'a'], ['known'], ['wait', 25], ['asks', 'b'], ['known']]),
  [['network', { lookups: [[null, 100], ['ENOTFOUND', 100]] }], ['asks', 'a'], ['wait', 50], ['asks', 'b'], ['wait', 50], ['asks', 'c'], ['wait', 10_001], ['asks', 'd']],
  // A resolver that hangs holds one thread and no more.
  [['network', { lookups: [[null, 20_000], ['EACCES', 0]] }], ['asks', 'a'], ['wait', 2_999], ['asks', 'b'], ['wait', 1], ['known'], ['wait', 10_001], ['asks', 'c'], ['wait', 5_000], ['asks', 'd'], ['wait', 6_000], ['asks', 'e']],
  [['network', { lookups: [['throws', 0], [null, 0]] }], ['asks', 'a'], ['wait', 10_001], ['asks', 'b']],
] as Step[][]).map((steps) => [{}, steps, {}]);

const files = (_rows: unknown, _steps: unknown, disk: Record<string, string>) => ({ '/config/there': '', ...disk });

const classes = ['other', 'not_read', 'unreadable', 'startup_screen', 'login_required', 'bad_configuration', 'line_too_long', 'command_not_found'] as const;

const stories = { call: launchStory, files, platform: 'linux' as const, inputs: [...madeStories, ...randomStories(240, 1, false)] };
const storiesOnWindows = { call: launchStory, files, platform: 'win32' as const, inputs: [...windowsStories, ...randomStories(240, 1_000, true)] };

/** The report of a launch that never started also says how long it was waited on. */
const LONGER_WAIT = [0, 1, 144, 162, 186, 234, 297, 315];
const LONGER_WAIT_ON_WINDOWS = [45, 111, 123, 150, 225];

/** The report of a launch that stalled also says whether its agent had started. */
const STALLED = [90, 114, 135, 165, 180, 183, 201, 231, 249, 261, 291, 294, 312];
const STALLED_ON_WINDOWS = [30, 36, 39, 48, 51, 75, 84, 96, 99, 102, 108, 117, 126, 129, 147, 174, 177, 192, 195, 204, 213, 216, 222, 255];

const loading = 'Last login: Sat Dec  5 16:58:01 on ttys002\r\nloading nvm...\r\n';
const erased = `${loading}${'\x1b[K\r\n'.repeat(4)}`;
const ASKED = 'Would you like to update the plugins? [Y/n] ';
/** No id came, and what the shell shows at the end says whether the agent ever ran. */
const atCeiling = (text: string, more: Row = {}): Story => [{ a: { ...claude, agentName: 'codex', shell: '/bin/zsh', startPath: 'workflow', ...more } }, [
  ['opened', 'a'], ['set', 'a', { firstOutputAt: at(900), agentHookObservedAt: at(16_000), agentRanAt: at(16_000), agentRanBy: 'synthetic_event' }], ['wait', 30_000], ['window', 'a', { store: [['absent']], login: [['signed_in']], read: [{ text: loading }, { text }] }], ['wait', 90_000],
  ['settled', 'a', never(120_000), 'running', { text }], ['wait', 10_000], ['classified', 'a', text],
], {}];
const stalledStories: Story[] = [
  ...[undefined, 2_000].flatMap((started) => [undefined, null, 'environment', 'settings', 'default'].map((rendererFrom): Story => [
    { a: { ...claude, ...(started === undefined ? {} : { agentStartObservedAt: at(started) }), ...(rendererFrom === undefined ? {} : { rendererFrom }) } as Row }, [['wait', 90_000], ['stalled', 'a', { text: 'an input box nobody knows\r\n' }, false], ['wait', 100]], {},
  ])),
  ...['mcp_approval', 'trust_prompt'].map((screen): Story => [{ a: { ...claude, agentParser: { screen } } as Row }, [['stalled', 'a', { text: 'Trust this folder?' }, false], ['wait', 100]], {}]),
  // A question under rows that were erased, rows with no question after them, and a shell that ran the line.
  ...[`${erased}${ASKED}`, `${erased}something the agent drew\r\n`, loading, `${loading}${ASKED}`, `${loading}\x1b[H\x1b[2J\x1b[3J${ASKED}`].flatMap((text) => [atCeiling(text), atCeiling(text, { shell: '/bin/bash' })]),
  ...['', ASKED].map((rest) => atCeiling(`dev@host:~/project$ clear; codex\r\n\x1b[H\x1b[2J\x1b[3J${rest}`, { shell: '/bin/bash' })),
];

const signs: Row[] = [{}, { agentOutputAt: at(1_000) }, { agentHookObservedAt: at(2_000) }, { agentOutputAt: at(1_000), agentHookObservedAt: at(2_000) }, { agentStartObservedAt: at(2_000) }, { altScreenEnteredAt: at(2_000) }, { agentOwnEventAt: at(2_000) }, { agentRanAt: at(2_000) }];
const typedLine = 'Clear-Host; claude "the prompt of a task"';
const waitedStories: Story[] = [
  ...[119_999, 120_000, 149_999, 150_000, 179_999, 180_000, 239_999, 240_000].map((waited): Story => [{ a: claude }, [['wait', waited], ['launch', 'a', 'never_started', null]], {}]),
  [{ a: { ...claude, startedAt: 'nonsense' } }, [['launch', 'a', 'never_started', null]], {}],
  [{ a: claude }, [['wait', 150_000], ['launch', 'a', 'shell_exit', null]], {}],
  // The last row is known as the typed line by the text that was typed.
  ...[typedLine, undefined].map((typedLineEcho): Story => [{ a: { ...claude, shell: 'pwsh', typedLineEcho } as Row }, [['launch', 'a', 'never_started', { text: 'PS C:\\dev> Clear-Host; claude\r\n"the prompt of a task"' }]], {}]),
  ...[true, false].map((reportsAgentStart): Story => [Object.fromEntries(signs.map((sign, index) => [`r${index}`, { ...claude, ...sign, reportsAgentStart }])), signs.map((_, index): Step => ['owes', `r${index}`]), {}]),
];

const LICENSE = "You have not agreed to the Xcode license agreements. Please run 'sudo xcodebuild -license'.\n";
const git = (stderr: string, more: Partial<Thrown> = {}): Thrown => ({ kind: 'git', args: ['worktree', 'add'], stderr, ...more });
const ofGit = [
  ...thrown.filter(isOfGit),
  ...['fatal: Acme billing\n', 'error: Acme billing\n', 'Acme billing\n', ' \r\n'].flatMap((stderr) => [git(stderr), { message: 'Worktree setup failed', cause: git(stderr) }]),
  // Git runs nothing until the license is accepted. Any other exit 69 is reported.
  ...[LICENSE, 'xcode-select: something else\n'].flatMap((stderr) => [git(stderr, { exitCode: 69 }), { message: 'Worktree setup failed', cause: git(stderr, { exitCode: 69 }) }, { message: `git worktree add a exited with code 69: ${stderr}` }]),
  { message: 'Worktree setup failed', cause: { message: `git worktree add a exited with code 69: ${LICENSE}` } },
  git("fatal: '/p/1' is a missing but locked worktree;\n"),
];

export const startsThatGitEnded = {
  'launch-preflight': { call: launchStory, files, platform: 'linux' as const, inputs: preflightStoriesOf(ofGit) },
};

export const longerWait = {
  'launch-stories': { ...stories, inputs: [...casesAt(stories, LONGER_WAIT).inputs, ...waitedStories, ...casesAt(stories, STALLED).inputs, ...stalledStories] },
  'launch-stories-windows': casesAt(storiesOnWindows, [...LONGER_WAIT_ON_WINDOWS, ...STALLED_ON_WINDOWS]),
};

export const recordings = {
  'launch-stories': casesBesides(stories, [...LONGER_WAIT, ...STALLED]),
  'launch-stories-windows': casesBesides(storiesOnWindows, [...LONGER_WAIT_ON_WINDOWS, ...STALLED_ON_WINDOWS]),
  'launch-preflight': { call: launchStory, files, platform: 'linux' as const, inputs: preflightStories },
  'launch-network': { call: launchStory, files, platform: 'linux' as const, inputs: networkStories },
  'launch-words': {
    call: (shells: string[]) => [
      shells.map(shellLabelOf), classes.map((name) => [isIdentifiedFailureClass(name), isUserSetupFailureClass(name), isLaunchRetryPointless(name)]), LAUNCH_ABANDON_MS,
      preflightTagsOf({ agent: 'claude', startPath: 'retry', place: 'ssh' }),
    ],
    inputs: [[['/bin/bash', 'cmd.exe', 'C:\\x\\PowerShell.EXE', 'nu', '/opt/my shell', 'wsl -d Ubuntu', '', 'dash', 'ksh', 'tcsh']]],
  },
};
