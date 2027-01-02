// A move of a task to a column, with all that follows from it.
import { EventEmitter } from 'node:events';
import { agentRegistry } from '../../../../../../src/main/agent/agent-registry';
import { resolveTaskTemplateVars } from '../../../../../../src/main/agent/shared';
import { trackEvent } from '../../../../../../src/main/analytics/analytics';
import { trackMilestone } from '../../../../../../src/main/analytics/usage';
import { closeArtifactsView } from '../../../../../../src/main/artifacts/artifacts-view-state';
import { endDesignAgentFor } from '../../../../../../src/main/artifacts/design-agent';
import { configuredDesignGuide } from '../../../../../../src/main/artifacts/design-guide-delivery';
import { removeTaskArtifactsOnDone } from '../../../../../../src/main/artifacts/local/local-artifact-service';
import { __resetAutomationFailureCooldownsForTest } from '../../../../../../src/main/automations/automation-run-outcome';
import { trackMessageDelivery, trackTurnEndGroup } from '../../../../../../src/main/automations/turn-end/turn-end-passes';
import { clearBrowserPaneReasonsForSession } from '../../../../../../src/main/browser/browser-pane-reason';
import { destroyLanesForSession } from '../../../../../../src/main/browser/browser-lane-manager';
import { forgetDesignBrowser } from '../../../../../../src/main/browser/design-browser';
import { releaseThrottlesForSession } from '../../../../../../src/main/browser/throttle';
import { releaseViewportOverridesForSession } from '../../../../../../src/main/browser/viewport-override';
import { getProjectDb, projectDbs } from '../../../../../../src/main/db/database';
import { TaskRepository } from '../../../../../../src/main/db/repositories/task-repository';
import { designServeReporter, stopDesignServeIfLeftColumn } from '../../../../../../src/main/design-serve/design-serve';
import { getDevPortForTask } from '../../../../../../src/main/dev-ports/dev-port-allocator';
import { gitAt, type GitClient } from '../../../../../../src/main/git/git-client';
import { WorktreeNotOursError } from '../../../../../../src/main/git/remote-worktree';
import { isWorktreeCreationInFlight } from '../../../../../../src/main/git/worktree-creation-registry';
import { ProjectFolderMissingError } from '../../../../../../src/main/git/worktree-errors';
import { WorktreeManager } from '../../../../../../src/main/git/worktree-manager';
import { isMarkedForAnotherTask } from '../../../../../../src/main/git/worktree-task-mark';
import { holdTaskMessage, resetHeldMessagesForTests } from '../../../../../../src/main/held-messages/held-messages';
import { abortBacklogPromotion } from '../../../../../../src/main/ipc/handlers/backlog';
import { captureGitChurn, resolveDefaultBaseBranch } from '../../../../../../src/main/ipc/handlers/git-stats-capture';
import { isSessionInOwnCall } from '../../../../../../src/main/ipc/handlers/own-call-turn-wait';
import { captureSessionMetrics, refineTranscriptTokens, refineTranscriptToolCounts } from '../../../../../../src/main/ipc/handlers/session-metrics';
import { reconcileTaskSessionRef, restartSessionForSettingsChange } from '../../../../../../src/main/ipc/handlers/session-reconcile';
import { showDesktopNotification } from '../../../../../../src/main/ipc/handlers/system';
import * as taskMove from '../../../../../../src/main/ipc/handlers/task-move';
import { abortInFlightMove, isMoveInFlight } from '../../../../../../src/main/ipc/handlers/task-move-controllers';
import { createEarlyAgentLauncher, createTransitionEngine, resolveInitScriptMode, resolveInjectionVerifier, setupStillRunningFor, spawnAgent } from '../../../../../../src/main/ipc/helpers/agent-spawn';
import { reportAutoCommandOutcome } from '../../../../../../src/main/ipc/helpers/auto-command-outcome';
import { deliverExitMessage } from '../../../../../../src/main/ipc/helpers/exit-message-delivery';
import * as carry from '../../../../../../src/main/ipc/helpers/exit-message-carry';
import { idlePauseLiftReporter } from '../../../../../../src/main/ipc/helpers/idle-pause-lift';
import { readLiveSessionFate } from '../../../../../../src/main/ipc/helpers/live-session-fate';
import { __resetPendingConversationExpiredForTest, queueConversationExpired } from '../../../../../../src/main/ipc/helpers/pending-conversation-expired';
import { reportMoveSpawnFailure } from '../../../../../../src/main/ipc/helpers/spawn-failure';
import { cleanupTaskResources, deleteTaskWorktree, reapTaskLeftovers, scheduleDoneWorktreeRemovalRetry } from '../../../../../../src/main/ipc/helpers/task-cleanup';
import { ensureTaskBranchCheckout, ensureTaskWorktree } from '../../../../../../src/main/ipc/helpers/task-git';
import { loadTaskProfile } from '../../../../../../src/main/ipc/helpers/task-profile';
import { closeTaskWindows } from '../../../../../../src/main/ipc/helpers/task-windows';
import { withTaskLock } from '../../../../../../src/main/ipc/task-lifecycle-lock';
import { autoLinkPRForTask } from '../../../../../../src/main/pr/pr-linking';
import { forgetPRLinkOnTodoReset } from '../../../../../../src/main/pr/pr-link-reset';
import { withAttachmentsOnHost } from '../../../../../../src/main/remote/host-attachments';
import { endTaskShellPanes } from '../../../../../../src/main/shell-pane/shell-pane-service';
import { isShuttingDown } from '../../../../../../src/main/shutdown-state';
import { createEarlyAgentHandle, type EarlyAgentHandle } from '../../../../../../src/main/transition-engine/early-agent';
import { __resetSpawnProgressForTest } from '../../../../../../src/main/transition-engine/spawn-progress';
import { notifyWorkflowOfTask } from '../../../../../../src/main/workflows/workflow-changed';
import { taskWorkflowState, workflowOfTask } from '../../../../../../src/main/workflows/workflow-home';
import { checkWorkflowMove, isReopenMove, readTaskForWorkflowPrecheck } from '../../../../../../src/main/workflows/workflow-lock-check';
import { readWorkflowPromptFacts } from '../../../../../../src/main/workflows/workflow-prompt-facts';
import { isUnderWorkflowRecovery } from '../../../../../../src/main/workflows/workflow-recovery-state';
import { pauseForReopen, undoReopen } from '../../../../../../src/main/workflows/workflow-reopen';
import type { ConversationExpiredNotice, Project, Session, Swimlane, Task } from '../../../../../../src/shared/types';
import { closeDatabase, contextOf, Fake, openDatabases, replace, reportsTo, type World } from '../../../task-lifecycle/fixtures/record/world';
import { scenarios, textOf, type Call, type Log, type Methods } from '../../../../automations/fixtures/record/steps';
import { CODE_REVIEW, DONE, EXECUTING, PLANNING, row, session as record, task, TO_DO } from '../../../../db/repositories/fixtures/record/harness';
import { Messages } from './messages';
import { live, rowsOf, Signals, taskSessions } from './sessions';

/** What a worktree does while it is made. */
interface Made { path?: string; runs?: string; waits?: object; early?: string; missing?: true; foreign?: string }
/** What the rows of a column do. */
interface Group { progress?: string; says?: Array<{ message: string; mode: string; run: string }>; notice?: object; outcomes?: Array<{ status: string }> }
/** How a task is moved. Without `open` the project is `p`. */
interface Asked {
  origin?: taskMove.TaskMoveOrigin; open?: true; project?: string; path?: string | null; position?: number; prompt?: string; reason?: string; group?: true; agent?: true; mover?: string; from?: string;
  carries?: true; asks?: true; sentBack?: string; tells?: true;
}
type Report = Parameters<typeof reportAutoCommandOutcome>[3];
type Given = Record<string, any>;

const inside = (module: object) => module as unknown as Record<string, object>;

