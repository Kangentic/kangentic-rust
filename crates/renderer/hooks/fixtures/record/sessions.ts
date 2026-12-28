/** What waits for a session or a drag. The steps are the cases of the originals' tests, and the orders they leave out. */
import { computer, play, type Step } from './page';
import * as coalescer from '../../../../../src/renderer/lib/session-update-coalescer';
import * as autoName from '../../../../../src/renderer/lib/auto-name-scheduler';
import { showConversationExpiredNotices } from '../../../../../src/renderer/lib/conversation-expired-toast';
import { knowledgeGraphOn, knowledgeGraphSupported, knowledgeGraphUnavailableTag, knowledgeGraphUnsupportedLine } from '../../../../../src/renderer/lib/knowledge-graph-support';
import { useBoardStore } from '../../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../../src/renderer/stores/config-store';
import { useProjectStore } from '../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../../src/renderer/stores/toast-store';
import { REPORTED_FAILURE_MARKER } from '../../../../../src/shared/error-reporting/reported-failure-marker';
import * as projectCache from '../../../../../src/renderer/stores/project-cache';
import type { ReloadKey } from '../../../../../src/renderer/lib/session-update-coalescer';
import type { Session, Task } from '../../../../../src/shared/types';

const usage = (inputTokens: number) => ({
  contextWindow: { usedPercentage: 0, usedTokens: inputTokens, cacheTokens: 0, totalInputTokens: 0, totalOutputTokens: 0, contextWindowSize: 0 },
  cost: { totalCostUsd: 0, totalDurationMs: 0 },
  model: { id: 'm', displayName: 'M' },
});

const playUpdates = (steps: Step[]) => play(steps, ({ note, dispatch }) => {
  coalescer.resetCoalescerForHmr();
  useSessionStore.setState({
    batchUpdateUsage: (reports: Map<string, { contextWindow: { usedTokens: number } }>) => note('usage', [...reports].map(([id, data]) => [id, data.contextWindow.usedTokens])),
    batchAddEvents: (events: { sessionId: string; event: { ts: number } }[]) => note('events', events.map(({ sessionId, event }) => [sessionId, event.ts])),
  } as never);
  const stops = new Map<string, () => void>();
  const listen = (name: string, then?: string): void => {
    stops.set(name, coalescer.onBoardDragEnd(() => {
      note('drag ended', name, coalescer.isBoardDragActive());
      if (then) stops.get(then)?.();
    }));
  };
  return {
    usage: (sessionId: string, tokens: number) => coalescer.enqueueUsage(sessionId, usage(tokens) as never),
    event: (sessionId: string, ts: number) => coalescer.enqueueEvent(sessionId, { ts, type: 'tool_start' } as never),
    /** Several updates in one turn of the page. */
    together: (...updates: [string, string, number][]) => {
      for (const [kind, sessionId, value] of updates) {
        if (kind === 'usage') coalescer.enqueueUsage(sessionId, usage(value) as never);
        else coalescer.enqueueEvent(sessionId, { ts: value, type: 'tool_start' } as never);
      }
      note('taken');
    },
    reload: (key: ReloadKey, name: string) => coalescer.enqueueReload(key, () => note('reload', name)),
    /** A reload that asks for another drag and a reload, while the first drag ends. */
    'reload that drags': (key: ReloadKey) => coalescer.enqueueReload(key, () => {
      note('reload', 'drags');
      coalescer.beginBoardDrag();
      coalescer.enqueueReload('board', () => note('reload', 'late'));
    }),
    begin: coalescer.beginBoardDrag,
    end: coalescer.endBoardDrag,
    'begin with usage': (sessionId: string, tokens: number) => {
      coalescer.enqueueUsage(sessionId, usage(tokens) as never);
      coalescer.beginBoardDrag();
      coalescer.endBoardDrag();
      note('over');
    },
    blur: () => dispatch('blur'),
    active: () => note('active', coalescer.isBoardDragActive()),
    listen,
    stop: (name: string) => stops.get(name)?.(),
  };
});

