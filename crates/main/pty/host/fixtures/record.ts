import { argsToCommandLine } from 'node-pty/lib/windowsPtyAgent';
import { setAppNapActivitySource, setRunStateSource } from '../../../../../src/main/analytics/run-state-tags';
import {
  cliStopMessage,
  toPtyHostError,
  type HostExecResult,
  type HostProcessInfo,
  type PtyHostCommand,
  type PtyHostDiagnostics,
  type PtyHostEvent,
  type PtyHostMethod,
  type PtyHostRawSpawnResult,
  type PtyHostRequestMap,
  type PtyHostSpawnResult,
  type SeedFrameResult,
} from '../../../../../src/main/pty/host/protocol';
import {
  appMayBeDescheduled,
  isOsSchedulingStall,
  notePtyHostOsSchedulingStall,
  parseRecordedStall,
  resetPtyHostReports,
  stallMayBeOsScheduling,
  type PtyHostHeartbeatStallOutcome,
} from '../../../../../src/main/pty/host/pty-host-report';
import { PtyHostExitedError, PtyHostTimeoutError } from '../../../../../src/main/pty/host/pty-host-request-errors';
import type { AppNapActivityState, ProcessAppNapState } from '../../../../../src/main/platform/app-nap-activity';

/** One call per value, for a function that takes one. */
const each = <Value>(values: Value[]): [Value][] => values.map((value) => [value]);

/** A message is only its shape, which the types of the original give. What is recorded is the JSON of each. */
const shape = <Message>(message: Message): unknown => JSON.parse(JSON.stringify(message));

/** The arguments node-pty quotes, from the rules it follows and what agents and shells are started with. */
const COMMAND_LINES: [string, string | string[]][] = [
  ['cmd.exe', []],
  ['cmd.exe', ''],
  ['C:\\Program Files\\PowerShell\\7\\pwsh.exe', ['-NoLogo', '-NoExit']],
  ['C:\\Program Files\\Git\\bin\\bash.exe', '--login -i'],
  ['"C:\\Program Files\\tool.exe"', ['a']],
  ['wsl.exe', ['-d', 'Ubuntu 24.04', '--', 'bash', '-lc', 'echo "hi there" \\ $HOME']],
  ['a.exe', ['', ' ', '\t', '  ', 'a b', 'a\tb', 'a\nb', 'caf\u00e9 \u{1f600}']],
  ['a.exe', ['"', '""', '"a', 'a"', '"a b"', '"a b', 'a b"', '" "', '"a" b', 'a "b"']],
  ['a.exe', ['\\', '\\\\', 'a\\', 'a b\\', 'a b\\\\', '\\"', '\\\\"', 'a\\b c', 'a\\"b c\\"', '"a b\\"']],
  ['', ['x']],
];

/** Draws whole numbers below a limit, the same ones each time. */
function drawing(state: number): (limit: number) => number {
  return (limit) => {
    state = (state + 0x6d2b79f5) >>> 0;
    let mixed = Math.imul(state ^ (state >>> 15), state | 1);
    mixed ^= mixed + Math.imul(mixed ^ (mixed >>> 7), mixed | 61);
    return ((mixed ^ (mixed >>> 14)) >>> 0) % limit;
  };
}

/** Programs and arguments put together from what the rules of quoting look at. */
function randomCommandLines(samples: number): [string, string | string[]][] {
  const below = drawing(142);
  const parts = ['"', '"', '\\', '\\', ' ', '\t', 'a', 'b.exe', '\n', '%A%', '^', '\u00e9', '\u{1f600}'];
  const text = () => Array.from({ length: below(7) }, () => parts[below(parts.length)]).join('');
  return Array.from({ length: samples }, () => [text(), below(4) ? Array.from({ length: below(4) }, text) : text()]);
}

