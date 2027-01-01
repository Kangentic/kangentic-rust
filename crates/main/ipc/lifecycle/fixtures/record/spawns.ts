// The start of a task's agent when the task enters a column, and a row that is run again. The engine, the runner of the
// rows and the messages that are held are the original's. The agents, their terminals and git are made up.
import { EventEmitter } from 'node:events';
import * as fs from 'node:fs';
import { setAccountService } from '../../../../../../src/main/accounts/account-service';
import type { SpawnCommandOptions } from '../../../../../../src/main/agent/agent-adapter';
import { agentRegistry } from '../../../../../../src/main/agent/agent-registry';
import { trackEvent } from '../../../../../../src/main/analytics/analytics';
import { resetAutomationAgentCacheForTests } from '../../../../../../src/main/automations/automation-agent';
import { __resetAutomationFailureCooldownsForTest } from '../../../../../../src/main/automations/automation-run-outcome';
import { automationRunReporter } from '../../../../../../src/main/automations/automation-runner';
import { sentMessageRunReporter } from '../../../../../../src/main/automations/sent-message-runs';
import { showAutomationNotification } from '../../../../../../src/main/automations/shared/show-automation-notification';
import * as abandoned from '../../../../../../src/main/automations/turn-end/abandoned-turns';
import * as delivery from '../../../../../../src/main/automations/turn-end/agent-message-delivery';
import { deliverAgentMessageInBackground } from '../../../../../../src/main/automations/turn-end/agent-message-delivery';
import { AGENT_REPLY_TIMEOUT_MS, readSessionFinalReply } from '../../../../../../src/main/automations/turn-end/final-reply-reader';
import { moveTaskFromRow } from '../../../../../../src/main/automations/turn-end/move-from-row';
import * as recaps from '../../../../../../src/main/automations/turn-end/recap-turns';
import * as passes from '../../../../../../src/main/automations/turn-end/turn-end-passes';
import { onKangenticText } from '../../../../../../src/main/automations/turn-end/typed-message-ledger';
import { projectDbs } from '../../../../../../src/main/db/database';
import { devPortRepository } from '../../../../../../src/main/db/repositories/dev-port-repository';
import { SessionRepository } from '../../../../../../src/main/db/repositories/session-repository';
import { runGitCommand } from '../../../../../../src/main/git/git-client';
import { readCommitsSince, readWorktreeHead } from '../../../../../../src/main/git/worktree-head';
import * as held from '../../../../../../src/main/held-messages/held-messages';
import { registerResumeController, releaseResumeController } from '../../../../../../src/main/ipc/handlers/session-resume-controllers';
import * as spawns from '../../../../../../src/main/ipc/helpers/agent-spawn';
import { runAutomationAgain } from '../../../../../../src/main/ipc/helpers/automation-run-again';
import { deliverExitMessage } from '../../../../../../src/main/ipc/helpers/exit-message-delivery';
import { idlePauseLiftReporter } from '../../../../../../src/main/ipc/helpers/idle-pause-lift';
import * as expired from '../../../../../../src/main/ipc/helpers/pending-conversation-expired';
import { getProjectRepos } from '../../../../../../src/main/ipc/helpers/project-repos';
import * as taskGit from '../../../../../../src/main/ipc/helpers/task-git';
import { withTaskLock } from '../../../../../../src/main/ipc/task-lifecycle-lock';
import { setPlanApprovalModeResolver } from '../../../../../../src/main/plan-approval/plan-approval-spawns';
import { reportPreflightFailure } from '../../../../../../src/main/pty/agent-launch-report';
import { resetHostFileSyncState } from '../../../../../../src/main/remote/host-file-sync';
import { setRemoteProjectLookup } from '../../../../../../src/main/remote/host-paths';
import { setHostAccessLookup } from '../../../../../../src/main/remote/host-transfer';
import { setRemoteLaunchResolver } from '../../../../../../src/main/remote/remote-launch';
import { retrievalClient } from '../../../../../../src/main/retrieval/retrieval-client';
import { isShuttingDown } from '../../../../../../src/main/shutdown-state';
import type { EarlyAgentHandle } from '../../../../../../src/main/transition-engine/early-agent';
import { __resetSpawnProgressForTest } from '../../../../../../src/main/transition-engine/spawn-progress';
import { waitForTurnCompletion } from '../../../../../../src/main/transition-engine/turn-completion';
import { workflowOfTask } from '../../../../../../src/main/workflows/workflow-home';
import { isUnderWorkflowRecovery } from '../../../../../../src/main/workflows/workflow-recovery-state';
import { DEFAULT_CONFIG, type AutomationConfig, type AutomationType, type LaunchStartPath, type Session, type SpawnSessionInput, type Task } from '../../../../../../src/shared/types';
import { scenarios, type Call, type Log, type Methods } from '../../../../automations/fixtures/record/steps';
import { EXECUTING, PLANNING, row, session as sessionRow, task as taskRow, TESTS, TO_DO } from '../../../../db/repositories/fixtures/record/harness';
import { session } from './small';
import { standInGit } from './task_git';
import { closeDatabase, contextOf, Fake, openDatabases, replace, reportsTo, type World } from './world';

interface AgentFacts {
  /** Whether its input box takes a first message, once it runs. */
  inputBox?: boolean;
  typesFreshPrompt?: boolean;
  typesResumePrompt?: boolean;
  /** It has Kangentic's tools, or has them only after its first turn. */
  tools?: 'at once' | 'late';
  verifies?: boolean;
  /** It answers what an automation asks. */
  answers?: boolean;
}

interface Options {
  from?: string;
  to?: string;
  /** The column the task's settings are of. Null is none. */
  settings?: string | null;
  skip?: boolean;
  signal?: boolean;
  startPath?: LaunchStartPath;
  path?: string | null;
  continuation?: string;
  suppress?: boolean;
  carries?: boolean;
  explicit?: boolean;
  resumes?: boolean;
  lifts?: boolean;
  setup?: string;
}

const TASK = 'task-1234567890';

/** Says of a long description how long it is, so that a recording of one can be read. */
function short(value: unknown): unknown {
  if (typeof value === 'string') return value.replace(/x{1000,}/g, (run) => `x*${run.length}`);
  if (Array.isArray(value)) return value.map(short);
  if (value === null || typeof value !== 'object') return value;
  return Object.fromEntries(Object.entries(value).map(([key, member]) => [key, short(member)]));
}

