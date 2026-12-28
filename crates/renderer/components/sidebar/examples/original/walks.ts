// What `scripts/port-walk.ts` goes through, in the original and in the port, with the clicks, keys and drags of the
// tests in `tests/ui/`.
import type { Answers, State, Step, Walk } from '../../../../../../scripts/port-walk';

const ok = (value: unknown) => ({ ok: value });
const late = (after: number, value: unknown) => ({ ok: value, after });
const refused = (channel: string, reason: string) => ({ error: `Error invoking remote method '${channel}': RefusalError: ${reason}` });

const project = (id: string, name: string, position: number, more: object = {}) => ({
  id, name, path: `/work/${id}`, github_url: null, default_agent: 'claude', default_model: null, default_effort: null, group_id: null, position,
  last_opened: '2026-11-02T09:00:00.000Z', created_at: '2026-11-02T09:00:00.000Z', ...more,
});
const group = (id: string, name: string, position: number, is_collapsed = false) => ({ id, name, position, is_collapsed });
const groups = [group('a', 'GroupA', 0), group('b', 'GroupB', 1)];
const projects = [
  project('alpha', 'Alpha', 0, { group_id: 'a' }), project('beta', 'Beta', 1, { group_id: 'a' }),
  project('gamma', 'Gamma', 2, { group_id: 'b' }), project('delta', 'Delta', 3, { group_id: 'b' }),
  project('epsilon', 'Epsilon', 4),
];
const grouped: State = { projects, groups, open: 'alpha' };
const flat: State = { projects: [project('one', 'Website', 0), project('two', 'Kiosk app', 1), project('three', 'A project whose name is far too long for the row', 2)], open: 'one' };
const saved: Answers = {
  'projects.reorder': ok(null), 'projects.setGroup': ok(null), 'projects.rename': ok(project('two', 'Kiosk two', 1)), 'projectGroups.reorder': ok(null), 'projectGroups.setCollapsed': ok(null),
  'projectGroups.delete': ok(null), 'projectGroups.list': ok(groups), 'projects.list': ok(projects),
};

const session = (id: string, projectId: string, more: object = {}) => ({
  id, taskId: `task-${id}`, projectId, pid: 1, status: 'running', shell: 'bash', cwd: '/work', startedAt: '2026-11-02T09:00:00.000Z', exitCode: null, resuming: false, agentSessionId: null,
  transient: false, slotId: null, ...more,
});
const terminal = (id: string, projectId: string) => session(id, projectId, { transient: true, slotId: `slot-${id}` });
const paused = (count: number) => Array.from({ length: count }, (_, index) => ({
  taskId: `paused-${index}`, displayId: 40 + index, title: index === 1 ? 'A task whose title is much too long for one line of the tip and is cut' : `Paused task ${index}`,
  columnName: index % 2 ? 'Review' : 'Executing', suspendedBy: index % 3 ? 'user' : 'auto',
}));
const host = (id: string, state: string, detail: string | null = null) => ({
  host: { id, name: `Host ${id}`, destination: `dev@${id}`, key_path: null, key_created: false, created_at: '2026-11-02T09:00:00.000Z', removed_at: null, reveal_pending: false },
  state, detail, since: '2026-11-02T09:00:00.000Z', projectCount: 1,
});

const walk = (name: string, state: State, steps: Step[] = [], more: Partial<Walk> = {}): Walk => ({ name: `sidebar: ${name}`, draw: 'sidebar', state, answers: saved, steps, ...more });
const drag = (from: string, ...to: [number, number][]): Step[] => [{ down: `project-row-${from}` }, { moveTo: [0, 7] }, ...to.map((moveTo) => ({ moveTo }))];

const shown: Walk[] = [
  walk('no projects', {}),
  walk('one list', flat, [{ click: 'project-row-two' }, { focus: 'project-row-two' }, { key: 'Enter' }, { key: ' ' }, { focus: 'project-menu-two' }, { key: 'Enter' }], { answers: { ...saved, 'projects.open': ok(null) } }),
  walk('groups', { ...grouped, groups: [groups[0], group('b', 'GroupB', 1, true), group('c', 'Empty', 2)] }),
  walk('a group that is gone', { ...grouped, projects: [...projects, project('lost', 'Lost', 5, { group_id: 'gone' })] }),
  walk('collapses', grouped, [{ click: 'project-group-a' }, { click: 'project-group-a' }]),
  walk('collapsing is refused', grouped, [{ click: 'project-group-a' }], { answers: { ...saved, 'projectGroups.setCollapsed': refused('projectGroup:setCollapsed', 'The disk is full.') } }),
  walk('hides', flat, [{ moveOn: 'sidebar-collapse-button' }, { wait: 500 }, { click: 'sidebar-collapse-button' }]),
  walk('a project that does not open', flat, [{ click: 'project-row-two' }], { answers: { ...saved, 'projects.open': { error: "Error invoking remote method 'project:open': Error: PROJECT_PATH_MISSING:/work/two" } } }),
  walk('hosts', {
    projects: ['connected', 'unreachable', 'stopped', 'connecting', 'reconnecting', 'removed'].map((id, index) => project(id, id, index, { remote: { hostId: id, path: '/srv/app' } })),
    hosts: [host('connected', 'connected'), host('unreachable', 'unreachable', 'No route to host'), host('stopped', 'stopped'), host('connecting', 'connecting'), host('reconnecting', 'reconnecting')],
  }, [{ moveOn: 'project-host-chip' }, { wait: 500 }, { moveOn: 'project-host-chip@1' }, { wait: 500 }]),
];

const search: Walk[] = [
  walk('search', grouped, [
    { focus: 'project-sidebar-search' }, { type: 'ta' }, { type: 'TA ' }, { type: 'nothing here' }, { click: 'project-sidebar-search-clear' }, { focus: 'project-sidebar-search' }, { type: 'work/gam' }, { key: 'Escape' },
  ]),
  walk('search opens a closed group', { ...grouped, groups: [group('a', 'GroupA', 0, true), groups[1]] }, [{ focus: 'project-sidebar-search' }, { type: 'alp' }, { click: 'project-group-a' }, { focus: 'project-sidebar-search' }, { type: '' }]),
];

const menus: Walk[] = [
  walk('menu of a project', grouped, [
    { rightClick: 'project-row-alpha' }, { key: 'Escape' }, { click: 'project-menu-alpha' }, { press: 'page' }, { rightClick: 'project-row-epsilon' }, { click: 'text:GroupB' },
    { rightClick: 'project-row-alpha' }, { click: 'text:Remove from group' },
  ]),
  walk('menu without groups', flat, [{ rightClick: 'project-row-two' }, { click: 'text:Open in Explorer' }, { rightClick: 'project-row-two' }, { click: 'text:Project Settings' }]),
  walk('renames a project', flat, [
    { rightClick: 'project-row-two' }, { click: 'text:Rename' }, { type: 'Kiosk two' }, { key: 'Enter' },
    { rightClick: 'project-row-two' }, { click: 'text:Rename' }, { type: 'Something' }, { key: 'Escape' },
    { rightClick: 'project-row-two' }, { click: 'text:Rename' }, { type: '   ' }, { key: 'Enter' },
    { rightClick: 'project-row-two' }, { click: 'text:Rename' }, { type: 'Left it' }, { press: 'page' },
  ]),
  walk('a new name is refused', flat, [{ rightClick: 'project-row-two' }, { click: 'text:Rename' }, { type: 'Kiosk two' }, { key: 'Enter' }], { answers: { ...saved, 'projects.rename': refused('project:rename', 'The disk is full.') } }),
  walk('deletes a project', flat, [
    { rightClick: 'project-row-two' }, { click: 'text:Delete' }, { click: 'text:Cancel' }, { rightClick: 'project-row-two' }, { click: 'text:Delete' }, { click: 'text:Delete' }, { wait: 200 },
  ], { answers: { ...saved, 'projects.delete': late(100, { folderLeft: null }) } }),
  walk('deletes the open project', flat, [{ rightClick: 'project-row-one' }, { click: 'text:Delete' }, { click: 'text:Delete' }, { wait: 200 }], {
    answers: { ...saved, 'projects.delete': ok({ folderLeft: null }), 'projects.open': ok(null), 'projects.getCurrent': ok((flat.projects as unknown[])[1]) },
  }),
  walk('a deleted project leaves its folder', flat, [{ rightClick: 'project-row-two' }, { click: 'text:Delete' }, { click: 'text:Delete' }], {
    answers: { ...saved, 'projects.delete': ok({ folderLeft: { path: '/work/two/.kangentic', reported: true } }) },
  }),
  walk('a project is not deleted', flat, [{ rightClick: 'project-row-two' }, { click: 'text:Delete' }, { click: 'text:Delete' }], {
    answers: { ...saved, 'projects.delete': refused('project:delete', 'A program holds the folder.'), 'projects.list': ok(flat.projects) },
  }),
  walk('menu of a group', grouped, [
    { rightClick: 'project-group-a' }, { press: 'page' }, { click: 'group-menu-b' }, { key: 'Escape' }, { rightClick: 'project-group-a' }, { click: 'text:Move down' },
    { rightClick: 'project-group-a' }, { click: 'text:Move up' },
  ]),
  walk('renames a group', grouped, [
    { rightClick: 'project-group-a' }, { click: 'text:Rename' }, { type: 'First' }, { key: 'Enter' }, { click: 'group-menu-b' }, { click: 'text:Rename' }, { type: 'Second' }, { key: 'Escape' },
    { click: 'group-menu-b' }, { click: 'text:Rename' }, { click: 'project-group-b' }, { key: 'Enter' },
  ], { answers: { ...saved, 'projectGroups.update': late(20, group('a', 'First', 0)) } }),
  walk('a group keeps its field when its name is refused', grouped, [{ rightClick: 'project-group-a' }, { click: 'text:Rename' }, { type: 'First' }, { key: 'Enter' }], {
    answers: { ...saved, 'projectGroups.update': refused('projectGroup:update', 'The disk is full.') },
  }),
  walk('deletes a group', grouped, [{ rightClick: 'project-group-a' }, { click: 'text:Delete' }, { click: 'text:Cancel' }, { rightClick: 'project-group-a' }, { click: 'text:Delete' }, { click: 'text:Delete' }]),
  walk('deletes a group with one project', { ...grouped, projects: projects.slice(1) }, [{ rightClick: 'project-group-a' }, { click: 'text:Delete' }]),
  walk('deletes an empty group', { ...grouped, groups: [group('c', 'Empty', 0)] }, [{ rightClick: 'project-group-c' }, { click: 'text:Delete' }]),
  walk('menu of the empty space', grouped, [
    { rightClick: 'sidebar-project-list' }, { press: 'page' }, { rightClick: 'sidebar-project-list' }, { key: 'Escape' }, { rightClick: 'sidebar-project-list' }, { click: 'sidebar-background-new-group' },
    { rightClick: 'css:input[placeholder="Group name"]' }, { key: 'Escape' }, { rightClick: 'sidebar-project-list' }, { click: 'sidebar-background-add-project' },
  ]),
  walk('a new group', grouped, [
    { click: 'sidebar-footer-more-button' }, { click: 'sidebar-new-group-button' }, { type: 'Third' }, { key: 'Enter' }, { click: 'sidebar-footer-more-button' }, { click: 'sidebar-new-group-button' },
    { key: 'Enter' }, { click: 'sidebar-footer-more-button' }, { click: 'sidebar-new-group-button' }, { type: 'Gone' }, { press: 'page' },
    { click: 'sidebar-footer-more-button' }, { click: 'sidebar-new-group-button' }, { type: 'Kept' }, { click: 'sidebar-footer-more-button' }, { click: 'sidebar-new-group-button' },
  ], { answers: { ...saved, 'projectGroups.create': ok(group('c', 'Third', 2)) } }),
  walk('a new group is refused', grouped, [{ click: 'sidebar-footer-more-button' }, { click: 'sidebar-new-group-button' }, { type: 'Third' }, { key: 'Enter' }], {
    answers: { ...saved, 'projectGroups.create': refused('projectGroup:create', 'The disk is full.') },
  }),
  walk('menu of the footer', grouped, [
    { moveOn: 'sidebar-footer-more-button' }, { wait: 500 }, { click: 'sidebar-footer-more-button' }, { press: 'page' }, { click: 'sidebar-footer-more-button' }, { key: 'Escape' },
    { click: 'sidebar-footer-more-button' }, { click: 'sidebar-new-project-button' },
  ]),
];