function app(world: World, log: Log): Methods {
  const fake = new Fake(world, log);
  openDatabases(world);
  resetHeldMessagesForTests();
  __resetSpawnProgressForTest();
  __resetPendingConversationExpiredForTest();
  __resetAutomationFailureCooldownsForTest();
  const sessions = () => (fake.quiet('sessions') ?? []) as Session[];
  const pastes: string[] = [];
  const outcomes: Array<(report: Report) => void> = [];
  const escalations: Array<((commands: string[]) => Promise<boolean>) | undefined> = [];
  /** Asks, waits, and lets the answer change the board. */
  const later = async (name: string, ...values: unknown[]): Promise<Given> => {
    const answer = await fake.later(name, ...values);
    const given = (typeof answer === 'object' && answer !== null ? answer : { answer }) as Given;
    if (given.runs) getProjectDb('p').exec(given.runs);
    return given;
  };
  const configOf = (path?: string) => {
    if (path === undefined) fake.ask('global-config');
    else fake.ask('effective-config', path);
    return { agent: { permissionMode: fake.quiet('permission-mode') ?? 'acceptEdits' }, artifacts: fake.quiet('artifacts') ?? undefined };
  };
  const sessionManager = Object.assign(new EventEmitter(), {
    listSessions: sessions,
    getSession: (id: string) => sessions().find((session) => session.id === id),
    findLiveSessionByTaskId: (taskId: string) => sessions().find((session) => session.taskId === taskId && ['running', 'queued'].includes(session.status)),
    isWritable: () => false,
    agentStartPending: () => false,
    awaitAgentLaunched: async (id: string) => {
      pastes.push(id);
      const wait = fake.quiet('launches-after') as number | null;
      if (wait) await new Promise((resolve) => { setTimeout(resolve, wait); });
      return false;
    },
    pasteQueuesMidTurn: (id: string) => (fake.ask('mid-turn', id) ?? false) as boolean,
    getActivityCache: () => fake.quiet('activity') ?? {},
    isTurnHeldByBackgroundWork: () => false,
    getUsageCache: () => fake.quiet('usage') ?? {},
    getFirstReportedEffort: (id: string) => fake.quiet('first-effort', id) ?? null,
    setTaskStopped: (taskId: string, stop: string | null) => { fake.ask('stopped', taskId, stop); },
    drainQueue: () => { fake.ask('drain'); },
    killByTaskId: (taskId: string) => { fake.ask('kill-by-task', taskId); },
    removeByTaskId: (taskId: string, { keepShellPanes }: { keepShellPanes: boolean }) => { if (keepShellPanes) fake.ask('remove-by-task', taskId); },
    suspend: (id: string, options?: { suspendedBy?: string }) => fake.later('suspend', id, options?.suspendedBy ?? null),
  });
  const context = contextOf(fake, {}, {
    sessionManager,
    configManager: { load: () => configOf(), getEffectiveConfig: configOf },
    boardEvents: { emitBoardChanged: (event: object) => { fake.ask('board-changed', event); } },
    mobileBridgeService: { notifyAutomation: (input: object) => { fake.ask('phone-notification', input); } },
    terminalSubmitScheduler: {
      cancel: (taskId: string) => { fake.ask('cancel-keys', taskId); },
      hasPending: () => false,
      scheduleKeystrokes: (taskId: string, sessionId: string, commands: Array<{ text: string; verify: string }>, options: Given) => {
        log(['keys', outcomes.length, taskId, sessionId, commands.map(({ text, verify }) => [text, verify]), options.mode, options.verifier !== null, options.freshlySpawned ?? false]);
        outcomes.push(options.onOutcome);
        escalations.push(options.escalate);
      },
    },
  });
  Object.assign(inside(taskMove).taskMoveReporter, { report: reportsTo(log, 'task_move') });
  Object.assign(inside(carry).exitMessageCarryReporter, { report: reportsTo(log, 'exit_message_carry') });
  Object.assign(designServeReporter, { report: reportsTo(log, 'design_serve') });
  Object.assign(idlePauseLiftReporter, { report: reportsTo(log, 'idle_pause_lift') });
  const signals = new Signals();
  const releases: Array<() => void> = [];
  const tells = (name: string) => (...values: unknown[]) => { fake.ask(name, ...values); };

  const saved = [agentRegistry, WorktreeManager, WorktreeManager.prototype].map((target) => ({ target: target as object, own: Object.getOwnPropertyDescriptors(target) as Record<string, PropertyDescriptor> }));
  const put = (target: object, stubs: Record<string, unknown>) => {
    for (const [name, value] of Object.entries(stubs)) Object.defineProperty(target, name, { value, configurable: true, writable: true });
  };
  put(agentRegistry, { get: () => undefined });
  put(WorktreeManager, { scheduleBackgroundPrune: tells('prune-later') });
  put(WorktreeManager.prototype, {
    withLock: async (work: () => Promise<unknown>, { label }: { label: string }) => {
      await fake.later('git-lock', label);
      try {
        return await work();
      } finally {
        log(['git-unlock', label]);
      }
    },
    removeWorktree: (path: string, { owner, removalProfile, caller }: Given) => {
      if (removalProfile !== 'moderate' || caller !== 'stale_cleanup') throw new TypeError(`${caller} removes it with ${removalProfile}`);
      return fake.later('remove-worktree', path, owner.id, owner.branch);
    },
    pruneWorktrees: () => fake.later('prune'),
    removeBranchIfNothingLost: async (branch: string) => (await fake.later('remove-branch', branch)) ?? true,
  });

  // What `fs` finds.
  const disk = globalThis as unknown as { portRecordFiles?: object };
  const filesBefore = disk.portRecordFiles;
  disk.portRecordFiles = { files: { has: (path: string) => fake.quiet('exists', path) ?? false, keys: () => [] }, folders: new Set() };

  const engineOf = (projectId: string, path: string | null) => ({
    executeTransition: async (asked: Task, lane: Swimlane, trigger: string, options: Given) => {
      const group = (await later('group', trigger, projectId, path, asked.id, asked.swimlane_id, lane.id, {
        ending: options.agentEndingReason ?? null, delivered: [...(options.alreadyDelivered ?? [])], paused: options.agentPaused ?? false, from: options.fromColumn?.id ?? null, to: options.toColumn?.id ?? null,
      })) as Group;
      if (group.progress) options.onProgress(group.progress);
      for (const { message, mode, run } of group.says ?? []) {
        try {
          log(['told', run, (await options.deliverToAgent(message, mode, options.signal, run)) ?? null]);
        } catch (error) {
          log(['not-told', run, textOf(error)]);
        }
      }
      if (group.notice) options.showNotification(group.notice);
      log(['group-over', options.signal.aborted]);
      const ran = group.outcomes ?? [];
      return { outcomes: ran, failures: ran.filter(({ status }) => status === 'failed'), startedAgent: false };
    },
  });
  const restore = replace({
    withTaskLock: taskSessions(fake, signals).withTaskLock,
    reconcileTaskSessionRef: (_context: unknown, projectId: string, taskId: string) => {
      const liveSession = fake.ask('reconcile', projectId, taskId) ?? undefined;
      const known = new TaskRepository(getProjectDb(projectId)).getById(taskId);
      if (!known) throw new Error(`Task ${taskId} not found`);
      return { task: known, liveSession };
    },
    // Workflows.
    readTaskForWorkflowPrecheck: (projectId: string, taskId: string) => (fake.ask('precheck', projectId, taskId) ? new TaskRepository(getProjectDb(projectId)).getById(taskId) ?? null : null),
    checkWorkflowMove: (_context: unknown, { projectId, task: asked, toSwimlaneId, origin, moverIsTaskAgent }: Given) => fake.ask('check', projectId, asked.id, toSwimlaneId, origin, moverIsTaskAgent) ?? null,
    isReopenMove: (projectId: string, asked: Task, to: string, origin: string) => fake.ask('reopens', projectId, asked.id, to, origin) ?? false,
    pauseForReopen: async (_context: unknown, projectId: string, asked: Task[]) => (await fake.later('pause-for-reopen', projectId, asked[0].id)) ?? [],
    undoReopen: async (_context: unknown, projectId: string, records: object[]) => { await fake.later('undo-reopen', projectId, records); },
    taskWorkflowState: (asked: Task, projectId: string) => fake.ask('workflow-state', asked.id, projectId) ?? null,
    workflowOfTask: (asked: Task, projectId: string) => { const state = fake.ask('workflow-state', asked.id, projectId); return state ? { state } : null; },
    isUnderWorkflowRecovery: (taskId: string) => fake.ask('under-recovery', taskId) ?? false,
    notifyWorkflowOfTask: (asked: Task, projectId: string | null) => { fake.ask('workflow-changed', asked.id, projectId); },
    readWorkflowPromptFacts: () => null,
    // The session that ends, and what it used.
    captureSessionMetrics: (_sessions: unknown, _rows: unknown, _usage: unknown, ...values: unknown[]) => { fake.ask('capture', ...values); },
    refineTranscriptTokens: (_sessions: unknown, _rows: unknown, ...values: unknown[]) => { fake.ask('refine-tokens', ...values); },
    refineTranscriptToolCounts: (_sessions: unknown, _rows: unknown, ...values: unknown[]) => { fake.ask('refine-tool-counts', ...values); },
    captureGitChurn: (asked: Task, _rows: unknown, _usage: unknown, recordId: string, path: string | null, base: string) => { fake.ask('churn', asked.id, recordId, path, base); },
    destroyLanesForSession: (id: string) => { fake.ask('destroy-lanes', id); return 0; },
    clearBrowserPaneReasonsForSession: tells('clear-pane-reasons'),
    releaseViewportOverridesForSession: async (id: string) => { fake.ask('release-overrides', id); },
    releaseThrottlesForSession: async () => undefined,
    // What becomes of the agent that runs.
    readLiveSessionFate: ({ projectId, task: asked, liveSessionId, toLane, project, globalPermissionMode }: Given) =>
      fake.ask('fate', projectId, asked.id, liveSessionId, toLane?.id ?? null, toLane?.model_override ?? null, project?.id ?? null, globalPermissionMode()) ?? { kind: 'keep' },
    loadTaskProfile: (_context: unknown, asked: Task, path: string | null) => fake.ask('profile', asked.id, path) ?? null,
    restartSessionForSettingsChange: async (_context: unknown, projectId: string, path: string, taskId: string, { phase, resumePrompt }: Given) => {
      if (phase !== 'resending-command') throw new TypeError(phase);
      return { ok: (await fake.later('restart', projectId, path, taskId, resumePrompt)) ?? false };
    },
    resolveInjectionVerifier: (agent: string | null, _sessions: unknown, taskId: string) => (fake.ask('verifier', agent, taskId) ? async () => true : null),
    deliverExitMessage: async (_context: unknown, taskId: string, sessionId: string, message: string, mode: string, verifier: unknown, _signal: AbortSignal, reason: string) => {
      await fake.later('deliver', taskId, sessionId, message, mode, verifier !== null, reason);
    },
    reportAutoCommandOutcome: (_context: unknown, _tasks: unknown, asked: Task, report: Report, projectId: string) => { fake.ask('outcome', projectId, asked.id, report.outcome, report.reason ?? null); },
    // The columns' rows.
    createTransitionEngine: (_context: unknown, _rows: unknown, _runs: unknown, _tasks: unknown, _sessions: unknown, _attachments: unknown, projectId: string, path: string | null) => engineOf(projectId, path),
    showDesktopNotification: (_context: unknown, input: object) => { fake.ask('desktop-notification', input); },
    resolveDefaultBaseBranch: (_context: unknown, path: string | null) => fake.ask('base-branch', path) ?? 'main',
    resolveTaskTemplateVars: ({ task: asked, attachmentPaths, defaultBaseBranch, projectPath, projectName, move }: Given) => {
      fake.ask('vars', asked.id, attachmentPaths, defaultBaseBranch, projectPath, projectName, move);
      return { title: asked.title, column: move.column, attachments: attachmentPaths.join(' ') };
    },
    withAttachmentsOnHost: async (path: string | null, paths: string[], vars: object) => ({ ...vars, attachments: (await fake.later('attachments-on-host', path, paths)) ?? paths.join(' ') }),
    configuredDesignGuide: () => null,
    getDevPortForTask: () => null,
    // What the task leaves behind.
    cleanupTaskResources: async (_context: unknown, asked: Task, _tasks: unknown, projectId: string, path: string | null, { keepShellPanes }: Given) => { await later('clean-up', projectId, path, asked.id, keepShellPanes); },
    reapTaskLeftovers: async (_context: unknown, path: string | null, asked: Task[], { caller }: Given) => {
      if (caller !== 'done_move') throw new TypeError(caller);
      return { tasksLeftRunningInWorktree: new Set((await fake.later('reap', path, asked[0].id)) as string[] ?? []) };
    },
    deleteTaskWorktree: async (_context: unknown, asked: Task, _tasks: unknown, path: string | null, { caller, reapLeftRunning }: Given) => {
      if (caller !== 'done_fallback') throw new TypeError(caller);
      return (await fake.later('delete-worktree', path, asked.id, reapLeftRunning)) ?? true;
    },
    scheduleDoneWorktreeRemovalRetry: (_context: unknown, path: string | null, taskId: string, _wait: undefined, { reapLeftRunning }: Given) => { fake.ask('retry-removal', path, taskId, reapLeftRunning); },
    abortBacklogPromotion: tells('abort-promotion'),
    forgetDesignBrowser: (taskId: string) => { fake.ask('forget-design-browser', taskId); return 0; },
    stopDesignServeIfLeftColumn: async (taskId: string, to: string) => { await fake.later('stop-design-serve', taskId, to); },
    endDesignAgentFor: async (_context: unknown, projectId: string, taskId: string) => { await fake.later('end-design-agent', projectId, taskId); },
    closeTaskWindows: tells('close-windows'),
    endTaskShellPanes: async (_context: unknown, taskId: string) => { await fake.later('end-shell-panes', taskId); },
    closeArtifactsView: (_tasks: unknown, projectId: string, taskId: string) => { fake.ask('close-artifacts', projectId, taskId); },
    removeTaskArtifactsOnDone: async (projectId: string, path: string | null, _tasks: unknown, taskId: string) => { fake.ask('remove-artifacts', projectId, path, taskId); },
    forgetPRLinkOnTodoReset: (_context: unknown, _tasks: unknown, asked: Task, projectId: string) => { fake.ask('forget-pr', projectId, asked.id); },
    autoLinkPRForTask: async (_context: unknown, taskId: string, projectId: string) => { fake.ask('link-pr', projectId, taskId); },
    trackEvent: tells('track'),
    trackMilestone: tells('milestone'),
    // The worktree and the start.
    isWorktreeCreationInFlight: (path: string) => fake.quiet('creating', path) ?? false,
    isMarkedForAnotherTask: async (path: string, taskId: string) => (await fake.later('marked', path, taskId)) ?? false,
    createEarlyAgentLauncher: (args: object) => args,
    resolveInitScriptMode: (_context: unknown, path: string | null, launcher: Given) => {
      const mode = fake.ask('init-script', launcher.projectId, path, launcher.taskId, launcher.toLane.id, launcher.settingsSourceLane?.id ?? null);
      return mode ? { mode } : undefined;
    },
    ensureTaskWorktree: async (_context: unknown, asked: Task, _tasks: unknown, path: string | null, options: Given): Promise<EarlyAgentHandle | null> => {
      options.onProgress('creating-worktree');
      const made = (await later('worktree', options.projectId, path, asked.id, options.initScript?.mode ?? null)) as Made;
      if (made.waits) options.onWaitProgress(made.waits);
      if (made.path) asked.worktree_path = made.path;
      if (made.missing) throw new ProjectFolderMissingError();
      if (made.foreign) throw new WorktreeNotOursError(made.foreign);
      options.signal.throwIfAborted();
      return made.early ? createEarlyAgentHandle({
        sessionId: made.early, taskId: asked.id, agentName: 'claude', agentSessionId: null, command: 'claude', cwd: '/w', launchKey: 'key', launchedAt: 0,
        teardown: async () => { await fake.later('discard-early', made.early); },
      } as Parameters<typeof createEarlyAgentHandle>[0]) : null;
    },
    setupStillRunningFor: (_context: unknown, path: string | null, mode: Given | undefined, newWorktree: string | null) => fake.ask('setup-runs', path, mode?.mode ?? null, newWorktree) ?? undefined,
    ensureTaskBranchCheckout: async (_context: unknown, asked: Task, path: string | null, options: Given) => {
      await later('checkout', options.projectId, path, asked.id);
      options.signal.throwIfAborted();
    },
    spawnAgent: async (input: Given) => {
      const started = await later('start', input.task.id, {
        project: input.projectId, path: input.projectPath, from: input.fromSwimlaneId, to: input.toLane.id, model: input.toLane.model_override, taskModel: input.task.model_override, settings: input.settingsSourceLane?.id ?? null,
        skips: input.skipPromptTemplate, prompt: input.continuationPrompt ?? null, suppresses: input.suppressAutoCommand, carries: input.moveCarriesMessage, early: input.earlyAgent?.sessionId ?? null,
        setup: input.setupStillRunning ?? null, lifts: input.liftsIdlePause ?? false,
      });
      if (started.adopts) input.earlyAgent.markAdopted();
      input.signal.throwIfAborted();
      if (started.fails) throw new Error(started.fails);
    },
    reportMoveSpawnFailure: (asked: Task, error: unknown) => { fake.ask('spawn-failure', asked.id, asked.worktree_path, textOf(error)); },
    isShuttingDown: () => fake.quiet('shutting-down') ?? false,
    // The project's folder is there.
    gitAt: () => ({}) as GitClient,
  }, () => ({
    withTaskLock, reconcileTaskSessionRef, readTaskForWorkflowPrecheck, checkWorkflowMove, isReopenMove, pauseForReopen, undoReopen, taskWorkflowState, workflowOfTask, isUnderWorkflowRecovery, notifyWorkflowOfTask, readWorkflowPromptFacts,
    captureSessionMetrics, refineTranscriptTokens, refineTranscriptToolCounts, captureGitChurn, destroyLanesForSession, clearBrowserPaneReasonsForSession, releaseViewportOverridesForSession, releaseThrottlesForSession,
    readLiveSessionFate, loadTaskProfile, restartSessionForSettingsChange, resolveInjectionVerifier, deliverExitMessage, reportAutoCommandOutcome, createTransitionEngine, showDesktopNotification,
    resolveDefaultBaseBranch, resolveTaskTemplateVars, withAttachmentsOnHost, configuredDesignGuide, getDevPortForTask, cleanupTaskResources, reapTaskLeftovers, deleteTaskWorktree, scheduleDoneWorktreeRemovalRetry,
    abortBacklogPromotion, forgetDesignBrowser, stopDesignServeIfLeftColumn, endDesignAgentFor, closeTaskWindows, endTaskShellPanes, closeArtifactsView, removeTaskArtifactsOnDone, forgetPRLinkOnTodoReset, autoLinkPRForTask,
    trackEvent, trackMilestone, isWorktreeCreationInFlight, isMarkedForAnotherTask, createEarlyAgentLauncher, resolveInitScriptMode, ensureTaskWorktree, setupStillRunningFor, ensureTaskBranchCheckout, spawnAgent,
    reportMoveSpawnFailure, isShuttingDown, gitAt,
  }));
  const messages = new Messages(() => taskMove.registerTaskMoveHandlers(context));
  return {
    end: () => {
      abortInFlightMove('t');
      for (const release of releases) release();
      disk.portRecordFiles = filesBefore;
      for (const { target, own } of saved) {
        for (const name of Object.keys(Object.getOwnPropertyDescriptors(target))) if (!(name in own)) Reflect.deleteProperty(target, name);
        for (const [name, descriptor] of Object.entries(own)) if (descriptor.configurable) Object.defineProperty(target, name, descriptor);
      }
      restore();
      resetHeldMessagesForTests();
    },
    now: (name: string, answer: unknown) => { world.answers = { ...world.answers, [name]: answer }; },
    execute: (project: string, statement: string) => { projectDbs.get(project)!.exec(statement); },
    close: (project: string) => { closeDatabase(project); },
    /** Closes the open project, whose database stays. */
    leave: () => { Object.assign(context, { currentProjectId: null, currentProjectPath: null }); },
    rows: rowsOf,
    move: (taskId: string, to: string, asked: Asked = {}) => taskMove.handleTaskMove(
      context, { taskId, targetSwimlaneId: to, targetPosition: asked.position } as Parameters<typeof taskMove.handleTaskMove>[1], asked.origin ?? 'renderer',
      asked.open ? undefined : asked.project ?? 'p', asked.open ? undefined : asked.path === undefined ? '/p' : asked.path,
      {
        continuationPrompt: asked.prompt, moveReason: asked.reason, fromTurnEndGroup: asked.group, moverIsTaskAgent: asked.agent, moverSessionId: asked.mover, expectedFromSwimlaneId: asked.from, carriesMessage: asked.carries,
        ...(asked.tells ? { onCommitted: () => { fake.ask('committed'); } } : {}),
        ...(asked.asks ? { ownerRequested: fake.later('owner').then((answer) => answer === true) } : {}),
        ...(asked.sentBack ? { workflowSendBack: { workflowId: asked.sentBack } } : {}),
      },
    ),
    send: (page: { id: number; gone?: boolean }, channel: string, ...values: unknown[]) => messages.send(page, `task:${channel}`, ...values),
    'stop-move': (taskId: string) => { abortInFlightMove(taskId); },
    moving: (taskId: string) => isMoveInFlight(taskId),
    'in-own-call': (id: string) => isSessionInOwnCall(id),
    'track-group': (name: string) => { releases.push(trackTurnEndGroup(name.split(' ')[0], signals.start(name))); },
    'track-delivery': (name: string) => { releases.push(trackMessageDelivery(name.split(' ')[0], signals.start(name))); },
    'called-off': () => signals.areCalledOff(),
    hold: (taskId: string, message: string) => { holdTaskMessage(context, { projectId: 'p', taskId, message }); },
    'expired-notice': (notice: ConversationExpiredNotice) => { queueConversationExpired(notice); },
    pastes: () => pastes.splice(0),
    'keys-done': (index: number, outcome: string, reason?: string) => {
      try {
        outcomes[index]({ taskId: 't', sessionId: 's', commands: [], unconfirmedCommands: [], discardedDraft: null, interruptedTurn: false, escalated: false, outcome, ...(reason ? { reason } : {}), ...(outcome === 'cancelled' ? { textReachedAgent: false } : {}) } as unknown as Report);
      } catch {
        // The scheduler only logs it.
      }
    },
    escalate: (index: number, commands: string[]) => escalations[index]!(commands),
  } as Methods;
}

