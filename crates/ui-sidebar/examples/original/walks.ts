// What `scripts/port-walk.ts` goes through, in the original and in the port, with the clicks, keys and drags of the
// tests in `tests/ui/`.
import type { Answers, State, Step, Walk } from '../../../../scripts/port-walk';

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
    { focus: 'patterns-line' }, { select: [3, 4] }, { pasteText: 'no break' }, { pasteText: 'x\r\n\u{1f600}y\rz' }, { click: 'insert' }, { pasteText: '\n' },
  ]),
  small('patterns', 'the caret after a key', { value: 'Ready for *' }, [
    { click: 'insert' }, { click: 'insert' }, { focus: 'patterns-line' }, { select: [5, 6] }, { key: 'Enter' }, { keyUp: 'Enter' }, { click: 'insert' }, { click: 'insert' },
    { select: [2, 2] }, { click: 'insert' }, { key: 'ArrowUp' }, { click: 'insert' }, { focus: 'patterns-line@1' }, { key: 'ArrowUp' }, { keyUp: 'ArrowUp' }, { click: 'insert' },
  ]),
  small('patterns', 'off', { value: 'a\nb', disabled: true, tip: true }),
];

export const walks: Walk[] = [...parts, ...shown, ...search, ...menus, ...activity, ...drags];
