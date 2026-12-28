/** What is played in the monitor. A walk that changes the view waits at its end, because the view is saved a little later. */
import { DEFAULT_CONFIG } from '../../../../../../../src/shared/types';
import type { MonitorSessionRow, MonitorView } from '../../../../../../../src/shared/types';
import { LANES, PROJECT, ago, project, reasons, session, task } from '../../../../board/fixtures/record/scenarios';
import type { Scenario } from '../../fixtures/record/draw';
import { finished, many, row } from '../../fixtures/record/monitor';
import { AGENTS, base } from '../../fixtures/record/scenarios';
import type { Answers, State, Step, Walk } from '../../../../../../../scripts/port-walk';

const MINUTE = 60_000;
const click = (name: string): Step => ({ click: name });
const wait = (milliseconds: number): Step => ({ wait: milliseconds });
const tip = (name: string): Step[] => [{ moveOn: name }, wait(500)];
const saved = wait(500);
const done = { ok: null };
const refused = { error: 'The database is busy' };
const snapshot = (rows: MonitorSessionRow[]) => ({ rows, generatedAt: new Date(ago(0)).toISOString() });
const opensHere = { ok: { kind: 'open-here', owner: { projectId: PROJECT, taskId: 'task-1', host: 'monitor', webContentsId: 1 }, closedElsewhere: null } };
const kept: Answers = { 'config.set': { ok: { persisted: true } }, 'monitor.setPeekSubscribed': done, 'monitor.unsubscribe': done };

const workflow = { id: 'workflow-1', title: 'Ship the monitor', colorSlot: 2 };
const rows = [
  row({ activityReason: reasons.tool } as never),
  row({ sessionId: 'session-2', taskId: 'task-2', taskTitle: 'Second', displayId: 42, activity: 'idle', activityReason: reasons.idle, workflow, automationsDisabled: true } as never),
  row({ sessionId: 'session-3', taskId: 'task-3', taskTitle: 'Third', displayId: 43, projectId: 'project-2', projectName: 'alpha', status: 'suspended', activity: 'idle', description: 'What it is about' }),
  row({ sessionId: 'session-4', taskId: 'terminal-1', taskTitle: 'Command Terminal 1', displayId: null, isCommandTerminal: true, commandTerminalBranch: 'main' }),
  finished(MINUTE, { sessionId: 'session-5', taskId: 'task-5', taskTitle: 'Fifth', displayId: 45 }),
];
const VIEW: MonitorView = DEFAULT_CONFIG.monitor;
const view = (changes: Partial<MonitorView> = {}) => ({ ...VIEW, ...changes });

type More = Partial<Omit<Scenario, 'component'>> & { width?: number } & State;
const drawn = (draw: string) => (name: string, { width = 1240, board, session: sessions, config, projects, monitor, ...more }: More, steps: Step[], answers: Answers = {}): Walk => {
  const { component: _, props: __, ...state } = base({ component: draw, board, session: sessions, config, projects });
  return { name, draw, width, moves: true, state: { ...state, ...(monitor ? { monitor } : {}), ...more }, answers: { ...kept, ...answers }, steps };
};
/** The body alone, over rows that are there. */
const body = (name: string, { monitor, ...more }: More, steps: Step[], answers?: Answers) => (
  drawn('MonitorBody')(`the monitor: ${name}`, { ...more, monitor: { rows, view: VIEW, loaded: true, ...monitor } }, steps, answers)
);