const activity: Walk[] = [
  walk('agents and terminals', {
    ...flat,
    sessions: [
      session('s1', 'one'), session('s2', 'one'), session('s3', 'one'), session('s4', 'two', { status: 'suspended' }), session('s5', 'three'), terminal('t1', 'one'), terminal('t2', 'two'), terminal('t3', 'two'), terminal('t4', 'three'),
    ],
    activity: { s1: 'thinking', s2: 'idle', s3: 'permission', s5: 'thinking', t1: 'idle', t2: 'idle', t3: 'thinking' },
  }, [
    { moveOn: 'project-terminals-one' }, { wait: 500 }, { moveOn: 'project-terminals-two' }, { wait: 500 }, { moveOn: 'project-terminals-three' }, { wait: 500 },
    { set: { activity: { s1: 'idle', t2: 'idle', t3: 'idle' } } }, { set: { sessions: [] } },
  ]),
  walk('opens the terminals of the open project', { ...flat, sessions: [terminal('t1', 'one')] }, [{ click: 'project-terminals-one' }]),
  walk('opens the terminals of another project', { ...flat, sessions: [terminal('t1', 'two')] }, [{ click: 'project-terminals-two' }], { answers: { ...saved, 'projects.open': late(20, null), 'projects.getCurrent': ok((flat.projects as unknown[])[1]) } }),
  walk('the project of the terminals does not open', { ...flat, sessions: [terminal('t1', 'two')] }, [{ click: 'project-terminals-two' }], { answers: { ...saved, 'projects.open': refused('project:open', 'The disk is full.') } }),
  walk('paused tasks', { ...flat, paused: { one: paused(2), two: paused(10), three: paused(1) }, sessions: [session('s1', 'one')], activity: { s1: 'thinking' } }, [
    { moveOn: 'sidebar-paused-count' }, { wait: 500 }, { moveOn: 'sidebar-paused-count@1' }, { wait: 500 }, { moveOn: 'sidebar-paused-count@2' }, { wait: 500 }, { click: 'sidebar-paused-count@1' }, { set: { paused: {} } },
  ]),
  walk('paused tasks in a narrow list', { ...flat, paused: { one: paused(2) } }, [], { width: 200 }),
];

const drags: Walk[] = [
  walk('drags into a group from below', grouped, [...drag('gamma', [0, -30], [0, -70], [0, -66], [0, -60]), { up: true }]),
  walk('drags from no group into the last one', grouped, [...drag('epsilon', [0, -33], [0, -30]), { up: true }]),
  walk('drags out of a group', grouped, [...drag('gamma', [0, 60], [0, 78], [0, 80]), { up: true }]),
  walk('drags within a group', grouped, [...drag('alpha', [0, 30], [0, 50]), { up: true }]),
  walk('drags onto a closed group', { ...grouped, groups: [groups[0], group('b', 'GroupB', 1, true)] }, [...drag('epsilon', [0, -20], [0, -45], [0, -42]), { up: true }]),
  walk('drags from a slot onto a header', grouped, [...drag('epsilon', [0, -30], [0, -75], [0, -112], [0, -120]), { up: true }]),
  walk('gives a drag up', grouped, [...drag('gamma', [0, -70]), { key: 'Escape' }, { up: true }]),
  walk('lets go where it began', grouped, [...drag('gamma', [0, -70], [0, 0]), { up: true }]),
  walk('drags in a search', grouped, [{ focus: 'project-sidebar-search' }, { type: 'ta' }, ...drag('delta', [0, -40], [0, -70], [0, -80]), { up: true }]),
  walk('an order is refused', grouped, [...drag('alpha', [0, 50]), { up: true }, { wait: 100 }], { answers: { ...saved, 'projects.reorder': { ...refused('project:reorder', 'The disk is full.'), after: 20 } } }),
  walk('a group is refused', grouped, [...drag('epsilon', [0, -33]), { up: true }, { wait: 100 }], { answers: { ...saved, 'projects.setGroup': { ...refused('project:setGroup', 'The disk is full.'), after: 20 } } }),
];

const profiles = [
  { id: 'simple', name: 'Simple', columns: {} },
  { id: 'long', name: 'A profile whose name is much too long for the list', columns: {} },
];
const small = (draw: string, name: string, props: Record<string, unknown>, steps: Step[] = [], more: Partial<Walk> = {}): Walk => ({ name: `${draw}: ${name}`, draw, props, steps, ...more });
const actions = ['new', 'duplicate', 'rename', 'delete'].map((action) => `board-manager-profile-${action}`);
const naming = { existingNames: ['Simple', ' Complex '], sourceName: 'Default' };
const parts: Walk[] = [
  small('layout', 'narrow', {}, [{ moveOn: 'board-manager-section-trigger-info' }, { wait: 500 }]),
  small('layout', 'wide', {}, [], { width: 820 }),
  small('marks', 'all', { marks: [{ kind: 'condition', label: 'Condition: for label "a";\nonly if b.' }, { kind: 'frequency', label: 'Frequency: at most 3 times.', count: 3 }, { kind: 'delivery', label: 'Delivery: waits.' }, { kind: 'message', label: 'Message: Go' }] },
    [{ moveOn: 'column-automation-condition-mark' }, { wait: 500 }]),
  small('profileBar', 'default', { profiles, activeProfileId: null }, [{ click: actions[0] }, { choose: ['board-manager-profile-select', 'simple'] }], { width: 240 }),
  small('profileBar', 'a profile', { profiles, activeProfileId: 'long' }, [
    ...actions.map((click) => ({ click })), { moveOn: actions[3] }, { wait: 500 }, { choose: ['board-manager-profile-select', ''] },
  ], { width: 240 }),
  small('profileBar', 'a profile that is gone', { profiles, activeProfileId: 'gone' }, [], { width: 240 }),
  small('profileBar', 'not loaded', { profiles: [], activeProfileId: null, disabled: true }, [{ click: actions[0] }, { moveOn: actions[0] }, { wait: 500 }, { moveOn: 'board-manager-profile-select' }, { wait: 500 }], { width: 240 }),
  small('profileBar', 'a profile, not loaded', { profiles, activeProfileId: 'simple', disabled: true }, [{ moveOn: actions[1] }, { wait: 500 }], { width: 240 }),
  small('profileName', 'new', { ...naming, mode: 'new', value: '' }, [
    { key: 'Enter' }, { type: ' simple ' }, { key: 'Enter' }, { key: 'Mod+s' }, { type: 'COMPLEX' }, { type: ' Third <b>one</b> ' }, { key: 'Enter' }, { key: 'Mod+s' }, { click: 'profile-name-confirm' }, { click: 'profile-name-cancel' },
  ]),
  small('profileName', 'a taken name in other letters', { ...naming, mode: 'new', value: ' sIMPLE ' }),
  small('profileName', 'a taken name with a tag', { existingNames: ['<b>x</b>'], sourceName: 'Default', mode: 'duplicate', value: '<b>x</b>' }),
  small('profileName', 'duplicate', { ...naming, sourceName: 'Simple', mode: 'duplicate', value: 'Simple copy' }, [{ key: 'Escape' }, { wait: 300 }]),
  small('profileName', 'rename', { ...naming, mode: 'rename', value: 'Other' }),
  small('patterns', 'one line', { value: '', tip: true, name: 'Reply' }, [
    { click: 'insert' }, { focus: 'patterns-line' }, { type: 'Ready' }, { moveOn: 'edit-automation-patterns-info' }, { wait: 500 },
  ]),
  small('patterns', 'splits and joins', { value: 'Ready for *\nDone' }, [
    { focus: 'patterns-line' }, { select: [5, 6] }, { key: 'Enter' }, { click: 'insert' }, { select: [0, 0] }, { key: 'Backspace' }, { click: 'insert' },
    { focus: 'patterns-line' }, { select: [0, 0] }, { key: 'Backspace' }, { key: 'Shift+Enter' }, { key: 'Mod+Enter' }, { key: 'Delete' }, { key: 'Delete' }, { click: 'insert' },
  ]),
  small('patterns', 'moves between lines', { value: 'A long pattern\nb\n\nfour' }, [
    { focus: 'patterns-line' }, { select: [6, 6] }, { key: 'ArrowUp' }, { key: 'ArrowDown' }, { click: 'insert' }, { key: 'Shift+ArrowDown' }, { key: 'ArrowDown' }, { key: 'ArrowDown' }, { key: 'ArrowDown' }, { key: 'ArrowUp' },
    { focus: 'patterns-line@3' }, { select: [2, 2] }, { key: 'ArrowUp' }, { click: 'insert' },
  ]),
  small('patterns', 'pastes', { value: 'one two' }, [
    { focus: 'patterns-line' }, { select: [3, 4] }, { paste: 'no break' }, { paste: 'x\r\n\u{1f600}y\rz' }, { click: 'insert' }, { paste: '\n' },
  ]),
  small('patterns', 'the caret after a key', { value: 'Ready for *' }, [
    { click: 'insert' }, { click: 'insert' }, { focus: 'patterns-line' }, { select: [5, 6] }, { key: 'Enter' }, { keyUp: 'Enter' }, { click: 'insert' }, { click: 'insert' },
    { select: [2, 2] }, { click: 'insert' }, { key: 'ArrowUp' }, { click: 'insert' }, { focus: 'patterns-line@1' }, { key: 'ArrowUp' }, { keyUp: 'ArrowUp' }, { click: 'insert' },
  ]),
  small('patterns', 'off', { value: 'a\nb', disabled: true, tip: true }),
];

