// The ways through the list of the backlog and the menus in it, among them those of
// `tests/ui/{backlog,backlog-list-columns,popover-clipping-promote-restore-shortcuts}.spec.ts` that happen there.
import { answer, click, clickText, contextMenu, doubleClick, down, escape, focus, inBrowser, key, moveTo, press, refuse, remove, up, walk } from './steps';

const list = walk('backlog');
const cells = walk('backlog-cells');
const menu = walk('row-menu');

// None of these dates says a time, because the time that passed changes every day. A digit would make one of it.
const item = (id: string, more: object = {}) => ({
  id, title: `Card ${id}`, description: '', priority: 0, labels: [] as string[], position: 0, assignee: null, due_date: null, item_type: null, external_id: null, external_source: null,
  external_url: null, sync_status: null, external_metadata: null, attachment_count: 0, created_at: '', updated_at: '', ...more,
});
const lane = (id: string, more: object = {}) => ({
  id, name: `Lane ${id}`, description: null, role: null, position: 0, color: '#3b82f6', icon: null, is_archived: false, is_ghost: false, permission_mode: null, auto_spawn: false, auto_command: null, auto_command_mode: 'immediate',
  first_message_enabled: true, first_message: null, first_message_filter: null, first_message_condition: null, plan_exit_target_id: null, plan_approval: 'manual', agent_override: null, model_override: null, effort_override: null,
  handoff_context: false, session_target: 'main', session_spawn_strategy: 'create_or_resume', max_agents: null, created_at: '',
});
const swimlanes = [lane('todo', { role: 'todo', color: '#6b7280' }), lane('ghost', { is_ghost: true }), lane('plan', { color: '#abcdef' }), lane('old', { is_archived: true }), lane('done', { role: 'done' })]
  .map((one, position) => ({ ...one, position }));
const priorities = ['None', 'Low', 'Medium', 'High', 'Urgent', 'Waiting on vendor response'].map((label, index) => ({ label, color: ['#6b7280', '#3b82f6', '#eab308', '#f97316', '#ef4444', '#14b8a6'][index] }));
const labelColors = { investigation: '#3b82f6', empty: '' };

const backlog = [
  item('a', { title: 'filed in spring', priority: 2, description: '# A **bold** plan\n\n- with `code`', labels: ['investigation', 'mcp', 'multi-agent', 'agent-adapter'], updated_at: 'day b' }),
  item('b', { title: 'Waiting on a vendor', priority: 5, labels: ['infrastructure-and-self-hosting-follow-ups'], updated_at: 'day a' }),
  item('c', { title: 'Edited two hours ago', labels: ['bug'], updated_at: 'day c' }),
  item('d', { title: 'From GitHub', priority: 1, external_source: 'github_issues', external_url: 'https://github.com/acme/web/issues/7', labels: ['mcp', 'empty'], description: 'Often' }),
  item('e', { title: 'From a note', priority: 9, external_source: 'obsidian', external_url: 'file:///C:/notes/plan.md', labels: ['infrastructure-and-self-hosting-follow-ups', 'mcp'] }),
  item('f', { title: 'From Jira', external_source: 'jira', external_url: 'https://acme.atlassian.net/browse/WEB-1' }),
  item('g', { title: 'No link', external_source: 'jira', external_url: '' }),
];
const full = { backlog, swimlanes, priorities, labelColors };
const long = { ...full, backlog: Array.from({ length: 60 }, (_, index) => item(`n${index}`, { title: `Row ${index}`, priority: index % 6, labels: index % 3 ? ['mcp'] : [] })) };

const row = (index: number) => `data-testid=backlog-task-row@${index}`;
const box = (index: number) => `data-testid=backlog-task-checkbox@${index}`;
const more = (index: number) => `data-testid=backlog-row-menu-btn@${index}`;
const target = (index: number) => `data-testid=context-move-to-board@${index}`;
const head = (column: string) => click(`data-column-key=${column}`);
const grip = (index: number) => `aria-roledescription=sortable@${index}`;
const edit = 'context-edit-item';
const deletes = 'context-delete-item';

