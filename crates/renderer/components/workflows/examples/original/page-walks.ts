/** The walks of the page: the agent's pane, one open workflow, the page with its task windows, and the panel in a task. */
import { AGENTS, LANES, reasons, session } from '../../../board/fixtures/record/scenarios';
import type { Answers, State, Step, Walk } from '../../../../../../scripts/port-walk';
import type { WorkflowDetail, WorkflowSummary } from '../../../../../../src/shared/types';
import { HOME, across, boards, drawn, entry, farDetail, found, listed, members, memberLinks, of, onBoard, part, paused, placed, plan, twoRunning } from './part-walks';

const [CLAUDE, AIDER] = AGENTS;
const agents = [{ ...CLAUDE, supportsWorkflowAgent: true, capabilities: { supportsModelOverride: true } }, AIDER];
const chosen = { workflows: { agent: 'claude', model: 'claude-opus-4-8' } };
const settings = (more: object = {}) => ({ agentList: agents, config: { ...chosen, ...more } });
const status = (more: object = {}) => ({ session: null, unavailable: null, setupNeeded: false, startsOnRequest: false, ...more });
/** The session of the workflow's own agent. */
const agent = (more: object = {}) => session({ id: 'agent-1', taskId: 'w', transient: true, workflowId: 'w', ...more } as never);
const doing = (activity: keyof typeof reasons, state: string, more: object = {}) => ({
  sessions: [agent(more)], sessionActivity: { 'agent-1': state }, sessionActivityReason: { 'agent-1': reasons[activity] },
});
const working = doing('tool', 'thinking');
const idles = doing('idle', 'idle');
const asks = doing('question', 'permission');

/** One workflow open in the view. */
const open = (shown: WorkflowSummary, detail: WorkflowDetail | null = null, more: object = {}): State => ({
  flows: listed({ entries: [entry(HOME, [HOME], shown)], selectedWorkflowId: 'w', viewProjectId: HOME, detail, ...more }),
  flowsPage: { pageOpen: true, view: { kind: 'workflow', homeProjectId: HOME, workflowId: 'w' } },
});
const nothingYet = of('draft', { taskCount: 0, doneCount: 0 });
const known = of('draft', {}, { agent_name: 'claude', agent_session_id: 'conversation-1' });
const starts: Answers = { 'workflows.agentOpen': { ok: status({ session: agent() }) }, 'config.set': { ok: { persisted: true } } };

