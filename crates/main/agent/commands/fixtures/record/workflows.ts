// The commands about workflows. What each asks of the workflows is in the log, and what those answer is made up here.
// Their answers name boards since 0.74.0, so `newer/record.ts` records them.
import { EXECUTING, row, scenarios, session, task, type Step, type Values, type World } from './world';

const flow = (id: string, title: string, values: Values = {}) => row('workflows', { id, title, state: 'draft', created_at: 'w', ...values });
const RUN_SETTINGS = { base_branch: null, use_worktree: null, run_mode: 'column_settings', profile_id: null, agent_override: null, model_override: null, effort_override: null, permission_mode: null };

/** A task of a workflow as the original's `readWorkflow` gives it. */
const view = (key: string, { defaultRouteGates, ...values }: Values = {}) => ({
  key, taskId: null, displayId: null, projectId: 'a', otherProject: null, boardName: null, title: `Task ${key}`, column: 'To Do', place: 'planned', route: ['Planning', 'Executing'],
  wait: [], boardWait: [], planWait: [], ...(defaultRouteGates ? { defaultRouteGates } : {}), waitsFor: [], runSettings: RUN_SETTINGS, profileName: null, stalled: null, planApproval: null, ownPlanApproval: null, ...values,
});
const onBoard = (id: string, displayId: number, values: Values = {}) => view(`#${displayId}`, { taskId: id, displayId, place: 'todo', ...values });
const approval = (values: Values = {}) => ({ set: null, value: 'review', columnValue: 'review', canApprove: true, column: { name: 'Planning', boardName: 'a' }, agentName: null, waitingAgentName: null, passed: false, ...values });
const GATES = [{ column: 'Code Review', purpose: 'Read the change' }, { column: 'Testing', purpose: 'Try it!' }];

const draftTask = (key: string) => ({
  key, title: key, description: '', project_id: null, existing_task_id: null, route_start_swimlane_id: null, route_last_swimlane_id: null, skipped_swimlane_ids: [], wait_swimlane_ids: [],
  labels: [], priority: 0, canvas_x: null, canvas_y: null, plan_approval: null, ...RUN_SETTINGS,
});
const draft = (...keys: string[]) => ({ tasks: keys.map(draftTask), links: keys.slice(1).map((blocked, index) => ({ blocker: keys[index], blocked })) });

const BOARD: World = {
  rows: { a: [
    task('t1', 4), task('t2', 5, { swimlane_id: EXECUTING }), task('task-long-id', 6), session('s1', 't1'),
    flow('w1', 'Ship "it"'), flow('w2', 'Run É', { state: 'running', revision: 3, started_at: 'x' }), flow('w3', 'Twin', { state: 'paused', paused_at: 'p' }), flow('w4', 'twin', { state: 'running' }), flow('w5', 'Old', { state: 'finished', finished_at: 'f' }),
  ] },
  priorities: ['None', 'Low', 'High'].map((label) => ({ label, color: '#000000' })),
};
const refused = (call: string): World => ({ flowFails: { [call]: { refused: `No ${call}.` } } });
const failed = (call: string): World => ({ flowFails: { [call]: { failed: `Broken ${call}.` } } });
/** Every way a call can fail, and then a world where none does. */
const failing = (command: string, params: Values, ...calls: string[]): Step[] => [
  [command, params, { notReady: true }], [command, params, { notReady: false, ...refused(calls[0]) }],
  ...calls.map((call): Step => [command, params, failed(call)]), [command, params, { flowFails: {} }],
];
/** What every command does with the name of a workflow. */
const naming = (command: string, more: Values = {}): Step[] => [{}, { workflow: '' }, { workflow: 5 }, { workflow: 'nope' }, { workflow: 'twin' }].map((params) => [command, { ...more, ...params }]);
const each = (command: string, base: Values, more: Values[]): Step[] => more.map((params) => [command, { ...base, ...params }]);

