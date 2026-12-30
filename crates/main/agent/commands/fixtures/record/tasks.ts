// Tasks that agents create, change, link, move and delete.
import { computeUpdatedDescription } from '../../../../../../src/main/agent/commands/task-commands';
import type { BoardProfile, ResolveIssueLinkResult } from '../../../../../../src/shared/types';
import { B_EXECUTING, B_TO_DO, CODE_REVIEW, DONE, EXECUTING, PLANNING, TESTING, TO_DO, type Step, type Values, type World, issueLink, row, scenarios, session, task } from './world';

export const long = (length: number, text = 'x') => text.repeat(length);
export const HOST = { hostId: 'host-1', path: '/home/dev/a' };
const SCALE = [{ label: 'None', color: '#1' }, { label: 'Low', color: '#2' }, { label: 'High', color: '#3' }];
const PROFILES = [{ id: 'p1', name: 'Careful', columns: {} }, { id: 'p2', name: 'Fast', columns: {} }] as unknown as BoardProfile[];
const PR = 'https://github.com/a/b/pull/12';
const FIGMA = 'https://www.figma.com/design/abc/Checkout';
/** A task that another agent calls about. */
const byAgent = (taskId: string | null, more: Values = {}): World => ({ caller: { callerTaskId: taskId, callerKind: 'agent', ...more } });
const NOBODY: World = { caller: {} };

const create = (params: Values, changes?: World): Step => ['create_task', { title: 'New', column: null, branchName: null, baseBranch: null, useWorktree: null, attachments: null, priority: null, ...params }, changes];
const createSteps: Step[] = [
  ['create_task', {}], create({ title: ' ' }), create({}), create({ title: `  ${long(250, 'é')}  `, description: 'What to do' }), create({ title: 5, description: 6 }), create({ title: long(198) + '😀more' }),
  create({ labels: 'ui' }), create({ labels: ['ui', { name: ' API ', color: '#ff0000' }, { name: 'plain' }, '', 'ui'] }), create({ labels: [] }),
  ...[0, 2, 3, -1, 1.5].map((priority) => create({ priority })),
  create({ profile: 'careful' }), create({ profile: 'p2' }), create({ profile: 'Nobody' }), create({ profile: '' }),
  create({ column: 'Executing' }), create({ column: ' executing ' }), create({ column: 'Done' }), create({ column: 'Nowhere' }), create({ column: '' }),
  create({ description: long(27_500) }), create({ description: long(27_501) }), create({ column: ' BACKLOG ', description: long(10_001) }), create({ column: 'Backlog', description: 'Later', labels: ['x'], priority: 1, branchName: 'held' }), create({ column: 'Backlog' }),
  create({ agentOverride: 'codex', modelOverride: 'm', effortOverride: 'high', permissionMode: 'plan', autoCommand: '/go', runMode: 'agent_override', baseBranch: 'dev', useWorktree: true, branchName: 'mine' }), create({ agentOverride: '', modelOverride: '', effortOverride: '', permissionMode: '', autoCommand: '', runMode: '', baseBranch: '', useWorktree: false, branchName: '' }), create({ runMode: 'column_settings' }),
  ...[true, false, null, 'yes', 1].map((automationsDisabled) => create({ automationsDisabled })),
  create({ artifacts: [FIGMA] }), create({ artifacts: [{ url: FIGMA, name: ' Flow ' }, 'https://a.dev/x', FIGMA], automationsDisabled: true }), create({ artifacts: ['nope'] }), create({ artifacts: 'x' }), create({ artifacts: [] }),
  create({ prUrl: PR }), create({ prUrl: PR, prNumber: 7 }), create({ prNumber: 9 }), create({ prUrl: 'https://a.dev/x' }), create({ prUrl: '' }), create({ prUrl: PR }, { pullRequest: { status: 'linked', sql: ["UPDATE tasks SET pr_state = 'open' WHERE title = 'New' AND pr_number = 12"] } }), create({ prUrl: PR }, { pullRequest: { error: 'No answer.' } }),
  create({ branchName: 'free' }), create({ branchName: 'held' }, { holders: { held: '/a/.kangentic/worktrees/3' } }), create({ branchName: 'held' }, { noGit: true }), create({ branchName: 'held' }, { noGit: false, branchError: { host: false, message: 'git broke' } }), create({ branchName: 'held' }, { branchError: { host: true, message: 'The link is down.' } }), create({ branchName: 'held', column: 'Nowhere' }),
  create({ title: long(199) + '\u{1F600}' }),
  ['sql', "UPDATE swimlanes SET name = 'Shipped' WHERE role = 'done'"], create({ column: 'shipped' }), create({ column: 'Done' }),
];
const fileSteps = (command: string, params: Values): Step[] => [
  [command, { ...params, attachments: [{ filePath: 'C:/files/a.txt' }] }], [command, { ...params, attachments: [{ filePath: 'C:\\files\\b.PNG', filename: 'shot.png' }, { filePath: 'C:/files/none.txt' }, { filePath: 'C:/files' }] }],
  [command, { ...params, attachments: [{ filePath: 'C:/files/none.txt' }] }], [command, { ...params, attachments: [] }], [command, { ...params, attachments: [{ filePath: 'C:/files/a.txt' }] }, { staged: [{ path: 'phone/up.pdf', text: 'pdf' }, { path: 'x', name: 'Name.md', text: '' }] }], [command, params],
];
const DISK = { 'C:/files/a.txt': 'one é', 'C:/files/b.PNG': 'two' };
const hostSteps = (command: string, params: Values): Step[] => [
  [command, { ...params, attachments: [{ filePath: '/home/dev/a.txt' }] }], [command, { ...params, attachments: [{ filePath: '/home/dev/a.txt' }] }, { staged: [{ path: 'up.txt', text: 'phone' }] }],
  [command, { ...params, attachments: [{ filePath: '/home/dev/a.txt', filename: 'b.txt' }, { filePath: '/home/dev/none' }, { filePath: '/etc/shadow' }, { filePath: '/home/dev/big' }, { filePath: '/home/dev/cut' }, { filePath: '/home/dev/lost' }, { filePath: '/home/dev/empty.png' }, { filePath: '/home/dev/x\\y.md' }] },
    { staged: [], host: { listening: [], files: { '/home/dev/a.txt': 'host é', '/etc/shadow': { lines: ['refused'] }, '/home/dev/big': { lines: ['size:99999999', 'toobig'] }, '/home/dev/cut': { lines: ['size:9', 'out:'] }, '/home/dev/lost': { error: 'The link is down.' }, '/home/dev/empty.png': '', '/home/dev/x\\y.md': 'm' } } }],
  [command, { ...params, attachments: [{ filePath: '/home/dev/none' }] }], [command, { ...params, attachments: [] }],
  // A file that came with the call, and none that the host has to hand over.
  [command, params, { staged: [{ path: 'up.txt', text: 'phone' }] }],
];

