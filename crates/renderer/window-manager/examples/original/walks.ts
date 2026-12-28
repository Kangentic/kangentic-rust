// What `scripts/port-walk.ts` goes through, in the original and in the port: task windows on the board, with the clicks
// and keys of the cases in `tests/ui/` that are about the window itself. `main.tsx` says what `state` and `set` can change.
import type { Answers, State, Step, Walk } from '../../../../../scripts/port-walk';

const task = (change: object = {}) => ({
  id: 'task-1', display_id: 12, title: 'Fix the login', description: 'It hangs.', issue_links: [], artifacts: [], swimlane_id: 'executing', position: 0, agent: null, session_id: null, worktree_path: null,
  worktree_folder: null, worktree_skip_reason: null, branch_name: null, pr_number: null, pr_url: null, pr_state: null, pr_merge_readiness: null, pr_head_sha: null, pr_head_branch: null,
  pr_head_repository: null, pr_maintainer_can_push: null, pr_head_local_sha: null, head_sha: null, pushed_branch: null, external_id: null, external_source: null, external_url: null,
  base_branch: null, resolved_base_branch: null, use_worktree: null, labels: ['bug'], priority: 0, model_override: null, effort_override: null, agent_override: null, permission_mode: null,
  auto_command: null, profile_id: null, run_mode: 'column', automations_disabled: false, workflow_id: null, workflow_project_id: null, route_start_swimlane_id: null,
  route_last_swimlane_id: null, skipped_swimlane_ids: [], wait_swimlane_ids: [], canvas_x: null, canvas_y: null, plan_approval: null, attachment_count: 0, auto_command_state: null,
  auto_command_text: null, auto_command_error: null, auto_command_at: null, detail_view_state: null, archived_at: null, created_at: '2026-01-01T00:00:00.000Z', updated_at: '2026-01-01T00:00:00.000Z', ...change,
});
const lane = (id: string, position: number, change: object = {}) => ({
  id, name: id, description: null, role: null, position, color: '#000000', icon: null, is_archived: false, is_ghost: false, permission_mode: null, auto_spawn: false, auto_command: null,
  auto_command_mode: 'immediate', plan_exit_target_id: null, agent_override: null, model_override: null, effort_override: null, handoff_context: false, session_target: 'main',
  session_spawn_strategy: 'create_or_resume', first_message_enabled: false, first_message: null, first_message_filter: null, first_message_condition: null, plan_approval: 'manual', max_agents: null, created_at: '2026-01-01T00:00:00.000Z', ...change,
});
const session = (id: string, status: string, change: object = {}) => ({
  id, taskId: 'task-1', projectId: 'p1', pid: null, status, shell: 'bash', cwd: '/mock/project', startedAt: '2026-10-20T17:00:00.000Z', exitCode: null, resuming: false, agentSessionId: null, ...change,
});
const lanes = [lane('todo', 0, { role: 'todo', name: 'To Do' }), lane('executing', 1, { name: 'Executing' }), lane('review', 2, { name: 'Code Review' }), lane('done', 3, { role: 'done', name: 'Done' })];

const fixing = task();
const planned = task({ swimlane_id: 'todo' });
const other = task({ id: 'task-2', display_id: 13, title: 'Write the types', swimlane_id: 'todo', position: 1, labels: [] });
const thinking = { activity: { live: 'thinking' } };
const running = [[session('live', 'running')], thinking];
const paused = [[session('live', 'suspended', { suspendedBy: 'user' })]];

/** A task with an agent that works, in its window. */
const board = (change: State = {}): State => ({ lanes, tasks: [fixing], sessions: running, windows: ['task-1'], ...change });
/** A task in To Do, in its window. */
const plan = (change: State = {}): State => ({ lanes, tasks: [planned], windows: ['task-1'], ...change });
const both = { tasks: [fixing, other], windows: ['task-1', 'task-2'] };

