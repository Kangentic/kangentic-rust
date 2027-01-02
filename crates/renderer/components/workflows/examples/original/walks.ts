/** What `scripts/port-walk.ts` plays in the original's workflows and in the port's. */
import { AGENTS, LANES, project, reasons, running, session, task } from '../../../board/fixtures/record/scenarios';
import type { State, Step, Walk } from '../../../../../../scripts/port-walk';
import type { Task, WorkflowDetail, WorkflowTaskPlace, WorkflowViewTask } from '../../../../../../src/shared/types';
import { detail, step, viewTask } from '../../fixtures/record/data';
import { partWalks } from './part-walks';
import { fingers } from './touch-walks';
import { updateSearchWalks } from './update-search-walks';

const HOME = 'project-1';
const projects = { projects: [project()], currentProject: project() };
const ends = {
  todo: { swimlaneId: 'lane-todo', name: 'To Do', color: '#6b7280', icon: 'layers' },
  done: { swimlaneId: 'lane-done', name: 'Done', color: '#10b981', icon: 'circle-check-big' },
};
const around = {
  homeProjectId: HOME, homeBoardId: HOME, projectNames: { [HOME]: 'sample', mobile: 'mobile' },
  boardEnds: { [HOME]: ends, mobile: { todo: null, done: { swimlaneId: 'm-done', name: 'Shipped', color: '#f59e0b', icon: 'flag' } } },
};
const route = [step('Executing', 'done', { icon: 'code' }), step('Code Review', 'current', { color: '#f59e0b' }), step('Merge', 'ahead', { color: null })];

const planned = (key: string, title: string, more: Partial<WorkflowViewTask> = {}): WorkflowViewTask => viewTask(key, null, 'planned', {
  title, projectId: HOME, steps: route.map((each) => ({ ...each, state: 'ahead' as const })),
  planned: {
    key, title, description: `${title}, planned by the workflow agent.`, project_id: null, existing_task_id: null, route_start_swimlane_id: null,
    route_last_swimlane_id: null, skipped_swimlane_ids: [], wait_swimlane_ids: [], labels: key === 'task-1' ? ['bug', 'ui'] : [], priority: key === 'task-2' ? 2 : 0,
    canvas_x: null, canvas_y: null, plan_approval: null, base_branch: null, use_worktree: null, run_mode: 'column_settings', profile_id: null,
    agent_override: null, model_override: null, effort_override: null, permission_mode: null,
  },
  ...more,
});
/** Three planned tasks: the second waits for the first, and the third is free. */
const three = [planned('task-1', 'Token table'), planned('task-2', 'Token picker'), planned('task-3', 'Token docs')];
const draft = (tasks = three, links: [string, string][] = [['task-1', 'task-2']], more: Partial<WorkflowDetail> = {}) => (
  detail('draft', tasks, links, { ...around, ...more })
);
const moved = (places: Record<string, [number, number]>, tasks = three) => tasks.map((each) => (
  places[each.key] ? { ...each, canvasX: places[each.key][0], canvasY: places[each.key][1] } : each
));