/** Lets a row name one that is not there. */
const LOOSE = 'PRAGMA foreign_keys = OFF';
const describedBy = (description: string): string[] => [task('t1', 1, { description }), task('t2', 2, { swimlane_id: EXECUTING }), task('t3', 3)];
const update = (params: Values, changes?: World): Step => ['update_task', { taskId: 't1', ...params }, changes];
const updateSteps: Step[] = [
  ['update_task', {}], update({ taskId: '' }), update({ taskId: 'nope' }), update({}), update({ taskId: '#1', title: 'Renamed' }), update({ title: long(250) }), update({ title: 5 }), update({ title: '' }),
  update({ labels: 'x' }), update({ labels: ['a', { name: 'b', color: '#00ff00' }] }), update({ labels: [] }), ...[0, 2, 3, -1].map((priority) => update({ priority })),
  update({ agent: 'codex', baseBranch: 'dev', useWorktree: true }), update({ useWorktree: false, agent: '', baseBranch: '' }), update({ permissionMode: 'plan' }), update({ permissionMode: null }),
  update({ model: 'm' }), update({ model: 'm' }), update({ effort: 'high' }), update({ model: null, effort: null }), update({ profile: 'fast' }), update({ profile: 'Nobody' }), update({ profile: null }), update({ profile: '' }), update({ runMode: 'agent_override' }), update({ runMode: 'agent_override', title: 'Same mode' }),
  ['sql', "UPDATE tasks SET session_id = 's1' WHERE id = 't1'"], update({ model: 'n' }), update({ runMode: 'column_settings' }), update({ automationsDisabled: true }), update({ automationsDisabled: true }, { holdRefusals: { t1: 'It is in a workflow.' } }), update({ automationsDisabled: false }), update({ automationsDisabled: false }, { holdRefusals: { t1: 'It is in a workflow.' } }), update({ automationsDisabled: 'no' }), update({ automationsDisabled: null }),
  update({ prUrl: PR }), ['sql', "UPDATE tasks SET pr_state = 'open', pr_merge_readiness = 'ready', pr_head_sha = 'x' WHERE id = 't1'"], update({ prUrl: PR }), update({ prUrl: PR, prNumber: 12 }), update({ prNumber: 12 }), ['sql', "UPDATE tasks SET pr_state = 'open', pr_merge_readiness = 'ready' WHERE id = 't1'"], update({ prUrl: 'https://github.com/a/b/pull/13' }), update({ prUrl: 'https://a.dev/x' }), update({ prUrl: PR, prNumber: 5 }), update({ prUrl: '' }), update({ prUrl: '  ', prNumber: 0 }),
  update({ prNumber: 4 }, { pullRequest: { status: 'linked', sql: ["UPDATE tasks SET pr_state = 'merged' WHERE id = 't1'"] } }), update({ title: 'Every one', description: 'd', prUrl: PR, prNumber: 1, agent: 'claude', priority: 1, labels: ['z'], baseBranch: 'b', useWorktree: true, model: 'q', effort: 'low', permissionMode: 'default', profile: 'Careful', runMode: 'agent_override', automationsDisabled: false }, { pullRequest: { status: 'not-found' } }),
  update({ title: long(199) + '\u{1F600}' }), update({ runMode: null }), update({ runMode: null, title: 'Lost' }), update({ runMode: null, profile: null }), update({ runMode: null, profile: 'fast' }), update({ runMode: null, model: 'z' }), update({ runMode: null, effort: null }), update({ runMode: null, permissionMode: 'plan' }),
];
const planSteps: Step[] = [
  update({ planApproval: 'sometimes' }), update({ planApproval: 'automatic' }), update({ planApproval: 5 }), ['sql', "UPDATE tasks SET workflow_id = 'w1' WHERE id = 't1'", "UPDATE tasks SET workflow_id = 'w2', workflow_project_id = 'b' WHERE id = 't2'"],
  update({ planApproval: 'automatic' }), update({ planApproval: 'manual', title: 'Both' }), update({ taskId: 't2', planApproval: 'manual' }), update({ planApproval: null }), update({ planApproval: 'automatic', attachments: [{ filePath: 'C:/none' }] }), update({ planApproval: 'manual' }, { planRefusal: 'It has passed its plan column.' }),
];
const editSteps: Step[] = [
  update({ descriptionEdits: [{ find: 'one', replace: '1' }] }), update({ descriptionEdits: [{ find: 'nowhere', replace: '' }] }), update({ descriptionEdits: [{ find: 'two', replace: '2' }, { find: 'e', replace: 'x' }], title: 'Lost' }), update({ appendDescription: '\nMore.' }), update({ appendDescription: '' }), update({ appendDescription: '', title: 'T' }),
  update({ descriptionEdits: [{ find: '1', replace: '1' }] }), update({ descriptionEdits: [{ find: '1', replace: 'one' }], appendDescription: ' End' }), update({ description: long(27_501) }), update({ description: long(27_500) }), update({ appendDescription: 'y' }), update({ description: 7 }), update({ description: '' }),
];
/** What a phone can send. */
const looseEdits: Step[] = [
  update({ descriptionEdits: [{ find: 'one' }] }), update({ descriptionEdits: [{ find: 'two', replace: null }] }), update({ descriptionEdits: [{ find: 'three', replace: 5 }] }), update({ descriptionEdits: [{ find: 'four', replace: ['a', 'b'] }] }), ...[5, true, 0, false, ['x']].map((appendDescription) => update({ appendDescription })),
];
const NOTED: World = { rows: { a: describedBy('one two three') }, states: { t1: 'running' }, disk: DISK, ...byAgent('t2') };
const noteSteps: Step[] = [
  update({ title: 'No note' }), update({ description: 'All new' }), update({ descriptionEdits: [{ find: 'All', replace: 'Some' }], appendDescription: ' text' }, { states: { t1: 'starting' } }), update({ appendDescription: '!' }, { states: { t1: 'queued' } }), update({ appendDescription: '!' }, { states: { t1: 'suspended' } }), update({ appendDescription: '!' }, { states: { t1: 'none' } }), update({ attachments: [{ filePath: 'C:/files/a.txt' }] }, { states: { t1: 'running' } }),
  update({ appendDescription: '?' }, byAgent(null)), update({ appendDescription: '?' }, byAgent('gone')), update({ appendDescription: '?' }, byAgent('t1')), update({ appendDescription: '?' }, NOBODY), update({ appendDescription: '?' }, { ...byAgent('t2'), noteError: 'No room.' }),
  ['sql', LOOSE, "UPDATE tasks SET swimlane_id = 'lost' WHERE id = 't1'"], update({ appendDescription: '?' }, { noteError: '' }),
];
const held = (count: number) => JSON.stringify(Array.from({ length: count }, (_, index) => ({ url: `https://a.dev/${index}`, name: index ? null : 'First', source: 'user', added_at: 't' })));
const artifactSteps: Step[] = [
  update({ addArtifacts: ['nope'] }), update({ removeArtifacts: 5 }), update({ renameArtifacts: ['x'] }), update({ removeArtifacts: ['https://a.dev/x'] }), update({ renameArtifacts: [{ url: FIGMA, name: 'x' }] }), update({ addArtifacts: [{ url: FIGMA, name: 'Flow' }, 'https://a.dev/x'] }), update({ addArtifacts: [{ url: FIGMA, name: 'Other' }] }), update({ addArtifacts: [{ url: FIGMA, name: 'Other' }], title: 'Titled' }),
  update({ removeArtifacts: ['https://b.dev', 'https://c.dev'] }), update({ removeArtifacts: ['https://b.dev'] }), update({ renameArtifacts: [{ url: FIGMA, name: 'Flow' }, { url: 'https://a.dev/x', name: '' }] }), update({ renameArtifacts: [{ url: FIGMA, name: 'Better' }] }), update({ renameArtifacts: [{ url: 'https://b.dev', name: 'x' }] }), update({ removeArtifacts: ['https://a.dev/x'], addArtifacts: [{ url: 'https://a.dev/x', name: 'Again' }] }), update({ addArtifacts: [], removeArtifacts: [], renameArtifacts: [] }), update({ addArtifacts: [{ url: FIGMA, name: 'y' }], attachments: [{ filePath: 'C:/none' }] }),
  update({ taskId: 't2', addArtifacts: [FIGMA] }), update({ taskId: 't2', addArtifacts: [FIGMA], removeArtifacts: ['https://a.dev/0'] }),
];

