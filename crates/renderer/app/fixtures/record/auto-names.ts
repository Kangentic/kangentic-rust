/** The names an agent gives to tasks, and which titles ask for one. The cases of the originals' tests, and the orders they leave out. */
import { play, type Step } from '../../../hooks/fixtures/record/page';
import { session } from '../../../hooks/fixtures/record/sessions';
import * as autoName from '../../../../../src/renderer/lib/auto-name-scheduler';
import { isPlaceholderTitle } from '../../../../../src/renderer/lib/placeholder-title';
import { useBoardStore } from '../../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../../src/renderer/stores/config-store';
import { useProjectStore } from '../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../../src/renderer/stores/toast-store';
import { REPORTED_FAILURE_MARKER } from '../../../../../src/shared/error-reporting/reported-failure-marker';
import * as projectCache from '../../../../../src/renderer/stores/project-cache';
import type { Session, Task } from '../../../../../src/shared/types';

const task = (change: Partial<Task> = {}): Task => ({
  id: 'task-1', display_id: 1, title: 'fix bug', description: 'A real description', issue_links: [], artifacts: [], swimlane_id: 'lane', position: 0, agent: null, session_id: null, worktree_path: null,
  worktree_folder: null, worktree_skip_reason: null, branch_name: null, pr_number: null, pr_url: null, pr_state: null, pr_merge_readiness: null, pr_head_sha: null, pr_head_branch: null, pr_head_repository: null,
  pr_maintainer_can_push: null, pr_head_local_sha: null, head_sha: null, pushed_branch: null, external_id: null, external_source: null, external_url: null, base_branch: null, resolved_base_branch: null,
  use_worktree: null, labels: [], priority: 0, model_override: null, effort_override: null, agent_override: null, permission_mode: null, auto_command: null, profile_id: null, run_mode: 'column', automations_disabled: false,
  workflow_id: null, workflow_project_id: null, route_start_swimlane_id: null, route_last_swimlane_id: null, skipped_swimlane_ids: [], wait_swimlane_ids: [], canvas_x: null, canvas_y: null, plan_approval: null,
  attachment_count: 0, auto_command_state: null, auto_command_text: null, auto_command_error: null, auto_command_at: null, detail_view_state: null, archived_at: null, created_at: '2026-04-30T00:00:00Z',
  updated_at: '2026-04-30T00:00:00Z', ...change,
} as Task);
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

export const setProject = (id: string | null) => useProjectStore.setState({ currentProject: (id === null ? null : { id }) as never });
/** Writes each toast down, with the project and the task a click on it opens. */
export const noteToasts = (note: (...line: unknown[]) => void): void => {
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

export default {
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
  'is-placeholder-title': {
    call: isPlaceholderTitle,
    inputs: [
      '', '   ', null, 'fix', 'Fix Bug', 'FIX IT', 'fixes', 'wip', 'WIP', 'TBD', 'todo', 'Untitled', 'test', 'temp', 'Temporary', 'task', 'new task', 'task-1', ' task-1\n', 'TASK-1',
      'Wire up auto-rename toast', 'Fix login bug on Safari', 'Fixing race condition', 'todo: refactor adapters', '  fix bug  ', '  real task  ', 'fix  bug', 'te\u017Ft', 'tas\u212A', '\uFEFFwip\uFEFF', '\u0085wip',
    ].map((title) => [title, 'task-1']),
  },
};
