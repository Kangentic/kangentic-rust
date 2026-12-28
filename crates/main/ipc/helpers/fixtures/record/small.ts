// The small helpers: each answers one question, or tells one part of the app one thing.
import { endDesignAgentsOfProject } from '../../../../../../src/main/artifacts/design-agent';
import { __resetAutomationFailureCooldownsForTest } from '../../../../../../src/main/automations/automation-run-outcome';
import { markRecapSession, recapKindOf, resetRecapSessionsForTests } from '../../../../../../src/main/automations/turn-end/recap-turns';
import { destroyLanesForTask } from '../../../../../../src/main/browser/browser-lane-manager';
import { forgetDesignBrowser } from '../../../../../../src/main/browser/design-browser';
import { forgetAgentControl } from '../../../../../../src/main/browser/passkey-guard';
import { gitFetchScheduler } from '../../../../../../src/main/git/git-fetch-scheduler';
import { readWorktreeWork } from '../../../../../../src/main/git/worktree-head';
import { forgetCommandTerminalRestore } from '../../../../../../src/main/ipc/handlers/command-terminal-restore';
import { pauseTaskSession } from '../../../../../../src/main/ipc/handlers/session-pause';
import { restartSessionForSettingsChange } from '../../../../../../src/main/ipc/handlers/session-reconcile';
import { automationAgentDeps } from '../../../../../../src/main/ipc/helpers/automation-agent-deps';
import { reportAutomationFailures } from '../../../../../../src/main/ipc/helpers/automation-failures';
import { backgroundCallSink } from '../../../../../../src/main/ipc/helpers/background-call-sink';
import { resolveProjectDefaultBaseBranch } from '../../../../../../src/main/ipc/helpers/default-base-branch';
import { isDefectOrEnvironmentFailure } from '../../../../../../src/main/ipc/helpers/handler-step-report';
import { suspendProjectForHiding, takeHiddenProjectOutOfApp } from '../../../../../../src/main/ipc/helpers/hide-project';
import { idlePauseLiftReporter, isLiftableIdlePause } from '../../../../../../src/main/ipc/helpers/idle-pause-lift';
import { restartIdleKeepingRecap } from '../../../../../../src/main/ipc/helpers/idle-restart-keeps-recap';
import { McpConnectionWatch } from '../../../../../../src/main/ipc/helpers/mcp-connection-watch';
import { translatePasteSubmitError } from '../../../../../../src/main/ipc/helpers/paste-error-message';
import * as expired from '../../../../../../src/main/ipc/helpers/pending-conversation-expired';
import { resolvePickerStartFolder } from '../../../../../../src/main/ipc/helpers/picker-start-folder';
import { notifyProjectListChanged } from '../../../../../../src/main/ipc/helpers/project-list-changed';
import { getProjectRepos, resolveProjectContext } from '../../../../../../src/main/ipc/helpers/project-repos';
import { ensureLocalIgnores, KANGENTIC_FOLDER_GITIGNORE, removeLocalIgnores } from '../../../../../../src/main/ipc/helpers/project-setup';
import { isLeftInWorktree, reapVerdictOf } from '../../../../../../src/main/ipc/helpers/reap-verdict';
import { recoveryReporter, reportRecoveryPassFailure, type RecoveryPass } from '../../../../../../src/main/ipc/helpers/recovery-report';
import { pathForAgent, sessionCaptureDir } from '../../../../../../src/main/ipc/helpers/session-captures';
import { removeSessionFolders } from '../../../../../../src/main/ipc/helpers/session-folders';
import { readTaskRunningWork } from '../../../../../../src/main/ipc/helpers/task-running-work';
import { closeTaskWindows } from '../../../../../../src/main/ipc/helpers/task-windows';
import * as announce from '../../../../../../src/main/ipc/helpers/task-write-announce';
import { wrapWorktreeSetupError } from '../../../../../../src/main/ipc/helpers/worktree-setup-error';
import { popOutWindowManager } from '../../../../../../src/main/pop-out/pop-out-window-manager';
import { prRefreshScheduler } from '../../../../../../src/main/pr/pr-refresh-scheduler';
import { retrievalService } from '../../../../../../src/main/retrieval/retrieval-service';
import { isShuttingDown } from '../../../../../../src/main/shutdown-state';
import { endWorkflowAgentsOfProject } from '../../../../../../src/main/workflows/workflow-agent';
import { pauseWorkflowsOfProject } from '../../../../../../src/main/workflows/workflow-hidden-project';
import { workflowOfTask } from '../../../../../../src/main/workflows/workflow-home';
import { isUnderWorkflowRecovery } from '../../../../../../src/main/workflows/workflow-recovery-state';
import type { ConversationExpiredNotice, McpConnectionCheck, Project, Session, SessionRecord, Task } from '../../../../../../src/shared/types';
import { scenarios, sorted, type Call, type Log } from '../../../../automations/fixtures/record/steps';
import { task as bareTaskRow } from '../../../../db/repositories/fixtures/record/harness';
import { record, task } from '../../../../transition-engine/engine/fixtures/recordings/rows';
import { contextOf, Fake, openDatabases, replace, reportsTo, type World } from './world';

