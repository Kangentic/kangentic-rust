// A Command Terminal's conversations, its browser and what its agent leaves running.
import { stopBackgroundSessionOnAccount } from '../../../../../../src/main/accounts/account-background-stop';
import { agentRegistry } from '../../../../../../src/main/agent/agent-registry';
import { placeFromStored } from '../../../../../../src/main/agent/shared/cli-target';
import { discardAnnotationDraft } from '../../../../../../src/main/browser/annotation-drafts';
import { destroyLanesForTask } from '../../../../../../src/main/browser/browser-lane-manager';
import { clearBrowserPaneReason } from '../../../../../../src/main/browser/browser-pane-reason';
import { browserPaneRegistry } from '../../../../../../src/main/browser/browser-pane-registry';
import { browserUrlStore } from '../../../../../../src/main/browser/browser-url-store';
import { commandTerminalBrowserStore } from '../../../../../../src/main/browser/command-terminal-browser-store';
import { releaseThrottlesForSession } from '../../../../../../src/main/browser/throttle';
import { releaseViewportOverridesForSession } from '../../../../../../src/main/browser/viewport-override';
import { projectDbs } from '../../../../../../src/main/db/database';
import { CommandTerminalHistoryRepository } from '../../../../../../src/main/db/repositories/command-terminal-history-repository';
import * as background from '../../../../../../src/main/ipc/helpers/command-terminal-background-session';
import * as browser from '../../../../../../src/main/ipc/helpers/command-terminal-browser';
import { CommandTerminalHistory, firstPromptLine } from '../../../../../../src/main/ipc/helpers/command-terminal-history';
import { CommandTerminalLeftoverReaper } from '../../../../../../src/main/ipc/helpers/command-terminal-leftovers';
import { popOutWindowManager } from '../../../../../../src/main/pop-out/pop-out-window-manager';
import { broadcast } from '../../../../../../src/main/pop-out/window-broadcast';
import { TaskReapReportHold } from '../../../../../../src/main/pty/task-reap-failure-report';
import { endCommandTerminalShellPane } from '../../../../../../src/main/shell-pane/shell-pane-service';
import { isShuttingDown } from '../../../../../../src/main/shutdown-state';
import type { Session, StoredCliTarget } from '../../../../../../src/shared/types';
import { scenarios, type Call, type Log } from '../../../../automations/fixtures/record/steps';
import { row, session as sessionRow, task as taskRow } from '../../../../db/repositories/fixtures/record/harness';
import { session } from './small';
import { closeDatabase, contextOf, Fake, openDatabases, replace, type World } from './world';

type Listener = (...values: unknown[]) => void;
interface AgentFacts { background?: boolean; stops?: boolean; resumes?: boolean }