const COMMANDS: PtyHostCommand[] = [
  { type: 'write', ptyId: 1, data: 'ls\r' },
  { type: 'enqueueWrite', ptyId: 1, data: 'caf\u00e9 \u{1f600}', origin: 'user' },
  { type: 'enqueueWrite', ptyId: 1, data: '', origin: 'system' },
  { type: 'sealUserInput', ptyId: 1 },
  { type: 'resizePty', ptyId: 1, cols: 120, rows: 30 },
  { type: 'resizeBuffer', sessionId: 's1', cols: 120, rows: 30 },
  { type: 'markResized', sessionId: 's1' },
  { type: 'resetTerminalModes', sessionId: 's1', keepInputModes: true },
  { type: 'closeHistoryView', sessionId: 's1' },
  { type: 'kill', ptyId: 1 },
  { type: 'setRendererFocus', rendererId: 3, sessionIds: ['s1', 's2'] },
  { type: 'forgetRenderer', rendererId: 3 },
  { type: 'setTapped', sessionIds: [] },
  { type: 'releaseBackpressure', sessionIds: ['s1'] },
  { type: 'setActivity', sessionId: 's1', activity: 'thinking' },
  { type: 'setActivity', sessionId: 's1', activity: 'permission' },
  { type: 'setAgentSessionIdKnown', sessionId: 's1' },
  { type: 'finalizeTranscript', sessionId: 's1' },
  { type: 'removeSession', sessionId: 's1' },
  { type: 'cancelSpawn', sessionId: 's1' },
  { type: 'initSession', sessionId: 's1', scrollback: 'before\r\n', cols: 80 },
  { type: 'cliSpawn', params: { processId: 7, command: 'node', args: ['a b'], cwd: '/repo', shell: false, env: { PATH: '/bin', A: '1' }, detached: false } },
  {
    type: 'cliSpawn',
    params: {
      processId: 8, command: 'node', args: [], cwd: '/repo', shell: true, env: {}, detached: true, stdio: 'ignore', windowsHide: true, outlivesApp: true,
      stdinFile: '/tmp/in', userCommand: true, windowsVerbatimArguments: true, caller: 'made.ts:1',
    },
  },
  { type: 'cliWrite', processId: 7, data: 'x' },
  { type: 'cliEndInput', processId: 7 },
  { type: 'cliEndInput', processId: 7, data: 'last' },
  { type: 'cliStop', processId: 7 },
  { type: 'cliStop', processId: 7, mode: 'treeNow' },
  { type: 'shutdown' },
  { type: 'shutdown', exitWaitMs: 1300 },
];

const failure = Object.assign(new Error('spawn ENOENT'), { code: 'ENOENT', errno: -2 });
delete failure.stack;

/** Its bytes as a list, which is how the port writes them. A `Uint8Array` has no JSON of its own. */
const cliData = (stream: 'stdout' | 'stderr', bytes: number[]): PtyHostEvent => ({ type: 'cliData', processId: 7, stream, data: bytes as unknown as Uint8Array });

const EVENTS: PtyHostEvent[] = [
  { type: 'exit', ptyId: 1, sessionId: 's1', exitCode: 3221225786, signal: null },
  { type: 'exit', ptyId: 1, sessionId: 's1', exitCode: 0, signal: 15 },
  { type: 'promptDraft', sessionId: 's1', draft: 'fix the', sent: true },
  { type: 'promptDraft', sessionId: 's1', draft: null },
  { type: 'userInput', sessionId: 's1' },
  { type: 'userInput', sessionId: 's1', at: 1767225600000 },
  { type: 'tap', sessionId: 's1', data: 'out', endOffset: 40 },
  { type: 'firstOutput', sessionId: 's1', inAltScreen: false },
  { type: 'agentOutput', sessionId: 's1' },
  { type: 'altScreen', sessionId: 's1', inAltScreen: true },
  { type: 'pasteMode', sessionId: 's1', bracketed: true },
  { type: 'outputSeen', sessionId: 's1', chunks: 12 },
  { type: 'ptyIdle', sessionId: 's1' },
  { type: 'ptyData', sessionId: 's1' },
  { type: 'agentSessionId', sessionId: 's1', capturedId: 'abc' },
  { type: 'streamTelemetry', sessionId: 's1' },
  { type: 'streamTelemetry', sessionId: 's1', usage: { model: { id: 'm', displayName: 'M' } }, events: [{ ts: 5, type: 'idle' }] },
  { type: 'programStatus', sessionId: 's1', facts: { working: 'yes', lastScreen: 'blocked' } },
  { type: 'programStatus', sessionId: 's1', facts: { working: 'no_records', lastScreen: 'unknown' } },
  { type: 'programStatus', sessionId: 's1', facts: { working: 'no', lastScreen: 'startup_dialog' } },
  { type: 'trace', sessionId: 's1', event: 'spawned', ts: 1767225600000 },
  { type: 'trace', sessionId: 's1', event: 'resize', detail: { cols: 80, why: null }, ts: 1.5 },
  { type: 'rawData', ptyId: 2, data: 'x' },
  { type: 'rawExit', ptyId: 2, exitCode: -1, signal: null },
  { type: 'cliSpawned', processId: 7, pid: 4321 },
  { type: 'cliSpawned', processId: 7, pid: null },
  cliData('stdout', [104, 105, 0, 255]),
  cliData('stderr', []),
  { type: 'cliError', processId: 7, error: toPtyHostError(failure) },
  { type: 'cliExit', processId: 7, code: 0, signal: null },
  { type: 'cliExit', processId: 7, code: null, signal: 'SIGKILL' },
  { type: 'cliClose', processId: 7, code: 1, signal: null },
  { type: 'remoteLink', hostId: 'h', state: 'reconnecting', detail: 'dropped' },
  { type: 'remoteLink', hostId: 'h', state: 'stopped', detail: null },
  {
    type: 'remoteSessions', hostId: 'h', lost: ['s2'],
    adoptable: [{ sessionId: 's1', taskId: null, projectId: 'p', pid: 5, alive: true, exitCode: null, wirePtyId: 9, inAltScreen: false }],
  },
  { type: 'hookFile', sessionId: 's1', folder: 'inbox', name: '1.json', content: '{}' },
  { type: 'hookFile', sessionId: 's1', folder: 'requests', name: '2.json', content: '{}', claim: true },
  { type: 'fileChunk', sessionId: 's1', key: 'transcript', offset: 10, reset: false, size: 20, data: 'aGk=' },
  { type: 'handledError', code: 'orphan_cleanup', error: { message: 'x', name: 'TypeError' } },
  { type: 'appNapState', state: 'held' },
];