const project = (changes: Partial<Project> = {}): Project => ({
  id: 'p', name: 'Project', path: '/p', github_url: null, default_agent: 'claude', default_model: null, default_effort: null, group_id: null, position: 0, last_opened: 't', created_at: 't', ...changes,
});
export const session = (sessionId: string, changes: Partial<Session> = {}): Session => ({
  id: sessionId, taskId: `task-of-${sessionId}`, projectId: 'p', pid: 1, status: 'running', shell: 'bash', cwd: '/p', startedAt: 't', exitCode: null, resuming: false, agentSessionId: null, accountId: null, ...changes,
});

const neighbors = (): Record<string, unknown> => ({
  endDesignAgentsOfProject, destroyLanesForTask, forgetDesignBrowser, forgetAgentControl, readWorktreeWork, forgetCommandTerminalRestore, pauseTaskSession,
  restartSessionForSettingsChange, isShuttingDown, endWorkflowAgentsOfProject, pauseWorkflowsOfProject, workflowOfTask, isUnderWorkflowRecovery,
  isDefectOrEnvironmentFailure,
});

function app(world: World, log: Log) {
  const fake = new Fake(world, log);
  openDatabases(world);
  __resetAutomationFailureCooldownsForTest();
  resetRecapSessionsForTests();
  expired.__resetPendingConversationExpiredForTest();
  const context = contextOf(fake, {
    endCommandTerminal: (sessionId: string) => { fake.ask('end-command-terminal', sessionId); },
    endShellPane: (sessionId: string) => fake.later('end-shell-pane', sessionId),
  }, {
    boardConfigManager: { detach: () => { fake.ask('detach-board-config'); }, getDefaultBaseBranchForPath: (path: string) => fake.ask('board-branch', path) },
    configManager: { getEffectiveConfig: (path: string) => { fake.ask('effective-config', path); return { git: { defaultBaseBranch: fake.quiet('config-branch') } }; }, load: () => fake.ask('global-config') },
    recoveredProjects: { delete: (projectId: string) => { fake.ask('forget-opened', projectId); } },
    // The port has one call for both sets.
    snapshottedProjects: { delete: () => {} },
    boardEvents: { emitBoardChanged: (event: object) => { fake.ask('board-changed', event); } },
  });
  Object.assign(idlePauseLiftReporter, { report: reportsTo(log, 'idle_pause_lift') });
  Object.assign(recoveryReporter, { report: reportsTo(log, 'project_recovery') });
  Object.assign(popOutWindowManager, {
    closeForTask: ({ projectId, taskId }: { projectId: string; taskId: string }) => fake.ask('close-pop-outs', projectId, taskId) ?? 0,
    listOpenKeys: () => fake.quiet('pop-outs') ?? [],
  });
  Object.assign(prRefreshScheduler, { stop: (projectId: string) => { fake.ask('stop-pull-requests', projectId); } });
  Object.assign(gitFetchScheduler, { stop: (projectId: string) => { fake.ask('stop-fetches', projectId); } });
  Object.assign(retrievalService, { stop: (projectId: string) => { fake.ask('stop-retrieval', projectId); }, reconcileEmbedWorker: () => { fake.ask('reconcile-embed-worker', context.currentProjectId); } });
  const restore = replace({
    endDesignAgentsOfProject: (_context: unknown, projectId: string) => fake.later('end-design-agents', projectId),
    destroyLanesForTask: (taskId: string) => fake.ask('destroy-lanes', taskId) ?? 0,
    forgetDesignBrowser: (taskId: string) => fake.ask('forget-design-browser', taskId) ?? 0,
    forgetAgentControl: (projectId: string | null, taskId: string) => { fake.ask('forget-agent-control', projectId, taskId); },
    readWorktreeWork: (path: string, base: string) => fake.later('worktree-work', path, base),
    forgetCommandTerminalRestore: (_context: unknown, projectId: string) => { fake.ask('forget-terminal-restore', projectId); },
    pauseTaskSession: (_context: unknown, taskId: string, options: { projectId: string; suspendedBy: string }) => fake.later('pause-task', taskId, options.projectId, options.suspendedBy),
    restartSessionForSettingsChange: async (_context: unknown, projectId: string, path: string, taskId: string, options: { phase: string }) => {
      const answer = await fake.later('restart', projectId, path, taskId, options.phase) as { session?: string; mark?: string } & object;
      if (answer.session) projectDbs(projectId).prepare('UPDATE tasks SET session_id = ? WHERE id = ?').run(answer.session, taskId);
      if (answer.mark) markRecapSession(answer.mark, 'expired');
      return 'reason' in answer ? { ok: false, reason: answer.reason } : { ok: true };
    },
    isShuttingDown: () => fake.quiet('shutting-down') ?? false,
    endWorkflowAgentsOfProject: (_context: unknown, projectId: string) => fake.later('end-workflow-agents', projectId),
    pauseWorkflowsOfProject: (_context: unknown, projectId: string) => fake.later('pause-workflows', projectId),
    workflowOfTask: (asked: Task, projectId: string) => { const state = fake.ask('workflow-state', asked.id, projectId); return state ? { state } : null; },
    isUnderWorkflowRecovery: (taskId: string) => fake.ask('under-recovery', taskId) ?? false,
    isDefectOrEnvironmentFailure: () => fake.quiet('is-defect') ?? true,
  }, neighbors);
  const watch = new McpConnectionWatch({
    sessions: {
      on: () => undefined, off: () => undefined,
      getSessionAgentName: (sessionId) => fake.quiet('agent-name', sessionId) as string | undefined,
      getSessionCliTarget: (sessionId) => (fake.quiet('cli-target', sessionId) ?? null) as never,
      getSession: (sessionId) => (fake.quiet('sessions') as Session[] | undefined)?.find((one) => one.id === sessionId),
    },
    isEnabled: () => (fake.quiet('mcp-enabled') ?? true) as boolean,
    check: (projectId, distros) => fake.later('check-connection', projectId, distros) as Promise<McpConnectionCheck>,
    notify: (error) => { fake.ask('notify-connection', error); },
  });
  const sender = (page: { id: number; gone?: boolean } | null) => page && { sender: { id: page.id, isDestroyed: () => page.gone ?? false } as never };
  return {
    end: restore,
    context: (projectId?: string | null) => resolveProjectContext(context, projectId),
    // Its columns say which database it is.
    repos: (projectId?: string | null) => getProjectRepos(context, projectId).swimlanes.list().length,
    call: (projectId: string) => {
      backgroundCallSink(context)(projectId, { id: 'call', job: 'task_title', taskId: null, swimlaneId: null, agent: 'claude', requestedModel: null, effort: null, usage: null, durationMs: 5, outcome: 'succeeded', detail: null, startedAt: 't' });
      
    },
    calls: () => projectDbs('p').prepare('SELECT id, agent, duration_ms FROM background_calls').all(),
    'agent-config': (path: string | null) => { automationAgentDeps(context, path).loadConfig(); },
    'base-branch': (path: string) => resolveProjectDefaultBaseBranch(context, path),
    failures: (failures: object[], projectId: string | null, trigger: 'enter' | 'exit' | 'turn_end') => reportAutomationFailures(context, { failures } as never, { id: 't', title: 'Task' }, projectId, trigger),
    'list-changed': () => notifyProjectListChanged(context),
    recovery: (pass: RecoveryPass, message: string) => reportRecoveryPassFailure(pass, new Error(message)),
    hide: (projectId: string, tasks: string[] | null) => suspendProjectForHiding(context, project({ id: projectId }), () => {
      if (!tasks) throw new Error('The board cannot be read');
      return tasks.map((taskId) => ({ id: taskId }));
    }),
    'take-out': (projectId: string) => { takeHiddenProjectOutOfApp(context, project({ id: projectId })); return [context.currentProjectId, context.currentProjectPath]; },
    'close-windows': (projectId: string | null, taskId: string) => closeTaskWindows(projectId, taskId),
    queue: (notice: ConversationExpiredNotice) => expired.queueConversationExpired(notice),
    take: (projectId: string) => expired.takeConversationExpired(projectId),
    'keep-live': (notices: ConversationExpiredNotice[], projectId: string) => expired.keepNoticesForLiveTasks(notices, () => getProjectRepos(context, projectId).tasks),
    liftable: (asked: Task, last: SessionRecord | null) => isLiftableIdlePause(asked, 'p', last),
    recap: (sessionId: string, kind: 'expired' | 'return') => markRecapSession(sessionId, kind),
    'recap-kind': (sessionId: string) => recapKindOf(sessionId),
    'restart-idle': async (projectId: string, taskId: string, from: string | null) => {
      const answer = await restartIdleKeepingRecap(context, projectId, '/p', taskId, from, 'restarting' as never);
      return answer.ok ? 'restarted' : answer.reason;
    },
    'first-output': (sessionId: string) => (watch as unknown as { onFirstOutput: (sessionId: string) => void }).onFirstOutput(sessionId),
    'task-write': (page: { id: number; gone?: boolean } | null, projectId: string | null, change: announce.TaskBoardChange | null) => announce.announceTaskWrite(context, sender(page), projectId, change),
  };
}
/** The app gives every task a number of its own. */
let nextDisplayId = 1;
const taskRow: typeof bareTaskRow = (taskId, values = {}) => bareTaskRow(taskId, { display_id: nextDisplayId++, ...values });