const link = (params: Values, changes?: World): Step => ['link_pr', { taskId: 't1', ...params }, changes];
const found = (sql?: string, more: Values = {}): World => ({ pullRequest: { status: 'linked', ...(sql ? { sql: [`UPDATE tasks SET ${sql} WHERE id = 't1'`] } : {}), ...more } as World['pullRequest'] });
const answered = (status: string, message?: string, more: Values = {}): World => ({ pullRequest: { status, message, ...more } as World['pullRequest'] });
const linkSteps: Step[] = [
  ['link_pr', {}], link({ taskId: 'nope' }), link({}), ...[5, '--force', 'a b', ' ', '-x', 'é', ['x', 1], { b: 1, 2: 'é' }, true].map((branch) => link({ branch })), link({ branch: '' }), link({ branch: null }), link({ branch: ' feature/x ' }), link({ branch: 'feature/x' }), link({ branch: 'main' }, { baseBranch: 'main' }), ['sql', "UPDATE tasks SET resolved_base_branch = 'dev' WHERE id = 't1'"], link({ branch: 'dev' }), link({ branch: 'main' }), ['sql', "UPDATE tasks SET base_branch = 'top', branch_name = 'mine' WHERE id = 't1'"], link({ branch: 'top' }), link({ branch: 'dev' }), link({ branch: 'mine' }),
  link({}, found(`pr_url = '${PR}', pr_number = 12, pr_state = 'open', pr_merge_readiness = 'ready'`)), link({}, answered('unchanged')), link({}, found("pr_state = 'merged'")), link({}, found("pr_state = NULL, pr_merge_readiness = 'blocked'")), link({}, answered('linked', undefined, { noTask: true })),
  link({}, answered('resolver-unavailable')), link({}, answered('resolver-unavailable', 'Install gh.')), link({}, answered('transient-error')), link({}, answered('transient-error', 'Slow.')), link({}, answered('no-anchor')), link({}, answered('not-found')), link({}, { pullRequest: { error: 'It broke.' } }),
  ['sql', "UPDATE tasks SET pr_number = NULL, pr_url = NULL, worktree_path = '/a/w', head_sha = '0123456789' WHERE id = 't1'"], link({}, answered('not-found')), link({}, answered('not-found', undefined, { noTask: true })), link({ taskId: 't2' }),
  ...[5, ' ', 'nope', 'https://a.dev/pull/12', 'https://github.com/a/b/issues/12', 'https://github.com/a/b'].map((prUrl) => link({ prUrl })), link({ prUrl: ` ${PR}/files#x ` }), link({ prUrl: PR }), link({ prUrl: `${PR}\t` }, found("pr_state = 'open'")), link({ prUrl: 'https://github.com/a/b/pull/14' }), link({ prUrl: 'https://github.com/a/b/pull/15' }, { pullRequest: { error: 'It broke.' } }), link({ prUrl: 'https://github.com/a/b/pull/16' }, answered('unchanged')), link({ prUrl: 'https://github.com/a/b/pull/17' }, answered('resolver-unavailable', undefined, { noTask: true })),
  link({ prUrl: 'https://gitlab.com/a/b/-/merge_requests/3' }, answered('unchanged')), link({ prUrl: 'https://dev.azure.com/org/p/_git/r/pullrequest/4', branch: 'other' }), link({ prUrl: 'https://bitbucket.org/a/b/pull-requests/5' }),
  link({ taskId: 't3', prUrl: 'https://github.com/a/b/pull/1' }), link({ taskId: 't3', prUrl: 'https://git.a.dev/G/R/-/merge_requests/8' }),
];
const LINKED: World = { gitlab: ['https://git.a.dev'], rows: { a: [
  ...describedBy(''), issueLink('t3', 0, { url: 'https://github.com/a/b/pull/1', display_id: '#1' }), issueLink('t3', 1, { url: 'https://github.com/a/b/issues/2', display_id: '#2' }), issueLink('t3', 2, { url: 'https://git.a.dev/g/r/-/merge_requests/8', display_id: '!8', tracker: 'gitlab' }), issueLink('t3', 3, { url: 'https://github.com/c/d/issues/2', display_id: '#2', repository: 'c/d' }), issueLink('t3', 4, { url: 'https://github.com/e/f/issues/9', display_id: '#9', repository: null }), issueLink('t3', 5, { url: 'https://github.com/g/h/issues/9', display_id: '#9', repository: 'g/h' }),
] } };
const issue = (params: Values, changes?: World): Step => ['link_issue', { taskId: 't1', ...params }, changes];
const resolved = (number: number, more: Values = {}): ResolveIssueLinkResult => ({ ok: true, link: { url: `https://github.com/a/b/issues/${number}`, tracker: 'github', issue_id: String(number), repository: 'a/b', display_id: `#${number}`, title: `Issue ${number}`, state: null, ...more } }) as unknown as ResolveIssueLinkResult;
const issueSteps: Step[] = [
  ['link_issue', {}], ['link_issue', { taskId: 5, issue: 6 }], issue({}), issue({ issue: ' ' }), issue({ taskId: 'nope', issue: '#1' }), issue({ issue: ' #5 ' }), issue({ issue: '#5' }), issue({ issue: '#6' }), issue({ issue: '#7' }), issue({ issue: '#8' }), ['sql', `UPDATE tasks SET pr_url = '${PR}' WHERE id = 't1'`], issue({ issue: '#8', remove: 'yes' }), issue({ issue: '#6' }, { during: ["DELETE FROM tasks WHERE id = 't1'"] }),
  ...['nope', '#2', '#9', 'https://github.com/a/b/issues/2', 'https://GitHub.com/A/B/pull/1/files', 'https://git.a.dev/G/R/-/merge_requests/8/diffs', '!8', '#2', '#9', 'https://github.com/g/h/issues/9', '#9', 'say "x"'].map((text) => issue({ taskId: 't3', issue: text, remove: true })),
];