export const moveScenarios = (inputs: Array<[World, Call[]]>) => ({ ...scenarios(app, inputs), platform: 'linux' });
export const after = (milliseconds: number, value?: unknown) => ({ $after: milliseconds, $value: value });
export const fails = (why: string) => ({ $throws: why });
const now = (name: string, answer: unknown): Call => ['now', name, answer];
const execute = (statement: string): Call => ['execute', 'p', statement];
const tick = (milliseconds: number): Call => ['tick', milliseconds];
const CLOSE: Call = ['close', 'p'];

export const card = (changes: object = {}) => task('t', { display_id: 7, title: 'One', swimlane_id: PLANNING, ...changes });
const working = (changes: object = {}) => card({ session_id: 's', agent: 'claude', ...changes });
export const running = (changes: object = {}) => record('s', 't', { status: 'running', agent_session_id: 'c', ...changes });
export const lane = (changes: string, id = EXECUTING) => `UPDATE swimlanes SET ${changes} WHERE id = '${id}'`;
export const world = (sql: string[], answers: Record<string, unknown> = {}, more: Partial<World> = {}): World =>
  ({ open: { id: 'p', path: '/p' }, projects: [{ id: 'p', name: 'App', path: '/p' }], sql: { p: sql }, answers, ...more });
/** One whose agent runs. */
export const busy = (answers: Record<string, unknown> = {}, more: { card?: object; record?: object; sql?: string[]; world?: Partial<World> } = {}): World =>
  world([working(more.card), running(more.record), ...(more.sql ?? [])], { sessions: [live('s')], ...answers }, more.world);