const agentPane = (name: string, steps: Step[] = [], more: { state?: State; answers?: Answers; props?: object; shown?: WorkflowSummary; width?: number } = {}): Walk => ({
  ...part('WorkflowAgentPane')(name, { workflowId: 'w', ...more.props }, steps, {
    width: more.width ?? 1500, answers: more.answers ?? starts, state: { ...open(more.shown ?? nothingYet), config: settings(), ...more.state },
  }),
  moves: true,
});
const HANDLE = 'workflow-agent-pane-resize';
const panes: Walk[] = [
  agentPane('the agent starts', [{ wait: 100 }, { set: { session: working } }, { set: { session: asks } }, { set: { session: idles } }]),
  agentPane('the agent takes its time', [{ wait: 50 }, { hover: 'workflow-agent-conversation' }, { wait: 500 }], { answers: {} }),
  agentPane('the agent cannot start', [{ wait: 50 }, { set: { settingsOpen: true } }, { answers: starts }, { set: { settingsOpen: false } }, { wait: 100 }], {
    answers: { 'workflows.agentOpen': { ok: status({ unavailable: 'Kangentic cannot find Claude Code on this machine.' }) } },
  }),
  agentPane('the start of the agent fails', [{ wait: 50 }], { answers: { 'workflows.agentOpen': { error: 'The project is gone' } } }),
  agentPane('no agent is chosen', [
    { click: 'workflow-agent-setup-open-settings' }, { set: { config: { agentList: agents, config: { workflows: { agent: 'claude' } } } } }, { set: { config: settings() } }, { wait: 50 }, { set: { settingsOpen: false } }, { wait: 100 },
  ], { state: { config: { agentList: agents, config: {} } } }),
  agentPane('an agent that is not one for workflows', [], { state: { config: { agentList: agents, config: { workflows: { agent: 'aider', model: null } } } } }),
  agentPane('the agents are not known yet', [{ wait: 50 }], { state: { config: { config: {} } }, answers: {} }),
  agentPane('main misses the setting', [{ wait: 50 }, { click: 'workflow-agent-setup-open-settings' }, { wait: 50 }], { answers: { 'workflows.agentOpen': { ok: status({ setupNeeded: true }) } } }),
  agentPane('settings are open from the start', [{ wait: 50 }, { set: { settingsOpen: false } }, { wait: 100 }], { state: { settingsOpen: true } }),
  agentPane('no agent has seen the plan', [
    { wait: 50 }, { hover: 'workflow-agent-pane-expand' }, { wait: 500 }, { click: 'workflow-agent-pane-expand' }, { click: 'workflow-agent-ask-for-changes' }, { wait: 150 },
  ], { shown: of('draft'), answers: { 'workflows.agentOpen': { ok: status({ startsOnRequest: true }) }, 'workflows.agentResume': { ok: status({ session: agent() }), after: 80 } } }),
  agentPane('no agent has seen the plan, and none is chosen', [{ click: 'workflow-agent-pane-expand' }, { click: 'workflow-agent-setup-open-settings' }, { set: { config: settings() } }], {
    shown: of('draft'), state: { config: { agentList: agents, config: {} } },
  }),
  agentPane('a finished workflow has nothing to plan', [{ wait: 50 }], { shown: of('done'), answers: { 'workflows.agentOpen': { ok: status({ startsOnRequest: true }) } } }),
  agentPane('the agent waits for a slot', [{ wait: 50 }, { hover: 'workflow-agent-toggle' }, { wait: 500 }], { state: { session: { sessions: [agent({ status: 'queued' })] } } }),
  agentPane('the agent is paused and goes on', [
    { wait: 50 }, { click: 'workflow-agent-toggle' }, { wait: 30 }, { wait: 100 }, { set: { session: { sessions: [agent({ status: 'suspended' })] } } }, { click: 'workflow-agent-resume' }, { wait: 30 }, { wait: 100 },
  ], { shown: known, state: { session: working }, answers: { ...starts, 'workflows.agentPause': { ok: null, after: 80 }, 'workflows.agentResume': { ok: status({ session: agent({ id: 'agent-2' }) }), after: 80 } } }),
  agentPane('the agent will not pause', [{ click: 'workflow-agent-toggle' }, { wait: 50 }], { state: { session: working }, answers: { 'workflows.agentPause': { error: 'It is busy' } } }),
  agentPane('the agent will not go on', [{ click: 'workflow-agent-toggle' }, { wait: 50 }], { state: { session: { sessions: [agent({ status: 'exited', exitCode: 1 })] } }, answers: { 'workflows.agentResume': { error: 'It is gone' } } }),
  agentPane('the agent that lives counts', [], { state: { session: { sessions: [agent({ id: 'agent-0', status: 'exited' }), agent({ status: 'suspended' }), agent({ id: 'agent-2' })] } } }),
  agentPane('the pane folds and unfolds', [
    { hover: 'workflow-agent-pane-collapse' }, { wait: 500 }, { click: 'workflow-agent-pane-collapse' }, { hover: 'css:[data-testid="workflow-agent-pane"] [role=img]' }, { wait: 500 },
    { set: { session: asks } }, { set: { session: idles } }, { click: 'workflow-agent-pane-expand' },
  ], { state: { session: working } }),
  agentPane('the find of its terminal', [{ wait: 50 }, { hover: 'workflow-agent-find' }, { wait: 500 }, { click: 'workflow-agent-find' }, { click: 'workflow-agent-find' }], { state: { session: idles } }),
  agentPane('its terminal takes a file', [{ wait: 50 }, { click: 'stand-in-drop' }], { shown: known, state: { session: idles } }),
  agentPane('its conversation', [{ hover: 'workflow-agent-conversation' }, { wait: 500 }, { click: 'workflow-agent-conversation' }], { shown: known, state: { session: idles } }),
  agentPane('the agent started over', [{ hover: 'workflow-agent-started-over-dismiss' }, { wait: 500 }, { click: 'workflow-agent-started-over-dismiss' }], {
    shown: of('draft', { agent: { state: 'idle', lastReplyAt: null, startedOverSessionId: 'agent-1' } }, { agent_name: 'claude', agent_session_id: 'conversation-2' }), state: { session: idles },
  }),
  agentPane('an older start over is no news', [], { shown: of('draft', { agent: { state: 'idle', lastReplyAt: null, startedOverSessionId: 'agent-0' } }, { agent_name: 'claude' }), state: { session: idles } }),
  agentPane('the pane is made wider', [
    { hover: HANDLE }, { wait: 500 }, { down: HANDLE }, { moveTo: [60, 0] }, { moveTo: [900, 0] }, { moveTo: [-900, 0] }, { moveTo: [100, 0] }, { up: true }, { wait: 50 }, { set: { config: settings({ workflows: { ...chosen.workflows, agentPaneWidth: 660 } }) } },
  ], { state: { session: idles } }),
  agentPane('the width is not saved', [{ down: HANDLE }, { moveTo: [-60, 0] }, { up: true }, { wait: 30 }, { wait: 100 }], { state: { session: idles }, answers: { 'config.set': { error: 'The disk is full', after: 80 } } }),
  agentPane('the pane is dragged again before its width is saved', [
    { down: HANDLE }, { moveTo: [-60, 0] }, { up: true }, { wait: 20 }, { down: HANDLE }, { moveTo: [-10, 0] }, { up: true }, { wait: 250 }, { wait: 250 },
  ], { state: { session: idles }, answers: { 'config.set': { ok: { persisted: true }, after: 200 } } }),
  agentPane('a press on the edge of the pane', [{ down: HANDLE }, { up: true }], { state: { session: idles } }),
  agentPane('the pane floats', [{ down: HANDLE }, { moveTo: [80, 0] }, { up: true }, { wait: 50 }, { click: 'workflow-agent-pane-collapse' }], { props: { floating: true }, state: { session: idles }, width: 900 }),
  ...[100, 5000, 700.4].map((agentPaneWidth) => agentPane(`a pane saved ${agentPaneWidth} wide`, [], { state: { session: idles, config: settings({ workflows: { ...chosen.workflows, agentPaneWidth } }) } })),
];

