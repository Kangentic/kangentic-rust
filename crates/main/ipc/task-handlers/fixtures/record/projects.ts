// The messages about projects: the sidebar's rows, and how a project is opened, brought back and deleted.
import { EventEmitter } from 'node:events';
import fs from 'node:fs';
import { agentRegistry } from '../../../../../../src/main/agent/agent-registry';
import { readFileTracking } from '../../../../../../src/main/agent/shared/git-exclude';
import { trackEvent } from '../../../../../../src/main/analytics/analytics';
import { wasSentToErrorReporting } from '../../../../../../src/main/analytics/handled-report';
import { trackMilestone } from '../../../../../../src/main/analytics/usage';
import { endDesignAgentsOfProject } from '../../../../../../src/main/artifacts/design-agent';
import { chooseFirstDesignAgent } from '../../../../../../src/main/artifacts/first-design-agent';
import { trackBootWork } from '../../../../../../src/main/boot-settle';
import { destroyLanesForTask } from '../../../../../../src/main/browser/browser-lane-manager';
import { forgetDesignBrowser } from '../../../../../../src/main/browser/design-browser';
import { forgetAgentControl } from '../../../../../../src/main/browser/passkey-guard';
import { applyRuntimeConfig } from '../../../../../../src/main/config/apply-runtime-config';
import { PATHS } from '../../../../../../src/main/config/paths';
import { closeProjectDb, projectDbs } from '../../../../../../src/main/db/database';
import { setGlobalDbFailureNotifier } from '../../../../../../src/main/db/soft-db';
import { dbReporter } from '../../../../../../src/main/db/db-report';
import { ensureGitRepo, hasCommits, isGitRepo, isInsideWorktree } from '../../../../../../src/main/git/git-checks';
import { gitFetchScheduler } from '../../../../../../src/main/git/git-fetch-scheduler';
import originalFs from '../../../../../../src/main/git/original-fs';
import { remoteGitRunnerFor } from '../../../../../../src/main/git/remote-git';
import { probeGitOnHost } from '../../../../../../src/main/git/remote-git-probe';
import { removeFolderWithinBudget } from '../../../../../../src/main/git/remove-folder-within-budget';
import { deleteRemovedWorktreesNow } from '../../../../../../src/main/git/removed-worktrees';
import { removeWithRetry } from '../../../../../../src/main/git/rm-with-retry';
import { readWorktreeHeadUnqueued } from '../../../../../../src/main/git/worktree-head';
import { clearWorktreeLinks } from '../../../../../../src/main/git/worktree-links';
import { holderTreeOf, prepareWorktreeForRemoval, WorktreeManager } from '../../../../../../src/main/git/worktree-manager';
import { describeWorktreeHolders } from '../../../../../../src/main/git/zombie-reaper';
import { holdTaskMessage, resetHeldMessagesForTests } from '../../../../../../src/main/held-messages/held-messages';
import { claimCommandTerminalRestore, forgetCommandTerminalRestore, restoreLostCommandTerminals, skipCommandTerminalRestore, startCommandTerminalRestore } from '../../../../../../src/main/ipc/handlers/command-terminal-restore';
import * as projects from '../../../../../../src/main/ipc/handlers/projects';
import { autoSpawnForTask, resolveInjectionVerifier } from '../../../../../../src/main/ipc/helpers/agent-spawn';
import { leftoverSweepOptions, reapTaskLeftovers } from '../../../../../../src/main/ipc/helpers/task-cleanup';
import { deliverOwedMessages } from '../../../../../../src/main/ipc/helpers/owed-message-delivery';
import { clearProjectEntrySearchCache } from '../../../../../../src/main/ipc/helpers/project-entry-search';
import { ensureLocalIgnores } from '../../../../../../src/main/ipc/helpers/project-setup';
import { recoveryReporter } from '../../../../../../src/main/ipc/helpers/recovery-report';
import { listRemoteCommandTerminals, recoverRemoteCommandTerminals } from '../../../../../../src/main/ipc/helpers/remote-command-terminals';
import { discardProjectSpares, sweepSpareWorktreesAtOpen } from '../../../../../../src/main/ipc/helpers/spare-worktrees';
import { notifyConversationExpired } from '../../../../../../src/main/ipc/helpers/task-git';
import { refreshIssueLinkTitles } from '../../../../../../src/main/issue-links/issue-link-refresh';
import { popOutWindowManager } from '../../../../../../src/main/pop-out/pop-out-window-manager';
import { prRefreshScheduler } from '../../../../../../src/main/pr/pr-refresh-scheduler';
import { verifyProjectOwnership } from '../../../../../../src/main/project-ownership/project-ownership';
import { LOG_HAS_DETAILS_REASON } from '../../../../../../src/main/remote/remote-board-config';
import { retrievalClient } from '../../../../../../src/main/retrieval/retrieval-client';
import { retrievalService } from '../../../../../../src/main/retrieval/retrieval-service';
import { isShuttingDown } from '../../../../../../src/main/shutdown-state';
import { cleanupStaleResourcesAsync, sweepAutomationRuns } from '../../../../../../src/main/transition-engine/resource-cleanup';
import { autoSpawnTasks, resumeSuspendedSessions } from '../../../../../../src/main/transition-engine/session-startup';
import { spawnOffMain } from '../../../../../../src/main/utility-process/off-main-spawn';
import { endWorkflowAgentsOfProject } from '../../../../../../src/main/workflows/workflow-agent';
import { detachProjectFromWorkflows } from '../../../../../../src/main/workflows/workflow-project-delete';
import type { Project, ProjectCreateInput, Session, Task } from '../../../../../../src/shared/types';
import { contextOf, Fake, openDatabases, replace, reportsTo, type World } from '../../../task-lifecycle/fixtures/record/world';
import { scenarios, textOf, type Call, type Log, type Methods } from '../../../../automations/fixtures/record/steps';
import { EXECUTING, row, session as record, task } from '../../../../db/repositories/fixtures/record/harness';
import { Messages } from './messages';
import { live, rowsOf } from './sessions';

interface ProjectWorld extends World {
  files?: Record<string, string>;
}

/** What a resume does before it answers. */
interface Resumed { expired?: object; replayed?: object; owed?: object; snapshot?: string }
type Options = Record<string, any>;

const sortedIds = (ids?: Iterable<string> | null) => (ids ? [...ids].sort() : null);
const filesNow = () => (globalThis as unknown as { portRecordFiles: { files: Map<string, Buffer> } }).portRecordFiles.files;

/** The names of this module that the others keep to themselves. */
const inFlight = () => Object.values(projects as unknown as Record<string, unknown>).filter((value): value is Set<string> => value instanceof Set);

