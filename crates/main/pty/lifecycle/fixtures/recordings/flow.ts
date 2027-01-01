import { VirtualTime, settle } from '../../../../activity-engine/tracking/fixtures/record/virtual-time';
import { resetHookNodeForTests } from '../../../../../../src/main/agent/shared/hook-node';
import { resetLaunchReports, shellLabelOf } from '../../../../../../src/main/pty/agent-launch-report';
import { performSpawn, type SpawnFlowContext } from '../../../../../../src/main/pty/lifecycle/session-spawn-flow';
import type { ManagedSession } from '../../../../../../src/main/pty/session-registry';
import type { LiveRefusalSettlement } from '../../../../../../src/main/remote/live-spawn-refusal';
import type { AgentParser, SessionContext, SpawnSessionInput } from '../../../../../../src/shared/types';
import { made, plainRow, type Failure } from './failures';
import { expand, foldAll } from './long-text';

const START = 1_700_000_000_000;

interface Grid { cols: number; rows: number }
interface Seed { id: string; status: ManagedSession['status']; startedAt?: string; projectId?: string; pty?: number; label?: string; namedByUser?: boolean; attached?: boolean }

type Step =
  | ['advance', number]
  | ['exit', number, number, number | null]
  | ['status', string, string]
  | ['intentional', string]
  | ['override', string, number]
  | ['loosePty', string]
  | ['otherPty', string, number]
  | ['removeAtExit', string]
  | ['usage']
  | ['drop', string];

export interface Story {
  input: Record<string, unknown>;
  agent?: 'plain' | 'full';
  rows?: Seed[];
  shell?: string;
  pendingResize?: Grid;
  inherited?: Grid;
  restored?: Grid;
  /** The first question whether the start was cancelled that is answered with yes. */
  cancelledFrom?: number;
  register?: Failure;
  noRelay?: boolean;
  /** What each start in the host answers: the number of its terminal, or why there is none. */
  starts?: Array<number | (Failure & { previousScrollback?: string })>;
  settled?: LiveRefusalSettlement;
  held?: string[];
  scrollback?: string;
  branch?: string;
  pullRequest?: boolean;
  rejoin?: number;
  /** What the agent of `rejoin` was started with. 0.74.0 does not ask. */
  openingText?: string;
  /** The row is paused by whoever hears first that its terminal ended. */
  pausedAtEnd?: boolean;
  steps?: Step[];
}

const agentOf = (kind: Story['agent'], calls: unknown[], contexts: SessionContext[]): AgentParser | undefined => {
  if (!kind) return undefined;
  if (kind === 'plain') return {} as AgentParser;
  return {
    name: 'claude', reportsAgentStart: true, hooksRunNode: true, resumePromptDelivery: 'no-resume', backgroundCommands: {},
    runtime: { statusFile: {}, sessionHistory: {} },
    consoleCloseIsGraceful: () => true,
    takeSpawnHookTrust: () => 'confirmed', takeSpawnFolderTrust: () => 'written', takeSpawnPluginMajor: () => '2',
    configuredModelFromCommand: (command: string) => (command.includes('--model') ? { id: 'model-1', displayName: 'Model 1' } : null),
    remoteSessionFiles: () => ['notes.json'],
    remoteResumeSeed: ({ agentSessionId, sessionDirectory }: { agentSessionId: string; sessionDirectory: string }) => ({ source: `/seeds/${agentSessionId}`, target: sessionDirectory }),
    attachSession: (context: SessionContext) => {
      calls.push(['agent.attachSession', context.sessionId, context.takingBack === true]);
      contexts.push(context);
      return { dispose: () => { calls.push(['agent.dispose', context.sessionId]); } };
    },
    removeHooks: (directory: string, sessionId: string) => { calls.push(['agent.removeHooks', directory, sessionId]); },
  } as unknown as AgentParser;
};