/** No two of them have the same in any column, and some have nothing there. */
const mixed = [
  row({ taskTitle: 'Bravo', columnName: 'Tests', effort: 'low', contextPercent: 40, workflow, startedAt: new Date(ago(3 * MINUTE)).toISOString() } as never),
  row({ sessionId: 'session-2', taskId: 'task-2', taskTitle: 'alpha', projectId: 'project-2', projectName: 'alpha', columnName: 'Executing', agentName: 'aider', modelDisplayName: null, effort: null, permissionMode: null }),
  row({ sessionId: 'session-3', taskId: 'task-3', taskTitle: 'Charlie', columnName: 'Planning', agentName: 'opencode', modelDisplayName: 'GPT-5', effort: 'high', permissionMode: 'default', contextPercent: 7.6, automationsDisabled: true, startedAt: 'not-a-date' }),
  row({ sessionId: 'session-4', taskId: 'terminal-1', taskTitle: 'Command Terminal 1', displayId: null, columnName: '', agentName: null, permissionMode: 'acceptEdits', isCommandTerminal: true, startedAt: new Date(ago(9 * MINUTE)).toISOString() } as never),
];
const worded = AGENTS.map((agent) => (agent.name === 'claude' ? { ...agent, permissions: [{ mode: 'plan', label: 'Only a plan' }] } : agent));
const PROJECTS = 'css:[data-testid="monitor-project-filter"] button';
const inProjects = (name: string) => `css:[data-testid="filter-menu-projects"] ${name}`;
const FILTER = 'monitor-text-filter';
const bodies: Walk[] = [
  // What stands beside what, by the room there is.
  ...[2400, 1800, 1400, 1240, 900, 700].map((width) => body(`cards, ${width} wide`, { width, monitor: { rows: many } }, [wait(50)])),
  ...[1700, 1400, 1240, 900].map((width) => body(`a table, ${width} wide`, { width, monitor: { view: view({ layout: 'table' }) } }, [wait(50)])),
  body('its layouts', {}, [wait(50), click('monitor-layout-table'), wait(50), click('monitor-layout-list'), wait(50), click('monitor-layout-cards'), wait(50), saved]),
  body('groups and order', { monitor: { rows: many } }, [
    wait(50), click('text:Project'), click('text:Newest'), click('monitor-layout-table'), click('text:Status'), click('monitor-layout-list'), click('text:Oldest'), saved,
  ]),
  body('the filters', { monitor: { rows: many } }, [
    wait(50), ...tip('monitor-live-only'), click('monitor-live-only'), ...tip('monitor-visible-count'), { focus: FILTER }, { type: 'alpha' }, { type: 'nothing has this' }, click('monitor-layout-table'), saved,
  ]),
  body('the projects', { monitor: { rows: many } }, [
    wait(50), click(PROJECTS), wait(50), { key: 'ArrowDown' }, { key: 'Enter' }, { key: 'ArrowDown' }, { key: 'Enter' }, { press: 'page' }, click(PROJECTS), { key: 'Escape' }, saved,
  ]),
  body('a project is clicked, and all of them again', { monitor: { rows: many } }, [
    wait(50), click(PROJECTS), wait(50), click(inProjects('input')), click(inProjects('input@1')), wait(50), click(inProjects('button')), wait(50), saved,
  ]),
  body('its numbers are of now when the filter changes', { monitor: { rows: rows.filter(({ projectId }) => projectId === PROJECT) } }, [
    wait(50), { set: { passes: 120_000, monitor: { view: view({ projectFilter: [PROJECT] }) } } }, wait(50),
  ]),
  body('a project that is not there', { monitor: { view: view({ projectFilter: ['project-9', PROJECT] }) } }, [wait(50), { set: { snapshot: snapshot(rows) } }, saved]),
  body('one project', { monitor: { rows: [rows[0]], view: view({ projectFilter: [PROJECT] }) } }, [wait(50), { set: { snapshot: snapshot([]) } }, wait(50)]),
  body('the numbers', {}, [
    wait(50), ...['needs-you', 'working', 'idle', 'projects'].flatMap((name) => tip(`monitor-summary-${name}`)),
    { set: { activity: ['session-1', 'idle', reasons.question] } }, wait(200), wait(800), { set: { snapshot: snapshot([finished(MINUTE)]) } }, wait(50),
  ]),
  body('its first rows', { monitor: { rows: [], loaded: false, loading: true } }, [wait(50), { set: { snapshot: snapshot(rows), monitor: { loading: false } } }, wait(50), click('monitor-layout-list'), click('monitor-layout-cards'), wait(50), saved]),
  body('its tips', {}, [
    wait(50), ...tip('css:[data-session-id="session-1"] span.place-items-center'), ...tip('css:[data-session-id="session-2"] span.place-items-center'), ...tip('monitor-card-title'), ...tip('monitor-card-status'),
    ...tip('monitor-card-automations-disabled'),
  ]),
  body('the tips of the list', { monitor: { view: view({ layout: 'list' }) } }, [wait(50), ...tip('monitor-row-automations-disabled'), ...tip('css:[data-session-id="session-2"] .font-medium')]),
  body('a table in an order', { width: 1700, monitor: { view: view({ layout: 'table', groupBy: 'project' }) } }, [
    wait(50), ...Array.from({ length: 11 }, (_, index): Step[] => [click(`css:th@${index}`), click(`css:th@${index}`)]).flat(), ...tip('css:th@4'), ...tip('monitor-table-automations-disabled'),
  ]),
  body('rows that differ, in the order of each column', { width: 1700, config: { agentList: worded }, monitor: { rows: mixed, view: view({ layout: 'table' }) } }, [
    wait(50), ...Array.from({ length: 12 }, (_, index): Step[] => [click(`css:th@${index}`), click(`css:th@${index}`)]).flat(),
  ]),
  // The clock goes on.
  body('what an agent does names its tool once it lasts', { monitor: { view: view({ layout: 'list' }) } }, [
    wait(50), { set: { passes: 6000 } }, wait(1000), { set: { passes: 60_000 } }, wait(1000), { set: { activity: ['session-1', 'permission', { kind: 'permission', since: ago(-66_000), waitKind: 'approval' }] } }, wait(50),
  ]),
  body('what an agent does, in the table', { monitor: { view: view({ layout: 'table' }) } }, [wait(50), { set: { passes: 6000 } }, wait(1000), { set: { activity: ['session-1', 'thinking', reasons.turn] } }, wait(1000)]),
  // What the terminals print.
  body('new output', {}, [
    wait(50), { set: { says: ['monitor.onPeek', { peeks: { 'session-1': ['one', 'two', 'three', 'four', 'five'], 'session-9': ['nobody'] } }] } }, { set: { says: ['monitor.onPeek', { peeks: { 'session-1': [] } }] } },
    click('monitor-layout-list'), { set: { says: ['monitor.onPeek', { peeks: { 'session-1': ['hidden'] } }] } }, click('monitor-layout-cards'), wait(50), saved,
  ]),
  body('an agent that begins to write', {}, [
    wait(50), { set: { session: { sessionMessageTrails: { 'session-1': [{ uuid: 'a', ts: ago(MINUTE), text: 'I read **the panel**.' }] } } } }, wait(50), { set: { config: { config: { cardPreview: 'description' } } } }, wait(50),
  ]),
  // Many rows.
  ...(['cards', 'list'] as const).map((layout) => body(`many ${layout}`, {
    width: 900, monitor: { rows: Array.from({ length: 80 }, (_, index) => row({ sessionId: `session-${index}`, taskId: `task-${index}`, taskTitle: `Task ${index}`, displayId: index, startedAt: new Date(ago((index + 1) * MINUTE)).toISOString() })), view: view({ layout }) },
  }, [wait(100), { scroll: ['monitor-scroll', 700] }, wait(200), { scroll: ['monitor-scroll', 5000] }, wait(200), { scroll: ['monitor-scroll', 0] }, wait(200)])),
  body('most of its rows go while it is scrolled', {
    width: 900, monitor: { rows: Array.from({ length: 80 }, (_, index) => row({ sessionId: `session-${index}`, taskId: `task-${index}`, taskTitle: `Task ${index}`, displayId: index })), view: view({ layout: 'list' }) },
  }, [wait(100), { scroll: ['monitor-scroll', 2000] }, wait(200), { set: { snapshot: snapshot(rows) } }, wait(200)]),
  // A row is opened.
  body('a card is opened', {}, [wait(50), click('css:[data-session-id="session-1"]'), { focus: 'css:[data-session-id="session-3"]' }, { key: 'Enter' }], { 'taskDetailOwnership.requestOpen': opensHere, 'sessions.resumeOnOpen': done }),
  body('a card that does not open', { monitor: { view: view({ layout: 'table' }) } }, [wait(50), click('monitor-table-row')], { 'taskDetailOwnership.requestOpen': refused }),
  body('a Command Terminal is opened', {}, [wait(50), click('css:[data-session-id="session-4"]')]),
  body('a Command Terminal of another project is opened', { projects: { projects: [project(), project({ id: 'project-2', name: 'alpha' })], currentProject: project({ id: 'project-2', name: 'alpha' }) } }, [wait(50), click('css:[data-session-id="session-4"]'), wait(50)]),
];