function app(world: World, log: Log) {
  const fake = new Fake(world, log);
  openDatabases(world);
  const listeners = new Map<string, Set<Listener>>();
  const listenersOf = (event: string) => {
    if (!listeners.has(event)) listeners.set(event, new Set());
    return listeners.get(event)!;
  };
  const emit = (event: string, ...values: unknown[]) => { for (const listener of [...listenersOf(event)]) listener(...values); };
  const sessions = () => (fake.quiet('sessions') ?? []) as Session[];
  const sessionManager = {
    on: (event: string, listener: Listener) => { listenersOf(event).add(listener); },
    off: (event: string, listener: Listener) => { listenersOf(event).delete(listener); },
    listSessions: sessions,
    getSession: (sessionId: string) => sessions().find((one) => one.id === sessionId),
    getSessionAgentName: (sessionId: string) => (fake.quiet('agent-name', sessionId) ?? undefined) as string | undefined,
    getSessionCliTarget: (sessionId: string) => (fake.quiet('cli-target', sessionId) ?? null) as StoredCliTarget | null,
    getSessionHomeAccountId: (sessionId: string) => (fake.quiet('home-account', sessionId) ?? null) as string | null,
    findLiveCommandTerminalSession: (projectId: string, slot: string) => sessions().find((one) => one.projectId === projectId && one.commandTerminalSlot === slot && one.status === 'running'),
  };
  const context = contextOf(fake, sessionManager, {
    configManager: { getEffectiveConfig: (path: string) => { fake.ask('effective-config', path); return { agent: { cliPaths: fake.quiet('cli-paths') ?? {} } }; } },
  });
  const placeName = (place: { kind: string } | null) => (place ? [place.kind, 'distro' in place ? place.distro : null] : null);
  const agentOf = (name: string) => {
    const facts = fake.quiet('agents', name) as AgentFacts | undefined;
    if (!facts) return undefined;
    type Asked = { agentSessionId: string; cwd: string; place: { kind: string } | null };
    return {
      name,
      detect: (override: string | null) => fake.later('detect', override),
      ...(facts.background ? { backgroundSessionOf: ({ agentSessionId, cwd, place }: Asked) => fake.later('background-of', agentSessionId, cwd, placeName(place)) } : {}),
      ...(facts.stops ? { stopBackgroundSession: () => {} } : {}),
      ...(facts.resumes ? { resolveResumableSessionId: ({ agentSessionId, cwd, place }: Asked) => fake.later('resumable', agentSessionId, cwd, placeName(place)) } : {}),
    };
  };
  Object.assign(agentRegistry, { get: agentOf });
  Object.assign(browserPaneRegistry, {
    getByTaskId: (owner: string, projectId: string) => fake.ask('panes', owner, projectId) ?? [],
    markDeliberateClose: (handles: string[]) => { fake.ask('deliberate-close', handles); },
    forgetIdleClose: (owner: string) => { fake.ask('forget-idle-close', owner); },
  });
  Object.assign(browserUrlStore, { clear: (projectPath: string, owner: string) => { fake.ask('clear-address', projectPath, owner); } });
  Object.assign(commandTerminalBrowserStore, { clear: (projectPath: string, slot: string) => { fake.ask('clear-layout', projectPath, slot); } });
  Object.assign(popOutWindowManager, {
    has: (kind: string, { projectId, taskId }: { projectId: string; taskId: string }) => fake.ask('has-pop-out', kind, projectId, taskId) ?? false,
    close: (kind: string, { projectId, taskId }: { projectId: string; taskId: string }) => { fake.ask('close-pop-out', kind, projectId, taskId); },
  });
  const settle = TaskReapReportHold.prototype.settle;
  Object.assign(TaskReapReportHold.prototype, { settle: (outcome: string) => { fake.ask('settle', outcome); } });
  const restore = replace({
    stopBackgroundSessionOnAccount: (adapter: { name: string }, stop: { agentSessionId: string; cliPath: string }, accountId?: string | null) =>
      fake.later('stop-background', adapter.name, stop.agentSessionId, stop.cliPath, accountId ?? null),
    destroyLanesForTask: (owner: string) => { fake.ask('destroy-lanes', owner); return 0; },
    clearBrowserPaneReason: (owner: string) => { fake.ask('clear-reason', owner); },
    releaseViewportOverridesForSession: (sessionId: string) => fake.later('release-viewports', sessionId),
    releaseThrottlesForSession: (sessionId: string) => fake.later('release-throttles', sessionId),
    discardAnnotationDraft: (projectPath: string, owner: string, { retire }: { retire: boolean }) => fake.later('discard-draft', projectPath, owner, retire),
    broadcast: (_window: unknown, channel: string, ...values: unknown[]) => { fake.ask('broadcast', channel, ...values); },
    endCommandTerminalShellPane: (_context: unknown, projectId: string, slot: string) => fake.later('end-terminal-shell', projectId, slot),
    isShuttingDown: () => fake.quiet('shutting-down') ?? false,
  }, () => ({
    stopBackgroundSessionOnAccount, destroyLanesForTask, clearBrowserPaneReason, releaseViewportOverridesForSession, releaseThrottlesForSession, discardAnnotationDraft, broadcast,
    endCommandTerminalShellPane, isShuttingDown,
  }));
  const history = new CommandTerminalHistory({
    sessionManager: sessionManager as never,
    getRepository: (projectId) => { const db = projectDbs.get(projectId); return db ? new CommandTerminalHistoryRepository(db) : null; },
    conversationAvailable: (agentName, agentSessionId, cwd, cliTarget) => fake.later('available', agentSessionId, agentName, cwd, cliTarget) as Promise<boolean>,
    notifyChanged: (projectId) => { fake.ask('history-changed', projectId); },
    conversationEnded: (projectId, agentSessionId) => { fake.ask('conversation-ended', projectId, agentSessionId); },
    searchText: (projectId, query) => fake.later('search', projectId, query) as never,
    claimRestore: (projectId) => { fake.ask('claim-restore', projectId); },
    remoteConversationIds: (projectId) => (fake.quiet('remote-ids', projectId) ?? []) as string[],
  });
  const reaper = new CommandTerminalLeftoverReaper({
    sessionManager: sessionManager as never,
    reap: (projectPath, task, distros) => fake.later('reap', projectPath, task.id, task.title, distros) as Promise<'done' | 'failed'>,
    tagIsLive: (one) => (fake.ask('tag-live', one.taskId) ?? false) as boolean,
    stopBackgroundSession: (ended) => fake.later('stop-ended', { ...ended, agentName: ended.agentName ?? null, accountId: ended.accountId ?? null }) as Promise<void>,
    willRestore: (one) => (fake.quiet('will-restore', one.id) ?? false) as boolean,
    respawnOutcome: (one) => fake.ask('respawned', one.taskId) as 'starting' | 'back' | 'gone',
    isShuttingDown: () => (fake.quiet('shutting-down') ?? false) as boolean,
  });
  const conversation = (agent: string, agentSessionId: string, target: StoredCliTarget | null, accountId: string | null) => ({
    adapter: agentOf(agent) as never, agentSessionId, cwd: '/p', place: placeFromStored(target), accountId,
    resolveCliPath: () => fake.later('cli-path') as Promise<string | null>,
    isHeldLive: (id: string) => background.heldByLiveSession(context, id),
  });
  return {
    end: () => {
      restore();
      Object.assign(TaskReapReportHold.prototype, { settle });
      for (const [owner, names] of [
        [agentRegistry, ['get']], [browserPaneRegistry, ['getByTaskId', 'markDeliberateClose', 'forgetIdleClose']], [browserUrlStore, ['clear']], [commandTerminalBrowserStore, ['clear']],
        [popOutWindowManager, ['has', 'close']],
      ] as Array<[object, string[]]>) for (const name of names) Reflect.deleteProperty(owner, name);
    },
    // From here on the app answers this.
    now: (name: string, answer: unknown) => { world.answers = { ...world.answers, [name]: answer }; },
    sql: (projectId: string, statement: string) => { projectDbs.get(projectId)!.exec(statement); },
    close: closeDatabase,
    rows: () => projectDbs.get('p')!.prepare('SELECT * FROM command_terminal_history ORDER BY agent_session_id').all(),
    removed: (sessionId: string, one: Session | null) => emit('session-removed', sessionId, one ?? undefined),
    changed: (sessionId: string, one: Session | null) => emit('session-changed', sessionId, one ?? undefined),
    conversation: (sessionId: string, projectId: string, agentSessionId: string) => emit('agent-session-id', sessionId, `task-of-${sessionId}`, projectId, agentSessionId),
    event: (sessionId: string, event: object) => emit('event', sessionId, event),
    usage: (sessionId: string, usage: object) => emit('usage', sessionId, usage),
    stop: (agent: string, id: string, target: StoredCliTarget | null, accountId: string | null) => background.stopCommandTerminalBackgroundSession(conversation(agent, id, target, accountId)),
    settle: (agent: string, id: string, target: StoredCliTarget | null, accountId: string | null) => background.settleCommandTerminalResume(conversation(agent, id, target, accountId)),
    'stop-ended': (ended: background.EndedCommandTerminal) => background.stopEndedCommandTerminalBackgroundSession(context, { ...ended, agentName: ended.agentName ?? undefined }),
    'install-browser': () => browser.installCommandTerminalBrowserCleanup(context, {
      willRestore: (one) => (fake.quiet('will-restore', one.id) ?? false) as boolean,
      isSlotStarting: (projectId, slot) => (fake.ask('slot-starting', projectId, slot) ?? false) as boolean,
    }),
    'mark-respawn': (sessionId: string) => browser.markCommandTerminalRespawn(sessionId),
    'forget-respawn': (sessionId: string) => browser.forgetCommandTerminalRespawn(sessionId),
    'end-if-empty': (projectId: string, slot: string, sessionId: string) => browser.endCommandTerminalBrowserIfSlotEmpty(context, projectId, slot, sessionId),
    'start-reaper': () => reaper.start(),
    'dispose-reaper': () => reaper.dispose(),
    'start-history': () => history.start(),
    'dispose-history': () => history.dispose(),
    grid: (sessionId: string, cols: number, rows: number) => history.recordGrid(sessionId, { cols, rows }),
    settings: (sessionId: string, model: string | null, effort: string | null) => history.recordRuntimeSettings(sessionId, { model, effort }),
    'list-open': (projectId: string) => history.listOpen(projectId).map((one) => one.agent_session_id),
    claim: (projectId: string, id: string) => history.claimResume(projectId, id),
    'settle-resume': (projectId: string, id: string, sessionId: string | null) => history.settleResume(projectId, id, sessionId),
    list: (projectId: string) => history.list(projectId),
    rename: (projectId: string, id: string, name: string | null) => history.rename(projectId, id, name),
    remove: (projectId: string, id: string) => history.remove(projectId, id),
    search: (projectId: string, query: string) => history.searchText(projectId, query),
    find: (projectId: string, id: string) => history.find(projectId, id)?.agent_session_id ?? null,
  };
}

