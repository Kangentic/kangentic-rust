// What workflows do in a project with two boards, for an agent at its usage limit, and the answers that name a task's board. The desktop app changed them after 0.74.0. Recorded
// from a clone of its repo.
import '../../../../libraries/mcp-server/fixtures/no-builtin-modules';
import '../record/home-board-id';
import { remapRouteToBoard, restoreRouteAfterRollback } from '../../../../../src/main/workflows/workflow-board-remap';
import { formatWorkflow, describePlanApprovalForReply, describeRoutesForReply } from '../../../../../src/main/workflows/workflow-format';
import { readWorkflow, type PlannedTaskInput } from '../../../../../src/main/workflows/workflow-service';
import { SwimlaneRepository } from '../../../../../src/main/db/repositories/swimlane-repository';
import { TaskRepository } from '../../../../../src/main/db/repositories/task-repository';
import format from '../record/format';
import { methods as lockMethods } from '../record/small';
// Last, so that the others keep the numbers of their tasks.
import agent, { TEMPLATE, told } from '../record/agent';
import { DONE_ANSWER, asks, methods as stepMethods, world as stepWorld } from '../record/step';
import service, { AB, PROFILES, card, draftTask, inB, inWorkflow, methods as serviceMethods, ready, running, taking, waits } from '../record/service';
import screens, { methods as screenMethods } from '../record/screens';
import { methods as engineMethods } from '../record/engine';
import { changed } from '../record/changed';
import atLimit from './at-limit';
import {
  CODE_REVIEW, DONE, EXECUTING, PLANNING, TESTING, TO_DO, automation, link, liveSession, row, scenarios, workflow,
  type App, type Call, type Methods, type World,
} from '../record/app';

/** The second board of project a. Its columns have the names of the first one's, but for Merge, which it lacks. */
const bugs = (name: string) => `bugs-${name}`;
const column = (name: string, position: number, values: object = {}) => row('swimlanes', { id: bugs(name), board_id: 'bugs', name, position, created_at: 't', ...values });
const BOARD = [
  row('boards', { id: 'bugs', name: 'Bugfix', position: 1, is_home: 0, created_at: 't' }),
  column('To Do', 0, { role: 'todo', auto_spawn: 0 }), column('Planning', 1, { permission_mode: 'plan' }), column('Executing', 2), column('Code Review', 3, { description: 'A person looks at it.' }),
  column('Testing', 4), column('Done', 5, { role: 'done', auto_spawn: 0 }),
];
const [BUGS_TO_DO, BUGS_PLANNING, BUGS_EXECUTING, BUGS_CODE_REVIEW, BUGS_TESTING, BUGS_DONE] = ['To Do', 'Planning', 'Executing', 'Code Review', 'Testing', 'Done'].map(bugs);
const WITHOUT_REVIEW = `DELETE FROM swimlanes WHERE id = '${BUGS_CODE_REVIEW}'`;
const WITHOUT_BOARD = ["DELETE FROM swimlanes WHERE board_id = 'bugs'", "DELETE FROM boards WHERE id = 'bugs'"];
const sql = (...statements: string[]): Call => ['sql', 'a', ...statements];
const list = (...ids: string[]) => JSON.stringify(ids);

const entry = (key: string, more: Record<string, unknown> = {}) => ({ key, title: `Task ${key}`, ...more }) as unknown as PlannedTaskInput;
const plan = (tasks: unknown[], links: unknown[] = []): Call => ['save', 'w', { tasks, links }];
const drafting = (more: string[] = [], changes: World = {}): World => ({ projects: AB, profiles: PROFILES, ...changes, rows: { a: [...BOARD, workflow('w', { state: 'draft' }), ...more], ...changes.rows } });
const CARDS = [card('t1', 1), card('t2', 2, { swimlane_id: BUGS_TO_DO }), card('t3', 3, { swimlane_id: BUGS_EXECUTING }), card('t4', 4, { swimlane_id: BUGS_DONE })];
const START: Call = ['start', 'w'];

