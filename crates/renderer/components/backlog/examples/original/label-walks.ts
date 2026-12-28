// The ways through the menus for labels and priorities and the colors to pick from, among them those of
// `tests/ui/{backlog,backlog-list-columns,done-card-labels}.spec.ts` that happen in the menus.
import type { Step } from './walk';
import { answer, blur, click, clickText, down, enter, escape, focus, inBrowser, key, moveTo, press, refuse, remove, type, up, walk } from './steps';

const labels = walk('labels');
const priorities = walk('priorities');
const card = (id: string, priority: number, ...names: string[]) => ({
  id, title: `Card ${id}`, description: '', priority, labels: names, position: 0, assignee: null, due_date: null, item_type: null, external_id: null, external_source: null,
  external_url: null, sync_status: null, external_metadata: null, attachment_count: 0, created_at: '2026-01-01T00:00:00.000Z', updated_at: '2026-01-01T00:00:00.000Z',
});
const field = 'tag=input';
const change = (row: number) => click(`aria-label=Change color@${row}`);
const rename = (row: number) => click(`aria-label=Rename@${row}`);
const custom = click('aria-label=Custom color');

const LIST = 'backlog:list';
const RENAME = 'backlog:renameLabel';
const DELETE = 'backlog:deleteLabel';
const openLabels = click('manage-labels-btn');
const deleteLabel = (row: number) => click(`aria-label=Delete label@${row}`);
const backlog = [card('a', 0, 'web', 'Bug'), card('b', 1, 'web'), card('c', 3, 'file10', 'file2', '\u00c4pfel')];
const labelColors = { web: '#3b82f6', unused: '#ABCDEF', odd: '' };
const labelled = { backlog, labelColors };

const labelWalks = [
  labels('the first ones', [
    openLabels, clickText('Add Label'), type(field, '  '), enter(field), type(field, ' web '), enter(field), clickText('Add Label'), type(field, 'Bug'), blur(field), clickText('Add Label'), blur(field),
    clickText('Add Label'), type(field, 'web'), enter(field), clickText('Add Label'), type(field, 'no'), openLabels,
  ]),
  labels('a new name', [
    openLabels, rename(5), type(field, ' site '), enter(field), answer(RENAME, 2), answer(LIST, [card('a', 0, 'site', 'Bug')]), rename(0), type(field, 'Defect'), blur(field), answer(RENAME, 1), refuse(LIST, 'boom'),
    rename(1), enter(field), rename(1), type(field, ' '), enter(field), rename(1), type(field, 'y'), enter(field), refuse(RENAME, 'boom'),
  ], labelled),
  labels('renamed to one that is there', [openLabels, rename(6), type(field, 'unused'), enter(field), answer(RENAME, 2), answer(LIST, [])], labelled),
  labels('deleted', [
    openLabels, deleteLabel(6), clickText('Cancel'), deleteLabel(6), clickText('Delete'), answer(DELETE, 2), answer(LIST, backlog.slice(2)), deleteLabel(0), clickText('Delete'), refuse(DELETE, 'boom'), clickText('Delete'), answer(DELETE, 1), answer(LIST, []),
    deleteLabel(1), click('type=checkbox'), clickText('Delete'), answer(DELETE, 0), answer(LIST, []),
  ], labelled),
  labels('deleted without a question', [openLabels, deleteLabel(4), answer(DELETE, 0), deleteLabel(0), remove, answer(DELETE, 1)], { ...labelled, skipDeleteConfirm: true }),
  labels('a color', [
    openLabels, change(0), click('tag=button@3'), change(6), custom, type(field, '#12345'), blur(field), type(field, '#12345G'), type(field, '#ABCDEF'), blur(field), custom, custom, click('tag=button@26'), change(5), custom,
  ], labelled),
  labels('a color by the keys', [
    openLabels, change(6), custom, key('aria-label=Hue', 'ArrowRight'), key('aria-label=Hue', 'ArrowDown'), key('aria-label=Hue', 'ArrowLeft'), key('aria-label=Color', 'ArrowLeft'), key('aria-label=Color', 'ArrowDown'), key('aria-label=Color', 'ArrowRight'),
    key('aria-label=Color', 'ArrowUp'), key('aria-label=Color', 'ArrowUp'), key('aria-label=Color', 'ArrowUp'), key('aria-label=Color', 'Enter'), type(field, '#808080'), key('aria-label=Hue', 'ArrowRight'), key('aria-label=Hue', 'ArrowLeft'), key('aria-label=Hue', 'ArrowLeft'),
    key('aria-label=Color', 'ArrowRight'), type(field, '#000000'), key('aria-label=Color', 'ArrowRight'), key('aria-label=Color', 'ArrowUp'),
  ], labelled),
  labels('every sixth of the hues by the keys', [
    openLabels, change(6), custom, ...['#90c040', '#40c090', '#4090c0', '#9040c0', '#c04090', '#c09040'].flatMap((hex) => [type(field, hex), key('aria-label=Color', 'ArrowLeft'), key('aria-label=Hue', 'ArrowRight'), key('aria-label=Hue', 'ArrowRight')]),
  ], labelled),
  labels('in the toolbar', [openLabels, openLabels], { ...labelled, inToolbar: true, labelHidden: true }),
  inBrowser(labels('a press beside it, and Escape', [
    openLabels, press('labels-popover-footer'), press('page'), openLabels, escape, openLabels, clickText('Add Label'), type(field, 'new'), escape, openLabels, enter(field), rename(0), type(field, 'x'), key(field, 'Escape'), openLabels, change(0), escape, openLabels, change(0), press('aria-label=Change color'), press('labels-popover-footer'),
    change(0), press('aria-label=Custom color'), press('page'), openLabels, deleteLabel(0), escape, clickText('Cancel'),
  ], labelled)),
  inBrowser(labels('a color by the mouse', [
    openLabels, change(6), custom, down('aria-label=Hue'), moveTo(20, 40), moveTo(-20, 0), moveTo(900, 0), up, moveTo(0, 0), down('aria-label=Color'), moveTo(30, -20), moveTo(-900, -900), moveTo(900, 900), moveTo(40, 30), up, down('aria-label=Hue'), moveTo(10, 0), up,
  ], labelled)),
];