function app(world: ProjectWorld, log: Log): Methods {
  const fake = new Fake(world, log);
  openDatabases(world);
  resetHeldMessagesForTests();
  const full = (project: object) => ({
    name: 'Project', github_url: null, default_agent: 'claude', default_model: null, default_effort: null, group_id: null, position: 0, last_opened: 't', created_at: 't', ...project,
  }) as unknown as Project;
  const all = () => (world.projects ?? []).map(full);
  const find = (id: string) => all().find((project) => project.id === id);
  const changed = (name: string) => (id: string, value: unknown) => { fake.ask(name, id, value); return find(id); };
  const onHost = (hostId: string) => { fake.quiet('on-host-fails'); return all().filter((project) => project.remote?.hostId === hostId); };
  const projectRepo = {
    getById: (id: string) => {
      if (id === 'broken') throw new Error('The projects cannot be read');
      return find(id);
    },
    list: () => { fake.quiet('list-fails'); return all(); },
    listHidden: () => [],
    listOnHost: onHost,
    getLastOpened: () => all()[0],
    updateLastOpened: (id: string) => { fake.ask('touch', id); },
    delete: (id: string) => { fake.ask('delete', id); },
    create: (input: ProjectCreateInput) => { fake.ask('create', input); return full({ ...JSON.parse(JSON.stringify(input)), id: 'made' }); },
    reorder: (ids: string[]) => { fake.ask('reorder', ids); },
    setGroup: changed('set-group'), rename: changed('rename'), setDefaultAgent: changed('set-agent'), setDefaultModel: changed('set-model'), setDefaultEffort: changed('set-effort'),
  };
  const group = (id: string) => ({ id, name: 'Group', position: 0, is_collapsed: false });
  const projectGroupRepo = {
    list: () => { fake.quiet('groups-fail'); return [group('g')]; },
    create: ({ name }: { name: string }) => { fake.ask('create-group', name); return group('new'); },
    update: (id: string, name: string) => { fake.ask('update-group', id, name); return group(id); },
    delete: (id: string) => { fake.ask('delete-group', id); },
    reorder: (ids: string[]) => { fake.ask('reorder-groups', ids); },
    setCollapsed: (id: string, collapsed: boolean) => { fake.ask('collapse-group', id, collapsed); },
  };
  const recovered = new Set<string>();
  const remoteHosting = fake.quiet('hosts') ? {
    status: { get: (hostId: string) => ({ state: fake.quiet('connected', hostId) ? 'connected' : 'connecting' }) },
    hosts: {
      getById: (hostId: string) => ({ reveal_pending: fake.quiet('reveal', hostId) ?? false }),
      clearRevealPending: (hostId: string) => { fake.ask('clear-reveal', hostId); },
    },
    hostService: {
      snapshot: async (hostId: string) => ({ sessions: await fake.later('snapshot', hostId) }),
      endSessionsLeftRunning: async (hostId: string, projectIds: Set<string>, options?: { keepSessionIds: Set<string> }) =>
        (await fake.later('end-left-running', hostId, sortedIds(projectIds), sortedIds(options?.keepSessionIds ?? []))) ?? 0,
    },
    considerProgramUpdate: (hostId: string) => { fake.ask('consider-update', hostId); },
    expectFirstConnect: (hostId: string) => { fake.ask('expect-connect', hostId); },
    admin: fake.quiet('no-admin') ? null : { removeShellFolder: async (folder: string) => (await fake.later('remove-shell-folder', folder)) ?? null },
  } : undefined;
  const sessions = () => (fake.quiet('sessions') ?? []) as Session[];
  const context = contextOf(fake, {
    kill: (id: string) => { fake.ask('kill', id); },
    awaitExit: (id: string) => fake.later('exit', id),
    remove: (id: string) => { fake.ask('remove', id); },
    removeByTaskId: (taskId: string) => fake.later('remove-of-task', taskId),
    closeProjectInPtyHost: (id: string) => fake.later('close-in-host', id),
    getSession: (id: string) => sessions().find((session) => session.id === id),
    agentStartPending: () => false,
  }, {
    projectRepo, projectGroupRepo, remoteHosting,
    configManager: {
      load: () => { fake.ask('global-config'); return { agent: { cliPaths: {} } }; },
      getEffectiveConfig: (path: string) => { fake.ask('effective-config', path); return { mcpServer: { enabled: fake.quiet('mcp-enabled') ?? true } }; },
      loadProjectOverrides: () => null,
      saveProjectOverrides: () => true,
      getProjectOverridableDefaults: () => ({}),
    },
    mcpServerHandle: { urlForProject: (id: string) => `http://127.0.0.1:4000/mcp/${id}`, token: 'secret' },
    boardEvents: { emitBoardChanged: (event: object) => { fake.ask('board-changed', event); } },
    boardConfigManager: {
      attach: (id: string, path: string) => { fake.ask('attach-board', id, path); },
      detach: () => { fake.ask('detach-board-config'); },
      readyForReconcile: () => (fake.quiet('host-config') ? fake.later('host-config') : null),
      teamReconcileBlockedReason: () => (fake.quiet('board-blocked') ? LOG_HAS_DETAILS_REASON : null),
      exists: () => fake.quiet('has-board') ?? true,
      applyConfigOnOpen: () => fake.ask('apply-board') ?? [],
      exportFromDb: () => { fake.ask('export-board'); },
      sendOpenWarnings: (id: string, warnings: string[]) => { fake.ask('open-warnings', id, warnings); },
      getBoardProfiles: (path: string) => fake.ask('profiles', path) ?? [],
      getDefaultBaseBranchForPath: (path: string) => fake.ask('base-branch', path) ?? undefined,
    },
    recoveredProjects: Object.assign(recovered, { delete: (id: string) => { fake.ask('forget-opened', id); return Set.prototype.delete.call(recovered, id); } }),
    snapshottedProjects: new Set<string>(),
  });
  const agents = () => (fake.quiet('agent-names') ?? []) as string[];
  const saved = [agentRegistry, PATHS, WorktreeManager, WorktreeManager.prototype, prRefreshScheduler, gitFetchScheduler, retrievalService, retrievalClient, popOutWindowManager, recoveryReporter, dbReporter]
    .map((target) => ({ target: target as unknown as Record<string, unknown>, own: Object.getOwnPropertyDescriptors(target) }));
  const put = (target: object, stubs: Record<string, unknown>) => {
    for (const [name, value] of Object.entries(stubs)) Object.defineProperty(target, name, { value, configurable: true, writable: true });
  };
  put(agentRegistry, {
    list: agents, has: (name: string) => agents().includes(name),
    get: (name: string) => ({ removeHooks: (folder: string) => { fake.ask('remove-hooks', name, folder); } }),
  });
  put(PATHS, { projectDb: (id: string) => `/data/projects/${id}.db` });
  put(WorktreeManager, { clearQueue: (path: string) => { fake.ask('clear-queue', path); } });
  put(WorktreeManager.prototype, {
    withLock: (work: () => Promise<unknown>, { label }: { label: string }) => {
      if (label !== 'project-delete-worktree') throw new TypeError(`The lock is labeled ${label}`);
      return work();
    },
    removeWorktree: (path: string, options: { owner: object; caller: string; reapLeftRunning: boolean }) => fake.later('remove-worktree', path, options.owner, options.caller, options.reapLeftRunning),
  });
  put(prRefreshScheduler, { stop: (id: string) => { fake.ask('stop-pull-requests', id); }, startForProject: (_context: unknown, project: Project) => { fake.ask('start-pull-requests', project.id); } });
  put(gitFetchScheduler, { stop: (id: string) => { fake.ask('stop-fetches', id); }, startForProject: (_context: unknown, project: Project) => { fake.ask('start-fetches', project.id); } });
  put(retrievalService, {
    stop: (id: string) => { fake.ask('stop-retrieval', id); }, startForProject: (_context: unknown, project: Project) => { fake.ask('start-retrieval', project.id); },
    reconcileEmbedWorker: () => { fake.ask('reconcile-embed-worker', context.currentProjectId); },
  });
  put(retrievalClient, {
    closeProject: (id: string) => fake.later('close-index', id),
    call: async (method: string, { sessionsDir, sessionIds }: { sessionsDir: string; sessionIds: string[] }, { timeoutMs }: { timeoutMs: number | null }) => {
      if (method !== 'sessions.replayToolBreakdowns' || timeoutMs !== null) throw new TypeError(`${method} is asked with ${timeoutMs}`);
      return (await fake.later('replay-tools', sessionsDir, sessionIds)) ?? { breakdowns: {}, unreadable: [] };
    },
  });
  put(popOutWindowManager, {
    closeForTask: ({ projectId, taskId }: { projectId: string; taskId: string }) => fake.ask('close-pop-outs', projectId, taskId) ?? 0,
    listOpenKeys: () => fake.quiet('pop-outs') ?? [],
  });
  put(recoveryReporter, { report: reportsTo(log, 'project_recovery') });
  put(dbReporter, { report: reportsTo(log, 'db') });
  setGlobalDbFailureNotifier((error, operation) => { log(['database-notice', textOf(error), operation]); });
  const uncaught = (error: unknown) => { log(['uncaught', textOf(error)]); };
  process.on('unhandledRejection', uncaught);
  const profileNames = (profiles: Array<{ name: string }>) => profiles.map(({ name }) => name);
  const git = () => {
    const child = Object.assign(new EventEmitter(), { stdout: new EventEmitter(), stderr: { resume: () => undefined }, stdin: { write: () => undefined, end: () => { queueMicrotask(() => child.emit('close', 128)); } } });
    return { child, hosted: true, stop: () => undefined };
  };
  const stubs = {
    resumeSuspendedSessions: async (id: string, _path: string, _sessions: unknown, _config: unknown, _agent: unknown, _tools: unknown, _model: unknown, _effort: unknown, profiles: Array<{ name: string }>, options: Options) => {
      const told = ((await fake.later('resume', id, {
        profiles: profileNames(profiles), only: sortedIds(options.onlySessionIds), regardless: options.resumeRegardless ?? false, branch: options.boardDefaultBaseBranch, rejoins: 'rejoinRemote' in options,
      })) ?? {}) as Resumed;
      if (told.expired) options.onConversationExpired(told.expired);
      if (told.replayed) options.onOwedPromptReplayed(told.replayed);
      if (told.owed) options.onMessagesOwed(told.owed);
      if (told.snapshot) {
        await options.rejoinRemote.snapshot(told.snapshot).then(
          (snapshot: { sessions: object[] }) => log(['snapshot-of', snapshot.sessions.length]), (error: unknown) => log(['no-snapshot', textOf(error)]),
        );
      }
    },
    autoSpawnTasks: async (id: string, _path: string, _sessions: unknown, _config: unknown, _agent: unknown, _tools: unknown, _model: unknown, _effort: unknown, profiles: Array<{ name: string }>, options: Options) => {
      const { lostScope, startFirstAgent } = options;
      const first = (await fake.later('auto-spawn', id, {
        profiles: profileNames(profiles), lost: lostScope ? [sortedIds(lostScope.taskIds), sortedIds(lostScope.lostSessionIds)] : null, starts: startFirstAgent !== undefined,
      })) as { task: string; lane: string } | undefined;
      if (first) await startFirstAgent({ id: first.task, title: 'One' }, first.lane);
    },
    autoSpawnForTask: (_context: unknown, id: string, asked: Task, laneId: string, { startPath }: { startPath: string }) => fake.later('first-agent', id, asked.id, laneId, startPath),
    claimCommandTerminalRestore: (_context: unknown, id: string) => { fake.ask('claim-terminals', id); },
    startCommandTerminalRestore: async (_context: unknown, id: string) => { fake.ask('start-terminals', id); },
    skipCommandTerminalRestore: (_context: unknown, id: string) => { fake.ask('skip-terminals', id); },
    forgetCommandTerminalRestore: (_context: unknown, id: string) => { fake.ask('forget-terminal-restore', id); },
    restoreLostCommandTerminals: (_context: unknown, id: string, lost: object[]) => fake.later('restore-terminals', id, lost),
    listRemoteCommandTerminals: (id: string) => fake.quiet('hosted', id) ?? [],
    recoverRemoteCommandTerminals: (_context: unknown, project: Project) => fake.later('recover-hosted', project.id),
    verifyProjectOwnership: async (path: string) => {
      const standing = (await fake.later('verify', path)) ?? {};
      return { kind: 'owned', ownership: { projectPath: path }, ...(standing as object) };
    },
    cleanupStaleResourcesAsync: async ({ projectPath }: { projectPath: string }, ...rest: unknown[]) => {
      const [onRunsInterrupted, , keep] = rest.slice(6) as [(count: number) => void, object, Set<string> | undefined];
      const count = Number((await fake.later('clean-stale', projectPath, sortedIds(keep ?? []))) ?? 0);
      if (count > 0) onRunsInterrupted(count);
    },
    leftoverSweepOptions: () => ({}),
    sweepAutomationRuns: () => fake.ask('sweep-runs') ?? 0,
    sweepSpareWorktreesAtOpen: (_context: unknown, { projectPath }: { projectPath: string }) => { fake.ask('sweep-spares', projectPath); },
    refreshIssueLinkTitles: async (id: string) => (await fake.later('issue-titles', id)) ?? [],
    prepareWorktreeForRemoval: async (_path: string, profile: string) => { if (profile !== 'thorough') throw new TypeError(profile); },
    removeWithRetry: (folder: string, { budgetMs }: { budgetMs: number }) => fake.later('remove-claude-folder', folder, budgetMs),
    isGitRepo: () => fake.quiet('is-git') ?? false,
    isInsideWorktree: () => fake.quiet('inside-worktree') ?? false,
    ensureGitRepo: (path: string) => fake.later('ensure-git', path),
    hasCommits: async () => fake.quiet('has-commits') ?? false,
    readWorktreeHeadUnqueued: async () => ({ branch: fake.quiet('branch') ?? null }),
    remoteGitRunnerFor: (path: string) => (fake.quiet('is-on-host') ? { path } : null),
    probeGitOnHost: ({ path }: { path: string }) => fake.later('probe-host', path),
    readFileTracking: async (path: string, file: string) => (await fake.later('tracking', path, file)) ?? 'untracked',
    discardProjectSpares: (_context: unknown, path: string, taskId: string | null) => { if (taskId !== null) throw new TypeError(taskId); return fake.later('discard-spares', path); },
    closeProjectDb: (id: string) => { fake.ask('close-database', id); },
    applyRuntimeConfig: (_sessions: unknown, _config: unknown, path: string) => { fake.ask('runtime-config', path); },
    ensureLocalIgnores: (path: string) => fake.later('local-ignores', path),
    reapTaskLeftovers: async (_context: unknown, path: string, tasks: Task[], { caller }: { caller: string }) => ({
      tasksLeftRunningInWorktree: new Set(((await fake.later('end-leftovers', path, tasks.map(({ id }) => id), caller)) ?? []) as string[]),
    }),
    endWorkflowAgentsOfProject: (_context: unknown, id: string) => fake.later('end-workflow-agents', id),
    endDesignAgentsOfProject: (_context: unknown, id: string) => fake.later('end-design-agents', id),
    detachProjectFromWorkflows: (_context: unknown, id: string) => { fake.ask('detach-workflows', id); },
    notifyConversationExpired: (_context: unknown, notice: object) => { fake.ask('expired', notice); },
    resolveInjectionVerifier: (agent: string | null, _sessions: unknown, taskId: string) => (fake.ask('verifier', agent, taskId) ? async () => true : null),
    deliverOwedMessages: (_context: unknown, _sessions: unknown, owed: Options) => { fake.ask('deliver-owed', owed.projectId, owed.taskId, owed.sessionId, owed.messages, owed.verifier !== null); },
    trackEvent: (name: string, more?: object) => { fake.ask('track-event', name, ...(more ? [more] : [])); },
    trackMilestone: (step: string) => { fake.ask('track-milestone', step); },
    chooseFirstDesignAgent: async () => { await fake.later('first-design-agent'); },
    isShuttingDown: () => fake.quiet('shutting-down') ?? false,
    trackBootWork: () => { log(['boot-work']); },
    wasSentToErrorReporting: () => fake.quiet('was-sent') ?? false,
    deleteRemovedWorktreesNow: async (path: string) => (await fake.later('delete-removed', path)) ?? false,
    clearWorktreeLinks: async (path: string) => (await fake.later('clear-links', path)) ?? true,
    removeFolderWithinBudget: (folder: string) => fake.later('remove-folder', folder),
    destroyLanesForTask: (taskId: string) => fake.ask('destroy-lanes', taskId) ?? 0,
    forgetDesignBrowser: (taskId: string) => fake.ask('forget-design-browser', taskId) ?? 0,
    forgetAgentControl: (id: string | null, taskId: string) => { fake.ask('forget-agent-control', id, taskId); },
    describeWorktreeHolders: (folder: string) => fake.later('holders', folder),
    holderTreeOf: () => 'own_tree',
    spawnOffMain: git,
    // The name that the bundle gives to what the file exports.
    original_fs_default: fs,
  };
  const restore = replace(stubs, () => ({
    resumeSuspendedSessions, autoSpawnTasks, autoSpawnForTask, claimCommandTerminalRestore, startCommandTerminalRestore,
    skipCommandTerminalRestore, forgetCommandTerminalRestore, restoreLostCommandTerminals,
    listRemoteCommandTerminals, recoverRemoteCommandTerminals, verifyProjectOwnership, cleanupStaleResourcesAsync, leftoverSweepOptions, sweepAutomationRuns, sweepSpareWorktreesAtOpen, refreshIssueLinkTitles,
    prepareWorktreeForRemoval, removeWithRetry, isGitRepo, isInsideWorktree, ensureGitRepo, hasCommits, readWorktreeHeadUnqueued, remoteGitRunnerFor, probeGitOnHost, readFileTracking, discardProjectSpares, closeProjectDb,
    applyRuntimeConfig, ensureLocalIgnores, reapTaskLeftovers, endWorkflowAgentsOfProject, endDesignAgentsOfProject, detachProjectFromWorkflows, notifyConversationExpired, resolveInjectionVerifier, deliverOwedMessages,
    trackEvent, trackMilestone, chooseFirstDesignAgent, isShuttingDown, trackBootWork, wasSentToErrorReporting, deleteRemovedWorktreesNow, clearWorktreeLinks, removeFolderWithinBudget, destroyLanesForTask,
    forgetDesignBrowser, forgetAgentControl, describeWorktreeHolders, holderTreeOf, spawnOffMain, original_fs_default: originalFs,
  }));
  const messages = new Messages(() => projects.registerProjectHandlers(context));
  const byProject = <Value>(given: Record<string, Value>) => new Map(Object.entries(given));
  return {
    end: () => {
      for (const known of inFlight()) known.clear();
      for (const { target, own } of saved) {
        for (const name of Object.keys(Object.getOwnPropertyDescriptors(target))) if (!(name in own)) Reflect.deleteProperty(target, name);
        for (const [name, descriptor] of Object.entries(own)) if (descriptor.configurable) Object.defineProperty(target, name, descriptor);
      }
      setGlobalDbFailureNotifier(() => undefined);
      process.off('unhandledRejection', uncaught);
      clearProjectEntrySearchCache();
      restore();
    },
    now: (name: string, answer: unknown) => { world.answers = { ...world.answers, [name]: answer }; },
    execute: (project: string, statement: string) => { projectDbs.get(project)!.exec(statement); },
    rows: rowsOf,
    files: () => [...filesNow().keys()].sort(),
    text: (file: string) => filesNow().get(file)!.toString('utf8'),
    'write-file': (file: string, text: string) => { filesNow().set(file, Buffer.from(text)); },
    send: (channel: string, ...values: unknown[]) => messages.send({ id: 1 }, channel, ...values),
    'is-recovered': (id: string) => recovered.has(id),
    recovered: (...ids: string[]) => { for (const id of ids) recovered.add(id); },
    hold: (taskId: string, message: string) => { holdTaskMessage(context, { projectId: 'p', taskId, message }); },
    'delete-from-index': (id: string) => projects.deleteProjectFromIndex(context, id),
    prune: () => projects.pruneStaleWorktreeProjects(context),
    'host-first': (hostId: string) => projects.recoverRemoteProjectsOnHost(context, hostId),
    'host-again': (hostId: string) => projects.recoverRemoteCommandTerminalsOnHost(context, hostId),
    'host-lost': (lost: Record<string, string[]>, terminals: Record<string, never[]> = {}) =>
      projects.recoverSessionsAfterPtyHostLoss(context, byProject(Object.fromEntries(Object.entries(lost).map(([id, ids]) => [id, new Set(ids)]))), byProject(terminals)),
    'program-updated': (ended: Record<string, string[]>) => projects.resumeSessionsAfterProgramUpdate(context, byProject(Object.fromEntries(Object.entries(ended).map(([id, ids]) => [id, new Set(ids)])))),
    reveal: (hostId: string) => projects.revealHostProjects(context, hostId),
    activate: (...ids: string[]) => projects.activateProjects(context, ids.map((id) => find(id)!)),
    'activate-all': () => projects.activateAllProjects(context),
    'last-opened': () => projects.getLastOpenedProject(context)?.id,
  } as Methods;
}

