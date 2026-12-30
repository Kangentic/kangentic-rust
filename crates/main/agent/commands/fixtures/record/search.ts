// Finding tasks and backlog items, and the links on a task.
import * as links from '../../../../../../src/main/agent/commands/artifact-params';
import type { TaskArtifact, TaskArtifactInput } from '../../../../../../src/shared/types';
import { DONE, EXECUTING, PLANNING, type Step, type Values, type World, issueLink, row, scenarios, task } from './world';

const FIGMA = 'https://www.figma.com/design/abc/Checkout';
const artifact = (url: string, name: string | null = null, source: TaskArtifact['source'] = 'agent'): TaskArtifact => ({ url, name, source, added_at: 't' });
const entries = (count: number) => Array.from({ length: count }, (_, index) => ({ url: `https://a.dev/${index}` }));
const artifacts = (count: number) => entries(count).map(({ url }) => artifact(url));
const HELD = [artifact(FIGMA, 'Checkout flow'), artifact('https://a.dev/x'), artifact('https://claude.ai/public/artifacts/12', 'One', 'publish'), artifact('http://b.dev/é?q=1#top', null, 'detected'), artifact(`${FIGMA}?node-id=1-2`, null, 'user')];

const LISTS: unknown[] = [
  undefined, null, [], 'x', {}, 5, [null], [5], [[]], ['  '], [' https://a.dev/1 ', 'https://a.dev/1'], [{ url: FIGMA }], [{ url: ` ${FIGMA} `, name: ' Checkout ' }], [{ url: FIGMA, name: null }],
  [{ url: FIGMA, name: '' }], [{ url: FIGMA, name: '  ' }], [{ url: FIGMA, name: 5 }], [{ url: 'ftp://a.dev', name: 5 }], [{ name: 'x' }], [{ url: 5 }], [{ url: '' }], [{ url: 'C:\\dev\\a.png' }], [{ url: `file:///${'é🙂'.repeat(50)}` }],
  [{ url: `https://a.dev/${'x'.repeat(8178)}` }], [{ url: `https://a.dev/${'x'.repeat(8179)}`, name: 'long' }], entries(50), entries(51), [{ url: FIGMA, name: 'One' }, { url: 'nope', name: 'Two' }], ['https://a.dev/1', 5], [['https://a.dev/1']],
];
const ADDED: TaskArtifactInput[][] = [
  [], [{ url: FIGMA }], [{ url: FIGMA, name: 'Checkout flow' }], [{ url: FIGMA, name: ' Other ' }, { url: FIGMA }], [{ url: 'https://a.dev/x', name: 'Named now' }], [{ url: 'https://a.dev/x' }, { url: 'https://a.dev/x', name: 'Later' }],
  [{ url: 'https://a.dev/x', name: 'First' }, { url: 'https://a.dev/x' }], [{ url: 'https://a.dev/new', name: 'x' }, { url: `${FIGMA}?node-id=1-2` }, { url: 'http://b.dev/é?q=1#other' }],
];

const ISSUES = [
  { url: 'https://github.com/a/b/issues/4', display_id: '#4', title: 'It breaks' }, { url: 'https://github.com/a/b/pull/5', display_id: '#5', title: '' },
  { url: 'https://git.dev/a/b/-/merge_requests/6', display_id: '!6', title: null },
].map((values, position) => issueLink('t1', position, values));
const known = (subject: string) => ({ summary: { text: `About ${subject}.`, writtenAt: 't' }, commits: [{ sha: '0123456789abcdef', subject, committedAt: 't' }], commitCount: 2, changedFiles: ['a.ts'], changedFileCount: 1 });