const terminal = (id: string, changes: Partial<Session> = {}): Session => session(id, { transient: true, commandTerminalSlot: 'slot-1', ...changes });
const WSL: StoredCliTarget = { kind: 'wsl', distro: 'Ubuntu', homeLinux: '/home/dev', homeUnc: '\\\\wsl.localhost\\Ubuntu\\home\\dev', uncRoot: '\\\\wsl.localhost\\Ubuntu', linuxCliPath: '/usr/bin/claude' };
const HOST: StoredCliTarget = { kind: 'ssh', hostId: 'host', home: '/home/dev', shellName: 'bash', localHome: '', roots: [] };
const now = (name: string, answer: unknown): Call => ['now', name, answer];

const ROW = 'aaaaaaaa-0000-4000-8000-000000000001';
const MOVED = 'bbbbbbbb-0000-4000-8000-000000000002';
const OLDER = 'cccccccc-0000-4000-8000-000000000003';
const all = { background: true, stops: true, resumes: true };
const agents = { claude: all, codex: { stops: true, resumes: true }, kimi: { background: true, resumes: true }, grok: { background: true, stops: true } };
const known = { agents: { $by: agents }, 'cli-path': '/bin/claude', 'stop-background': true, detect: { found: true, path: '/usr/bin/claude' } };
const stops: Call[] = [['stop', 'claude', ROW, null, 'work'], ['settle', 'claude', ROW, WSL, null]];
const ended = (changes: object = {}) => ({ agentName: 'claude', agentSessionId: ROW, cwd: '/p', cliTarget: null, accountId: 'work', ...changes });
const BACKGROUND: Array<[World, Call[]]> = [
  [{ answers: known }, [...stops, ['stop', 'codex', ROW, null, null], ['stop', 'kimi', ROW, null, null], ['settle', 'codex', ROW, null, null], ['stop-ended', ended()]]],
  [{ answers: { ...known, 'background-of': '' } }, stops],
  [{ answers: { ...known, 'background-of': { $throws: 'The list cannot be read' } } }, stops],
  [{ answers: { ...known, 'background-of': MOVED } }, [...stops, ['stop-ended', ended()], ['stop-ended', ended({ cliTarget: WSL, accountId: null })], ['stop-ended', ended({ cliTarget: HOST })]]],
  [{ answers: { ...known, 'background-of': ROW, resumable: OLDER } }, [
    ...stops, ['settle', 'grok', ROW, null, null],
    ...[ROW, 'no id; at all', { $throws: 'The transcript cannot be read' }].flatMap((answer): Call[] => [now('resumable', answer), ['settle', 'claude', ROW, null, null]]),
    ...[terminal('s', { agentSessionId: ROW }), terminal('s', { agentSessionId: ROW, status: 'queued' }), terminal('s', { agentSessionId: ROW, status: 'exited' })].flatMap((one): Call[] => [now('sessions', [one]), ['stop', 'claude', ROW, null, null], ['settle', 'claude', ROW, null, null]]),
  ]],
  ...([{ 'cli-path': null }, { 'cli-path': '' }, { 'cli-path': { $throws: 'No CLI' } }, { 'stop-background': false }, { 'stop-background': { $throws: 'The stop failed' } }] as object[]).map((change): [World, Call[]] => [
    { answers: { ...known, 'background-of': ROW, resumable: OLDER, ...change } }, stops,
  ]),
  [{ answers: { ...known, 'background-of': MOVED, 'cli-paths': { claude: '/chosen/claude' } } }, [
    ['stop-ended', ended()], ...[{ found: false, path: '/usr/bin/claude' }, { found: true, path: null }].flatMap((answer): Call[] => [now('detect', answer), ['stop-ended', ended()]]),
    ['stop-ended', ended({ agentName: null })], ['stop-ended', ended({ agentName: 'gone' })], ['stop-ended', ended({ agentSessionId: null })], ['stop-ended', ended({ agentSessionId: '' })],
  ]],
];

