// The items of the backlog, and their way to the board.
import { HOST, backlogFile, backlogItem, long } from './tasks';
import { type Step, type Values, type World, issueLink, row, scenarios } from './world';

const SCALE = [{ label: 'None', color: '#1' }, { label: 'Low', color: '#2' }, { label: 'High', color: '#3' }];
const listed = (params: Values): Step => ['list_backlog', { priority: null, query: null, ...params }];
const create = (params: Values, changes?: World): Step => ['create_backlog_task', { title: 'New', ...params }, changes];
const update = (params: Values, changes?: World): Step => ['update_backlog_item', { itemId: 'i1', ...params }, changes];
const promote = (itemIds: unknown, column: string | null = null, changes?: World): Step => ['promote_backlog', { itemIds, column }, changes];

const backlogLink = (itemId: string, position: number, values: Values) => issueLink(itemId, position, values).replace('task_id', 'backlog_task_id');
const PR = 'https://github.com/a/b/pull/12';
const ITEMS = [
  backlogItem('i1', 1, { title: 'Second Élan', description: 'About the API', priority: 1, labels: '["ui","Bug"]' }), backlogItem('i2', 0, { title: 'First', priority: 2 }), backlogItem('i3', 2, { title: 'Third', priority: 7, external_id: '12', external_source: 'github', external_repository: 'a/b', external_url: PR }), backlogItem('i4', 3, { title: 'Fourth', external_url: '' }),
];
const FILES: World = {
  disk: { '/a/.kangentic/backlog/i1/a.txt': 'one', '/a/.kangentic/backlog/i1/b.png': 'two', 'C:/files/a.txt': 'file' },
  rows: { a: [...ITEMS, backlogFile('f1', 'i1', 'a.txt', '/a/.kangentic/backlog/i1/a.txt'), backlogFile('f2', 'i1', 'b.png', '/a/.kangentic/backlog/i1/b.png'), backlogFile('f3', 'i2', 'lost.txt', '/a/.kangentic/backlog/i2/lost.txt'), backlogLink('i1', 0, { url: 'https://github.com/a/b/issues/2', display_id: '#2' })] },
};
const attach = [{ filePath: 'C:/files/a.txt' }, { filePath: 'C:/files/none.txt' }];

const listSteps: Step[] = [
  ['list_backlog', {}], listed({}), ...[1, 0, 7, 5].map((priority) => listed({ priority })), ...['second', 'ÉLAN', 'api', 'BUG', 'nothing', ''].map((query) => listed({ query })), listed({ priority: 1, query: 'nope é' }), listed({ priority: 2, query: 'first' }),
];
const createSteps: Step[] = [
  ['create_backlog_task', {}], create({ title: ' ' }), create({}), create({ title: long(250, 'é'), description: long(10_050) }), create({ title: 5, description: 6 }), ...[0, 2, 3, -1, null].map((priority) => create({ priority })), create({ labels: 5 }), create({ labels: ['a', { name: 'b', color: '#00ff00' }] }), create({ labels: null }),
  create({ attachments: attach }), create({ attachments: [] }), create({}, { staged: [{ path: 'up.txt', text: 'phone' }] }),
  create({ title: long(199) + '\u{1F600}', description: long(9_999) + '\u{1F600}' }, { staged: [] }),
  // A write the database turns down is told.
  ['sql', "CREATE TRIGGER no_items BEFORE INSERT ON backlog_tasks BEGIN SELECT RAISE(ABORT, 'disk full'); END"], create({}),
];
const updateSteps: Step[] = [
  ['update_backlog_item', {}], update({ itemId: '' }), update({ itemId: 'nope', title: 'x' }), update({}), update({ title: 'Renamed' }), update({ title: long(250) }), update({ description: long(10_050) }), update({ title: 5, description: 6 }), update({ title: '', description: '' }), ...[0, 2, 3].map((priority) => update({ priority })), update({ labels: 'x' }), update({ labels: ['a', { name: 'b', color: '#00ff00' }] }), update({ labels: [] }),
  update({ attachments: [] }), update({ attachments: attach }), update({ attachments: [attach[1]] }), update({ attachments: attach, title: 'Both', priority: 1 }), update({ title: 'None', attachments: [attach[1], { filePath: 'C:/files' }] }), update({}, { staged: [{ path: 'up.txt', name: 'Up.txt', text: 'phone' }] }),
  update({ title: long(199) + '\u{1F600}', description: long(9_999) + '\u{1F600}' }, { staged: [] }), update({ itemId: 5, title: 'x' }), update({ itemId: 0, title: 'x' }),
  // Writes the database turns down.
  ['sql', "CREATE TRIGGER no_files BEFORE INSERT ON backlog_attachments BEGIN SELECT RAISE(ABORT, 'disk full'); END"], update({ attachments: [attach[0]] }),
  ['sql', "CREATE TRIGGER no_changes BEFORE UPDATE ON backlog_tasks BEGIN SELECT RAISE(ABORT, 'disk full'); END"], update({ title: 'Lost' }),
];
const promoteSteps: Step[] = [
  ['promote_backlog', {}], promote([]), promote(['nope']), promote(['nope', 'i4'], 'Nowhere'), promote(['i4'], 'Done'), promote(['nope', 'i4', 'i4', 'gone']), promote(['i1', 'i2'], ' executing '), promote(['i1', 'i2'], 'executing'), promote(['i3']),
];
const hostFiles: World = { host: { listening: [], files: { '/home/dev/a.txt': 'host' } } };
const onHost = [{ filePath: '/home/dev/a.txt' }, { filePath: '/home/dev/b.txt' }];

export const backlog = {
  'backlog-list': scenarios([[{ priorities: SCALE, rows: { a: ITEMS } }, listSteps], [{}, [listed({}), listed({ query: 'x' })]]]),
  'backlog-create': scenarios([[{ priorities: SCALE, disk: { 'C:/files/a.txt': 'file' } }, createSteps], [{ remote: HOST, host: null }, [create({ attachments: onHost }), create({ attachments: onHost }, hostFiles)]]]),
  'backlog-update': scenarios([[{ ...FILES, priorities: SCALE }, updateSteps], [{ ...FILES, remote: HOST, ...hostFiles }, [update({ attachments: onHost })]]]),
  'backlog-delete': scenarios([[FILES, [{}, { itemId: '' }, { itemId: 'nope' }, { itemId: 'i1' }, { itemId: 'i2' }, { itemId: 'i1' }, { itemId: 5 }, { itemId: 0 }].map((params): Step => ['delete_backlog_item', params])]]),
  'backlog-promote': scenarios([
    [FILES, promoteSteps], [FILES, [promote([5]), promote([5, 'i4', null, 1.5])]], [{ ...FILES, promoted: { sql: `UPDATE tasks SET pr_url = '${PR}', pr_number = 12 WHERE external_id = '12'` }, pullRequest: { status: 'linked', sql: ["UPDATE tasks SET pr_state = 'open' WHERE pr_number = 12"] } }, [promote(['i3', 'i4'])]],
    [{ ...FILES, promoted: { error: 'The table is locked.' } }, [promote(['i3'])]], [{ rows: { a: [row('backlog_tasks', { id: 'only', title: 'Only', description: 'd', priority: 0, labels: '[]', position: 0, created_at: 't', updated_at: 't' })] } }, [promote(['only'], '')]],
  ]),
};