const lane = (name: string, position: number, more: object = {}) => ({
  id: name.toLowerCase(), name, description: null, role: null, position, color: '#3b82f6', icon: null, is_archived: false, is_ghost: false, permission_mode: null,
  auto_spawn: true, auto_command: null, auto_command_mode: 'immediate', first_message_enabled: true, first_message: null, first_message_filter: null,
  first_message_condition: null, plan_exit_target_id: null, plan_approval: 'manual', agent_override: null, model_override: null, effort_override: null,
  handoff_context: false, session_target: 'main', session_spawn_strategy: 'create_or_resume', max_agents: null, created_at: '2026-11-02T09:00:00.000Z', ...more,
});
const executing = lane('Executing', 2);
const todo = lane('To Do', 0, { role: 'todo', auto_spawn: false });
const quiet = lane('Quiet', 4, { auto_spawn: false });
const row = (name: string, type: string, trigger: string, config: object = {}, more: object = {}) => ({
  id: name.toLowerCase().replaceAll(' ', '-'), name, type, trigger, enabled: true, config, condition: null, final_line: null, text_match_source: 'agent', filter: null, max_runs: null, ...more,
});
const none = { with: [], without: [] };
const guarded = {
  condition: 'The review is clean', filter: { priorities: { with: [3], without: [0] }, labels: { with: ['bug'], without: ['ui'] } }, max_runs: 3,
};
const choices = [
  { value: 'Planning', name: 'Planning', color: '#a855f7', icon: 'map', role: null }, { value: 'Testing', name: 'Testing', color: '#22c55e', icon: 'flask-conical', role: null },
  { value: 'Done', name: 'Done', color: null, icon: null, role: 'done' },
];
const backlog: State = { backlog: { labelColors: { bug: '#ef4444', docs: '#3b82f6', ui: '#22c55e' } } };
const card = (name: string) => `edit-automation-card-${name}`;
const line = (id: string) => `edit-automation-condition-line-${id}`;
const add = (kind: string): Step[] => [{ click: 'edit-automation-add-condition' }, { click: `edit-automation-add-condition-${kind}` }, { wait: 50 }];
const edit = (name: string, draft: object, steps: Step[] = [], more: object = {}): Walk =>
  small('editAutomation', name, { draft, column: executing, columns: choices, automationAgentReady: true, isNew: false, takenNames: ['Taken'], ...more }, steps, { state: backlog });
const done: Step = { click: 'edit-automation-done' };
const variable = (field: string, index = 0): Step => ({ click: `css:[data-testid="${field}-variable-menu"] button@${index}` });

const dialogs: Walk[] = [
  edit('a new one', row('Notify', 'notify', 'enter', { title: 'Ready' }), [
    { focus: 'edit-automation-name' }, { type: 'taken' }, { key: 'Mod+s' }, { select: [0, 5] }, { type: ' ' }, { key: 'Mod+s' }, { select: [0, 1] }, { type: 'Ping' }, done, { key: 'Mod+s' }, { click: 'edit-automation-cancel' },
  ], { isNew: true }),
  edit('the switches', row('Script', 'run_script', 'enter', { script: 'npm ci' }), [
    { click: card('condition-header') }, { wait: 300 }, { click: card('condition-switch') }, ...add('evaluation'), { type: 'The review is clean' }, { click: card('condition-switch') }, { wait: 300 },
    { click: card('condition-switch') }, { click: card('frequency-header') }, { wait: 300 }, { click: card('frequency-switch') }, { click: 'edit-automation-max-runs-increment' }, { click: card('frequency-switch') }, done,
    { click: card('frequency-switch') }, done,
  ]),
  edit('opens and closes', row('Ship it', 'move_to_column', 'turn_end', {}, { final_line: 'Done', max_runs: 1 }), [
    { moveOn: card('frequency') }, { wait: 300 }, { moveOn: card('action-header') }, { wait: 300 }, { click: card('action-header') }, { wait: 300 }, { click: card('action') }, { wait: 300 }, { click: card('action-body') },
    { click: card('condition-switch') }, { click: card('frequency-switch') }, { click: card('trigger-header-row') }, { wait: 300 }, { click: card('frequency-body') }, done,
  ]),
  edit('the most runs', row('Ping', 'notify', 'enter', {}, { max_runs: 3 }), [
    { click: card('frequency-header') }, { wait: 300 }, { focus: 'edit-automation-max-runs-value' }, { type: '7' }, { key: 'ArrowUp' }, { key: 'ArrowDown' }, { key: 'ArrowDown' }, { focus: 'edit-automation-name' }, done,
    { click: 'edit-automation-max-runs-decrement' }, done,
  ]),
  edit('the trigger', row('Webhook', 'webhook', 'enter', { url: 'https://example.com', method: 'PUT', body: '{"task": "{{title}}"}', headers: { Accept: 'text/plain', 'X-Key': 'a: b' } }), [
    { click: card('trigger-header') }, { wait: 300 }, { click: 'edit-automation-trigger-exit' }, { key: 'ArrowLeft' }, { click: 'edit-automation-trigger-turn_end' }, done,
  ]),
  edit('a webhook', row('Webhook', 'webhook', 'enter', { url: 'https://example.com', method: 'POST', body: '', headers: { Accept: 'text/plain' } }), [
    { choose: ['automation-config-method', 'GET'] }, { focus: 'automation-config-headers' }, { type: 'X' }, { paste: 'X-Key: 1' }, { focus: 'automation-config-url' }, { select: [8, 15] },
    { click: 'automation-config-url-variable-trigger' }, { wait: 200 }, variable('automation-config-url'), { wait: 200 }, { type: '/x' },
    { focus: 'automation-config-body' }, { type: 'Hello {{' }, { keyUp: '{' }, { key: 'Enter' }, { click: 'automation-config-body-variable-trigger' }, { wait: 200 }, variable('automation-config-body', 1), { wait: 200 }, done,
  ]),
  edit('only some triggers', row('Move', 'move_to_column', 'turn_end'), [
    { click: card('trigger-header') }, { wait: 300 }, { moveOn: 'edit-automation-trigger-enter' }, { wait: 500 }, { click: 'edit-automation-trigger-exit' },
  ]),
  edit('changes the type', row('Script', 'run_script', 'enter', { script: 'npm ci' }), [
    { click: 'edit-automation-type' }, { wait: 200 }, { key: 'ArrowDown' }, { key: 'Escape' }, { wait: 200 }, { click: 'edit-automation-type' }, { wait: 200 }, { click: 'text:Move to column' }, { wait: 200 }, done,
    { click: 'edit-automation-type' }, { wait: 200 }, { click: 'edit-automation-type-option@1' }, { wait: 200 }, done, { moveOn: 'css:[aria-label="About Type"]' }, { wait: 500 },
  ]),
  edit('the types of To Do', row('Script', 'notify', 'enter'), [{ click: 'edit-automation-type' }, { wait: 200 }], { column: todo }),
  edit('a type its column cannot run', row('Move', 'move_to_column', 'turn_end'), [
    { click: 'edit-automation-type' }, { wait: 200 }, { click: 'text:Run script' }, { wait: 200 }, { click: card('trigger-header') }, { wait: 300 }, { moveOn: 'edit-automation-trigger-turn_end' }, { wait: 500 }, done,
  ], { column: quiet }),
  edit('an agent that tells no turn end', row('Notify', 'notify', 'turn_end'), [{ click: card('trigger-header') }, { wait: 300 }, { moveOn: 'edit-automation-trigger-turn_end' }, { wait: 500 }], { reportsTurnEnd: false }),
  edit('the delivery', row('Summarize', 'send_message', 'turn_end', { message: 'Summarize {{title}}\nand {{nothing}}', mode: 'deferred' }), [
    { moveOn: 'auto-command-mode-immediate' }, { wait: 500 }, { click: 'auto-command-mode-immediate' }, { click: card('trigger-header') }, { wait: 300 }, { click: 'edit-automation-trigger-enter' }, { click: card('action-header') }, { wait: 300 },
    { click: 'auto-command-mode-immediate' }, done, { focus: 'automation-config-message' }, { type: 'one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\nten' },
  ]),
  edit('the column of a move', row('Move', 'move_to_column', 'turn_end', { message: '' }), [
    { focus: 'automation-config-targetColumn' }, { key: 'ArrowDown' }, { wait: 200 }, { key: 'ArrowDown' }, { key: 'Enter' }, { wait: 200 }, { key: 'ArrowDown' }, { wait: 200 }, { key: 'Tab' }, { wait: 200 }, done,
    { click: 'automation-config-targetColumn' }, { wait: 200 }, { click: 'text:Next column' }, { wait: 200 }, done,
  ]),
  edit('a column that is gone', row('Move', 'move_to_column', 'turn_end', { targetColumn: 'Gone' }), [{ click: 'automation-config-targetColumn' }, { wait: 200 }]),
  edit('a legacy one', row('Agent', 'spawn_agent', 'enter', { agent: 'claude', promptTemplate: '{{title}}' }), [{ click: 'edit-automation-type' }, { wait: 200 }]),
];