const item = (itemId: string, position: number, values: Values = {}) => row('backlog_tasks', { id: itemId, title: `Item ${itemId}`, position, created_at: 't', updated_at: 't', ...values });
const TASKS = [
  task('t1', 1, { title: 'Login page', description: '  First line.  \n\n  Second  \n', branch_name: 'Login-Page', base_branch: 'main', worktree_path: '/a/.kangentic/worktrees/login-page', pr_url: 'https://github.com/a/b/pull/12', pr_number: 12, artifacts: JSON.stringify(HELD), labels: '["ui"]' }),
  task('t12', 12, { title: 'Straße ÉTÉ', swimlane_id: EXECUTING, description: `${'é🙂'.repeat(200)}`, pr_number: 13, automations_disabled: 1, session_id: 's12', use_worktree: 0 }),
  task('t121', 121, { title: 'Login again', swimlane_id: PLANNING, description: `${'x'.repeat(399)}🙂 tail`, worktree_path: '/a/.kangentic/worktrees/again-1', branch_name: 'again' }),
  task('t4', 4, { title: 'Old login', swimlane_id: DONE, archived_at: 't', branch_name: 'old', pr_number: 0 }),
  task('t5', 5, { title: 'Long one', description: `${'word '.repeat(799)}      ${'y'.repeat(60)}`, swimlane_id: DONE }),
];
const BACKLOG = [item('b1', 0, { title: 'Login ideas', priority: 2, labels: '["ui","Área"]' }), item('b2', 1, { description: 'Some LOGIN text', priority: 9 }), item('b3', 2, { title: 'Other', labels: '["login-x"]' })];
const WORLD: World = {
  rows: { a: [...TASKS, ...ISSUES, ...BACKLOG] }, gitlab: ['https://git.dev'], states: { t1: 'running', t12: 'suspended', t121: 'none', t4: 'running' },
  knowledge: { indexOn: true, summariesOn: true, byTask: { t1: known('login'), t4: known('old') } },
};
const search = (params: Values): Step => ['search_tasks', params];
const find = (params: Values, changes?: World): Step => ['find_task', params, changes];
const current = (params: Values, changes: World = {}): Step => ['get_current_task', params, changes];

const FIND: Step[] = [
  search({ query: 'login' }), search({ query: 'LOGIN', status: 'active' }), search({ query: 'login', status: 'completed', scope: 'board' }), search({ query: 'login', scope: 'backlog' }), search({ query: 'login', status: '', scope: 'elsewhere' }), search({ query: 'login', status: 'other' }),
  search({ query: '#12' }), search({ query: '12' }), search({ query: '#4', status: 'completed' }), search({ query: 'été' }), search({ query: 'área' }), search({ query: ' ' }), search({}), search({ query: null }), search({ query: 5 }), search({ query: ['login'] }), search({ query: 'nowhere' }),
  find({}), find({ displayId: 1 }), find({ displayId: 99, id: 'zz', branch: 'Nope', title: 'NOPE', prNumber: 3 }), find({ id: 't4' }), find({ id: 'b1' }), find({ title: 'LOGIN' }), find({ title: 'login', id: 'b3' }), find({ branch: 'LOGIN' }), find({ prNumber: 13 }), find({ prNumber: 12, displayId: 5 }),
  find({ prNumber: 0 }), find({ displayId: 5 }), find({ title: 'été' }), find({ id: '', branch: '', title: '' }), find({ displayId: null }), find({ displayId: 121 }),
  find({ title: 'login' }, { knowledge: { indexOn: false } }), find({ title: 'login' }, { knowledge: { indexOn: true, summariesOn: false, byTask: {} }, priorities: [{ label: 'Low', color: '#111111' }, { label: 'High', color: '#222222' }] }),
  current({}), current({ cwd: '/a/.kangentic/worktrees/login-page' }), current({ cwd: '/A/.KANGENTIC/WORKTREES/LOGIN-PAGE/src/deep' }), current({ cwd: '/elsewhere/.kangentic/worktrees/again-1/x' }), current({ cwd: '/a/.kangentic/worktrees/page' }), current({ cwd: '/x/.kangentic/worktrees/login-page/a/.kangentic/worktrees/again-1' }),
  current({ branch: 'LOGIN-page' }), current({ branch: 'login' }), current({ branch: 'again', cwd: '/a/.kangentic/worktrees/login-page' }), current({ cwd: '/a' }), current({ cwd: '/a/' }), current({ cwd: '/a', branch: 'nope' }), current({ cwd: '' }),
  current({}, { caller: { callerTaskId: 't5' } }), current({ cwd: '/a/src' }), current({ cwd: '/a' }), current({ branch: 'nope' }), current({ branch: 'old' }), current({ cwd: '/x' }, { caller: { callerTaskId: 'gone' } }),
  ['sql', "UPDATE tasks SET session_id = 's5' WHERE id = 't5'"], current({ cwd: '/a' }), ['sql', `UPDATE swimlanes SET is_archived = 1 WHERE id = '${EXECUTING}'`, "UPDATE swimlanes SET role = NULL WHERE role = 'done'"], current({ cwd: '/a' }), find({ displayId: 12 }), find({ displayId: 5 }),
  current({ cwd: '/a' }, { caller: { callerTaskId: 't5' } }), current({ cwd: '/a/' }), ...[5, ['active'], true, 0].map((status) => search({ query: 'login', status })),
  // A backlog item without labels, a branch nobody has, and a note about what could not be looked up.
  find({ id: 'b2' }), current({ branch: 'nope' }, { caller: { callerTaskId: 't5' } }), current({ branch: 'again' }, { knowledge: { indexOn: false } }),
];