function app(world: World, all: Log): Methods {
  const log: Log = (event) => { all(short(event) as unknown[]); };
  const fake = new Fake(world, log);
  openDatabases(world);
  __resetSpawnProgressForTest();
  taskGit.__resetSpawnWarningCooldownsForTest();
  expired.__resetPendingConversationExpiredForTest();
  __resetAutomationFailureCooldownsForTest();
  resetAutomationAgentCacheForTests();
  resetHostFileSyncState();
  held.resetHeldMessagesForTests();
  for (const kept of [delivery.pasteChains, passes.groupControllers, passes.followUps, passes.messageDeliveryControllers]) kept.clear();
  recaps.resetRecapSessionsForTests();
  abandoned.resetAbandonedTurnsForTests();
  const reporters = [[held.heldMessagesReporter, 'held_messages'], [idlePauseLiftReporter, 'idle_pause_lift'], [sentMessageRunReporter, 'sent_message_run'], [automationRunReporter, 'automation_runner']] as const;
  for (const [reporter, source] of reporters) Object.assign(reporter, { report: reportsTo(log, source) });
  Object.assign(devPortRepository, { getByTaskId: () => undefined });
  // The recorder's files in memory have everything but this.
  Object.assign(fs.promises, {
    mkdtemp: async (prefix: string) => {
      await fs.promises.mkdir(`${prefix}1`);
      return `${prefix}1`;
    },
  });
  onKangenticText({ given: (projectId: string, sessionId: string, text: string) => { log(['typed', projectId, sessionId, text]); }, notDelivered: () => undefined } as never);
  setPlanApprovalModeResolver(() => undefined as never);
  setAccountService({ resolveForSpawn: async () => null, resolveForBackgroundRun: async () => null, reportProblem: () => undefined } as never);
  Object.assign(retrievalClient, { call: async (method: string, input: object) => (await fake.later('worker', method, input)) ?? null });
  setRemoteProjectLookup(null);
  setHostAccessLookup(null);
  setRemoteLaunchResolver(null);

  const agentOf = (name: string, facts: AgentFacts) => {
    return {
      name,
      displayName: name,
      sessionType: `${name}_agent`,
      supportsCallerSessionId: true,
      resumePromptDelivery: facts.typesResumePrompt ? 'typed' : 'command-line',
      remoteCliName: name,
      runtime: {},
      ...(facts.typesFreshPrompt ? { freshPromptDelivery: 'typed' } : {}),
      ...(facts.inputBox === undefined ? {} : { firstPromptMayBeTyped: () => facts.inputBox }),
      ...(facts.tools ? { kangenticMcp: {}, kangenticMcpMissesFirstTurn: facts.tools === 'late' } : {}),
      ...(facts.verifies ? { getSubmissionVerifier: () => async () => true } : {}),
      ...(facts.answers ? { answerFromContext: async () => String(await fake.later('answer', name)) } : {}),
      detect: async (override?: string | null) => {
        await fake.later('detect', name, ...(override ? [override] : []));
        return { found: true, path: `/usr/bin/${name}`, version: null };
      },
      ensureTrust: async () => undefined,
      locateSessionHistoryFile: async (id: string, cwd: string, place: { kind: string } | null, transcript: string | null) => (await fake.later('history', name, id, cwd, place?.kind ?? null, transcript)) ?? null,
      buildCommand: (options: SpawnCommandOptions) => {
        const tools = options.mcpServerUrl === undefined ? [] : [options.mcpServerUrl, options.mcpServerToken, ...(options.mcpServerEnabled === true ? [] : [options.mcpServerEnabled ?? null])];
        fake.ask('build', name, options.resume ? 'resume' : 'new', options.sessionId ?? null, options.prompt ?? null, options.model ?? null, options.effort ?? null, options.permissionMode, ...tools);
        return `${name} run`;
      },
      buildEnv: () => null,
      removeHooks: () => undefined,
    };
  };
  const registered = Reflect.get(agentRegistry, 'adapters') as object;
  const agents = Object.entries((fake.quiet('agents') ?? { claude: {}, codex: {} }) as Record<string, AgentFacts>);
  Object.assign(agentRegistry, { adapters: new Map(agents.map(([name, facts]) => [name, agentOf(name, facts)])) });

  const live = new Map(((fake.quiet('sessions') ?? []) as Session[]).map((one) => [one.id, one]));
  const isLive = (one: Session) => one.status === 'running' || one.status === 'queued';
  /** Sessions that started ahead of their task. */
  const hidden = new Set<string>();
  /** Gives up as soon as the signal says so. */
  const unlessStopped = async <Answer>(work: Promise<unknown>, signal: AbortSignal | undefined, stopped: Answer): Promise<unknown> => {
    if (signal?.aborted) return stopped;
    return Promise.race([work, new Promise((resolve) => { signal?.addEventListener('abort', () => resolve(stopped), { once: true }); })]);
  };
  const reaches = async (name: string, sessionId: string, timeoutMs: number | null, signal?: AbortSignal) => (await unlessStopped(fake.later(name, sessionId, timeoutMs), signal, false)) !== false;
  const manager = Object.assign(new EventEmitter(), {
    listSessions: () => [...live.values()],
    getSession: (id: string) => live.get(id),
    findLiveSessionByTaskId: (taskId: string) => [...live.values()].find((one) => one.taskId === taskId && isLive(one) && !hidden.has(one.id)),
    isWritable: (id: string) => live.get(id)?.status === 'running',
    agentStartPending: () => fake.quiet('starting') ?? false,
    getSessionAgentName: () => 'claude',
    getSessionCommandCwd: () => '/p',
    pasteQueuesMidTurn: () => fake.quiet('queues-mid-turn') ?? false,
    bracketedPasteMode: () => fake.quiet('bracketed') ?? true,
    getActivityCache: () => Object.fromEntries([...live.keys()].map((id) => [id, 'idle'])),
    isTurnHeldByBackgroundWork: () => false,
    awaitAgentLaunched: (id: string, timeoutMs: number, signal?: AbortSignal) => reaches('launched', id, timeoutMs, signal),
    awaitAgentReady: (id: string) => reaches('ready', id, null),
    awaitInputReady: (id: string, timeoutMs: number, signal?: AbortSignal) => reaches('input', id, timeoutMs, signal),
    readPendingDraft: async () => fake.quiet('draft') ?? null,
    getShell: async () => 'bash',
    spawn: async (input: SpawnSessionInput) => {
      await fake.later('spawn', input.id, input.taskId);
      live.set(input.id!, session(input.id!, { taskId: input.taskId, projectId: 'p', status: (fake.quiet('spawns') ?? 'running') as Session['status'] }));
      if (input.hiddenUntilAdopted) hidden.add(input.id!);
      return live.get(input.id!);
    },
    markIdleAuthoritative: () => undefined,
    getAgentReportedTranscriptPath: () => null,
    reannounceOpenTurn: () => undefined,
    isHiddenUntilAdopted: (id: string) => hidden.has(id),
    awaitAltScreen: async () => fake.quiet('at-input') ?? true,
    adoptSession: (id: string) => {
      log(['adopt', id]);
      return hidden.delete(id);
    },
    getFreeAgentSlots: () => 1,
    hasSessionForTask: () => false,
    columnBlocks: () => false,
    kill: (id: string) => {
      fake.ask('kill', id);
      live.delete(id);
    },
    awaitExit: (id: string) => fake.later('await-exit', id),
    remove: (id: string) => { fake.ask('remove', id); },
  });

  const config = () => {
    const changed: Record<string, unknown> = { ...DEFAULT_CONFIG };
    for (const [section, values] of Object.entries((fake.quiet('config') ?? {}) as Record<string, object>)) changed[section] = { ...(changed[section] as object), ...values };
    return changed;
  };
  const context = contextOf(fake, {}, {
    configManager: { getEffectiveConfig: config, load: config },
    boardConfigManager: {
      getDefaultBaseBranch: () => fake.quiet('board-branch') ?? null,
      getDefaultBaseBranchForPath: () => fake.quiet('board-branch') ?? 'trunk',
      getBoardProfiles: (path?: string) => fake.ask('profiles', path ?? null) ?? [],
    },
    terminalSubmitScheduler: {
      hasPending: () => false,
      awaitIdle: async () => 'idle',
      scheduleKeystrokes: (taskId: string, sessionId: string, commands: Array<{ text: string; verify: string }>, options: { mode: string; verifier: unknown; freshlySpawned?: boolean; onOutcome: (report: unknown) => void }) => {
        log(['schedule', taskId, sessionId, commands.map(({ text, verify }) => [text, verify]), options.mode, Boolean(options.verifier), options.freshlySpawned === true]);
        options.onOutcome({ ...reportOf(sessionId, commands.map(({ text }) => text), 'confirmed'), textReachedAgent: true });
      },
    },
    terminalSubmit: {
      submitContent: async (sessionId: string, text: string, options: { source: string; bracketed?: boolean; retryEnter?: boolean; signal?: AbortSignal; onEntered?: () => void }) => {
        await fake.later('paste', sessionId, text, options.source, options.bracketed === true, options.retryEnter === false);
        options.onEntered?.();
      },
    },
  });
  const tools = fake.quiet('tools');
  Object.assign(context, { mcpServerHandle: tools ? { urlForProject: (id: string) => `${String(tools)}/${id}`, token: 'secret' } : null });
  Object.assign(context, { sessionManager: manager, projectRepo: { ...context.projectRepo, list: () => world.projects ?? [] } });
  const stopFlush = held.registerHeldMessageFlush(context);

  const deliverMessage = deliverAgentMessageInBackground;
  const sent: Array<{ sessionId: string; onOutcome: (report: unknown) => void }> = [];
  const resumes: AbortController[] = [];
  const git = standInGit(fake, log);
  const restore = replace({
    trackEvent: (name: string, props?: object) => { log(['track', name, props ?? {}]); },
    showAutomationNotification: (_context: unknown, input: object) => { fake.ask('notify', input); },
    waitForTurnCompletion: async (_manager: unknown, sessionId: string, options: { signal?: AbortSignal }) => (await unlessStopped(fake.later('turn', sessionId), options.signal, 'aborted')) ?? 'completed',
    deliverAgentMessageInBackground: (_context: unknown, message: { taskId: string; sessionId: string; message: string; mode: string; verifier: unknown; freshlySpawned?: boolean; onOutcome: (report: unknown) => void }) => {
      log(['message', sent.length, message.taskId, message.sessionId, message.message, message.mode, Boolean(message.verifier), message.freshlySpawned === true]);
      sent.push(message);
    },
    deliverExitMessage: async (_context: unknown, taskId: string, sessionId: string, message: string, mode: string, verifier: unknown, signal: AbortSignal, reason: string) => {
      if (await unlessStopped(fake.later('type', taskId, sessionId, message, mode, Boolean(verifier)), signal, 'stopped') === 'stopped') throw new Error(reason);
    },
    readSessionFinalReply: async (turn: { sessionId: string; agentSessionId?: string | null }, _sessions: unknown, timeoutMs = AGENT_REPLY_TIMEOUT_MS) => {
      const text = await fake.later('final-reply', turn.sessionId, turn.agentSessionId ?? null, timeoutMs);
      return typeof text === 'string' ? { text } : null;
    },
    readCommitsSince: async (cwd: string, sha: string, limit: number) => (await fake.later('commits', cwd, sha, limit)) ?? null,
    readWorktreeHead: async (cwd: string) => ({ branch: null, sha: (await fake.later('head', cwd)) ?? null }),
    moveTaskFromRow: async (_context: unknown, input: { projectId: string; projectPath: string; task: { id: string }; fromColumn: { id: string }; move: object; fromTurnEndGroup: boolean }) => (
      { columnName: (await fake.later('move', input.projectId, input.projectPath, input.task.id, input.fromColumn.id, input.move, input.fromTurnEndGroup)) ?? 'Tests' }
    ),
    reportPreflightFailure: (failure: { cause: string; error: Error; agent: string | null; startPath: string; alreadyCounted?: boolean }) => {
      log(['preflight', failure.cause, failure.error.message, failure.agent ?? null, failure.startPath, failure.alreadyCounted ?? false]);
    },
    withTaskLock: async (taskId: string, work: () => Promise<unknown>) => {
      await fake.later('lock-task', taskId);
      try {
        return await work();
      } finally {
        log(['unlock-task', taskId]);
      }
    },
    registerResumeController: (taskId: string, controller: AbortController) => {
      log(['resume-begins', taskId]);
      resumes.push(controller);
    },
    releaseResumeController: (taskId: string) => { log(['resume-ends', taskId]); },
    isShuttingDown: () => false,
    // What the recap of a conversation that is gone says of the branch.
    runGitCommand: async (_folder: string, args: string[]) => {
      const answer = fake.quiet('recap-git', args.join(' '));
      if (typeof answer !== 'string') throw new Error('It is no checkout');
      return answer;
    },
    workflowOfTask: (task: Task, projectId: string) => {
      const state = fake.ask('workflow-state', task.id, projectId);
      return state ? { state } : null;
    },
    isUnderWorkflowRecovery: (taskId: string) => fake.ask('under-recovery', taskId) ?? false,
  }, () => ({
    trackEvent, showAutomationNotification, waitForTurnCompletion, deliverAgentMessageInBackground, deliverExitMessage, readSessionFinalReply, readCommitsSince, readWorktreeHead, moveTaskFromRow,
    reportPreflightFailure, withTaskLock, registerResumeController, releaseResumeController, isShuttingDown, runGitCommand, workflowOfTask, isUnderWorkflowRecovery,
  }));

  // The clock of the recorder does not reach this one.
  const { timeout } = AbortSignal;
  AbortSignal.timeout = (milliseconds: number) => {
    const controller = new AbortController();
    setTimeout(() => { controller.abort(new DOMException('The operation was aborted due to timeout', 'TimeoutError')); }, milliseconds);
    return controller.signal;
  };
  const caller = new AbortController();
  let early: EarlyAgentHandle | null = null;
  const repos = () => getProjectRepos(context, 'p');
  const laneOf = (id: string | null | undefined) => (id ? repos().swimlanes.getById(id)! : id as null | undefined);
  const engineOf = (path: string | null) => {
    const { automations, automationRuns, tasks, attachments } = repos();
    const sessionRepo = new SessionRepository(projectDbs.get('p')!);
    return { engine: spawns.createTransitionEngine(context, automations, automationRuns, tasks, sessionRepo, attachments, 'p', path), sessionRepo };
  };
  const pathOf = (options: Options) => (options.path === undefined ? '/p' : options.path);
  const rows = (query: string) => projectDbs.get('p')!.prepare(query).all();
  return {
    end: () => {
      // What still waits is let go before the next list begins.
      passes.supersedeMessageDeliveries(TASK);
      recaps.resetRecapSessionsForTests();
      stopFlush();
      restore();
      git.restore();
      onKangenticText(null);
      setPlanApprovalModeResolver(null);
      setAccountService(null);
      for (const [reporter] of reporters) Reflect.deleteProperty(reporter, 'report');
      Object.assign(agentRegistry, { adapters: registered });
      Reflect.deleteProperty(devPortRepository, 'getByTaskId');
      Reflect.deleteProperty(retrievalClient, 'call');
      AbortSignal.timeout = timeout;
    },
    close: () => { closeDatabase('p'); },
    now: (name: string, answer: unknown) => { world.answers = { ...world.answers, [name]: answer }; },
    sql: (statement: string) => { projectDbs.get('p')!.exec(statement); },
    look: () => short({
      tasks: rows('SELECT session_id, agent, agent_override, model_override, auto_command_state, auto_command_text, auto_command_error FROM tasks ORDER BY id'),
      sessions: rows('SELECT id, session_type, isolated_swimlane_id, prompt, status, owed_messages FROM sessions ORDER BY rowid'),
      runs: rows('SELECT automation_name, status, detail FROM automation_runs ORDER BY rowid'),
      held: rows('SELECT message, session_id, status, error FROM session_messages_sent ORDER BY rowid'),
      handoffs: rows('SELECT from_session_id, to_session_id, from_agent, to_agent, session_history_path FROM handoffs'),
    }),
    again: (projectId: string, automationId: string) => runAutomationAgain(context, projectId, TASK, automationId),
    spawn: (options: Options = {}) => {
      const { tasks, attachments } = repos();
      const { engine, sessionRepo } = engineOf(pathOf(options));
      return spawns.spawnAgent({
        context, engine, tasks, sessionRepo, attachments, task: tasks.getById(TASK)!, projectId: 'p', projectPath: pathOf(options), fromSwimlaneId: options.from ?? TO_DO, toLane: laneOf(options.to ?? EXECUTING)!,
        settingsSourceLane: laneOf(options.settings), skipPromptTemplate: options.skip, signal: options.signal ? caller.signal : undefined, startPath: options.startPath, continuationPrompt: options.continuation,
        suppressAutoCommand: options.suppress, moveCarriesMessage: options.carries, explicitStart: options.explicit, resumesEntry: options.resumes, liftsIdlePause: options.lifts,
        earlyAgent: early ?? undefined, setupStillRunning: options.setup === undefined ? undefined : spawns.setupStillRunningNote(options.setup),
      });
    },
    early: async (options: Options = {}) => {
      const { tasks, automations, automationRuns, attachments } = repos();
      early = await spawns.createEarlyAgentLauncher({
        context, tasks, automations, automationRuns, attachments, taskId: TASK, toLane: laneOf(options.to ?? EXECUTING)!, settingsSourceLane: laneOf(options.settings), projectId: 'p', projectPath: pathOf(options),
        explicitStart: options.explicit, startPath: options.startPath, signal: options.signal ? caller.signal : undefined,
      })('/p/.kangentic/worktrees/12');
      return early?.sessionId;
    },
    mode: (path: string | null) => spawns.resolveInitScriptMode(context, path, async () => null)?.mode,
    'setup-note': (path: string | null, created: string | null) => spawns.setupStillRunningFor(context, path, spawns.resolveInitScriptMode(context, path, async () => null), created),
    auto: (swimlaneId: string, options: spawns.AutoSpawnForTaskOptions = {}, projectId = 'p') => spawns.autoSpawnForTask(context, projectId, { id: TASK, title: 'Fix it' }, swimlaneId, options),
    abort: () => { caller.abort(); },
    'abort-resume': () => { resumes.at(-1)!.abort(); },
    supersede: () => { passes.supersedeMessageDeliveries(TASK); },
    hold: (message: string) => { held.holdTaskMessage(context, { projectId: 'p', taskId: TASK, message }); },
    changed: (id: string, status: Session['status']) => {
      live.set(id, { ...live.get(id)!, status });
      manager.emit('session-changed', id, live.get(id));
    },
    gone: (id: string) => {
      live.delete(id);
      manager.emit('exit', id);
    },
    'agent-ran': (id: string) => { manager.emit('agent-ran', id); },
    recap: (id: string) => recaps.recapKindOf(id),
    'recap-ends': (id: string, proceed: boolean) => { recaps.forgetRecapSession(id, proceed); },
    outcome: (index: number, outcome: string, more: object = {}) => {
      sent[index].onOutcome({ ...reportOf(sent[index].sessionId, ['What was sent'], outcome), ...more });
    },
    // The original's own, which every other list has a stand-in for.
    message: (sessionId: string, message: string, mode: 'immediate' | 'deferred', isNew: boolean) => {
      deliverMessage(context, { taskId: TASK, sessionId, message, mode, verifier: null, ...(isNew ? { freshlySpawned: true } : {}), onOutcome: (report) => { log(['told', { ...report, textReachedAgent: report.textReachedAgent !== false }]); } });
    },
    // What `turn-end-runner.ts` asks of the engine once a turn has ended.
    'turn-ends': async (agentReply: string | null, holdMoves: string | null, only: string[] | null) => {
      const { engine } = engineOf('/p');
      const [task, column] = [repos().tasks.getById(TASK)!, laneOf(EXECUTING)!];
      const listed = repos().automations.getForTrigger(EXECUTING, 'turn_end');
      const { signal } = caller;
      const vars = engine.resolveGroupTemplateVars(task, column, 'turn_end', { agentReply });
      const asked = listed.filter((one) => one.condition);
      const checked = await engine.checkConditions(engine.conditionCheckInput(task, column, 'turn_end', asked, vars, { agentReply }), { signal }, engine.conditionCheckCall(task, column));
      const summary = await engine.executeTransition(task, column, 'turn_end', {
        signal,
        onlyIds: new Set(only ?? listed.map((one) => one.id)),
        agentReply,
        conditionAnswers: new Map(checked.ok ? checked.answers : []),
        conditionUnavailableReason: checked.ok ? undefined : checked.reason,
        conditionUnavailableCallId: checked.ok ? null : checked.callId ?? null,
        deliverToAgent: async (message, mode) => { log(['deliver', message, mode]); },
        moveTask: (move) => moveTaskFromRow(context, { projectId: 'p', projectPath: '/p', task, fromColumn: column, move, fromTurnEndGroup: true }),
        showNotification: (notification) => showAutomationNotification(context, notification),
        onProgress: (label) => { log(['progress', label]); },
        holdMoves: holdMoves ?? undefined,
        releaseHeldMoves: new Set<string>(),
      });
      return { checked: checked.ok ? [...checked.answers] : checked.reason, held: summary.heldMoveRowId ?? null, outcomes: summary.outcomes.map((one) => [one.name, one.status, one.detail]) };
    },
  };
}