const condition = { click: card('condition-header') };
const conditions: Walk[] = [
  edit('its first condition', row('Ping', 'notify', 'enter'), [condition, { wait: 300 }, { click: 'edit-automation-add-condition' }, { wait: 200 }, { key: 'Escape' }, { wait: 200 }, ...add('labels'), { key: 'Escape' }, { type: 'bug' }, { key: 'Enter' }, done]),
  edit('all kinds', row('Ping', 'notify', 'turn_end'), [
    condition, { wait: 300 }, { click: 'edit-automation-add-condition' }, { wait: 200 }, { click: 'edit-automation-add-condition-priority' }, { wait: 50 }, { key: 'Escape' }, { click: 'edit-automation-add-condition' }, { wait: 200 },
    { click: 'edit-automation-add-condition-reply' }, { wait: 50 }, { click: 'edit-automation-add-condition' }, { wait: 200 }, { press: 'page' }, { wait: 200 }, { click: line('reply-remove') }, ...add('prompt'), { type: '*signed off*' },
    ...add('evaluation'), { type: 'Clean' }, done, { moveOn: line('prompt') }, { wait: 500 }, { moveOn: line('prompt-remove') }, { wait: 500 }, { moveOn: 'edit-automation-condition-info' }, { wait: 500 },
  ]),
  edit('nothing is left to add', row('Ping', 'notify', 'enter', {}, { condition: '' }), [condition, { wait: 300 }, ...add('priority'), { key: 'Escape' }, ...add('labels'), { key: 'Escape' }, ...add('priority'), { key: 'Escape' }, ...add('labels'), { key: 'Escape' }, done]),
  edit('without', row('Not UI bugs', 'notify', 'enter', {}, { filter: { priorities: none, labels: { with: ['bug'], without: [] } } }), [
    condition, { wait: 300 }, { click: line('labels-mode-without') }, done, { click: line('labels-without-mode-with') }, ...add('labels'), { type: 'ui' }, { key: 'Enter' }, { key: 'Escape' }, { moveOn: line('labels-mode-without') }, { wait: 500 },
    { click: line('labels-mode-without') }, done, { click: line('labels-remove') }, done, { click: line('labels-without-mode-with') }, done,
  ]),
  edit('priorities', row('Urgent', 'notify', 'enter', {}, { filter: { priorities: { with: [3], without: [] }, labels: none } }), [
    condition, { wait: 300 }, { click: 'edit-automation-condition-priority' }, { wait: 200 }, { click: 'text:Urgent' }, { wait: 200 }, done, { focus: 'edit-automation-condition-priority' }, { type: 'zz' }, { key: 'Enter' },
    { focus: 'edit-automation-name' }, { focus: 'edit-automation-condition-priority' }, { type: 'low' }, { key: 'Enter' }, { key: 'Backspace' }, done,
  ]),
  edit('an evaluation with no agent', row('Ping', 'notify', 'turn_end', {}, { condition: 'Clean', final_line: 'Ready for *' }), [condition, { wait: 300 }, { click: 'edit-automation-open-settings' }, done], { automationAgentReady: false }),
  edit('a reply away from a turn end', row('Verdict', 'notify', 'turn_end', {}, { final_line: 'Verdict: Ready' }), [
    { click: card('trigger-header') }, { click: 'edit-automation-trigger-enter' }, condition, { wait: 300 }, { click: 'edit-automation-add-condition' }, { wait: 200 }, { press: 'page' }, done,
    { click: card('trigger-header') }, { click: 'edit-automation-trigger-turn_end' }, condition, { wait: 300 }, done,
  ]),
  edit('variables of the conditions', row('Both', 'notify', 'turn_end', {}, { condition: 'Clean', final_line: '*green*' }), [
    condition, { wait: 300 }, { click: 'edit-automation-final-line-variable-trigger' }, { wait: 200 }, variable('edit-automation-final-line'), { wait: 200 },
    { click: 'edit-automation-condition-variable-trigger' }, { wait: 200 }, variable('edit-automation-condition', 2), { wait: 200 }, done,
  ]),
  edit('an agent that tells no prompts', row('Both', 'notify', 'turn_end', {}, { final_line: 'ok', text_match_source: 'user' }), [condition, { wait: 300 }, { click: line('prompt-remove') }, { click: 'edit-automation-add-condition' }, { wait: 200 }], { reportsUserMessages: false }),
];

const first = (name: string, props: object, steps: Step[] = []): Walk => small('firstMessage', name, { message: null, filter: null, condition: null, automationAgentReady: true, ...props }, steps, { state: backlog });
const messages: Walk[] = [
  first('the default one', {}, [
    { click: 'first-message-done' }, { click: 'first-message-card-trigger-header' }, { click: 'first-message-card-condition-switch' }, { wait: 300 }, { click: 'edit-automation-add-condition' }, { wait: 200 },
    { click: 'edit-automation-add-condition-labels' }, { wait: 50 }, { type: 'ui' }, { key: 'Enter' }, { key: 'Escape' }, { click: line('labels-mode-without') }, { key: 'Mod+s' },
  ]),
  first('reworded', { message: 'Go {{title}}', filter: guarded.filter, condition: 'Clean' }, [
    { click: 'first-message-message-variable-trigger' }, { wait: 200 }, { press: 'page' }, { wait: 200 }, { click: 'first-message-done' }, { click: 'first-message-reset' }, { click: 'first-message-card-condition-switch' }, { wait: 300 }, { click: 'first-message-done' },
    { key: 'Escape' }, { wait: 300 },
  ]),
];

const firstRow = { enabled: true, message: null, filter: null, condition: null, dirty: false };
const pane = (name: string, drafts: object[], steps: Step[] = [], more: object = {}, rest: Partial<Walk> = {}): Walk =>
  small('automations', name, { column: executing, drafts, ...more }, steps, { state: backlog, width: 560, ...rest });
const at = (index: number) => `column-automation-row@${index}`;
const four = [row('One', 'notify', 'enter', { title: 'Ready' }), row('Two', 'run_script', 'enter', { script: 'npm ci' }), row('Three', 'webhook', 'enter', { url: 'https://example.com' }), row('Out', 'notify', 'exit'), row('Bye', 'notify', 'exit')];
const pick = (index: number, ...to: [number, number][]): Step[] => [{ down: index ? at(index) : 'column-automation-row' }, { moveTo: [0, 5] }, ...to.map((moveTo) => ({ moveTo }))];
const many = Array.from({ length: 9 }, (_, index) => row(`Row ${index}`, 'notify', 'enter'));
const panes: Walk[] = [
  pane('empty', [], [{ click: 'column-automation-add' }, { click: 'column-automation-add@2' }]),
  pane('rows', [
    row('A name that is far too long for the row it stands in and so is cut', 'send_message', 'enter', { message: 'Hello\nthere', mode: 'deferred' }, guarded), row('Script', 'run_script', 'enter', { script: 'npm ci' }, { enabled: false }),
    row('Old', 'spawn_agent', 'enter', { agent: 'claude' }), row('Move', 'move_to_column', 'turn_end', { targetColumn: 'Testing', message: 'Go' }, { final_line: '*green*', max_runs: 1 }), row('Empty', 'webhook', 'exit'),
  ], [
    { moveOn: 'column-automation-row-sentence' }, { wait: 500 }, { moveOn: 'column-automation-condition-mark' }, { wait: 500 }, { moveOn: 'column-automation-edit' }, { wait: 500 }, { click: 'column-automation-row' }, { click: 'column-automation-edit@1' },
    { click: 'column-automation-delete@2' }, { click: 'column-automation-enabled@1' }, { click: 'column-automation-enabled@1' }, { click: at(3) },
  ], { dirty: ['script', 'move'] }),
  pane('the first message', [row('One', 'notify', 'enter')], [
    { click: 'column-first-message-row' }, { click: 'column-first-message-enabled' }, { click: 'column-first-message-edit' }, { moveOn: 'column-first-message-builtin' }, { wait: 500 },
  ], { firstMessage: { ...firstRow, dirty: true } }),
  pane('a reworded first message', [], [{ moveOn: 'column-first-message-reset' }, { wait: 500 }, { click: 'column-first-message-reset' }, { moveOn: 'column-first-message-sentence' }, { wait: 500 }], {
    firstMessage: { ...firstRow, enabled: false, message: 'Go {{title}}\nnow', filter: guarded.filter, condition: 'Clean' },
  }),
  pane('read only', four, [{ click: 'column-automation-row' }, { click: 'column-automation-enabled' }, { click: 'column-first-message-row' }], { readOnly: true, firstMessage: firstRow }),
  pane('To Do', [row('Say', 'send_message', 'enter', { message: 'Hi' }), row('Notify', 'notify', 'enter'), row('Turn', 'notify', 'turn_end')], [{ moveOn: 'column-automation-enabled' }, { wait: 500 }, { click: 'column-automation-enabled' }], { column: todo }),
  pane('no agent', [row('Say', 'send_message', 'enter', { message: 'Hi' })], [], { column: quiet }),
  pane('an agent that tells little', [row('Turn', 'notify', 'turn_end', {}, { final_line: 'ok', text_match_source: 'user' })], [{ moveOn: 'column-automation-enabled' }, { wait: 500 }], { reportsTurnEnd: true, reportsUserMessages: false }),
  pane('drags down', four, [...pick(0, [0, 40], [0, 70]), { up: true }, { wait: 300 }]),
  pane('drags up', four, [...pick(2, [0, -40], [30, -120], [0, -300]), { up: true }, { wait: 300 }], { firstMessage: firstRow }),
  pane('stops in its group', four, [...pick(1, [0, 60], [0, 400]), { up: true }, { wait: 300 }]),
  pane('gives a drag up', four, [...pick(0, [0, 70]), { key: 'Escape' }, { up: true }, { wait: 300 }]),
  pane('a lone row', [four[0], four[3]], [...pick(0, [0, 30]), { up: true }]),
  pane('drags by the keyboard', four, [
    { focus: 'column-automation-row' }, { key: ' ' }, { focus: 'column-automation-add' }, { tabTo: 'column-automation-row' }, { key: ' ' }, { wait: 50 }, { key: 'ArrowDown' }, { wait: 300 }, { key: ' ' }, { wait: 300 },
    { tabTo: 'column-automation-row@1' }, { key: ' ' }, { wait: 50 }, { key: 'ArrowDown' }, { wait: 300 }, { key: 'Escape' }, { wait: 300 },
  ]),
  pane('drags in a short list', many, [...pick(1, [0, 60], [0, 100]), { wait: 2000 }, { up: true }, { wait: 300 }], { height: 300 }, { moves: true }),
];

const picker = (name: string, props: object, steps: Step[]): Walk =>
  small('addAutomation', name, { column: executing, trigger: 'enter', otherColumns: [], ...props }, [{ click: 'anchor' }, { wait: 200 }, ...steps], { state: backlog, width: 560 });
const others = [
  { column: lane('Planning', 1), drafts: [row('Say', 'send_message', 'enter', { message: 'Hi there', mode: 'deferred' }, guarded), row('Out', 'run_script', 'exit', { script: 'npm ci' })] }, { column: lane('Testing', 3), drafts: [row('Move', 'move_to_column', 'turn_end')] },
];
const pickers: Walk[] = [
  picker('searches', { otherColumns: others }, [{ type: 'mo' }, { type: ' PLAN ' }, { type: 'nothing' }, { key: 'Escape' }]),
  picker('picks a type', { trigger: 'turn_end' }, [{ click: 'column-automation-picker-type' }, { click: 'column-automation-picker-type@4' }, { press: 'page' }]),
  picker('picks a copy', { otherColumns: others }, [{ click: 'column-automation-picker-copy' }, { click: 'anchor' }]),
  picker('types it cannot run', { column: todo, otherColumns: others }, [{ click: 'column-automation-picker-type' }, { click: 'column-automation-picker-type@3' }]),
];