const PLANS: Array<[World, Call[]]> = [
  // A route on the named board, and then the home board's, which is the one of a task that names none.
  [drafting(CARDS), [
    plan([entry('x', { boardId: 'bugs', routeStart: 'Executing', routeLast: 'Testing', skip: ['Code Review'], wait: ['Testing'] }), entry('y', { boardId: 'home-board', wait: ['Merge'] }), entry('z'), entry('far', { project: 'b', boardId: 'home-board' })], [waits('y', 'x')]),
    START,
  ]],
  // What a board does not have, and a board that is not there.
  [drafting(CARDS), [
    plan([entry('x', { boardId: 'bugs', wait: ['Merge'] })]), plan([entry('x', { boardId: 'bugs', routeLast: 'Merge' })]), plan([entry('x', { boardId: 'nothing' })]), plan([entry('x', { project: 'b', boardId: 'bugs' })]), plan([entry('x', { boardId: '' })]),
  ]],
  // A card that is taken in is on the board it is on.
  [drafting(CARDS), [
    plan([entry('x', { existingTask: '2', boardId: 'home-board' })]), plan([entry('x', { existingTask: '4' })]), plan([entry('x', { existingTask: '3', routeStart: 'Testing' })]), plan([entry('x', { existingTask: '2', boardId: 'bugs', routeStart: 'Executing', wait: ['Code Review'] })]), START,
  ]],
  // It moved before the start, with and without a column for its wait.
  ...[[], [`DELETE FROM swimlanes WHERE id = '${CODE_REVIEW}'`]].map((more): [World, Call[]] => [drafting(CARDS), [
    plan([entry('x', { existingTask: '2', routeStart: 'Executing', wait: ['Code Review'] })]), sql(`UPDATE tasks SET swimlane_id = '${TO_DO}' WHERE id = 't2'`, ...more), ['resets', 'w'], START,
  ]]),
  // The board of a plan is gone.
  [drafting(), [plan([entry('x', { boardId: 'bugs' })]), sql(...WITHOUT_BOARD), START]],
  // An empty name is none, so its columns are the home board's.
  [drafting(CARDS), [plan([entry('x', { boardId: '', routeStart: 'Executing', wait: ['Merge'] })])]],
  [running([...BOARD, ...CARDS]), [['add', 'w', { title: 'Home', boardId: '', wait: ['Merge'] }]]],
  // A model is checked against the agent of the named board's To Do.
  [drafting([`UPDATE swimlanes SET agent_override = 'writer' WHERE id = '${BUGS_TO_DO}'`], { config: { cliPaths: { writer: '/bin/writer' } } }), [
    ['models', [entry('x', { boardId: 'bugs', modelOverride: 'big' }), entry('y', { modelOverride: 'big' }), entry('z', { boardId: '', modelOverride: 'big' })]],
  ]],
  // What a start moves stays on its own board.
  [ready([taking('first', 't2'), taking('second', 't3')], [waits('second', 'first')], [...BOARD, ...CARDS]), [['resets', 'w'], START, ['start', 'w', ['t3']]]],
  [ready([draftTask('x', { board_id: 'bugs' })], [], [...BOARD, ...CARDS], {}, { source_task_id: 't2' }), [START]],
  // A task that joins later.
  [running([...BOARD, ...CARDS]), [
    ['add', 'w', { title: 'Late', boardId: 'bugs', wait: ['Code Review'], waitsFor: ['3'] }], ['add', 'w', { title: 'Late', boardId: 'bugs', routeStart: 'Merge' }], ['add', 'w', { title: 'Home' }], ['add', 'w', { title: 'Late', boardId: 'nothing' }],
  ]],
  // The route of a task on that board, and its way back.
  [running([...BOARD, ...CARDS, inWorkflow('t9', 9, { swimlane_id: BUGS_EXECUTING })]), [
    ['route', 'w', { task: '9', routeStart: 'Executing', routeLast: 'Testing', wait: ['Code Review'] }], ['route', 'w', { task: '9', routeStart: 'Testing' }], ['route', 'w', { task: '9', skip: ['Merge'] }], ['waits', 'w', 'a', 't9', [BUGS_TESTING]], ['waits', 'w', 'a', 't9', [TESTING]],
    ['routeIds', 'w', 'a', 't9', BUGS_EXECUTING, null, []], ['link', 'w', { blocker: '3', blocked: '9' }], ['sendBack', 'w', { task: '9' }], ['link', 'w', { blocker: '3', blocked: '9' }], ['remove', 'w', { task: '9' }], ['deleteAll', 'w'],
  ]],
];

