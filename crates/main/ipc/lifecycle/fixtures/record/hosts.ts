// A resume that found no conversation, and what the app keeps on a host: its Command Terminals, and its sessions while
// the program there is updated.
import { agentRegistry } from '../../../../../../src/main/agent/agent-registry';
import { placeFromStored } from '../../../../../../src/main/agent/shared/cli-target';
import { endDesignAgentSession } from '../../../../../../src/main/artifacts/design-agent';
import { hasMoveFollowUp, hasPendingMessageDelivery, hasTurnEndGroup } from '../../../../../../src/main/automations/turn-end/turn-end-passes';
import { projectDbs } from '../../../../../../src/main/db/database';
import { CommandTerminalHistoryRepository } from '../../../../../../src/main/db/repositories/command-terminal-history-repository';
import { hasHeldDeliveryPending } from '../../../../../../src/main/held-messages/held-messages';
import { resumeSessionsAfterProgramUpdate } from '../../../../../../src/main/ipc/handlers/projects';
import { pauseTaskSession } from '../../../../../../src/main/ipc/handlers/session-pause';
import { commandTerminalRestartability, endCommandTerminalForRestart } from '../../../../../../src/main/ipc/handlers/transient-sessions';
import { CommandTerminalHistory } from '../../../../../../src/main/ipc/helpers/command-terminal-history';
import { programUpdateSessionDeps } from '../../../../../../src/main/ipc/helpers/program-update-sessions';
import * as terminals from '../../../../../../src/main/ipc/helpers/remote-command-terminals';
// @ts-expect-error The original keeps it to itself. The recorder's bundle has it.
import { launching } from '../../../../../../src/main/ipc/helpers/remote-command-terminals';
import { markResumeMiss } from '../../../../../../src/main/ipc/helpers/resume-miss';
import { withTaskLock } from '../../../../../../src/main/ipc/task-lifecycle-lock';
import { quickSafePoint } from '../../../../../../src/main/pty/agent-safe-point';
import type { EndedTerminal, HeldRemoteSession } from '../../../../../../src/main/remote/program-update';
import { resolveRemoteLaunch } from '../../../../../../src/main/remote/remote-launch';
import { remoteHostReporter } from '../../../../../../src/main/remote/remote-report';
import { isShuttingDown } from '../../../../../../src/main/shutdown-state';
import { getInFlightSpawnProgress } from '../../../../../../src/main/transition-engine/spawn-progress';
import { isUnderWorkflowRecovery } from '../../../../../../src/main/workflows/workflow-recovery-state';
import type { Project, Session, SpawnSessionInput, StoredCliTarget } from '../../../../../../src/shared/types';
import { scenarios, type Call, type Log } from '../../../../automations/fixtures/record/steps';
import { id, row, session as sessionRow, task as taskRow } from '../../../../db/repositories/fixtures/record/harness';
import { session } from './small';
import { contextOf, Fake, openDatabases, replace, reportsTo, type World } from './world';

type HostWorld = World & { files?: Record<string, string> };
interface AgentFacts { starts?: boolean; exitSequence?: unknown[]; remoteCliName?: string }