export const story = async (told: Story, _shellLabel: string): Promise<unknown> => {
  const calls: unknown[] = [];
  const contexts: SessionContext[] = [];
  const time = new VirtualTime();
  const restore = time.install();
  const real = { env: { ...process.env }, log: console.log, warn: console.warn, error: console.error };
  for (const name of Object.keys(process.env)) delete process.env[name];
  Object.assign(process.env, { PATH: '/usr/bin', WSLENV: 'OUTER/u', NO_COLOR: '1', USERPROFILE: '/home/dev', HOME: '/home/dev', KANGENTIC_SHELL_ENV: 'off' });
  console.log = (...parts: unknown[]) => { calls.push(parts.map(String).join(' ')); };
  console.warn = console.log;
  console.error = console.log;
  resetLaunchReports();
  resetHookNodeForTests();
  time.advance(START);

  const agent = agentOf(told.agent, calls, contexts);
  const ptyOf = (number: number) => ({
    ptyId: number, pid: null,
    write: (text: string) => { calls.push(['pty.write', number, text]); },
    kill: () => { calls.push(['pty.kill', number]); },
    sealUserInput: () => { calls.push(['pty.sealUserInput', number]); },
  });
  const rows = new Map<string, ManagedSession>();
  const seeded = (told.rows ?? []).map((seed) => ({
    id: seed.id, taskId: 'task-0001', projectId: seed.projectId ?? 'project-1', status: seed.status, startedAt: seed.startedAt ?? '', exitCode: null, cwd: '/project',
    pty: seed.pty === undefined ? null : ptyOf(seed.pty), commandTerminalLabel: seed.label, commandTerminalNamedByUser: seed.namedByUser,
    ...(seed.attached ? { adapterAttachment: { dispose: () => { calls.push(['agent.dispose', seed.id]); } } } : {}),
  }) as unknown as ManagedSession);
  for (const row of seeded) rows.set(row.id, row);
  const exits = new Map<number, (exitCode: number, signal?: number) => void>();
  const starts = [...(told.starts ?? [1])];
  let questions = 0;
  const note = (name: string, answer?: unknown) => (...values: unknown[]) => { calls.push([name, ...values]); return answer; };

  const context = {
    registry: {
      get: (id: string) => rows.get(id), has: (id: string) => rows.has(id),
      listByTaskId: (taskId: string) => [...rows.values()].filter((row) => row.taskId === taskId),
      set: (id: string, row: ManagedSession) => { rows.set(id, row); calls.push(['add', id, plainRow(row)]); },
      delete: (id: string) => { rows.delete(id); calls.push(['delete', id]); },
    },
    host: {
      spawn: async (params: unknown) => {
        calls.push(['host.spawn', params]);
        const start = starts.shift()!;
        return typeof start === 'number' ? { ok: true, pty: ptyOf(start) } : { ok: false, error: made(start), previousScrollback: start.previousScrollback ?? '' };
      },
      onPtyExit: (ptyId: number, listener: (exitCode: number, signal?: number) => void) => { calls.push(['host.onPtyExit', ptyId]); exits.set(ptyId, listener); return { dispose: () => undefined }; },
      post: (command: unknown) => { calls.push(['host', command]); },
      getRawScrollback: async (id: string) => { calls.push(['host.getRawScrollback', id]); if (told.scrollback === undefined) throw new Error('host lost'); return told.scrollback; },
      liveRemotePtys: (hostId: string) => { calls.push(['host.liveRemotePtys', hostId]); return (told.held ?? []).map((sessionId) => ({ sessionId })); },
    },
    telemetry: {
      initSession: (id: string, parser: unknown, active: boolean) => { calls.push(['telemetry.initSession', id, parser !== undefined, active]); },
      removeSession: note('telemetry.removeSession'), setSessionUsage: note('telemetry.setSessionUsage'), emitSessionEnd: note('telemetry.emitSessionEnd'),
      takePendingPushedBranch: note('telemetry.takePendingPushedBranch', told.branch ?? null),
      hasPendingPRCommand: note('telemetry.hasPendingPRCommand', told.pullRequest === true), clearPendingPRCommand: note('telemetry.clearPendingPRCommand'),
    },
    sessionIdManager: {
      init: (id: string, parser: unknown, cwd: string, name: string, known: boolean, cliTarget: unknown) => { calls.push(['ids.init', id, parser !== undefined, cwd, name, known, cliTarget]); },
      removeSession: note('ids.removeSession'), clearDiagnostic: note('ids.clearDiagnostic'), noteExited: note('ids.noteExited'),
    },
    sessionFiles: {
      register: ({ sessionId, statusOutputPath }: { sessionId: string; statusOutputPath: string | null }) => { calls.push(['files.register', sessionId, statusOutputPath]); },
      detachPreservingFiles: note('files.detachPreservingFiles'), removeSession: note('files.removeSession'), detachOnPtyExit: note('files.detachOnPtyExit'),
    },
    statusFileReader: {
      attach: ({ sessionId, statusOutputPath, eventsOutputPath, eventsFromEnd, statusFileHook, wslHookSessionDirectory }: Record<string, unknown>) => { calls.push(['status.attach', sessionId, statusOutputPath, eventsOutputPath, eventsFromEnd === true, statusFileHook !== null, wslHookSessionDirectory]); },
      flushPendingEvents: note('status.flushPendingEvents'),
    },
    sessionHistoryReader: {
      attach: async ({ sessionId, agentSessionId, cwd, agentName, startAtEnd, cliTarget, reportsBackgroundCommands }: Record<string, unknown>) => { calls.push(['history.attach', sessionId, agentSessionId, cwd, agentName, startAtEnd, cliTarget, reportsBackgroundCommands]); },
    },
    sessionQueue: { notifySlotFreed: note('slotFreed') },
    firstOutputTracker: { removeSession: note('firstOutput.removeSession') },
    setBufferCols: note('cols'),
    getShell: async () => { calls.push(['shell']); return told.shell ?? '/bin/bash'; },
    takePendingResize: note('pendingResize', told.pendingResize),
    discardPendingResize: note('discardPendingResize'), forgetSessionGrid: note('forgetGrid'), forgetTranscriptAnchors: note('forgetAnchors'),
    inheritedGrid: (row: ManagedSession) => { calls.push(['inheritedGrid', row.id]); return told.inherited; },
    restoredGrid: ({ cols, rows: height }: Grid) => { calls.push(['restoredGrid', cols, height]); return told.restored; },
    emit: (event: string, id: string, ...values: unknown[]) => { calls.push([event, id, ...(event === 'exit' ? [values[0], values[1] === true] : event === 'session-changed' ? [null] : values)]); },
    loadEarlierRuns: note('earlierRuns'),
    isSpawnCancelled: () => { questions += 1; return told.cancelledFrom !== undefined && questions >= told.cancelledFrom; },
    onSpawnAbandoned: (id: string, exited: Promise<void>) => { calls.push(['abandoned', id]); void exited.then(() => { calls.push(['abandoned terminal ended', id]); }); },
    onPtyExited: note('ptyExited'),
    onLaunchEnded: (row: ManagedSession, ending: unknown) => { calls.push(['launchEnded', row.id, row.status, ending]); if (told.pausedAtEnd) row.status = 'suspended'; },
    ...(told.noRelay ? {} : {
      remoteSessions: {
        register: async ({ place, transcripts, transcriptFiles, launcher, reattach, ...registration }: Record<string, unknown>) => {
          calls.push(['relay.register', { ...registration, home: (place as { home: string }).home, reattach: reattach === true, launcher: launcher ?? null }]);
          if (told.register) throw made(told.register);
        },
        release: async (id: string) => { calls.push(['relay.release', id]); },
      },
    }),
    ...(told.settled ? { liveSpawnRefusal: { settle: async (input: unknown) => { calls.push(['refusal.settle', input]); return told.settled; } } } : {}),
  } as unknown as SpawnFlowContext;

  const input = {
    id: 'session-0001', taskId: 'task-0001', projectId: 'project-1', cwd: '/project', startPath: 'board',
    ...told.input, command: expand((told.input.command as string | undefined) ?? 'claude --resume abc'), ...(agent ? { agentParser: agent } : {}),
  } as unknown as SpawnSessionInput;
  let answer: unknown;
  try {
    try {
      const session = await performSpawn(input, context, told.rejoin === undefined ? undefined : { pty: ptyOf(told.rejoin) as never, openingText: told.openingText } as never);
      answer = session.id;
    } catch (error) {
      const { name, message, agentName } = error as Error & { agentName?: string };
      answer = { name, message, agentName: agentName ?? null };
    }
    calls.push('answered');
    for (const step of told.steps ?? []) {
      switch (step[0]) {
        case 'advance': await time.advanceAsync(step[1]); break;
        case 'exit': exits.get(step[1])!(step[2], step[3] ?? undefined); break;
        case 'status': rows.get(step[1])!.status = step[2] as never; break;
        case 'intentional': rows.get(step[1])!.intentionalExit = true; break;
        case 'override': rows.get(step[1])!.overrideExitCode = step[2]; break;
        case 'loosePty': rows.get(step[1])!.pty = null; break;
        case 'otherPty': rows.get(step[1])!.pty = ptyOf(step[2]) as never; break;
        case 'removeAtExit': rows.get(step[1])!.removeFromHostAtExit = true; break;
        case 'usage': for (const attached of contexts) attached.applyUsage({ model: { id: 'model-2', displayName: 'Model 2' } } as never); break;
        case 'drop': rows.delete(step[1]); break;
      }
      await settle();
    }
    const all = new Set([...seeded, ...rows.values()]);
    const left = [...all].map((row) => [row.id, rows.get(row.id) === row, row.status, row.exitCode, row.pty === null, row.removeFromHostAtExit === true, row.exitedAt ?? null]);
    return foldAll({ answer, calls, rows: left });
  } finally {
    restore();
    for (const name of Object.keys(process.env)) delete process.env[name];
    Object.assign(process.env, real.env);
    Object.assign(console, { log: real.log, warn: real.warn, error: real.error });
  }
};