const projectScenarios = (inputs: Array<[ProjectWorld, Call[]]>) => ({ ...scenarios(app, inputs), files: (world: ProjectWorld) => world.files ?? {}, platform: 'linux' });
const now = (name: string, answer: unknown): Call => ['now', name, answer];
const send = (channel: string, ...values: unknown[]): Call => ['send', `project:${channel}`, ...values];
const fails = (why: string) => ({ $throws: why });
const after = (milliseconds: number, value?: unknown) => ({ $after: milliseconds, $value: value });

const p = { id: 'p', name: 'One', path: '/p' };
const q = { id: 'q', name: 'Two', path: '/q' };
const far = { id: 'far', name: 'Far', path: '/shells/far', remote: { hostId: 'host-12345', path: '/home/dev/far' } } as unknown as typeof p;
const near = { id: 'near', name: 'Near', path: '/shells/near', remote: { hostId: 'host-12345', path: '/home/dev/near' } } as unknown as typeof p;
const HOST = 'host-12345';
const inP = { '/p/README.md': 'x', '/q/README.md': 'x', '/shells/far/a': 'x', '/shells/near/a': 'x' };
const world = (answers: object = {}, more: object = {}): ProjectWorld => ({ projects: [p, q], files: inP, sql: { p: [], q: [], far: [], near: [], made: [] }, ...more, answers: { ...answers } } as ProjectWorld);
const onHost = (answers: object = {}, more: object = {}) => world({ hosts: true, connected: { $by: { [HOST]: true } }, ...answers }, { projects: [p, far, near], ...more });