const reading = scenarios([
  [{}, [['list_workflows'], ['list_workflows', { includeFinished: true }], ['list_workflows', { includeFinished: 'yes' }, { notReady: true }]]],
  [{ rows: { a: [flow('w5', 'Old', { state: 'finished', finished_at: 'f' })] } }, [['list_workflows'], ['list_workflows', { includeFinished: true }], ['list_workflows', { includeFinished: 1 }]]],
  [{ ...BOARD, flow: {
    tasks: {
      w1: [view('one', { planApproval: approval(), waitsFor: ['two'], defaultRouteGates: GATES }), view('two', { otherProject: 'Site', projectId: 'b', wait: ['Executing'], boardWait: ['Code Review'], planWait: ['Planning'] })],
      w2: [onBoard('t1', 4, { place: 'done', column: 'Done' }), onBoard('t2', 5, { place: 'working', column: 'Executing', stalled: 'It waits for its plan.' }), onBoard('t3', 6)],
    },
    summary: { w2: { inProgressCount: 1, pausedTasks: [{ taskId: 't2', displayId: 5, columnName: 'Executing', suspendedBy: 'user', pausedAt: null }] } },
  } }, [
    ['list_workflows', { includeFinished: true }], ['list_workflows', { includeFinished: null }], ...failing('list_workflows', {}, 'read', 'summarize'),
    ...naming('get_workflow'), ...['w1', ' w1 ', 'ship "it"', 'w2', 'run é', 'w3', 'w5'].map((workflow): Step => ['get_workflow', { workflow }]), ...failing('get_workflow', { workflow: 'w2' }, 'read', 'summarize'),
  ]],
]);