/** What became of a message, as the scheduler tells it. */
const reportOf = (sessionId: string, commands: string[], outcome: string) => ({
  taskId: TASK, sessionId, commands, outcome, unconfirmedCommands: outcome === 'confirmed' ? [] : commands, discardedDraft: null, interruptedTurn: false, escalated: false,
});

const now = (name: string, answer: unknown): Call => ['now', name, answer];
const sql = (statement: string): Call => ['sql', statement];
const throws = (message: string) => ({ $throws: message });
const after = (milliseconds: number, value?: unknown) => ({ $after: milliseconds, ...(value === undefined ? {} : { $value: value }) });
const look: Call = ['look'];

const card = (values: Record<string, unknown> = {}) => taskRow(TASK, { display_id: 12, title: 'Fix it', description: 'It breaks.', swimlane_id: EXECUTING, ...values });
/** A row of a column. */
const auto = (id: string, type: AutomationType, config: AutomationConfig, values: Record<string, unknown> = {}) => row('column_automations', {
  id, swimlane_id: EXECUTING, name: `Row ${id}`, type, trigger: 'enter', position: 0, config_json: JSON.stringify(config), created_at: 't', updated_at: 't', ...values,
});
const says = (id: string, message: string, values: Record<string, unknown> = {}, mode: 'immediate' | 'deferred' = 'immediate') => auto(id, 'send_message', { message, mode }, values);
const tells = (id: string, values: Record<string, unknown> = {}) => auto(id, 'notify', { title: 'Look', body: '{{title}}' }, values);
const lane = (values: string, id = EXECUTING) => `UPDATE swimlanes SET ${values} WHERE id = '${id}'`;
/** Column rows of the new board that this file does not want. */
const EMPTY = 'DELETE FROM column_automations';
const given = (rows: string[], answers: Record<string, unknown> = {}, more: Partial<World> = {}): World => ({
  open: { id: 'p', path: '/p' }, projects: [{ id: 'p', name: 'Project', path: '/p' }], sql: { p: [EMPTY, ...rows] }, answers, ...more,
});
/** The task's own conversation, which was paused. */
const paused = (values: Record<string, unknown> = {}) => sessionRow('old', TASK, {
  cwd: '/p', status: 'suspended', suspended_at: '2026-12-02T00:00:00.000Z', suspended_by: 'system', agent_session_id: 'conversation-1', permission_mode: 'default', prompt: 'Asked', ...values,
});
/** Its conversation was of a CLI elsewhere, so it is gone. */
const lost = (values: Record<string, unknown> = {}) => paused({ total_cost_usd: 1.5, cli_target: JSON.stringify({ kind: 'wsl', distro: 'Ubuntu' }), ...values });
const running = { sessions: [session('s', { taskId: TASK, projectId: 'p' })] };
const works = [card({ session_id: 's', agent: 'claude' }), sessionRow('s', TASK, { status: 'running' })];