const projectDbs = (projectId: string) => (getProjectRepos({ currentProjectId: null } as never, projectId).tasks as unknown as { db: { prepare: (sql: string) => { run: (...values: unknown[]) => void; all: () => unknown } } }).db;

const notice = (projectId: string, taskId: string, title = 'Title'): ConversationExpiredNotice => ({ projectId, taskId, taskTitle: title, lastActiveAt: null });
const failure = (runId: string, type: string) => ({ runId, automationId: `${runId}-row`, name: 'Row', type, columnName: 'Review', status: 'failed', detail: 'Why' });

const PROJECTS: Array<[World, Call[]]> = [
  [{ open: { id: 'p', path: '/open' }, projects: [{ id: 'p', path: '/stored' }, { id: 'q', path: '/q' }], sql: { p: [], q: ["DELETE FROM swimlanes WHERE role IS NULL"] } },
    [['context'], ['context', null], ['context', 'p'], ['context', 'q'], ['context', 'gone'], ['context', 'broken'], ['context', ''], ['repos'], ['repos', 'q'], ['repos', ''], ['repos', 'nowhere']]],
  [{}, [['context'], ['context', 'p'], ['repos']]],
  [{ open: { id: '', path: null } }, [['context'], ['repos', null]]],
  [{ projects: [{ id: 'p', path: '/p' }], sql: { p: [], q: [] } }, [['call', 'q'], ['call', 'broken'], ['calls'], ['call', 'p'], ['calls'], ['list-changed']]],
  [{ windowGone: true }, [['list-changed']]],
  [{ answers: { 'board-branch': 'develop' } }, [['base-branch', '/p'], ['agent-config', '/p'], ['agent-config', null], ['agent-config', '']]],
  [{ answers: { 'board-branch': '', 'config-branch': 'trunk' } }, [['base-branch', '/p']]],
  [{ answers: { 'config-branch': '' } }, [['base-branch', '/p']]],
  [{}, (['resource_cleanup', 'session_recovery', 'session_reconcile', 'host_connected', 'cold_open', 'deferred_board_config', 'pty_host_loss', 'activate_project', 'remote_projects', 'issue_titles', 'attachment_heal'] as RecoveryPass[]).map((pass) => ['recovery', pass, 'Why'])],
];