const PLANNED = [
  draftTask('x', { board_id: 'bugs', route_start_swimlane_id: BUGS_EXECUTING, wait_swimlane_ids: [BUGS_CODE_REVIEW], base_branch: 'develop' }), draftTask('y', { board_id: 'home-board', wait_swimlane_ids: [TESTING] }),
  draftTask('z'), taking('card', 't2'), inB('far'), draftTask('lost', { board_id: 'nothing' }),
];
const planned = (more: string[] = []): World => ready(PLANNED, [waits('card', 'x')], [...BOARD, ...CARDS, ...more], { profiles: PROFILES });
const members = [
  inWorkflow('m1', 11, { swimlane_id: BUGS_EXECUTING, route_start_swimlane_id: BUGS_EXECUTING, wait_swimlane_ids: list(BUGS_CODE_REVIEW) }), inWorkflow('m2', 12, { swimlane_id: BUGS_TO_DO }), inWorkflow('m3', 13, { swimlane_id: BUGS_DONE, archived_at: 't' }),
  inWorkflow('m4', 14), link(['a', 'm1'], ['a', 'm2']),
];
const DETAIL: Call = ['detail', 'w'];
const SCREENS: Array<[World, Call[]]> = [
  [planned(), [DETAIL, ['candidates', 'w', 'a'], ['candidates', 'w', 'b']]],
  [running([...BOARD, ...CARDS, ...members]), [DETAIL, ['summaries', 'a'], ['candidates', 'w', 'a'], ['add', 'w', { title: 'Late', projectId: 'a', boardId: 'bugs' }], ['add', 'w', { title: 'Late', projectId: 'a' }], ['add', 'w', { title: 'Late', boardId: 'nothing' }]]],
  // The form: a board of its own, a change that keeps it, and a move to the other one, which keeps the base branch alone.
  [planned(), [
    ['add', 'w', { title: 'New', projectId: 'a', boardId: 'bugs', base_branch: 'develop' }], ['add', 'w', { title: 'New', projectId: 'a' }], ['add', 'w', { title: 'New', projectId: 'b', boardId: 'bugs' }],
    ['update', 'w', 'x', { projectId: 'a', boardId: 'bugs', title: 'Better' }], ['update', 'w', 'x', { title: 'Best' }], ['update', 'w', 'x', { boardId: 'nothing' }], ['update', 'w', 'x', { projectId: 'a', boardId: 'home-board' }], ['update', 'w', 'x', { projectId: 'b', boardId: null }],
    ['update', 'w', 'y', { projectId: 'a', boardId: null }], ['update', 'w', 'card', { boardId: 'home-board' }], ['update', 'w', 'card', { boardId: 'bugs' }], ['update', 'w', 'lost', { projectId: 'a', title: 'Found' }],
  ]],
  [planned(), [
    ['route', 'w', 'x', [BUGS_PLANNING, BUGS_TESTING]], ['route', 'w', 'x', [PLANNING]], ['wait', 'w', 'x', [BUGS_TESTING]], ['wait', 'w', 'x', [TESTING]], ['approval', 'w', 'x', 'manual'], ['approval', 'w', 'z', 'manual'], ['card', 'w', 'x', 'a', 't3'], ['card', 'w', 'x', 'a', 't1'], ['make', 't2'],
  ]],
  // Another board takes back what names its columns, and keeps the profile. An empty name is no other board.
  [ready([
    draftTask('x', {
      board_id: 'bugs', route_start_swimlane_id: BUGS_PLANNING, route_last_swimlane_id: BUGS_TESTING, skipped_swimlane_ids: [BUGS_EXECUTING], wait_swimlane_ids: [BUGS_CODE_REVIEW],
      base_branch: 'develop', profile_id: 'fast', plan_approval: 'manual',
    }),
    draftTask('y', { board_id: 'home-board', wait_swimlane_ids: [TESTING] }),
  ], [], BOARD, { profiles: PROFILES }), [['update', 'w', 'x', { boardId: 'home-board' }], ['update', 'w', 'y', { boardId: '' }], DETAIL]],
  // A card that moved to the other board since the plan took it in.
  [ready([taking('x', 't2', { route_start_swimlane_id: BUGS_EXECUTING, wait_swimlane_ids: [BUGS_CODE_REVIEW] })], [], [...BOARD, ...CARDS, `UPDATE tasks SET swimlane_id = '${TO_DO}' WHERE id = 't2'`]), [DETAIL, ['route', 'w', 'x', [EXECUTING]]]],
  [ready([taking('x', 't2', { route_start_swimlane_id: BUGS_EXECUTING, wait_swimlane_ids: [BUGS_CODE_REVIEW] })], [], [...BOARD, ...CARDS, `UPDATE tasks SET swimlane_id = '${TO_DO}' WHERE id = 't2'`]), [['wait', 'w', 'x', [BUGS_TESTING]], ['wait', 'w', 'x', [TESTING]]]],
  [ready([taking('x', 't1', { wait_swimlane_ids: [CODE_REVIEW] })], [], [...BOARD, ...CARDS, WITHOUT_REVIEW, `UPDATE tasks SET swimlane_id = '${BUGS_TO_DO}' WHERE id = 't1'`]), [DETAIL]],
  [planned(WITHOUT_BOARD.slice(1)), [DETAIL]],
];