const move = (params: Values, changes?: World): Step => ['move_task', { taskId: 't1', ...params }, changes];
const lane = (taskId: string, number: number, columnId: string, position: number, values: Values = {}) => task(taskId, number, { swimlane_id: columnId, position, ...values });
const BOARD = [
  lane('t1', 1, EXECUTING, 0), lane('e2', 2, EXECUTING, 3), lane('e3', 3, EXECUTING, 7), lane('e4', 4, EXECUTING, 9), lane('old', 5, EXECUTING, 12, { archived_at: 't' }),
  lane('c1', 6, CODE_REVIEW, 2), lane('c2', 7, CODE_REVIEW, 5), lane('c3', 8, CODE_REVIEW, 6, { archived_at: 't' }), lane('d1', 9, DONE, 0, { archived_at: 't' }), lane('w1', 10, PLANNING, 0, { session_id: 's1' }), lane('x1', 11, TO_DO, 0),
  lane('r1', 12, PLANNING, 1, { skipped_swimlane_ids: JSON.stringify([EXECUTING, CODE_REVIEW]) }),
];
const badPlaces = [-1, 1.5, '2', true, [1], { a: 1 }];
const within: Step[] = [
  ['move_task', {}], move({}), move({ taskId: '', column: 'x' }), move({ column: '' }), ...badPlaces.map((position) => move({ column: 'Executing', position })), move({ column: 'Executing', message: 5 }), move({ column: 'Testing', message: long(40_000) }), move({ taskId: 'nope', column: 'Testing' }), move({ column: 'Nowhere' }),
  move({ column: 'Executing' }), move({ column: 'executing', position: null }), move({ column: 'Executing', message: 'Hi' }), move({ column: 'Executing', message: 'Hi' }, byAgent('t1')), move({ column: 'Executing', message: 'Hi', position: 1 }), move({ column: 'Executing', position: 0 }, NOBODY), move({ column: 'Executing', position: 99 }), move({ taskId: '#1', column: 'Executing', position: 2.0 }), move({ taskId: 'old', column: 'Executing', position: 0 }), move({ taskId: 'd1', column: 'Done', position: 0 }), move({ taskId: 'd1', column: 'Done' }),
];
const across: Step[] = [
  move({ column: 'Code Review' }), ...[0, 1, 2, 9].map((position) => move({ column: 'Code Review', position })), move({ column: 'Testing', position: 0 }), move({ column: 'Testing', message: ' Go on. ' }), move({ column: 'Testing', message: ' ' }), move({ column: 'Testing', message: null }), move({ column: 'Done', message: 'Bye' }), move({ column: 'done', position: 0 }), move({ column: 'To Do', message: 'Stop' }), ['sql', `UPDATE swimlanes SET auto_spawn = 0 WHERE id = '${TESTING}'`], move({ column: 'Testing', message: 'Held' }), move({ column: 'Testing' }, { moveError: 'It is locked.' }),
  move({ column: 'next' }), move({ column: ' NEXT ', position: 0 }), move({ taskId: 'd1', column: 'next' }), move({ taskId: 'r1', column: 'next' }), move({ taskId: 'old', column: 'next' }), move({ column: 'Testing' }, { moveRefusals: { t1: 'A workflow has it.' } }), move({ taskId: 'e2', column: 'Testing' }, { caller: { callerSessionId: 's9', callerTaskId: 't9' } }), move({ taskId: 'd1', column: 'Executing' }),
];
const OWN = byAgent('w1', { callerSessionId: 's1' });
const own: Step[] = [
  ...['Executing', 'Testing', 'To Do', 'Done', 'next'].map((column) => move({ taskId: 'w1', column })), ['sql', `UPDATE swimlanes SET auto_spawn = 0 WHERE id = '${TESTING}'`], move({ taskId: 'w1', column: 'Testing', message: 'Held', position: 0 }), move({ taskId: 'w1', column: 'Testing' }, byAgent('w1', { callerSessionId: 's2' })), move({ taskId: 'w1', column: 'Testing' }, byAgent('w1', { callerSessionId: '' })),
];
const turn = '2026-12-24T09:00:00.000Z';
const moved = (moveId: string, columnId: string, at: string, taskId = 'w1') => row('task_moves', { id: moveId, task_id: taskId, to_swimlane_id: columnId, origin: 'user', at });
const STALE: World = { ...OWN, turns: { s1: Date.parse(turn) }, rows: { a: [...BOARD, moved('m1', TO_DO, '2026-12-24T08:00:00.000Z'), moved('m2', PLANNING, '2026-12-24T09:05:00.000Z')] } };
const stale: Step[] = [
  move({ taskId: 'w1', column: 'next' }), move({ taskId: 'w1', column: 'Executing' }), move({ taskId: 'w1', column: 'next' }, byAgent('t1', { callerSessionId: 's1' })), ['sql', "UPDATE tasks SET workflow_id = 'w' WHERE id = 'w1'"], move({ taskId: 'w1', column: 'next' }, OWN), ['sql', `UPDATE swimlanes SET session_target = 'isolated' WHERE id = '${PLANNING}'`], move({ taskId: 'w1', column: 'next' }),
  ['sql', `UPDATE swimlanes SET session_target = 'main', auto_spawn = 0 WHERE id = '${PLANNING}'`], move({ taskId: 'w1', column: 'next' }), ['sql', `UPDATE tasks SET swimlane_id = '${DONE}' WHERE id = 'w1'`], move({ taskId: 'w1', column: 'next' }), ['sql', `UPDATE tasks SET swimlane_id = '${TESTING}', workflow_id = NULL, skipped_swimlane_ids = '${JSON.stringify([DONE])}' WHERE id = 'w1'`, "UPDATE task_moves SET to_swimlane_id = 'gone' WHERE id = 'm1'"], move({ taskId: 'w1', column: 'next' }),
  move({ taskId: 'w1', column: 'next' }, { turns: { s1: Date.parse('2026-12-24T07:00:00.000Z') } }), move({ taskId: 'w1', column: 'next' }, { turns: {} }), ['sql', `UPDATE task_moves SET to_swimlane_id = '${TESTING}' WHERE id = 'm1'`], move({ taskId: 'w1', column: 'next' }, { turns: { s1: Date.parse(turn) } }), move({ taskId: 'w1', column: 'next' }, byAgent('w1')),
];
const LIMITED: World = { groups: { e2: 'holding', e3: 'inLine', e4: 'inLine', c1: 'holding', c2: 'inLine' }, rows: { a: [...BOARD, `UPDATE swimlanes SET max_agents = 1 WHERE id IN ('${EXECUTING}', '${CODE_REVIEW}')`] } };
const reorder = (params: Values): Step => ['reorder_tasks', { column: 'Executing', ...params }];
const limited: Step[] = [
  ...[0, 1, 2, 3, 9].map((position) => move({ column: 'Executing', position })), ...[0, 1, 2, 3].map((position) => move({ taskId: 'e4', column: 'Executing', position })), move({ taskId: 'e2', column: 'Executing', position: 3 }), ...[undefined, 0, 1, 2].map((position) => move({ column: 'Code Review', position })), reorder({ taskIds: ['e4', 'e2'] }), reorder({ taskIds: ['t1'] }),
];
const work = (liveAgent: boolean, worktree: Values | null = null) => ({ liveAgent, worktree }) as unknown as NonNullable<World['work']>[string];
const dirty = { readable: true, branch: 'x', baseBranch: 'main', commitsNotOnBase: 2, uncommittedFiles: 3 };
const guarded = (more: World): World => ({ ...byAgent('x1', { callerSessionId: 's7' }), ...more });
const guard: Step[] = [
  move({ column: 'To Do' }, guarded({ work: { t1: work(false) } })), move({ column: 'To Do' }, { work: { t1: work(true) }, approval: { kind: 'unapproved', reply: 'Ask first.' } }), move({ column: 'To Do' }, { approval: { kind: 'approved' } }), move({ column: 'To Do' }, { approval: { kind: 'refused' } }), move({ column: 'Done' }, { work: { t1: work(false, { ...dirty, uncommittedFiles: 0 }) } }), move({ column: 'Done' }, { work: { t1: work(false, dirty) } }), move({ column: 'Testing' }), move({ column: 'To Do' }, { work: {}, approval: { kind: 'unapproved', reply: 'Ask.' } }),
  move({ column: 'To Do' }, { moveRefusals: { t1: 'A workflow has it.' } }), move({ taskId: 'e2', column: 'Done' }, { work: { e2: work(false) }, during: ["DELETE FROM tasks WHERE id = 'e2'"] }), move({ taskId: 'e3', column: 'Done' }, { work: { e3: work(false) }, during: ["UPDATE tasks SET title = 'Changed', session_id = 's7' WHERE id = 'e3'"] }), move({ taskId: 'x1', column: 'Done' }), move({ column: 'To Do' }, { ...NOBODY, moveRefusals: {} }),
];
const reorderSteps: Step[] = [
  ['reorder_tasks', {}], reorder({}), ...[null, 'x', [], {}].map((taskIds) => reorder({ taskIds })), reorder({ column: 'Nowhere', taskIds: ['t1'] }), reorder({ taskIds: ['nope'] }), reorder({ taskIds: ['e4', 'c1'] }), reorder({ taskIds: ['old'] }), reorder({ taskIds: ['e4', '#4'] }), reorder({ taskIds: ['e4', 1] }), reorder({ column: 'EXECUTING', taskIds: ['e3', 'e2', 't1', 'e4'] }), reorder({ column: 'Testing', taskIds: ['t1'] }),
  reorder({ column: 'Merge', taskIds: ['m29', 'm3'] }),
];
const MANY = Array.from({ length: 30 }, (_, index) => `INSERT INTO tasks (id, title, display_id, swimlane_id, position, created_at, updated_at) SELECT 'm${index}', 'M${index}', ${100 + index}, id, ${index}, 't', 't' FROM swimlanes WHERE name = 'Merge'`);

