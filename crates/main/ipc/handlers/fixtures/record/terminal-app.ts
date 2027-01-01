// The app around the Command Terminals: their sessions, the agents' CLIs, git and the hosts. `src/tests/command_terminals/terminal_world.rs`
// has the same for the port. The history, the records of a host's terminals and the clean-up of their browsers are the
// original's own.
import { stopBackgroundSessionOnAccount } from '../../../../../../src/main/accounts/account-background-stop';
import { resolveSpawnAccount } from '../../../../../../src/main/accounts/account-service';
import { agentRegistry } from '../../../../../../src/main/agent/agent-registry';
import { placeFromStored, targetOfPlace, toStoredCliTarget } from '../../../../../../src/main/agent/shared/cli-target';
import { resolveFreshAgentSessionId } from '../../../../../../src/main/agent/shared/fresh-agent-session-id';
import { trackFeatureUsed } from '../../../../../../src/main/analytics/usage';
import { awaitQueuedSessionStart, deliverOpeningPromptAndWait } from '../../../../../../src/main/automations/turn-end/agent-message-delivery';
import { resolveSavedPromptMessage, sendBoardPromptToCommandTerminal } from '../../../../../../src/main/board-prompts/send-board-prompt';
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
import { fetchIfStale } from '../../../../../../src/main/git/fetch-throttle';
import { gitAt } from '../../../../../../src/main/git/git-client';
import { checkOutRef } from '../../../../../../src/main/git/worktree-add';
import * as restores from '../../../../../../src/main/ipc/handlers/command-terminal-restore';
import * as terminals from '../../../../../../src/main/ipc/handlers/transient-sessions';
import { installCommandTerminalBrowserCleanup } from '../../../../../../src/main/ipc/helpers/command-terminal-browser';
import { CommandTerminalHistory } from '../../../../../../src/main/ipc/helpers/command-terminal-history';
// @ts-expect-error The original keeps it to itself. The recorder's bundle has it.
import { launching } from '../../../../../../src/main/ipc/helpers/remote-command-terminals';
import { listRemoteCommandTerminals } from '../../../../../../src/main/ipc/helpers/remote-command-terminals';
import { reapTaskLeftovers } from '../../../../../../src/main/ipc/helpers/task-cleanup';
import { popOutWindowManager } from '../../../../../../src/main/pop-out/pop-out-window-manager';
import { broadcast } from '../../../../../../src/main/pop-out/window-broadcast';
import { reportPreflightFailure } from '../../../../../../src/main/pty/agent-launch-report';
import { releaseCommandHold } from '../../../../../../src/main/pty/lifecycle/adapter-lifecycle';
import { AgentBatchShimUnresolvedError, AgentCommandTooLongError } from '../../../../../../src/main/pty/spawn/agent-start-refused';
import { TaskReapReportHold } from '../../../../../../src/main/pty/task-reap-failure-report';
import { pullHostFilesFor, pushHostFilesForSpawn } from '../../../../../../src/main/remote/host-file-sync';
import { HostProgramTooOldError } from '../../../../../../src/main/remote/remote-host-service';
import { RemoteAgentMissingError, resolveRemoteLaunch, resolveSpawnCli } from '../../../../../../src/main/remote/remote-launch';
import { remoteHostReporter } from '../../../../../../src/main/remote/remote-report';
import { endCommandTerminalShellPane } from '../../../../../../src/main/shell-pane/shell-pane-service';
import { isShuttingDown } from '../../../../../../src/main/shutdown-state';
import { IPC } from '../../../../../../src/shared/ipc-channels';
import { PTY_HOST_LOST_EXIT_CODE } from '../../../../../../src/shared/pty/pty-host';
import { DEFAULT_CONFIG, type Session, type SpawnSessionInput, type StoredCliTarget } from '../../../../../../src/shared/types';
import { session } from '../../../task-lifecycle/fixtures/record/small';
import { contextOf, Fake, openDatabases, replace, reportsTo, type World } from '../../../task-lifecycle/fixtures/record/world';
import type { Log } from '../../../../automations/fixtures/record/steps';
import { setPaths } from './churn';
import { provideElectron } from './electron';