const words: Methods = {
  ...told,
  words: (app: App, id: string) => {
    const view = readWorkflow(app.context, 'a', id);
    return [formatWorkflow(view), describePlanApprovalForReply(view), describeRoutesForReply(view.tasks, view.workflow.state === 'draft', [])];
  },
};
const TOLD: Array<[World, Call[]]> = [
  [planned(), [['columns', 'a'], ['columns', 'b'], ['view', 'a', 'w'], ['words', 'w']]],
  [running([...BOARD, ...CARDS, ...members]), [['view', 'a', 'w'], ['words', 'w']]],
  [running([...BOARD, `UPDATE boards SET name = 'Features' WHERE is_home = 1`, ...members]), [['columns', 'a'], ['words', 'w']]],
  // Too long for a command line, so the boards beside the home board are only pointed at.
  [drafting([`UPDATE boards SET name = 'Bug <fix>' WHERE id = 'bugs'`]), [['first', 'a', 'w', TEMPLATE], ['first', 'a', 'w', TEMPLATE, 30_000]]],
];

const lanesOf = (app: App) => new SwimlaneRepository(app.db('a')).listAll();
const moves: Methods = {
  ...lockMethods,
  /** A move, and the route that follows it. With `back` the move failed. */
  remap: (app: App, taskId: string, to: string, back?: boolean) => {
    const tasks = new TaskRepository(app.db('a'));
    const task = app.task('a', taskId);
    remapRouteToBoard(tasks, task, lanesOf(app), to);
    if (back) restoreRouteAfterRollback(tasks, task, lanesOf(app), to);
  },
};
const ROUTED = {
  swimlane_id: EXECUTING, route_start_swimlane_id: PLANNING, route_last_swimlane_id: TESTING, skipped_swimlane_ids: list(EXECUTING), wait_swimlane_ids: list(CODE_REVIEW),
};
const ROUTES = [workflow('w'), inWorkflow('t1', 1, ROUTED), card('free', 2, ROUTED), inWorkflow('tested', 3, { ...ROUTED, swimlane_id: TESTING }), inWorkflow('merge', 4, { route_start_swimlane_id: PLANNING, route_last_swimlane_id: id6(), skipped_swimlane_ids: list(id6(), EXECUTING) })];
function id6() { return '00000000-0000-4000-8000-000000000006'; }
const toBugs = [BUGS_TO_DO, BUGS_PLANNING, BUGS_EXECUTING, BUGS_TESTING, BUGS_DONE];
const LOCK: Array<[World, Call[]]> = [
  [{ rows: { a: [...BOARD, ...ROUTES] } }, [['remap', 't1', BUGS_PLANNING], ['remap', 'free', BUGS_PLANNING], ['remap', 'merge', BUGS_TO_DO], ['remap', 'tested', DONE], ['remap', 'tested', 'nothing']]],
  [{ rows: { a: [...BOARD, ...ROUTES] } }, [['remap', 't1', BUGS_PLANNING, true], ['remap', 't1', TESTING, true]]],
  // A wait ahead of the task keeps it from a board without that column. One behind it does not, unless the move goes back.
  ...[[], [WITHOUT_REVIEW]].map((more): [World, Call[]] => [{ rows: { a: [...BOARD, ...ROUTES, ...more] } }, ['t1', 'tested', 'free'].flatMap((taskId) => toBugs.flatMap((to): Call[] => [
    ['checkMove', 'a', taskId, to, 'renderer', false], ['checkMoveForAgent', 'a', taskId, to, true],
  ]))]),
  // To Do starts the route over, so every wait counts again. Only a paused workflow lets a task go back there.
  ...[[], [WITHOUT_REVIEW]].map((more): [World, Call[]] => [{ rows: { a: [...BOARD, ...ROUTES, ...more, `UPDATE workflows SET state = 'paused'`] } }, ['t1', 'tested'].map((taskId): Call => ['checkMove', 'a', taskId, BUGS_TO_DO, 'renderer', false])]),
  // The second run of a remap changes nothing, and a column with a role goes to the one with that role, whatever its name.
  [{ rows: { a: [...BOARD, ...ROUTES, inWorkflow('t5', 5, { ...ROUTED, route_last_swimlane_id: DONE }), `UPDATE swimlanes SET name = 'Shipped' WHERE id = '${BUGS_DONE}'`] } }, [['remap', 't1', BUGS_PLANNING], ['remap', 't1', BUGS_PLANNING], ['remap', 't5', BUGS_PLANNING]]],
  // The other board has the two ends of the route the other way round, so its end stays open.
  [{ rows: { a: [...BOARD, ...ROUTES, `UPDATE swimlanes SET position = 5 - position WHERE id IN ('${BUGS_PLANNING}', '${BUGS_TESTING}')`] } }, [['remap', 't1', BUGS_EXECUTING]]],
  // A name counts whatever its case, and a deleted column with that name does not.
  [{ rows: { a: [...BOARD, ...ROUTES, `UPDATE swimlanes SET name = ' code REVIEW' WHERE id = '${BUGS_CODE_REVIEW}'`] } }, [['checkMove', 'a', 't1', BUGS_PLANNING, 'renderer', false], ['remap', 't1', BUGS_PLANNING]]],
  [{ rows: { a: [...BOARD, ...ROUTES, `UPDATE swimlanes SET is_ghost = 1 WHERE id = '${BUGS_CODE_REVIEW}'`] } }, [['checkMove', 'a', 't1', BUGS_PLANNING, 'renderer', false], ['remap', 't1', BUGS_PLANNING]]],
  // Into a column that only the other board has, a task keeps its place: a wait behind it is done, and one ahead holds it.
  [{ rows: { a: [...BOARD, ...ROUTES, WITHOUT_REVIEW, column('Triage', 1)] } }, ['tested', 't1'].map((taskId): Call => ['checkMove', 'a', taskId, bugs('Triage'), 'renderer', false])],
  // A finished workflow holds nobody.
  [{ rows: { a: [...BOARD, ...ROUTES, WITHOUT_REVIEW, `UPDATE workflows SET state = 'done'`] } }, [['checkMove', 'a', 't1', BUGS_PLANNING, 'renderer', false], ['checkMoveForAgent', 'a', 't1', BUGS_PLANNING, true]]],
  // What the agent on that board hears, and where its plan is approved.
  [{ rows: { a: [...BOARD, workflow('w'), inWorkflow('t1', 1, { swimlane_id: BUGS_PLANNING, wait_swimlane_ids: list(BUGS_CODE_REVIEW) }), inWorkflow('t2', 2, { swimlane_id: BUGS_TO_DO }), link(['a', 't1'], ['a', 't2'])] } }, [
    ['home', 'a', 't1'], ['promptFacts', 'a', 't1', 'a'], ['promptFacts', 'a', 't2', 'a'], ['setPlanApproval', 'a', 'w', { projectId: 'a', taskId: 't1' }, 'automatic'], ['setPlanApproval', 'a', 'w', { projectId: 'a', taskId: 't1' }, null], ['safeColumns', 'a'],
  ]],
];