const save = (params: Values, changes?: World): Step => ['save_workflow', { tasks: [], ...params }, changes];
const entry = (values: Values, changes?: World): Step => save({ tasks: [{ key: 'one', title: 'One', ...values }] }, changes);
const TEXTS = ['project', 'description', 'existingTask', 'routeStart', 'routeLast', 'modelOverride', 'effortOverride', 'baseBranch', 'runMode', 'profile', 'agentOverride', 'permissionMode'];
const FULL = {
  key: ' one ', title: 'One', description: 'Do É 😀', project: 'Site', existingTask: '#4', routeStart: 'Planning', routeLast: 'Testing', skip: ['Merge'], wait: ['code review '], labels: ['bug', { name: 'ui', color: '#AABBCC' }, { name: 'docs' }], priority: 2,
  baseBranch: 'main', useWorktree: false, runMode: 'agent_override', profile: 'Fast', agentOverride: 'claude', modelOverride: 'Opus 5.6', effortOverride: 'High', permissionMode: 'plan', planApproval: 'auto',
};
const saving = scenarios([
  [{ ...BOARD, flow: { create: { revision: 1, draft: draft('one') }, save: { title: 'Shipped', revision: 7, draft: draft('one', 'two', 'three') }, tasks: {} } }, [
    ['save_workflow', {}, { notReady: true }], ['save_workflow', {}, { notReady: false }], ...[null, 'x', {}, 5].map((tasks) => save({ tasks })), save({}), save({ workflow: null, title: 'New', brief: 'Why' }), save({ title: '', brief: '' }), save({ title: 5 }), save({ brief: [] }), save({ workflow: 5 }),
    save({ workflow: 'w1' }), save({ workflow: ' ship "IT" ', title: 'Shipped', brief: 'Left out', revision: 6 }), save({ workflow: 'nope' }), save({ workflow: 'twin', tasks: [{}] }),
    ...['6', 1.5, true, 2, 2.0, -1, 0].map((revision) => save({ workflow: 'w1', revision })), save({ revision: 4 }), save({ planApproval: 'auto' }), save({ planApproval: null }), save({ planApproval: '' }),
    ...[null, 'x', {}, [null], ['x'], [5], [[]], [{}], [{ blocker: 'one', blocked: 'two' }, { blocker: 5, blocked: null }]].map((links) => save({ links })),
    ...[null, 'x', 5, []].map((only) => save({ tasks: [{ key: 'one' }, only] })), save({ tasks: [{}, { key: 5, title: 5 }] }), save({ tasks: [FULL, { key: 'two', title: 'Two' }], links: [{ blocker: 'one', blocked: 'two' }] }),
    ...TEXTS.flatMap((name) => [entry({ [name]: 5 }), entry({ [name]: '' }), entry({ [name]: null })]),
    ...[-1, 1.5, '1', true, 0, null, 2, 3, 2.0].map((priority) => entry({ priority })), entry({ priority: 9, project: ' ' }), entry({ priority: 9, project: 'Site' }), entry({ priority: 9, project: 'Site' }, { flow: { project: 'b', create: { draft: draft('one') } } }), entry({ priority: 1, project: 'Site' }, refused('project')), entry({ priority: 9 }, { flowFails: {}, priorities: [] }),
    ...['skip', 'wait'].flatMap((name) => ['x', [5], [], ['A', ' b'], [null], null].map((value) => entry({ [name]: value }))),
    ...['x', {}, [5], [null], [[]], [{}], [{ name: '' }], [{ name: 5 }], [{ name: 'a', color: null }], [{ name: 'a', color: 'red' }], [{ name: 'a', color: '#abc' }], [{ name: 'a', color: '#abcdef' }], [''], [' a ', 'a'], [], null].map((labels) => entry({ labels })),
    save({ tasks: [{ key: 'one', labels: [{ name: 'z', color: '#111111' }, { name: 'a', color: '#222222' }] }, { key: 'two', labels: [{ name: 'z', color: '#333333' }, { name: '7', color: '#444444' }] }] }),
    ...['yes', 1, true, false, null].map((useWorktree) => entry({ useWorktree })), ...['column_settings', 'agent_override', 'x'].map((runMode) => entry({ runMode })), ...['plan', 'dontAsk', 'default', 'acceptEdits', 'auto', 'bypassPermissions', 'x'].map((permissionMode) => entry({ permissionMode })),
    ...['review', 'auto', 'column', 'x', '', 5, null].map((planApproval) => entry({ planApproval })), ...['opus', 'claude opus 5.6', ' Sonnet 5.6 ', 'gpt-5'].map((modelOverride) => entry({ modelOverride })), ...['XHigh', 'max', 'odd one'].map((effortOverride) => entry({ effortOverride })),
    entry({ skip: 'x', labels: 'x', description: 5 }), entry({ useWorktree: 1, planApproval: 'x', runMode: 'x' }),
  ]],
  [{ ...BOARD, flow: { create: { revision: 1, draft: draft('one', 'two') }, tasks: {} } }, [
    save({ tasks: [{ ...FULL, planApproval: 'automatic' }, { key: 'two', title: 'Two', planApproval: 'manual' }], links: [{ blocker: 'one', blocked: 'two' }] }), save({ tasks: [{ ...FULL, planApproval: 'manual', project: null, priority: 0 }] }),
  ]],
  [{ ...BOARD, flow: { create: { draft: draft('one', 'two') }, tasks: { w1: [
    view('one', { planApproval: approval(), boardWait: ['Code Review', 'Merge'], wait: ['Executing'], defaultRouteGates: GATES }), view('two', { planApproval: approval({ value: 'auto', columnValue: 'auto' }), planWait: ['Planning'], otherProject: 'Site', defaultRouteGates: GATES.slice(1) }),
  ] } } }, [
    save({ tasks: [{ key: ' one ', wait: [' code review ', 'MERGE', 'other'] }, { key: 'gone', wait: ['x'] }] }), save({ tasks: [{ key: 'one' }, { key: 'one', wait: ['Merge'] }] }), save({}, failed('read')), save({}, refused('read')),
    ...failing('save_workflow', { tasks: [] }, 'check-models', 'create'), ...failing('save_workflow', { tasks: [], workflow: 'w1' }, 'check-models', 'save'),
  ]],
  // The colors of a plan that is refused are not kept.
  [{ ...BOARD, flow: { create: { revision: 1, draft: draft('one') }, tasks: {} } }, [
    ...[refused('create'), failed('check-models'), { flowFails: {} }].map((world) => entry({ labels: [{ name: 'z', color: '#111111' }] }, world)),
  ]],
]);