const task = (change: Partial<Task> = {}): Task => ({
  id: 'task-1', display_id: 1, title: 'fix bug', description: 'A real description', issue_links: [], artifacts: [], swimlane_id: 'lane', position: 0, agent: null, session_id: null, worktree_path: null,
  worktree_folder: null, worktree_skip_reason: null, branch_name: null, pr_number: null, pr_url: null, pr_state: null, pr_merge_readiness: null, pr_head_sha: null, pr_head_branch: null, pr_head_repository: null,
  pr_maintainer_can_push: null, pr_head_local_sha: null, head_sha: null, pushed_branch: null, external_id: null, external_source: null, external_url: null, base_branch: null, resolved_base_branch: null,
  use_worktree: null, labels: [], priority: 0, model_override: null, effort_override: null, agent_override: null, permission_mode: null, auto_command: null, profile_id: null, run_mode: 'column', automations_disabled: false,
  workflow_id: null, workflow_project_id: null, route_start_swimlane_id: null, route_last_swimlane_id: null, skipped_swimlane_ids: [], wait_swimlane_ids: [], canvas_x: null, canvas_y: null, plan_approval: null,
  attachment_count: 0, auto_command_state: null, auto_command_text: null, auto_command_error: null, auto_command_at: null, detail_view_state: null, archived_at: null, created_at: '2026-04-30T00:00:00Z',
  updated_at: '2026-04-30T00:00:00Z', ...change,
} as Task);
export const session = (change: Partial<Session> = {}): Session => ({
  id: 'session-1', taskId: 'task-1', projectId: 'project-1', pid: 100, status: 'running', shell: 'bash', cwd: '/repo', startedAt: '2026-04-30T00:00:00Z', exitCode: null, resuming: false, agentSessionId: null, ...change,
});
const detail = (found: Task) => ({ task: found, projectId: 'project-1', projectName: 'One', projectPath: '/repo', defaultAgent: null, swimlanes: [], shortcuts: [], config: { labelColors: {}, defaultBaseBranch: 'main', worktreesEnabled: true, agentExecution: {}, browserEnabled: true } });
const agent = (change: object = {}) => ({
  name: 'claude', displayName: 'Claude Code', found: true, path: '/usr/bin/claude', version: '1.0.0', permissions: [], defaultPermission: 'default', supportsSummarize: true, supportsAnswerFromContext: true,
  answerCapabilities: { streaming: true, search: true, model: true, effort: true, defaultEffort: 'low' }, ...change,
});
const ready = { agent: 'claude', model: 'claude-haiku-5-5', effort: null };

interface World {
  project: string | null;
  tasks: Task[];
  archived: Task[];
  sessions: Session[];
  activity: Record<string, string>;
  agents: object[];
  automation: object | null;
  asked: string[];
}
const world = (change: Partial<World> = {}): World => ({
  project: 'project-1', tasks: [task()], archived: [], sessions: [session()], activity: { 'session-1': 'thinking' }, agents: [agent()], automation: ready, asked: [], ...change,
});
const elsewhere = world({ project: 'project-2', tasks: [task({ id: 'other-task', title: 'Unrelated' })] });

const setProject = (id: string | null) => useProjectStore.setState({ currentProject: (id === null ? null : { id }) as never });
/** Writes each toast down, with the project and the task a click on it opens. */
const noteToasts = (note: (...line: unknown[]) => void): void => {
  let waits: string | null = null;
  useSessionStore.setState({
    setDetailTaskId: (id: string) => note('opens', useProjectStore.getState().currentProject?.id, id),
    setPendingOpenTaskId: (id: string | null) => { waits = id; },
    requestHideCommandBar: () => undefined,
  } as never);
  useProjectStore.setState({ openProject: (id: string) => { note('opens', id, waits); return Promise.resolve('opened'); } } as never);
  useToastStore.setState({
    addToast: (({ onOpen, ...toast }: { onOpen?: () => void }) => {
      note('toast', toast);
      onOpen?.();
      return 'toast';
    }) as never,
  });
};