const again = (automationId = 'row', projectId = 'p'): Call => ['again', projectId, automationId];
const turnEnd = (config: AutomationConfig, values: Record<string, unknown> = {}) => auto('row', 'notify', { title: '{{agentReply}}', ...config }, { trigger: 'turn_end', ...values });
const RERUNS: Array<[World, Call[]]> = [
  [given([card(), tells('row')]), [again(), again('gone'), look]],
  [given([card(), tells('row')], { 'lock-task': after(20) }), [again(), ['tick', 20]]],
  [given([tells('row')]), [again()]],
  [given([auto('row', 'move_to_column', { column: 'Tests' }, { trigger: 'turn_end' })]), [again()]],
  [given([card(), 'PRAGMA foreign_keys = OFF', tells('row', { swimlane_id: 'gone-column' })]), [again()]],
  [given([card(), says('row', 'Bye', { trigger: 'exit' })]), [again()]],
  [given([card(), tells('row', { trigger: 'exit' })]), [again()]],
  [given([card(), tells('row')], {}, { projects: [] }), [again()]],
  [given([card(), tells('row')], {}, { projects: [{ id: 'p', name: 'Project', path: '' }] }), [again()]],
  [given([card(), tells('row', { enabled: 0 })]), [again()]],
  // The message goes to the agent that runs, and what becomes of it is noted.
  [given([...works, says('row', 'Look at {{title}}')], { ...running, agents: { claude: { verifies: true } } }), [again(), ['outcome', 0, 'failed', { reason: 'It said no.' }], look]],
  [given([...works, says('row', '/review', {}, 'deferred')], running), [again(), ['outcome', 0, 'confirmed'], look]],
  [given([card(), says('row', 'Look')]), [again()]],
  // It fails.
  [given([card(), tells('row')], { notify: throws('No window') }), [again(), look]],
  [given([card(), tells('row'), "CREATE TRIGGER keep BEFORE INSERT ON automation_runs BEGIN SELECT RAISE(ABORT, 'The runs are kept'); END"]), [again()]],
  [given([card(), tells('row', { condition: 'It is Friday' })], { agents: { claude: { answers: true } }, config: { automation: { agent: 'claude' } }, answer: after(400_000, 'C1: yes - it is') }), [again(), ['tick', 299_999], ['tick', 100_001], look]],
  // It has five minutes.
  ...[299_999, 300_001].map((wait): [World, Call[]] => [
    given([card(), auto('row', 'move_to_column', { column: 'Tests' }, { trigger: 'turn_end' })], { move: after(wait, throws('It is held')) }), [again(), ['tick', 299_999], ['tick', 1], ['tick', 1], look],
  ]),
  [given([card(), tells('row')], { 'lock-task': after(20) }), [again(), ['close'], ['tick', 20]]],
  // What the agent said last, for a row of its turn's end.
  [given([...works, turnEnd({})], { ...running, 'final-reply': 'All *good*' }), [again(), look]],
  [given([...works, turnEnd({})], running), [again()]],
  [given([...works, turnEnd({ title: 'No reply' })], running), [again()]],
  [given([card(), turnEnd({})]), [again()]],
  [given([...works, sessionRow('t', TASK, { status: 'running' }), turnEnd({})], { ...running, 'final-reply': after(20, 'All good') }), [again(), sql("UPDATE tasks SET session_id = 't'"), ['tick', 20]]],
  [given([...works, turnEnd({}, { final_line: 'Verdict: Ready' })], { ...running, 'final-reply': 'Fine.\nVerdict: Ready' }), [again(), now('final-reply', 'Fine.\nVerdict: Blocked'), again()]],
  // A move.
  [given([card(), auto('row', 'move_to_column', { column: 'Tests', message: 'Go on' }, { trigger: 'turn_end' })]), [again(), look]],
  [given([card(), auto('row', 'move_to_column', { column: 'Tests' }, { trigger: 'turn_end' })], { move: throws('The task left Executing before it could be moved.') }), [again()]],
  [given([card({ swimlane_id: TESTS }), auto('row', 'move_to_column', { column: 'Tests' }, { trigger: 'turn_end' })]), [again()]],
  [given([card({ swimlane_id: TESTS }), tells('row')]), [again()]],
  // The task moved while the row waited for its turn.
  [given([card(), auto('row', 'move_to_column', { column: 'Tests' }, { trigger: 'turn_end' })], { 'lock-task': after(20) }), [again(), sql(`UPDATE tasks SET swimlane_id = '${TESTS}'`), ['tick', 20], look]],
  // A condition nobody can check.
  [given([card(), tells('row', { condition: 'It is Friday' })], { config: { automation: { agent: null } } }), [again()]],
  [given([card(), tells('row', { condition: 'It is Friday' })], { agents: { claude: { answers: true } }, config: { automation: { agent: 'claude' } }, answer: 'C1: yes - it is' }), [again(), now('answer', 'C1: no - it is not'), again(), look]],
];