const SESSION = '/project/.kangentic/sessions/session-0001';
const outputs = { statusOutputPath: `${SESSION}/status.json`, eventsOutputPath: `${SESSION}/events.jsonl` };
const everything = {
  ...outputs, command: 'claude --model model-1 --resume abc', agentName: 'claude', agentCliVersion: '2.1.302', agentCliPath: '/usr/bin/claude', startPath: 'retry', openingPrompt: 'typed', sessionIdCreation: 'ok', mintedAgentSessionId: true,
  resumeEvidence: { turns: 'yes', agentReport: 'none', transcript: 'on_disk', cwd: 'same' }, env: { AGENT_HOME: '/accounts/2', CLAUDE_CODE_NO_FLICKER: '1' }, resuming: true, processTag: 'tag-1', accountId: 'account-2', accountKind: 'folder', permissionMode: 'plan',
  exitSequence: ['\x1b', { delayMs: 50 }, '/exit\r'], agentSessionId: 'agent-1', isolatedSwimlaneId: 'lane-1', cols: 100.7, rows: 40, hasUserInput: true,
};
const ended: Step[] = [['advance', 100], ['exit', 1, 0, null]];
const older: Seed = { id: 'session-0000', status: 'exited', startedAt: '2026-01-01T00:00:00.000Z', projectId: 'project-2' };
const paused: Seed = { id: 'session-000a', status: 'suspended', startedAt: '2026-01-02T00:00:00.000Z', projectId: '', attached: true };
const running: Seed = { id: 'session-000b', status: 'running', startedAt: '2026-01-01T12:00:00.000Z', pty: 9 };
const placeholder: Seed = { id: 'session-0001', status: 'queued', startedAt: '2026-01-03T00:00:00.000Z', label: 'Build', namedByUser: true };
const LONG = 'claude <x*2000>';
const failure = (message: string, more: Partial<Failure> & { previousScrollback?: string } = {}): Failure & { previousScrollback?: string } => ({ name: 'Error', message, ...more });