const reset = (number: number) => ({ taskId: `t${number}`, displayId: number, projectId: 'a' });
const lost = (number: number) => ({ projectId: 'a', taskId: `t${number}`, displayId: number });
const released = (id: string, displayId: number, otherProject: string | null = null) => ({ projectId: otherProject ? 'b' : 'a', taskId: id, displayId, otherProject, neverStarted: true });
const agent = (callerTaskId: string | null, callerSessionId: string | null = 's9'): World => ({ caller: { callerTaskId, callerSessionId, callerKind: 'agent' } });
const start = (flowSays: Values, changes: World = {}): Step => ['start_workflow', { workflow: 'w2' }, { flow: flowSays, ...changes }];
const STARTED = [onBoard('t1', 4, { planApproval: approval(), defaultRouteGates: GATES }), onBoard('t2', 5, { otherProject: 'Site', wait: ['Executing'], boardWait: ['Merge'] })];
const remove = (params: Values, flowSays: Values = {}): Step => ['delete_workflow', { workflow: 'w2', ...params }, { flow: flowSays }];
const running = scenarios([
  [{ ...BOARD, flow: { start: {} } }, [
    ...naming('start_workflow'), ['start_workflow', { workflow: 'w1' }], ...failing('start_workflow', { workflow: 'w2' }, 'resets', 'start', 'read'),
    start({ start: { linkCount: 1 }, tasks: { w2: STARTED.slice(0, 1) } }), start({ start: { linkCount: 2, supersededSource: 12 }, tasks: { w2: STARTED } }), start({ start: { supersededSource: 0, countedFinished: [lost(1), { ...lost(2), displayId: 5 }] }, tasks: { w2: STARTED } }), start({ start: { countedFinished: [lost(9)] } }),
    ...[1, 2, 3].map((count) => start({ start: {}, resets: [1, 2, 3].slice(0, count).map(reset) })),
    ...([{ kind: 'approved' }, { kind: 'refused' }, { kind: 'unapproved', reply: 'Wait.' }] as const).map((owner) => start({ start: {}, resets: [reset(1), reset(2)] }, { ...agent('t1'), approval: owner })), start({ start: {}, resets: [reset(1)] }, agent('t1', null)),
  ]],
  [{ ...BOARD, flow: { pause: { paused: 1 }, resume: { resumed: 1 } } }, [
    ...['pause', 'resume'].flatMap((name): Step[] => [
      ...naming(`${name}_workflow`), ...failing(`${name}_workflow`, { workflow: 'w2' }, name), [`${name}_workflow`, { workflow: 'w2' }, agent('t1')], [`${name}_workflow`, { workflow: 'w2' }, agent('no-such-task-😀')], [`${name}_workflow`, { workflow: 'w2' }, agent('gone')], [`${name}_workflow`, { workflow: 'w2' }, agent('', null)],
      [`${name}_workflow`, { workflow: 'w2' }, { caller: { callerTaskId: 't1', via: 'phone' } }], [`${name}_workflow`, { workflow: 'w2' }, { caller: {} }],
    ]),
    ...[{ paused: 0 }, { paused: 2, notLive: 1, failed: [lost(1)] }, { paused: 1, callerPausesAfterTurn: true, failed: [1, 2, 3].map(lost) }].map((pause): Step => ['pause_workflow', { workflow: 'w2' }, { flow: { pause } }]),
    ...[{ started: 2, alreadyRunning: 3 }, { resumed: 2, failed: [1, 2].map(lost) }].map((resume): Step => ['resume_workflow', { workflow: 'w2' }, { flow: { resume } }]),
  ]],
  [BOARD, [
    ...naming('rename_workflow', { title: 'New' }), ...each('rename_workflow', { workflow: 'w1' }, [{}, { title: 5 }, { title: '  ' }, { title: ' New É ' }, { title: 'TWIN ' }, { title: 'old' }, { title: 'SHIP "IT"' }]),
    ['rename_workflow', { workflow: 'w2', title: 'Next' }], ['rename_workflow', { workflow: 'w2', title: 'twin' }, { notReady: true }], ...failing('rename_workflow', { workflow: 'w1', title: 'Next' }, 'rename'), ['rename_workflow', { workflow: 'w1', title: 'Next' }, { flow: { rename: { revision: 8, title: 'Next!' } } }],
  ]],
  [BOARD, [
    ...naming('delete_workflow'), ...['yes', 1, 0, ''].map((deleteNeverStarted) => remove({ deleteNeverStarted })), remove({ workflow: 'nope', deleteNeverStarted: 'x' }), ...failing('delete_workflow', { workflow: 'w2' }, 'delete'), remove({ workflow: 'w1', deleteNeverStarted: true }, { delete: [released('t1', 4)] }), remove({ workflow: 'w5' }),
    ...[1, 2, 3].map((count) => remove({ deleteNeverStarted: null }, { delete: [released('t1', 4), released('x', 9, 'Site'), released('t2', 5)].slice(0, count) })), remove({ deleteNeverStarted: false }, { delete: [released('t1', 4)] }), remove({ deleteNeverStarted: true }, { delete: [released('t1', 4)] }),
    remove({ deleteNeverStarted: true }, { delete: [released('t1', 4), released('t2', 5)], 'delete-never-started': { deleted: [released('t1', 4), released('x', 9, 'Site')], kept: [released('t2', 5)], failed: [{ ...released('y', 8), reason: 'It is locked' }, { ...released('z', 7, 'Site'), reason: 'gone' }] } }),
    remove({ deleteNeverStarted: true }, { delete: [released('t1', 4)], 'delete-never-started': { failed: [{ ...released('t1', 4), reason: 'It is locked' }] } }),
  ]],
]);