const file = (table: string, owner: string, fileId: string, ownerId: string, name: string, path = `/a/.kangentic/tasks/${ownerId}/${name}`) => row(table, { id: fileId, [owner]: ownerId, filename: name, file_path: path, media_type: 'text/plain', size_bytes: 3, created_at: 't' });
export const taskFile = (fileId: string, taskId: string, name: string, path?: string) => file('task_attachments', 'task_id', fileId, taskId, name, path);
export const backlogFile = (fileId: string, itemId: string, name: string, path?: string) => file('backlog_attachments', 'backlog_task_id', fileId, itemId, name, path);
export const backlogItem = (itemId: string, position: number, values: Values = {}) => row('backlog_tasks', { id: itemId, title: `Item ${itemId}`, description: '', priority: 0, labels: '[]', position, created_at: 't', updated_at: 't', ...values });
const drop = (taskId: unknown, changes?: World): Step => ['delete_task', { taskId }, changes];
const DELETED: World = { disk: { '/a/.kangentic/tasks/t1/a.txt': 'one', '/a/.kangentic/tasks/t1/b.txt': 'two', '/a/.kangentic/backlog/i1/c.txt': 'six' }, rows: { a: [LOOSE, ...BOARD, task('t2', 20, { workflow_id: 'w1' }), session('s1', 't1'), session('s2', 't1'), taskFile('f1', 't1', 'a.txt'), taskFile('f2', 't1', 'b.txt'), taskFile('f3', 'gone', 'x.txt'), backlogItem('i1', 0), backlogFile('g1', 'i1', 'c.txt', '/a/.kangentic/backlog/i1/c.txt'), issueLink('t1', 0, { url: 'https://github.com/a/b/issues/2', display_id: '#2' })] } };
const deleteSteps: Step[] = [
  ['delete_task', {}], drop(''), drop('nope'), drop('t1', guarded({ work: { t1: work(true, dirty) } })), drop('t1', { work: {} }), drop('t1', { work: { t1: work(false) } }), drop('t1'), drop('e2', { work: { e2: work(false) }, during: ["DELETE FROM tasks WHERE id = 'e2'"] }), drop('x1'), drop('#3', NOBODY), drop('t2'),
];
const detach = (attachmentId: unknown): Step => ['remove_attachment', { attachmentId }];