const ok = (value: unknown = null) => ({ ok: value });
const quiet: Answers = {
  'attachments.list': ok([]), 'git.listBranches': ok([{ name: 'main', local: false }, { name: 'develop', local: false }]), 'projects.probePath': ok({
    exists: true, isDirectory: true, isGitRepo: true, isInsideWorktree: false, hasCommits: true, currentBranch: 'main', suggestedName: 'project',
    alreadyRegisteredProjectId: null,
  }), 'sessions.reconcile': ok(),
};
const saves = (of: object, change: object = {}): Answers => ({ ...quiet, 'tasks.update': ok({ ...of, ...change }) });

const TITLE = 'css:input[placeholder="Task title"]';
const DESCRIPTION = 'task-description';
const [CONFIRM, KEEP, DISCARD] = ['task-detail-unsaved-confirm-confirm', 'task-detail-unsaved-confirm-cancel', 'task-detail-unsaved-discard'];
const CLOSE = 'task-detail-close';
const wait = (milliseconds: number): Step => ({ wait: milliseconds });
const key = (combo: string): Step => ({ key: combo });
const set = (change: State): Step => ({ set: change });
const [save, escape, maximize, shut, artifacts] = ['Mod+s', 'Escape', 'Mod+Shift+M', 'Mod+Shift+W', 'Mod+Shift+O'].map(key);
const typed: Step[] = [{ click: TITLE }, { type: ' now' }];
const edits = set({ edit: [] });
const onNothing: Step = { press: 'page' };

const walk = (name: string, state: State, steps: Step[], answers: Answers = quiet): Walk => ({ name, draw: 'layer', state, steps, answers });