// One open workflow.
const narrowPane = { workflows: { ...chosen.workflows, agentPaneWidth: 360 } };
const view = (name: string, shown: WorkflowSummary, detail: WorkflowDetail | null, steps: Step[] = [], more: { state?: State; answers?: Answers; width?: number; flows?: object } = {}): Walk => ({
  ...part('WorkflowsView')(name, {}, steps, {
    width: more.width ?? 1400, answers: { ...starts, ...more.answers },
    state: { ...open(shown, detail, more.flows), config: settings(narrowPane), session: twoRunning, board: { tasks: [onBoard], swimlanes: LANES, hydrated: true }, ...more.state },
  }),
  moves: true,
});
const runs = of('running', { inProgressCount: 1, boardTasks: { 'task-1': { displayId: 41, waitingFor: [], hasLinks: true, stallReason: null } } }, { agent_name: 'claude' });
const face = (key: string) => `css:[data-workflow-task-key="${key}"]`;
const card = (key: string) => `css:.react-flow__node[data-id="${key}"]`;
const PANE = 'css:.react-flow__pane';
const drag = (from: string, ...places: [number, number][]): Step[] => [{ down: from }, ...places.map((moveTo): Step => ({ moveTo }))];
const yes = (dialog: string): Step => ({ click: `${dialog}-confirm` });
const agentWorks = { sessions: [...twoRunning.sessions, agent()], sessionActivity: { ...twoRunning.sessionActivity, 'agent-1': 'thinking' }, sessionActivityReason: { ...twoRunning.sessionActivityReason, 'agent-1': reasons.tool } };
const token = (more = {}) => ({ ...known, taskCount: 3, ...more });
const toDelete = (key: string): Step[] => [{ rightClick: face(key) }, { wait: 100 }, { click: 'context-delete-task' }, { wait: 50 }];
/** The workflow of two boards, where the task of the other one is on its board. */
const farTask = (farDetail['monitor.getTaskDetail'] as { ok: { task: typeof onBoard } }).ok.task;
const farAcross: WorkflowDetail = { ...across, tasks: across.tasks.map((each) => (each.key === 'far-1' ? { ...each, task: farTask } : each)) };
const SAVE: Step = { click: 'css:[data-testid="new-task-dialog"] button[type=submit]' };
const formed = {
  key: 'task-a', title: 'Token table', description: 'Every token, with its color.', project_id: null, existing_task_id: null, route_start_swimlane_id: null,
  route_last_swimlane_id: null, skipped_swimlane_ids: [], wait_swimlane_ids: [], labels: ['ui'], priority: 2, canvas_x: null, canvas_y: null, plan_approval: null,
  base_branch: null, use_worktree: null, run_mode: 'column_settings', profile_id: null, agent_override: null, model_override: null, effort_override: null, permission_mode: null,
};
const views: Walk[] = [
  view('an open plan', token(), drawn(), [{ wait: 100 }]),
  view('an open workflow that runs', runs, plan(), [{ wait: 100 }, { click: face('todo-1') }, { click: PANE }, { click: 'workflow-run-order-row@1' }]),
  view('a view too narrow for the pane beside it', runs, plan(), [{ wait: 100 }], { width: 1000 }),
  view('an empty workflow', nothingYet, plan([], [], 'draft'), [
    { wait: 100 }, { set: { flows: { detail: drawn() } } }, { wait: 100 }, { click: PANE }, { set: { flows: { detail: plan([], [], 'draft') } } }, { wait: 100 },
  ]),
  view('a workflow that is read', token(), null, [{ wait: 50 }, { set: { flows: { detail: drawn() } } }, { wait: 100 }]),
  view('the workflows are not read yet', token(), drawn(), [{ wait: 150 }], { flows: { entries: [], entriesLoaded: false }, answers: { 'workflows.listAll': { ok: [entry(HOME, [HOME], token())], after: 80 } } }),
  view('the open workflow is deleted elsewhere', token(), drawn(), [{ wait: 50 }, { set: { flows: { entries: [] } } }, { wait: 50 }]),
  view('the picked task goes', runs, plan(), [{ click: face('todo-2') }, { set: { flows: { detail: plan(members.slice(0, 3), memberLinks.slice(0, 2)), selectedTaskKey: null } } }, { wait: 50 }]),
  view('the agent works on the plan', token(), drawn(), [{ wait: 50 }, { hover: 'workflow-add-task' }, { wait: 500 }, { set: { session: twoRunning } }], { state: { session: agentWorks } }),
  view('find leaves some', runs, plan(), [
    { click: 'workflow-find' }, { type: ' budgets' }, { click: 'workflow-find' }, { key: 'Mod+a' }, { type: '#41' }, { type: 'nothing' }, { set: { flows: { selectedWorkflowId: 'w-other', detail: null } } }, { wait: 50 },
  ]),
  view('a plan starts', token(), drawn(), [{ click: 'workflow-start' }, { wait: 50 }, yes('workflow-start-confirm'), { wait: 50 }], { answers: { 'workflows.start': { ok: { countedFinished: [] } } } }),
  view('a plan does not start', token(), { ...drawn(), startedWaiters: [{ projectId: HOME, taskId: 'task-1', displayId: 41 }] } as WorkflowDetail, [{ click: 'workflow-start' }, { wait: 50 }, yes('workflow-start-confirm'), { wait: 50 }], {
    answers: { 'workflows.start': { error: 'A task started meanwhile' } },
  }),
  view('a workflow pauses, and some do not', runs, plan(), [{ click: 'workflow-pause' }, { wait: 50 }], {
    answers: { 'workflows.pause': { ok: { paused: 1, notLive: 0, failed: [{ projectId: HOME, taskId: 'task-1', displayId: 41, reason: 'busy' }] } } },
  }),
  view('a workflow resumes', of('paused', {}, { agent_name: 'claude' }), plan(members, memberLinks, 'paused'), [{ click: 'workflow-resume' }, { wait: 50 }], { answers: { 'workflows.resume': { error: 'No agent is free' } } }),
  view('a workflow gets another name', token(), drawn(), [
    { click: 'workflow-name' }, { wait: 50 }, { click: 'workflow-rename' }, { wait: 50 }, { type: 'Colors' }, { click: 'workflow-rename-confirm' }, { wait: 50 },
  ], { answers: { 'workflows.rename': { error: 'It is gone' } } }),
  view('a workflow is deleted', token(), drawn(), [{ click: 'workflow-name' }, { wait: 50 }, { click: 'workflow-delete' }, { wait: 50 }, yes('workflow-delete-confirm'), { wait: 100 }], {
    answers: { 'workflows.delete': { ok: { deleted: 0, failed: [] } }, 'workflows.listAll': { ok: [] }, 'workflows.list': { ok: [] }, 'workflows.listSupersessions': { ok: [] } },
  }),
  view('a workflow is not deleted', token(), drawn(), [{ click: 'workflow-name' }, { wait: 50 }, { click: 'workflow-delete' }, { wait: 50 }, yes('workflow-delete-confirm'), { wait: 50 }], { answers: { 'workflows.delete': { error: 'It runs' } } }),
  view('a task leaves the plan', token(), drawn(), [{ click: face('task-b') }, { click: 'workflow-remove-task' }, { wait: 50 }, { key: 'Enter' }, { wait: 50 }], { answers: { 'workflows.removeTask': { ok: null } } }),
  view('a task is added', token(), drawn(), [{ click: 'workflow-add-task' }, { wait: 100 }, { type: 'Token names' }, SAVE, { wait: 100 }], { answers: { 'workflows.addTask': { ok: 'task-d' } } }),
  view('a task is not added', token(), drawn(), [{ click: 'workflow-add-task' }, { wait: 100 }, SAVE, { type: 'Token names' }, { key: 'Mod+s' }, { wait: 100 }], { answers: { 'workflows.addTask': { error: 'The disk is full' } } }),
  view('a planned task is changed', token(), drawn({ planned: formed as never }), [{ doubleClick: face('task-a') }, { wait: 100 }, { key: 'Escape' }, { wait: 100 }]),
  view('a planned task is saved', token(), drawn({ planned: formed as never }), [{ doubleClick: face('task-a') }, { wait: 100 }, SAVE, { wait: 100 }], { answers: { 'workflows.updateTask': { ok: null } } }),
  view('links are drawn', token(), drawn(), [
    ...drag('css:.react-flow__node[data-id="task-a"] .workflow-port-out', [4, 0]), { moveInto: face('task-c') }, { wait: 50 }, { up: true }, { wait: 50 },
  ], { answers: { 'workflows.setLink': { ok: null } } }),
  view('a link is refused', token(), drawn(), [
    ...drag('css:.react-flow__node[data-id="task-a"] .workflow-port-out', [4, 0]), { moveInto: face('task-c') }, { wait: 50 }, { up: true }, { wait: 50 },
  ], { answers: { 'workflows.setLink': { error: 'It would close a loop' } } }),
  view('a link is saved after another workflow is picked', token(), drawn(), [
    ...drag('css:.react-flow__node[data-id="task-a"] .workflow-port-out', [4, 0]), { moveInto: face('task-c') }, { wait: 50 }, { up: true }, { wait: 20 },
    { set: { flows: { selectedWorkflowId: 'w-other', detail: plan([{ ...members[0], key: 'task-a' }, { ...members[3], key: 'task-c' }], []) } } }, { wait: 50 }, { click: face('task-a') }, { wait: 400 },
  ], { answers: { 'workflows.setLink': { ok: null, after: 300 } } }),
  view('the layout is not saved', token(), drawn(), [...drag(face('task-c'), [10, 0], [60, 80]), { up: true }, { wait: 100 }], {
    answers: { 'workflows.setPositions': { error: 'The disk is full' }, 'workflows.get': { ok: drawn() } },
  }),
  view('auto layout is saved', token(), drawn({ canvasX: 400, canvasY: 300 }), [{ click: 'workflow-auto-layout' }, { wait: 50 }], { answers: { 'workflows.setPositions': { ok: null } } }),
  view('arrow keys, and another workflow before they are saved', token(), drawn(), [
    { click: face('task-a') }, { focus: card('task-a') }, { key: 'ArrowRight' }, { set: { flows: { selectedWorkflowId: 'w-other', detail: plan() } } }, { wait: 500 },
  ], { answers: { 'workflows.setPositions': { ok: null } } }),
  view('the panel changes a task', token(), drawn(), [
    { click: face('task-b') }, { click: 'workflow-route-switch-executing' }, { click: 'workflow-route-wait-executing' }, { click: 'workflow-route-wait-planning' }, { click: 'workflow-unlink' }, { wait: 50 },
  ], { answers: { ...found, 'workflows.setLink': { ok: null }, 'workflows.setRoute': { ok: null }, 'workflows.setWait': { ok: null }, 'workflows.setTaskPlanApproval': { error: 'The column is gone' } } }),
  view('a task of the board opens', runs, plan(), [{ doubleClick: face('task-1') }, { wait: 50 }], { answers: { 'taskDetailOwnership.requestOpen': { ok: { kind: 'open-here', owner: { webContentsId: 1, host: 'workflows' }, closedElsewhere: null } } } }),
  view('the menu deletes a task', runs, plan(), [{ rightClick: face('task-1') }, { wait: 50 }, { click: 'context-delete-task' }, { wait: 50 }, { key: 'Escape' }]),
  view('the menu deletes a task without asking', runs, plan(), [{ rightClick: face('task-1') }, { wait: 50 }, { click: 'context-delete-task' }, { wait: 50 }], {
    state: { config: settings({ ...narrowPane, skipDeleteConfirm: true }), session: { sessions: [] } }, answers: { 'tasks.delete': { error: 'It is in use' } },
  }),
  view('a task with a session is deleted, and never asked about again', runs, plan(), [...toDelete('task-1'), { click: 'css:[data-testid="delete-task-dialog"] input[type=checkbox]' }, yes('delete-task-dialog'), { wait: 100 }], {
    answers: { 'sessions.kill': { ok: null }, 'tasks.delete': { ok: null }, 'config.set': { ok: { persisted: true } } },
  }),
  view('the session of a task does not end', runs, plan(), [...toDelete('task-1'), yes('delete-task-dialog'), { wait: 100 }], { answers: { 'sessions.kill': { error: 'It is busy' } } }),
  view('a task of another project is deleted', runs, farAcross, [...toDelete('far-1'), yes('delete-task-dialog'), { wait: 100 }], { answers: { ...farDetail, 'tasks.delete': { ok: null } } }),
  view('a task of another project is not deleted', runs, farAcross, [...toDelete('far-1'), yes('delete-task-dialog'), { wait: 100 }], { answers: { ...farDetail, 'tasks.delete': { error: 'It is in use' } } }),
  view('a task goes on its board', runs, plan(), [{ rightClick: face('task-1') }, { wait: 50 }, { click: 'workflow-card-menu-open-on-board' }, { wait: 50 }]),
  view('every card names its project', runs, across, [{ wait: 50 }], { answers: farDetail }),
  view('the crumbs lead back', runs, plan(), [{ click: 'workflow-crumb-origin' }, { wait: 50 }]),
  view('the crumb of the monitor', runs, plan(), [{ click: 'workflow-crumb-origin' }, { wait: 50 }], {
    state: { flowsPage: { pageOpen: true, view: { kind: 'workflow', homeProjectId: HOME, workflowId: 'w' }, origin: { kind: 'monitor' } } },
  }),
  view('the mouse goes back', runs, plan(), [{ set: { settingsOpen: true } }, { set: { back: true } }, { set: { settingsOpen: false } }, { set: { back: true } }, { wait: 50 }]),
  view('a workflow in its own window', runs, plan(), [{ rightClick: face('task-1') }, { wait: 50 }, { key: 'Escape' }, { set: { back: true } }], { state: { hash: 'stats' } }),
];