const PASS: Call = ['tick', 150];
const FIRST: Call[] = [['register'], PASS];
const at = '2026-12-23T01:00:00.000Z';
const ENGINE: Array<[World, Call[]]> = [
  // One starts on its own board, and the one that waits for it goes on once it is in that board's Done.
  [{ rows: { a: [...BOARD, workflow('w', { started_at: at }), inWorkflow('t1', 1, { swimlane_id: BUGS_TO_DO }), inWorkflow('t2', 2, { swimlane_id: BUGS_TO_DO, route_start_swimlane_id: BUGS_TESTING }), inWorkflow('t3', 3), link(['a', 't1'], ['a', 't2'])] } }, [
    ...FIRST, sql(`UPDATE tasks SET swimlane_id = '${BUGS_DONE}', archived_at = '${at}' WHERE id = 't1'`), ['wake'], PASS, sql(`UPDATE tasks SET swimlane_id = '${BUGS_DONE}' WHERE id = 't2'`), sql(`UPDATE tasks SET swimlane_id = '${DONE}' WHERE id = 't3'`), ['wake'], PASS,
  ]],
  // The first board's column of the same name is full, which says nothing about this one.
  [{ rows: { a: [...BOARD, workflow('w', { started_at: at }), `UPDATE swimlanes SET max_agents = 1 WHERE name = 'Planning'`, inWorkflow('t1', 1, { swimlane_id: BUGS_TO_DO }), inWorkflow('t2', 2), card('t9', 9, { swimlane_id: PLANNING })] }, turns: { claims: { a: ['t9'] } } }, FIRST],
];