const ssh = { kind: 'ssh', hostId: 'host-a', home: '/home/dev', shellName: 'zsh', localHome: '/mirror', roots: [{ local: '/project', host: '/srv/api' }], linuxCliPath: 'claude' };
export const remote = { ...outputs, cliTarget: ssh, remote: { hostId: 'host-a', cwd: '/srv/api', shellName: 'zsh' }, env: { AGENT_HOME: '/accounts/2' }, agentName: 'claude' };
export const refusedLive = failure('refused: a live PTY', { code: 'SPAWN_REFUSED_LIVE', previousScrollback: 'kept' });
const farRow: Seed = { ...older, id: 'session-000c' };
const deepRoots = [{ local: '/project', host: `/srv/${'x'.repeat(1_000)}` }];

const posix: Story[] = [
  // Who runs, and what ends with it.
  { input: { command: 'npm test' }, steps: ended },
  { input: {}, agent: 'plain', steps: ended },
  { input: everything, agent: 'full', branch: 'fix/one', pullRequest: true, scrollback: 'https://example.com/pull/1', steps: [['usage'], ...ended, ['usage'], ['drop', 'session-0001'], ['usage']] },
  { input: { ...outputs, agentName: 'claude' }, agent: 'full', pullRequest: true, steps: [['advance', 99], ['exit', 1, 1, 15]] },
  { input: { command: '' }, agent: 'full', steps: ended },
  { input: { ...outputs, statusOutputPath: undefined }, agent: 'full', steps: [['advance', 100]] },
  { input: { ...outputs, eventsOutputPath: undefined }, steps: [['advance', 100]] },
  { input: { statusOutputPath: '', eventsOutputPath: '' }, agent: 'plain' },
  { input: { env: { KANGENTIC_EVENTS_PATH: '/other', KANGENTIC_TASK_ID: 'other' }, eventsOutputPath: outputs.eventsOutputPath } },
  // How it ended.
  ...([[], [['status', 'session-0001', 'suspended']], [['intentional', 'session-0001']], [['override', 'session-0001', 0]], [['override', 'session-0001', 0], ['drop', 'session-0001']]] as Step[][])
    .map((before): Story => ({ input: { command: 'npm test' }, agent: 'full', steps: [['advance', 10], ...before, ['exit', 1, -1073741510, null], ['advance', 200]] })),
  { input: {}, steps: [['advance', 50], ['loosePty', 'session-0001'], ['advance', 200]] },
  // What kind of terminal it is.
  { input: { transient: true, commandTerminalSlot: 'slot-1', commandTerminalBranch: 'main' }, agent: 'full' },
  { input: { seedIdle: true, workflowId: 'workflow-1', designAgentFor: 'task-2', designAgentLastTurnMs: 1_200, hasUserInput: false }, agent: 'full' },
  { input: { seedIdle: false, isolatedSwimlaneId: null, accountId: null, agentSessionId: 'agent-1' }, agent: 'plain' },
  { input: { ...outputs, command: '', shellFor: { kind: 'task', taskId: 'task-0001' }, transient: true, processTag: 'task-0009' }, steps: ended },
  { input: { mintedAgentSessionId: true, agentSessionId: null }, agent: 'full' },
  // The rows of the task.
  { input: {}, rows: [paused, running, older], agent: 'full' },
  { input: {}, rows: [older, placeholder], agent: 'full' },
  { input: {}, rows: [placeholder] },
  { input: {}, rows: [{ ...older, startedAt: '' }, { ...paused, startedAt: '' }] },
  { input: { taskId: '' }, rows: [older] },
  { input: { taskId: 'task-0002' }, rows: [older] },
  { input: {}, rows: [older], inherited: { cols: 90, rows: 20 }, restored: { cols: 70, rows: 10 } },
  // The size.
  { input: { cols: 0, rows: 0 }, rows: [older], inherited: { cols: 90, rows: 20 } },
  { input: { cols: 80, rows: 24 }, pendingResize: { cols: 132, rows: 50 } },
  { input: { cols: 80 }, rows: [older], inherited: { cols: 90, rows: 20 } },
  { input: { restoredGrid: { cols: 70, rows: 10 } }, restored: { cols: 70, rows: 10 } },
  { input: { restoredGrid: { cols: 7, rows: 1 } } },
  // A command that is too long to type.
  { input: { ...outputs, command: LONG }, agent: 'full', steps: ended },
  { input: { command: LONG }, agent: 'plain', steps: ended },
  { input: { ...outputs, command: LONG }, steps: ended },
  { input: { command: 'claude <x*140000>' }, agent: 'full', rows: [running] },
  { input: { command: 'claude <x*140000>', agentName: 'named' }, agent: 'plain' },
  // The folder.
  { input: { cwd: '/gone' }, agent: 'full', rows: [running] },
  { input: { cwd: '/project/.kangentic/worktrees/gone' }, agent: 'plain' },
  { input: { cwd: '/gone', command: 'npm test' }, steps: ended },
  // Ended while it was started, at every point the start looks.
  ...[1, 2, 3, 4, 5].flatMap((cancelledFrom): Story[] => [
    { input: { ...outputs, command: LONG }, agent: 'full', rows: [placeholder, paused], cancelledFrom, steps: [['advance', 200], ...(cancelledFrom === 4 ? [['exit', 1, 0, null] as Step] : [])] },
    { input: { ...outputs, command: LONG }, agent: 'full', rows: [{ ...placeholder, status: 'suspended' }], cancelledFrom },
    { input: { ...outputs, command: LONG }, agent: 'full', cancelledFrom },
  ]),
  { input: {}, cancelledFrom: 2, starts: [failure('posix_spawnp failed.')] },
  // The host starts nothing.
  { input: {}, agent: 'full', rows: [paused], starts: [failure('posix_spawnp failed.', { previousScrollback: 'earlier' })] },
  { input: {}, starts: [failure('File not found: ', { code: 'ENOENT' })] },
  { input: {}, agent: 'plain', starts: [refusedLive] },
  // On a host.
  { input: remote, agent: 'full', steps: ended },
  { input: { ...remote, ...everything, ...outputs }, agent: 'full', rows: [older], steps: ended },
  { input: { ...remote, command: LONG, agentSessionId: 'agent-1' }, agent: 'full', steps: ended },
  { input: { ...remote, command: '' }, steps: ended },
  { input: { ...remote, cwd: '/gone', shell: '/bin/fish' }, agent: 'plain' },
  { input: { ...remote, eventsOutputPath: undefined }, agent: 'plain' },
  { input: { ...remote, command: '', shellFor: { kind: 'task', taskId: 'task-0001' }, transient: true }, steps: ended },
  { input: { ...remote, command: '', shellFor: { kind: 'task', taskId: 'task-0001' }, transient: true }, starts: [failure('refused')] },
  { input: { ...remote, cliTarget: undefined }, agent: 'full', rows: [older] },
  { input: { ...remote, cliTarget: { ...ssh, roots: [] } }, agent: 'full' },
  { input: { ...remote, statusOutputPath: undefined }, agent: 'full' },
  { input: remote, agent: 'full', noRelay: true },
  { input: { ...remote, command: LONG, cliTarget: { ...ssh, roots: deepRoots } }, agent: 'full' },
  { input: { ...remote, command: 'claude <x*140000>' }, agent: 'full' },
  { input: remote, agent: 'full', rows: [older], register: failure('mkdir failed', { code: 'ENOENT' }) },
  { input: remote, agent: 'full', starts: [failure('refused')], rows: [older] },
  ...[1, 2, 3, 4].map((cancelledFrom): Story => ({ input: remote, agent: 'full', rows: [placeholder], cancelledFrom })),
  { input: remote, agent: 'full', cancelledFrom: 4, starts: [failure('refused')] },
  { input: remote, agent: 'full', cancelledFrom: 3, register: failure('mkdir failed') },
  // Taken back from a host.
  { input: { ...remote, agentSessionId: 'agent-1', resuming: true }, agent: 'full', rejoin: 7, rows: [older], steps: [['advance', 300], ['exit', 7, 0, null]] },
  { input: { ...remote, agentSessionId: 'agent-1', command: LONG }, agent: 'full', rejoin: 7, register: failure('host gone') },
  { input: remote, agent: 'full', rejoin: 7, cancelledFrom: 2 },
  { input: remote, agent: 'full', rejoin: 7, cancelledFrom: 3 },
  // The host still has the task's earlier terminal.
  { input: remote, agent: 'full', starts: [refusedLive], rows: [older] },
  { input: { ...remote, taskId: '' }, agent: 'full', starts: [refusedLive], settled: { outcome: 'cleared', ranForMs: 1 } },
  ...(['cleared', 'cleared_by_wait', 'ended_unowned'] as const).map((outcome): Story => ({ input: remote, agent: 'full', starts: [refusedLive, 2], rows: [older], settled: { outcome, ranForMs: 1_200, liveSessionIds: [] } })),
  { input: remote, agent: 'full', starts: [refusedLive, refusedLive], rows: [older, farRow], settled: { outcome: 'cleared', ranForMs: 1_200, liveSessionIds: [] }, held: ['session-000c'], steps: [] },
  { input: remote, agent: 'full', starts: [refusedLive, failure('another')], rows: [older], settled: { outcome: 'cleared', ranForMs: 1_200 } },
  { input: remote, agent: 'full', starts: [refusedLive], rows: [older, farRow, paused], settled: { outcome: 'still_live', ranForMs: 5_100, liveSessionIds: ['session-0000'] }, held: ['session-000c'] },
  { input: remote, agent: 'full', starts: [refusedLive], rows: [older], settled: { outcome: 'could_not_ask', ranForMs: 10 } },
  { input: remote, agent: 'full', starts: [refusedLive], rows: [older], cancelledFrom: 4, settled: { outcome: 'cleared', ranForMs: 10 } },
  // A launcher that cannot be written, because a file is where its folder should be.
  { input: { command: LONG, statusOutputPath: '/project/file/status.json' }, agent: 'full', steps: ended },
  // Removed from the host at its end, unless the session is still listed.
  ...([[], [['drop', 'session-0001']]] as Step[][]).map((dropped): Story => ({ input: {}, agent: 'full', steps: [['removeAtExit', 'session-0001'], ...dropped, ...ended] })),
  { input: {}, agent: 'full', pausedAtEnd: true, steps: ended },
  // Another terminal took the place of the one the line was for.
  { input: {}, steps: [['otherPty', 'session-0001', 9], ['advance', 100]] },
];