const run = (id: string, changes: object = {}) => row('automation_runs', {
  id, automation_id: 'a', automation_name: 'Say', type: 'send_message', task_id: 't', swimlane_id: PLANNING, trigger: 'exit', status: 'succeeded', detail: 'Sent.', started_at: 't', finished_at: 't', ...changes,
});
const says = (message: string, mode = 'immediate', run = 'run') => ({ message, mode, run });
const ran = (status: string, changes: object = {}) => ({ runId: `run-${status}`, automationId: 'a', name: 'Say', type: 'send_message', columnName: 'Planning', status, detail: `It ${status}.`, ...changes });

export const PLACE: Call = ['rows', 'p', 'SELECT id, swimlane_id, position, session_id, archived_at IS NOT NULL AS archived, model_override, effort_override FROM tasks ORDER BY id'];
export const MOVES: Call = ['rows', 'p', 'SELECT * FROM task_moves ORDER BY rowid'];
export const RECORDS: Call = ['rows', 'p', 'SELECT id, status, suspended_by, agent_session_id, suspended_at, exited_at FROM sessions ORDER BY rowid'];
const RUNS: Call = ['rows', 'p', 'SELECT id, status, detail FROM automation_runs ORDER BY rowid'];
export const HELD: Call = ['rows', 'p', 'SELECT message, status, session_id FROM session_messages_sent ORDER BY rowid'];
const PASTES: Call = ['pastes'];
const CALLED_OFF: Call = ['called-off'];
export const move = (to: string, asked: Asked = {}): Call => ['move', 't', to, asked];
const TO_WORK = move(EXECUTING);

const ORIGINS = ['renderer', 'agent', 'mobile', 'auto-move', 'automation', 'workflow'] as const;
const BOARD: Array<[World, Call[]]> = [
  // Who hears of a move, by who made it.
  ...ORIGINS.map((origin): [World, Call[]] => [world([card()]), [move(EXECUTING, { origin, reason: 'So it goes.', tells: true }), PLACE, MOVES, ['moving', 't']]]),
  // In its own column.
  [world([card(), task('u', { display_id: 8, swimlane_id: PLANNING, position: 1 })]), [['track-group', 't group'], ['track-delivery', 't delivery'], move(PLANNING, { position: 1, origin: 'agent', tells: true }), PLACE, MOVES, CALLED_OFF]],
  [world([card({ archived_at: 't', swimlane_id: DONE })]), [move(DONE), PLACE]],
  // What runs at the end of a turn, and what is still being sent.
  [world([card()]), [['track-group', 't group'], ['track-delivery', 't delivery'], ['track-group', 'u group'], move(EXECUTING, { group: true, origin: 'automation' }), CALLED_OFF, move(CODE_REVIEW), CALLED_OFF]],
  // Refused.
  [{ projects: [], answers: {} }, [move(EXECUTING, { open: true })]],
  [world([card()]), [move(EXECUTING, { from: CODE_REVIEW }), move(EXECUTING, { from: 'gone' }), PLACE, move(EXECUTING, { from: PLANNING }), PLACE]],
  [world([card()]), [['move', 'nobody', EXECUTING], move('gone'), PLACE, move(EXECUTING, { project: 'nowhere' }), move(EXECUTING, { project: 'nowhere', path: null })]],
  [world([card()], { precheck: true, check: { $each: [null, 'The workflow moves it.'] } }), [move(EXECUTING, { origin: 'agent', agent: true }), PLACE]],
  [world([card()], { precheck: true, check: 'The workflow moves it.' }), [move(EXECUTING), PLACE, move(EXECUTING, { origin: 'agent' })]],
  // The open project, and another one.
  [world([card()]), [move(EXECUTING, { open: true }), PLACE]],
  [world([card()], {}, { open: { id: 'q', path: '/q' } }), [move(EXECUTING, { path: null }), PLACE]],
  [world([card()], {}, { projects: [] }), [TO_WORK, PLACE]],
  // Who hears of it fails.
  [world([card()], { send: { $by: { 'task:sessionResync': fails('The page is gone'), 'task:updatedByAgent': fails('The page is gone') } }, 'close-artifacts': fails('disk I/O error'), committed: fails('The phone is gone'), 'stop-design-serve': after(50, fails('It runs on')) }), [
    move(EXECUTING, { origin: 'agent', tells: true }), PLACE, tick(50),
  ]],
  [world([card()], {}, { windowGone: true }), [move(EXECUTING, { origin: 'mobile' }), PLACE]],
  [world([card()], { 'shutting-down': true }), [move(EXECUTING, { origin: 'mobile', tells: true }), PLACE]],
  // Its project cannot be read, and the next move finds nothing in its way.
  [world([card()]), [move(EXECUTING, { project: 'broken' }), ['moving', 't'], TO_WORK, PLACE]],
  // A stop that a row gave this visit.
  [world([card(), row('task_moves', { id: 'm', task_id: 't', from_swimlane_id: TO_DO, to_swimlane_id: PLANNING, origin: 'renderer', at: '2026-12-01T00:00:00.000Z' })]), [move(TO_DO), PLACE, MOVES]],
  // The only card of its column, whose agent runs.
  [busy(), [move(PLANNING), PLACE, MOVES, RECORDS]],
];