function app(world: HostWorld, log: Log) {
  const fake = new Fake(world, log);
  openDatabases(world);
  (launching as Set<string>).clear();
  const sessions = () => (fake.quiet('sessions') ?? []) as Session[];
  const sessionManager = {
    launchOutputClass: (sessionId: string) => fake.later('output-class', sessionId),
    getSession: (sessionId: string) => sessions().find((one) => one.id === sessionId),
    getSessionAgentName: (sessionId: string) => (fake.quiet('agent-name', sessionId) ?? undefined) as string | undefined,
    adoptRemoteSession: ({ agentParser, ...input }: SpawnSessionInput & { agentParser?: { name: string } }) => fake.later('adopt', { ...input, parser: agentParser?.name }),
    renameCommandTerminal: (sessionId: string, name: string | null) => { fake.ask('rename', sessionId, name); },
    setCommandTerminalLabel: (sessionId: string, label: string) => { fake.ask('label', sessionId, label); },
    emit: (event: string, ...values: unknown[]) => { fake.ask(event, ...values); },
    liveRemotePtys: (hostId: string) => ((fake.ask('live', hostId) ?? []) as string[]).map((sessionId) => ({ sessionId })),
    readPendingDraft: (sessionId: string) => fake.later('draft', sessionId),
    endCommandTerminal: (sessionId: string) => { fake.ask('end-command-terminal', sessionId); },
    endShellPane: (sessionId: string) => fake.later('end-shell-pane', sessionId),
  };
  const history = new CommandTerminalHistory({
    sessionManager: sessionManager as never,
    getRepository: (projectId: string) => { const db = projectDbs.get(projectId); return db ? new CommandTerminalHistoryRepository(db) : null; },
  } as never);
  const context = contextOf(fake, sessionManager, {
    commandTerminalHistory: history,
    remoteHosting: {
      status: { get: (hostId: string) => ({ state: fake.quiet('host-state', hostId) ?? 'connected' }) },
      hostService: { snapshot: async (hostId: string) => ({ sessions: (await fake.later('snapshot', hostId)) ?? [] }) },
    },
    terminalSubmitScheduler: { hasPending: (taskId: string) => fake.ask('has-keystrokes', taskId) ?? false },
  });
  const agentOf = (name: string) => {
    const facts = fake.quiet('agents', name) as AgentFacts | undefined;
    if (!facts) return undefined;
    return {
      name,
      displayName: name,
      remoteCliName: facts.remoteCliName,
      ...(facts.exitSequence ? { getExitSequence: () => facts.exitSequence } : {}),
      ...(facts.starts ? {
        runtime: {
          statusFile: {
            parseStatus: (raw: string) => { try { return JSON.parse(raw) as object; } catch { return null; } },
          },
        },
      } : {}),
    };
  };
  Object.assign(agentRegistry, { get: agentOf });
  Object.assign(remoteHostReporter, { report: reportsTo(log, 'remote_host') });
  const restore = replace({
    withTaskLock: async (taskId: string, job: () => Promise<unknown>) => {
      await fake.later('lock-task', taskId);
      try {
        return await job();
      } finally {
        log(['unlock-task', taskId]);
      }
    },
    isShuttingDown: () => fake.quiet('shutting-down') ?? false,
    resolveRemoteLaunch: async ({ projectPath, cwd, adapter }: { projectPath: string; cwd: string; adapter: { displayName: string; remoteCliName?: string } }) => {
      const launch = (await fake.later('resolve-launch', projectPath, cwd, adapter.displayName, adapter.remoteCliName ?? null)) as { target: StoredCliTarget; remote: object } | null;
      return launch ? { place: placeFromStored(launch.target), remote: launch.remote } : null;
    },
    quickSafePoint: (_manager: unknown, sessionId: string) => fake.ask('safe-point', sessionId) ?? null,
    hasHeldDeliveryPending: (sessionId: string, taskId: string | null) => fake.ask('has-held', sessionId, taskId) ?? false,
    hasPendingMessageDelivery: (taskId: string) => fake.ask('has-message', taskId) ?? false,
    hasMoveFollowUp: (taskId: string) => fake.ask('has-follow-up', taskId) ?? false,
    hasTurnEndGroup: (taskId: string) => fake.ask('has-group', taskId) ?? false,
    getInFlightSpawnProgress: () => Object.fromEntries(((fake.quiet('starting') ?? []) as string[]).map((taskId) => [taskId, 'Starting'])),
    isUnderWorkflowRecovery: (taskId: string) => fake.ask('under-recovery', taskId) ?? false,
    // It asks whether the session that runs then may still be paused.
    pauseTaskSession: async (_context: unknown, taskId: string, options: { projectId: string; suspendedBy: string; stillEligible: (live: Session) => boolean }) => {
      await fake.later('pause', taskId, options.projectId, options.suspendedBy);
      const live = fake.quiet('live-of-task', taskId) as string | null;
      if (!live) return 'not-live';
      return options.stillEligible(session(live)) ? 'paused' : 'declined';
    },
    commandTerminalRestartability: (_context: unknown, sessionId: string) => fake.ask('restartability', sessionId),
    endCommandTerminalForRestart: (_context: unknown, sessionId: string, stillSafe: () => boolean) => {
      const ended = fake.ask('end-for-restart', sessionId) as string | { accountId: string | null };
      if (typeof ended === 'string') return ended;
      if (!stillSafe()) return 'deferred';
      return { ...ended, startAgain: (changes: object) => fake.later('start-again', changes), giveUp: () => { fake.ask('give-up'); } };
    },
    endDesignAgentSession: (_context: unknown, sessionId: string) => fake.later('end-design-agent', sessionId),
    resumeSessionsAfterProgramUpdate: (_context: unknown, byProject: Map<string, Set<string>>) => fake.later('resume-sessions', byProject),
  }, () => ({
    withTaskLock, isShuttingDown, resolveRemoteLaunch, quickSafePoint, hasHeldDeliveryPending, hasPendingMessageDelivery, hasMoveFollowUp, hasTurnEndGroup, getInFlightSpawnProgress,
    isUnderWorkflowRecovery, pauseTaskSession, commandTerminalRestartability, endCommandTerminalForRestart, endDesignAgentSession, resumeSessionsAfterProgramUpdate,
  }));
  const updates = programUpdateSessionDeps(() => context);
  const stillEligible = () => fake.ask('still-eligible') as boolean;
  const started = new Map<string, () => void>();
  let ended: EndedTerminal | undefined;
  return {
    end: () => {
      restore();
      Reflect.deleteProperty(agentRegistry, 'get');
    },
    now: (name: string, answer: unknown) => { world.answers = { ...world.answers, [name]: answer }; },
    sql: (projectId: string, statement: string) => { projectDbs.get(projectId)!.exec(statement); },
    records: () => projectDbs.get('p')!.prepare('SELECT id, status, launch_failed_at, conversation_missing_at FROM sessions ORDER BY id').all(),
    rows: () => projectDbs.get('p')!.prepare('SELECT * FROM remote_command_terminals ORDER BY slot').all(),
    miss: (sessionId: string, projectId: string) => markResumeMiss(context, { sessionId, taskId: TASK, projectId }),
    start: (input: SpawnSessionInput) => { started.set(String(input.id), terminals.recordRemoteCommandTerminal(input)); },
    'start-over': (sessionId: string) => { started.get(sessionId)!(); },
    'is-launching': (sessionId: string) => terminals.isRemoteCommandTerminalLaunching(sessionId),
    list: (projectId: string) => terminals.listRemoteCommandTerminals(projectId),
    slots: (projectId: string) => terminals.remoteCommandTerminalSlots(projectId),
    conversation: (projectId: string, sessionId: string, agentSessionId: string) => terminals.updateRemoteCommandTerminalConversation(projectId, sessionId, agentSessionId),
    'end-terminal': (projectId: string, sessionId: string) => terminals.endRemoteCommandTerminal(projectId, sessionId),
    'settle-failed': (project: Project, sessionId: string) => terminals.settleFailedRemoteCommandTerminal(context, project, sessionId),
    recover: (project: Project) => terminals.recoverRemoteCommandTerminals(context, project),
    held: (hostId: string) => updates.heldSessions(hostId),
    'is-safe': (held: HeldRemoteSession) => updates.isAtSafePoint(held),
    'is-starting': () => updates.hasStartInFlight(),
    'has-draft': (sessionId: string) => updates.hasFreshDraft(sessionId),
    suspend: (held: HeldRemoteSession) => updates.suspendTask(held, stillEligible),
    'can-restart': (held: HeldRemoteSession) => updates.terminalRestartability(held),
    'end-unused': (held: HeldRemoteSession) => updates.endUnusedTerminal(held),
    'end-shell': (held: HeldRemoteSession) => updates.endShell(held),
    'end-for-update': (held: HeldRemoteSession) => {
      const answer = updates.endTerminal(held, stillEligible);
      if (typeof answer === 'string') return answer;
      ended = answer;
      return 'ended';
    },
    'start-again': () => ended!.startAgain(),
    'give-up': () => ended!.giveUp(),
    'resume-all': (byProject: Array<[string, string[]]>) => updates.resumeTasks(new Map(byProject.map(([project, ids]) => [project, new Set(ids)]))),
  };
}