const asked = task({ worktree_path: 'C:\\Users\\dev\\sample\\.kangentic\\worktrees\\41', worktree_folder: '41' });
const bundle = (changes: object = {}, projectId = PROJECT) => ({
  task: asked, projectId, projectName: 'sample', projectPath: 'C:\\Users\\dev\\sample', defaultAgent: 'claude', swimlanes: LANES, shortcuts: [],
  config: { labelColors: {}, defaultBaseBranch: 'main', worktreesEnabled: true, agentExecution: {}, browserEnabled: true }, ...changes,
});
const backlogItem = {
  id: 'item-1', title: 'Fix the resize race', description: '', priority: 0, labels: [], position: 0, assignee: null, due_date: null, item_type: null, external_id: null,
  external_source: null, external_url: null, sync_status: null, external_metadata: null, attachment_count: 0,
  created_at: new Date(ago(0)).toISOString(), updated_at: new Date(ago(0)).toISOString(),
};
const boards: Answers = {
  'monitor.getSnapshot': { ok: snapshot(rows) }, 'tasks.list': { ok: [task({ title: 'As it is now' })] }, 'swimlanes.list': { ok: LANES },
  'tasks.listArchivedPreview': { ok: { tasks: [], totalCount: 0, olderLabelCounts: [] } }, 'backlog.list': { ok: [] },
};
const menu = (item?: string, id = 'session-1'): Step[] => [{ rightClick: `css:[data-session-id="${id}"]` }, wait(20), ...(item ? [click(item), wait(300)] : [])];
const NOT_AGAIN = 'css:[data-base-dialog] input[type="checkbox"]';
const withMenu = (name: string, more: More, steps: Step[], answers: Answers = {}) => body(name, more, [wait(50), ...steps], { ...boards, 'monitor.getTaskDetail': { ok: bundle() }, ...answers });