export const walks: Walk[] = [
  // What each state shows.
  walk('an agent works', board(), []),
  walk('an agent works, maximized', board(), [maximize, wait(300), maximize, wait(300), { click: 'task-detail-maximize' }, wait(300)]),
  walk('paused', board({ sessions: paused }), []),
  walk('queued', board({ sessions: [[session('live', 'queued')]] }), []),
  walk('nothing runs', board({ sessions: [[]] }), []),
  walk('starting', board({ sessions: [[], { progress: { 'task-1': 'Creating worktree' } }] }), []),
  walk('a command runs', board({ label: ['/compact'] }), [set({ label: [null] })]),
  walk('to do', plan(), []),
  walk('to do, of a workflow', plan({ tasks: [{ ...planned, workflow_id: 'flow' }] }), [{ click: 'workflow-toggle' }, { click: 'TaskWorkflowPanel' }, { click: 'workflow-toggle' }]),
  walk('finished', { lanes, archived: [{ ...fixing, swimlane_id: 'done', archived_at: '2026-10-20T17:00:00.000Z' }], detail: ['task-1'] }, [key('Alt+Shift+ArrowLeft')]),
  walk('the backlog hides the windows', board(), [set({ view: ['backlog'] }), set({ view: ['board'] })]),
  walk('two windows', board(both), [{ click: 'task-detail-titlebar@1' }, { click: TITLE }, { click: 'task-detail-terminal-dim' }]),

  // `task-detail-save-hotkey.spec.ts`
  walk('a To Do task saves and closes', plan(), [...typed, save, wait(400)], saves(planned, { title: 'Fix the login now' })),
  walk('a label typed without Enter is saved', plan(), [{ click: 'task-labels' }, { type: 'late' }, save, wait(400)], saves(planned, { labels: ['bug', 'late'] })),
  walk('a running task saves and shows its terminal', board(), [edits, wait(100), ...typed, save, wait(400)], saves(fixing, { title: 'Fix the login now' })),
  walk('nothing to save', board(), [save, edits, save, wait(400)], saves(fixing)),
  walk('Enter saves and closes', plan(), [...typed, escape, wait(300), key('Enter'), wait(400)], saves(planned, { title: 'Fix the login now' })),
  walk('Enter on Discard discards', plan(), [...typed, escape, wait(300), { tabTo: DISCARD }, key('Enter'), wait(400)], saves(planned)),
  walk('Keep editing returns to the field', plan(), [...typed, escape, wait(300), { click: KEEP }, wait(400), { type: ' or never' }, escape, wait(300), { click: DISCARD }, wait(400)]),
  walk('the save of a running task closes it too', board(), [edits, ...typed, escape, wait(300), { click: CONFIRM }, wait(400)], saves(fixing, { title: 'Fix the login now' })),
  walk('the prompt keeps the save key', plan(), [...typed, escape, wait(300), save, { click: KEEP }, wait(300), save, wait(400)], saves(planned, { title: 'Fix the login now' })),
  walk('the delete question keeps the save key', plan(), [...typed, { click: 'text:Delete' }, wait(300), save, escape, wait(300), save, wait(400)], saves(planned, { title: 'Fix the login now' })),
  walk('deleted', plan(), [{ click: 'text:Delete' }, wait(300), { click: 'text:Delete@1' }, wait(400)], { ...quiet, 'tasks.delete': ok() }),
  walk('a bad branch name leaves Discard', plan({ tasks: [{ ...planned, branch_name: 'bad..name' }] }), [...typed, save, escape, wait(300), { click: KEEP }, wait(300), escape, wait(300), { click: CONFIRM }, wait(400)]),
  walk('too long a description leaves Discard', plan(), [{ click: DESCRIPTION }, { type: 'x'.repeat(28_000) }, save, escape, wait(300), { click: CONFIRM }, wait(400)]),
  // The project folder was picked for it meanwhile, and the form still has the worktree.
  walk('the save turns the worktree on', board({ tasks: [{ ...fixing, use_worktree: 1 }], sessions: paused }), [
    edits, set({ tasks: [{ ...fixing, use_worktree: 0 }] }), ...typed, escape, wait(300), { click: CONFIRM }, wait(300), save, { click: 'text:Enable' }, wait(400),
  ], { ...saves(fixing, { title: 'Fix the login now', use_worktree: 0 }), 'tasks.list': ok([fixing]), 'swimlanes.list': ok(lanes), 'tasks.listArchivedPreview': ok({ tasks: [], totalCount: 0, olderLabelCounts: [] }), 'tasks.switchBranch': ok({ ...fixing, title: 'Fix the login now', use_worktree: 1 }) }),
  walk('a save on its way', board(), [edits, ...typed, save, escape, wait(300), { click: CONFIRM }, wait(1000), { click: CONFIRM }, wait(1100)], { ...quiet, 'tasks.update': { ok: { ...fixing, title: 'Fix the login now' }, after: 1000 } }),
  walk('a held save key', plan(), [...typed, { key: 'Mod+s', repeats: true }, save, wait(400)], saves(planned, { title: 'Fix the login now' })),
  walk('a refused save', plan(), [...typed, save, wait(400), { answers: saves(planned, { title: 'Fix the login now' }) }, save, wait(400)], { ...quiet, 'tasks.update': { error: 'database is locked' } }),
  // `dialog-save-hotkey.spec.ts`: a dialog over the form has the key.
  walk('a dialog over the form has the save key', plan(both), [{ click: 'task-detail-titlebar@1' }, ...typed, { click: 'text:Delete' }, wait(300), save, escape]),

  // `task-detail-move-column-hotkeys.spec.ts`
  walk('a step to the next column and back', board(), [set({ keyboard: [] }), { focus: 'css:.xterm-helper-textarea' }, key('Alt+Shift+ArrowRight'), wait(100), key('Alt+Shift+ArrowLeft'), wait(100)], { ...quiet, 'tasks.move': ok(), 'tasks.list': ok([fixing]) }),
  walk('a second step waits for nothing', board(), [key('Alt+Shift+ArrowRight'), key('Alt+Shift+ArrowRight'), { key: 'Alt+Shift+ArrowRight', repeats: true }, wait(600)], { ...quiet, 'tasks.move': { ok: null, after: 500 }, 'tasks.list': ok([{ ...fixing, swimlane_id: 'review' }]) }),
  walk('a step that fails', board(), [key('Alt+Shift+ArrowRight'), wait(400)], { ...quiet, 'tasks.move': { error: 'no such column' }, 'tasks.list': ok([fixing]) }),
  walk('no step from the form', board(), [edits, key('Alt+Shift+ArrowRight'), { click: 'text:Cancel' }, key('Alt+Shift+ArrowRight'), wait(100)], { ...quiet, 'tasks.move': ok(), 'tasks.list': ok([fixing]) }),
  walk('a text field keeps the step', board(), [set({ field: [] }), { focus: 'field' }, key('Alt+Shift+ArrowRight'), onNothing, key('Alt+Shift+ArrowRight'), wait(100)], { ...quiet, 'tasks.move': ok(), 'tasks.list': ok([fixing]) }),

  // `task-detail-close-on-pause.spec.ts`
  walk('a pause closes the window as it looked', board(), [{ click: 'header-toggle-session-btn' }, set({ sessions: paused }), wait(100), wait(1000)], { ...quiet, 'sessions.suspend': { ok: null, after: 300 }, 'tasks.list': ok([fixing]) }),
  walk('a pause that fails closes it too', board(), [{ click: 'header-toggle-session-btn' }, wait(1000)], { ...quiet, 'sessions.suspend': { error: 'The agent did not stop', after: 300 } }),
  walk('a paused window closes with its Resume', board({ sessions: paused }), [{ click: CLOSE }, wait(400)]),
  walk('a pause from elsewhere closes nothing', board(), [set({ sessions: paused }), wait(400)]),
  walk('a pause of one of two tiles', board({ ...both, dock: ['board-window-2', 'board-window-1', 'right'] }), [{ click: 'header-toggle-session-btn' }, wait(1000)], { ...quiet, 'sessions.suspend': ok(), 'tasks.list': ok([fixing, other]) }),

  // `task-detail-description-peek.spec.ts`
  walk('the description beside the terminal', board(), [key('Mod+Shift+K'), wait(300), key('Mod+Shift+K'), wait(300)]),
  walk('no description to show', board({ tasks: [{ ...fixing, description: '', labels: [] }] }), [key('Mod+Shift+K'), wait(300)]),
  walk('no description beside a paused agent', board({ sessions: paused }), [key('Mod+Shift+K'), wait(300)]),

  // `window-click-outside-close.spec.ts`
  walk('a click beside it closes it', board(), [{ click: 'board' }, wait(400)]),
  walk('a click beside a changed form asks', plan(), [...typed, { click: 'board' }, wait(300), { click: KEEP }, wait(400), escape, wait(300), { click: DISCARD }, wait(400)]),
  walk('a click on a card closes nothing', board(), [{ click: 'text:A card' }, wait(400)]),
  walk('a click beside it with the setting off', board({ config: [{ windowLightDismiss: 'off' }] }), [{ click: 'board' }, wait(400)]),
  walk('a click beside two closes all', board({ ...both, config: [{ windowLightDismiss: 'all' }] }), [{ click: 'board' }, wait(400)]),
  walk('the middle button closes it', board(), [{ down: 'task-detail-titlebar', button: 1 }, { up: true }, wait(400)]),
  walk('the middle button asks of a changed form', plan(), [...typed, { down: 'task-detail-titlebar', button: 1 }, { up: true }, wait(300), { click: DISCARD }, wait(400)]),
  walk('Escape closes the menu and not the window', board(), [{ click: 'css:[aria-label="Actions"]' }, wait(300), escape, wait(300), escape, wait(400)]),
  walk('the close key', board(), [shut, wait(400)]),

  // `task-detail-maximize.spec.ts`
  walk('the Browser pane by its key', board(), [key('Mod+Shift+B'), wait(300), key('Mod+Shift+B'), wait(300), shut, wait(400)]),
  walk('a window with a page is kept', board({ opens: ['browser'], guest: [true] }), [{ click: CLOSE }, wait(700), set({ detail: ['task-1'] }), wait(700)]),
  walk('the form maximized', plan(), [maximize, wait(300), maximize, wait(300), shut, wait(400)]),
  walk('a tile floats again', board({ ...both, dock: ['board-window-2', 'board-window-1', 'right'] }), [{ moveOn: 'task-detail-undock' }, wait(600), { click: 'task-detail-undock' }, wait(300)]),
  walk('the terminal has the keyboard again after a maximize', board(), [set({ keyboard: [] }), { click: 'task-detail-maximize' }, wait(300), { click: 'task-detail-maximize' }, wait(300)]),
  walk('a double click on the title', board(), [{ doubleClick: 'task-detail-titlebar' }, wait(300), { doubleClick: 'task-detail-titlebar' }, wait(300)]),
  { ...walk('the title drags the window', board(), [{ down: 'task-detail-titlebar' }, { moveTo: [40, 30] }, wait(50), { up: true }, wait(300)]), moves: true },
  walk('snapped by the keyboard', board(), [key('Mod+Shift+ArrowLeft'), wait(300), key('Mod+Shift+ArrowUp'), wait(300), key('Mod+Shift+ArrowRight'), wait(300)]),

  // `artifacts-view.spec.ts`
  walk('the artifacts over the form', plan(), [...typed, { click: 'artifacts-view-toggle' }, wait(500), onNothing, escape, wait(100), { click: 'artifacts-view-toggle' }, wait(1200)]),
  walk('a To Do task opens on its form', plan({ opens: ['artifacts'] }), [set({ 'asks for artifacts': [] }), wait(300), { click: CLOSE }, wait(400), set({ windows: ['task-1'] }), wait(100), { click: 'artifacts-view-toggle' }, wait(300)]),
  walk('a To Do task opens on what was asked for', plan({ opens: ['artifacts'], 'asks for artifacts': [] }), [wait(300)]),
  walk('Escape and the artifacts', board(), [{ click: 'artifacts-view-toggle' }, wait(500), onNothing, escape, { click: 'artifacts-view-toggle' }, wait(500), onNothing, escape, wait(400)]),
  walk('the artifacts open as they were', board({ opens: ['artifacts'] }), [wait(300)]),
  walk('the way out of the artifacts ends by itself', board({ opens: ['artifacts'] }), [artifacts, wait(50), artifacts, wait(50), artifacts, wait(1000)]),
  walk('the terminal has the keyboard again after the artifacts', board(), [set({ keyboard: [] }), { click: 'task-detail-titlebar' }, artifacts, wait(500), artifacts, wait(500)]),
  walk('the artifacts from under the form', board(), [edits, artifacts, wait(500), artifacts, wait(500)]),
  walk('one panel at a time', board(), [key('Mod+Shift+G'), wait(300), artifacts, wait(500), key('Mod+Shift+G'), wait(500), key('Mod+Shift+B'), wait(1200)]),
  walk('a new window asks of a changed form', plan(), [
    ...typed, { click: 'pop-out-button-task-detail' }, wait(300), { click: KEEP }, wait(300), { click: 'pop-out-button-task-detail' }, wait(300), { click: DISCARD }, wait(300),
    { click: 'pop-out-button-task-detail' }, wait(300), { click: CONFIRM }, wait(400),
  ], { ...saves(planned, { title: 'Fix the login now' }), 'popOut.open': ok() }),

  // The form over a page that lives on.
  walk('the page stays under the form', board({ opens: ['browser'], guest: [true] }), [edits, wait(300), { click: 'text:Cancel' }, wait(300), edits, set({ guest: [false] }), wait(300)]),
  walk('an agent starts under the form', board({ sessions: [[]] }), [edits, ...typed, set({ sessions: running }), wait(400)], saves(fixing, { title: 'Fix the login now' })),
  walk('a link of the terminal', board(), [{ click: 'TerminalTab' }, wait(300)]),
];