const boardTask = (id: string, displayId: number, title: string, more: Partial<Task> = {}) => task({
  id, display_id: displayId, title, workflow_id: 'w', workflow_project_id: HOME, session_id: null, ...more,
});
const onBoard = (row: Task, place: WorkflowTaskPlace, more: Partial<WorkflowViewTask> = {}) => (
  viewTask(row.id, row.display_id, place, { title: row.title, projectId: HOME, task: row, swimlaneId: row.swimlane_id, steps: route, ...more })
);
const rows = [
  boardTask('run-1', 40, 'Budget table and repository', { swimlane_id: 'lane-done', archived_at: '2026-01-02T09:00:00.000Z' }),
  boardTask('task-1', 41, 'Cost roll-up per task', { swimlane_id: 'lane-code', labels: ['budgets'], priority: 3 }),
  // With no agent, so its link opens in one place. Where it opens else is up to the app around it.
  boardTask('run-3', 43, 'Budgets in the summary', { swimlane_id: 'lane-todo', pr_number: 77, pr_url: 'https://github.com/sample/app/pull/77', pr_state: 'open' }),
  boardTask('run-4', 44, 'The badge on a card that passes its budget and says by how much', { swimlane_id: 'lane-todo' }),
  boardTask('run-5', 45, 'The phone shows it too', { swimlane_id: 'm-done', archived_at: '2026-01-02T09:00:00.000Z' }),
];
const runningTasks = [
  onBoard(rows[0], 'done'), onBoard(rows[1], 'working'), onBoard(rows[2], 'todo'), onBoard(rows[3], 'todo', { stallReason: 'It cannot start', unnamedBlockerCount: 1 }),
  onBoard(rows[4], 'done', { projectId: 'mobile' }),
];
const links: [string, string][] = [['run-1', 'task-1'], ['run-1', 'run-3'], ['task-1', 'run-4'], ['run-3', 'run-4'], ['run-5', 'run-4']];
const started = (state: 'running' | 'paused' | 'done' = 'running', tasks = runningTasks) => detail(state, tasks, links, around);
const board = { tasks: rows.slice(1, 4), swimlanes: LANES, hydrated: true };

const config = (more: object = {}) => ({ agentList: AGENTS, config: more });
const canvas = (name: string, props: Record<string, unknown>, steps: Step[] = [], state: State = {}, width = 1000): Walk => ({
  name, draw: 'WorkflowCanvas', width, moves: true, props, state: { projects, board, config: config(), ...state }, steps,
});

const card = (key: string) => `css:.react-flow__node[data-id="${key}"]`;
const face = (key: string) => `css:[data-workflow-task-key="${key}"]`;
const out = (key: string) => `css:.react-flow__node[data-id="${key}"] .workflow-port-out`;
const into = (key: string) => `css:.react-flow__node[data-id="${key}"] .workflow-port-in`;
const over = (key: string): Step => ({ moveInto: face(key) });
const PANE = 'css:.react-flow__pane';
/** Straight there would be one move. A library may take the first one only as the start. */
const drag = (from: string, ...places: [number, number][]): Step[] => [{ down: from }, ...places.map((moveTo): Step => ({ moveTo }))];
const drop: Step = { up: true };

/** A hundred cards in ten columns. */
const hundred = Array.from({ length: 100 }, (_, index) => planned(`many-${index}`, `Task number ${index}`));
const hundredLinks = hundred.slice(10).map((each, index): [string, string] => [`many-${index}`, each.key]);

/** One walk with fingers, which start over with it. The selectors go to the page as they are. */
const touched = (name: string, props: Record<string, unknown>, steps: (hand: ReturnType<typeof fingers>) => Step[]) => canvas(`by touch: ${name}`, props, steps(fingers()));
const [ground, first, second, third, port] = [PANE, face('task-1'), face('task-2'), face('task-3'), out('task-1')].map((name) => name.slice('css:'.length));