const ROWS: Array<[ProjectWorld, Call[]]> = [
  [world({ 'agent-names': ['claude', 'codex'] }, { open: { id: 'p', path: '/p' } }), [
    send('list'), send('getCurrent'), send('reorder', ['q', 'p']), send('setGroup', 'p', 'g'), send('setGroup', 'p', null), send('rename', 'p', 'New'), send('setDefaultAgent', 'p', 'codex'), send('setDefaultAgent', 'p', 'nobody'),
    send('setDefaultModel', 'p', 'opus'), send('setDefaultModel', 'p', null), send('setDefaultEffort', 'p', 'high'), send('setDefaultEffort', 'p', null), ['last-opened'], ['delete-from-index', 'p'],
    ['send', 'projectGroup:list'], ['send', 'projectGroup:create', { name: 'New' }], ['send', 'projectGroup:update', 'g', 'New'], ['send', 'projectGroup:delete', 'g'], ['send', 'projectGroup:reorder', ['g']], ['send', 'projectGroup:setCollapsed', 'g', true],
  ]],
  // What cannot be read is empty, and the user is told of the two lists.
  [world({ 'list-fails': fails('disk I/O error'), 'groups-fail': fails('disk I/O error'), rename: fails('disk I/O error') }, { open: { id: 'broken', path: '/b' } }), [
    send('list'), ['send', 'projectGroup:list'], send('getCurrent'), send('rename', 'p', 'New'), now('shutting-down', true), send('list'), send('getCurrent'),
  ]],
  [world({}, { projects: [] }), [send('getCurrent'), ['last-opened']]],
  [world({}, { open: { id: 'gone', path: '/gone' } }), [send('getCurrent'), send('relocate', 'gone', '/new')]],
];