type RequestCase = { [Method in PtyHostMethod]: [Method, PtyHostRequestMap[Method]['params']] }[PtyHostMethod];
const REQUESTS: RequestCase[] = [
  ['spawn', {
    ptyId: 1, sessionId: 's1', projectId: 'p', agentName: null, transient: true, file: '/bin/zsh', args: ['-l'], cwd: '/repo', env: { A: '1' }, cols: 80, rows: 24,
    carryoverFromSessionId: null, agentSessionIdKnown: false,
  }],
  ['spawn', {
    ptyId: 1, sessionId: 's1', projectId: 'p', agentName: 'claude', transient: false, file: 'pwsh.exe', args: [], cwd: 'C:\\repo', env: {}, cols: 80, rows: 24,
    carryoverFromSessionId: 's0', agentSessionIdKnown: true, exitSequence: ['\u0003', { delayMs: 100 }, '/exit\r'], taskId: 't', sentAtMs: 1767225600000, hostId: 'h',
  }],
  ['getScrollback', { sessionId: 's1', settle: true }],
  ['getScrollbackForRenderer', { sessionId: 's1', settle: false, rendererId: 2, requestId: 9 }],
  ['drainWrites', { ptyId: 1 }],
  ['getPromptDraft', { sessionId: 's1' }],
  ['getSerializedFrame', { sessionId: 's1', settle: true }],
  ['getSeedFrame', { sessionId: 's1', settle: true }],
  ['getSeedFrame', { sessionId: 's1', settle: true, scrollbackLines: 0 }],
  ['getRawScrollback', { sessionId: 's1' }],
  ['getRawScrollback', { sessionId: 's1', ownOutputOnly: true, tailChars: 4000 }],
  ['getOutputPeek', { sessionId: 's1' }],
  ['openHistoryView', { sessionId: 's1' }],
  ['getDiagnostics', {}],
  ['ping', {}],
  ['remote', { op: 'removeHost', hostId: 'h' }],
  ['closeProject', { projectId: 'p' }],
  ['exec', { kind: 'exec', command: 'git status', options: {} }],
  ['exec', { kind: 'execFile', file: 'git', args: ['status'], options: { cwd: '/repo', env: { A: '1' }, timeout: 5000, maxBuffer: 1024, windowsHide: true, killSignal: 'SIGKILL' }, caller: 'made.ts:1' }],
  ['listProcesses', {}],
  ['listProcesses', { shellPid: 12 }],
  ['reapTaggedProcesses', { tasks: [{ taskId: 't', directories: ['/repo'], worktreePath: null }], mainPid: 4, stop: true }],
  ['stopReportedProcess', { pid: 5, startKey: 'k', mainPid: 4 }],
  ['stopReportedProcess', { pid: 5, startKey: '', startedAtMs: 1767225600000, mainPid: 4 }],
  ['checkReportedProcesses', { identities: [{ pid: 5, startKey: 'k' }] }],
  ['probeTaskProcesses', { tasks: [{ taskId: 't', directories: ['/repo'], worktreePath: '/repo/w' }], mainPid: 4, readConnections: true }],
  ['censusHostMemory', { electronPids: [4, 6], agentProcessNames: ['claude'] }],
  ['awaitAgentExit', { taskIds: ['t'] }],
  ['spawnRaw', { ptyId: 2, file: 'cmd.exe', args: '/c "a b"', cwd: 'C:\\', env: {}, cols: 80, rows: 24, name: 'xterm-256color' }],
  ['spawnRaw', { ptyId: 2, file: 'sh', args: ['-c', 'a'], cwd: '/', env: {}, cols: 80, rows: 24, name: 'xterm-256color' }],
  ['appNapSelfCheck', {}],
  ['devArmRoundTripProbe', { durationMs: 1500 }],
  ['devReadRoundTripProbe', {}],
  ['devLagReport', {}],
];