const relocate = (params: Values, changes?: World): Step => ['move_task_to_project', params, changes];
const RELOCATED: World = {
  disk: { '/a/.kangentic/tasks/t1/a.txt': 'one', '/a/w/.git': 'x', '/a/.kangentic/tasks/t10/kept.txt': 'kept' },
  rows: { b: [task('b1', 1, { swimlane_id: B_TO_DO })], a: [LOOSE,
    task('t1', 4, { description: 'What', labels: '["ui"]', priority: 2, automations_disabled: 1, created_at: '2026-01-01T00:00:00.000Z', worktree_path: '/a/gone', artifacts: JSON.stringify([{ url: FIGMA, name: 'Flow', source: 'publish', name_from: 'publish', account_id: 'acc', added_at: 't' }, { url: 'https://a.dev/x', name: null, source: 'user', added_at: 't' }]), dismissed_artifacts: '["https://b.dev/"]' }),
    taskFile('f1', 't1', 'a.txt'), session('s1', 't1'), issueLink('t1', 0, { url: 'https://github.com/a/b/issues/2', display_id: '#2' }), task('t2', 5), task('t3', 6), taskFile('f2', 't3', 'lost.txt'), task('t4', 7, { swimlane_id: EXECUTING }), task('t5', 8, { swimlane_id: 'gone' }), task('t6', 9, { session_id: 's1' }), task('t7', 10, { worktree_path: '/a/w' }),
    task('t8', 11, { local_artifacts: JSON.stringify([{ id: 'x', name: 'X', kind: 'canvas', latestVersion: 1, originalKind: null, originalUrl: null, published: null, createdAt: 't', updatedAt: 't' }]) }), task('t9', 12), task('t10', 13), taskFile('f3', 't10', 'kept.txt'), taskFile('f4', 't10', 'one.txt'), taskFile('f5', 't10', 'two.txt'),
  ] },
};
const relocateSteps: Step[] = [
  relocate({ taskId: '' }), relocate({ taskId: 'nope' }), relocate({ taskId: 't9' }, { inWorkflow: ['t9'] }), ...['t4', 't5', 't6', 't7', 't8', 't3'].map((taskId) => relocate({ taskId })), relocate({ taskId: 't2', column: 'Nowhere' }), relocate({ taskId: 't2', column: 'Done' }), relocate({ taskId: 't2', column: 'executing' }), relocate({ taskId: '#4', column: null }), relocate({ taskId: 't10' }),
];