// The ways to the board of another project, and to a window of its own.
const [, ELSEWHERE] = boards;
const from = (origin: object): State => ({ flowsPage: { pageOpen: true, view: { kind: 'workflow', homeProjectId: HOME, workflowId: 'w' }, origin } });
const elsewhere: State = { projects: { projects: boards, currentProject: ELSEWHERE } };
const toBoard: Step[] = [{ rightClick: face('task-1') }, { wait: 50 }, { click: 'workflow-card-menu-open-on-board' }, { wait: 50 }];
/** What main says of a task whose board does not show. */
const homeDetail: Answers = { 'monitor.getTaskDetail': { ok: {
  ...(farDetail['monitor.getTaskDetail'] as { ok: object }).ok, task: onBoard, projectId: HOME, projectName: boards[0].name, projectPath: boards[0].path,
} } };
const toOrigin: Step[] = [{ click: 'workflow-crumb-origin' }, { wait: 50 }];
const jumps: Walk[] = [
  view('a task goes on the board of another project', runs, plan(), toBoard, { state: elsewhere, answers: { ...homeDetail, 'projects.open': { ok: null, after: 20 } } }),
  view('the board of another project does not open', runs, plan(), toBoard, { state: elsewhere, answers: { ...homeDetail, 'projects.open': { error: 'The folder is locked' } } }),
  view('the crumb of another board', runs, plan(), toOrigin, { state: from({ kind: 'board', projectId: ELSEWHERE.id }), answers: { 'projects.open': { ok: null } } }),
  view('the crumb of another board that does not open', runs, plan(), toOrigin, { state: from({ kind: 'board', projectId: ELSEWHERE.id }), answers: { 'projects.open': { error: 'The folder is locked' } } }),
  view('the crumb of a monitor in its own window', runs, plan(), toOrigin, { state: { ...from({ kind: 'monitor' }), popOut: { openInstanceKeys: { monitor: true } } } }),
  view('a monitor in its own window is raised', runs, plan(), [{ set: { back: true } }, { wait: 50 }], { state: { ...from({ kind: 'monitor' }), popOut: { openInstanceKeys: { monitor: true } } } }),
  part('WorkflowsListBody')('a project chip opens another board', {}, [{ click: 'css:[data-project-id="mobile"]' }, { wait: 50 }], {
    width: 1600, state: { flows: listed(), session: twoRunning }, answers: { 'projects.open': { ok: null } },
  }),
  part('WorkflowsListBody')('a project chip opens the board that shows', {}, [{ click: `css:[data-project-id="${HOME}"]` }, { wait: 50 }], { width: 1600, state: { flows: listed(), session: twoRunning } }),
];