const menus: Walk[] = [
  withMenu('the menu of a row', {}, [...menu(), { press: 'page' }, ...menu(), { key: 'Escape' }, ...menu(undefined, 'session-4'), click('monitor-menu-open-on-board')]),
  withMenu('the menu of a task that is gone', {}, menu(), { 'monitor.getTaskDetail': done }),
  withMenu('the menu of a task nobody finds', {}, menu(), { 'monitor.getTaskDetail': refused }),
  withMenu('the menu of a row in the list', { monitor: { view: view({ layout: 'list' }) } }, menu()),
  withMenu('a row is opened on the board', {}, menu('monitor-menu-open-on-board')),
  withMenu('a row of another project is opened on its board', {}, menu('monitor-menu-open-on-board', 'session-3'), { 'projects.open': refused }),
  withMenu('a task is edited', {}, menu('context-edit-task'), { 'taskDetailOwnership.requestOpen': { ok: { kind: 'focused-existing', owner: { projectId: PROJECT, taskId: 'task-1', host: 'board', webContentsId: 1 } } } }),
  withMenu('the changes of a task', {}, [...menu('context-show-changes'), wait(1500)], { 'taskDetailOwnership.requestOpen': opensHere }),
  withMenu('a task moves', {}, menu('context-move-to@1'), { 'tasks.move': done }),
  withMenu('a task does not move', {}, [...menu('context-move-to@1'), { set: { openToast: 0 } }, wait(50)], { 'tasks.move': refused }),
  withMenu('a task of another project moves', {}, menu('context-move-to', 'session-3'), { 'tasks.move': done, 'monitor.getTaskDetail': { ok: bundle({}, 'project-2') } }),
  withMenu('a task is archived', {}, menu('context-archive-task'), { 'tasks.move': done }),
  withMenu('a task is not archived', {}, menu('context-archive-task'), { 'tasks.move': refused }),
  withMenu('a task is deleted', {}, [...menu('context-delete-task'), click('delete-task-dialog-cancel'), ...menu('context-delete-task'), click(NOT_AGAIN), click('delete-task-dialog-confirm'), wait(300), ...menu('context-delete-task')], { 'tasks.delete': done }),
  withMenu('a task is not deleted', { config: { config: { skipDeleteConfirm: true } } }, menu('context-delete-task'), { 'tasks.delete': refused }),
  withMenu('a task goes to the backlog', {}, [...menu('context-send-to-backlog'), click('send-to-backlog-dialog-cancel'), ...menu('context-send-to-backlog'), click('send-to-backlog-dialog-confirm'), wait(300)], { 'backlog.demote': { ok: backlogItem } }),
  withMenu('a task goes to the backlog with no question', {}, menu('context-send-to-backlog'), { 'monitor.getTaskDetail': { ok: bundle({ task: task() }) }, 'backlog.demote': refused }),
  withMenu('a task with a worktree goes to the backlog with no question', { config: { config: { skipDeleteConfirm: true } } }, menu('context-send-to-backlog'), { 'backlog.demote': { ok: backlogItem } }),
  withMenu('a session pauses', { session: { sessions: [session()] } }, menu('context-toggle-session'), { 'sessions.suspend': done }),
  withMenu('a session does not pause', { session: { sessions: [session()] } }, menu('context-toggle-session'), { 'sessions.suspend': refused, 'sessions.reconcile': done }),
  withMenu('the automations of a task pause', {}, menu('context-toggle-automations'), { 'tasks.update': { ok: task({ automations_disabled: true }) } }),
  withMenu('the automations of a task do not pause', {}, menu('context-toggle-automations'), { 'tasks.update': refused }),
];