const playNaming = (start: World, steps: Step[]) => play(steps, ({ note }) => {
  autoName.cancelAutoNameTimersAndClear();
  setProject(start.project);
  useBoardStore.setState({ tasks: start.tasks, archivedTasks: start.archived } as never);
  useSessionStore.setState({ sessions: start.sessions, sessionActivity: start.activity } as never);
  const { config, globalConfig } = useConfigStore.getInitialState();
  useConfigStore.setState({
    config: { ...config, autoNameAskedTaskIds: start.asked },
    globalConfig: { ...globalConfig, automation: start.automation ?? undefined },
    agentList: start.agents,
    updateConfig: (patch: object) => { note('config', patch); return Promise.resolve(); },
  } as never);
  noteToasts(note);
  projectCache.dirtyProjects.clear();
  return {
    schedule: (change: Partial<Session>) => autoName.scheduleAutoNameSuggestion(session(change)),
    project: setProject,
    tasks: (tasks: Task[]) => useBoardStore.setState({ tasks }),
    sessions: (sessions: Session[]) => useSessionStore.setState({ sessions }),
    activity: (state: string) => useSessionStore.setState({ sessionActivity: { 'session-1': state } as never }),
    /** Another change of the store, which says nothing of the session. */
    churn: () => useSessionStore.setState({ sessionFirstOutput: {} } as never),
    look: () => {
      const { tasks, archivedTasks } = useBoardStore.getState();
      note('titles', tasks.map(({ title }) => title), archivedTasks.map(({ title }) => title), 'out of date', [...projectCache.dirtyProjects]);
    },
  };
});

const title = 'Fix OAuth redirect loop';
const [SUMMARIZE, UPDATE, DETAIL] = ['agent.summarize', 'tasks.update', 'monitor.getTaskDetail'];
const named = { ok: true, title };
/** Up to the title the agent gives. */
const toTitle: Step[] = [['schedule', {}], ['wait', 30_000], ['answer', SUMMARIZE, named]];
const saved = task({ title });
const background = task({ description: 'background description' });
const toBackgroundTitle: Step[] = [['schedule', {}], ['wait', 30_000], ['answer', DETAIL, detail(background)], ['answer', SUMMARIZE, named]];
const nothingComes: Step[] = [['schedule', {}], ['wait', 60_000]];

const TAKE = 'tasks.takeConversationExpired';
const notice = (change: object = {}) => ({ projectId: 'project-1', taskId: 'task-1', taskTitle: 'Resume me', lastActiveAt: null, ...change });