const PROBES: Array<[ProjectWorld, Call[]]> = [
  [world({ 'is-git': true, 'has-commits': true, branch: 'main' }), [send('probePath', '/p'), send('probePath', '/x/../new'), send('probePath', '/p/README.md'), now('inside-worktree', true), now('has-commits', false), send('probePath', '/q')]],
  [world({ branch: 'main', 'has-commits': true }), [send('probePath', '/p'), now('list-fails', fails('disk I/O error')), send('probePath', '/p')]],
  [world({ 'is-on-host': true, 'probe-host': { isGitRepo: true, isInsideWorktree: false, hasCommits: true, currentBranch: 'main' } }), [send('probePath', '/p'), send('probePath', '/none'), now('probe-host', fails('The host is gone')), send('probePath', '/p')]],
  [world({ 'ensure-git': { ok: true, created: true, error: null } }), [send('ensureGit', '/x/../p'), now('ensure-git', { ok: false, created: false, error: 'No git' }), send('ensureGit', '/p')]],
  [world(), [send('searchEntries', { cwd: '/x/../p', query: 'read', limit: 5 }), send('searchEntries', { cwd: '/none', query: '', limit: 5 }), send('searchEntries', { cwd: '/p/README.md', query: '', limit: 5 })]],
  [world(), [send('create', { name: 'App', path: '/app' }), send('create', { name: 'App', path: '/app', default_agent: 'codex' })]],
];

const card = (changes: object = {}) => task('t', { display_id: 1, title: 'One', swimlane_id: EXECUTING, ...changes });
const NOTICE = { projectId: 'p', taskId: 't', taskTitle: 'One', lastActiveAt: null };
const REPLAYED = { projectId: 'p', taskId: 't', sessionId: 's', prompt: 'Do it.\n\nMore' };
const OWED = { projectId: 'p', taskId: 't', sessionId: 's', messages: [{ message: '/review', mode: 'immediate' }] };
const HELD: Call = ['rows', 'p', 'SELECT message, status, session_id FROM session_messages_sent ORDER BY rowid'];
const OPEN = send('open', 'p');
const FOREIGN = { kind: 'foreign', ownerDatabase: '/other/p.db' };
const UNCLAIMED = { kind: 'unclaimed' };
const attachment = (id: string, path: string) => row('task_attachments', { id, task_id: 't', filename: 'a.png', file_path: path, media_type: 'image/png', size_bytes: 1, created_at: 't' });
const used = record('s', 't', { tool_breakdown: JSON.stringify([{ toolName: 'Bash', callCount: 1, totalDurationMs: 9 }]) });
const REPAIRED: Call = ['rows', 'p', "SELECT value FROM schema_meta WHERE key LIKE 'tool_breakdown%'"];