const spawn = (options: Options = {}): Call => ['spawn', options];
const hold = (message = 'By the way.'): Call => ['hold', message];
/** The ids of what a start makes: the first is the session's own. */
const made = (count: number) => `00000000-0000-4000-8000-${String(count).padStart(12, '0')}`;
/** The first message has a condition, and its answer comes late. */
const asksFirst = [lane("first_message = 'Do it', first_message_condition = 'It is Friday'")];
const late = { agents: { claude: { answers: true }, codex: {} }, config: { automation: { agent: 'claude' } }, answer: after(20, 'C1: yes - it is') };
const STARTS: Array<[World, Call[]]> = [
  // Who starts none.
  [given([card({ swimlane_id: PLANNING }), lane('auto_spawn = 0', PLANNING)]), [spawn({ to: PLANNING }), spawn({ to: TO_DO, explicit: true }), spawn({ to: PLANNING, explicit: true }), look]],
  ...['user', 'auto', 'low_memory', 'system'].flatMap((by): Array<[World, Call[]]> => [
    [given([card(), paused({ suspended_by: by }), tells('told')]), [spawn(), look]],
  ]),
  [given([card(), paused({ suspended_by: 'user' })]), [spawn({ explicit: true })]],
  [given([card(), paused({ suspended_by: 'user' }), tells('told'), says('sent', 'Look', { position: 1 })]), [spawn({ resumes: true }), look]],
  [given([card(), paused({ suspended_by: 'auto' }), tells('told'), says('sent', 'Look', { position: 1 })]), [spawn({ lifts: true }), look]],
  [given([card(), paused({ suspended_by: 'user' }), tells('told'), says('sent', 'Look', { position: 1 })]), [spawn({ lifts: true, settings: TO_DO }), look]],
  [given([card(), paused({ suspended_by: 'auto' }), tells('told')], { 'under-recovery': true, notify: throws('No window') }), [spawn({ lifts: true }), look]],
  [given([card(), paused({ suspended_by: 'auto', launch_failed_at: 't' }), "CREATE TRIGGER keep BEFORE INSERT ON automation_runs BEGIN SELECT RAISE(ABORT, 'The runs are kept'); END", tells('told')]), [spawn({ lifts: true })]],
  // The plain start.
  [given([card()]), [spawn({ startPath: 'workflow' }), look]],
  [given([card()]), [spawn({ path: null })]],
  [given([card()]), [spawn({ skip: true, setup: 'npm ci' })]],
  [given([card()]), [spawn({ setup: 'npm ci' })]],
  [given([card(), says('sent', 'Look at {{title}}')]), [spawn(), look]],
  [given([card(), says('sent', 'Look at {{title}}')], { spawns: 'queued' }), [spawn(), look]],
  [given([card(), says('sent', '/review {{title}}')]), [spawn(), ['outcome', 0, 'failed', { reason: 'It said no.' }], look]],
  [given([card(), says('sent', '/review {{title}}')], { spawns: 'queued' }), [spawn(), look, ['outcome', 0, 'cancelled', { textReachedAgent: false }], look]],
  [given([card(), says('sent', 'Look', {}, 'deferred')], { agents: { claude: { verifies: true } } }), [spawn(), ['outcome', 0, 'confirmed'], look]],
  [given([card(), says('one', 'One'), says('two', 'Two', { position: 1 })]), [spawn(), ['outcome', 0, 'confirmed'], look]],
  [given([card(), says('one', 'One'), says('two', 'One', { position: 1 })]), [spawn(), look]],
  [given([card(), says('sent', 'Look')]), [spawn({ suppress: true }), look]],
  [given([card(), says('sent', 'Look')]), [spawn({ skip: true, setup: 'npm ci' })]],
  [given([card(), says('sent', '/review')]), [spawn({ skip: true, setup: 'npm ci' }), look]],
  [given([card(), tells('told')], { notify: throws('No window') }), [spawn(), look]],
  // The column's own first message.
  [given([card(), lane('first_message_enabled = 0')]), [spawn()]],
  [given([card(), lane("first_message = '/plan {{title}}'"), says('sent', 'Look')]), [spawn(), look]],
  [given([card(), lane("first_message = 'Do {{title}}'"), says('sent', 'Look')]), [spawn(), look]],
  [given([card(), lane("first_message = 'Do it', first_message_condition = 'It is Friday'"), says('sent', 'Look')], { config: { automation: { agent: null } } }), [spawn(), look]],
  [given([card(), lane("first_message = 'Do it', first_message_condition = 'It is Friday'"), says('sent', 'Look', { condition: 'It is late' })], { agents: { claude: { answers: true } }, config: { automation: { agent: 'claude' } }, answer: 'C1: yes - it is\nC2: yes - it is' }), [spawn(), look]],
  [given([card(), lane("first_message = 'Do it', first_message_condition = 'It is Friday'")], { agents: { claude: { answers: true } }, config: { automation: { agent: 'claude' } }, answer: 'C1: no - it is not' }), [spawn(), look]],
  // The task's own command.
  [given([card({ auto_command: ' /fix {{title}} ' })]), [spawn(), look]],
  [given([card({ auto_command: 'Mind {{title}}' }), says('sent', 'Look')]), [spawn(), look]],
  [given([card({ auto_command: 'Mind {{title}}' }), lane('first_message_enabled = 0'), tells('told')]), [spawn(), look]],
  [given([card({ auto_command: '/fix' }), says('sent', '/review'), says('more', 'More', { position: 1 })]), [spawn(), look]],
  [given([card({ auto_command: '/fix' })]), [spawn({ suppress: true })]],
  // A conversation that goes on.
  [given([card(), paused()]), [spawn({ continuation: 'Go on with the plan.' }), look]],
  [given([card(), paused(), says('sent', 'Look')]), [spawn({ continuation: 'Go on with the plan.' }), look]],
  [given([card(), paused(), says('sent', '/review')]), [spawn({ setup: 'npm ci' }), look]],
  [given([card({ auto_command: '/fix' }), paused()]), [spawn(), look]],
  [given([card(), paused(), says('sent', 'Look')], { agents: { claude: { typesResumePrompt: true } } }), [spawn(), look]],
  [given([card(), paused()], { agents: { claude: { typesResumePrompt: true } } }), [spawn({ continuation: 'Go on with the plan.' }), look]],
  [given([card(), paused(), lane("session_spawn_strategy = 'always_spawn_new'"), says('sent', 'Look')]), [spawn(), look]],
  [given([card(), paused(), lane("session_target = 'isolated'"), says('sent', 'Look')], { head: 'c0ffee' }), [spawn(), look]],
  // It is gone, so the agent opens on a recap.
  [given([card(), lost(), says('sent', 'Look')]), [hold(), spawn(), look, ['recap', made(10)], ['recap-ends', made(10), true], look]],
  [given([card(), lost()], { worker: { $by: { 'summary.forTask': 'So far, so good.' } }, 'recap-git': { $by: { 'rev-parse --abbrev-ref HEAD': 'fix-it' } } }), [spawn({ continuation: 'Go on.' }), ['tick', 60_000]]],
  [given([card(), lost({ isolated_swimlane_id: EXECUTING }), lane("session_target = 'isolated', session_spawn_strategy = 'create_or_resume'"), says('sent', 'Look')]), [spawn(), look]],
  [given([card({ auto_command: '/fix' }), lost()]), [spawn(), look]],
  // Settings.
  [given([card({ run_mode: 'agent_override' }), lane("model_override = 'opus', effort_override = 'high'", PLANNING)]), [spawn({ settings: PLANNING }), look]],
  [given([card({ run_mode: 'agent_override' }), lane("model_override = 'opus'")]), [spawn({ settings: null }), look]],
  [given([card({ run_mode: 'agent_override' }), lane("model_override = 'opus'")]), [spawn(), look]],
  [given([card(), lane("model_override = 'opus', effort_override = 'high', permission_mode = 'plan', agent_override = 'codex'")]), [spawn(), look]],
  [given([card(), lane("model_override = 'opus'", PLANNING)]), [spawn({ settings: PLANNING }), look]],
  [given([card({ profile_id: 'fast' })], { profiles: [{ id: 'fast', name: 'Fast', columns: { [EXECUTING]: { modelOverride: 'haiku' } } }] }), [spawn({ settings: null })]],
  [given([card()], {}, { projects: [] }), [spawn()]],
  [given([card(), tells('told', { config_json: JSON.stringify({ title: '{{fromColumn}} to {{toColumn}}' }) })]), [spawn({ from: PLANNING }), sql('UPDATE tasks SET session_id = NULL'), spawn({ from: '*' }), sql('UPDATE tasks SET session_id = NULL'), spawn({ from: 'gone' })]],
  [given([card(), auto('legacy', 'spawn_agent' as AutomationType, { agent: 'claude', promptTemplate: 'Work on {{title}}.' }), says('sent', 'Look', { position: 1 })]), [spawn(), look]],
  [given([card({ auto_command: '/fix' }), auto('legacy', 'spawn_agent' as AutomationType, { agent: 'claude', promptTemplate: 'Work on {{title}}.' })]), [spawn(), look]],
  [given([card({ auto_command: '/fix' }), lost(), auto('legacy', 'spawn_agent' as AutomationType, { agent: 'claude', promptTemplate: 'Work on {{title}}.' }), says('sent', 'Look', { position: 1 })]), [spawn(), look]],
  // The agent already runs.
  [given([...works, says('sent', 'Look')], running), [hold(), spawn(), look]],
  [given([...works, tells('told')], running), [spawn()]],
  // It cannot start.
  [given([card(), says('sent', 'Look')], { spawn: throws('No terminal') }), [hold(), spawn({ startPath: 'retry' }), look]],
  [given([card()], { detect: throws('It is broken') }), [spawn(), look]],
  [given([card(), "CREATE TRIGGER keep BEFORE INSERT ON automation_runs BEGIN SELECT RAISE(ABORT, 'The runs are kept'); END", says('sent', 'Look')]), [spawn(), look]],
  ...['detect', 'spawn'].map((step): [World, Call[]] => [given([card(), says('sent', 'Look')], { [step]: after(20) }), [hold(), spawn({ signal: true }), ['abort'], ['tick', 20], look]]),
  [given([card()]), [['abort'], spawn({ signal: true })]],
  // The board names its own base branch.
  [given([card(), lane("first_message = 'From {{baseBranch}}'"), says('sent', 'Look at {{baseBranch}}')], { 'board-branch': 'develop' }), [spawn(), look]],
  // The start is called off while the condition of the first message is asked.
  [given([card(), ...asksFirst], late), [hold(), spawn({ signal: true }), ['abort'], ['tick', 20], look]],
  // A task that starts from To Do, which has a row of its own.
  [given([card({ swimlane_id: TO_DO }), lane('auto_spawn = 1', TO_DO), tells('told', { swimlane_id: TO_DO }), says('sent', 'Look', { swimlane_id: TO_DO, position: 1 })]), [spawn({ to: TO_DO }), spawn({ to: TO_DO, explicit: true }), look]],
];