const page = (name: string, more: More, steps: Step[], answers: Answers = {}) => drawn('Monitor')(`the page of the monitor: ${name}`, more, steps, {
  ...boards, 'analytics.trackFeatureUsed': done, 'monitor.subscribe': { ok: snapshot(rows) }, 'monitor.getTaskDetail': { ok: bundle() }, 'taskDetailOwnership.requestOpen': opensHere,
  'sessions.resumeOnOpen': done, 'sessions.setFocused': done, ...answers,
});
const open: Step[] = [click('toggle-monitor'), wait(100)];
const detail = (says: 'Open' | 'Close', taskId = 'task-1', projectId = PROJECT, host = 'monitor'): Step => ({ set: { says: [`taskDetailOwnership.on${says}Here`, { projectId, taskId, host }] } });
const withTask = [...open, detail('Open'), wait(300)];
const ofTask = (taskId: string, geometry: object, changes: object = {}) => ({ taskId, kind: 'task-detail', title: 'Task', geometry, restoreGeometry: null, state: 'floating', ...changes });
const workspace = (windows: object[]) => ({ version: 1, windows, tileTree: null, tileTreeRect: { x: 0, y: 0, w: 1, h: 1 }, focusedTaskId: null });
const ONE = { x: 0.1, y: 0.1, w: 0.5, h: 0.6 };
const layout = { config: { monitorWorkspace: workspace([ofTask(`${PROJECT}:task-1`, ONE)]) } };