const add = (params: Values, changes?: World): Step => ['add_workflow_task', { workflow: 'w2', title: ' New É ', ...params }, changes];
const added = (values: Values): World => ({ flow: { tasks: { w2: [onBoard('t2', 5, { boardWait: ['Merge'] }), onBoard('t1', 4, values)] } } });
const route = (params: Values, changes?: World): Step => ['set_task_route', { workflow: 'w2', task: '#4', ...params }, changes];
const LINK = { workflow: 'w2', blocker: '#4', blocked: '#5' };
const back = (params: Values, changes?: World): Step => ['send_workflow_task_to_todo', { workflow: 'w2', task: '#4', ...params }, changes];
const access = (when: string): Step => ['request_project_access', { workflow: 'w2', readProject: 'Site' }, { flow: { project: 'b', access: { name: 'Site', path: 'C:\\Users\\dev\\site', when } } }];
const members = scenarios([
  [BOARD, [
    ...naming('add_workflow_task', { title: 'New' }), ...['', null, 5].map((title) => add({ title })), add({}), ...failing('add_workflow_task', { workflow: 'w2', title: 'New' }, 'check-model', 'add', 'read'),
    ...['description', 'taskProject', 'routeStart', 'routeLast', 'baseBranch', 'profile', 'agentOverride', 'modelOverride', 'effortOverride', 'runMode', 'permissionMode'].flatMap((name) => [add({ [name]: 5 }), add({ [name]: '' })]), ...['skip', 'wait'].flatMap((name) => ['x', [5], [], ['Merge ']].map((value) => add({ [name]: value }))),
    ...['x', 5, {}, [5], [null], [[]], [{}], [{ task: 5 }], [{ task: '#5', project: 5 }], [], ['#5', { task: 't2' }, { task: '9', project: 'Site' }, { task: '8', project: null }], null].map((waitsFor) => add({ waitsFor })),
    add({ useWorktree: 'x' }), add({ planApproval: 'x' }), add({ planApproval: null }), add({ ...FULL, title: 'All', taskProject: 'Site', waitsFor: ['#5'] }), add({ skip: 'x', waitsFor: 'x', runMode: 'x' }),
    add({ wait: ['merge', 'Testing'] }, added({ boardWait: ['Merge', 'Code Review'], wait: ['Testing'] })), add({}, added({ planApproval: approval(), defaultRouteGates: GATES })), add({}, added({ planApproval: approval({ value: 'auto', set: 'auto' }) })), add({}, added({ planApproval: approval({ canApprove: false, agentName: 'Aider' }) })), add({}, { flow: { tasks: { w2: [onBoard('t2', 5)] } } }),
  ]],
  [BOARD, [
    ...['link', 'unlink'].flatMap((name): Step[] => [
      ...naming(`${name}_workflow_tasks`, LINK), ...each(`${name}_workflow_tasks`, LINK, [{ blocker: '' }, { blocked: null }, { blocker: 5 }, { blockerProject: 5 }, { blockedProject: 5 }, { blocker: 4, blocked: 5 }, { blockerProject: 'Site', blockedProject: '' }]),
      [`${name}_workflow_tasks`, { ...LINK, blocker: '' }, { notReady: true }], ...failing(`${name}_workflow_tasks`, LINK, name),
    ]),
    ...[['t1'], ['t1', 't2']].map((link): Step => ['link_workflow_tasks', LINK, { flow: { link } }]), ['unlink_workflow_tasks', LINK, { flow: { unlink: true } }],
  ]],
  [BOARD, [
    ...naming('set_task_route', { task: '#4' }), route({ task: '' }, { notReady: true }), route({ task: '' }, { notReady: false }), route({ task: 5 }), route({ taskProject: 5 }), route({ taskProject: 'Site' }), ...failing('set_task_route', { workflow: 'w2', task: '#4' }, 'route', 'read'),
    ...['routeStart', 'routeLast'].flatMap((name) => ['Planning', '', null, 5].map((value) => route({ [name]: value }))), ...['skip', 'wait'].flatMap((name) => [['Merge'], [], null, 'x', [5]].map((value) => route({ [name]: value }))),
    route({ wait: ['merge', 'Testing'] }, added({ boardWait: ['Merge'], wait: ['Testing'], planApproval: approval() })), route({}), route({ wait: null }), route({ skip: ['Merge'] }, added({ route: [], defaultRouteGates: GATES })), route({ wait: [] }, added({ route: ['Testing'] })),
  ]],
  [BOARD, [
    ...naming('remove_from_workflow', { task: '#4' }), ...each('remove_from_workflow', { workflow: 'w2' }, [{}, { task: 5 }, { task: 't1', taskProject: 'Site' }, { task: 't1', taskProject: 5 }]), ...failing('remove_from_workflow', { workflow: 'w2', task: '#4' }, 'remove'),
    ...[{ freed: [{ displayId: 5, stillWaitsFor: [] }] }, { freed: [5, 6, 7].map((displayId) => ({ displayId, stillWaitsFor: [] })), stillWaiting: [{ displayId: 8, stillWaitsFor: [1] }, { displayId: 9, stillWaitsFor: [1, 2, 3] }] }].map((gone): Step => ['remove_from_workflow', { workflow: 'w2', task: '#4' }, { flow: { remove: gone } }]),
  ]],
  [{ ...BOARD, work: { t1: { liveAgent: false, worktree: null } } }, [
    ...naming('send_workflow_task_to_todo', { task: '#4' }), back({ task: null }), back({ taskProject: 5 }), back({ taskProject: 'Site' }), ...failing('send_workflow_task_to_todo', { workflow: 'w2', task: '#4' }, 'send-back-check', 'send-back'), back({}, { flow: { 'send-back': [5] } }), back({}, { flow: { 'send-back': [5, 6, 7] } }),
    back({}, agent('t1')), back({}, agent('t2')), ...([{ kind: 'approved' }, { kind: 'refused' }, { kind: 'unapproved', reply: 'Wait.' }] as const).map((owner) => back({}, { work: { t1: { liveAgent: true, worktree: null } }, approval: owner })), back({}, agent(null, null)), back({}, { caller: {} }),
  ]],
  [{ ...BOARD, flow: { access: { name: 'Site', path: '/site', when: 'now' } } }, [
    ...naming('request_project_access', { readProject: 'Site' }), ...each('request_project_access', { workflow: 'w2' }, [{}, { readProject: 5 }]), ...failing('request_project_access', { workflow: 'w2', readProject: 'Site' }, 'project', 'access'), ...['home', 'already', 'next-turn', 'now', 'next-start', 'unsupported', 'elsewhere'].map(access),
  ]],
  [{ ...BOARD, path: 'C:\\Users\\dev\\far', remote: { hostId: 'host-1', path: '/home/dev/far' } as World['remote'] }, [access('now')]],
]);