/** Messages that waited for the agent. */
const HELD: Array<[World, Call[]]> = [
  [given([card()]), [hold(), spawn(), look, ['outcome', 0, 'confirmed'], look]],
  [given([card()]), [hold(), spawn(), ['outcome', 0, 'failed', { reason: 'It said no.', textReachedAgent: false }], look]],
  [given([card()]), [hold(), spawn(), ['outcome', 0, 'confirmed', { sessionId: 'gone' }], look]],
  [given([card(), says('sent', 'Look')]), [hold(), spawn(), look]],
  [given([card(), says('sent', 'Look')], { starting: true }), [hold(), spawn(), look, ['agent-ran', made(10)], look]],
  [given([card(), says('sent', 'Look')], { spawns: 'queued' }), [hold(), spawn(), look, ['gone', made(10)], look]],
  [given([card(), says('sent', 'Look')], { spawns: 'queued' }), [hold(), spawn(), ['changed', made(10), 'running'], look]],
  [given([card(), says('sent', '/review')]), [hold(), spawn(), look, ['outcome', 0, 'confirmed'], ['tick', 10_000], look]],
  [given([card(), says('sent', 'Look', {}, 'deferred')]), [hold(), spawn(), ['outcome', 0, 'confirmed'], look]],
  [given([card(), paused()]), [hold(), spawn(), look]],
  [given([card(), paused()]), [hold(), spawn({ continuation: 'Go on with the plan.' }), look]],
  [given([card(), paused(), says('sent', '/review')]), [hold(), spawn(), look]],
  [given([card(), paused(), says('sent', 'Look')], { agents: { claude: { typesResumePrompt: true } } }), [hold(), spawn(), ['outcome', 0, 'unconfirmed'], look]],
  [given([card(), paused()], { agents: { claude: { typesResumePrompt: true } } }), [hold(), spawn({ continuation: 'Go on.' }), ['outcome', 0, 'confirmed'], look]],
  [given([card({ auto_command: '/fix' })]), [hold(), hold('And this.'), spawn(), look]],
];

const long = () => [card(), "UPDATE tasks SET description = replace(hex(zeroblob(65000)), '0', 'x')", lane("first_message = '{{title}} {{description}}'")];
const boxed = { agents: { claude: { inputBox: true, verifies: true } } };
/** The first message is too long for the command, so it is typed. */
const TYPED: Array<[World, Call[]]> = [
  [given(long(), boxed), [spawn(), look]],
  [given([...long(), says('sent', 'Look')], boxed), [hold(), spawn(), look]],
  [given([...long(), says('sent', '/review')], boxed), [spawn(), look]],
  // The row of an older version starts the agent.
  [given([...long(), auto('legacy', 'spawn_agent' as AutomationType, { agent: 'claude', promptTemplate: 'Work on {{title}}: {{description}}' }), says('sent', 'Look', { position: 1 })], boxed), [spawn(), look]],
  [given(long(), { ...boxed, bracketed: false }), [spawn()]],
  [given(long(), { ...boxed, paste: throws('It is busy') }), [hold(), spawn(), look]],
  [given(long(), { ...boxed, ready: false }), [spawn(), look]],
  [given(long(), { ...boxed, turn: 'timeout' }), [spawn(), look]],
  [given(long(), { ...boxed, turn: 'exited' }), [spawn(), look]],
  // Its first screen waits for a person.
  [given([...long(), says('sent', '/review')], { ...boxed, input: { $each: [false, after(50), true] } }), [hold(), spawn(), look, ['tick', 50], ['outcome', 0, 'confirmed'], look]],
  [given([...long(), says('sent', '/review')], { ...boxed, input: { $each: [false, after(50), true] } }), [spawn(), ['supersede'], ['tick', 50], look]],
  [given([...long(), says('sent', '/review')], { ...boxed, input: { $each: [false, after(50, false)] } }), [spawn(), ['changed', made(9), 'suspended'], ['tick', 50], look]],
  [given(long(), { ...boxed, input: { $each: [false, after(50, false)] } }), [hold(), spawn(), ['tick', 50], look]],
  [given(long(), { ...boxed, input: { $each: [false, after(50), true] }, paste: throws('It is busy') }), [hold(), spawn(), ['tick', 50], look]],
  [given(long(), { ...boxed, input: { $each: [false, after(50), true] } }), [hold(), spawn({ signal: true }), ['abort'], ['tick', 50], look]],
  // The person answers after ten minutes.
  [given(long(), { ...boxed, input: { $each: [false, after(600_000), true] } }), [hold(), spawn(), ['tick', 599_999], look, ['tick', 1], look]],
  // It waits for a slot.
  [given([...long(), says('sent', '/review')], { ...boxed, spawns: 'queued' }), [hold(), spawn(), look, ['changed', made(10), 'running'], look]],
  [given(long(), { ...boxed, spawns: 'queued' }), [hold(), spawn(), ['gone', made(9)], look]],
  [given(long(), { ...boxed, spawns: 'queued', input: { $each: [false, true] } }), [spawn(), ['changed', made(8), 'running'], look]],
  [given(long(), { ...boxed, spawns: 'queued', input: after(20) }), [spawn(), ['changed', made(8), 'running'], ['changed', made(8), 'suspended'], ['tick', 20], look]],
  // The first message fits, and the column's message after it does not. The agent starts with the first, and the other
  // one is typed.
  [given([...long().slice(0, 2), lane("first_message = '{{title}}'"), says('sent', '{{description}}')], { agents: { claude: { verifies: true } } }), [hold(), spawn(), look]],
  // A held message is part of what is typed. Left out: the first of these with a row in place of the task's command.
  // The original then waits for the agent (`launched`) before it says that the row runs, and the port after, because
  // paste_in_background of kangentic-automations starts its work once the caller has returned. All else is the same.
  [given([card({ auto_command: 'Look' }), ...long().slice(1)], { ...boxed, paste: throws('It is busy') }), [hold(), spawn(), look]],
  [given([...long(), says('sent', 'Look')], { ...boxed, input: { $each: [false, after(50), true] } }), [hold(), spawn(), look, ['tick', 50], look]],
  [given([...long(), says('sent', 'Look')], { ...boxed, input: { $each: [false, after(50), true] }, paste: throws('It is busy') }), [hold(), spawn(), ['tick', 50], look]],
];