const SPAWN_ANSWERS: PtyHostSpawnResult[] = [
  { ok: true, pid: 77 },
  { ok: false, error: { message: 'Cannot create process, error code: 2', name: 'Error' }, previousScrollback: 'before' },
];
const RAW_SPAWN_ANSWERS: PtyHostRawSpawnResult[] = [{ ok: true, pid: 77 }, { ok: false, error: { message: 'x', name: 'Error', code: 'ENOENT' } }];
const EXEC_ANSWERS: HostExecResult[] = [
  { ok: true, stdout: 'a', stderr: '' },
  { ok: false, error: { message: 'Command failed: git', name: 'Error', exitCode: 128, killed: false, signal: null, stdout: '', stderr: 'fatal', cmd: 'git' } },
  { ok: false, error: { message: 'spawn x ENOENT', name: 'Error', code: 'ENOENT', errno: -2, exitCode: null, killed: true, signal: 'SIGTERM', stdout: '', stderr: '' } },
];
const SEED_FRAMES: SeedFrameResult[] = [{ frame: '\u001b[2J', barrierOffset: 12, settleMs: 40, serializeMs: 1.5 }];
const DIAGNOSTICS: PtyHostDiagnostics[] = [
  { pipeline: [], dimensions: [] },
  {
    pipeline: [{ sessionId: 's1', pendingBytes: 1, scrollbackBytes: 2, paused: true, inFlightBytes: 3 }],
    dimensions: [{ sessionId: 's1', lastCols: 80, lastRows: 24, pendingRepaintAt: null, pendingRepaintStacked: false, inAltScreen: true, geometryChangedAtRingIndex: 5 }],
  },
];
const PROCESS_LISTS: HostProcessInfo[][] = [[], [{ pid: 1, ppid: 0, comm: 'init' }, { pid: 2, ppid: 1, comm: 'node', startedByShell: true }]];

/** Reads with the app focused or not, and App Nap held off or not. */
function withRunState<Answer>(focused: boolean, appNap: AppNapActivityState, read: () => Answer): Answer {
  setRunStateSource({ mainWindow: () => null, appFocused: () => focused });
  setAppNapActivitySource(() => appNap);
  try {
    return read();
  } finally {
    setRunStateSource(null);
    setAppNapActivitySource(null);
  }
}

const APP_NAP: AppNapActivityState[] = ['held', 'none', 'unsupported', 'failed'];
const HOST_APP_NAP: ProcessAppNapState[] = [...APP_NAP, 'unreported'];
const STALL_STATES = [true, false].flatMap((focused) => APP_NAP.flatMap((app) => HOST_APP_NAP.flatMap((host) => [true, false].map((agentWorking) => [focused, app, host, agentWorking] as const))));
const OUTCOMES: PtyHostHeartbeatStallOutcome[] = ['answered', 'host_exited', 'no_answer', 'shutdown'];

/** The lines the log gets for one stall after another. */
function osSchedulingSentences(answers: (number | null)[]): string[] {
  const lines: string[] = [];
  const { info } = console;
  console.info = (line: string) => { lines.push(line); };
  try {
    resetPtyHostReports();
    for (const answeredAfterMs of answers) notePtyHostOsSchedulingStall(answeredAfterMs);
    return lines;
  } finally {
    console.info = info;
  }
}