const pages: Walk[] = [
  page('it opens and closes', {}, [...open, click('toggle-monitor'), wait(50), ...open, { key: 'Escape' }, wait(350)]),
  page('it opens with no status bar', { config: { config: { statusBarVisible: false } } }, open),
  page('nobody answers it', {}, [...open, click('toggle-monitor')], { 'monitor.subscribe': refused, 'monitor.unsubscribe': refused }),
  page('the settings are over it', {}, [...open, { set: { settingsOpen: true } }, { key: 'Escape' }, { set: { settingsOpen: false } }, { key: 'Escape' }]),
  page('a list is open in it', {}, [...open, click(PROJECTS), { key: 'Escape' }, { key: 'Escape' }]),
  page('the board changes under it', {}, [...open, { set: { board: { tasks: [task({ title: 'Renamed' })] } } }, { set: { board: { tasks: [task({ title: 'Renamed again' })] } } }, wait(300), click('toggle-monitor'), wait(300)]),
  // A task in a window over it.
  page('a task opens and closes', {}, [...open, click('css:[data-session-id="session-1"]'), detail('Open'), wait(300), detail('Open'), { key: 'Escape' }, wait(300), { key: 'Escape' }, wait(300)]),
  page('a task closes by its button, and is opened again', {}, [...withTask, click('task-detail-close'), wait(300), detail('Open'), wait(300), click('toggle-monitor'), wait(300)]),
  page('a task goes to another window', {}, [...withTask, detail('Close', 'task-9'), detail('Close', 'task-1', PROJECT, 'board'), detail('Open', 'task-2', PROJECT, 'board'), detail('Close'), wait(300)]),
  page('two tasks', {}, [...withTask, detail('Open', 'task-2'), wait(300), { press: 'task-detail-titlebar' }, { key: 'Escape' }, wait(300), { key: 'Escape' }, wait(300)]),
  page('a press beside a task closes it', {}, [...withTask, click('monitor-scroll'), wait(300)]),
  page('a task is edited in it', {}, [...open, ...menu('context-edit-task'), detail('Open'), wait(300)]),
  page('a task that is gone', {}, withTask, { 'monitor.getTaskDetail': done }),
  page('a task nobody finds', {}, withTask, { 'monitor.getTaskDetail': refused }),
  page('a task is read again when the rows change', {}, [
    ...withTask, { answers: { 'monitor.getTaskDetail': { ok: bundle({ task: task({ title: 'Renamed' }) }) } } }, { set: { activity: ['session-1', 'idle', reasons.idle] } }, wait(50),
    { set: { snapshot: snapshot(rows.slice(1)) } }, wait(50), { set: { settingsOpen: true } }, { key: 'Escape' }, { answers: { 'monitor.getTaskDetail': done } }, { set: { snapshot: snapshot(rows) } }, wait(300),
  ]),
  ...['update', 'delete', 'move', 'unarchive', 'backlog', 'refresh'].flatMap((name) => [done, refused].map((answer) => (
    page(`a task's window asks: ${name}${'error' in answer ? ', refused' : ''}`, {}, [...withTask, click(`host-${name}`), wait(400)], {
      'tasks.update': 'error' in answer ? answer : { ok: task({ title: 'Renamed' }) }, 'tasks.delete': answer, 'tasks.move': answer, 'tasks.unarchive': 'error' in answer ? answer : { ok: task() },
      'backlog.demote': 'error' in answer ? answer : { ok: backlogItem }, ...(name === 'refresh' && 'error' in answer ? { 'tasks.list': answer } : {}),
    })
  ))),
  page('Escape on a question leaves it open', {}, [...open, ...menu('context-delete-task'), { key: 'Escape' }, wait(350), { key: 'Escape' }, wait(350)]),
  // It closes while a change is not answered yet. The board hears of the change all the same.
  ...[done, refused].flatMap((answer) => {
    const late = { ...answer, after: 1000 };
    const says = 'error' in answer ? 'is refused' : 'is made';
    const closed: Step[] = [click('toggle-monitor'), wait(400), wait(1000)];
    return [
      page(`a change of a row ${says} after it closed`, {}, [...open, ...menu(), click('context-archive-task'), ...closed], { 'tasks.move': late }),
      page(`a delete of a row ${says} after it closed`, { config: { config: { skipDeleteConfirm: true } } }, [...open, ...menu(), click('context-delete-task'), ...closed], { 'tasks.delete': late }),
      ...['move', 'delete', 'backlog'].map((name) => page(`a task's window asks: ${name}, which ${says} after it closed`, {}, [...withTask, click(`host-${name}`), ...closed], {
        'tasks.move': late, 'tasks.delete': late, 'backlog.demote': 'error' in answer ? late : { ok: backlogItem, after: 1000 },
      })),
    ];
  }),
  // It has a window of its own.
  page('in its own window', { isPopOutWindow: true }, [
    ...withTask, detail('Open', 'task-2'), wait(300), { set: { session: { sessions: [session(), session({ id: 'session-2', taskId: 'task-2' })] } } }, wait(50), { key: 'Escape' }, wait(300),
    ...menu('monitor-menu-open-on-board'), click('css:[data-session-id="session-4"]'), wait(50),
  ], { 'monitor.revealTask': done }),
  // Where its windows were.
  page('its windows come back', { config: layout }, [...open, wait(300), { key: 'Escape' }, wait(1000)]),
  page('a finished task does not come back', { config: layout, session: { sessions: [] } }, [...open, wait(300), { set: { session: { sessions: [session()] } } }, wait(300)]),
  page('a task that is open elsewhere does not come back', { config: layout, session: { remoteDetailTaskIds: ['task-1'] } }, [...open, wait(300)]),
  page('a window moves and is kept', {}, [...withTask, { down: 'task-detail-titlebar' }, { moveTo: [60, 40] }, { moveTo: [90, 70] }, { up: true }, wait(1200)]),
];

export const monitors: Walk[] = [...bodies, ...menus, ...pages];