/** The second board of each project, and a card on the one of project a. */
const second = (...taskIds: string[]) => [
  row('boards', { id: 'bug', name: 'Bugfix', position: 1, is_home: 0, created_at: 't' }), row('swimlanes', { id: 'bug-todo', board_id: 'bug', name: 'To Do', role: 'todo', position: 0, color: '#123456', icon: 'circle', created_at: 't' }),
  ...taskIds.map((taskId, index) => task(taskId, 20 + index, { swimlane_id: 'bug-todo' })),
];
const own = (ownBoardTaskId: string | null): World => ({ caller: { callerTaskId: 't1', callerKind: 'agent', ownBoardTaskId } });
const PLAN: Values = { create: { revision: 1, draft: draft('one') }, save: { revision: 2, draft: draft('one') }, tasks: {} };
/** A plan and a later task are asked for a board in the same way. */
const asking = (...boards: unknown[]): Step[] => boards.flatMap((board) => [entry({ board }), add({ board })]);
/** `newer/record.ts` plays these, with the boards of the other projects. */
export const planning: Array<[World, Step[]]> = [
  [{ ...BOARD, rows: { a: [...BOARD.rows!.a, ...second('card'), 'PRAGMA foreign_keys = OFF', task('lost', 30, { swimlane_id: 'gone' })] }, flow: PLAN }, [
    ...asking(undefined, 'bugfix', ' Bugfix ', 'bug', 'BUG', 'Default', 'home-board', '', ' ', null, 5, 'Nowhere', 'Shop'),
    save({ tasks: [{ key: 'one', title: 'One', board: 'Bugfix' }, { key: 'two', title: 'Two', board: 'default' }, { key: 'three', title: 'Three' }] }),
    save({ workflow: 'w1', tasks: [{ key: 'one', title: 'One', board: 'Bugfix' }] }),
    // A card that is taken in is on the board it is on.
    entry({ existingTask: 'card' }), entry({ existingTask: 'card', board: 'Default' }), entry({ existingTask: 'card', board: 'Nowhere' }), entry({ existingTask: '' }),
    // The board of the agent's own task, as long as no project is named.
    ...['card', 't1', 'lost', 'gone', null].flatMap((taskId): Step[] => [entry({}, own(taskId)), add({}, own(taskId)), entry({ board: 'Default' }, own(taskId)), entry({ project: 'Shop' }, own(taskId)), add({ taskProject: 'Shop' }, own(taskId))]),
    entry({}, { caller: { callerTaskId: 'card', via: 'phone' } }), add({}, { caller: { callerTaskId: 'card', via: 'phone' } }),
  ]],
  // The other project has the boards, and this one has one.
  [{ ...BOARD, rows: { a: BOARD.rows!.a, b: second() }, flow: { ...PLAN, project: 'b' } }, [
    entry({ project: 'Site' }), entry({ project: 'Site', board: 'Bugfix' }), add({ taskProject: 'Site' }), add({ taskProject: 'Site', board: 'Bugfix' }), entry({ project: 'Site' }, own('t1')), entry({ board: 'Bugfix' }, { flow: { ...PLAN, project: 'a' } }), entry({}), add({ board: 'Default' }), add({}),
  ]],
  // A plan reads back with the names it can be saved with.
  [{ ...BOARD, flow: { tasks: {
    w1: [view('one', { boardName: 'Bugfix', waitsFor: ['two'] }), view('two', { boardName: 'Default', wait: ['Executing'] }), view('three', { boardName: 'Bugfix', otherProject: 'Site', projectId: 'b' })],
    w2: [onBoard('t1', 4, { boardName: 'Bugfix' }), onBoard('t2', 5, { boardName: 'Default', place: 'working', column: 'Executing' })],
  } } }, [['get_workflow', { workflow: 'w1' }], ['get_workflow', { workflow: 'w2' }], start({ start: {}, tasks: { w2: [onBoard('t1', 4, { boardName: 'Bugfix', planApproval: approval(), wait: ['Executing'] })] } })]],
];

export const workflows = { 'workflows-read': reading, 'workflows-save': saving, 'workflows-run': running, 'workflows-tasks': members };