// What reads a disk or a network answers after the work that does neither.
const LOOKED: Call = ['tick', 5];
// Two projects that come back at once answer one after the other.
const STAGGERED = { 'local-ignores': { $by: { '/p': after(5), '/q': after(10), '/shells/far': after(5), '/shells/near': after(10) } } };
const OPENED: Array<[ProjectWorld, Call[]]> = [
  // The first time, and then again.
  [world({ profiles: [{ id: 'a', name: 'Fast', columns: {} }], 'base-branch': 'develop', 'clean-stale': after(5, 2), 'issue-titles': after(10, ['t']), 'apply-board': ['A warning'] }), [
    OPEN, LOOKED, LOOKED, ['is-recovered', 'p'], send('getCurrent'), OPEN, LOOKED, LOOKED, send('open', 'q'), LOOKED, LOOKED, OPEN, LOOKED, LOOKED, REPAIRED,
  ]],
  [world({}, { sql: { p: [card()], q: [] } }), [send('open', 'gone'), send('open', 'broken'), ['now', 'touch', fails('The database is locked')], OPEN, ['is-recovered', 'p'], send('getCurrent')]],
  [world({}, { projects: [{ id: 'p', path: '/none' }] }), [OPEN]],
  // Whose folder it is.
  [world({ verify: FOREIGN, 'sweep-runs': 3 }), [OPEN]],
  [world({ verify: UNCLAIMED, 'sweep-runs': 3 }), [OPEN]],
  [world({ verify: UNCLAIMED, 'sweep-runs': 3 }, { windowGone: true }), [OPEN]],
  [world({ verify: UNCLAIMED }), [OPEN]],
  [world({ verify: fails('The folder is gone') }), [OPEN, ['is-recovered', 'p']]],
  // A pass that fails does not stop the next one.
  [world({ 'clean-stale': after(5, fails('EBUSY')), 'issue-titles': after(10, fails('No network')), resume: fails('No agents'), 'auto-spawn': fails('No column') }), [OPEN, LOOKED, LOOKED]],
  [world({ profiles: fails('Not a profile') }), [OPEN]],
  [world({ 'issue-titles': after(5, ['t']), send: { $by: { 'task:prLinkChanged': fails('The page is gone') } } }), [OPEN, LOOKED]],
  [world({ 'issue-titles': after(5, ['t']) }, { windowGone: true }), [OPEN, LOOKED]],
  [world({ 'issue-titles': after(50, ['t']) }), [OPEN, now('shutting-down', true), ['tick', 50]]],
  // Everything takes its time.
  [world({ verify: after(10), 'clean-stale': after(100, 1), 'issue-titles': after(50, []), resume: after(20), 'auto-spawn': after(20), 'local-ignores': after(500) }), [OPEN, ['tick', 10], ['tick', 20], ['tick', 20], ['tick', 50], ['tick', 400]]],
  // What the resume tells.
  [world({ resume: { expired: NOTICE, replayed: REPLAYED, owed: OWED }, verifier: true, sessions: [live('s')] }, { sql: { p: [card({ agent: 'claude' }), record('s', 't')], q: [] } }), [['hold', 't', 'More'], OPEN, HELD]],
  [world({ resume: { replayed: { ...REPLAYED, prompt: 'Another' }, owed: { ...OWED, taskId: 'nobody' } } }, { sql: { p: [card(), record('s', 't')], q: [] } }), [['hold', 't', 'More'], OPEN, HELD]],
  [world({ resume: { owed: { ...OWED, projectId: 'nowhere' } } }), [OPEN]],
  [world({ 'auto-spawn': { task: 't', lane: EXECUTING } }), [OPEN]],
  [world({ 'auto-spawn': { task: 't', lane: EXECUTING }, 'first-agent': fails('No worktree') }), [OPEN]],
  // A database without tables.
  [world({}, { projects: [{ id: 'nowhere', name: 'Bare', path: '/p' }] }), [send('open', 'nowhere')]],
  // Attachments that point at the folder the project had.
  [world({}, { sql: { p: [card(), attachment('a', '/old/.kangentic/tasks/t/attachments/a.png'), attachment('b', '/p/.kangentic/tasks/t/attachments/b.png')], q: [] }, files: { ...inP, '/p/.kangentic/tasks/t/attachments/a.png': 'a', '/p/.kangentic/tasks/t/attachments/b.png': 'b' } }), [
    OPEN, ['rows', 'p', 'SELECT id, file_path FROM task_attachments ORDER BY id'],
  ]],
  [world({}, { sql: { p: [card(), row('backlog_tasks', { id: 'b', title: 'b', position: 0, created_at: 't', updated_at: 't' }), row('backlog_attachments', { id: 'h', backlog_task_id: 'b', filename: 'a.png', file_path: '/old/.kangentic/backlog/b/attachments/a.png', media_type: 'image/png', size_bytes: 1, created_at: 't' })], q: [] }, files: { ...inP, '/p/.kangentic/backlog/b/attachments/a.png': 'a' } }), [
    OPEN, ['rows', 'p', 'SELECT id, file_path FROM backlog_attachments'],
  ]],
  // The durations of the tools are counted again once.
  [world({ 'replay-tools': { breakdowns: { s: [{ toolName: 'Bash', callCount: 1, totalDurationMs: 4 }] }, unreadable: [] } }, { sql: { p: [card(), used], q: [] } }), [OPEN, REPAIRED, ['rows', 'p', 'SELECT tool_breakdown FROM sessions']]],
  [world({ 'replay-tools': { breakdowns: {}, unreadable: ['s'] } }, { sql: { p: [card(), used], q: [] } }), [OPEN, REPAIRED]],
  [world({ 'replay-tools': after(50, { breakdowns: {}, unreadable: [] }) }, { sql: { p: [card(), used], q: [] } }), [OPEN, ['host-lost', { p: ['a'] }], OPEN, ['tick', 50], REPAIRED]],
  [world({ 'replay-tools': fails('The worker is down') }, { sql: { p: [card(), used], q: [] } }), [OPEN, REPAIRED]],
  // The board's files.
  [world({ 'board-blocked': true }), [OPEN]],
  [world({ 'has-board': false }), [OPEN]],
  [world({ 'apply-board': fails('The columns cannot be written') }), [OPEN]],
  [world({ 'host-config': after(50) }), [OPEN, ['tick', 50]]],
  [world({ 'host-config': after(50) }), [OPEN, send('open', 'q'), ['tick', 50]]],
  // The shape of the board.
  [world({ profiles: [{ id: 'a', name: 'Fast', columns: {} }] }, { sql: { p: [card(), "UPDATE swimlanes SET name = 'Mine' WHERE id = (SELECT id FROM swimlanes LIMIT 1)"], q: ["INSERT INTO swimlanes (id, name, position, color, created_at) VALUES ('more', 'More', 9, '#fff', 't')"] } }), [OPEN, send('open', 'q')]],
  [world({ 'shutting-down': true }), [OPEN, OPEN]],
];

const byPath = (path: string, overrides?: object) => send('openByPath', path, ...(overrides ? [overrides] : []));
// The check of the folder reads the disk, so what waits for the next turn of the loop comes first.
const TAKES = { verify: after(5) };
const BY_PATH: Array<[ProjectWorld, Call[]]> = [
  [world(TAKES), [byPath('/x/../p/'), LOOKED, send('getCurrent'), ['is-recovered', 'p'], byPath('/p'), OPEN, ['text', '/p/.kangentic/mcp-config.json']]],
  [world({ ...TAKES, 'mcp-enabled': false }, { files: { ...inP, '/new/a': 'x' } }), [byPath('/new', { name: 'Mine', defaultAgent: 'codex' }), LOOKED, ['is-recovered', 'made'], ['files']]],
  [world({}, { projects: [{ id: 'p', path: '/none' }] }), [byPath('/none'), byPath('/gone')]],
  [world({ verify: after(5, fails('The folder is gone')) }), [byPath('/p'), LOOKED]],
  [world({ ...TAKES, resume: fails('No agents'), 'auto-spawn': after(50) }), [byPath('/p'), LOOKED, ['tick', 50]]],
  [world({ 'list-fails': fails('disk I/O error') }), [byPath('/p')]],
  [world(TAKES, { projects: [{ id: 'nowhere', name: 'Bare', path: '/p' }] }), [byPath('/p'), LOOKED, byPath('/p')]],
];