const REMOTE = { hostId: 'host-1', path: '/home/dev/a' };
const onHost: Step[] = [
  find({ id: 't1' }), find({ id: 't121' }), current({ cwd: '/home/dev/a/.kangentic/worktrees/login-page/src' }), current({ cwd: '/home/dev/a' }), current({ cwd: '/home/dev/other' }), current({ branch: 'again' }),
];
const WINDOWS_TASKS = [
  task('t1', 1, { worktree_path: 'C:\\repo\\.kangentic\\worktrees\\one', branch_name: 'one' }), task('t2', 2, { worktree_path: 'C:/repo/.kangentic/worktrees/two' }), task('t3', 3, { session_id: 's' }),
];
const onWindows: Step[] = [
  find({ title: 'task' }), current({ cwd: 'c:\\REPO\\.kangentic\\worktrees\\one\\src' }), current({ cwd: 'C:\\repo\\.kangentic\\worktrees\\two' }), current({ cwd: 'c:/repo' }), current({ cwd: '/home/dev/a/.kangentic/worktrees/one' }), current({ cwd: '/home/dev/a' }),
];

export const search_ = {
  'parse-artifact-inputs': { call: links.parseArtifactInputs, inputs: LISTS.map((list) => [list, 'addArtifacts']) },
  'parse-artifact-urls': { call: links.parseArtifactUrls, inputs: LISTS.map((list) => [list, 'removeArtifacts']) },
  'parse-artifact-renames': { call: links.parseArtifactRenames, inputs: LISTS.map((list) => [list, 'renameArtifacts']) },
  'already-linked-notes': { call: links.alreadyLinkedNotes, inputs: ADDED.flatMap((added) => [[HELD, added, []], [HELD, added, [FIGMA]]]) },
  'unknown-artifact-urls': { call: links.unknownArtifactUrls, inputs: [[HELD, []], [HELD, [FIGMA, 'https://a.dev/X', 'https://A.dev/x', 'nope', 'https://a.dev/x/']], [[], ['https://a.dev/x']]] },
  'artifact-room': {
    call: links.artifactRoomRefusal,
    inputs: [[[], [], []], [artifacts(50), [], []], [artifacts(50), [{ url: 'https://a.dev/1' }], []], [artifacts(50), [{ url: FIGMA }], []], [artifacts(50), [{ url: FIGMA }], ['https://a.dev/1']], [artifacts(49), [{ url: FIGMA }, { url: FIGMA }, { url: 'https://a.dev/z' }], ['nope']]],
  },
  'artifact-lines': { call: links.formatArtifactLines, inputs: [[[]], [HELD]] },
  search: scenarios([[WORLD, FIND], [{ ...WORLD, remote: REMOTE }, onHost]]),
  'search-windows': scenarios([[{ rows: { a: WINDOWS_TASKS }, path: 'C:\\repo' }, onWindows], [{ rows: { a: WINDOWS_TASKS }, path: 'C:\\repo', remote: REMOTE }, onWindows]]),
};