const FAILURES: Array<[World, Call[]]> = [
  [{ open: { id: 'open', path: '/open' } }, [
    ['failures', [], 'p', 'enter'],
    ['failures', [failure('a', 'send_message'), failure('b', 'run_script')], 'p', 'exit'],
    ['failures', [failure('c', 'send_message')], 'p', 'enter'],
    ['failures', [failure('d', 'agent_check'), failure('e', 'no_such_type')], null, 'exit'],
  ]],
  [{}, [['failures', [failure('a', 'webhook')], null, 'turn_end']]],
  [{ windowGone: true }, [['failures', [failure('a', 'webhook')], 'p', 'enter']]],
];

const key = (projectId: string, taskId: string, surface = 'changes') => `${surface}:${projectId}:${taskId}`;
const HIDDEN: Array<[World, Call[]]> = [
  [{
    answers: {
      sessions: [
        session('a'), session('b', { status: 'queued', taskId: 'on-board' }), session('c', { projectId: 'other' }), session('d', { transient: true }),
        session('e', { transient: true, shellFor: { kind: 'task', taskId: 't' } as never }), session('f', { transient: true, designAgentFor: 't' }), session('g', { transient: true, workflowId: 'w' }),
      ],
      'pause-task': { $by: { 'on-board': { $throws: 'Its host is gone' }, 'task-of-a': { $after: 50 } } },
    },
  }, [['hide', 'p', ['on-board', 'x']], ['tick', 50]]],
  [{ answers: { sessions: [session('a')] } }, [['hide', 'p', null]]],
  [{ answers: { sessions: [session('e', { transient: true, shellFor: { kind: 'task', taskId: 't' } as never })], 'end-shell-pane': { $throws: 'It stays' } } }, [['hide', 'p', []]]],
  [{ answers: { 'end-design-agents': { $throws: 'It stays too' } } }, [['hide', 'p', []]]],
  [{ open: { id: 'p', path: '/p' }, answers: { 'pop-outs': [key('p', 'a'), key('p', 'b'), key('p', 'a', 'browser'), key('other', 'c'), 'stats', 'x:y'] } },
    [['queue', notice('p', 'a')], ['take-out', 'other'], ['take-out', 'p'], ['take', 'p']]],
  [{ answers: { 'close-pop-outs': 2, 'destroy-lanes': 1, 'forget-design-browser': 1 } }, [['close-windows', 'p', 'task-1234567890'], ['close-windows', null, 't'], ['close-windows', '', 't']]],
  [{ answers: { 'close-pop-outs': { $throws: 'The window is gone' } } }, [['close-windows', 'p', 't']]],
];