const projects = [{ id: 'p', path: '/p' }];
const install: Call = ['install-browser'];
const gone = (id: string, changes: Partial<Session> = {}): Call => ['removed', id, terminal(id, changes)];
const PANES = [{ sessionId: 'pane-1', kind: 'pane' }, { sessionId: 'lane-1', kind: 'lane' }, { sessionId: 'pane-2', kind: 'pane' }];
const BROWSERS: Array<[World, Call[]]> = [
  [{ projects, answers: { panes: PANES, 'has-pop-out': true } }, [
    install, gone('a1'), ['removed', 'a2', null], ['removed', 'a3', session('a3', { commandTerminalSlot: 'slot-1' })], gone('a4', { workflowId: 'w' }), gone('a5', { commandTerminalSlot: null }), gone('a6', { commandTerminalSlot: '' }),
    gone('a7', { projectId: '' }), gone('a8', { projectId: 'unknown' }), gone('a9', { projectId: 'broken' }),
  ]],
  [{ projects, windowGone: true, answers: { panes: PANES.slice(1, 2) } }, [install, gone('b1')]],
  [{ projects, answers: { 'shutting-down': true } }, [install, gone('c1'), ['end-if-empty', 'p', 'slot-1', 'c1']]],
  [{ projects, answers: { 'will-restore': { $by: { d1: true } } } }, [install, gone('d1'), gone('d2')]],
  [{ projects, answers: { broadcast: { $throws: 'The page is gone' }, 'end-terminal-shell': { $throws: 'The shell stays' }, 'release-throttles': { $throws: 'No debugger' } } }, [install, gone('e1')]],
  [{ projects, answers: { 'release-throttles': { $throws: 'No debugger' }, 'discard-draft': { $throws: 'The folder is held' } } }, [install, gone('f1')]],
  [{ projects, answers: { 'clear-layout': { $throws: 'The disk is full' } } }, [install, gone('g1')]],
  [{ projects, answers: { 'slot-starting': { $each: [true, false, false] } } }, [
    install, ['mark-respawn', 'h1'], gone('h1'), ['tick', 4999], ['tick', 1], ['tick', 5000], ['tick', 5000],
    ['mark-respawn', 'h2'], ['forget-respawn', 'h2'], gone('h2'),
    ['mark-respawn', 'h3'], gone('h3'), ['tick', 3000], ['mark-respawn', 'h4'], gone('h4'), ['tick', 3000], ['tick', 2000],
    ['mark-respawn', 'h5'], gone('h5'), ['tick', 100], gone('h6'), ['tick', 5000],
    ['mark-respawn', 'h7'], ['removed', 'h7', null], gone('h7'),
  ]],
  [{ projects, answers: { sessions: [terminal('i2'), terminal('i3', { commandTerminalSlot: 'slot-2', status: 'exited' })] } }, [
    install, ['mark-respawn', 'i1'], gone('i1'), ['tick', 5000], ['end-if-empty', 'p', 'slot-1', 'i1'], ['end-if-empty', 'p', 'slot-2', 'i3'], ['end-if-empty', 'other', 'slot-1', 'i1'],
  ]],
  [{ projects }, [install, ['mark-respawn', 'j1'], gone('j1'), now('shutting-down', true), ['tick', 5000]]],
];