const edit = (find: string, replace: string) => ({ find, replace });
type Options = Parameters<typeof computeUpdatedDescription>[1];
const descriptions: Array<[string, Options]> = [
  ['a b', {}], ['a b', { edits: null, append: null }], ['a b', { edits: [edit('a', 'c'), edit('c', 'd')], append: '!' }], ['a a', { edits: [edit('a', '')] }], ['aaa', { edits: [edit('aa', 'b')] }], ['a', { edits: [edit('', 'b')] }], ['a', { edits: [edit(long(201, 'é'), '')] }], ['a', { edits: [edit(`${long(199)}"\n`, '')] }], ['a', { edits: [edit(long(200, '"\n\\'), 'x')] }],
  ['ab cb', { edits: [edit('ab', 'x'), edit('b', 'y')] }], ['a$', { edits: [edit('$', '$&$1')] }], [long(27_499), { append: 'x' }], [long(27_499), { append: 'xy' }], [long(27_499), { append: '😀' }], [long(30_000), { edits: [], append: '' }], [`${long(30_000)}y`, { edits: [edit('y', '')] }], [`${long(30_000)}y`, { edits: [edit('y', 'z')] }], [`${long(30_000)}y`, { edits: [edit('y', 'zz')] }], [long(30_000), { append: 'x' }],
  ['a', { edits: [edit(long(199) + '\u{1F600}', '')] }],
];