const NOTICES: Array<[World, Call[]]> = [
  [{ sql: { p: [taskRow('a'), taskRow('b', { archived_at: 't' })] } }, [
    ['take', 'p'],
    ['queue', notice('p', 'a')], ['queue', notice('p', 'b')], ['queue', notice('q', 'c')], ['queue', notice('p', 'a', 'Renamed')],
    ['take', 'p'], ['take', 'p'], ['take', 'q'],
    ['keep-live', [notice('p', 'a'), notice('p', 'b'), notice('p', 'gone')], 'p'],
    ['keep-live', [notice('p', 'a'), notice('p', 'b')], 'nowhere'],
    ['keep-live', [], ''],
  ]],
];

const paused = record({ suspended_by: 'auto' });
const LIFTS: Array<[World, Call[]]> = [
  [{}, [
    ['liftable', task(), null], ['liftable', task(), record()], ['liftable', task(), record({ suspended_by: 'user' })], ['liftable', task(), record({ status: 'exited', suspended_by: 'auto' })],
    ['liftable', task(), record({ suspended_by: 'auto', launch_failed_at: 't' })], ['liftable', task(), record({ suspended_by: 'auto', launch_failed_at: '' })], ['liftable', task(), paused],
  ]],
  ...['paused', 'running', { $throws: 'The workflow cannot be read' }].map((state): [World, Call[]] => [{ answers: { 'workflow-state': state } }, [['liftable', task(), paused]]]),
  [{ answers: { 'under-recovery': true } }, [['liftable', task(), paused]]],
];