const tab = (name: string, more: object = {}) => ({
  id: name.toLowerCase(), name, tabName: name, color: '#3b82f6', icon: null, role: null, dirty: false, agentOverrideLabel: null, isolated: false, automationCount: 0, ...more,
});
const tabs = [
  tab('To Do', { role: 'todo', icon: 'layers' }), tab('Planning', { icon: 'map', color: '#a855f7', automationCount: 1 }),
  tab('Executing', { agentOverrideLabel: 'Codex', isolated: true, automationCount: 3, dirty: true }), tab('Review', { name: 'A column whose name is too long for the rail', role: 'planning' }),
  tab('Testing', { name: '', icon: 'no-such-icon', color: '#ef4444' }), tab('Done', { role: 'done', color: '#22c55e' }),
];
const grip = (index: number) => `css:[data-drag-handle]@${index}`;
const rail = (name: string, props: object, steps: Step[] = []): Walk => small('columnRail', name, { rows: tabs, activeId: 'planning', ...props }, steps);
const carry = (index: number, ...to: [number, number][]): Step[] => [{ down: grip(index) }, { moveTo: [0, 7] }, ...to.map((moveTo) => ({ moveTo }))];
const rails: Walk[] = [
  rail('columns', {}, [
    { click: 'board-manager-tab-all' }, { click: 'board-manager-tab@2' }, { click: 'board-manager-add-column' }, { moveOn: 'css:[data-testid="board-manager-tab"] .lucide-bot' }, { wait: 500 }, { moveOn: 'isolated-icon' }, { wait: 500 },
    { moveOn: 'board-manager-tab-automation' }, { wait: 500 }, { moveOn: 'board-manager-tab-automation@1' }, { wait: 500 }, { moveOn: grip(1) }, { wait: 500 },
  ]),
  rail('the arrows', { activeId: 'to do' }, [
    { focus: 'board-manager-tab' }, { key: 'ArrowDown' }, { key: 'ArrowUp' }, { key: 'ArrowUp' }, { key: 'ArrowUp' }, { key: 'ArrowDown' }, { key: 'ArrowRight' }, { focus: grip(0) }, { key: 'ArrowDown' },
  ]),
  rail('a profile', { locked: true, bar: true }, [{ click: 'board-manager-tab@3' }]),
  rail('a column that is gone', { activeId: 'gone', rows: tabs.slice(1) }, [{ focus: 'board-manager-tab' }, { key: 'ArrowDown' }]),
  rail('drags down', {}, [...carry(0, [0, 40], [0, 80]), { up: true }, { wait: 300 }]),
  rail('drags above To Do', {}, [...carry(2, [0, -60], [0, -200]), { up: true }, { wait: 300 }]),
  rail('drags past Done', {}, [...carry(1, [0, 60], [20, 200]), { up: true }, { wait: 300 }]),
  rail('gives a drag up', {}, [...carry(0, [0, 80]), { key: 'Escape' }, { up: true }, { wait: 300 }]),
  rail('drags by the keyboard', {}, [
    { focus: grip(1) }, { key: ' ' }, { focus: 'board-manager-tab-all' }, { tabTo: grip(1) }, { key: ' ' }, { wait: 50 }, { key: 'ArrowDown' }, { wait: 300 }, { key: 'ArrowDown' }, { wait: 300 }, { key: ' ' }, { wait: 300 },
    { tabTo: grip(0) }, { key: ' ' }, { wait: 50 }, { key: 'ArrowDown' }, { wait: 300 }, { key: 'Escape' }, { wait: 300 },
  ]),
];

const set = (label: string, more: object = {}) => ({ label, changed: true, applicable: true, ...more });
const unset = (label = 'Default') => ({ label, changed: false, applicable: true });
const missing = (reason: string | undefined = 'Start an agent here is off.', label = '0') => ({ label, changed: false, applicable: false, reason });
const turned = (on: boolean) => ({ on, applicable: true, ariaLabel: 'Start an agent here' });
const noSwitch = (reason?: string) => ({ on: false, applicable: false, reason, ariaLabel: 'Start an agent here' });
const inColumn = (name: string, more: object = {}) => ({
  id: name.toLowerCase(), name, color: '#3b82f6', icon: null, role: null, dirty: false, autoSpawn: turned(true), agent: unset('Claude Code'), model: unset(), effort: unset(), permission: unset(), handoff: turned(false),
  session: unset('Continue'), oneAtATime: turned(false), onEnter: { ...unset('0'), reason: '' }, onTurnEnd: { ...unset('0'), reason: '' }, onExit: { ...unset('0'), reason: '' }, ...more,
});
const off = (reason: string) => ({
  agent: missing(reason, 'Claude Code'), model: missing(reason), effort: missing(reason), permission: missing(reason), handoff: noSwitch(reason), session: missing(reason), oneAtATime: noSwitch(reason),
});
const inColumns = [
  inColumn('To Do', { role: 'todo', icon: 'layers', autoSpawn: noSwitch('No sessions.'), ...off('No sessions.'), onTurnEnd: missing('Nothing runs at a turn end in To Do.') }),
  inColumn('Executing', {
    dirty: true, icon: 'code', agent: set('Codex'), model: set('Opus 5', { tip: 'opus is claude-opus-5', newer: 'Opus 5.1' }), effort: set('high'), permission: set('Accept Edits (a name that is too long)'), handoff: turned(true),
    session: set('Its own conversation'), isIsolated: true, oneAtATime: turned(true), onEnter: set('2', { reason: 'Notify, Script' }), onExit: set('1', { reason: 'Webhook' }),
  }),
  inColumn('Unknown', { name: '', icon: 'no-such-icon', role: 'planning', model: { ...unset('A model that is too long for its cell'), newer: 'Newer' } }), inColumn('Icon', { icon: 'no-such-icon', role: 'todo', color: '#ef4444' }),
  inColumn('Quiet', { autoSpawn: turned(false), ...off('Start an agent here is off.'), onTurnEnd: missing(undefined) }), inColumn('Done', { role: 'done', color: '#22c55e', autoSpawn: noSwitch('No sessions.'), ...off('No sessions.') }),
];
const cell = (state: string, index: number): Step[] => [{ moveOn: `css:[data-state="${state}"]@${index}` }, { wait: 500 }];
const overview = (name: string, rows: object[], steps: Step[] = [], more: Partial<Walk> = {}): Walk => small('columnsOverview', name, { rows }, steps, more);
const overviews: Walk[] = [
  overview('narrow', inColumns, [{ click: 'board-manager-overview-row@1' }, { click: 'css:[role="switch"]@1' }, ...cell('not-applicable', 0), ...cell('changed', 2)]),
  overview('wide', inColumns, [
    ...cell('changed', 2), ...cell('unchanged', 3), { moveOn: 'css:[data-overview-newer]' }, { wait: 500 }, { moveOn: 'css:[data-enter="2"] span' }, { wait: 500 }, { click: 'css:thead th@2' }, { click: 'board-manager-overview-row@4' },
  ], { width: 1500 }),
  overview('no columns', []),
];

const permissions = [
  { mode: 'plan', label: 'Plan (Read-Only)' }, { mode: 'dontAsk', label: "Don't Ask (Deny Unless Allowed)" }, { mode: 'default', label: 'Default (Allowlist)' },
  { mode: 'acceptEdits', label: 'Accept Edits' }, { mode: 'auto', label: 'Auto (Classifier)' }, { mode: 'bypassPermissions', label: 'Bypass (Unsafe)' },
];
const agents = [
  {
    name: 'claude', displayName: 'Claude Code', found: true, path: '/usr/bin/claude', version: '2.1.72', permissions, defaultPermission: 'acceptEdits',
    reportsTurnEnd: true, reportsUserMessages: true, supportsPlanAutoApproval: true,
    capabilities: { effortLevels: ['low', 'medium', 'high', 'xhigh', 'max'], supportsModelOverride: true, models: ['opus', 'sonnet', 'haiku'] },
  },
  {
    name: 'codex', displayName: 'Codex CLI', found: true, path: '/usr/bin/codex', version: '1.0.0',
    permissions: [{ mode: 'plan', label: 'Read Only' }, { mode: 'default', label: 'Ask for approval' }, { mode: 'acceptEdits', label: 'Workspace Write, Never Ask' }, { mode: 'bypassPermissions', label: 'Full Access' }],
    defaultPermission: 'default', reportsTurnEnd: true, reportsUserMessages: false,
  },
  { name: 'gemini', displayName: 'Gemini CLI', found: false, path: null, version: null, permissions: [], defaultPermission: 'acceptEdits' },
];
const inBoard = (column: string, position: number, given: object) => ({ ...given, swimlane_id: column, position, created_at: '2026-11-02T09:00:00.000Z', updated_at: '2026-11-02T09:00:00.000Z' });
const automations = [
  inBoard('executing', 0, row('Tell me', 'notify', 'enter', { title: 'Ready' })), inBoard('executing', 1, row('Install', 'run_script', 'enter', { script: 'npm ci' }, { enabled: false })),
  inBoard('executing', 0, row('Go on', 'move_to_column', 'turn_end', { targetColumn: 'Testing' }, { final_line: '*green*', max_runs: 1 })), inBoard('testing', 0, row('Ping', 'webhook', 'exit', { url: 'https://example.com' })),
];
const planning = lane('Planning', 1, { permission_mode: 'plan', plan_exit_target_id: 'executing', color: '#8b5cf6', icon: 'map' });
const review = lane('Code Review', 3, { color: '#f59e0b', icon: 'code', session_target: 'isolated', session_spawn_strategy: 'always_spawn_new', effort_override: 'high' });
const columns = [
  todo, planning, executing, review, lane('Testing', 4, { color: '#123abc', description: 'Runs the tests' }), lane('Merge', 5, { agent_override: 'codex', max_agents: 1, handoff_context: true }),
  lane('Done', 6, { role: 'done', auto_spawn: false, color: '#10b981' }),
];
const boardProfiles = [
  { id: 'simple', name: 'Simple', columns: { planning: { modelOverride: 'sonnet', planExitTarget: 'Testing' }, 'code review': { autoSpawn: false }, merge: { agentOverride: null, handoffContext: false } } },
  { id: 'empty', name: 'Empty', columns: {} },
];
const board: State = {
  projects: [project('one', 'Website', 0)], open: 'one', swimlanes: columns, automations, profiles: boardProfiles, agents, tasks: [], backlog: backlog.backlog,
};
const { profiles: _, ...unloaded } = board;
const taken: Answers = {
  'swimlanes.update': ok(executing), 'swimlanes.create': ok(lane('Made', 6)), 'swimlanes.delete': ok(null), 'swimlanes.reorder': ok(null), 'swimlanes.list': ok(columns), 'tasks.list': ok([]),
  'automations.list': ok(automations), 'automations.replaceForColumn': ok(null), 'boardConfig.getBoardProfiles': ok(boardProfiles), 'boardConfig.setBoardProfiles': ok(null), 'agents.list': ok(agents),
};
const manage = (name: string, initialColumnId: string | null, steps: Step[] = [], state: State = {}, answers: Answers = {}, more: Partial<Walk> = {}): Walk =>
  small('boardManager', name, { initialColumnId }, steps, { state: { ...board, ...state }, answers: { ...taken, ...answers }, ...more });