const start: Call = ['start-reaper'];
const left = (id: string, changes: Partial<Session> = {}): Call => gone(id, { agentSessionId: ROW, ...changes });
const names = { 'agent-name': 'claude', 'home-account': { $by: { a1: 'home' } }, 'cli-target': { $by: { a2: WSL } } };
const LEFTOVERS: Array<[World, Call[]]> = [
  [{ answers: { ...names, reap: 'done' } }, [
    start, start, left('a1', { accountId: 'work' }), ['tick', 4999], ['tick', 1], left('a2', { accountId: 'work', shell: 'wsl.exe -d Ubuntu', commandTerminalLabel: 'Build' }), ['tick', 5000],
    left('a3', { agentSessionId: null, shell: 'wsl.exe', commandTerminalSlot: null }), ['tick', 5000], left('a4', { agentSessionId: '' }), ['tick', 5000],
    ['removed', 'a5', null], ['removed', 'a6', session('a6')], left('a7', { workflowId: 'w' }), left('a8', { cwd: '' }), ['tick', 5000],
  ]],
  [{ answers: { 'will-restore': { $by: { b1: true } }, reap: 'done' } }, [start, left('b1'), left('b2'), ['tick', 5000]]],
  [{ answers: { reap: 'failed' } }, [start, left('c1'), ['tick', 5000], ['tick', 59_999], ['tick', 1], ['tick', 60_000]]],
  [{ answers: { reap: { $each: [{ $throws: 'No table' }, 'done'] } } }, [start, left('d1'), ['tick', 5000], ['tick', 60_000], ['tick', 60_000]]],
  [{ answers: { reap: 'failed', 'tag-live': true } }, [start, left('e1'), ['tick', 5000], ['tick', 60_000], ['dispose-reaper']]],
  [{ answers: { reap: 'failed' } }, [start, left('f1'), ['tick', 5000], left('f2'), ['dispose-reaper'], ['dispose-reaper'], ['tick', 60_000], left('f3'), start, left('f4'), ['tick', 5000]]],
  [{ answers: { reap: { $after: 100, $value: 'failed' } } }, [start, left('g1'), ['tick', 5000], ['dispose-reaper'], ['tick', 100], ['tick', 60_000]]],
  [{ answers: { reap: 'failed' } }, [start, left('h1'), ['tick', 5000], now('shutting-down', true), ['tick', 60_000], left('h2'), ['tick', 5000], ['dispose-reaper']]],
  [{ answers: { reap: 'done', 'stop-ended': { $after: 7000 } } }, [start, left('i1'), ['tick', 5000], ['tick', 1999], ['tick', 1]]],
  [{ answers: { reap: 'done', 'stop-ended': { $throws: 'The stop failed' } } }, [start, left('j1'), ['tick', 4999], ['tick', 1]]],
  [{ answers: { reap: 'done', respawned: { $each: ['starting', 'gone', 'back'] }, 'agent-name': 'claude' } }, [
    start, left('k1', { commandTerminalRespawn: true }), ['tick', 5000], now('agent-name', 'codex'), ['tick', 5000], ['tick', 5000], left('k2', { commandTerminalRespawn: true }), ['tick', 5000], ['tick', 5000],
    left('k3', { commandTerminalRespawn: true }), now('shutting-down', true), ['tick', 5000],
  ]],
  [{ answers: { respawned: 'gone' } }, [start, left('l1', { commandTerminalRespawn: true }), ['dispose-reaper'], ['tick', 5000]]],
];