const RESTARTS: Array<[World, Call[]]> = [
  [{ sql: { p: [taskRow('t', { session_id: null })] }, answers: { restart: { $each: [{}, {}, { session: 'new' }, { reason: 'It is busy' }, { $throws: 'It broke' }] } } }, [
    ['restart-idle', 'p', 't', null], ['restart-idle', 'p', 't', 'old'],
    ['recap', 'old', 'return'], ['restart-idle', 'p', 't', 'old'], ['recap-kind', 'old'], ['recap-kind', 'new'],
    ['recap', 'new', 'expired'], ['restart-idle', 'p', 't', 'new'], ['recap-kind', 'new'],
    ['restart-idle', 'p', 't', 'new'], ['recap-kind', 'new'],
  ]],
  [{ answers: { restart: { $each: [{}, { mark: 'x' }] } } }, [['recap', 'old', 'return'], ['restart-idle', 'nowhere', 't', 'old'], ['recap-kind', 'old']]],
];

const target = (distro: string) => ({ kind: 'wsl', distro });
const connected = { connected: true };
const refused = { connected: false, error: 'fetch failed' };
const CONNECTIONS: Array<[World, Call[]]> = [
  [{ answers: {
    sessions: ['a', 'b', 'c', 'd', 'plain', 'host', 'empty'].map((name) => session(name, { projectId: `project-${name}` })),
    'agent-name': { $by: { a: 'claude', b: 'codex', c: 'claude', d: 'claude', plain: '', host: 'claude', empty: 'claude', gone: 'claude' } },
    'cli-target': { $by: { c: target('Ubuntu'), d: target('ubuntu'), host: { kind: 'ssh', hostId: 'h', home: '/home/dev', shellName: 'bash', localHome: '', roots: [] }, empty: target('') } },
    'check-connection': { $after: 10, $value: connected },
  } }, [['first-output', 'plain'], ['first-output', 'gone'], ['first-output', 'none'], ['first-output', 'host'], ['first-output', 'a'], ['first-output', 'b'], ['first-output', 'c'], ['first-output', 'd'], ['tick', 10], ['first-output', 'b'], ['first-output', 'empty'], ['first-output', 'd']]],
  [{ answers: {
    sessions: ['a', 'b', 'c'].map((name) => session(name)), 'agent-name': 'claude', 'cli-target': { $by: { b: target('Ubuntu') } },
    'check-connection': { $after: 10, $value: refused },
  } }, [['first-output', 'a'], ['first-output', 'b'], ['tick', 10], ['first-output', 'a'], ['first-output', 'c']]],
  [{ answers: { sessions: [session('a')], 'agent-name': 'claude', 'check-connection': { $each: [{ $throws: 'It broke' }, refused, connected] } } }, [['first-output', 'a'], ['first-output', 'a'], ['first-output', 'a']]],
  [{ answers: { sessions: [session('a')], 'agent-name': 'claude', 'check-connection': { $throws: 'The user stopped it' }, 'is-defect': false } }, [['first-output', 'a']]],
  [{ answers: { sessions: [session('a')], 'agent-name': 'claude', 'mcp-enabled': false } }, [['first-output', 'a']]],
];