const REMAP = 'backlog:remapPriorities';
const openPriorities = click('manage-priorities-btn');
const deletePriority = (row: number) => click(`aria-label=Delete priority@${row}`);
const grip = (row: number) => `aria-roledescription=sortable@${row}`;
const own = [{ label: 'None', color: '#6b7280' }, { label: 'Priority 1', color: '#123' }, { label: 'My "own"', color: 'red' }];
const cards = { backlog: [card('a', 3), card('b', 3), card('c', 1)] };

const priorityWalks = [
  priorities('more of them', [openPriorities, click('add-priority'), click('add-priority'), click('add-priority'), rename(0), type(field, 'Now'), enter(field), openPriorities]),
  priorities('a new name', [
    openPriorities, rename(1), type(field, ' Priority 9 '), enter(field), rename(1), enter(field), rename(1), type(field, 'Low'), blur(field), rename(4), type(field, 'Nothing'), enter(field),
  ]),
  priorities('a color', [openPriorities, change(2), click('tag=button@8'), change(0), custom, change(1), custom], { priorities: own }),
  // `red` is no hex color, and neither is what comes of it. The browser keeps the color it has.
  inBrowser(priorities('a color by its name', [openPriorities, change(0), custom, key('aria-label=Hue', 'ArrowRight'), change(1)], { priorities: own })),
  priorities('deleted', [
    openPriorities, deletePriority(1), clickText('Cancel'), deletePriority(1), clickText('Delete'), answer(REMAP, 2), answer(LIST, []), deletePriority(2), clickText('Delete'), refuse(REMAP, 'boom'), click('type=checkbox'), clickText('Delete'), answer(REMAP, 0),
    answer(LIST, []), deletePriority(0), answer(REMAP, 0), answer(LIST, []), deletePriority(0), remove, answer(REMAP, 0),
  ], cards),
  priorities('a name of its own is deleted', [openPriorities, deletePriority(0), clickText('Delete'), answer(REMAP, 0), answer(LIST, [])], { priorities: own }),
  priorities('in the toolbar', [openPriorities, openPriorities], { inToolbar: true, labelHidden: true }),
  inBrowser(priorities('sorted by the mouse', [
    openPriorities, down(grip(0)), moveTo(0, 4), moveTo(0, 20), moveTo(3, 80), up, answer(REMAP, 0), answer(LIST, []), down(grip(3)), moveTo(0, -30), moveTo(0, -300), up, answer(REMAP, 0), answer(LIST, []), down(grip(2)), moveTo(0, 300), up, down(grip(1)), moveTo(0, 40), escape, up, press('page'), press('page'),
    openPriorities, down(grip(1)), moveTo(0, 50), up, refuse(REMAP, 'boom'),
  ])),
  inBrowser(priorities('sorted by the keys', [
    openPriorities, focus(grip(0)), key(grip(0), ' '), key(grip(0), 'ArrowDown'), key(grip(0), 'ArrowDown'), key(grip(0), ' '), answer(REMAP, 0), answer(LIST, []), focus(grip(3)), key(grip(3), ' '), key(grip(3), 'ArrowDown'), key(grip(3), 'ArrowUp'), escape, escape,
  ])),
] satisfies { steps: Step[] }[];

export const labelsAndPriorities = [...labelWalks, ...priorityWalks];