const throws = (message: string) => ({ $throws: message });
const after = (milliseconds: number, value: unknown = null) => ({ $after: milliseconds, $value: value });
const by = (answers: Record<string, unknown>) => ({ $by: answers });
const now = (name: string, answer: unknown): Call => ['now', name, answer];

const TASK = 'task-1234567890';
const RESUMED = 'resume-1-of-the-task';
const LAUNCHED = 'launch-1-of-the-task';
const CONVERSATION = 'dddddddd-0000-4000-8000-000000000004';
const PROJECTS = [{ id: 'p', path: '/app' }, { id: 'empty', path: '' }, { id: 'nowhere', path: '/nowhere' }];
const HOST: StoredCliTarget = { kind: 'ssh', hostId: 'host', home: '/home/dev', shellName: 'bash', localHome: '', roots: [] };
const record = (recordId: string, hour: number, values: Record<string, unknown> = {}) => sessionRow(recordId, TASK, {
  started_at: `2026-12-01T0${hour}:00:00.000Z`, status: 'suspended', cwd: '/app', session_type: 'claude', agent_session_id: CONVERSATION, ...values,
});
/** A task whose last session was a resume of the one before it. */
const resumed = (answers: Record<string, unknown> = {}, last: Record<string, unknown> = {}, first: Record<string, unknown> = {}, files: Record<string, string> = {}): HostWorld => ({
  projects: PROJECTS,
  sql: { p: [taskRow(TASK, { display_id: 1 }), record(LAUNCHED, 1, first), record(RESUMED, 2, last)], empty: [taskRow(TASK, { display_id: 1, swimlane_id: id(8) }), record(RESUMED, 2)] },
  answers: { 'output-class': 'conversation_missing', 'agent-name': 'claude', agents: by({ claude: { starts: true } }), ...answers },
  files,
});
const miss: Call[] = [['miss', RESUMED, 'p'], ['records']];
const usage = (changes: object = {}, tokens = 0) => JSON.stringify({
  contextWindow: { usedPercentage: 0, usedTokens: tokens, cacheTokens: 0, totalInputTokens: 0, totalOutputTokens: 0, contextWindowSize: 200_000 },
  cost: { totalCostUsd: 0, totalDurationMs: 0 }, model: { id: 'm', displayName: 'M' }, sessionId: CONVERSATION, transcriptPath: '/home/dev/t.jsonl', ...changes,
});
const fileOf = (id: string, name: string, text: string) => ({ [`/app/.kangentic/sessions/${id}/${name}`]: text });
const startOf = (path: string) => `${JSON.stringify({ ts: 1, type: 'session_start', hookContext: JSON.stringify({ transcript_path: path }) })}\n`;
const MISSES: Array<[HostWorld, Call[]]> = [
  // Never a turn.
  [resumed(), miss],
  [resumed({}, {}, {}, fileOf(LAUNCHED, 'status.json', usage())), miss],
  [resumed({}, {}, {}, fileOf(LAUNCHED, 'events.jsonl', startOf('/home/dev/t.jsonl'))), miss],
  // Turns, whose transcript is there, gone, or was never named.
  [resumed({}, {}, { total_output_tokens: 12 }), miss],
  [resumed({}, {}, { total_output_tokens: 12, transcript_path: '/home/dev/t.jsonl' }, { '/home/dev/t.jsonl': '{}' }), miss],
  [resumed({}, {}, { total_output_tokens: 12, transcript_path: '/home/dev/t.jsonl' }, { '/home/dev/other.jsonl': '{}' }), miss],
  [resumed({}, {}, {}, { ...fileOf(LAUNCHED, 'status.json', usage({}, 5)), '/home/dev/other.jsonl': '{}' }), miss],
  [resumed({}, {}, {}, { ...fileOf(LAUNCHED, 'events.jsonl', `${startOf('/home/dev/t.jsonl')}{"ts":2,"type":"prompt"}\n`), '/home/dev/t.jsonl': '{}' }), miss],
  // A turn of another conversation says nothing.
  [resumed({}, {}, { total_output_tokens: 12, agent_session_id: 'another' }), miss],
  // Not a miss.
  ...['other', 'login_required', null, throws('The output cannot be read')].map((answer): [HostWorld, Call[]] => [resumed({ 'output-class': answer }), miss]),
  [{ ...resumed(), sql: { p: [taskRow(TASK, { display_id: 1 }), record(RESUMED, 2), record('newer', 3)] } }, miss],
  [resumed(), [['sql', 'p', 'DELETE FROM sessions'], ...miss]],
  // Nothing to judge it with.
  [resumed({ 'agent-name': null }), miss],
  [resumed({ 'agent-name': '' }), miss],
  [resumed({ 'agent-name': 'gone' }), miss],
  [resumed({}, { agent_session_id: null }), miss],
  [resumed({}, { agent_session_id: '' }), miss],
  [resumed(), [['miss', RESUMED, 'empty']]],
  // The host is asked by the next resume, whatever else is missing.
  [resumed({ 'agent-name': null }, { cli_target: JSON.stringify(HOST) }), miss],
  [resumed({}, { cli_target: 'no target' }), miss],
  // It never fails.
  [resumed(), [['miss', RESUMED, 'broken'], ['miss', RESUMED, 'nowhere']]],
  [resumed(), [['sql', 'p', "CREATE TRIGGER keep BEFORE UPDATE ON sessions BEGIN SELECT RAISE(ABORT, 'The rows are kept'); END"], ...miss]],
  [resumed({ 'output-class': after(5, 'conversation_missing'), 'lock-task': after(5) }), [miss[0], ['tick', 5], ['tick', 5], miss[1]]],
];