const cards = [
  card({ session_id: 's', worktree_path: '/p/.kangentic/worktrees/1', branch_name: 'one' }), task('u', { display_id: 2, session_id: 'gone', worktree_path: '/elsewhere/2' }), task('v', { display_id: 3, worktree_path: '' }),
  task('w', { display_id: 4, archived_at: 't', session_id: 'old', worktree_path: '/p/.kangentic/worktrees/4' }),
];
const EXCLUDED = '*.log\n# kangentic: local project files (added once; delete a line to track that file)\n.kangentic/\n.claude/settings.local.json\nkangentic.local.json\nmine\n';
const kept = {
  ...inP, '/p/.kangentic/worktrees/1/a': 'x', '/p/.kangentic/worktrees/4/a': 'x', '/p/.kangentic/config.json': '{}', '/p/.claude/settings.local.json': '{}', '/p/kangentic.json': '{}', '/p/kangentic.local.json': '{}',
  '/p/.git/HEAD': 'ref: refs/heads/main', '/p/.git/info/exclude': EXCLUDED, '/data/projects/p.db': 'x', '/data/projects/p.db-wal': 'x', '/data/projects/p.db-shm': 'x', '/data/projects/q.db': 'x',
};
const deleted = (answers: object = {}, more: object = {}) => world({ 'agent-names': ['claude', 'codex'], 'is-git': true, ...answers }, { files: kept, sql: { p: cards, q: [] }, open: { id: 'p', path: '/p' }, ...more });
const DELETE = send('delete', 'p');
const running = [live('s'), live('other', { taskId: 'x' }), live('twice', { taskId: 'x' }), live('terminal', { taskId: '', transient: true }), live('hidden', { taskId: 'y', transient: true }), live('of-q', { projectId: 'q', taskId: 'z' }), live('bare', { taskId: '' })];
const WINDOWS = ['browser:p:x:task', 'changes:p:t', 'changes:q:z', 'odd'];
const DELETED: Array<[ProjectWorld, Call[]]> = [
  [deleted(), [['recovered', 'p'], DELETE, ['files'], ['text', '/p/.git/info/exclude'], send('getCurrent'), ['is-recovered', 'p']]],
  [deleted({ 'end-leftovers': ['t'], 'remove-worktree': fails('EBUSY') }, { open: { id: 'q', path: '/q' } }), [DELETE, send('getCurrent')]],
  // The worktree of one task is still being made, so its row names none.
  [deleted({}, { files: { ...kept, '/p/.kangentic/worktrees/5/a': 'x' }, sql: { p: [...cards, task('x', { display_id: 5 })], q: [] } }), [DELETE, ['files']]],
  [world(), [send('delete', 'nobody'), send('delete', 'broken'), now('delete', fails('The database is locked')), send('delete', 'nobody')]],
  // What stays because it is not the app's.
  [deleted({ 'is-git': false, tracking: 'tracked' }, { files: { ...kept, '/p/.claude/settings.json': '{}' } }), [DELETE, ['files']]],
  [deleted({ tracking: 'unknown', 'remove-claude-folder': fails('EBUSY') }), [DELETE, ['files']]],
  [deleted({ 'inside-worktree': true }), [DELETE, ['files']]],
  // The folder is gone already.
  [world({ sessions: running, 'pop-outs': WINDOWS }, { files: { '/data/projects/p.db': 'x' }, open: { id: 'p', path: '/p' } }), [DELETE, ['files'], send('getCurrent')]],
  // The tasks cannot be read.
  [deleted({ sessions: running, 'pop-outs': WINDOWS }, { projects: [{ id: 'nowhere', path: '/p' }], open: { id: 'q', path: '/q' } }), [send('delete', 'nowhere')]],
  // Something does not end.
  [deleted({ kill: { $by: { gone: fails('No such session') } }, remove: fails('No such session'), exit: after(100), 'detach-workflows': fails('The workflows are kept') }), [DELETE, ['tick', 100]]],
  [deleted({ exit: fails('The host is gone') }), [DELETE]],
  [deleted({ 'remove-of-task': { $by: { v: fails('The host is gone') } } }), [DELETE]],
  // One end fails, and the others go on.
  [deleted({ sessions: running, exit: { $by: { s: fails('The host is gone'), other: after(50), terminal: after(100) } } }), [DELETE, ['tick', 50], ['tick', 50]]],
  [deleted({ 'remove-of-task': { $by: { t: after(50), u: fails('The host is gone'), v: after(100), w: after(50) } } }), [DELETE, ['tick', 50], ['tick', 50]]],
  [deleted({ 'end-design-agents': fails('The host is gone') }), [DELETE]],
  [deleted({ 'end-leftovers': fails('The table is gone') }), [DELETE]],
  [deleted({ 'discard-spares': fails('EBUSY') }), [DELETE]],
  [deleted({ 'remove-hooks': { $by: { codex: fails('EPERM') } } }), [DELETE]],
  [deleted({ 'close-index': fails('The worker is down') }), [DELETE]],
  [deleted({ 'close-in-host': fails('The host is gone') }), [DELETE]],
  [deleted({ delete: fails('The database is locked') }), [DELETE]],
  // Its folder is added again while it is deleted.
  [deleted({ 'discard-spares': after(50), verify: after(5) }), [DELETE, byPath('/p'), ['tick', 50], ['tick', 5], send('getCurrent')]],
  // Its folder stays.
  [deleted({ 'remove-folder': fails('EBUSY: the folder is held'), 'end-leftovers': ['t'], 'was-sent': true, 'shutting-down': true }), [DELETE]],
  // A project on a host.
  [onHost({ 'agent-names': ['claude'] }), [send('delete', 'far'), now('remove-shell-folder', { path: '/shells/near', reported: false }), send('delete', 'near')]],
  [onHost({ 'remove-shell-folder': fails('EBUSY'), 'was-sent': true }), [send('delete', 'far'), now('was-sent', false), send('delete', 'near')]],
  [onHost({ 'no-admin': true }), [send('delete', 'far')]],
  [onHost({}, { files: { '/p/README.md': 'x' } }), [send('delete', 'far')]],
  [onHost({}, { projects: [{ ...far, id: 'nowhere' }] }), [send('delete', 'nowhere')]],
  [world({}, { projects: [far] }), [send('delete', 'far')]],
];

const preview = (id: string) => ({ id, name: 'Preview', path: `/r/.kangentic/worktrees/${id}` });
const PRUNED: Array<[ProjectWorld, Call[]]> = [
  [world({}, { projects: [p, preview('a'), preview('b')], files: { '/data/projects/a.db': 'x', '/data/projects/a.db-wal': 'x', '/data/projects/p.db': 'x' } }), [['prune'], ['files']]],
  [world(), [['prune']]],
  [world({ 'close-in-host': fails('The host is gone') }, { projects: [preview('a'), preview('b')] }), [['prune']]],
  [world({ delete: { $by: { b: fails('The database is locked') } } }, { projects: [preview('a'), preview('b')] }), [['prune']]],
];