const to = (index: number): Step => ({ click: `board-manager-tab@${index}` });
const overviewTab: Step = { click: 'board-manager-tab-all' };
const save: Step[] = [{ click: 'board-manager-save' }, { wait: 300 }];
const cancel: Step[] = [{ click: 'board-manager-cancel' }, { wait: 300 }];
const nameField = 'board-manager-name';
const named = (length: number, name: string): Step[] => [{ focus: nameField }, { select: [0, length] }, { type: name }];
const removal: Step[] = [{ click: 'board-manager-delete' }, { wait: 300 }, { click: 'text:Remove' }, { wait: 300 }];
const pickOption = (field: string, option: string): Step[] => [{ click: field }, { wait: 200 }, { click: `${field}-option-${option}` }, { wait: 200 }];
const agentSwitch = 'css:[role="switch"][aria-label="Start an agent here"]';
const newColumn: Step = { click: 'board-manager-add-column' };
const profile = (action: string): Step => ({ click: `board-manager-profile-${action}` });
const useProfile = (id: string): Step => ({ choose: ['board-manager-profile-select', id] });
const nameProfile = (name: string): Step[] => [{ wait: 200 }, { type: name }, { click: 'profile-name-confirm' }, { wait: 300 }];

const managed: Walk[] = [
  manage('the overview', null, [
    { moveOn: 'board-manager-overview-row@4' }, { click: 'board-manager-overview-row@3' }, overviewTab, { key: 'Mod+PageDown' }, { key: 'Mod+PageDown' }, { key: 'Mod+PageUp' }, { key: 'Mod+PageUp' }, { key: 'Mod+PageUp' }, { key: 'Mod+PageDown' }, ...cancel,
  ]),
  manage('a column that is gone', 'gone'),
  manage('a plan column', 'planning', [{ moveOn: 'css:[aria-label="About Plan approval"]' }, { wait: 500 }, { moveOn: 'css:[aria-label="About After Plan Mode"]' }, { wait: 500 }, { moveOn: 'board-manager-delete' }, { wait: 500 }]),
  manage('every column', 'to do', [to(1), to(2), to(3), to(4), to(5), to(6)]),
  manage('nothing is loaded', 'executing', [{ wait: 50 }, overviewTab], { agents: [], automations: [], profiles: [], projects: [], open: 'none' }, { 'agents.list': late(50, agents) }),
  manage('nothing ever loads', 'planning', [overviewTab, to(5)], {}, { 'agents.list': refused('agent:list', 'It is gone.'), 'boardConfig.getBoardProfiles': refused('boardConfig:getBoardProfiles', 'It is gone.') }, { state: { ...unloaded, agents: [] } }),
  manage('a role from another version', 'gate', [to(1), to(0), overviewTab], { swimlanes: [...columns, lane('Gate', 7, { role: 'gate' })] }),
  manage('general', 'executing', [
    { focus: nameField }, { select: [9, 9] }, { type: ' now' }, { focus: 'board-manager-description' }, { type: 'What happens here, in a text that is so long that one row is not enough for it at any width of the dialog, nor are two of them, so it scrolls' },
    { click: 'css:[aria-label="Color #ef4444"]' }, { click: 'css:[aria-label="Custom color"]' }, { focus: 'css:[aria-label="Hex color value"]' }, { select: [0, 7] }, { type: '#12ab' }, { focus: nameField }, { focus: 'css:[aria-label="Hex color value"]' },
    { select: [0, 7] }, { type: '#12ABef' }, { focus: nameField }, { click: 'css:[aria-label="Color #10b981"]' }, to(3), to(2), overviewTab, ...save,
  ], {}, { 'swimlanes.update': ok({ ...executing, name: 'Executing now', color: '#10b981' }) }),
  manage('a color of its own', 'testing', [{ click: 'css:[aria-label="Custom color"]' }, to(2), to(4)]),
  manage('a blank description', 'testing', [{ focus: 'board-manager-description' }, { select: [0, 14] }, { type: '  ' }, ...save], {}, { 'swimlanes.update': ok({ ...columns[4], description: null }) }),
  manage('a blank name', 'executing', [
    ...named(9, ' '), to(3), ...save, { key: 'Escape' }, { wait: 300 }, { key: 'Escape' }, { wait: 300 }, { type: 'Doing' }, { key: 'Mod+s' }, { wait: 300 },
  ]),
  manage('an icon', 'executing', [
    { click: 'board-manager-icon' }, { wait: 400 }, { key: 'Mod+PageDown' }, { key: 'Escape' }, { wait: 300 }, { click: 'board-manager-icon' }, { wait: 400 }, { focus: 'css:input[placeholder="Search icons..."]' }, { type: 'rocket' }, { wait: 300 },
  ]),
  manage('the agent', 'executing', [
    ...pickOption('column-agent-override', 'claude'), { click: 'text:Reset' }, ...pickOption('column-permission-mode', 'bypassPermissions'), ...pickOption('column-agent-override', 'codex'), ...pickOption('column-permission-mode', 'default'),
    { click: 'text:Reset' }, { click: 'text:Reset' }, ...pickOption('column-effort-override', 'xhigh'), { focus: 'column-model-override' }, { wait: 200 }, { type: 'sonnet' }, { key: 'Enter' }, { wait: 200 }, { moveOn: 'text:Reset' }, { wait: 500 }, { click: 'text:Reset' }, { click: 'text:Reset' },
    ...save,
  ]),
  manage('defaults of the project', 'executing', [overviewTab], {
    projects: [project('one', 'Website', 0, { default_agent: 'claude', default_model: 'opus', default_effort: 'medium' })], permissionMode: 'plan', models: { claude: ['opus', 'claude-opus-5-5', 'claude-opus-4-1'] },
  }),
  manage('an agent that is gone', 'executing', [overviewTab], { swimlanes: [todo, lane('Executing', 1, { agent_override: 'other', permission_mode: 'plan', model_override: 'claude-opus-4-1' }), columns[6]], projects: [project('one', 'Website', 0, { default_agent: 'gone' })] }),
  manage('plan approval', 'planning', [
    { click: 'column-plan-approval-automatic' }, { click: 'plan-exit-target' }, { wait: 200 }, { click: 'plan-exit-target-option' }, { wait: 200 }, { click: 'plan-exit-target' }, { wait: 200 }, { click: 'plan-exit-target-option@3' }, { wait: 200 }, ...save,
  ], {}, { 'swimlanes.update': ok({ ...planning, plan_approval: 'automatic', plan_exit_target_id: 'testing' }) }),
  manage('an agent that cannot approve plans', 'planning', [{ moveOn: 'column-plan-approval-automatic' }, { wait: 500 }, { click: 'column-plan-approval-automatic' }, ...pickOption('column-agent-override', 'claude')], {
    swimlanes: [todo, lane('Planning', 1, { permission_mode: 'plan', agent_override: 'codex', plan_approval: 'automatic' }), executing, columns[6]],
  }),
  manage('no agent starts', 'executing', [{ click: agentSwitch }, overviewTab, to(2), { click: agentSwitch }, ...cancel]),
  manage('sessions', 'executing', [
    { moveOn: 'css:[aria-label="About Which conversation this column uses"]' }, { wait: 500 }, { key: 'Escape' }, { click: 'column-session-target-isolated' }, { click: 'css:[role="switch"][aria-label="Hand off context when the agent changes"]' }, { click: 'column-one-at-a-time' }, overviewTab, to(2),
    { click: 'column-one-at-a-time' }, ...save,
  ], {}, { 'swimlanes.update': ok({ ...executing, session_target: 'isolated', session_spawn_strategy: 'always_spawn_new', handoff_context: true }) }),
  manage('adds a column', 'planning', [newColumn, { wait: 50 }, { type: 'Made' }, { click: 'column-automation-add' }, { wait: 200 }, { click: 'column-automation-picker-type' }, { wait: 300 }, { key: 'Escape' }, { wait: 300 }, ...save, overviewTab], {}, {
    'swimlanes.list': ok([...columns, lane('Made', 6)]),
  }),
  manage('adds two and takes one back', 'planning', [newColumn, { wait: 50 }, newColumn, { wait: 50 }, { type: ' ' }, overviewTab, ...save, { click: 'board-manager-delete' }, ...cancel, { click: 'text:Discard' }]),
  manage('adds with no Done', null, [newColumn, { wait: 50 }, ...save], { swimlanes: columns.slice(0, 3) }),
  manage('removes a column', 'planning', [
    { click: 'board-manager-delete' }, { wait: 300 }, { key: 'Mod+PageDown' }, { key: 'Escape' }, { wait: 300 }, ...removal, { key: 'Escape' }, { wait: 300 }, { click: 'text:Keep editing' }, { wait: 300 }, ...save,
  ]),
  manage('removes the last one', 'other', [...removal, ...cancel], { swimlanes: [...columns, lane('Other', 7)] }),
  manage('removes a column a profile names', 'planning', [...removal, useProfile('simple'), to(1), ...pickOption('column-effort-override', 'low'), ...save]),
  manage('refuses to remove', 'planning', [{ click: 'board-manager-delete' }, to(2), { click: 'board-manager-delete' }], { tasks: [{ id: 'a', swimlane_id: 'planning' }, { id: 'b', swimlane_id: 'planning' }, { id: 'c', swimlane_id: 'executing' }] }),
  manage('refuses once a task came', 'planning', [{ click: 'board-manager-delete' }, { wait: 300 }, { set: { tasks: [{ id: 'a', swimlane_id: 'planning' }] } }, { click: 'text:Remove' }, { wait: 300 }]),
  manage('removes one with no name', 'planning', [...named(8, ' '), { moveOn: 'board-manager-delete' }, { wait: 500 }, ...removal, ...cancel]),
  manage('asks before it closes', 'planning', [
    ...named(8, 'Plans'), to(2), ...named(9, 'Doing'), { click: 'column-automation-enabled@2' }, to(3), ...named(11, ' '), to(4), { click: 'column-automation-delete' }, { click: 'css:[data-base-dialog]' }, { wait: 300 }, { key: 'Escape' }, { wait: 300 }, ...cancel, { click: 'text:Discard' },
  ]),
  manage('closes at once', 'planning', [{ click: 'css:[data-base-dialog]' }, { key: 'Escape' }, { click: 'css:[aria-label="Close"]' }]),
  manage('fills the window', 'planning', [{ click: 'dialog-maximize' }, { wait: 300 }, to(2), { key: 'Mod+Shift+M' }, { wait: 300 }, { doubleClick: 'css:[data-testid="board-manager-dialog"] h3' }, { wait: 300 }]),
  manage('moves a column', 'planning', [...carry(1, [0, 60], [0, 90]), { up: true }, { wait: 300 }, overviewTab, ...cancel, { click: 'text:Keep editing' }, { wait: 300 }, ...save]),
  manage('moving is refused', 'planning', [...carry(1, [0, 60], [0, 90]), { up: true }, { wait: 300 }, ...save], {}, { 'swimlanes.reorder': refused('swimlane:reorder', 'The disk is full.') }),
  manage('the store changes meanwhile', 'executing', [
    ...named(9, 'Doing'), { set: { swimlanes: [...columns.slice(0, 5), lane('Merge', 5, { color: '#ef4444' }), lane('Fresh', 6), lane('Done', 7, { role: 'done', auto_spawn: false })] } }, { set: { automations: automations.slice(1) } }, { set: { profiles: [boardProfiles[1]] } },
    { set: { swimlanes: columns.filter(({ id }) => id !== 'planning') } }, to(1), ...removal, { set: { swimlanes: columns } }, { set: { swimlanes: columns.filter(({ id }) => id !== 'code review') } },
  ]),
  manage('the column that shows goes', 'planning', [{ set: { swimlanes: columns.filter(({ id }) => id !== 'planning') } }]),
  manage('a profile', 'planning', [
    useProfile('simple'), { moveOn: 'board-manager-active-profile-pill' }, { wait: 500 }, overviewTab, to(3), { click: agentSwitch }, to(1), { click: 'text:Reset' }, ...pickOption('column-effort-override', 'low'), to(2), { click: 'column-session-target-isolated' }, overviewTab, useProfile(''),
    useProfile('simple'), ...cancel, { click: 'text:Keep editing' }, { wait: 300 }, ...save,
  ]),
  manage('a new profile', 'executing', [
    profile('new'), { wait: 200 }, { key: 'Escape' }, { wait: 300 }, profile('new'), ...nameProfile('simple'), { focus: 'profile-name-input' }, { type: ' two' }, { click: 'profile-name-confirm' }, { wait: 300 }, ...pickOption('column-effort-override', 'low'), profile('duplicate'), { wait: 200 }, { click: 'profile-name-confirm' }, { wait: 300 },
    profile('rename'), { wait: 200 }, { select: [0, 15] }, { type: 'Third' }, { click: 'profile-name-confirm' }, { wait: 300 }, ...save,
  ]),
  manage('a profile goes', 'executing', [useProfile('empty'), profile('delete'), ...cancel, { click: 'text:Keep editing' }, { wait: 300 }, ...save]),
  manage('profiles are refused', 'executing', [...named(9, 'Doing'), useProfile('simple'), profile('delete'), ...save], {}, { 'boardConfig.setBoardProfiles': refused('boardConfig:setBoardProfiles', 'The file is locked') }),
  manage('automations', 'executing', [
    { click: 'column-automation-enabled@2' }, { click: 'column-automation-edit' }, { wait: 300 }, { key: 'Mod+PageDown' }, { key: 'Escape' }, { wait: 300 }, { click: 'column-automation-edit' }, { wait: 300 }, { focus: 'edit-automation-name' }, { select: [0, 7] }, { type: 'Tell us' }, done, { wait: 300 },
    { click: 'column-automation-delete@1' }, { click: 'column-automation-add@1' }, { wait: 200 }, { click: 'column-automation-picker-copy' }, { wait: 200 }, { click: 'column-automation-add' }, { wait: 200 }, { click: 'column-automation-picker-type@1' }, { wait: 300 }, done, { wait: 300 }, overviewTab, ...cancel, { click: 'text:Keep editing' }, { wait: 300 },
  ]),
  manage('saves automations', 'executing', [{ click: 'column-automation-enabled@2' }, to(4), ...named(7, 'Tests'), { click: 'column-automation-delete' }, ...save], {}, { 'swimlanes.update': ok({ ...columns[4], name: 'Tests' }) }),
  manage('automations are refused', 'executing', [...named(9, 'Doing'), { click: 'column-automation-delete@1' }, ...save], {}, { 'automations.replaceForColumn': refused('automation:replaceForColumn', 'The column is gone.') }),
  manage('the first message', 'executing', [
    { click: 'column-first-message-enabled' }, { click: 'column-first-message-enabled' }, { click: 'column-first-message-edit' }, { wait: 300 }, { key: 'Mod+PageDown' }, { key: 'Mod+PageUp' }, { key: 'Escape' }, { wait: 300 },
  ]),
  manage('the first message over changes', 'executing', [...named(9, 'Doing'), { click: 'column-first-message-edit' }, { wait: 300 }, { key: 'Escape' }, { wait: 300 }, { click: 'text:Keep editing' }, { wait: 300 }]),
  manage('a first message of its own', 'executing', [{ click: 'column-first-message-reset' }, { click: 'column-first-message-edit' }, { wait: 300 }, { click: 'first-message-done' }, { wait: 300 }, ...save], {
    swimlanes: [todo, { ...executing, position: 1, first_message: 'Go {{title}}', first_message_condition: 'Clean' }, columns[6]],
  }),
  manage('saving takes a while', 'executing', [...named(9, 'Doing'), { click: 'board-manager-save' }, { click: 'board-manager-cancel' }, { key: 'Escape' }, { key: 'Mod+s' }, { wait: 400 }], {}, { 'swimlanes.update': late(300, { ...executing, name: 'Doing' }) }),
  manage('an update is refused', 'executing', [...named(9, 'Doing'), newColumn, { wait: 50 }, ...save, { answers: { 'swimlanes.update': ok({ ...executing, name: 'Doing' }) } }, ...save], {}, { 'swimlanes.update': refused('swimlane:update', 'The name is taken.') }),
  manage('a removal is refused', 'planning', [...removal, ...named(9, 'Doing'), ...save], {}, { 'swimlanes.delete': refused('swimlane:delete', 'It has tasks.') }),
  manage('a new column is refused', 'planning', [newColumn, { wait: 50 }, newColumn, { wait: 50 }, ...save], {}, { 'swimlanes.create': { error: '' } }),
  manage('all at once', 'planning', [
    ...removal, ...named(9, 'Doing'), { click: 'column-automation-delete@1' }, newColumn, { wait: 50 }, { type: 'Made' }, ...carry(1, [0, 60], [0, 90]), { up: true }, { wait: 300 }, useProfile('empty'), profile('delete'), ...cancel, { click: 'text:Keep editing' }, { wait: 300 }, ...save,
  ]),
];