const [ONE, TWO, THREE] = [1, 2, 3].map((count) => `${String(count).repeat(8)}-0000-4000-8000-000000000000`);
const remoteProject = (changes: object = {}): Project => ({
  id: 'p', name: 'Project', path: '/app', github_url: null, default_agent: 'claude', default_model: null, default_effort: null, group_id: null, position: 0, last_opened: 't', created_at: 't',
  remote: { hostId: 'host', path: '/home/dev/app' }, ...changes,
}) as Project;
const remote = { hostId: 'host', cwd: '/home/dev/app', shellName: 'bash' };
const input = (id: string, changes: Partial<SpawnSessionInput> = {}): SpawnSessionInput => ({
  id, taskId: `tag-${id.slice(0, 1)}`, projectId: 'p', command: 'claude', cwd: '/app', startPath: 'command_terminal', commandTerminalSlot: `slot-${id.slice(0, 1)}`, agentName: 'claude', remote, ...changes,
}) as SpawnSessionInput;
const alive = (id: string, changes: object = {}) => ({ sessionId: id, taskId: `tag-${id.slice(0, 1)}`, projectId: 'p', pid: 5, alive: true, exitCode: null, wirePtyId: 1, inAltScreen: true, ...changes });
const LAUNCHED_ON: StoredCliTarget = { ...HOST, linuxCliPath: 'claude' };
const launch = { target: LAUNCHED_ON, remote };
const HOSTS = { agents: by({ claude: { remoteCliName: 'claude' }, codex: { exitSequence: ['\x03', { delayMs: 100 }, '/quit\r'] } }), 'resolve-launch': launch };
const onHost = (answers: Record<string, unknown> = {}, statements: string[] = []): HostWorld => ({ projects: PROJECTS, sql: { p: statements }, answers: { ...HOSTS, ...answers } });
/** The rows of a run that is over. */
const kept = (...inputs: SpawnSessionInput[]): Call[] => inputs.flatMap((one): Call[] => [['start', one], ['start-over', String(one.id)]]);
const recover: Call = ['recover', remoteProject()];
const adopted = (id: string, changes: Partial<Session> = {}) => session(id, { taskId: `tag-${id.slice(0, 1)}`, transient: true, ...changes });
const stored = (id: string, changes: object = {}) => row('command_terminal_history', { agent_session_id: id, agent_name: 'claude', cwd: '/app', started_at: '2026-12-01T00:00:00.000Z', updated_at: '2026-12-01T00:00:03.000Z', ...changes });
const TERMINALS: Array<[HostWorld, Call[]]> = [
  // The rows.
  [onHost(), [
    ['start', input(ONE, { remote: undefined })], ['is-launching', ONE], ['start', input(ONE)], ['is-launching', ONE], ['start-over', ONE], ['is-launching', ONE],
    ['start', input(TWO, { agentSessionId: CONVERSATION, commandTerminalBranch: 'main', permissionMode: 'plan', hasUserInput: true, cols: 80, rows: 24, restoredGrid: { cols: 120, rows: 40 } })],
    ['start', input(THREE, { cols: 80, rows: 24, hasUserInput: false })], ['rows'], ['list', 'p'], ['slots', 'p'], ['list', 'gone'], ['slots', 'gone'],
    ['conversation', 'p', ONE, 'moved'], ['conversation', 'gone', ONE, 'moved'], ['end-terminal', 'gone', TWO], ['end-terminal', 'p', TWO], ['rows'],
  ]],
  [onHost(), [
    ['start', input('', {})], ['start', input(ONE, { id: undefined })], ['start', input(ONE, { commandTerminalSlot: undefined })], ['start', input(ONE, { commandTerminalSlot: null })], ['start', input(ONE, { commandTerminalSlot: '' })],
    ['start', input(ONE, { commandTerminalSlot: 'a slot' })], ['start', input(ONE, { agentName: undefined })], ['start', input(ONE, { agentName: '' })], ['start', input(ONE, { projectId: 'nowhere' })], ['rows'],
    ['start', input(ONE)], ['start', input(TWO, { commandTerminalSlot: 'slot-1' })], ['is-launching', TWO], ['rows'],
  ]],
  // A start that got no answer.
  [onHost({ snapshot: { $each: [[alive(ONE)], [alive(ONE, { alive: false }), alive(TWO)], [], throws('The link is down')] } }), [
    ...kept(input(ONE), input(TWO)), ['settle-failed', remoteProject(), ONE], ['rows'], ['settle-failed', remoteProject(), ONE], ['rows'], ['settle-failed', remoteProject(), TWO], ['rows'], ['settle-failed', remoteProject(), TWO],
  ]],
  // No host to ask.
  [onHost(), [
    ...kept(input(ONE)),
    ...[remoteProject({ remote: null }), remoteProject({ remote: undefined }), remoteProject({ remote: { hostId: '', path: '/' } })].flatMap((one): Call[] => [['settle-failed', one, ONE], ['recover', one]]),
    now('host-state', 'connecting'), ['settle-failed', remoteProject(), ONE], recover, now('host-state', 'connected'), now('shutting-down', true), ['settle-failed', remoteProject(), ONE], recover, ['rows'],
  ]],
  // Taken back.
  [onHost({ snapshot: [alive(ONE)], adopt: adopted(ONE) }), [...kept(input(ONE)), recover, ['rows'], now('sessions', [adopted(ONE)]), recover]],
  [onHost({ snapshot: [alive(TWO)], adopt: adopted(TWO, { agentSessionId: 'from-the-start' }) }), [
    ...kept(input(TWO, { agentName: 'codex', agentSessionId: CONVERSATION, commandTerminalBranch: 'main', permissionMode: 'plan', hasUserInput: true, cols: 80, rows: 24 })), recover, ['rows'],
  ]],
  ...([
    { label: 'Named', named_by_user: 1, touched_at: '2026-12-01T00:00:01.000Z', last_pty_cols: 100, last_pty_rows: 30 }, { label: null, named_by_user: 1, last_pty_cols: 100 }, { label: 'Found', touched_at: '', last_pty_cols: 0 },
    { label: '' }, { label: null },
  ] as object[]).map((changes): [HostWorld, Call[]] => [
    onHost({ snapshot: [alive(ONE)], adopt: adopted(ONE, { agentSessionId: 'from-the-start' }) }, [stored(CONVERSATION, changes)]),
    [...kept(input(ONE, { agentSessionId: CONVERSATION, cols: 80, rows: 24 })), recover],
  ]),
  // The id it has by now, before the one it was taken back with.
  [onHost({ snapshot: after(5, [alive(ONE)]), adopt: after(5, adopted(ONE, { agentSessionId: 'from-the-start' })) }), [...kept(input(ONE)), recover, ['tick', 5], now('sessions', [adopted(ONE, { agentSessionId: 'by-now' })]), ['tick', 5]]],
  [onHost({ snapshot: [alive(ONE)], adopt: adopted(ONE, { agentSessionId: '' }) }), [...kept(input(ONE)), recover]],
  // Not taken back: the host decides.
  [onHost({ snapshot: { $each: [[alive(ONE)], [alive(ONE)], [alive(ONE)], [alive(ONE, { alive: false })], []] } }), [...kept(input(ONE)), recover, ['rows'], recover, ['rows'], recover]],
  // Not on the host any more, and another one's.
  [onHost({ snapshot: [alive(ONE, { alive: false }), alive(TWO, { projectId: 'other' }), alive(THREE, { taskId: 'another' })] }), [...kept(input(ONE), input(TWO), input(THREE)), recover, ['rows']]],
  [onHost({ snapshot: [alive(ONE, { taskId: null })] }), [...kept(input(ONE)), recover, ['rows']]],
  // It can never come back.
  [onHost({ snapshot: [alive(ONE)] }), [...kept(input(ONE, { agentName: 'gone' })), recover, ['rows']]],
  [onHost({ snapshot: [alive(ONE)] }), [...kept(input(ONE)), ['sql', 'p', "UPDATE remote_command_terminals SET slot = 'a slot'"], recover, ['rows']]],
  ...[null, { target: LAUNCHED_ON, remote: { ...remote, hostId: 'other' } }, { target: LAUNCHED_ON, remote: { ...remote, cwd: '/home/dev/moved' } }].map((answer): [HostWorld, Call[]] => [
    onHost({ snapshot: [alive(ONE)], 'resolve-launch': answer }), [...kept(input(ONE)), recover, ['rows']],
  ]),
  // Another host's row, one that is starting, and one that runs here.
  [onHost({ sessions: [adopted(THREE)] }), [...kept(input(ONE, { remote: { ...remote, hostId: 'other' } }), input(THREE)), ['start', input(TWO)], recover, ['rows']]],
  // One look for who asks meanwhile.
  [onHost({ snapshot: after(5, [alive(ONE)]), adopt: after(5, adopted(ONE)) }), [...kept(input(ONE)), recover, recover, ['tick', 5], recover, ['tick', 5], now('sessions', [adopted(ONE)]), recover]],
  // What fails.
  [onHost({ snapshot: throws('The link is down') }), [...kept(input(ONE)), recover, ['rows'], now('snapshot', [alive(ONE)]), now('adopt', adopted(ONE)), recover]],
  [onHost({ snapshot: [alive(ONE), alive(TWO)], adopt: { $each: [throws('The rebind failed'), adopted(TWO)] } }), [...kept(input(ONE), input(TWO)), recover, ['rows']]],
  [onHost({ snapshot: { $each: [[alive(ONE)], throws('The link is down')] }, 'resolve-launch': { $each: [throws('The host is gone'), launch] } }), [...kept(input(ONE)), recover, now('snapshot', { $each: [[alive(ONE)], throws('The link is down')] }), recover, ['rows']]],
  [onHost({ snapshot: [] }), [...kept(input(ONE)), ['sql', 'p', "CREATE TRIGGER keep BEFORE DELETE ON remote_command_terminals BEGIN SELECT RAISE(ABORT, 'The rows are kept'); END"], recover, ['settle-failed', remoteProject(), ONE], ['rows']]],
  [onHost(), [['recover', remoteProject({ id: 'nowhere' })], ['recover', remoteProject({ id: 'gone' })]]],
  // The app quits.
  [onHost({ snapshot: after(5, [alive(ONE)]) }), [...kept(input(ONE)), recover, now('shutting-down', true), ['tick', 5], ['rows']]],
  [onHost({ snapshot: [alive(ONE), alive(TWO)], 'resolve-launch': after(5, null) }), [...kept(input(ONE), input(TWO)), recover, now('shutting-down', true), ['tick', 5], ['rows']]],
];