/** A host that says no throws an error of its own class. */
const ofHost = <Values extends unknown[], Answer>(work: (...values: Values) => Promise<Answer>) => (...values: Values): Promise<Answer> => work(...values).catch((error: Error) => {
  if (error.message === 'old program') throw Object.assign(new HostProgramTooOldError('box', 'files.pull' as never, '1'), { message: error.message });
  if (error.message === 'no agent there') throw Object.assign(new RemoteAgentMissingError('claude', 'Claude', 'claude', 'box'), { message: error.message });
  throw error;
});

/** What the recordings say about an agent's adapter. */
export interface AgentFacts {
  byId?: boolean;
  creates?: boolean;
  captures?: boolean;
  /** Whether its first prompt may be typed. An adapter that does not say leaves it out. */
  typed?: boolean;
  freshDelivery?: 'typed';
  exitSequence?: unknown[];
  remoteCliName?: string;
  background?: boolean;
  stops?: boolean;
  resumes?: boolean;
  env?: Record<string, string>;
  injects?: boolean;
}

export type TerminalWorld = World & { files?: Record<string, string> };

type Listener = (...values: unknown[]) => void;
type Handler = (event: unknown, ...values: unknown[]) => unknown;
type Asked = { agentSessionId: string; cwd: string; place: { kind: string } | null };

const placeName = (place: { kind: string } | null | undefined) => (place ? [place.kind, 'distro' in place ? place.distro : null] : null);

/** Says of a run of 1000 `x` or more how long it is. */
function short(value: unknown): unknown {
  if (typeof value === 'string') return value.replace(/x{1000,}/g, (run) => `x*${run.length}`);
  if (Array.isArray(value)) return value.map(short);
  if (value === null || typeof value !== 'object') return value;
  return Object.fromEntries(Object.entries(value).map(([key, member]) => [key, short(member)]));
}

/**
 * The original keeps the timer of a slot's check from one case to the next and clears it there. Node's mock would then
 * take another timer out of its queue, so only a timer of this case that still runs is cleared.
 */
function keepTimersApart(): void {
  const running = new Set<unknown>();
  const { setTimeout: start, clearTimeout: clear } = globalThis;
  Object.assign(globalThis, {
    setTimeout: (callback: (...values: unknown[]) => void, delay?: number, ...values: unknown[]) => {
      const timer = start(() => { running.delete(timer); callback(...values); }, delay);
      running.add(timer);
      return timer;
    },
    clearTimeout: (timer: Parameters<typeof clear>[0]) => { if (running.delete(timer)) clear(timer); },
  });
}