const WORKFLOWS: Array<[World, Call[]]> = [
  // A task that a workflow takes back to To Do.
  [world([card({ workflow_id: 'w' })], { precheck: true, 'workflow-state': 'paused' }), [move(TO_DO, { origin: 'workflow', sentBack: 'w' }), PLACE]],
  [world([card({ workflow_id: 'w' })], { precheck: true, 'workflow-state': 'running' }), [move(TO_DO, { origin: 'workflow', sentBack: 'w' }), now('workflow-state', null), move(TO_DO, { origin: 'workflow', sentBack: 'w' }), move(TO_DO, { origin: 'workflow', sentBack: 'v' }), PLACE]],
  // It runs again before the lock is free.
  [world([card({ workflow_id: 'w' })], { precheck: true, 'workflow-state': { $each: ['paused', 'running'] } }), [move(TO_DO, { origin: 'workflow', sentBack: 'w' }), PLACE]],
  // A move out of Done pauses the workflow, and takes that back at the end.
  [world([card({ workflow_id: 'w', swimlane_id: DONE, archived_at: 't' })], { precheck: true, reopens: true, 'pause-for-reopen': [{ homeProjectId: 'p', workflowId: 'w', entries: [] }] }), [TO_WORK, PLACE]],
  [world([card({ workflow_id: 'w', swimlane_id: DONE, archived_at: 't' })], { precheck: true, reopens: true, 'pause-for-reopen': [{ homeProjectId: 'p', workflowId: 'w', entries: [] }], check: { $each: [null, 'It is locked.'] } }), [TO_WORK, PLACE]],
  [world([card({ swimlane_id: DONE, archived_at: 't' })], { precheck: true, reopens: true, 'pause-for-reopen': [] }), [TO_WORK, PLACE]],
  [world([card({ swimlane_id: DONE, archived_at: 't' })], { precheck: true, reopens: true, 'pause-for-reopen': fails('It cannot be paused') }), [TO_WORK, PLACE, ['moving', 't']]],
  // Paused while the worktree is made.
  [world([card({ workflow_id: 'w' })], { 'workflow-state': { $each: ['running', 'paused'] }, worktree: after(50) }), [move(EXECUTING, { origin: 'workflow' }), tick(50), PLACE]],
  [world([card({ workflow_id: 'w' })], { 'workflow-state': 'running', worktree: after(50) }), [move(EXECUTING, { origin: 'automation' }), tick(50), PLACE]],
  [world([card({ workflow_id: 'w' })], { 'workflow-state': 'paused' }), [move(EXECUTING, { origin: 'workflow' }), PLACE]],
];

const OUT_OF_DATE = { status: 'queued', agent_never_ran_at: '2026-12-01T00:00:00.000Z' };
const RESETS: Array<[World, Call[]]> = [
  [busy({}, { card: { worktree_path: '/w/t' } }), [['hold', 't', 'Later'], HELD, move(TO_DO), PLACE, HELD]],
  [world([card()]), [move(TO_DO), PLACE]],
  [busy({ 'clean-up': { runs: "UPDATE tasks SET worktree_path = NULL, session_id = NULL" } }, { card: { worktree_path: '/w/t' } }), [move(TO_DO, { path: null }), PLACE]],
  [busy({ 'forget-pr': fails('SQLITE_BUSY: database is locked') }), [move(TO_DO), PLACE]],
  [busy({ 'clean-up': fails('The folder is in use') }), [move(TO_DO, { origin: 'mobile' }), PLACE]],
  [busy({ 'kill-by-task': fails('The host is gone') }), [move(TO_DO), PLACE]],
  // Out of Done.
  [world([card({ swimlane_id: DONE, archived_at: 't', worktree_path: '/w/t' }), record('r', 't', { status: 'suspended', suspended_by: 'system', agent_session_id: 'c' })]), [move(TO_DO), PLACE, MOVES, RECORDS]],
  // One whose automations are paused, which stay so.
  ...[TO_DO, EXECUTING].map((to): [World, Call[]] => [world([card({ swimlane_id: DONE, archived_at: 't', automations_disabled: 1 })]), [move(to), ['rows', 'p', 'SELECT swimlane_id, archived_at, automations_disabled FROM tasks']]]),
  [busy({ 'clean-up': after(50) }), [move(TO_DO), TO_WORK, tick(50), PLACE]],
  [busy({ 'clean-up': after(50) }), [move(TO_DO), now('shutting-down', true), tick(50)]],
  // The project is removed meanwhile.
  [busy({ 'clean-up': after(50) }), [move(TO_DO), CLOSE, tick(50)]],
  // The column has a name of the owner's.
  [busy({}, { sql: [lane("name = 'Later'", TO_DO)] }), [move(TO_DO), PLACE]],
  // The agent ends by itself while the card is dropped.
  [busy({ 'clean-up': after(50) }), [move(TO_DO), execute("UPDATE sessions SET status = 'exited'"), now('sessions', []), tick(50), PLACE, RECORDS]],
];

const USED = { model_id: 'claude-opus-4-1[1m]', permission_mode: 'plan', total_cost_usd: 1.234567, total_input_tokens: 10, total_output_tokens: 20, tool_call_count: 3, exited_at: '2026-12-01T00:01:00.400Z' };
const COMPLETIONS: Array<[World, Call[]]> = [
  [busy({}, { card: { worktree_path: '/w/t', worktree_skip_reason: 'not-git' }, record: USED }), [['hold', 't', 'Later'], move(DONE), PLACE, RECORDS, HELD, ['rows', 'p', 'SELECT worktree_skip_reason FROM tasks']]],
  [busy({ 'delete-worktree': false, reap: ['t'], artifacts: { onDone: 'delete' }, 'base-branch': 'develop' }, { card: { worktree_path: '/w/t' }, record: { model_id: 'gpt-5' } }), [move(DONE), PLACE]],
  [busy({ artifacts: { onDone: 'keep' } }, { card: { worktree_path: '/w/t' } }), [move(DONE, { path: null }), PLACE]],
  // One that waits for its slot, one that has no conversation, one that has ended, and none.
  [busy({}, { record: OUT_OF_DATE }), [move(DONE), RECORDS]],
  [busy({}, { record: { status: 'queued' } }), [move(DONE), RECORDS]],
  [busy({}, { record: { agent_session_id: null } }), [move(DONE), PLACE, RECORDS]],
  [world([card(), running({ status: 'exited' })]), [move(DONE), RECORDS]],
  [world([card(), running({ status: 'exited', session_type: 'run_script' })]), [move(DONE), RECORDS]],
  [world([card(), running({ status: 'exited', agent_session_id: null })]), [move(DONE), RECORDS]],
  [world([card()]), [move(DONE), PLACE]],
  [world([card(), record('r', 't', { status: 'suspended', suspended_by: 'user', agent_session_id: 'c' })]), [move(DONE), RECORDS]],
  // The conversation of a column with one of its own is newer, and stays as it is.
  [busy({}, { sql: [record('review', 't', { status: 'exited', agent_session_id: 'c-review', isolated_swimlane_id: PLANNING, started_at: '2026-12-03T00:00:00.000Z' })] }), [move(DONE), PLACE, RECORDS]],
  // The agent moves its own task, so its turn ends first.
  [busy({ activity: { s: 'thinking' } }), [move(DONE, { origin: 'agent', agent: true, mover: 's' }), ['in-own-call', 's'], RECORDS, tick(30_000), ['in-own-call', 's'], RECORDS]],
  [busy({ activity: { s: 'idle' } }), [move(DONE, { origin: 'agent', mover: 's' }), ['in-own-call', 's'], execute("UPDATE sessions SET status = 'exited'"), tick(1500), ['in-own-call', 's'], RECORDS]],
  [busy({ activity: { s: 'thinking' }, group: { $by: { exit: { $each: [null, after(50)] } } } }), [move(DONE, { origin: 'agent', mover: 's' }), TO_WORK, ['in-own-call', 's'], tick(30_000), PLACE]],
  [busy({ activity: { s: 'thinking' } }), [move(DONE, { origin: 'agent', mover: 'other' }), ['in-own-call', 's'], ['in-own-call', 'other']]],
  // The project is removed meanwhile.
  [busy({ suspend: after(50) }), [move(DONE), CLOSE, tick(50)]],
  [busy({ 'delete-worktree': after(50) }, { card: { worktree_path: '/w/t' } }), [move(DONE), CLOSE, tick(50)]],
  [busy({ 'end-shell-panes': after(50) }), [move(DONE), CLOSE, tick(50)]],
  // It goes back to work while its worktree is still set aside. The first move keeps its lock until that is done.
  // The lock played here keeps nobody out.
  [busy({ 'delete-worktree': after(50) }, { card: { worktree_path: '/w/t' } }), [move(DONE), TO_WORK, PLACE, tick(50), PLACE, MOVES]],
  // What fails.
  [busy({ suspend: fails('The host is gone') }), [move(DONE, { origin: 'agent' }), PLACE, RECORDS]],
  [busy({ capture: fails('The cache is gone') }), [move(DONE), PLACE, RECORDS]],
  [busy({ 'end-design-agent': fails('It runs on') }), [move(DONE), PLACE]],
  [busy({ 'end-shell-panes': fails('It runs on') }), [move(DONE), PLACE, RECORDS]],
  [busy({ reap: fails('The host is gone') }, { card: { worktree_path: '/w/t' } }), [move(DONE), PLACE]],
  // The move of an agent fails before its turn is over.
  [busy({ activity: { s: 'idle' }, 'end-shell-panes': fails('It runs on') }), [move(DONE, { origin: 'agent', mover: 's' }), ['in-own-call', 's'], tick(1500), ['in-own-call', 's'], RECORDS]],
  [busy({ 'destroy-lanes': fails('It stays open') }, { record: OUT_OF_DATE }), [move(DONE), RECORDS]],
];