const created = { change: 'task-created', ids: ['t'] };
const OTHER = { id: 2 };
const WRITES: Array<[World, Call[]]> = [
  [{}, [['task-write', OTHER, 'p', created], ['task-write', { id: 1 }, 'p', created], ['task-write', { id: 1, gone: true }, 'p', null], ['task-write', null, 'p', created], ['task-write', OTHER, null, created], ['task-write', OTHER, '', created]]],
  [{ answers: { 'board-changed': { $throws: 'A listener broke' }, send: { $throws: 'The page is gone' } } }, [['task-write', OTHER, 'p', created]]],
  [{ answers: { 'shutting-down': true } }, [['task-write', OTHER, 'p', created]]],
  [{ windowGone: true }, [['task-write', OTHER, 'p', created]]],
];

const UUID = 'ABCDEF01-2345-6789-abcd-ef0123456789';
const captures = {
  inputs: [['/p', UUID], ['C:\\p', UUID], ['/p', '../../etc'], ['/p', ''], ['/p', `${UUID}\n`]],
  call: sessionCaptureDir,
};
const agentPaths = {
  inputs: [['/p/work', '/p/work/.kangentic/a.png'], ['/p/work', '/p/a.png'], ['/p', '/p'], ['C:\\p', 'D:\\a.png'], ['C:\\p', 'C:\\p\\x\\a.png'], ['C:\\p', 'c:\\q\\a.png'], ['\\\\server\\share', 'C:\\a']],
  call: pathForAgent,
};
const starts = {
  inputs: [undefined, '', '~', '~/code', '~\\code', '~code', '/there', '/gone', '~/gone'].map((requested) => [requested, '/home/dev', ['/there', '/home/dev/code', '\\home\\dev\\code', '~code']] as const),
  call: (requested: string | undefined, home: string, there: readonly string[]) => resolvePickerStartFolder(requested, home, (path) => there.includes(path)),
};

const reaped = (['stopped', 'failed', 'kept'] as const).flatMap((outcome) => (['worktree', 'project'] as const).map((place) => ({ taskId: `${outcome}-${place}`, outcome, place })));
const code = (name: string, message: string, heldReason?: string) => [{ code: name, message, heldReason }];

const MARKER = '# kangentic: local project files (added once; delete a line to track that file)';
const setupFiles: Array<Record<string, string>> = [
  { '/p/.git/config': '', '/p/.git/info/exclude': '# git\nmine\n' },
  { '/p/.git/config': '' },
  { '/p/.git/config': '', '/p/.git/info/exclude': `mine\n${MARKER}\n.kangentic/\n`, '/p/.kangentic/.gitignore': KANGENTIC_FOLDER_GITIGNORE },
  { '/p/.git/config': '', '/p/.git/info/exclude': `mine\r\n${MARKER}\r\n.kangentic/\r\n.claude/settings.local.json\r\nkangentic.local.json\r\nlater\r\n`, '/p/.kangentic/.gitignore': 'changed' },
  { '/p/README.md': '' },
];

const live = session('live');
const WORK: Array<[Task, unknown, string[], boolean]> = [
  [task(), null, [], true],
  [task({ worktree_path: '' }), null, [], false],
  [task({ worktree_path: '/w', resolved_base_branch: 'develop' }), { branch: 'b', commitsNotOnBase: 2, uncommittedFiles: 1 }, ['/w/a'], false],
  [task({ worktree_path: '/w', resolved_base_branch: '' }), { branch: null, commitsNotOnBase: null, uncommittedFiles: 0 }, ['/w/a'], true],
  [task({ worktree_path: '/w' }), null, ['/w/a'], false],
  [task({ worktree_path: '/w', branch_name: 'b' }), null, [], false],
  [task({ worktree_path: '/w', branch_name: '' }), null, [], false],
];