const SHIM = 'C:\\tools\\claude.cmd';
const WINDOWS_SESSION = 'C:\\project\\.kangentic\\sessions\\session-0001';
const windowsOutputs = { statusOutputPath: `${WINDOWS_SESSION}\\status.json`, eventsOutputPath: `${WINDOWS_SESSION}\\events.jsonl` };
const wsl = { kind: 'wsl', distro: 'Ubuntu', homeLinux: '/home/dev' };
const shimCommand = `"${SHIM}" -- <x*2000>`;
const settings = { CLAUDE_CODE_NO_FLICKER: '1', CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG: '1', FORCE_HYPERLINK: '1', AGENT_HOME: '/accounts/2', path: 'C:\\own', Gone: 'x' };
const windows: Story[] = [
  ...['pwsh', 'cmd.exe', 'C:\\Program Files\\Git\\bin\\bash.exe', 'wsl -d Ubuntu'].flatMap((shell): Story[] => [
    { input: { cwd: 'C:\\project', ...windowsOutputs, env: settings }, agent: 'full', shell, steps: ended },
    { input: { cwd: 'C:\\project', ...windowsOutputs, env: settings, command: shimCommand, agentName: 'claude' }, agent: 'full', shell, steps: ended },
  ]),
  { input: { cwd: 'C:\\project', shell: 'wsl -d Ubuntu', cliTarget: wsl, ...windowsOutputs, env: { ...settings, WSLENV: 'MINE/p' } }, agent: 'full', steps: ended },
  { input: { cwd: 'C:\\project', shell: 'wsl -d Ubuntu', cliTarget: wsl, env: { AGENT_HOME: '/a' } }, agent: 'full' },
  { input: { cwd: 'C:\\project', shell: 'wsl -d Ubuntu', cliTarget: wsl, ...windowsOutputs }, agent: 'plain' },
  { input: { cwd: 'C:\\project', command: '"C:\\tools\\odd.cmd" -- <x*9000>', ...windowsOutputs }, agent: 'full', shell: 'cmd.exe', rows: [running] },
  // A `.cmd` that is passed by, so the terminal gets what it sets and loses what it unsets.
  ...['pwsh', 'cmd.exe', 'C:\\Program Files\\Git\\bin\\bash.exe', 'wsl -d Ubuntu'].flatMap((shell): Story[] => [
    { input: { cwd: 'C:\\project', ...windowsOutputs, env: settings, command: '"C:\\tools\\setting.cmd" a&b' }, agent: 'full', shell, steps: ended },
    { input: { cwd: 'C:\\project', command: '"C:\\tools\\setting.cmd" a&b' }, agent: 'plain', shell },
  ]),
  // A launcher that is written, and one that cannot be because a file is where its folder should be.
  ...[WINDOWS_SESSION, 'C:\\project\\file'].map((folder): Story => ({
    input: { cwd: 'C:\\project', statusOutputPath: `${folder}\\status.json`, env: settings, command: '"C:\\tools\\setting.cmd" -- <x*7900>' }, agent: 'full', shell: 'cmd.exe', steps: ended,
  })),
  // A folder the shell cannot be started in.
  { input: { cwd: 'C:\\[x]' }, shell: 'pwsh', steps: [['advance', 100], ['advance', 199], ['advance', 1]] },
  { input: { cwd: 'C:\\[x]' }, shell: 'pwsh', steps: [['advance', 100], ['loosePty', 'session-0001'], ['advance', 200]] },
  { input: { cwd: 'C:\\[x]', command: '' }, shell: 'pwsh', steps: [['advance', 400]] },
  { input: { cwd: '\\\\server\\share' }, shell: 'cmd.exe', steps: [['advance', 400]] },
  { input: { cwd: 'C:\\project', ...windowsOutputs, cliTarget: { ...ssh, roots: [{ local: 'C:\\project', host: '/srv/api' }] }, remote: remote.remote, command: LONG }, agent: 'full', steps: ended },
];