const PARKED = lane('auto_spawn = 0');
const PARKS: Array<[World, Call[]]> = [
  [busy({}, { sql: [PARKED] }), [TO_WORK, PLACE, RECORDS]],
  [busy({}, { sql: [PARKED], record: OUT_OF_DATE }), [TO_WORK, PLACE, RECORDS]],
  [busy({ activity: { s: 'idle' } }, { sql: [PARKED] }), [move(EXECUTING, { origin: 'agent', mover: 's' }), tick(1500), RECORDS]],
  [world([card(), PARKED, record('r', 't', { status: 'suspended', suspended_by: 'system', agent_session_id: 'c', agent_never_ran_at: 't' })]), [TO_WORK, RECORDS]],
  [world([card(), PARKED, record('r', 't', { status: 'suspended', suspended_by: 'system', agent_session_id: 'c' })]), [TO_WORK, RECORDS]],
  [world([card(), PARKED]), [TO_WORK, PLACE]],
  // The profile of the task parks it.
  [busy({ profile: { id: 'f', name: 'Slow', columns: { [EXECUTING]: { autoSpawn: false } } } }), [TO_WORK, PLACE, RECORDS]],
  [world([card(), PARKED], { profile: { id: 'f', name: 'Fast', columns: { [EXECUTING]: { autoSpawn: true, modelOverride: 'big' } } } }), [TO_WORK, PLACE]],
  // The profile of the task starts one there.
  [world([card(), PARKED], { profile: { id: 'f', name: 'Fast', columns: {} } }), [TO_WORK]],
];

const restart = (reason: string) => ({ kind: 'restart', reason });
const RESTARTS: Array<[World, Call[]]> = [
  [busy({ fate: { kind: 'switch' } }), [move(EXECUTING, { prompt: 'Go on' }), PLACE, RECORDS]],
  [busy({ fate: { kind: 'switch' } }, { sql: [lane("session_target = 'isolated'")], card: { model_override: 'big' } }), [TO_WORK, PLACE]],
  // To another agent. What was picked for the first one goes, unless the task keeps its agent.
  [busy({ fate: { kind: 'handoff', targetAgent: 'codex' } }, { card: { model_override: 'big', effort_override: 'high' } }), [move(EXECUTING, { prompt: 'Go on' }), PLACE, RECORDS]],
  [busy({ fate: { kind: 'handoff', targetAgent: 'codex' } }, { card: { model_override: 'big', agent_override: 'claude' } }), [TO_WORK, PLACE]],
  [busy({ fate: { kind: 'handoff', targetAgent: 'codex' } }, { sql: [lane("agent_override = 'codex'")], card: { model_override: 'big' } }), [TO_WORK, PLACE]],
  ...['model', 'effort', 'plan-mode'].map((reason): [World, Call[]] => [busy({ fate: restart(reason) }), [move(EXECUTING, { prompt: 'Go on' }), PLACE, RECORDS]]),
  [busy({ fate: { kind: 'yield' } }), [move(EXECUTING, { prompt: 'Go on' }), PLACE]],
  [busy({ fate: restart('model') }, { record: OUT_OF_DATE }), [TO_WORK, RECORDS]],
  [busy({ fate: restart('model') }, { record: { agent_session_id: null } }), [TO_WORK, RECORDS]],
  [busy({ fate: restart('model'), activity: { s: 'thinking' } }), [move(EXECUTING, { origin: 'agent', mover: 's' }), execute("UPDATE sessions SET status = 'exited', exited_at = 't'"), tick(30_000), RECORDS]],
  ...[{ kind: 'switch' }, { kind: 'handoff', targetAgent: 'codex' }, { kind: 'yield' }].map((fate): [World, Call[]] => [busy({ fate, activity: { s: 'idle' } }), [move(EXECUTING, { origin: 'agent', mover: 's' }), ['in-own-call', 's'], tick(1500), ['in-own-call', 's'], PLACE, RECORDS]]),
  // The end of the session fails.
  [busy({ fate: restart('model'), suspend: fails('The host is gone') }), [TO_WORK, PLACE, RECORDS]],
  [busy({ fate: { kind: 'switch' }, capture: fails('The cache is gone') }), [TO_WORK, PLACE]],
  [busy({ fate: fails('disk I/O error') }), [TO_WORK, PLACE]],
  // A newer move comes while the session ends.
  [busy({ fate: { $each: [restart('model'), { kind: 'keep' }] }, suspend: after(50) }), [TO_WORK, move(CODE_REVIEW), tick(50), PLACE]],
];

const LONG = 'x'.repeat(20_001);
const exits = (...messages: object[]) => ({ $by: { exit: { says: messages } } });
const LEAVES: Array<[World, Call[]]> = [
  // Sent before the agent goes on, or not.
  [busy({ group: exits(says('/review'), says('Say it', 'deferred')), verifier: { $each: [true, null] } }), [TO_WORK]],
  [busy({ group: exits(says('Two\nlines')) }), [TO_WORK, PASTES]],
  [busy({ group: exits(says('Two\nlines')), sessions: [] }), [TO_WORK, PASTES]],
  [busy({ group: exits(says('/review')), deliver: fails('It is busy') }), [TO_WORK]],
  [world([card()], { group: exits(says('/review')) }), [TO_WORK]],
  // To columns that end the agent.
  [busy({ group: exits(says('/review')) }), [move(TO_DO)]],
  [busy({ group: exits() }), [move(DONE)]],
  [busy({ group: exits() }, { sql: [PARKED] }), [TO_WORK]],
  [busy({ fate: { kind: 'switch' } }), [TO_WORK]],
  // Kept for the agent that comes back.
  [busy({ fate: restart('model'), group: exits(says('Say it'), says('And this', 'deferred', 'other')), sessions: { $each: [[]] } }, { sql: [run('run'), run('other')] }), [TO_WORK, HELD, RUNS]],
  [busy({ fate: restart('plan-mode'), group: exits(says('Say it')), suspend: fails('The host is gone') }, { sql: [run('run')] }), [TO_WORK, HELD, RUNS]],
  [busy({ fate: { kind: 'yield' }, group: exits(says('Say it'), says(LONG)), sessions: [] }, { sql: [run('run')] }), [TO_WORK, HELD, RUNS]],
  [busy({ fate: restart('effort'), group: exits(says('')), sessions: [] }, { sql: [run('run')] }), [TO_WORK, HELD, RUNS]],
  // What rows show and say.
  [busy({ group: { $by: {
    exit: { progress: 'Asking...', notice: { title: 'Out', body: 'It leaves', projectId: 'p', taskId: 't' }, outcomes: [ran('succeeded'), ran('failed')] },
    enter: { progress: 'starting-agent', notice: { title: 'In', body: 'It comes', projectId: 'p', taskId: 't' }, outcomes: [ran('failed', { automationId: 'b', type: 'webhook' }), ran('failed')] },
  } } }), [TO_WORK, move(PLANNING), tick(60_000), TO_WORK]],
  [busy({ group: { $by: { exit: fails('The rows are gone'), enter: fails('They are still gone') } } }), [TO_WORK]],
  [busy({ group: exits(says('/review')), 'desktop-notification': fails('It is off') }, { world: { windowGone: true } }), [TO_WORK]],
  // Called off while they run.
  [busy({ group: { $by: { exit: after(50, { says: [says('/review')] }) } } }), [TO_WORK, ['stop-move', 't'], tick(50), PLACE]],
  [busy({ group: { $by: { exit: after(50), enter: after(50) } } }), [TO_WORK, tick(50), ['stop-move', 't'], tick(50)]],
  [busy({ group: { $by: { exit: after(50) } } }), [TO_WORK, now('shutting-down', true), tick(50)]],
];