export default {
  projects: scenarios(app, PROJECTS),
  'automation-failures': scenarios(app, FAILURES),
  'hidden-projects': scenarios(app, HIDDEN),
  'expired-notices': scenarios(app, NOTICES),
  'idle-pause-lifts': scenarios(app, LIFTS),
  'idle-restarts': scenarios(app, RESTARTS),
  'connection-watch': scenarios(app, CONNECTIONS),
  'task-writes': scenarios(app, WRITES),
  'capture-folder-windows': { ...captures, platform: 'win32' },
  'capture-folder-linux': { ...captures, platform: 'linux' },
  'path-for-agent-windows': { ...agentPaths, platform: 'win32', inputs: agentPaths.inputs.slice(3) },
  'path-for-agent-linux': { ...agentPaths, platform: 'linux', inputs: agentPaths.inputs.slice(0, 3) },
  'picker-start-windows': { ...starts, platform: 'win32' },
  'picker-start-linux': { ...starts, platform: 'linux' },
  'left-in-worktree': { call: isLeftInWorktree, inputs: reaped.map((entry) => [entry]) },
  'reap-verdict': { call: (entries: typeof reaped) => [...reapVerdictOf(entries).tasksLeftRunningInWorktree], inputs: [[[]], [reaped], [reaped.slice(0, 2)], [[reaped[2], reaped[2]]]] },
  'paste-errors': {
    call: translatePasteSubmitError,
    inputs: [
      code('timeout', 'x'), code('no-submission-evidence', 'The agent is not in bracketed-paste mode'), code('no-submission-evidence', 'x'),
      code('aborted', 'x'), code('held', 'x', 'The session exited'), code('held', 'x', 'session exited'), code('aborted', 'x', 'other'),
    ] as never[],
  },
  'worktree-setup-errors': { call: (message: string) => wrapWorktreeSetupError(new Error(message)).message, inputs: [['no space left'], ['']] },
  'local-ignores': {
    call: async (_files: object, steps: string[]) => { for (const step of steps) if (step === 'ensure') await ensureLocalIgnores('/p'); else removeLocalIgnores('/p'); },
    inputs: setupFiles.flatMap((files) => [['ensure'], ['ensure', 'ensure'], ['remove'], ['ensure', 'remove']].map((steps) => [files, steps] as [Record<string, string>, string[]])),
    files: (files: Record<string, string>) => files,
  },
  'session-folders': {
    call: (sessions: Session[], ids: string[]) => removeSessionFolders({ projectPath: '/p', sessionIds: ids, sessionManager: { listSessions: () => sessions } }),
    inputs: [[[], []], [[live, session('queued', { status: 'queued' }), session('over', { status: 'exited' })], ['live', 'queued', 'over', 'unknown', 'gone']]] as Array<[Session[], string[]]>,
    files: Object.fromEntries(['live', 'queued', 'over', 'unknown', 'kept'].map((name) => [`/p/.kangentic/sessions/${name}/events.jsonl`, name])),
  },
  'running-work': {
    call: async (asked: Task, work: unknown, _files: string[], isLive: boolean) => {
      const asks: unknown[] = [];
      const restore = replace({ readWorktreeWork: async (path: string, base: string) => { asks.push([path, base]); return work; } }, () => ({ readWorktreeWork }));
      const answer = await readTaskRunningWork(asked, { hasLiveOrStartingSession: () => isLive, defaultBaseBranchOf: () => 'main' });
      restore();
      return sorted([answer, asks]);
    },
    inputs: WORK,
    files: (_asked: Task, _work: unknown, files: string[]) => Object.fromEntries(files.map((file) => [file, ''])),
  },
  'announced-writes': { call: () => [...announce.ANNOUNCED_TASK_WRITE_CHANNELS], inputs: [[]] },
};