const STALL = {
  unansweredMs: 11_000, outcome: 'shutdown', answeredAfterMs: null, timerLateMs: 0, inFlight: ['spawn'], stderrTail: '[pty-host] event loop held 5 s in pty:data',
  watchdogLinesBefore: 0, hostAppNapActivity: 'held',
};
const without = (key: keyof typeof STALL): object => Object.fromEntries(Object.entries(STALL).filter(([name]) => name !== key));
const methods = Array.from({ length: 30 }, (_unused, index) => `m${'a'.repeat(index + 1)}`);

export default {
  commands: { call: shape, inputs: each(COMMANDS) },
  events: { call: shape, inputs: each(EVENTS) },
  requests: { call: (method: PtyHostMethod, params: unknown) => [method, shape(params)], inputs: REQUESTS },
  'spawn-answers': { call: shape, inputs: each(SPAWN_ANSWERS) },
  'raw-spawn-answers': { call: shape, inputs: each(RAW_SPAWN_ANSWERS) },
  'exec-answers': { call: shape, inputs: each(EXEC_ANSWERS) },
  'seed-frames': { call: shape, inputs: each(SEED_FRAMES) },
  'host-diagnostics': { call: shape, inputs: each(DIAGNOSTICS) },
  'process-lists': { call: shape, inputs: each(PROCESS_LISTS) },
  'cli-stop-message': { call: cliStopMessage, inputs: [[1, 'tree'], [2, 'treeNow'], [3, 'process']] },
  'request-errors': {
    call: (method: string | null) => {
      const { message, name } = method === null ? new PtyHostExitedError() : new PtyHostTimeoutError(method);
      return { message, name };
    },
    inputs: each([null, 'exec', 'reapTaggedProcesses']),
  },
  'stall-may-be-os-scheduling': {
    call: (focused: boolean, app: AppNapActivityState, host: ProcessAppNapState, agentWorking: boolean) =>
      withRunState(focused, app, () => [stallMayBeOsScheduling(host, agentWorking), appMayBeDescheduled()]),
    inputs: STALL_STATES,
  },
  'is-os-scheduling-stall': {
    call: (outcome: PtyHostHeartbeatStallOutcome, stderrFacts: { newHeldLines: boolean; newNotScheduledLines: boolean }) =>
      withRunState(false, 'held', () => isOsSchedulingStall(outcome, 'held', true, stderrFacts)),
    inputs: OUTCOMES.flatMap((outcome) => [true, false].flatMap((newHeldLines) => [true, false].map((newNotScheduledLines) => [outcome, { newHeldLines, newNotScheduledLines }]))),
  },
  'command-lines': {
    call: argsToCommandLine,
    inputs: COMMAND_LINES,
  },
  'random-command-lines': { call: argsToCommandLine, inputs: randomCommandLines(400) },
  'os-scheduling-sentences': { call: osSchedulingSentences, inputs: each([[11_500, null, 0]]) },
  'parse-recorded-stall': {
    call: parseRecordedStall,
    inputs: each<unknown>([
      STALL, null, 'text', 7, [STALL], {},
      { ...STALL, outcome: 'answered' },
      { ...STALL, answeredAfterMs: 5 },
      without('answeredAfterMs'),
      { ...STALL, unansweredMs: 'eleven' },
      { ...STALL, unansweredMs: 1.5, timerLateMs: 2.25, watchdogLinesBefore: 3 },
      { ...STALL, timerLateMs: -1 },
      { ...STALL, watchdogLinesBefore: null },
      { ...STALL, inFlight: 'spawn' },
      { ...STALL, inFlight: ['spawn', 'C:\\Users\\dev\\fix-acme', 7, '', 'exec1', 'a'.repeat(40), 'a'.repeat(41)] },
      { ...STALL, inFlight: methods },
      { ...STALL, stderrTail: 5 },
      { ...STALL, stderrTail: `START${'x'.repeat(16_384 - 10)}MARKER_END` },
      { ...STALL, hostAppNapActivity: '/private/path' },
      { ...STALL, hostAppNapActivity: 'unsupported', extra: 1 },
      without('hostAppNapActivity'),
      without('stderrTail'),
    ]),
  },
};