export const tasks = {
  'tasks-create': scenarios([[{ priorities: SCALE, profiles: PROFILES }, createSteps], [{ disk: DISK }, fileSteps('create_task', { title: 'Files', useWorktree: null })], [{ remote: HOST, host: null }, hostSteps('create_task', { title: 'Files', useWorktree: null })],
    // Only the app knows under which account a link was published.
    [{}, [create({ artifacts: [{ url: FIGMA, name: 'Flow', accountId: 'acc', account_id: 'acc' }] })]]]),
  'tasks-update': scenarios([
    [{ priorities: SCALE, profiles: PROFILES, rows: { a: describedBy('Old') } }, updateSteps], [{ rows: { a: describedBy('') } }, planSteps], [{ rows: { a: describedBy('one two three') } }, editSteps], [{ rows: { a: describedBy('one two three four') } }, looseEdits], [NOTED, noteSteps],
    [{ rows: { a: [task('t1', 1), task('t2', 2, { artifacts: held(50) })] } }, artifactSteps], [{ disk: DISK, rows: { a: describedBy('') } }, [...fileSteps('update_task', { taskId: 't1' }), ...fileSteps('update_task', { taskId: 't2', title: 'With files' })]], [{ remote: HOST, host: null, rows: { a: describedBy('') } }, hostSteps('update_task', { taskId: 't1' })],
  ]),
  'tasks-link-pr': scenarios([[LINKED, linkSteps]]),
  'tasks-link-issue': scenarios([[{ ...LINKED, issues: { '#5': resolved(5), '#6': resolved(6, { title: null }), '#7': { ok: false, refusal: 'not-found', message: 'It is a pull request.' } as unknown as ResolveIssueLinkResult, '#8': resolved(5, { url: 'https://github.com/A/B/issues/5' }) } }, issueSteps]]),
  'tasks-move': scenarios([[{ rows: { a: BOARD } }, within], [{ rows: { a: BOARD } }, across], [{ ...OWN, rows: { a: BOARD } }, own], [STALE, stale], [STALE, [['sql', `UPDATE swimlanes SET position = 99 WHERE id = '${PLANNING}'`], move({ taskId: 'w1', column: 'next' })]], [LIMITED, limited], [{ rows: { a: BOARD } }, [19_999, 19_998].map((units) => move({ column: 'Testing', message: long(units) + '\u{1F600}' }))], [{ rows: { a: BOARD } }, guard]]),
  'tasks-reorder': scenarios([[{ rows: { a: [...BOARD, ...MANY] } }, reorderSteps]]),
  'tasks-delete': scenarios([[DELETED, deleteSteps], [DELETED, [['remove_attachment', {}], detach(''), detach('nope'), detach('f1'), detach('f3'), detach('g1'), detach('f1'), detach(5), detach(0), detach(null)]]]),
  'tasks-to-project': scenarios([[RELOCATED, relocateSteps], [{ rows: { a: [task('t1', 1)], b: [`UPDATE swimlanes SET name = 'Later' WHERE id = '${B_EXECUTING}'`] } }, [relocate({ taskId: 't1', column: 'later' })]],
    // The other project takes no task.
    [{ rows: { a: [task('t1', 1)], b: ["CREATE TRIGGER takes_none BEFORE INSERT ON tasks BEGIN SELECT RAISE(ABORT, 'The disk is full.'); END"] } }, [relocate({ taskId: 't1' })]],
    // A task that still lists an artifact of its own stays.
    [{ rows: { a: [task('t1', 1, { local_artifacts: JSON.stringify([{ id: 'abcdefabcdef', name: 'X', kind: 'canvas', latestVersion: 1, originalKind: null, originalUrl: null, published: null, createdAt: 't', updatedAt: 't' }]) })], b: [] } }, [relocate({ taskId: 't1' })]]]),
  'updated-description': { call: computeUpdatedDescription, inputs: descriptions },
};