// The page in the app's frame, with the windows of its tasks.
const page = (name: string, state: State, steps: Step[], answers: Answers = {}): Walk => ({
  ...part('WorkflowsPage')(name, {}, steps, {
    answers: { ...starts, ...answers }, state: { config: settings(narrowPane), session: twoRunning, board: { tasks: [onBoard], swimlanes: LANES, hydrated: true }, ...state },
  }),
  moves: true,
});
const here = (taskId: string, host = 'workflows') => ({ projectId: HOME, taskId, host });
const opens = (taskId: string, host?: string): Step => ({ set: { push: ['detail:openHere', here(taskId, host)] } });
const closes = (taskId: string, host?: string): Step => ({ set: { push: ['detail:closeHere', here(taskId, host)] } });
const BODY = 'css:body';
const list = { flows: listed(), flowsPage: { pageOpen: true } };
const running = open(runs, plan());
const pages: Walk[] = [
  page('the page with its list', list, [{ press: 'page' }, { key: 'Escape' }]),
  page('the page with no status bar', { ...list, config: settings({ statusBarVisible: false }) }, []),
  page('Escape goes to the list, then leaves', running, [{ wait: 50 }, { press: 'page' }, { key: 'Escape' }, { wait: 50 }, { key: 'Escape' }]),
  page('Escape in a field stays', running, [{ click: 'workflow-find' }, { key: 'Escape' }, { set: { settingsOpen: true } }, { press: 'page' }, { key: 'Escape' }]),
  page('a task window opens and closes', running, [opens('task-1'), { wait: 50 }, { press: 'page' }, { key: 'Escape' }, closes('task-1', 'monitor'), closes('task-1'), { wait: 300 }]),
  page('two task windows', running, [opens('task-1'), opens('todo-1'), { wait: 50 }, opens('task-1'), { wait: 50 }, { click: 'stand-in-close' }, { wait: 300 }]),
  page('a window for another part of the app', running, [opens('task-1', 'monitor'), { wait: 50 }]),
  page('no task window over the list', list, [opens('task-1'), { wait: 50 }]),
  page('a task to do opens to be changed', open(runs, plan(members.map((each) => (each.key === 'todo-1' ? { ...each, task: { ...onBoard, id: 'todo-1' } } : each)))), [{ doubleClick: face('todo-1') }, { wait: 50 }, opens('todo-1'), { wait: 50 }], { 'taskDetailOwnership.requestOpen': { ok: { kind: 'open-here', owner: { webContentsId: 1, host: 'workflows' }, closedElsewhere: null } } }),
  page('a press beside a task window closes it', running, [opens('task-1'), { wait: 50 }, ...drag(PANE, [2, 0]), { up: true }, { click: PANE }, { wait: 300 }]),
  page('a press beside a task window, with no light dismiss', { ...running, config: settings({ ...narrowPane, windowLightDismiss: 'off' }) }, [opens('task-1'), { wait: 50 }, { click: PANE }, { wait: 300 }]),
  page('a drag of the canvas keeps a task window', running, [opens('task-1'), { wait: 50 }, ...drag(PANE, [10, 0], [60, 0]), { up: true }, { wait: 300 }]),
  page('a task window goes with its workflow', running, [opens('task-1'), { wait: 50 }, { click: 'workflows-back' }, { wait: 300 }]),
  page('a task window in the page of its own', { ...running, hash: 'stats' }, [opens('task-1'), { wait: 50 }]),
  page('the page opens a workflow of its list', list, [{ click: 'workflows-row-name' }, { wait: 50 }, { moveOn: BODY }], { 'workflows.get': { ok: plan() } }),
];