export default {
  'session-updates': {
    call: playUpdates,
    inputs: ([
      [['reload', 'board', 'a']],
      [['begin'], ['active'], ['reload', 'board', 'a'], ['end'], ['active'], ['wait', 60_000]],
      [['begin'], ['reload', 'board', 'a'], ['reload', 'backlog', 'b'], ['reload', 'board', 'c'], ['reload', 'config', 'd'], ['reload', 'applyConfig', 'e'], ['end']],
      [['together', ['usage', 's1', 1], ['event', 's1', 10], ['usage', 's2', 2], ['usage', 's1', 3], ['event', 's2', 11], ['event', 's1', 12]], ['usage', 's1', 4], ['event', 's1', 13]],
      [['begin'], ['usage', 's1', 1], ['event', 's1', 10], ['reload', 'board', 'a'], ['end']],
      [['begin'], ['reload', 'board', 'a'], ['usage', 's1', 1], ['event', 's1', 10], ['end']],
      [['begin with usage', 's1', 5]],
      [['begin'], ['reload', 'board', 'a'], ['wait', 29_999], ['wait', 1], ['active'], ['reload', 'board', 'b'], ['end']],
      [['begin'], ['end'], ['begin'], ['reload', 'board', 'a'], ['wait', 30_000]],
      [['begin'], ['wait', 20_000], ['begin'], ['reload', 'board', 'a'], ['wait', 20_000], ['wait', 10_000]],
      [['begin'], ['begin'], ['reload', 'board', 'a'], ['blur'], ['blur'], ['active']],
      [['blur'], ['reload', 'board', 'a'], ['end']],
      [['listen', 'one'], ['listen', 'two'], ['begin'], ['reload', 'board', 'a'], ['end'], ['stop', 'one'], ['begin'], ['blur'], ['begin'], ['wait', 30_000]],
      [['listen', 'one', 'two'], ['listen', 'two'], ['end'], ['end']],
      [['begin'], ['reload that drags', 'config'], ['end'], ['active'], ['end']],
    ] as Step[][]).map((steps) => [steps]),
  },
  'auto-names': {
    call: playNaming,
    inputs: [
      ...[{ transient: true }, { status: 'queued' }, { status: 'suspended' }, { status: 'exited' }, { taskId: '' }, { taskId: 'gone' }].map((change) => [world(), [['schedule', change], ['wait', 60_000]]]),
      ...[
        { asked: ['task-1'] }, { tasks: [] }, { tasks: [task({ title: 'A real title' })] }, { tasks: [task({ description: ' \n ' })] }, { agents: [agent({ supportsSummarize: false })] }, { agents: [agent({ found: false })] },
        { agents: [] }, { automation: null }, { automation: { ...ready, model: null } }, { automation: { ...ready, agent: null } },
      ].map((change) => [world(change), nothingComes]),
      [world(), [['schedule', {}], ['schedule', {}], ['wait', 29_999], ['wait', 1], ['schedule', {}], ['wait', 60_000]]],
      [world({ asked: ['task-0'] }), [['schedule', {}], ['wait', 30_000]]],
      [world(), [['schedule', {}], ['tasks', [task({ title: 'Named by the user' })]], ['wait', 30_000], ['schedule', {}], ['wait', 60_000]]],
      [world(), [['schedule', {}], ['sessions', [session({ status: 'exited' })]], ['wait', 30_000]]],
      [world(), [['schedule', {}], ['wait', 30_000], ['fail', SUMMARIZE, 'boom'], ['activity', 'idle']]],
      [world(), [['schedule', {}], ['wait', 30_000], ['answer', SUMMARIZE, { ok: false, reason: 'not signed in' }], ['activity', 'idle']]],
      [world(), [['schedule', {}], ['wait', 30_000], ['answer', SUMMARIZE, { ok: true, title: '' }], ['activity', 'idle']]],
      ...['idle', 'permission'].map((state) => [world({ activity: { 'session-1': state }, archived: [task({ id: 'done', title: 'Done' })] }), [...toTitle, ['answer', UPDATE, saved], ['look']]]),
      // The task is on the board and among the archived ones.
      [world({ activity: { 'session-1': 'idle' }, archived: [task()] }), [...toTitle, ['answer', UPDATE, saved], ['look']]],
      [world({ activity: {} }), [...toTitle, ['activity', 'idle']]],
      [world(), [...toTitle, ['churn'], ['activity', 'idle'], ['activity', 'thinking'], ['activity', 'idle'], ['answer', UPDATE, saved], ['look']]],
      [world(), [...toTitle, ['tasks', [task({ title: 'Named by the user' })]], ['activity', 'idle'], ['look']]],
      [world(), [...toTitle, ['tasks', [task({ title: 'todo', description: '' })]], ['activity', 'idle']]],
      [world(), [...toTitle, ['tasks', []], ['activity', 'idle']]],
      [world(), [...toTitle, ['sessions', []], ['sessions', [session()]], ['activity', 'idle']]],
      [world(), [...toTitle, ['sessions', [session({ status: 'suspended' })]], ['activity', 'idle']]],
      [world(), [['schedule', {}], ['wait', 30_000], ['sessions', []], ['answer', SUMMARIZE, named], ['activity', 'idle']]],
      ...["Error invoking remote method 'task:update': Error: task not found", "Disk full" + REPORTED_FAILURE_MARKER, null].map((message) => [world({ activity: { 'session-1': 'idle' } }), [...toTitle, ['fail', UPDATE, message], ['look']]]),
      [world({ activity: { 'session-1': 'idle' } }), [...toTitle, ['tasks', []], ['answer', UPDATE, saved], ['look']]],
      [world({ activity: { 'session-1': 'idle' } }), [...toTitle, ['tasks', [], ], ['project', 'project-2'], ['answer', UPDATE, saved], ['look']]],
      [elsewhere, [...toBackgroundTitle, ['activity', 'idle'], ['answer', DETAIL, detail(background)], ['answer', UPDATE, saved], ['look']]],
      [elsewhere, [['schedule', {}], ['wait', 30_000], ['answer', DETAIL, detail(task({ title: 'Named in the other project' }))]]],
      [elsewhere, [['schedule', {}], ['wait', 30_000], ['answer', DETAIL, null]]],
      [elsewhere, [['schedule', {}], ['wait', 30_000], ['fail', DETAIL, 'no such project']]],
      [elsewhere, [...toBackgroundTitle, ['activity', 'idle'], ['fail', DETAIL, 'no such project']]],
      [elsewhere, [...toBackgroundTitle, ['activity', 'idle'], ['answer', DETAIL, detail(background)], ['fail', UPDATE, 'task not found']]],
      [elsewhere, [...toBackgroundTitle, ['project', 'project-1'], ['tasks', [background]], ['activity', 'idle'], ['answer', UPDATE, saved], ['look']]],
      [{ ...elsewhere, project: null }, [['schedule', {}], ['wait', 30_000]]],
    ] as [World, Step[]][],
  },
  'conversation-expired-notices': {
    call: (steps: Step[]) => play(steps, ({ note }) => {
      setProject('project-1');
      noteToasts(note);
      return { show: (projectId: string) => { void showConversationExpiredNotices(projectId).then(() => note('over')); }, project: setProject };
    }),
    now: '2026-10-04T12:00:00.000Z',
    inputs: ([
      [['show', 'project-1'], ['answer', TAKE, []]],
      [['show', 'project-1'], ['answer', TAKE, [notice(), notice({ taskId: 'task-2', taskTitle: 'Another', lastActiveAt: '2026-08-16T14:00:00.000Z' }), notice({ taskId: 'task-3', lastActiveAt: '2025-08-16T14:00:00.000Z' })]]],
      [['show', 'project-1'], ['answer', TAKE, [notice({ projectId: 'project-2' })]]],
      [['show', 'project-1'], ['fail', TAKE, 'ipc closed']],
      [['show', 'project-1'], ['project', 'project-2'], ['answer', TAKE, [notice()]]],
      [['show', 'project-1'], ['project', null], ['answer', TAKE, [notice()]]],
      [['show', 'project-1'], ['project', 'project-2'], ['project', 'project-1'], ['answer', TAKE, [notice()]]],
    ] as Step[][]).map((steps) => [steps]),
  },
  'knowledge-graph-support': {
    call: (platform: string, arch: string, config: object | null) => {
      Object.assign(computer, { platform, arch });
      try {
        return [knowledgeGraphSupported(), knowledgeGraphOn((config ?? undefined) as never), knowledgeGraphUnavailableTag(), knowledgeGraphUnsupportedLine()];
      } finally {
        Object.assign(computer, { platform: 'win32', arch: 'x64' });
      }
    },
    inputs: [['win32', 'x64'], ['darwin', 'arm64'], ['darwin', 'x64'], ['linux', 'arm64']].flatMap(([platform, arch]) => [null, {}, { enabled: false }, { enabled: true }].map((config) => [platform, arch, config])),
  },
};