const begin: Call = ['start-history'];
const live = (...some: Session[]): Call => now('sessions', some);
const prompt = (detail?: string) => ({ ts: 1, type: 'prompt', ...(detail === undefined ? {} : { detail }) });
const used = (id: string, reportedByAgent?: boolean) => ({
  contextWindow: { usedPercentage: 1, usedTokens: 1, cacheTokens: 0, totalInputTokens: 1, totalOutputTokens: 1, contextWindowSize: 200_000 }, cost: { totalCostUsd: 0, totalDurationMs: 0 },
  model: { id, displayName: id, ...(reportedByAgent === undefined ? {} : { reportedByAgent }) },
});
const stored = (id: string, changes: object = {}) => row('command_terminal_history', { agent_session_id: id, agent_name: 'claude', cwd: '/p', started_at: '2026-12-01T00:00:00.000Z', touched_at: '2026-12-01T00:00:01.000Z', ended_at: '2026-12-01T00:00:02.000Z', updated_at: '2026-12-01T00:00:03.000Z', ...changes });
const empty = { sql: { p: [] as string[] } };
const refuse = (change: string) => `CREATE TRIGGER keep_${change} BEFORE ${change} ON command_terminal_history BEGIN SELECT RAISE(ABORT, 'The rows are kept'); END`;
const one = terminal('s1', { taskId: 'tag-1' });
const everyWrite: Call[] = [
  ['grid', 's1', 80, 24], ['conversation', 's1', 'p', 'one'], ['event', 's1', prompt('Hello')], ['grid', 's1', 90, 30], ['settings', 's1', 'opus', 'high'],
  ['changed', 's1', { ...one, hasUserInput: true, commandTerminalLabel: 'Named', commandTerminalNamedByUser: true }], ['removed', 's1', one],
];
const HISTORY: Array<[World, Call[]]> = [
  // One terminal from its start to its end.
  [{ ...empty, answers: { 'agent-name': 'codex', 'cli-target': { $by: { s1: WSL, s3: HOST, s4: { kind: 'wsl', distro: 'Bare' } } } } }, [
    begin, begin, live(one), ['grid', 's1', 80, 24], ['settings', 's1', 'opus', null], ['settings', 's1', null, 'high'], ['settings', 's1', null, null],
    ['event', 's1', prompt(' pty-activity ')], ['event', 's1', prompt()], ['event', 's1', prompt(' \n ')], ['event', 's1', { ...prompt('No prompt'), type: 'idle' }],
    ['event', 's1', prompt(' First\n line ')], ['event', 's1', prompt('Second')], ['event', 'unknown', prompt('Whose')],
    ['changed', 's1', { ...one, commandTerminalLabel: 'Mine', commandTerminalNamedByUser: true }], ['changed', 's1', null], ['conversation', 's1', 'p', 'one'], ['rows'], ['conversation', 's1', 'p', 'one'],
    ['list-open', 'p'], ['changed', 's1', one], ['changed', 's1', { ...one, hasUserInput: true }], ['rows'], ['list-open', 'p'], ['tick', 1000], ['changed', 's1', { ...one, hasUserInput: true }],
    ['changed', 's1', { ...one, hasUserInput: true, commandTerminalLabel: 'Auto' }], ['event', 's1', prompt('Third')], ['grid', 's1', 100, 40], ['settings', 's1', 'sonnet', 'low'], ['rows'],
    ['removed', 's1', one], ['removed', 's1', one], ['rows'], ['find', 'p', 'one'], ['find', 'p', 'two'], ['find', 'closed', 'one'], ['find', 'nowhere', 'one'],
    // The second has nothing of the first, and its prompt comes after its row.
    live(terminal('s2', { hasUserInput: true, commandTerminalLabel: 'Given', commandTerminalSlot: null })), ['conversation', 's2', 'p', 'two'], ['event', 's2', prompt('x'.repeat(199) + '\u{1F680}y')], ['event', 's2', prompt('Again')], ['rows'],
    live(terminal('s3')), now('agent-name', null), ['conversation', 's3', 'p', 'three'], live(terminal('s4')), ['conversation', 's4', 'p', 'four'], ['rows'],
  ]],
  // What is no Command Terminal, and projects without a table.
  [{ sql: { p: [] } }, [
    begin, live(session('t1'), terminal('w1', { workflowId: 'w' }), one), ['conversation', 'unknown', 'p', 'one'], ['conversation', 't1', 'p', 'one'], ['conversation', 'w1', 'p', 'one'], ['event', 't1', prompt('Hello')],
    ['changed', 't1', session('t1', { commandTerminalNamedByUser: true, commandTerminalLabel: 'x' })], ['usage', 't1', used('opus', true)], ['conversation', 's1', 'closed', 'one'], ['list-open', 'closed'], ['list-open', 'nowhere'],
    ['conversation', 's1', 'nowhere', 'one'], ['rows'], ['list', 'closed'], ['list', 'nowhere'],
  ]],
  // Another conversation in the same terminal, and one that a task has.
  [{ sql: { p: [taskRow('t', { display_id: 1 }), sessionRow('r', 't', { agent_session_id: 'of-a-task' }), stored('back', { label: 'Old', slot: 'slot-9' })] } }, [
    begin, live(one), ['event', 's1', prompt('Hello')], ['conversation', 's1', 'p', 'one'], ['conversation', 's1', 'p', 'back'], ['rows'], ['event', 's1', prompt('More')], ['conversation', 's1', 'p', 'of-a-task'], ['rows'],
    ['event', 's1', prompt('Early')], ['changed', 's1', { ...one, commandTerminalNamedByUser: true, commandTerminalLabel: null }], ['conversation', 's1', 'p', 'of-a-task'], ['conversation', 's1', 'p', 'two'], ['rows'], ['removed', 's1', null],
  ]],
  // A model the user picked counts once the agent shows it.
  [empty, [
    begin, live(one), ['conversation', 's1', 'p', 'one'], ['usage', 's1', used('claude-opus-4-1')], ['usage', 's1', used('claude-opus-4-1', false)], ['usage', 's1', used('', true)], ['settings', 's1', 'haiku', null], ['rows'],
    ['usage', 's1', used('claude-opus-4-1-20250805', true)], ['settings', 's1', 'sonnet', 'high'], ['rows'], ['usage', 's1', used('claude-opus-4-1-20250805', true)], ['rows'], ['usage', 's1', used('Claude-Sonnet-4-5[1m]', true)], ['rows'],
    ['settings', 's1', 'SONNET', null], ['rows'], ['settings', 's1', 'opus', null], ['usage', 's1', used('claude-haiku-4-5', true)], ['usage', 's1', used('claude-opus-4-1', true)], ['rows'],
    ['settings', 's1', 'haiku', null], ['removed', 's1', one], ['usage', 's1', used('claude-haiku-4-5', true)],
  ]],
  // Who may resume a conversation.
  [{ ...empty, answers: { 'remote-ids': { $by: { p: ['on-host'] } } } }, [
    begin, live(one, terminal('s2', { agentSessionId: 'open' }), terminal('s3', { agentSessionId: 'over', status: 'exited' })), ['claim', 'p', 'on-host'], ['claim', 'other', 'on-host'], ['claim', 'p', 'open'], ['claim', 'p', 'over'], ['claim', 'p', 'over'],
    ['settle-resume', 'p', 'nobody', null], ['settle-resume', 'p', 'over', null], ['claim', 'p', 'over'], ['settle-resume', 'p', 'over', 's9'], ['settle-resume', 'p', 'over', null], ['claim', 'p', 'over'], ['removed', 's9', null], ['claim', 'p', 'over'],
    ['settle-resume', 'p', 'over', 's1'], ['conversation', 's1', 'p', 'over'], ['claim', 'p', 'over'], ['claim', 'p', 'next'], ['settle-resume', 'p', 'next', 's1'], ['removed', 's1', one], ['claim', 'p', 'next'], ['settle-resume', 'p', 'next', 's2'],
    ['claim', 'p', 'soon'], live(terminal('s4', { agentSessionId: 'soon' })), ['settle-resume', 'p', 'soon', 's4'], live(), ['claim', 'p', 'soon'], ['dispose-history'], ['settle-resume', 'p', 'soon', null],
  ]],
  // The list, its memory and its limit.
  [{ sql: { p: [stored('one', { first_prompt: 'Hello' }), stored('two', { label: 'Two', ended_at: null }), stored('gone'), stored('unused', { touched_at: null, ended_at: null }), stored('held', { touched_at: null, ended_at: null }), stored('open')] },
    answers: { available: { $by: { one: true, two: true, gone: false } }, 'remote-ids': ['held'] } }, [
    begin, live(terminal('s1', { agentSessionId: 'open' }), terminal('s2', { agentSessionId: 'one', projectId: 'other' }), terminal('s3', { agentSessionId: '', status: 'running' })), ['list', 'p'], ['rows'], ['list', 'p'],
    ['tick', 299_999], ['list', 'p'], now('available', { $by: { one: false, two: { $throws: 'No disk' } } }), ['tick', 1], ['list', 'p'], ['rows'], now('available', true), ['list', 'p'],
  ]],
  [{ sql: { p: Array.from({ length: 10 }, (_, index) => stored(`c${index}`, { ended_at: `2026-12-01T00:00:0${index}.000Z` })) }, answers: { available: { $by: { c9: { $after: 300, $value: true }, ...Object.fromEntries(Array.from({ length: 9 }, (_, index) => [`c${index}`, { $after: 100, $value: true }])) } } } }, [
    begin, ['list', 'p'], ['tick', 100], ['tick', 100], ['tick', 100],
  ]],
  [{ sql: { p: [stored('one', { cli_target: JSON.stringify(HOST) }), stored('open')] }, answers: { available: true, search: { indexingOff: false, hits: [] } } }, [
    begin, live(terminal('s1', { agentSessionId: 'open' })), ['list', 'p'], ['rename', 'p', 'one', '  New\n name '], ['rows'], ['rename', 'p', 'one', null], ['rename', 'p', 'one', ' '], ['rows'], ['rename', 'p', 'open', 'x'], ['rename', 'p', 'nobody', 'x'], ['rename', 'closed', 'one', 'x'],
    ['remove', 'p', 'open'], ['remove', 'closed', 'one'], ['remove', 'p', 'one'], ['rows'], ['sql', 'p', stored('one')], ['list', 'p'], ['search', 'p', 'words'], ['rename', 'nowhere', 'one', 'x'],
    ['sql', 'p', refuse('UPDATE')], ['sql', 'p', refuse('DELETE')], ['rename', 'p', 'one', 'x'], ['remove', 'p', 'one'], ['list', 'p'], now('search', { $throws: 'The index is gone' }), ['search', 'p', 'words'],
  ]],
  // A row that cannot be deleted or closed.
  [{ sql: { p: [stored('gone'), stored('open-ended', { ended_at: null }), refuse('UPDATE'), refuse('DELETE')] }, answers: { available: { $by: { 'open-ended': true } } } }, [begin, ['list', 'p'], ['rows']]],
  // A look that fails ends the list at once, and what the others find is remembered.
  [{ sql: { p: [stored('one'), stored('two'), stored('gone')] }, answers: { available: { $by: { one: { $throws: 'No disk' }, two: { $after: 100, $value: true }, gone: { $after: 100, $value: false } } } } }, [
    begin, ['list', 'p'], ['tick', 100], now('available', true), ['list', 'p'],
  ]],
  // Nobody can say what the host holds: nothing is resumed, and no row is taken for unused.
  [{ sql: { p: [stored('one'), stored('unused', { touched_at: null, ended_at: null })] }, answers: { available: true, 'remote-ids': { $by: { p: { $throws: 'The rows are gone' } } } } }, [
    begin, ['claim', 'p', 'one'], ['list', 'p'], ['rename', 'p', 'one', 'x'], ['remove', 'p', 'one'], ['rename', 'p', 'nobody', 'x'], ['rows'],
  ]],
  // The project is removed while the list looks.
  [{ sql: { p: [stored('gone'), stored('open-ended', { ended_at: null })] }, answers: { available: { $by: { gone: { $after: 100, $value: false }, 'open-ended': { $after: 100, $value: true } } } } }, [
    begin, ['list', 'p'], ['close', 'p'], ['tick', 100],
  ]],
  // What is being resumed, or held by a terminal whose agent has ended, is not idle.
  [{ sql: { p: [stored('one'), stored('two')] }, answers: { available: true } }, [
    begin, ['claim', 'p', 'one'], ['list', 'p'], ['rename', 'p', 'one', 'x'], ['remove', 'p', 'one'], live(one), ['conversation', 's1', 'p', 'two'],
    live(terminal('s1', { agentSessionId: 'two', status: 'exited' })), ['list', 'p'], ['rename', 'p', 'two', 'x'], ['remove', 'p', 'two'], ['rows'],
  ]],
  // Every write fails.
  [{ sql: { p: [refuse('INSERT'), refuse('UPDATE')] } }, [begin, live(one), ...everyWrite]],
  [{ sql: { p: [stored('one', { touched_at: null, ended_at: null }), refuse('UPDATE')] } }, [begin, live(one), ...everyWrite, ['rows']]],
  // Nothing after the end.
  [empty, [
    begin, live(one), ['conversation', 's1', 'p', 'one'], ['dispose-history'], ['dispose-history'], begin, ...everyWrite, ['usage', 's1', used('opus', true)], ['list-open', 'p'], ['rows'],
  ]],
];

export default {
  'terminal-background-sessions': scenarios(app, BACKGROUND),
  'terminal-browsers': scenarios(app, BROWSERS),
  'terminal-leftovers': scenarios(app, LEFTOVERS),
  'terminal-history': scenarios(app, HISTORY),
  'first-prompt-lines': {
    call: firstPromptLine,
    inputs: [[''], [' \t\n'], ['  a \n\n b\u00a0c '], ['x'.repeat(200)], ['x'.repeat(201)], [`${' '.repeat(3)}${'y'.repeat(199)}  z`], ['\ufeffa\u2028b'], ['a\u0085b']],
  },
};