const automation = (message: string, changes: object = {}, config: object = {}) => row('column_automations', {
  id: 'a', swimlane_id: EXECUTING, name: 'Say', type: 'send_message', trigger: 'enter', position: 0, enabled: 1, config_json: JSON.stringify({ message, mode: 'immediate', ...config }), created_at: 't', updated_at: 't', ...changes,
});
const STARTED_ON = { applied_model: 'small', applied_effort: 'low' };
const enters = (...messages: object[]) => ({ $by: { enter: { says: messages } } });
const KEEPS: Array<[World, Call[]]> = [
  [busy(), [TO_WORK, PLACE, RECORDS]],
  [busy({ 'permission-mode': 'plan', 'base-branch': 'develop' }, { sql: [automation('/review {{title}} in {{column}}')] }), [TO_WORK, ['keys-done', 0, 'confirmed']]],
  [busy({}, { sql: [automation('/review', {}, { mode: 'deferred' })] }), [move(EXECUTING, { path: null }), ['escalate', 0, ['/review']], ['keys-done', 0, 'unconfirmed', 'No answer']]],
  // The commands that did not arrive go with a restart.
  [busy({ restart: { $each: [true, false, fails('No CLI')] } }, { sql: [automation('/review')] }), [TO_WORK, ['escalate', 0, ['/model big', '/review']], ['escalate', 0, ['/review']], ['escalate', 0, ['/review']]]],
  // The row that says it was sent is put right, before it is written and after.
  [busy({}, { sql: [automation('/review')] }), [TO_WORK, execute(run('00000000-0000-4000-8000-000000000009')), execute(run('other')), ['keys-done', 0, 'cancelled'], RUNS]],
  [busy({ outcome: fails('The page is gone') }, { sql: [automation('/review')] }), [TO_WORK, ['keys-done', 0, 'failed', 'It is busy'], RUNS]],
  // One of many lines is pasted.
  [busy({ 'launches-after': 50 }, { sql: [automation('Look at\n{{title}}')] }), [TO_WORK, PASTES, tick(50), RUNS]],
  // Into a turn that goes on, and only when it is to be sent at once.
  [busy({ 'mid-turn': true, 'launches-after': 50 }, { sql: [automation('Look at\n{{title}}')] }), [TO_WORK, PASTES, tick(50), RUNS]],
  [busy({ 'mid-turn': true, 'launches-after': 50 }, { sql: [automation('Look at\n{{title}}', {}, { mode: 'deferred' })] }), [TO_WORK, PASTES, tick(50), RUNS]],
  // The column has another model or effort since the agent was judged, alone, with a command, and with a message that is pasted.
  [busy({}, { record: STARTED_ON, sql: [lane("model_override = 'big'")] }), [TO_WORK, PLACE]],
  [busy({}, { record: STARTED_ON, sql: [lane("effort_override = 'high'")] }), [TO_WORK]],
  [busy({}, { record: STARTED_ON, sql: [lane("model_override = 'big'"), automation('/review')] }), [TO_WORK, ['keys-done', 0, 'failed'], RUNS]],
  [busy({ 'launches-after': 50 }, { record: STARTED_ON, sql: [lane("model_override = 'big'"), automation('Look at\n{{title}}')] }), [TO_WORK, PASTES, tick(50), RUNS]],
  [busy({ profile: { id: 'f', name: 'Fast', columns: { [EXECUTING]: { modelOverride: 'small', autoCommand: '/fast' } } } }, { sql: [automation('/review')] }), [TO_WORK, PLACE]],
  // The task's own message goes before the column's, and one that is the same counts as the column's.
  [busy({}, { card: { auto_command: '/mine' }, sql: [automation('/review')] }), [TO_WORK]],
  [busy({}, { card: { auto_command: '/review' }, sql: [automation('/review')] }), [TO_WORK]],
  [busy({}, { card: { auto_command: '  ' }, sql: [automation('/review')] }), [TO_WORK]],
  [busy({}, { sql: [automation('  ')] }), [TO_WORK]],
  [busy({}, { sql: [automation('{{unknown}}')] }), [TO_WORK]],
  // Rows that are not sent now.
  [busy({}, { sql: [automation('/review', {}, { condition: 'Is it done?' })] }), [TO_WORK]],
  [busy({}, { sql: [automation('/review', { enabled: 0 })] }), [TO_WORK]],
  [busy({}, { card: { automations_disabled: 1 }, sql: [automation('/review')] }), [TO_WORK]],
  // Files that go with it.
  [busy({ 'attachments-on-host': 'host:/a.png' }, { sql: [row('task_attachments', { id: 'f', task_id: 't', filename: 'a.png', file_path: '/a.png', media_type: 'image/png', size_bytes: 1, created_at: 't' }), automation('/look {{attachments}}')] }), [TO_WORK]],
  [busy({ 'attachments-on-host': after(50) }, { sql: [automation('/look {{attachments}} {{title}}')] }), [TO_WORK, ['stop-move', 't'], tick(50), PLACE]],
  [busy({ 'attachments-on-host': fails('The host is gone') }, { sql: [automation('/look {{attachments}}')] }), [TO_WORK, PLACE]],
  // What the rows of the new column say to the agent.
  [busy({ group: enters(says('/review'), says('Then this', 'deferred', 'other')), verifier: true }, { sql: [run('run'), run('other')] }), [TO_WORK, ['keys-done', 0, 'failed'], ['keys-done', 1, 'cancelled'], RUNS]],
  [busy({ group: { $by: { exit: { runs: 'UPDATE tasks SET session_id = NULL' }, enter: { says: [says('/review')] } } } }), [TO_WORK]],
  [busy({ group: { $by: { exit: { runs: 'DELETE FROM sessions; DELETE FROM tasks' }, enter: { says: [says('/review')] } } } }), [TO_WORK]],
  [busy({}, { world: { projects: [] } }), [TO_WORK]],
];

const NOW = '2026-12-23T09:00:00.000Z';
const paused = (by: string, changes: object = {}) => record('r', 't', { status: 'suspended', suspended_by: by, suspended_at: NOW, agent_session_id: 'c', ...changes });
const PAUSES: Array<[World, Call[]]> = [
  [world([card(), paused('user')]), [TO_WORK, PLACE, RECORDS]],
  [world([card(), paused('auto')]), [TO_WORK, MOVES]],
  [world([card(), paused('auto')]), [move(EXECUTING, { origin: 'mobile' })]],
  [world([card(), paused('auto')]), [move(EXECUTING, { origin: 'automation' })]],
  [world([card(), paused('auto')]), [move(EXECUTING, { origin: 'agent' })]],
  [world([card(), paused('auto')], { owner: true }), [move(EXECUTING, { origin: 'agent', asks: true }), MOVES]],
  [world([card(), paused('auto')], { owner: { $each: [false, fails('No transcript')] } }), [move(EXECUTING, { origin: 'agent', asks: true }), move(CODE_REVIEW, { origin: 'agent', asks: true }), MOVES]],
  // A newer move comes while the owner's words are read.
  [world([card(), paused('auto')], { owner: after(50, true) }), [move(EXECUTING, { origin: 'agent', asks: true }), ['moving', 't'], move(CODE_REVIEW), tick(50), PLACE, MOVES]],
  [world([card(), paused('auto')], { 'workflow-state': 'paused' }), [TO_WORK]],
  [world([card(), paused('auto')], { 'workflow-state': fails('disk I/O error') }), [TO_WORK]],
  [world([card(), paused('auto')], { 'under-recovery': true }), [TO_WORK]],
  [world([card(), paused('auto', { launch_failed_at: 't' })]), [TO_WORK]],
  [world([card(), paused('system')]), [TO_WORK]],
  // One that comes back from Done starts, whoever paused it.
  [world([card({ swimlane_id: DONE, archived_at: 't' }), paused('user')]), [TO_WORK, PLACE]],
];

const STARTS: Array<[World, Call[]]> = [
  [world([card({ swimlane_id: TO_DO })], { worktree: { path: '/w/t' }, 'setup-runs': 'It still runs.' }), [move(EXECUTING, { prompt: 'Go on', carries: true }), PLACE]],
  [world([card({ worktree_path: '/w/t' }), lane("model_override = 'big'")], { profile: { id: 'f', name: 'Fast', columns: {} } }), [TO_WORK]],
  // What was picked for the agent of the last column goes with it.
  [world([card({ agent: 'claude', model_override: 'big', effort_override: 'high' }), lane("agent_override = 'codex'")]), [TO_WORK, PLACE]],
  [world([card({ agent: 'claude', agent_override: 'claude', model_override: 'big' }), lane("agent_override = 'codex'")]), [TO_WORK, PLACE]],
  [world([card({ agent: 'claude', model_override: 'big' }), lane("agent_override = 'claude'")]), [TO_WORK, PLACE]],
  [world([card({ model_override: 'big' }), lane("agent_override = 'codex'")], {}, { projects: [] }), [TO_WORK, PLACE]],
  // The setup script, and an agent that starts beside it.
  [world([card()], { 'init-script': 'background', worktree: { path: '/w/t' } }), [TO_WORK]],
  [world([card()], { 'init-script': 'hold-prompt', worktree: { path: '/w/t', early: 'early' }, start: { adopts: true } }), [TO_WORK]],
  [world([card()], { 'init-script': 'hold-prompt', worktree: { early: 'early' } }), [TO_WORK]],
  [world([card()], { 'init-script': 'hold-prompt', worktree: { early: 'early' }, checkout: fails('It is dirty'), 'discard-early': fails('It runs on') }), [TO_WORK, PLACE]],
  [world([card()], { 'init-script': fails('The settings cannot be read') }), [TO_WORK, PLACE]],
  // It waits for other work in the repo.
  [world([card()], { worktree: { waits: { jobsAhead: 2, runningLabel: 'create-worktree:abc', runningElapsedMs: 5400 } } }), [TO_WORK]],
  [world([card()], { worktree: after(50, { waits: { jobsAhead: 1, runningLabel: null, runningElapsedMs: 0 } }) }), [TO_WORK, tick(40), ['send', { id: 1 }, 'getSpawnProgress'], tick(10), ['send', { id: 1 }, 'getSpawnProgress']]],
];