const nothingYet = Object.fromEntries([
  'agent', 'session_id', 'worktree_path', 'worktree_folder', 'worktree_skip_reason', 'branch_name', 'pr_number', 'pr_url', 'pr_state', 'pr_merge_readiness', 'pr_head_sha', 'pr_head_branch',
  'pr_head_repository', 'pr_maintainer_can_push', 'pr_head_local_sha', 'head_sha', 'pushed_branch', 'external_id', 'external_source', 'external_url', 'base_branch', 'resolved_base_branch',
  'use_worktree', 'model_override', 'effort_override', 'agent_override', 'permission_mode', 'auto_command', 'auto_command_state', 'auto_command_text', 'auto_command_error', 'auto_command_at',
  'detail_view_state', 'profile_id', 'workflow_id', 'workflow_project_id', 'route_start_swimlane_id', 'route_last_swimlane_id', 'canvas_x', 'canvas_y', 'plan_approval',
].map((name) => [name, null]));
const finished = (id: string, number: number, title: string, archivedAt: string | null, more: object = {}) => ({
  id, display_id: number, title, description: '', swimlane_id: 'done', position: 0, issue_links: [], artifacts: [], labels: [], priority: 0, run_mode: 'column_settings', automations_disabled: false,
  skipped_swimlane_ids: [], wait_swimlane_ids: [], attachment_count: 0, created_at: '2020-02-01T09:00:00.000Z', updated_at: '2020-02-01T09:00:00.000Z', archived_at: archivedAt, ...nothingYet, ...more,
});
// Years away, so that a day between two recordings changes no text. The last one is not over yet, so it has no dot.
const archive = [
  finished('login', 11, 'Fix the login form', '2024-05-02T09:00:00.000Z', { description: 'It loses the password when the page loads again.' }),
  finished('docs', 12, 'write the docs', '2023-05-02T09:00:00.000Z'),
  finished('tests', 13, 'Tidy the tests, whose title is much too long to stand in one line of the list beside the numbers of its sessions and is cut', '2022-05-02T09:00:00.000Z'),
  finished('kept', 14, 'Alpha release', null, { description: 'Never got a time' }),
  finished('later', 15, 'Beta release', '2031-05-02T09:00:00.000Z'),
];
const summary = (id: string, more: object = {}) => ({
  sessionId: `session-${id}`, totalCostUsd: 0, designAgentCostUsd: 0, totalInputTokens: 0, totalOutputTokens: 0, modelDisplayName: '', durationMs: 0, toolCallCount: 0, compactionCount: 0, linesAdded: 0,
  linesRemoved: 0, filesChanged: 0, taskCreatedAt: '2020-02-01T09:00:00.000Z', startedAt: '2020-02-01T09:00:00.000Z', exitedAt: null, exitCode: null, toolBreakdown: [], ...more,
});
const tool = (toolName: string, callCount: number, interruptedCount = 0) => ({ toolName, callCount, totalDurationMs: 0, interruptedCount });
const summaries = {
  login: summary('login', { totalCostUsd: 1.234, totalInputTokens: 12345, totalOutputTokens: 999, durationMs: 3_725_000, toolCallCount: 9, toolBreakdown: [tool('Read', 2), tool('Bash', 5, 1), tool('Edit', 1)], filesChanged: 3, linesAdded: 120, linesRemoved: 7 }),
  docs: summary('docs', { totalCostUsd: 0.004, totalOutputTokens: 1_500_000, durationMs: 59_000, toolCallCount: 1, filesChanged: 1, linesRemoved: 2 }),
  tests: summary('tests'),
};
const held: State = { projects: [project('one', 'Website', 0), project('two', 'Kiosk app', 1)], open: 'one', swimlanes: columns, tasks: [], archivedTasks: archive, archivedTotalCount: archive.length, archivedFullyLoaded: true };
const kept: Answers = {
  'sessions.listSummaries': ok(summaries), 'tasks.listArchived': ok(archive), 'tasks.listArchivedPreview': ok({ totalCount: archive.length, tasks: archive, olderLabelCounts: [] }), 'tasks.list': ok([]),
  'tasks.delete': ok(null), 'tasks.unarchive': ok(archive[0]), 'tasks.bulkUnarchive': ok(null), 'tasks.bulkDelete': ok({ deleted: 2, failures: [] }), 'swimlanes.list': ok(columns),
};
/** A real answer to these never comes before the page has drawn what it shows at once. */
const takes: Record<string, number> = { 'tasks.unarchive': 100, 'tasks.bulkUnarchive': 100, 'tasks.delete': 100, 'tasks.bulkDelete': 100, 'tasks.list': 20, 'tasks.listArchived': 20, 'tasks.listArchivedPreview': 20 };
const timed = (answers: Answers): Answers => Object.fromEntries(Object.entries(answers).map(([name, answer]) => [name, takes[name] ? { after: takes[name], ...answer } : answer]));
const look = (name: string, steps: Step[] = [], state: State = {}, answers: Answers = {}, more: Partial<Walk> = {}): Walk =>
  small('completedTasks', name, {}, steps, { state: { ...held, ...state }, answers: timed({ ...kept, ...answers }), ...more });