/** What the column's own conversation did while the task's was away. */
const isolated = (values: Record<string, unknown> = {}) => sessionRow('review', TASK, {
  cwd: '/p', status: 'exited', isolated_swimlane_id: PLANNING, started_at: '2026-12-03T00:00:00.000Z', agent_session_id: 'conversation-2', start_head_sha: 'c0ffee', ...values,
});
const COMMITS = { head: 'f00d', commits: [{ sha: 'beef', subject: 'fix: it' }], omitted: 0 };
const RECAPS: Array<[World, Call[]]> = [
  [given([card(), paused(), isolated()], { commits: COMMITS, 'final-reply': ' All fixed. ' }), [spawn(), look, ['recap', made(8)], ['recap', made(9)]]],
  [given([card(), paused(), isolated(), says('sent', 'Look')], { commits: COMMITS }), [spawn(), look]],
  [given([card(), paused(), isolated(), says('sent', '/review')], { commits: COMMITS }), [hold(), spawn(), look, ['recap-ends', made(10), true], ['outcome', 0, 'confirmed'], look]],
  [given([card(), paused(), isolated(), says('sent', '/review')], { commits: COMMITS }), [hold(), spawn(), ['recap-ends', made(10), false], look]],
  [given([card(), paused(), isolated(), says('sent', '/review')], { commits: COMMITS }), [spawn(), ['supersede'], look]],
  [given([card(), paused(), isolated(), says('sent', '/review')], { commits: COMMITS }), [spawn(), sql('UPDATE tasks SET session_id = NULL'), ['recap-ends', made(9), true], look]],
  [given([card(), paused(), isolated(), says('sent', '/review')], { commits: COMMITS }), [spawn(), ['tick', 1_200_000], look]],
  [given([card(), paused(), isolated()], { commits: COMMITS }), [spawn({ continuation: '/plan' }), ['recap-ends', made(8), true], ['outcome', 0, 'confirmed']]],
  [given([card(), paused(), isolated()], { commits: COMMITS, 'final-reply': 'All fixed.' }), [hold(), spawn({ carries: true }), look]],
  [given([card(), paused(), isolated()], { commits: COMMITS }), [spawn({ suppress: true })]],
  [given([card(), paused(), isolated()]), [spawn()]],
  [given([card(), paused(), isolated(), says('sent', 'Look')], { commits: COMMITS, agents: { claude: { typesResumePrompt: true } } }), [spawn(), look]],
  [given([card(), paused(), isolated(), says('sent', '/review')], { commits: COMMITS, agents: { claude: { typesResumePrompt: true } } }), [spawn(), ['outcome', 0, 'failed'], look]],
  [given([card(), paused(), isolated()], { commits: COMMITS, agents: { claude: { typesResumePrompt: true } } }), [spawn(), ['outcome', 0, 'confirmed']]],
  // The recap was not sent, and a command is no place for it.
  [given([card(), paused(), isolated(), says('empty', '{{prUrl}}'), says('sent', '/review', { position: 1 })], { commits: COMMITS, agents: { claude: { typesResumePrompt: true } } }), [spawn({ continuation: 'Go on' }), look]],
  [given([card(), paused(), isolated(), says('empty', '{{prUrl}}'), says('sent', '/review', { position: 1 })], { commits: COMMITS, agents: { claude: { typesResumePrompt: true } } }), [hold(), spawn(), look]],
  [given([card(), paused(), isolated()], { commits: after(5_000, COMMITS) }), [spawn(), ['tick', 3_000]]],
  // None for a conversation that does not go on: in a column that starts anew, in one of its own, and with another agent.
  [given([card(), paused(), isolated(), lane("session_spawn_strategy = 'always_spawn_new'")], { commits: COMMITS }), [spawn(), look]],
  [given([card(), paused(), isolated(), lane("session_target = 'isolated'")], { commits: COMMITS }), [spawn(), look]],
  [given([card({ agent: 'claude' }), paused(), isolated(), lane("agent_override = 'codex'")], { commits: COMMITS }), [spawn(), look]],
  // The conversation is gone, so the agent starts over.
  [given([card(), lost(), isolated(), says('sent', 'Look')], { commits: COMMITS }), [hold(), spawn(), look]],
  [given([card(), lost(), isolated(), says('sent', '/review')], { commits: COMMITS }), [hold(), spawn(), look]],
  [given([card(), lost(), isolated()], { commits: COMMITS }), [spawn({ continuation: 'Go on' }), look]],
  // The commits are looked for in the task's worktree.
  [given([card({ worktree_path: '/p/.kangentic/worktrees/12' }), paused(), isolated()], { commits: COMMITS }), [spawn()]],
  // The project is removed before a message was heard of.
  [given([card(), paused(), isolated(), says('sent', '/review')], { commits: COMMITS }), [spawn(), ['recap-ends', made(9), true], ['close'], ['outcome', 0, 'confirmed']]],
];

const codex = lane("agent_override = 'codex', handoff_context = 1");
const worked = (values: Record<string, unknown> = {}) => [card({ agent: 'claude', ...values }), paused(), codex];
/** What the other agent did in the task before. */
const before = sessionRow('codex-old', TASK, {
  session_type: 'codex_agent', cwd: '/p', status: 'suspended', started_at: '2026-11-01T00:00:00.000Z', suspended_at: '2026-11-02T00:00:00.000Z', suspended_by: 'system', agent_session_id: 'conversation-3', permission_mode: 'default',
});
/** Another agent goes on with the task. */
const HANDOFFS: Array<[World, Call[]]> = [
  [given(worked()), [spawn(), look]],
  [given(worked(), { history: '/home/dev/log.jsonl', agents: { claude: {}, codex: { tools: 'at once' } } }), [spawn(), look]],
  [given(worked(), { history: '/home/dev/log.jsonl', agents: { claude: {}, codex: { tools: 'late' } } }), [spawn()]],
  [given(worked(), { history: throws('It cannot be read') }), [spawn(), look]],
  [given(worked(), { agents: { codex: {} } }), [spawn()]],
  [given([...worked(), lane('handoff_context = 0')]), [spawn(), look]],
  [given([card({ agent: 'claude' }), codex]), [spawn(), look]],
  // The column never had the setting saved: nothing is handed over, and the other agent goes on with its own.
  [given([card({ agent: 'claude' }), paused(), lane("agent_override = 'codex'"), before]), [spawn(), look]],
  [given([...worked(), says('sent', 'Look at {{title}}')]), [hold(), spawn(), look]],
  [given([...worked(), says('sent', '/review')]), [hold(), spawn(), look, ['outcome', 0, 'failed', { reason: 'It said no.', textReachedAgent: false }], look]],
  [given([...worked(), says('sent', '/review')], { spawns: 'queued' }), [spawn(), look, ['outcome', 0, 'cancelled', { textReachedAgent: false }], look]],
  [given([...worked(), says('sent', 'Look', {}, 'deferred')]), [hold(), spawn(), ['outcome', 0, 'confirmed'], look]],
  [given([...worked(), says('sent', 'Look', { condition: 'It is Friday' })]), [spawn(), look]],
  [given([...worked({ automations_disabled: 1 }), says('sent', 'Look')]), [spawn(), look]],
  [given([...worked({ auto_command: '/fix {{title}}' }), says('sent', 'Look', {}, 'deferred')]), [spawn(), look]],
  [given([...worked(), says('sent', 'Look')]), [spawn({ suppress: true }), look]],
  [given([...worked(), says('sent', 'Look')], { agents: { claude: {}, codex: { typesFreshPrompt: true } } }), [hold(), spawn(), look, ['outcome', 0, 'confirmed'], look]],
  [given([...worked(), says('sent', '/review')], { agents: { claude: {}, codex: { typesFreshPrompt: true } } }), [spawn(), look]],
  [given([...worked(), lane('first_message_enabled = 0'), says('sent', '/review')], { agents: { claude: {}, codex: { typesFreshPrompt: true } } }), [hold(), spawn(), look]],
  [given(worked()), [hold(), spawn(), ['outcome', 0, 'confirmed'], look]],
  [given([...worked(), sessionRow('gone', TASK, { session_type: 'codex_agent', cwd: '/p', status: 'suspended', started_at: '2026-11-01T00:00:00.000Z', suspended_at: '2026-11-02T00:00:00.000Z', suspended_by: 'system', agent_session_id: 'conversation-3', total_cost_usd: 1.5, cli_target: JSON.stringify({ kind: 'wsl', distro: 'Ubuntu' }) }), says('sent', 'Look')]), [hold(), spawn(), look]],
  // The other agent goes on with its own conversation, and is told of the work since on its command line or by typing.
  ...[{}, { typesResumePrompt: true }].flatMap((facts): Array<[World, Call[]]> => [
    [given([...worked(), before], { agents: { claude: {}, codex: facts } }), [spawn(), look]],
    [given([...worked(), before, says('sent', 'Look')], { agents: { claude: {}, codex: facts } }), [hold(), spawn(), look]],
  ]),
  [given([...worked(), says('sent', 'Look')], { spawn: throws('No terminal') }), [hold(), spawn(), look]],
  [given([...worked(), "CREATE TRIGGER keep BEFORE INSERT ON handoffs BEGIN SELECT RAISE(ABORT, 'The handoffs are kept'); END"]), [spawn(), look]],
  [given([...worked(), "CREATE TRIGGER keep BEFORE UPDATE ON handoffs BEGIN SELECT RAISE(ABORT, 'The handoffs are kept'); END"]), [spawn(), look]],
  // What the agent is told of the work so far is typed, with the column's message or before it.
  [given([...worked(), says('sent', 'Look', {}, 'deferred')], { agents: { claude: {}, codex: { typesFreshPrompt: true } } }), [hold(), spawn(), ['outcome', 0, 'confirmed'], look]],
  [given(worked(), { agents: { claude: {}, codex: { typesFreshPrompt: true } } }), [spawn(), look]],
  [given([...worked(), lane('first_message_enabled = 0')], { agents: { claude: {}, codex: { typesFreshPrompt: true } } }), [spawn(), look]],
  [given([...worked(), lane('first_message_enabled = 0'), says('sent', '/review')], { turn: 'exited', agents: { claude: {}, codex: { typesFreshPrompt: true } } }), [spawn(), look]],
  // The project is removed before a message was heard of.
  [given([...worked(), says('sent', '/review')], { spawns: 'queued' }), [spawn(), ['close'], ['outcome', 0, 'cancelled', { textReachedAgent: false }]]],
  [given([...worked(), says('sent', '/review')]), [spawn(), ['close'], ['outcome', 0, 'failed', { textReachedAgent: false }]]],
  ...['history', 'detect', 'spawn'].map((step): [World, Call[]] => [given([...worked(), says('sent', 'Look')], { [step]: after(20) }), [hold(), spawn({ signal: true }), ['abort'], ['tick', 20], look]]),
  [given([...worked(), ...asksFirst], late), [hold(), spawn({ signal: true }), ['abort'], ['tick', 20], look]],
];