export function app(world: TerminalWorld, all: Log) {
  const log: Log = (event) => { all(short(event) as unknown[]); };
  const fake = new Fake(world, log);
  keepTimersApart();
  openDatabases(world);
  terminals.clearCommandTerminalReservations();
  (launching as Set<string>).clear();
  setPaths((world.answers?.paths ?? ['/p']) as string[]);
  for (const [path, text] of Object.entries(world.files ?? {})) {
    (globalThis as unknown as { portRecordFiles: { files: Map<string, Buffer> } }).portRecordFiles.files.set(path, Buffer.from(text));
  }

  const listeners = new Map<string, Set<Listener>>();
  const listenersOf = (event: string) => {
    if (!listeners.has(event)) listeners.set(event, new Set());
    return listeners.get(event)!;
  };
  const emit = (event: string, ...values: unknown[]) => { for (const listener of [...listenersOf(event)]) listener(...values); };
  const answer = (name: string, value: unknown) => { world.answers = { ...world.answers, [name]: value }; };
  const sessions = () => (fake.quiet('sessions') ?? []) as Session[];
  const sessionOf = (sessionId: string) => sessions().find((one) => one.id === sessionId);
  const drop = (sessionId: string) => answer('sessions', sessions().filter((one) => one.id !== sessionId));
  const grid = (name: string, sessionId: string) => (fake.quiet(name, sessionId) ?? null) as { cols: number; rows: number } | null;
  const sessionManager = {
    on: (event: string, listener: Listener) => { listenersOf(event).add(listener); },
    off: (event: string, listener: Listener) => { listenersOf(event).delete(listener); },
    emit: (event: string, ...values: unknown[]) => {
      fake.ask(event, ...values);
      emit(event, ...values);
    },
    listSessions: sessions,
    getSession: sessionOf,
    getSessionAgentName: (sessionId: string) => (fake.quiet('agent-name', sessionId) ?? undefined) as string | undefined,
    getSessionCliTarget: (sessionId: string) => (fake.quiet('cli-target', sessionId) ?? null) as StoredCliTarget | null,
    getSessionHomeAccountId: (sessionId: string) => (fake.quiet('home-account', sessionId) ?? null) as string | null,
    findLiveCommandTerminalSession: (projectId: string, slot: string) => sessions().find((one) => one.projectId === projectId && one.commandTerminalSlot === slot && one.status === 'running'),
    getLastDesktopDimensions: (sessionId: string) => grid('desktop-grid', sessionId),
    getDimensions: (sessionId: string) => grid('grid', sessionId),
    awaitExit: (sessionId: string) => fake.later('await-exit', sessionId),
    getShell: async () => (await fake.later('shell')) ?? 'bash',
    renameCommandTerminal: (sessionId: string, name: string | null) => fake.ask('rename', sessionId, name) ?? true,
    setCommandTerminalLabel: (sessionId: string, label: string) => { fake.ask('label', sessionId, label); },
    setCommandTerminalBranch: (sessionId: string, branch: string) => { fake.ask('branch', sessionId, branch); },
    hasLiveOrStartingSession: (taskId: string) => fake.ask('tag-live', taskId) ?? false,
    adoptRemoteSession: async ({ agentParser, ...input }: SpawnSessionInput & { agentParser?: { name: string } }) => {
      const taken = ((await fake.later('adopt', { ...input, parser: agentParser?.name })) ?? null) as Session | null;
      if (taken) answer('sessions', [...sessions(), taken]);
      return taken;
    },
    spawn: async ({ agentParser, ...input }: SpawnSessionInput & { agentParser?: { name: string } }) => {
      let told: Partial<Session> | null;
      try {
        told = (await fake.later('spawn', { ...input, parser: agentParser?.name })) as Partial<Session> | null;
      } catch (error) {
        const text = (error as Error).message;
        if (text === 'too long') throw new AgentCommandTooLongError();
        if (text === 'shim') throw new AgentBatchShimUnresolvedError({ gaveUp: 'unreadable' } as never, 'too_long');
        throw error;
      }
      const started = session(String(input.id), {
        taskId: input.taskId, projectId: input.projectId, cwd: input.cwd, shell: input.shell, transient: true, commandTerminalSlot: input.commandTerminalSlot,
        commandTerminalBranch: input.commandTerminalBranch, agentSessionId: input.agentSessionId ?? null, accountId: input.accountId ?? undefined, hasUserInput: input.hasUserInput ?? false, ...told,
      } as Partial<Session>);
      answer('sessions', [...sessions(), started]);
      return started;
    },
    endCommandTerminal: (sessionId: string, options?: { respawn?: boolean }) => {
      const row = sessionOf(sessionId);
      const outcome = fake.ask('end', sessionId, options?.respawn ?? false) ?? (row ? 'ended' : 'not-found');
      if (outcome === 'ended' && row) {
        drop(sessionId);
        emit('session-removed', sessionId, { ...row, status: 'exited', ...(options?.respawn ? { commandTerminalRespawn: true } : {}) });
      }
      return outcome;
    },
  };

  const config = () => {
    const merged: Record<string, unknown> = structuredClone(DEFAULT_CONFIG) as unknown as Record<string, unknown>;
    for (const [section, values] of Object.entries((fake.quiet('config') ?? {}) as Record<string, object>)) merged[section] = { ...(merged[section] as object), ...values };
    return merged;
  };
  const history = new CommandTerminalHistory({
    sessionManager: sessionManager as never,
    getRepository: (projectId) => { const db = projectDbs.get(projectId); return db ? new CommandTerminalHistoryRepository(db) : null; },
    conversationAvailable: (agentName, agentSessionId, cwd, cliTarget) => fake.later('available', agentSessionId, agentName, cwd, cliTarget) as Promise<boolean>,
    notifyChanged: (projectId) => { fake.ask('history-changed', projectId); },
    conversationEnded: (projectId, agentSessionId) => { fake.ask('conversation-ended', projectId, agentSessionId); },
    searchText: (projectId, query) => fake.later('search', projectId, query) as never,
    claimRestore: (projectId) => { restores.claimCommandTerminalRestore(context, projectId); },
    remoteConversationIds: (projectId) => (fake.quiet('remote-ids', projectId) ?? []) as string[],
  });
  const context = contextOf(fake, sessionManager, {
    commandTerminalHistory: history,
    configManager: { getEffectiveConfig: config, load: config },
    boardConfigManager: { getDefaultBaseBranchForPath: () => fake.quiet('board-branch') ?? 'trunk' },
    mcpServerHandle: fake.quiet('tools') ? { urlForProject: (projectId: string) => `${String(fake.quiet('tools'))}/${projectId}`, token: 'secret' } : null,
    remoteHosting: {
      status: { get: (hostId: string) => ({ state: fake.quiet('host-state', hostId) ?? 'connected' }) },
      hostService: { snapshot: async (hostId: string) => ({ sessions: (await fake.later('snapshot', hostId)) ?? [] }) },
    },
    terminalSubmitScheduler: {
      scheduleKeystrokes: (key: string, sessionId: string, commands: Array<{ text: string; verify: string }>) => {
        if (key !== sessionId || commands.some((command) => command.verify !== 'none')) throw new TypeError('Not a terminal without a check.');
        fake.ask('keystrokes', sessionId, commands.map((command) => command.text));
      },
    },
  });

  const agentOf = (name: string, facts: AgentFacts) => ({
    name,
    displayName: name,
    sessionType: name,
    supportsCallerSessionId: facts.byId ?? true,
    remoteCliName: facts.remoteCliName,
    ...(facts.creates ? { createSessionId: () => { throw new TypeError('A stand-in answers this.'); } } : {}),
    ...(facts.captures ? { capturesInteractiveSessionId: true } : {}),
    ...(facts.typed === undefined ? {} : { firstPromptMayBeTyped: () => facts.typed }),
    ...(facts.freshDelivery ? { freshPromptDelivery: facts.freshDelivery } : {}),
    ...(facts.exitSequence ? { getExitSequence: () => facts.exitSequence } : {}),
    ...(facts.env ? { buildEnv: () => facts.env } : {}),
    ...(facts.background ? { backgroundSessionOf: ({ agentSessionId, cwd, place }: Asked) => fake.later('background-of', agentSessionId, cwd, placeName(place)) } : {}),
    ...(facts.stops ? { stopBackgroundSession: () => {} } : {}),
    ...(facts.resumes ? { resolveResumableSessionId: ({ agentSessionId, cwd, place }: Asked) => fake.later('resumable', agentSessionId, cwd, placeName(place)) } : {}),
    ...(facts.injects ? { getInjectionSequence: (change: object) => fake.ask('injection', change) ?? [] } : {}),
    detect: (override: string | null) => fake.later('detect', override),
    ensureTrust: (cwd: string, place: { kind: string } | null) => fake.later('trust', cwd, placeName(place)),
    buildCommand: ({ capturePromptText, ...options }: Record<string, unknown>) => {
      if (capturePromptText !== true) throw new TypeError('A Command Terminal asks for the text of its prompts.');
      const command = fake.ask('build', { ...options, resume: options.resume ?? false, cliTarget: toStoredCliTarget(options.cliTarget as never) });
      return command ?? `${String(options.agentPath)} run${options.prompt ? ` ${String(options.prompt)}` : ''}`;
    },
  });
  const registered = Reflect.get(agentRegistry, 'adapters') as object;
  const agents = (world.answers?.agents ?? { $by: { claude: {} } }) as { $by: Record<string, AgentFacts> };
  Object.assign(agentRegistry, { adapters: new Map(Object.entries(agents.$by).map(([name, facts]) => [name, agentOf(name, facts)])) });

  // The clean-up asks these for a terminal's browser. Only the shell beside it is written down.
  Object.assign(browserPaneRegistry, { getByTaskId: () => [], markDeliberateClose: () => {}, forgetIdleClose: () => {} });
  Object.assign(browserUrlStore, { clear: () => {} });
  Object.assign(commandTerminalBrowserStore, { clear: () => {} });
  Object.assign(popOutWindowManager, { has: () => false, close: () => {} });
  const settle = TaskReapReportHold.prototype.settle;
  Object.assign(TaskReapReportHold.prototype, { settle: (outcome: string) => { fake.ask('settle', outcome); } });
  Object.assign(remoteHostReporter, { report: reportsTo(log, 'remote_host') });
  const restore = replace({
    destroyLanesForTask: () => 0,
    clearBrowserPaneReason: () => {},
    releaseViewportOverridesForSession: async () => {},
    releaseThrottlesForSession: async () => {},
    discardAnnotationDraft: async () => {},
    broadcast: (_window: unknown, channel: string, ...values: unknown[]) => { log(['broadcast', channel, ...values]); },
    endCommandTerminalShellPane: (_context: unknown, projectId: string, slot: string) => fake.later('end-terminal-shell', projectId, slot),
    isShuttingDown: () => fake.quiet('shutting-down') ?? false,
    stopBackgroundSessionOnAccount: (adapter: { name: string }, stop: { agentSessionId: string; cliPath: string }, accountId?: string | null) =>
      fake.later('stop-background', adapter.name, stop.agentSessionId, stop.cliPath, accountId ?? null),
    resolveSpawnCli: ofHost(async ({ projectPath, cwd, adapter, cliPathOverride, requireRemote }: { projectPath: string; cwd: string; adapter: { displayName: string }; cliPathOverride: string | null; requireRemote: boolean }) => {
      const found = ((await fake.later('find-cli', projectPath, cwd, adapter.displayName, cliPathOverride, requireRemote)) ?? {}) as { cliPath?: string; target?: StoredCliTarget; remote?: object; version?: string; missing?: boolean };
      if (found.missing) return null;
      // A host's CLI is a bare name, which `targetOfPlace` takes for no path.
      const cliTarget = found.target?.kind === 'ssh' ? placeFromStored(found.target) : targetOfPlace(placeFromStored(found.target));
      return { cliPath: found.cliPath ?? '/usr/bin/claude', cliTarget, remoteLaunch: found.remote ? { place: cliTarget, remote: found.remote } : null, version: found.version ?? null };
    }),
    gitAt: () => ({
      revparse: async () => (await fake.later('head')) ?? 'main\n',
      status: async () => (await fake.later('status')) ?? { files: [] },
      merge: (words: string[]) => fake.later('merge', words[0]),
    }),
    fetchIfStale: async (_git: unknown, root: string, branch: string, options?: { nonInteractive?: boolean; signal?: AbortSignal }) => {
      if (Boolean(options?.nonInteractive) !== Boolean(options?.signal)) throw new TypeError('A fetch with nobody there has an end too.');
      return (await fake.later('fetch', root, branch, options?.nonInteractive ?? false)) ?? `origin/${branch}`;
    },
    checkOutRef: (_git: unknown, { directory, ref }: { directory: string; ref: string }) => fake.later('check-out', directory, ref),
    trackFeatureUsed: (feature: string) => { fake.ask('feature', feature); },
    resolveSpawnAccount: async (agent: string, chosen?: string | null, conversation?: string | null, resumed?: object) => {
      if (conversation !== undefined) throw new TypeError('A Command Terminal names no account of a conversation.');
      return (await fake.later('resolve-account', agent, chosen ?? null, resumed ?? null)) ?? null;
    },
    resolveFreshAgentSessionId: async (_adapter: unknown, input: { cliPath: string; workingDirectory: string; permissionMode: string; prompt?: string; place: { kind: string } | null }) =>
      (await fake.later('fresh-id', input.cliPath, input.workingDirectory, input.permissionMode, input.prompt ?? null, placeName(input.place))) ?? { agentSessionId: null, sessionIdCreation: 'not_asked' },
    resolveSavedPromptMessage: (_context: unknown, projectPath: string, promptId: string) => fake.ask('saved-prompt', projectPath, promptId),
    sendBoardPromptToCommandTerminal: (_context: unknown, sessionId: unknown, promptId: unknown) => fake.later('send-prompt', sessionId, promptId),
    pullHostFilesFor: ofHost(async (_adapter: unknown, root: string, place: { kind: string } | null) => ((await fake.later('pull-files', root, placeName(place))) ? { abandon: () => { fake.ask('abandon-files'); } } : null)),
    pushHostFilesForSpawn: async (files: object | null, sessionId: string, onFailure: () => void) => {
      if (!files) return;
      try {
        await fake.later('push-files', sessionId);
      } catch (error) {
        onFailure();
        throw error;
      }
    },
    awaitQueuedSessionStart: async (_context: unknown, sessionId: string) => (await fake.later('queued-started', sessionId)) ?? false,
    deliverOpeningPromptAndWait: (_context: unknown, input: { taskId: string; sessionId: string; prompt: string; verifier: unknown; singleSubmit: boolean }) => {
      if (input.verifier !== null || !input.singleSubmit) throw new TypeError('An opening is sent once and not verified.');
      return fake.later('deliver', input.taskId, input.sessionId, input.prompt);
    },
    releaseCommandHold: (_adapter: unknown, root: string, sessionId: string) => { fake.ask('release-hold', root, sessionId); },
    reportPreflightFailure: ({ cause, error, agent, startPath }: { cause: string; error: Error; agent: string | null; startPath: string }) => { log(['preflight', cause, error.message, agent ?? null, startPath]); },
    resolveRemoteLaunch: async ({ projectPath, cwd, adapter }: { projectPath: string; cwd: string; adapter: { displayName: string; remoteCliName?: string } }) => {
      const launch = (await fake.later('resolve-launch', projectPath, cwd, adapter.displayName, adapter.remoteCliName ?? null)) as { target: StoredCliTarget; remote: object } | null;
      return launch ? { place: placeFromStored(launch.target), remote: launch.remote } : null;
    },
    reapTaskLeftovers: async (_context: unknown, cwd: string, tasks: Array<{ id: string; title: string }>, options: { wslDistros: string[]; skipStopScript: boolean; caller: string; onIncomplete: () => void }) => {
      if (!options.skipStopScript || options.caller !== 'lost_command_terminal' || tasks.length !== 1) throw new TypeError('Not the reap of a lost terminal.');
      if ((await fake.later('reap', cwd, tasks[0].id, tasks[0].title, options.wslDistros)) === 'failed') options.onIncomplete();
    },
  }, () => ({
    destroyLanesForTask, clearBrowserPaneReason, releaseViewportOverridesForSession, releaseThrottlesForSession, discardAnnotationDraft, broadcast, endCommandTerminalShellPane, isShuttingDown,
    stopBackgroundSessionOnAccount, resolveSpawnCli, gitAt, fetchIfStale, checkOutRef, trackFeatureUsed, resolveSpawnAccount, resolveFreshAgentSessionId, resolveSavedPromptMessage,
    sendBoardPromptToCommandTerminal, pullHostFilesFor, pushHostFilesForSpawn, awaitQueuedSessionStart, deliverOpeningPromptAndWait, releaseCommandHold, reportPreflightFailure, resolveRemoteLaunch,
    reapTaskLeftovers,
  }));

  history.start();
  installCommandTerminalBrowserCleanup(context, {
    willRestore: (one) => restores.isRestorableAfterHostLoss(context, one),
    isSlotStarting: terminals.isCommandTerminalSlotStarting,
  });
  const handlers: Record<string, Handler> = {};
  provideElectron({ ipcMain: { handle: (channel: string, handler: Handler) => { handlers[channel] = handler; } } });
  terminals.registerTransientSessionHandlers(context);
  restores.registerCommandTerminalRestoreHandlers(context);
  const message = (channel: string) => (...values: unknown[]) => handlers[channel](null, ...values);

  const lost: restores.LostCommandTerminal[] = [];
  let ended: terminals.EndedCommandTerminalRestart | undefined;
  const stillSafe = () => (fake.ask('still-safe') ?? true) as boolean;
  return {
    end: () => {
      restore();
      Object.assign(TaskReapReportHold.prototype, { settle });
      Object.assign(agentRegistry, { adapters: registered });
      for (const [owner, names] of [
        [browserPaneRegistry, ['getByTaskId', 'markDeliberateClose', 'forgetIdleClose']], [browserUrlStore, ['clear']], [commandTerminalBrowserStore, ['clear']], [popOutWindowManager, ['has', 'close']],
      ] as Array<[object, string[]]>) for (const name of names) Reflect.deleteProperty(owner, name);
    },
    // From here on the app answers this.
    now: answer,
    sql: (projectId: string, statement: string) => { projectDbs.get(projectId)!.exec(statement); },
    rows: () => projectDbs.get('p')!.prepare('SELECT * FROM command_terminal_history ORDER BY agent_session_id').all(),
    live: () => sessions().map((one) => [one.id, one.commandTerminalSlot ?? null, one.status]),
    remotes: () => listRemoteCommandTerminals('p'),
    'slot-starting': terminals.isCommandTerminalSlotStarting,
    start: async (input: terminals.StartCommandTerminalInput, how?: terminals.CommandTerminalRestoreStart) => {
      try {
        return await terminals.startCommandTerminal(context, input, how);
      } catch (error) {
        if (error instanceof terminals.CommandTerminalStartError) log(['refused', error.name, error.code]);
        throw error;
      }
    },
    list: message(IPC.COMMAND_TERMINAL_HISTORY_LIST),
    'rename-row': message(IPC.COMMAND_TERMINAL_HISTORY_RENAME),
    'remove-row': message(IPC.COMMAND_TERMINAL_HISTORY_REMOVE),
    'search-rows': message(IPC.COMMAND_TERMINAL_HISTORY_SEARCH),
    wait: message(IPC.COMMAND_TERMINAL_RESTORE_WAIT),
    spawn: message(IPC.SESSION_SPAWN_TRANSIENT),
    'set-branch': message(IPC.SESSION_SET_TRANSIENT_BRANCH),
    'rename-terminal': message(IPC.SESSION_RENAME_TRANSIENT),
    'send-prompt': message(IPC.SESSION_SEND_BOARD_PROMPT),
    kill: message(IPC.SESSION_KILL_TRANSIENT),
    inject: message(IPC.SESSION_INJECT_SETTINGS),
    restartability: (sessionId: string) => terminals.commandTerminalRestartability(context, sessionId),
    'restart-on': (sessionId: string, accountId: string, prompt: string | null, told: string | null) =>
      terminals.restartCommandTerminalOn(context, sessionId, accountId, prompt ?? undefined, stillSafe, told ?? undefined),
    'end-for-restart': (sessionId: string) => {
      const answered = terminals.endCommandTerminalForRestart(context, sessionId, stillSafe);
      if (typeof answered === 'string') return answered;
      ended = answered;
      return { accountId: answered.accountId };
    },
    'start-again': (options: { accountId?: string; prompt?: string; sessionStartContext?: string }) => ended!.startAgain(options),
    'give-up': () => { ended!.giveUp(); },
    claim: (projectId: string) => restores.claimCommandTerminalRestore(context, projectId),
    'start-restore': (projectId: string) => restores.startCommandTerminalRestore(context, projectId),
    'skip-restore': (projectId: string) => restores.skipCommandTerminalRestore(context, projectId),
    forget: (projectId: string) => restores.forgetCommandTerminalRestore(context, projectId),
    // The pty host went down with this terminal.
    lose: (sessionId: string) => {
      const row = { ...sessionOf(sessionId)!, status: 'exited', exitCode: PTY_HOST_LOST_EXIT_CODE } as Session;
      drop(sessionId);
      emit('session-removed', sessionId, row);
      const one = restores.claimLostCommandTerminal(context, row);
      if (one) lost.push(one);
      return one && [one.agentSessionId, one.sessionId, one.slot, one.claimed, one.ended.agentName ?? null, one.ended.cwd, one.ended.cliTarget, one.task.id, one.task.title, one.wslDistros];
    },
    'restore-lost': (projectId: string) => restores.restoreLostCommandTerminals(context, projectId, lost),
    link: (hostId: string, state: string) => { emit('remote-link', { hostId, state }); },
    'tell-conversation': (sessionId: string, agentSessionId: string) => { emit('agent-session-id', sessionId, sessionOf(sessionId)?.taskId ?? 'gone', 'p', agentSessionId); },
  };
}