const LEFT = '/p/.kangentic/worktrees/7';
const FAILED_WORKTREE = { worktree: fails('fatal: it exists already') };
const FAILURES: Array<[World, Call[]]> = [
  // The task goes back, and what a worktree left is taken away.
  [world([card({ swimlane_id: TO_DO, position: 3 })], { ...FAILED_WORKTREE, exists: { $by: { [LEFT]: { $each: [true, false] } } } }), [move(EXECUTING, { origin: 'agent' }), PLACE, MOVES, ['moving', 't']]],
  [world([card({ branch_name: 'mine' })], { ...FAILED_WORKTREE, exists: { $by: { [LEFT]: true } }, 'remove-worktree': fails('It is in use') }), [TO_WORK]],
  [world([card({ worktree_path: '/w/gone' })], { ...FAILED_WORKTREE, exists: { $by: { '/w/gone': { $each: [false, true] }, [LEFT]: true } }, marked: { $by: { '/w/gone': true } }, 'remove-branch': false }), [TO_WORK]],
  [world([card()], { ...FAILED_WORKTREE, creating: { $by: { [LEFT]: true } } }), [TO_WORK]],
  [world([card()], { ...FAILED_WORKTREE, prune: fails('It is locked') }), [TO_WORK]],
  [world([card()], { ...FAILED_WORKTREE, 'git-lock': fails('It is locked') }), [TO_WORK]],
  [world([card({ worktree_path: '/w/t' })], { ...FAILED_WORKTREE, exists: true }), [TO_WORK]],
  [world([card()], FAILED_WORKTREE), [move(EXECUTING, { path: null }), PLACE]],
  [world([card()], { worktree: { missing: true } }), [TO_WORK, PLACE]],
  [world([card()], { worktree: { foreign: 'It is another one' } }), [TO_WORK, PLACE]],
  [world([card()], { checkout: fails('It is dirty') }), [TO_WORK, PLACE, MOVES]],
  [world([card()], { start: { fails: 'No CLI', runs: "UPDATE tasks SET session_id = 'new', worktree_path = '/w/t'" } }), [TO_WORK, PLACE]],
  [world([card()], { start: { fails: 'No CLI', runs: `UPDATE tasks SET swimlane_id = '${CODE_REVIEW}'` } }), [TO_WORK, PLACE]],
  [world([card()], { start: { fails: 'No CLI', runs: 'DELETE FROM task_moves; DELETE FROM tasks' } }), [TO_WORK, PLACE]],
  [world([card()], { start: { fails: 'No CLI' }, 'remove-by-task': fails('The host is gone') }), [TO_WORK, PLACE]],
  [busy({ fate: restart('model'), start: { fails: 'No CLI' } }), [TO_WORK, PLACE]],
  // Its project is closed meanwhile.
  [world([card()], { worktree: after(50, fails('fatal: it exists already')) }), [move(EXECUTING, { open: true }), ['leave'], tick(50), PLACE, MOVES, ['moving', 't']]],
  [world([card()], { start: after(50, { fails: 'No CLI' }) }), [move(EXECUTING, { open: true }), ['leave'], tick(50), PLACE, MOVES, ['moving', 't']]],
  // The task goes with its project meanwhile.
  [world([card()], { worktree: after(50, fails('fatal: it exists already')) }), [TO_WORK, execute('DELETE FROM task_moves; DELETE FROM tasks'), tick(50), PLACE]],
];

const OVERTAKEN: Array<[World, Call[]]> = [
  // The agent of the column is changed while the task is on its way there.
  [world([card(), lane("agent_override = 'claude', model_override = 'big'")], { worktree: { runs: lane("agent_override = 'codex'") } }), [TO_WORK, PLACE]],
  [world([card()], { worktree: { runs: `UPDATE tasks SET swimlane_id = '${CODE_REVIEW}'` } }), [TO_WORK]],
  [world([card()], { worktree: { runs: "UPDATE tasks SET session_id = 'other'" } }), [TO_WORK, PLACE]],
  [world([card()], { worktree: { runs: 'DELETE FROM task_moves; DELETE FROM tasks' } }), [TO_WORK]],
  // By a newer move, at each point.
  [world([card()], { lock: { $each: [after(50), null] } }), [TO_WORK, move(CODE_REVIEW), tick(50), PLACE]],
  [world([card()], { worktree: { $each: [after(50, { early: 'early' }), null] } }), [TO_WORK, move(CODE_REVIEW), tick(50), PLACE, MOVES]],
  [world([card()], { checkout: { $each: [after(50), null] }, worktree: { early: 'early' } }), [TO_WORK, move(CODE_REVIEW), tick(50), PLACE]],
  [world([card()], { lock: { $each: [null, after(50), null] } }), [TO_WORK, ['stop-move', 't'], tick(50), PLACE]],
  [world([card()], { start: { $each: [after(50, { runs: "UPDATE tasks SET session_id = 'new'" }), null] } }), [TO_WORK, ['stop-move', 't'], tick(50), PLACE]],
  // By the end of the app.
  [world([card()], { worktree: after(50) }), [TO_WORK, now('shutting-down', true), tick(50), PLACE]],
  [world([card()], { worktree: after(50, fails('It ends')) }), [TO_WORK, now('shutting-down', true), tick(50), PLACE]],
  [world([card()], { lock: after(50) }), [TO_WORK, now('shutting-down', true), tick(50), PLACE]],
  [busy({ fate: restart('model'), suspend: after(50) }), [TO_WORK, now('shutting-down', true), tick(50), PLACE]],
];

const input = (to = EXECUTING) => ({ taskId: 't', targetSwimlaneId: to, targetPosition: 0 });
const NOTICE = { projectId: 'p', taskId: 't', taskTitle: 'One', lastActiveAt: null };
const PAGES: Array<[World, Call[]]> = [
  [world([card()]), [['send', { id: 1 }, 'move', input()], ['send', { id: 2 }, 'move', input(CODE_REVIEW), 'p'], ['send', { id: 2, gone: true }, 'move', input(), 'p'], PLACE]],
  [world([card()]), [['send', { id: 2 }, 'move', input('gone'), 'p'], ['send', { id: 2 }, 'move', input(), 'nowhere']]],
  [{ projects: [] }, [['send', { id: 2 }, 'move', input()]]],
  [world([card()], { checkout: after(50, fails('It is dirty')) }), [['send', { id: 2 }, 'move', input(), 'p'], now('shutting-down', true), tick(50)]],
  [world([card()]), [
    ['send', { id: 1 }, 'takeConversationExpired', 'p'], ['expired-notice', NOTICE], ['expired-notice', { ...NOTICE, taskId: 'gone' }], ['send', { id: 1 }, 'takeConversationExpired'], ['send', { id: 1 }, 'takeConversationExpired', 'q'],
    ['send', { id: 1 }, 'takeConversationExpired', 'p'], ['send', { id: 1 }, 'takeConversationExpired', 'p'], ['expired-notice', { ...NOTICE, projectId: 'nowhere' }], ['send', { id: 1 }, 'takeConversationExpired', 'nowhere'],
  ]],
  [world([card()], { start: after(50) }), [TO_WORK, ['send', { id: 1 }, 'getSpawnProgress'], tick(50), ['send', { id: 1 }, 'getSpawnProgress']]],
];

export default {
  'moves-on-the-board': moveScenarios(BOARD),
  'moves-in-workflows': moveScenarios(WORKFLOWS),
  'moves-to-todo': moveScenarios(RESETS),
  'moves-to-done': moveScenarios(COMPLETIONS),
  'moves-that-park': moveScenarios(PARKS),
  'moves-that-restart': moveScenarios(RESTARTS),
  'moves-and-their-rows': moveScenarios(LEAVES),
  'moves-that-keep': moveScenarios(KEEPS),
  'moves-of-paused-tasks': moveScenarios(PAUSES),
  'moves-that-start': moveScenarios(STARTS),
  'moves-that-fail': moveScenarios(FAILURES),
  'moves-overtaken': moveScenarios(OVERTAKEN),
  'moves-from-pages': moveScenarios(PAGES),
};