const shellLabelled = (stories: Story[], shell: string): Array<[Story, string]> => stories.map((told) => [told, shellLabelOf(told.shell ?? shell)]);

export const recordings = {
  'spawn-flow-linux': {
    call: story,
    platform: 'linux' as const,
    files: { '/project/file': '', '/home/dev/file': '', '/bin/bash': '', [`${SESSION}/status.json`]: 'old', [`${SESSION}/settings.json`]: '{}' },
    inputs: shellLabelled(posix, '/bin/bash'),
  },
  'spawn-flow-win32': {
    call: story,
    platform: 'win32' as const,
    files: {
      'C:\\project\\file': '', 'C:\\[x]\\file': '', '\\\\server\\share\\file': '', [`${WINDOWS_SESSION}\\settings.json`]: '{}',
      [SHIM]: ['@echo off', '"%~dp0claude.exe" %*', ''].join('\r\n'), 'C:\\tools\\claude.exe': '', 'C:\\tools\\odd.cmd': 'exit /b 1\r\n',
      'C:\\tools\\setting.cmd': [
        '@echo off', 'SET "FROM_SHIM=1"', 'SET "agent_home=/shim"', 'SET "NO_COLOR=2"', 'SET "Kangentic_Task_Id=other"', 'SET GONE=', 'SET HOME=', 'SET KANGENTIC_EVENTS_PATH=',
        '"%~dp0claude.exe" %*', '',
      ].join('\r\n'),
    },
    inputs: shellLabelled(windows, 'pwsh'),
  },
};