const remoteRow = (id: string, changes: object = {}) => record(id, 't', { status: 'running', cli_target: JSON.stringify({ kind: 'ssh', hostId: HOST }), ...changes });
const HOSTED = { $by: { far: [{ sessionId: 'terminal', hostId: HOST }, { sessionId: 'moved', hostId: 'other' }] } };
const HOSTS: Array<[ProjectWorld, Call[]]> = [
  // Opened while the host is connected, and while it is not.
  [onHost({ hosted: HOSTED, resume: { snapshot: HOST }, snapshot: [] }, { sql: { far: [card(), remoteRow('kept'), remoteRow('ended', { status: 'exited' })], near: [] } }), [send('open', 'far')]],
  [onHost({ resume: { snapshot: HOST }, connected: false }), [send('open', 'far')]],
  [onHost({ resume: { snapshot: HOST }, snapshot: fails('The link dropped') }), [send('open', 'far')]],
  [onHost({ 'end-left-running': after(50, 2), connected: { $by: { [HOST]: true } } }), [send('open', 'far'), send('open', 'near'), now('connected', false), ['tick', 50]]],
  [onHost({ hosted: fails('no such table') }), [send('open', 'far')]],
  [world({}, { projects: [far] }), [send('open', 'far')]],
  // The host connects for the first time.
  [onHost({ hosted: HOSTED, 'auto-spawn': { task: 't', lane: EXECUTING } }), [['host-first', HOST], ['recovered', 'far', 'near', 'p'], ['host-first', HOST], ['host-first', 'other']]],
  [onHost({ verify: { $by: { '/shells/far': FOREIGN } }, resume: { $by: { near: fails('The link dropped') } } }), [['recovered', 'far', 'near'], ['host-first', HOST]]],
  [onHost({ 'recover-hosted': fails('The link dropped'), 'end-left-running': fails('The link dropped') }), [['recovered', 'far'], ['host-first', HOST]]],
  [onHost({ 'list-fails': fails('disk I/O error') }), [['host-first', HOST]]],
  [onHost({ reveal: fails('disk I/O error') }), [['host-first', HOST]]],
  [onHost({ 'on-host-fails': fails('disk I/O error') }), [['host-first', HOST], ['host-first', HOST]]],
  [world({}, { projects: [far] }), [['recovered', 'far'], ['host-first', HOST]]],
  // It connects again.
  [onHost({ hosted: HOSTED }), [['host-again', HOST], ['recovered', 'far', 'near'], ['host-again', HOST], now('verify', FOREIGN), ['host-again', HOST], now('verify', fails('The folder is gone')), ['host-again', HOST]]],
  [onHost({ hosted: { $by: { far: fails('no such table'), near: [{ sessionId: 'n', hostId: HOST }] } }, 'recover-hosted': fails('The link dropped') }), [['recovered', 'far', 'near'], ['host-again', HOST]]],
  [onHost({ 'on-host-fails': fails('disk I/O error') }), [['host-again', HOST]]],
  // It was removed and added again.
  [onHost({ ...STAGGERED, reveal: { $each: [true, true, false] } }), [['reveal', HOST], LOOKED, LOOKED, ['is-recovered', 'far'], ['is-recovered', 'near']]],
  [onHost({ ...STAGGERED, reveal: true }), [['host-first', HOST], LOOKED, LOOKED, ['is-recovered', 'far']]],
  [onHost({ reveal: true, connected: false }), [['reveal', HOST]]],
  [onHost({}), [['reveal', HOST]]],
  [onHost({ ...STAGGERED, reveal: true, 'end-left-running': after(50, fails('The link dropped')) }), [['reveal', HOST], ['reveal', HOST], ['tick', 50], now('end-left-running', 1), ['reveal', HOST], LOOKED, LOOKED]],
  [onHost({ reveal: true, 'on-host-fails': fails('disk I/O error') }), [['reveal', HOST], ['reveal', HOST]]],
  [onHost({ reveal: true, 'clear-reveal': fails('disk I/O error') }), [['reveal', HOST], ['reveal', HOST]]],
  [world({}, { projects: [far] }), [['reveal', HOST]]],
];

const LOST: Array<[ProjectWorld, Call[]]> = [
  [world({ sessions: [live('a'), live('b', { taskId: 'u' }), live('c', { taskId: '' }), live('d', { taskId: 'x' })], profiles: [{ id: 'a', name: 'Fast', columns: {} }], 'base-branch': 'develop' }), [
    ['host-lost', { p: ['b', 'a', 'c'], gone: ['z'], q: ['e'] }, { p: [{ slot: 'one' }], q: [] }],
  ]],
  [world({ resume: { $by: { p: fails('No agents') } }, 'restore-terminals': after(50) }), [['host-lost', { p: ['a'], q: ['b'] }, { p: [], q: [] }], ['tick', 50], ['tick', 50]]],
  [world({ profiles: fails('Not a profile') }), [['host-lost', { p: ['a'] }]]],
  [world({}, { projects: [{ id: 'p', path: '/none' }] }), [['host-lost', { p: ['a'] }]]],
  [world({ 'restore-terminals': fails('No such project') }), [['host-lost', { broken: ['a'] }, { p: [], q: [] }], ['host-lost', { p: ['a'] }, { p: [], q: [] }]]],
  [world(), [['host-lost', { broken: ['a'], p: ['b'] }, { p: [] }]]],
  [world({ resume: after(50) }), [['host-lost', { p: ['a'], q: ['b'] }, { p: [] }], now('shutting-down', true), ['tick', 50]]],
  // The program on the host was updated.
  [onHost({ 'base-branch': 'develop' }), [['program-updated', { far: ['b', 'a'], gone: ['z'], near: ['c'] }]]],
  [onHost({ resume: { $by: { far: fails('The first'), near: fails('The second') } } }), [['program-updated', { far: ['a'], near: ['b'], p: ['c'] }]]],
  [onHost({ resume: after(50, fails('The first')) }), [['program-updated', { far: ['a'], near: ['b'] }], now('shutting-down', true), ['tick', 50]]],
  [onHost({ resume: fails('The first') }), [['program-updated', { far: ['a'], broken: ['b'], near: ['c'] }]]],
  [onHost({ profiles: fails('Not a profile') }), [['program-updated', { far: ['a'] }]]],
];

const ACTIVATED: Array<[ProjectWorld, Call[]]> = [
  [world({ 'clean-stale': after(5, 1) }, { projects: [p, q], open: { id: 'q', path: '/q' } }), [['activate-all'], LOOKED, ['is-recovered', 'p'], ['is-recovered', 'q'], OPEN]],
  [world({}, { open: { id: 'q', path: '/q' }, projects: [q] }), [['activate-all']]],
  [world({ 'shutting-down': true }), [['activate-all'], ['activate', 'p']]],
  [world({ 'list-fails': fails('disk I/O error') }), [['activate-all']]],
  [world({}, { projects: [{ id: 'p', path: '/none' }] }), [['activate-all'], ['is-recovered', 'p']]],
  // One that fails stops there, and the others go on.
  [world({ ...STAGGERED, resume: { $by: { p: fails('No agents') } } }), [['activate-all'], LOOKED, LOOKED, ['is-recovered', 'p'], ['is-recovered', 'q']]],
  [world({ ...STAGGERED, 'auto-spawn': { $by: { p: fails('No column') } } }), [['activate', 'p', 'q'], LOOKED, LOOKED, ['is-recovered', 'p']]],
  [world({ ...STAGGERED, verify: { $by: { '/p': fails('The folder is gone') } } }), [['activate', 'p', 'q'], LOOKED, LOOKED]],
  [world({ verify: FOREIGN, resume: fails('No agents') }), [['activate', 'p'], ['is-recovered', 'p']]],
  [world({ 'local-ignores': { $by: { '/p': after(50) } } }), [['activate', 'p', 'q'], ['tick', 50]]],
  [onHost({ reveal: { $by: { [HOST]: true } } }), [['activate-all'], now('reveal', fails('disk I/O error')), ['activate-all']]],
];

export default {
  'project-rows': projectScenarios(ROWS),
  'project-probes': projectScenarios(PROBES),
  'projects-opened': projectScenarios(OPENED),
  'projects-opened-by-path': projectScenarios(BY_PATH),
  'projects-deleted': projectScenarios(DELETED),
  'projects-pruned': projectScenarios(PRUNED),
  'projects-on-hosts': projectScenarios(HOSTS),
  'projects-after-a-loss': projectScenarios(LOST),
  'projects-activated': projectScenarios(ACTIVATED),
};