/** The board comes before the task that is on it. */
const boardFirst = (world: World): World => ({ ...world, rows: { ...world.rows, a: [...BOARD, ...world.rows!.a] } });
const onBugs = (columnId: string, fields: Record<string, unknown> = {}): World => boardFirst(asks([DONE_ANSWER], { swimlane_id: columnId, ...fields }));
const STEPS: Array<[World, Call[]]> = [
  ...[BUGS_PLANNING, BUGS_EXECUTING, BUGS_TESTING].map((columnId): [World, Call[]] => [onBugs(columnId), [['step', { column: columnId }]]]),
  [onBugs(BUGS_EXECUTING, { skipped_swimlane_ids: list(BUGS_CODE_REVIEW), route_last_swimlane_id: BUGS_EXECUTING }), [['step', { column: BUGS_EXECUTING }]]],
  [onBugs(BUGS_EXECUTING, { wait_swimlane_ids: list(BUGS_EXECUTING) }), [['step', { column: BUGS_EXECUTING }]]],
  [boardFirst(asks([DONE_ANSWER], { swimlane_id: BUGS_EXECUTING }, {}, [automation('on', BUGS_EXECUTING, { config_json: '{"targetColumn":"Testing"}', final_line: 'Ready' })])), [['step', { column: BUGS_EXECUTING, reply: 'Ready' }]]],
  [boardFirst(stepWorld({}, { swimlane_id: BUGS_EXECUTING }, { sessions: [liveSession('s', 't')] })), [['step', { column: BUGS_EXECUTING, reply: 'I compared both.\n\nNeeds owner: keep the old export, or drop it?' }]]],
];

export default {
  ...changed({ ...format, ...agent, ...service, ...screens }),
  'plans-on-boards': scenarios(serviceMethods, PLANS),
  'screens-on-boards': scenarios(screenMethods, SCREENS),
  'told-on-boards': scenarios(words, TOLD),
  'moves-across-boards': scenarios(moves, LOCK),
  'engine-on-boards': scenarios(engineMethods, ENGINE),
  'steps-on-boards': scenarios(stepMethods, STEPS),
  ...atLimit,
};