const held = (kind: HeldRemoteSession['kind'], changes: Partial<HeldRemoteSession> = {}): HeldRemoteSession => ({ sessionId: 's', taskId: 't', projectId: 'p', kind, ...changes });
const safe: Call = ['is-safe', held('task')];
const idle = (answers: Record<string, unknown> = {}): HostWorld => ({ answers: { 'safe-point': 'idle', ...answers } });
const UPDATES: Array<[HostWorld, Call[]]> = [
  [{ answers: { live: by({ host: ['task', 'gone', 'shell', 'design', 'terminal', 'workflow', 'plain'] }), sessions: [
    session('task'), session('shell', { shellFor: { kind: 'task', taskId: 't' }, transient: true }), session('design', { designAgentFor: 't', transient: true }),
    session('terminal', { transient: true, commandTerminalSlot: 'slot-1' }), session('workflow', { transient: true, workflowId: 'w' }), session('plain', { transient: true }),
  ] } }, [['held', 'host'], ['held', 'other']]],
  [idle(), [safe, ['is-safe', held('shell')], ['is-safe', held('command-terminal')], ['is-safe', held('workflow')], ['is-safe', held('task', { taskId: null })], ['is-safe', held('task', { taskId: '' })]]],
  [idle({ 'safe-point': 'mid-turn' }), [safe, ['is-safe', held('shell')], now('safe-point', null), safe]],
  [idle({ 'has-held': true }), [safe, ['is-safe', held('command-terminal')]]],
  ...['has-message', 'has-keystrokes', 'has-follow-up', 'has-group', 'under-recovery'].map((name): [HostWorld, Call[]] => [idle({ [name]: true }), [safe, ['is-safe', held('command-terminal')]]]),
  [idle({ starting: ['t'] }), [safe, ['is-safe', held('command-terminal')], ['is-starting'], now('starting', ['other']), safe, ['is-starting'], now('starting', []), ['is-starting']]],
  [{ answers: { draft: { $each: [null, '', ' \n\t\u00a0', ' word ', throws('The screen cannot be read')] } } }, Array.from({ length: 5 }, (): Call => ['has-draft', 's'])],
  [{ answers: { 'live-of-task': { $each: ['s', 's', 'another', null, 's'] }, 'still-eligible': { $each: [true, false, throws('The host is gone')] } } }, [
    ...Array.from({ length: 5 }, (): Call => ['suspend', held('task')]), ['suspend', held('task', { taskId: null })], ['suspend', held('task', { taskId: '' })], now('pause', throws('It cannot be paused')), ['suspend', held('task')],
  ]],
  [{ answers: { restartability: { $each: ['restart', 'unused', 'unresumable'] } } }, [
    ...Array.from({ length: 3 }, (): Call => ['can-restart', held('command-terminal')]), ['end-unused', held('command-terminal')],
  ]],
  [{ answers: { sessions: [session('design', { designAgentFor: 't', transient: true }), session('shell', { shellFor: { kind: 'task', taskId: 't' }, transient: true })] } }, [
    ...['design', 'shell', 'gone'].map((sessionId): Call => ['end-shell', held('shell', { sessionId })]), now('end-shell-pane', throws('The shell stays')), ['end-shell', held('shell')],
  ]],
  [{ answers: { 'end-for-restart': { $each: ['failed', 'deferred', { accountId: 'work' }, { accountId: '' }, { accountId: null }] }, 'still-eligible': { $each: [false, throws('The host is gone'), true] } } }, [
    ...Array.from({ length: 5 }, (): Call => ['end-for-update', held('command-terminal')]), ['start-again'], ['give-up'],
    ...[{ accountId: 'work' }, { accountId: '' }].flatMap((answer): Call[] => [now('end-for-restart', answer), ['end-for-update', held('command-terminal')], ['start-again']]), now('start-again', throws('It does not start')), ['start-again'],
  ]],
  [{ answers: {} }, [['resume-all', [['p', ['a', 'b']], ['q', ['c']]]], now('resume-sessions', throws('They cannot be resumed')), ['resume-all', []]]],
];

const recorded = (inputs: Array<[HostWorld, Call[]]>) => ({ ...scenarios(app, inputs), files: (world: HostWorld) => world.files ?? {}, platform: 'linux' });

export default {
  'resume-misses': recorded(MISSES),
  'remote-command-terminals': recorded(TERMINALS),
  'program-update-sessions': recorded(UPDATES),
};