export const walks: Walk[] = [
  ...partWalks,
  ...updateSearchWalks,

  // What shows.
  canvas('a draft', { detail: draft() }),
  canvas('a draft with nothing in it', { detail: draft([], []) }),
  canvas('a draft that cannot be changed', { detail: draft(), editable: false }),
  canvas('a draft an agent works on', { detail: draft(), planHeld: true, addTaskRefusal: 'The workflow agent is working' }),
  ...['compact', 'default', 'comfortable'].map((cardDensity) => (
    canvas(`a running workflow, ${cardDensity}`, { detail: started() }, [{ click: face('run-4') }], { config: config({ cardDensity }), session: running('thinking', reasons.tool) })
  )),
  canvas('a paused workflow', { detail: started('paused') }),
  canvas('one that is done', { detail: started('done') }),
  canvas('the board filter leaves some', { detail: started(), visibleKeys: ['task-1', 'run-4', 'run-3'] }, [{ set: { props: { visibleKeys: ['run-1', 'run-4'] } } }, { set: { props: { visibleKeys: null } } }]),
  canvas('a narrow canvas', { detail: draft() }, [], {}, 420),
  canvas('a card follows the board', { detail: started() }, [
    { set: { board: { tasks: [{ ...rows[1], title: 'Another name', labels: ['one', 'two', 'three', 'a rather long label', 'and one more of them'] }, rows[2], rows[3]] } } }, { wait: 100 },
    { set: { session: { sessions: [session()], sessionActivity: { 'session-1': 'idle' }, sessionActivityReason: { 'session-1': reasons.idle } } } },
  ]),
  canvas('a hundred cards', { detail: draft(hundred, hundredLinks) }),

  // Selecting.
  canvas('a click selects, and one beside it lets go', { detail: draft() }, [
    { click: face('task-2') }, { click: face('task-1') }, { click: PANE }, { click: face('task-3') }, { focus: card('task-3') }, { key: 'Escape' },
  ]),
  canvas('a selected card says what feeds it', { detail: started(), selectedTaskKey: 'task-1' }, [{ click: face('run-4') }, { click: face('run-1') }]),
  canvas('two clicks open a card', { detail: draft() }, [{ doubleClick: face('task-2') }]),
  canvas('the menu of a card on the canvas', { detail: started() }, [{ rightClick: face('run-3') }]),

  // The tools.
  canvas('the tools', { detail: draft(moved({ 'task-1': [40, 300], 'task-2': [900, -80] })), addTaskRefusal: null }, [
    { click: 'workflow-add-task' }, { wheel: [0, 120], on: PANE }, { click: 'workflow-fit-view' }, { wait: 150 }, { wait: 400 },
    { moveOn: 'workflow-fit-view' }, { wait: 500 }, { moveOn: 'workflow-auto-layout' }, { wait: 500 },
  ]),
  canvas('auto layout glides', { detail: draft(moved({ 'task-1': [40, 300], 'task-2': [900, -80] })) }, [
    { click: 'workflow-auto-layout' }, { set: { props: { detail: draft() } } }, { wait: 100 }, { wait: 400 }, { moveOn: 'workflow-auto-layout' }, { wait: 500 },
  ]),
  canvas('auto layout without an answer', { detail: draft(moved({ 'task-1': [40, 300] })) }, [{ click: 'workflow-auto-layout' }, { wait: 3100 }, { set: { props: { detail: draft() } } }, { wait: 100 }]),
  canvas('a card is taken while auto layout glides', { detail: draft(moved({ 'task-3': [600, 400] })) }, [
    { click: 'workflow-auto-layout' }, { set: { props: { detail: draft() } } }, { wait: 60 }, ...drag(face('task-1'), [10, 10], [40, 40]), { wait: 100 }, drop, { wait: 400 },
  ]),
  canvas('a new task fits all again', { detail: draft() }, [
    { wheel: [0, 300], on: PANE }, { set: { props: { detail: draft([...three, planned('task-4', 'One more')], [['task-1', 'task-2'], ['task-2', 'task-4']]) } } }, { wait: 200 },
  ]),
  canvas('a tall new task fits all again', { detail: draft() }, [
    { set: { props: { detail: draft([...three, planned('task-4', 'One more whose name goes on for so long that the card needs every line it has, and then some', { planned: { ...three[0].planned!, key: 'task-4', labels: ['one', 'two', 'three', 'a rather long label', 'and one more of them'] } })], [['task-1', 'task-2'], ['task-3', 'task-4']]) } } },
    { wait: 100 }, { wait: 300 },
  ]),

  // Moving the canvas.
  canvas('the canvas is dragged', { detail: draft() }, [...drag(PANE, [2, 2], [60, -40], [120, 30]), drop, { click: PANE }]),
  canvas('a press on the canvas that hardly moves', { detail: draft(), selectedTaskKey: 'task-1' }, [...drag(PANE, [1, 1], [3, 1]), drop]),
  canvas('the wheel moves and zooms', { detail: draft() }, [
    { wheel: [0, 100], on: PANE }, { wheel: [60, -30], on: PANE }, { wheel: [0, -40], on: PANE, mod: true }, { wheel: [0, 400], on: PANE, mod: true },
    { wheel: [0, 2000], on: PANE, mod: true }, { wheel: [0, -9000], on: PANE, mod: true }, { wait: 300 },
  ]),
  canvas('the wheel turns while the canvas is held', { detail: draft() }, [
    ...drag(PANE, [2, 2]), { wheel: [0, 50], on: PANE }, { moveTo: [50, -30] }, { wheel: [0, -40], on: PANE, mod: true }, { moveTo: [80, 20] }, drop,
  ]),
  canvas('the wheel turns while a card is held', { detail: draft() }, [
    ...drag(face('task-2'), [10, 0], [40, 30]), { wheel: [0, 50], on: PANE }, { moveTo: [60, 50] }, { wheel: [0, -40], on: PANE, mod: true }, { moveTo: [80, 20] }, drop,
  ]),

  // Moving a card.
  canvas('a card is dragged', { detail: draft() }, [
    ...drag(face('task-2'), [3, 0], [30, 20], [90, 70], [140, 160]), drop, { set: { props: { detail: draft(moved({ 'task-2': [700, 200] })) } } },
  ]),
  canvas('a card is hardly dragged', { detail: draft() }, [...drag(face('task-2'), [2, 2]), drop]),
  canvas('a card goes to the edge, and the canvas along', { detail: draft() }, [...drag(face('task-2'), [10, 0], [600, 0]), { wait: 100 }, { wait: 100 }, drop]),
  canvas('a card grows while another is dragged', { detail: started() }, [
    ...drag(face('run-3'), [10, 0], [60, 80]),
    { set: { board: { tasks: [{ ...rows[1], title: 'A much longer name, which takes more lines than one on a card as narrow as these are', labels: ['one', 'two', 'three', 'a rather long label', 'and one more of them'] }, rows[2], rows[3]] } } },
    { wait: 200 }, drop, { wait: 200 },
  ]),
  canvas('a card is fixed while it is pressed', { detail: draft() }, [{ down: face('task-2') }, { set: { props: { editable: false } } }, { moveTo: [30, 20] }, { moveTo: [90, 70] }, drop, { click: face('task-1') }]),
  canvas('a card that cannot be changed is not dragged', { detail: draft(), editable: false }, [...drag(face('task-2'), [30, 20], [90, 70]), drop]),
  canvas('the arrow keys move a card', { detail: draft() }, [
    { click: face('task-2') }, { focus: card('task-2') }, { key: 'ArrowRight' }, { key: 'Shift+ArrowDown' }, { wait: 300 }, { key: 'ArrowUp' }, { wait: 500 }, { key: 'Escape' },
  ]),
  canvas('the place of a card is refused', { detail: draft() }, [
    { click: face('task-3') }, { focus: card('task-3') }, { key: 'ArrowRight' }, { key: 'ArrowRight' }, { wait: 500 }, { set: { props: { detail: draft() } } }, { wait: 100 },
  ]),
  canvas('arrow keys on a card that is not selected', { detail: draft() }, [{ focus: card('task-3') }, { key: 'ArrowRight' }, { wait: 500 }]),
  canvas('a card is dragged before its key moves are saved', { detail: draft() }, [
    { click: face('task-1') }, { focus: card('task-1') }, { key: 'ArrowRight' }, ...drag(face('task-2'), [30, 20], [60, 40]), drop, { wait: 500 },
  ]),

  // Drawing a link.
  canvas('a link to a card that can wait', { detail: draft() }, [
    ...drag(out('task-1'), [4, 0], [60, 40]), over('task-3'), { wait: 100 }, drop,
    { set: { props: { detail: draft(three, [['task-1', 'task-2'], ['task-1', 'task-3']]) } } }, { click: face('task-3') }, { click: face('task-1') },
  ]),
  canvas('a link to one that waits already, and to itself', { detail: draft() }, [...drag(out('task-1'), [4, 0]), over('task-2'), over('task-1'), drop]),
  canvas('a link that would close a loop', { detail: draft() }, [...drag(out('task-2'), [4, 0]), over('task-1'), { wait: 100 }, drop]),
  canvas('a link let go on the canvas', { detail: draft(), selectedTaskKey: 'task-2' }, [...drag(out('task-3'), [4, 0]), over('task-1'), { moveTo: [120, 90] }, { wheel: [40, 60], on: PANE }, drop]),
  canvas('a link in a workflow that runs', { detail: started() }, [...drag(out('task-1'), [4, 0]), over('run-3'), over('run-1'), over('run-4'), drop]),
  canvas('a link starts at the other port', { detail: draft() }, [...drag(into('task-3'), [-4, 0]), over('task-1'), over('task-2'), drop]),
  canvas('the card a link starts at goes away', { detail: draft() }, [
    ...drag(out('task-3'), [4, 0], [60, 40]), { set: { props: { detail: draft(three.slice(0, 2)) } } }, { wait: 50 }, { moveTo: [90, 60] }, drop,
  ]),
  canvas('no link while an agent works', { detail: draft(), planHeld: true }, [...drag(out('task-1'), [4, 0]), over('task-3'), drop]),

  // Fingers, which are between two pixels as often as not.
  touched('one finger moves the canvas', { detail: draft() }, ({ down, move, up }) => [
    down({ 1: [ground, 0.4, 200.3] }), move({ 1: [2.2, 1.1] }), move({ 1: [40.7, -30.6] }), move({ 1: [90.25, 20.5] }), up(1), { click: PANE },
  ]),
  touched('a finger that hardly moves, and a tap', { detail: draft(), selectedTaskKey: 'task-1' }, ({ down, move, up }) => [
    down({ 1: [ground, 0, 200] }), move({ 1: [2.9, 0.4] }), up(1), down({ 1: [second, 0, 0] }), up(1), { click: face('task-2') },
  ]),
  touched('two taps on the canvas', { detail: draft() }, ({ down, up }) => [down({ 1: [ground, 0, 200] }), up(1), down({ 1: [ground, 2, 201] }), up(1), { wait: 400 }]),
  touched('two fingers zoom, and one goes on', { detail: draft() }, ({ down, move, up }) => [
    down({ 1: [ground, -60.5, 180.2] }), down({ 2: [ground, 70.3, 190.7] }), move({ 2: [40.6, 10.2] }), move({ 1: [-30.3, -20.8], 2: [90.1, 30.9] }), move({ 1: [20, 10], 2: [-30, -5] }),
    up(2), move({ 1: [50.5, 40.5] }), up(1),
  ]),
  touched('two fingers come at once, and zoom as far as it goes', { detail: draft() }, ({ down, move, up }) => [
    down({ 1: [ground, -10, 190], 2: [ground, 10, 190] }), move({ 1: [-300, 0], 2: [300, 0] }), move({ 1: [9, 0], 2: [-9, 0] }), up(1, 2),
  ]),
  touched('a third finger does nothing', { detail: draft() }, ({ down, move, up }) => [
    down({ 1: [ground, -60, 180] }), down({ 2: [ground, 60, 180] }), down({ 3: [ground, 0, 210] }), move({ 3: [50, -50] }), move({ 1: [-20, 0] }), up(1), move({ 3: [10, 10] }), up(2), up(3),
  ]),
  touched('a finger on the canvas is taken away', { detail: draft() }, ({ down, move, cancel }) => [down({ 1: [ground, 0, 200] }), move({ 1: [30, 30] }), cancel(1), { click: face('task-2') }]),
  touched('a finger moves a card', { detail: draft() }, ({ down, move, up }) => [
    down({ 1: [second, 3.3, 2.2] }), move({ 1: [1.5, 1.5] }), move({ 1: [30.4, 20.8] }), move({ 1: [90.6, 70.1] }), up(1), { click: face('task-1') },
  ]),
  touched('a second finger ends the drag of a card', { detail: draft() }, ({ down, move, up }) => [
    down({ 1: [second, 0, 0] }), move({ 1: [30, 20] }), down({ 2: [ground, 0, 200] }), move({ 1: [60, 40] }), move({ 2: [30, 0] }), up(2), move({ 1: [90, 60] }), up(1),
  ]),
  touched('one finger on the canvas, then one on a card', { detail: draft() }, ({ down, move, up }) => [
    down({ 1: [ground, 0, 200] }), move({ 1: [30, 10] }), down({ 2: [second, 0, 0] }), move({ 2: [40, 20] }), move({ 1: [50, 40] }), up(1), move({ 2: [70, 50] }), up(2), down({ 1: [ground, 0, 200] }), move({ 1: [30, 10] }), up(1),
  ]),
  touched('a finger on the canvas goes before the one on a card moves', { detail: draft() }, ({ down, move, up }) => [
    down({ 1: [ground, 0, 200] }), down({ 2: [second, 0, 0] }), up(1), move({ 2: [1, 1] }), move({ 2: [40, 20] }), move({ 2: [70, 50] }), up(2),
  ]),
  touched('a finger on a card goes before the one on the canvas moves', { detail: draft() }, ({ down, move, up }) => [
    down({ 1: [second, 0, 0] }), down({ 2: [ground, 0, 200] }), up(1), move({ 2: [1, 1] }), move({ 2: [40, 20] }), up(2), down({ 1: [ground, 0, 200] }), move({ 1: [30, 10] }), up(1),
  ]),
  touched('two fingers on two cards', { detail: draft() }, ({ down, move, up }) => [
    down({ 1: [second, 0, 0] }), down({ 2: [first, 0, 0] }), move({ 1: [30, 20] }), up(1), move({ 2: [30, 20] }), move({ 2: [60, 50] }), up(2), down({ 1: [first, 0, 0] }), move({ 1: [20, 20] }), move({ 1: [40, 50] }), up(1),
  ]),
  touched('two fingers on two cards, and one goes at once', { detail: draft() }, ({ down, move, up }) => [
    down({ 1: [second, 0, 0] }), down({ 2: [first, 0, 0] }), up(1), move({ 2: [30, 20] }), move({ 2: [60, 50] }), up(2),
  ]),
  touched('two fingers on one card', { detail: draft() }, ({ down, move, up }) => [
    down({ 1: [second, -20, 0] }), move({ 1: [30, 20] }), move({ 1: [50, 30] }), down({ 2: [second, 20, 0] }), move({ 2: [30, 20] }), up(1), move({ 2: [60, 50] }), up(2),
  ]),
  touched('two fingers on one card, and one goes at once', { detail: draft() }, ({ down, move, up }) => [
    down({ 1: [second, -20, 0] }), down({ 2: [second, 20, 0] }), up(1), move({ 2: [30, 20] }), move({ 2: [60, 50] }), up(2),
  ]),
  touched('a link while a finger holds the canvas', { detail: draft() }, ({ down, move, up }) => [
    down({ 1: [ground, 0, 200] }), move({ 1: [30, 10] }), down({ 2: [port, 0, 0] }), move({ 2: [30, 20] }), move({ 1: [50, 40] }), up(1), move({ 2: third }), up(2),
  ]),
  touched('a finger on a card that cannot be changed', { detail: draft(), editable: false }, ({ down, move, up }) => [down({ 1: [second, 0, 0] }), move({ 1: [30.5, 20.5] }), move({ 1: [60, 10] }), up(1)]),
  touched('a finger draws a link', { detail: draft() }, ({ down, move, up }) => [
    down({ 1: [port, 0, 0] }), move({ 1: [0.6, 0.6] }), move({ 1: [30.4, 20.7] }), move({ 1: third }), { wait: 100 }, up(1),
  ]),
  touched('a finger draws a link to nowhere', { detail: draft() }, ({ down, move, up }) => [down({ 1: [port, 0, 0] }), move({ 1: first }), move({ 1: [140.5, 90.5] }), up(1)]),
  touched('a link while another finger rests', { detail: draft() }, ({ down, move, up }) => [
    down({ 1: [port, 0, 0] }), move({ 1: [30, 20] }), down({ 2: [ground, 0, 200] }), move({ 1: third }), up(1), up(2),
  ]),
];