// The panel beside a task.
const inTask = (name: string, steps: Step[] = [], more: { state?: State; answers?: Answers; task?: object } = {}): Walk => (
  part('TaskWorkflowPanel')(name, { task: { ...onBoard, ...more.task }, taskProjectId: HOME }, steps, {
    width: 400, answers: more.answers ?? { 'workflows.get': { ok: plan() } },
    state: { flows: listed({ entries: [entry(HOME, [HOME], runs)] }), session: twoRunning, board: { tasks: [onBoard], swimlanes: LANES, hydrated: true }, ...more.state },
  })
);
const beside: Walk[] = [
  inTask('the panel in a task window', [{ wait: 50 }, { hover: 'task-workflow-panel-close' }, { wait: 500 }, { click: 'task-workflow-panel-close' }]),
  inTask('the panel loads', [{ wait: 50 }], { answers: {} }),
  inTask('the panel of a workflow that is gone', [{ wait: 50 }], { answers: { 'workflows.get': { error: 'No workflow "w" in this project.' } } }),
  inTask('the panel of a workflow that cannot be read', [{ wait: 50 }], { answers: { 'workflows.get': { error: 'The disk is full' } } }),
  inTask('the panel of a task that left', [{ wait: 50 }], { answers: { 'workflows.get': { ok: plan([members[0]], []) } } }),
  inTask('the panel of a task in no workflow', [], { task: { workflow_id: null, workflow_project_id: null } }),
  inTask('the panel opens a linked task', [{ wait: 50 }, { click: 'css:[data-testid="workflow-link-row"] button' }], { answers: { 'workflows.get': { ok: plan([{ ...members[0], task: { ...onBoard, id: 'done-1' } }, ...members.slice(1)]) } } }),
  inTask('the panel opens the workflow', [{ wait: 50 }, { click: 'workflow-open-task' }, { wait: 50 }], { state: { monitor: { monitorOpen: true } } }),
  inTask('the panel takes its task out', [{ wait: 50 }, { click: 'workflow-remove-task' }, { wait: 50 }, { key: 'Enter' }, { wait: 50 }], { answers: { 'workflows.get': { ok: plan() }, 'workflows.removeTask': { error: 'It runs' } } }),
  inTask('the panel in a window of its own', [{ wait: 100 }], { state: { hash: 'stats' }, answers: { 'workflows.get': { ok: plan() }, 'workflows.listAll': { ok: [entry(HOME, [HOME], of('running', { pausedTasks: [paused('task-1', 41, 'auto')] as never }))] } } }),
];

export const pageWalks: Walk[] = [...panes, ...views, ...jumps, ...pages, ...beside];