const head = (key: string): Step => ({ click: `css:th[data-column-key="${key}"]` });
const find = 'completed-tasks-search';
const box = (index: number): Step => ({ click: `completed-task-checkbox@${index}` });
const choice = (index: number): Step => ({ click: `css:[data-testid="restore-popover"] button@${index}` });
const settled: Step = { wait: 300 };
// Rows at the end are measured only there, and each one that is higher than was guessed moves the end on.
const toEnd: Step[] = [{ scroll: ['css:[data-testid="completed-tasks-dialog"] .overflow-auto', 99999] }, { wait: 1200 }];
const two: Step[] = [box(0), box(2)];
const deletesTwo: Step[] = [...two, { click: 'bulk-delete-btn' }, settled, { click: 'text:Delete 2 tasks' }, settled];
const noProject = { error: "Error invoking remote method 'task:bulkDelete': Error: No project is currently open" };
const longArchive = Array.from({ length: 60 }, (_, index) => finished(`task-${index}`, 100 + index, `Finished task ${index}`, `20${String(24 - (index % 5)).padStart(2, '0')}-0${1 + (index % 9)}-02T09:00:00.000Z`));

const completed: Walk[] = [
  look('sorts', ['title', 'title', 'title', 'cost', 'duration', 'tokens', 'tools', 'files', 'lines', 'completed', 'completed', 'select', 'actions'].map(head)),
  look('nothing finished', [{ click: 'select-all-checkbox' }, { focus: find }, { type: 'word' }], { archivedTasks: [], archivedTotalCount: 0 }, { 'tasks.listArchived': ok([]) }),
  look('one task and no numbers', [{ click: 'completed-task-row' }, { click: 'bulk-delete-btn' }, settled, { click: 'text:Delete 1 task' }, settled], { archivedTasks: [archive[1]], archivedTotalCount: 1 }, { 'sessions.listSummaries': { error: 'The index is closed' } }),
  look('searches', [
    { focus: find }, { type: 'FIX' }, { type: 'password' }, { type: ' release' }, { type: '   ' }, { type: 'nothing like it' }, { click: 'select-all-checkbox' }, { focus: find }, { type: '' }, { key: 'Escape' },
  ]),
  look('selects', [
    { click: 'completed-task-row@1' }, box(3), { click: 'completed-task-row@1' }, { click: 'select-all-checkbox' }, { click: 'select-all-checkbox' }, { focus: find }, { type: 'release' }, { click: 'select-all-checkbox' },
    { focus: find }, { type: '' }, box(3), { click: 'select-all-checkbox' }, box(1),
  ]),
  look('tips', [
    { moveOn: 'view-task-btn' }, { wait: 500 }, { moveOn: 'restore-task-btn' }, { wait: 500 }, { moveOn: 'delete-task-btn' }, { wait: 500 }, { moveOn: 'css:[data-row-id="login"] td:nth-child(6) span' }, { wait: 500 },
    { moveOn: 'css:[data-row-id="docs"] td:nth-child(6) span' }, { wait: 500 }, { moveOn: 'css:[data-row-id="docs"] .rounded-full' }, { wait: 500 }, { moveOn: 'css:th[data-column-key="cost"]' }, { wait: 500 },
  ]),
  look('opens a task', [{ click: 'view-task-btn@1' }]),
  look('puts a task back', [
    { click: 'restore-task-btn@1' }, settled, { key: 'Escape' }, settled, { click: 'restore-task-btn@1' }, settled, { press: 'page' }, settled, { click: 'restore-task-btn@1' }, settled, { click: 'restore-task-btn@2' }, settled,
    { press: 'css:[data-testid="restore-popover"] div' }, choice(1), settled,
  ]),
  look('a restore is refused', [box(1), { click: 'restore-task-btn@1' }, settled, choice(1), settled], {}, { 'tasks.unarchive': refused('task:unarchive', 'The branch is gone.') }),
  look('restores a task that is gone', [{ click: 'restore-task-btn@1' }, settled, { set: { archivedTasks: [archive[1]] } }, settled]),
  look('menu of a row', [
    { rightClick: 'completed-task-row@1' }, settled, { key: 'Escape' }, { rightClick: 'completed-task-row@2' }, { press: 'page' }, { rightClick: 'completed-task-row@1' }, { click: 'archived-context-open-task' },
    { rightClick: 'completed-task-row@1' }, { click: 'archived-context-view-conversation' }, { rightClick: 'completed-task-row@2' }, { click: 'archived-context-show-changes' },
  ]),
  look('restores and deletes from the menu', [
    { rightClick: 'completed-task-row@1' }, { click: 'archived-context-restore-to' }, settled, { rightClick: 'completed-task-row@1' }, { click: 'archived-context-delete-task' }, settled, { click: 'text:Delete' }, settled,
  ]),
  look('deletes a task', [
    box(1), { click: 'delete-task-btn@1' }, settled, { click: 'text:Cancel' }, settled, { click: 'delete-task-btn@1' }, settled, { key: 'Enter' }, { key: 'Escape' }, settled, { click: 'delete-task-btn@1' }, settled,
    { click: "text:Don't ask again" }, { click: 'text:Delete@1' }, settled, { click: 'delete-task-btn' }, settled,
  ]),
  look('a deletion is refused', [{ click: 'delete-task-btn' }, settled, { click: 'text:Delete' }, settled], {}, { 'tasks.delete': refused('task:delete', 'The disk is full.') }),
  look('puts several back', [
    ...two, { click: 'bulk-restore-btn' }, settled, { key: 'Escape' }, settled, { click: 'bulk-restore-btn' }, settled, { press: 'page' }, settled, { click: 'bulk-restore-btn' }, settled, choice(2), settled,
  ]),
  look('puts back only what is still there', [...two, { set: { archivedTasks: archive.slice(1) } }, { click: 'bulk-restore-btn' }, settled, choice(1), settled]),
  look('several cannot be put back', [...two, { click: 'bulk-restore-btn' }, settled, choice(1), settled], {}, { 'tasks.bulkUnarchive': refused('task:bulkUnarchive', 'The disk is full.') }),
  look('deletes several', [...two, { click: 'bulk-delete-btn' }, settled, { click: 'text:Cancel' }, settled, { click: 'bulk-delete-btn' }, settled, { click: "text:Don't ask again" }, { click: 'text:Delete 2 tasks' }, settled, box(0), { click: 'bulk-delete-btn' }, settled]),
  look('deletes without a question', [...two, { click: 'bulk-delete-btn' }, settled, { click: 'delete-task-btn' }, settled], { skipDeleteConfirm: true }),
  look('some worktrees remain', deletesTwo, {}, { 'tasks.bulkDelete': ok({ deleted: 1, failures: [{ id: 'login', error: 'EBUSY' }] }) }),
  look('several cannot be deleted', deletesTwo, {}, { 'tasks.bulkDelete': noProject }),
  look('a long deletion', [
    ...deletesTwo.slice(0, -1), { wait: 50 }, { set: { bulkDeleteProgress: { completed: 1, total: 2, failures: [] } } }, box(0), { set: { bulkDeleteProgress: { completed: 2, total: 2, failures: [{ id: 'login', error: 'EBUSY' }] } } }, { wait: 600 },
  ], {}, { 'tasks.bulkDelete': late(500, { deleted: 2, failures: [] }) }),
  look('loads the rest', [box(0), { wait: 200 }, { wait: 300 }], { archivedTasks: archive.slice(0, 2), archivedFullyLoaded: false }, { 'tasks.listArchived': late(400, archive) }),
  look('the rest does not load', [{ wait: 100 }, { set: { open: 'two' } }, { wait: 300 }], { archivedTasks: archive.slice(0, 2), archivedFullyLoaded: false }, { 'tasks.listArchived': { error: 'The disk is full', after: 80 } }),
  look('a long list', [
    { wait: 100 }, { scroll: ['css:[data-testid="completed-tasks-dialog"] .overflow-auto', 900] }, { wait: 200 }, box(5), ...toEnd, ...toEnd, ...toEnd,
    { click: 'select-all-checkbox' }, { focus: find }, { type: 'task 5' }, { wait: 200 }, { click: 'completed-task-row@2' },
  ], { archivedTasks: longArchive, archivedTotalCount: 60 }, { 'tasks.listArchived': ok(longArchive), 'sessions.listSummaries': ok({}) }, { moves: true }),
  look('closes', [{ key: 'Escape' }, { press: 'completed-tasks-dialog' }, { press: 'page' }]),
];

export const walks: Walk[] = [...completed, ...managed, ...rails, ...overviews, ...parts, ...dialogs, ...conditions, ...messages, ...panes, ...pickers, ...shown, ...search, ...menus, ...activity, ...drags];