const DELETE = 'backlog:delete';
const BULK_DELETE = 'backlog:bulk-delete';
const PROMOTE = 'backlog:promote';
const REORDER = 'backlog:reorder';
const LIST = 'backlog:list';

const cellWalks = [
  cells('as they are', [click(box(1)), click(box(1)), click('backlog-select-all'), click('backlog-select-all'), click('aria-label=Open in GitHub'), refuse('shell:openExternal', 'no browser'), click('aria-label=Open file'), click('aria-label=Open in Jira')], full),
  cells('selected, with an open menu', [click('backlog-select-all')], { ...full, selected: ['a', 'c', 'gone'], menuItemId: 'c' }),
  cells('with the usual priorities', [], { backlog }),
  cells('none', [click('backlog-select-all')], { ...full, backlog: [], selected: ['gone'] }),
  inBrowser(cells('with dates', [], { backlog: [item('a', { created_at: '2001-02-03T04:05:06.000Z', updated_at: '2011-02-03T04:05:06.000Z' }), item('b', { created_at: '2021-02-03T04:05:06.000Z', updated_at: '' })] })),
  inBrowser(cells('its menu button', [click(more(2)), doubleClick(more(2))], full)),
];

const viewWalks = [
  list('not loaded', [], { ...full, notHydrated: true }),
  list('empty', [clickText('Create your first task')], { ...full, backlog: [] }),
  list('empty with a filter', [], { ...full, backlog: [], query: 'x' }),
  list('nothing found', [], { ...full, query: ' nothing ' }),
  list('nothing with that priority', [], { ...full, priorityFilters: [4] }),
  list('all selected', [
    click('backlog-select-all'), click('bulk-move-to-board-btn'), click('bulk-move-to-board-btn'), click('bulk-delete-btn'), click('bulk-move-to-board-btn'), clickText('Lane plan'), refuse(PROMOTE, 'boom'), click('backlog-select-all'), click('bulk-move-to-board-btn'),
    clickText('Lane todo'), answer(PROMOTE, []),
  ], full),
  list('selected and deleted at once', [click('bulk-delete-btn'), refuse(BULK_DELETE, 'boom'), click('bulk-delete-btn'), answer(BULK_DELETE, null)], { ...full, selected: ['a', 'd'], skipDeleteConfirm: true }),
  list('sorted', [head('updated'), head('updated'), head('updated'), head('title'), head('priority'), head('labels')], full),
  list('found by the search over everything', [], { ...full, query: 'vendor', scrollTo: 'c' }),
  list('found and gone', [], { ...full, query: 'vendor', scrollTo: 'gone' }),
  list('found before it is loaded', [], { ...full, notHydrated: true, scrollTo: 'c' }),
  inBrowser(list('with the letters of the page', [head('updated'), head('title')], {
    ...full, measured: true, backlog: backlog.map((one, index) => ({ ...one, created_at: `20${10 + index}-02-03T04:05:06.000Z`, updated_at: `20${20 - index}-02-03T04:05:06.000Z` })),
  })),
  inBrowser(list('filtered', [], { ...full, query: ' MCP ', priorityFilters: [1, 9] })),
  inBrowser(list('filtered by a description', [], { ...full, query: 'often' })),
  inBrowser(list('filtered by a label', [], { ...full, labelFilters: ['bug', 'mcp'] })),
  inBrowser(list('rows are selected and opened', [click(row(1)), click(row(2)), click(box(2)), click(row(1)), doubleClick(row(3)), click('aria-label=Open in GitHub'), head('updated'), head('updated'), click(row(0)), head('updated')], full)),
  inBrowser(list('the menu of a row by its button', [
    click(more(0)), click(more(0)), click(more(0)), press(more(1)), click(more(1)), press(edit), press('page'), click(more(0)), key(edit, 'ArrowDown'), key(target(0), 'End'), key(deletes, 'ArrowDown'), key(edit, 'ArrowUp'), key(deletes, 'Home'), key(edit, 'x'), key(edit, 'Tab'), click(more(6)), escape,
    click(more(0)), click(edit), click(more(1)), click(deletes), click(more(1)), click(target(1)), answer(PROMOTE, []), click(more(0)), click(target(0)), refuse(PROMOTE, 'boom'),
  ], full)),
  inBrowser(list('the menu button beside a selection', [click(box(0)), click(box(2)), click(more(2)), click(deletes), click(more(4)), click(target(0)), answer(PROMOTE, [])], full)),
  inBrowser(list('the menu of a row by the mouse', [
    contextMenu(row(1)), click(edit), contextMenu(row(2)), press('page'), click(row(0)), contextMenu(row(0)), escape, contextMenu(row(4)), click(deletes), contextMenu(row(4)), click(target(1)), refuse(PROMOTE, 'boom'),
  ], full)),
  inBrowser(list('the menu of several rows', [click(row(0)), click(row(1)), contextMenu(row(1)), click(deletes), contextMenu(row(0)), contextMenu(row(3)), press('page'), click(row(0)), contextMenu(row(0)), click(target(0)), answer(PROMOTE, [])], full)),
  inBrowser(list('deleted without a question', [contextMenu(row(1)), click(deletes), answer(DELETE, null), click(more(0)), click(deletes), refuse(DELETE, 'boom'), click(row(0)), click(row(1)), contextMenu(row(1)), click(deletes), answer(BULK_DELETE, null)], { ...full, skipDeleteConfirm: true })),
  inBrowser(list('the columns to move to and presses beside them', [click('bulk-move-to-board-btn'), press('promote-popover'), press('bulk-delete-btn'), press('page'), click('bulk-move-to-board-btn'), escape], { ...full, selected: ['a'] })),
  inBrowser(list('dragged by the mouse', [
    down(grip(0)), moveTo(0, 4), moveTo(0, 20), moveTo(3, 120), up, answer(REORDER, null),
  ], full)),
  inBrowser(list('dragged to the top by the mouse and refused', [down(grip(3)), moveTo(0, -30), moveTo(0, -300), up, refuse(REORDER, 'boom'), answer(LIST, backlog)], full)),
  inBrowser(list('let go of by the mouse', [down(grip(1)), moveTo(0, 60), escape, up, head('title')], full)),
  inBrowser(list('dragged by the keys', [focus(grip(0)), key(grip(0), ' '), key(grip(0), 'ArrowDown'), key(grip(0), 'ArrowDown'), key(grip(0), ' '), answer(REORDER, null), focus(grip(2)), key(grip(2), ' '), key(grip(2), 'ArrowUp'), escape], full)),
  inBrowser(list('dragged past a hidden one', [down(grip(0)), moveTo(0, 20), moveTo(0, 70), up, answer(REORDER, null)], { ...full, query: 'from' })),
  inBrowser(list('a long list', [click('backlog-select-all'), click(row(3)), contextMenu(row(11)), escape, click(more(12)), escape], long)),
  inBrowser(list('removed with an open menu', [click(more(0)), remove], full)),
];

const at = { ...full, x: 400, y: 300 };
const menuWalks = [
  menu('for one', [click(edit), click(target(1)), click(deletes)], { ...at, count: 1 }),
  menu('for some', [], { ...at, count: 3 }),
  menu('with nowhere to move to', [], { ...at, count: 1, swimlanes: swimlanes.slice(3) }),
  inBrowser(menu('at the corner of the window', [escape, press('page'), press(edit), key(edit, 'ArrowUp'), key(edit, 'Tab')], { ...at, x: 1270, y: 890, count: 2 })),
];

export const backlogList = [...cellWalks, ...viewWalks, ...menuWalks];