const early = (options: Options = {}): Call => ['early', options];
/** The task's worktree is made by now. */
const here = sql("UPDATE tasks SET worktree_path = '/p/.kangentic/worktrees/12'");
const setup = (git: object) => ({ ...boxed, config: { git } });
const EARLY: Array<[World, Call[]]> = [
  [given([card()], boxed), [early({ startPath: 'workflow' }), here, spawn(), look]],
  [given([card()], boxed), [early(), spawn(), look]],
  [given([]), [early()]],
  [given([card(), paused({ suspended_by: 'user' })], boxed), [early(), early({ explicit: true })]],
  [given([card({ session_id: 's' }), sessionRow('s', TASK)], boxed), [early()]],
  [given([card(), lane('auto_spawn = 0')], boxed), [early(), early({ explicit: true })]],
  [given([card(), auto('move', 'move_to_column', { column: 'Tests' })], boxed), [early()]],
  [given([card({ agent: 'codex' }), sessionRow('old', TASK, { session_type: 'codex_agent', status: 'exited' })], { agents: { claude: { inputBox: true }, codex: { inputBox: true } } }), [early()]],
  [given([card(), lane("model_override = 'opus'"), lane("model_override = 'haiku'", PLANNING)], boxed), [early({ settings: PLANNING }), look, here, spawn({ settings: PLANNING }), look]],
  [given([card({ run_mode: 'agent_override' }), lane("model_override = 'opus'"), lane("model_override = 'haiku'", PLANNING)], boxed), [early({ settings: PLANNING }), look, here, spawn({ settings: PLANNING }), look]],
  [given([card()], { ...boxed, detect: throws('It is broken') }), [early()]],
  [given([card()], { ...boxed, detect: after(20) }), [early({ signal: true }), ['abort'], ['tick', 20]]],
  [given([card(), says('sent', 'Look')], boxed), [early(), here, spawn({ to: PLANNING }), look]],
  [given([card(), says('sent', 'Look')], boxed), [hold(), early(), here, spawn(), look]],
  // What the settings and the app's tools say of the start.
  [given([card()], { ...boxed, tools: 'http://127.0.0.1:1/mcp', config: { agent: { cliPaths: { claude: '/opt/claude' } } } }), [early(), here, spawn(), spawn()]],
  [given([card()], { tools: 'http://127.0.0.1:1/mcp', config: { agent: { cliPaths: { claude: '/opt/claude' } } } }), [spawn()]],
  // The setup script of a new worktree.
  [given([], setup({ initScript: ' npm ci ' })), [['mode', '/p'], ['mode', null], ['mode', ''], ['setup-note', '/p', '/w']]],
  [given([], setup({ initScript: ' ' })), [['mode', '/p']]],
  [given([], { ...setup({ initScript: ' npm ci ', holdPromptForInitScript: false }), 'in-flight': { $by: { '/w': true } } }), [['mode', '/p'], ['setup-note', '/p', '/w'], ['setup-note', '/p', '/x'], ['setup-note', '/p', null], ['setup-note', null, '/w']]],
  // The app's tools are switched off, and the agent is told so.
  [given([card()], { tools: 'http://127.0.0.1:1/mcp', config: { mcpServer: { enabled: false } } }), [spawn()]],
];

const start = (options: object = {}, swimlaneId = EXECUTING, projectId = 'p'): Call => ['auto', swimlaneId, options, projectId];
const HOME = '/p/.kangentic/worktrees/12';
const tree = { worktreePath: HOME, branchName: 'fix-it-task-123', worktreeFolder: '12', baseBranch: 'trunk', forkPointSha: 'f00d' };
const AUTOS: Array<[World, Call[]]> = [
  [given([card()], { ensure: tree }), [start({ startPath: 'workflow' }), look]],
  [given([card(), says('sent', 'Look')], { ensure: tree, ...setup({ initScript: 'npm ci' }) }), [start(), look]],
  [given([card(), says('sent', 'Look')], { ensure: tree, ...setup({ initScript: 'npm ci', holdPromptForInitScript: false }), script: after(50), 'in-flight': { $by: { [HOME]: true } } }), [start(), look, ['tick', 50]]],
  [given([card({ worktree_path: HOME })], { ensure: { skipped: true, reason: 'reused' }, lock: { $each: [null, after(20)] } }), [start(), ['tick', 20]]],
  // The agent has started when its task leaves the column, or its start is called off.
  [given([card()], { ensure: tree, ...setup({ initScript: 'npm ci' }), script: after(50) }), [start(), sql(`UPDATE tasks SET swimlane_id = '${PLANNING}'`), ['tick', 50], look]],
  [given([card()], { ensure: tree, ...setup({ initScript: 'npm ci' }), script: after(50) }), [start(), ['abort-resume'], ['tick', 50], look]],
  // It is not for this task any more.
  [given([card()], {}, { projects: [] }), [start()]],
  [given([card()]), [start({}, 'gone'), start({}, PLANNING), start({}, TO_DO)]],
  [given([]), [start()]],
  [given([card()], running), [start()]],
  [given([card(), lane('auto_spawn = 0')], { ensure: tree }), [start(), start({ explicitStart: true })]],
  [given([card()], { ensure: after(20, tree) }), [start(), sql(`UPDATE tasks SET swimlane_id = '${PLANNING}'`), ['tick', 20], look]],
  // A model is picked while the worktree is made.
  [given([card()], { ensure: after(20, tree) }), [start(), sql("UPDATE tasks SET model_override = 'opus'"), ['tick', 20], look]],
  // It is picked while the branch is checked out.
  [given([card({ base_branch: 'release', use_worktree: 0 })], { ensure: { skipped: true, reason: 'disabled' }, switch: after(20) }), [start(), sql("UPDATE tasks SET model_override = 'opus'"), ['tick', 20], look]],
  // It fails.
  [given([card()], { ensure: throws('git is broken') }), [start({ startPath: 'workflow' }), look]],
  [given([card()], { ensure: after(20, tree) }), [start(), ['abort-resume'], ['tick', 20], look]],
  [given([card({ base_branch: 'release', use_worktree: 0 })], { ensure: { skipped: true, reason: 'disabled' }, switch: throws('git is broken') }), [start(), look]],
  [given([card()], { ensure: tree, detect: throws('It is broken') }), [start(), look]],
  [given([card({ agent_override: 'codex' })], { ensure: tree, detect: throws('It is broken') }), [start({ startPath: 'workflow' })]],
  [given([card()], { ensure: tree, spawn: throws('No terminal') }), [start(), look]],
  ...[{}, { agent_override: 'codex' }].map((values): [World, Call[]] => [given([card(values)], { ensure: after(20, tree) }), [start(), sql('ALTER TABLE swimlanes RENAME TO lanes'), ['tick', 20]]]),
];

const message = (text: string, mode: 'immediate' | 'deferred' = 'immediate', isNew = false): Call => ['message', 's', text, mode, isNew];
const LINES = 'Look\nand tell';
const MESSAGES: Array<[World, Call[]]> = [
  [given(works, running), [message('Look'), message('Look', 'deferred', true)]],
  // A message of more than one line is pasted: once the turn is over, or into it.
  ...[{}, { 'queues-mid-turn': true }].map((queues): [World, Call[]] => [given(works, { ...running, ...queues }), [message(LINES), message(LINES, 'deferred'), message(LINES, 'immediate', true)]]),
  [given(works, { ...running, paste: throws('It is busy') }), [message(LINES)]],
  [given(works, { ...running, turn: after(20) }), [message(LINES), ['supersede'], ['tick', 20]]],
  [given(works), [message(LINES)]],
];

const ended = (reply: string | null = null, holdMoves: string | null = null, only: string[] | null = null): Call => ['turn-ends', reply, holdMoves, only];
const atEnd = (id: string, position: number, values: Record<string, unknown> = {}) => tells(id, { trigger: 'turn_end', position, ...values });
const asks = { agents: { claude: { answers: true } }, config: { automation: { agent: 'claude' } } };
const toTests = auto('move', 'move_to_column', { column: 'Tests', message: 'Go on' }, { trigger: 'turn_end', position: 9 });
const TURN_ENDS: Array<[World, Call[]]> = [
  [given([...works, atEnd('one', 0), atEnd('two', 1), toTests], running), [ended('All good'), look]],
  [given([...works, atEnd('one', 0), atEnd('two', 1), toTests], running), [ended(null, 'Work goes on.', ['two', 'move']), look]],
  [given([...works, auto('row', 'send_message', { message: 'You said {{agentReply}}', mode: 'deferred' }, { trigger: 'turn_end' })], running), [ended('All good'), look]],
  [given([...works, atEnd('one', 0, { condition: 'It is {{title}}' }), atEnd('two', 1, { condition: 'It is Friday' }), toTests], { ...running, ...asks, answer: 'C1: yes - it is\nC2: no - it is not' }), [ended('All good'), look]],
  [given([...works, atEnd('one', 0, { condition: 'It is Friday' }), atEnd('two', 1)], { ...running, config: { automation: { agent: null } } }), [ended('All good'), look]],
  [given([...works, toTests], { ...running, move: throws('The task left Executing before it could be moved.') }), [ended(), look]],
];

const linux = (list: Array<[World, Call[]]>) => ({ ...scenarios(app, list), platform: 'linux' as const, files: { '/p/.git/HEAD': '' } });
export default {
  'automations-again': linux(RERUNS),
  'agent-starts': linux(STARTS),
  'starts-with-held': linux(HELD),
  'starts-typed': linux(TYPED),
  'starts-with-recap': linux(RECAPS),
  'agent-handoffs': linux(HANDOFFS),
  'early-agents': linux(EARLY),
  'auto-starts': linux(AUTOS),
  'agent-messages': linux(MESSAGES),
  'turn-end-rows': linux(TURN_ENDS),
};
