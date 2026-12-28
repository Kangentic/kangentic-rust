// The tasks of a board.
import type Database from 'better-sqlite3';
import { resetGlobalDb } from '../../../../../../src/main/db/database';
import { devPortRepository } from '../../../../../../src/main/db/repositories/dev-port-repository';
import { type ExclusiveFields, TaskRepository, applyProfileExclusivity } from '../../../../../../src/main/db/repositories/task-repository';
import { setHomeLinkRemover } from '../../../../../../src/main/db/repositories/workflow-home-links';
import { type Call, DONE, EXECUTING, PLANNING, TESTS, TO_DO, id, projectCalls, row, session, task as bareTask, withMethods } from './harness';

let nextDisplayId = 100;
/** A task with a number, which `create` gives every task. */
const task: typeof bareTask = (taskId, values = {}) => bareTask(taskId, { display_id: nextDisplayId++, ...values });

const tasks = (db: Database.Database, asked: unknown[]) => withMethods(new TaskRepository(db), {
  // The task holds a dev server port, in a global database of its own.
  delete: (repository, taskId, withoutRemover) => {
    resetGlobalDb();
    devPortRepository.claim(5173, 'p-1', taskId as string);
    const stopListening = devPortRepository.onChange(() => asked.push('ports changed'));
    if (!withoutRemover) setHomeLinkRemover((removed) => {
      asked.push(['home links', removed.id]);
      if (removed.id === 'fails') throw new Error('The home is gone');
    });
    try { repository.delete(taskId as string); } finally { stopListening(); setHomeLinkRemover(null); }
  },
  archivePageSizes: (repository, limit) => [repository.listArchivedPage(limit as number, 0).tasks.length, repository.listArchivedPreview(limit as number).tasks.length],
});

const input = (title: string, values: object = {}) => ({ title, description: 'Do it é🚀', swimlane_id: TO_DO, ...values });
const github = (number: number, title: string | null = null) =>
  ({ url: `https://github.com/dev/repo/issues/${number}`, tracker: 'github', issue_id: String(number), display_id: `#${number}`, repository: 'dev/repo', title });
const membership = (values: object = {}) => ({
  workflow_id: 'flow', workflow_project_id: 'home', route_start_swimlane_id: null, route_last_swimlane_id: null, skipped_swimlane_ids: [], wait_swimlane_ids: [], canvas_x: null, canvas_y: null, plan_approval: null, ...values,
});
const fullMembership = membership({ route_start_swimlane_id: PLANNING, route_last_swimlane_id: DONE, skipped_swimlane_ids: [TESTS], wait_swimlane_ids: [EXECUTING], canvas_x: 1.5, canvas_y: -2, plan_approval: 'automatic' });

const PAGE = 'https://claude.ai/public/artifacts/11111111-2222-4333-8444-555555555555';
const OTHER_PAGE = 'https://claude.ai/public/artifacts/99999999-2222-4333-8444-555555555555';
const DRAWING = 'https://www.figma.com/design/AbCdEf123456/Login-flow';
const SITE = 'https://my-site.netlify.app/';
const DOCUMENT = 'https://docs.google.com/document/d/1AbCdEfGhIjKlMnOpQrStUvWxYz0123456789abcdef/edit';
const SPACED = 'https://example.sharepoint.com/sites/team/Shared%20Documents/The%20plan.docx';
const ACCENTED = 'https://example.sharepoint.com/sites/team/Documents/r%C3%A9sum%C3%A9.docx';
const BROKEN = 'https://example.sharepoint.com/sites/team/Shared%20Documents/The%zzplan.docx';
const stored = (url: string, name: string | null, values: object = {}) => ({ url, name, source: 'user', added_at: 't', ...values });

const board: Call = ['sql', task('a', { position: 0 }), task('b', { position: 1 }), task('c', { position: 2 }), task('d', { position: 0, swimlane_id: PLANNING }), task('e', { position: 1, swimlane_id: PLANNING })];
const own = { agent_override: 'codex', model_override: 'gpt', effort_override: 'high', permission_mode: 'plan' };
const ONE_OWN_SETTING = Object.entries(own).map(([name, value]) => ({ [name]: value }));
const none = { agent_override: null, model_override: null, effort_override: null, permission_mode: null };
const everyColumn = {
  title: 'New', description: 'Other', swimlane_id: PLANNING, position: 4, agent: 'claude', session_id: 's', worktree_path: 'C:\\w', branch_name: 'b', pr_number: 7, pr_url: 'u', pr_state: 'open', pr_merge_readiness: 'ready', pr_head_sha: 'h1', pr_head_branch: 'h2', pr_head_repository: 'h3',
  pr_maintainer_can_push: true, pr_head_local_sha: 'h4', head_sha: 'h5', pushed_branch: 'p', base_branch: 'main', resolved_base_branch: 'main', use_worktree: 1, labels: ['x', 'y'], priority: 3, automations_disabled: true,
};
const everyColumnEmpty = {
  agent: null, session_id: null, worktree_path: null, branch_name: null, pr_number: null, pr_url: null, pr_state: null, pr_merge_readiness: null, pr_head_sha: null, pr_head_branch: null, pr_head_repository: null, pr_maintainer_can_push: null, pr_head_local_sha: null, head_sha: null,
  pushed_branch: null, base_branch: null, resolved_base_branch: null, use_worktree: null, automations_disabled: false,
};
const archived = (taskId: string, at: string, values: object = {}) => task(taskId, { swimlane_id: DONE, archived_at: at, ...values });
const exclusive = (values: object): ExclusiveFields => ({ ...none, profile_id: null, run_mode: 'column_settings', ...values }) as ExclusiveFields;

/** `null` where it throws. */
function decoded(address: string): string | null {
  try { return decodeURI(address); } catch { return null; }
}

export default {
  'decode-uri': { call: decoded, inputs: ['', '/a%20b%2Fc%c3%A9%23%25', '/%3b%2f%3F%3a%40%26%3D%2b%24%2C%23', '/%f0%9f%9a%80', '/%', '/%4', '/%zz', '/%c3', '/é'].map((address) => [address]) },
  // The next number of a board, and everything a new task can have.
  tasks: { files: {}, ...projectCalls(tasks, [
    [
      ['list'], ['getById', 'gone'], ['countAll'], ['nextPositionInSwimlane', TO_DO], ['create', input('One')], ['at', '2026-12-24T00:00:00.000Z'],
      ['create', input('Two', { labels: ['a', 'a'], priority: 2, externalId: '7', externalSource: 'github_issues', externalUrl: 'https://github.com/dev/repo/issues/7', externalRepository: 'dev/repo', baseBranch: 'main', useWorktree: true, customBranchName: ' feature/x ', auto_command: '/go', automations_disabled: true, createdAt: '2020-01-01T00:00:00.000Z', issueLinks: [github(1, 'One'), github(1), github(2)] })],
      ['create', input('Blank', { baseBranch: '', useWorktree: false, customBranchName: ' ', issueLinks: [], artifacts: [], dismissedArtifacts: [] })], ['create', input('Null', { useWorktree: null, ...none, auto_command: null, profile_id: null })],
      ['create', input('Own', own)], ['create', input('Profile', { ...own, profile_id: 'p' })], ['create', input('Mode', { run_mode: 'agent_override' })], ['create', input('Column', { run_mode: 'column_settings', profile_id: null })],
      ['create', input('Member', { workflow: fullMembership })], ['create', input('Bare member', { workflow: membership() })], ['create', input('Nowhere', { swimlane_id: 'gone' })],
      ['getByDisplayId', 2], ['getByDisplayId', 99], ['delete', id(24)], ['delete', id(22)], ['create', input('After')], ...ONE_OWN_SETTING.map((values): Call => ['create', input('One of its own', { profile_id: null, ...values })]), ['sql', "UPDATE project_meta SET value = 'broken' WHERE key = 'display_id_high_water'"], ['create', input('Broken')], ['sql', "UPDATE project_meta SET value = ' 40x' WHERE key = 'display_id_high_water'"], ['create', input('Forty')], ['countAll'], ['sql', "DELETE FROM project_meta WHERE key = 'display_id_high_water'"], ['create', input('No counter')],
    ],
    // Which tasks each list takes.
    [
      ['sql', task('a', { session_id: 's', branch_name: 'x', pr_number: 7, updated_at: '1', position: 2 }), task('b', { session_id: 's-2', branch_name: 'x', pr_number: 7, updated_at: '2', position: 1, workflow_id: 'flow', display_id: 5 }), task('c', { pushed_branch: 'x', updated_at: '3', swimlane_id: PLANNING, workflow_id: 'flow', display_id: 4 }),
        archived('d', 'x', { session_id: 's-3', branch_name: 'y', pr_number: 7, updated_at: '4', workflow_id: 'other', workflow_project_id: 'home' }), task('e', { swimlane_id: DONE }),
        row('task_attachments', { id: 'f-1', task_id: 'a', filename: 'x', file_path: 'x', media_type: 'x', size_bytes: 1, created_at: 't' }), row('task_attachments', { id: 'f-2', task_id: 'a', filename: 'x', file_path: 'x', media_type: 'x', size_bytes: 1, created_at: 't' })],
      ['list'], ['list', TO_DO], ['list', ''], ['list', 'gone'], ['listAllInSwimlane', DONE], ['getBySessionId', 's'], ['getBySessionId', 's-3'], ['getByBranchName', 'x'], ['getByBranchName', 'y'], ['listByPRNumber', 7], ['listByBranchOrPushedBranch', 'x'], ['listByWorkflow', 'flow'],
      ['workflowIdsOnBoard'], ['listWorkflowMemberships'], ['listCappedColumnTasks'], ['sql', `UPDATE swimlanes SET max_agents = 2 WHERE id = '${TO_DO}'`], ['listCappedColumnTasks'], ['releaseMembersOfHome', 'home'], ['releaseMembersOfHome', 'home'], ['releaseAllWorkflowMembers'],
    ],
    // What an earlier or a later version stored.
    [
      ['sql', task('a', {
        labels: 'broken', artifacts: 'broken', local_artifacts: 'broken', skipped_swimlane_ids: '["a",5]', wait_swimlane_ids: 'broken', plan_approval: 'later', automations_disabled: 2, pr_maintainer_can_push: 0, pr_state: 'later', permission_mode: 'later', run_mode: 'later', use_worktree: 0,
        auto_command_state: 'later', worktree_skip_reason: 'later', dismissed_artifacts: 'broken', pr_merge_readiness: 'later',
      }), row('task_issue_links', { id: 'l-1', task_id: 'a', tracker: 'later', issue_id: '1', display_id: '1', url: 'u', created_at: 't' }), row('task_issue_links', { id: 'l-2', task_id: 'a', tracker: 'jira', issue_id: '2', display_id: 'A-2', url: 'v', created_at: 't' })],
      ['getById', 'a'], ['getDismissedArtifacts', 'a'], ['update', { id: 'a' }], ['renameLabel', 'x', 'y'], ['deleteLabel', 'x'],
    ],
    // Worktrees.
    [
      board, ['setWorktreeFolder', 'a', '1'], ['setWorktreeFolder', 'a', '2'], ['clearWorktreeFolder', 'a'], ['getForkPointSha', 'a'], ['getForkPointSha', 'gone'], ['setForkPointSha', 'a', 'f-0'], ['getForkPointSha', 'a'], ['setWorktreeSkipReason', 'a', 'not-a-repo'],
      ['recordWorktree', 'a', '/w/1', 'branch', '1', 'main', 'f-1'], ['clearWorktreeFolder', 'a'], ['recordWorktree', 'a', '/w/2', 'branch', '2'], ['recordWorktree', 'a', '/w/2', 'other', '2', '', ''], ['recordWorktree', 'a', '/w/2', 'other', '2', null, null], ['recordWorktree', 'gone', '/w', 'x', '1'],
      ['update', { id: 'a', branch_name: 'x' }], ['setForkPointSha', 'a', 'f-3'], ['update', { id: 'a', branch_name: null }], ['setForkPointSha', 'a', null],
      ['recoverLegacyWorktreeFolder', 'b', '/repo/.kangentic/worktrees'], ['sql', session('s-1', 'b', { cwd: '/repo/.kangentic/worktrees/old', started_at: '1' }), session('s-2', 'b', { cwd: '/repo/.kangentic/worktrees/460', started_at: '2' }), session('s-3', 'c', { cwd: '/repo' }), session('s-4', 'd', { cwd: '' })],
      ['recoverLegacyWorktreeFolder', 'b', '/repo/.kangentic/worktrees'], ['recoverLegacyWorktreeFolder', 'c', '/repo/.kangentic/worktrees'], ['recoverLegacyWorktreeFolder', 'd', '/repo/.kangentic/worktrees'],
    ],
    // Changes.
    [
      board, ['sql', "UPDATE tasks SET fork_point_sha = 'f' WHERE id = 'a'"], ['update', { id: 'gone' }], ['update', { id: 'a' }], ['update', { id: 'a', ...everyColumn }], ['update', { id: 'a', ...everyColumnEmpty }], ['update', { id: 'a', pr_maintainer_can_push: false, title: '', labels: [] }], ['update', { id: 'a', swimlane_id: 'gone' }],
      ['update', { id: 'b', ...own }], ['update', { id: 'b', model_override: null }], ['update', { id: 'b', profile_id: 'p' }], ['update', { id: 'b', profile_id: null }], ['update', { id: 'b', effort_override: 'low' }], ['update', { id: 'b', run_mode: 'column_settings' }], ['update', { id: 'b', run_mode: 'agent_override' }],
      ['update', { id: 'b', profile_id: 'p', ...own }], ['update', { id: 'b', run_mode: 'agent_override', profile_id: null }],
      ...ONE_OWN_SETTING.flatMap((values): Call[] => [['update', { id: 'e', profile_id: 'p' }], ['update', { id: 'e', ...values }]]),
      ['updateOverrides', 'gone', {}], ['updateOverrides', 'b', {}], ['updateOverrides', 'b', { model_override: 'opus' }], ['updateOverrides', 'b', { effort_override: 'max' }], ['updateOverrides', 'b', { model_override: null, effort_override: null }],
      ['sql', "UPDATE tasks SET profile_id = 'p', run_mode = 'column_settings', agent_override = 'codex' WHERE id = 'c'"], ['updateOverrides', 'c', { model_override: null }], ['updateOverrides', 'c', { model_override: 'opus' }],
      ['update', { id: 'c', issueLinkChanges: { add: [github(1), github(2)] } }], ['update', { id: 'c', issueLinkChanges: { remove: ['gone'] } }], ['update', { id: 'c', issueLinkChanges: { remove: [github(1).url], add: [github(3, 'Three')] } }],
      ['setDetailViewState', 'a', '{"tab":1}'], ['setDetailViewState', 'a', null], ['recordAutoCommandOutcome', 'a', { state: 'confirmed', command: '/go', error: null }], ['recordAutoCommandOutcome', 'a', { state: 'failed', command: '/go', error: 'Why' }],
      ['setDesignAgentConversation', 'a', '{"x":1}'], ['getDesignAgentConversation', 'a'], ['getDesignAgentConversation', 'b'], ['getDesignAgentConversation', 'gone'], ['listDesignAgentConversations'], ['setDesignAgentConversation', 'a', null], ['listDesignAgentConversations'],
    ],
    // Places.
    [
      board, ['move', { taskId: 'gone', targetSwimlaneId: TO_DO, targetPosition: 0 }, { origin: 'renderer' }], ['move', { taskId: 'a', targetSwimlaneId: TO_DO }, { origin: 'renderer' }], ['move', { taskId: 'a', targetSwimlaneId: TO_DO, targetPosition: 0 }, { origin: 'renderer' }], ['move', { taskId: 'a', targetSwimlaneId: TO_DO, targetPosition: 2 }, { origin: 'renderer' }], ['move', { taskId: 'b', targetSwimlaneId: PLANNING, targetPosition: 1 }, { origin: 'renderer', reason: 'Why', ownerRequested: true }],
      ['move', { taskId: 'c', targetSwimlaneId: PLANNING }, { origin: 'agent', ownerRequested: true, reason: null }], ['move', { taskId: 'c', targetSwimlaneId: EXECUTING }, { origin: 'agent', ownerRequested: false }], ['move', { taskId: 'c', targetSwimlaneId: 'gone' }, { origin: 'agent' }],
      ['reorderWithinSwimlane', PLANNING, ['e', 'gone', 'a', 'b', 'd']], ['reorderWithinSwimlane', PLANNING, []],
      ['archive', 'e'], ['archive', 'gone'], ['nextPositionInSwimlane', PLANNING], ['unarchive', 'e', TO_DO, 7], ['unarchive', 'gone', TO_DO, 0], ['archive', 'e'], ['clearArchived', 'e'], ['unarchive', 'e', 'gone', 0],
    ],
    // The archive.
    [
      ['countArchived'], ['listArchived'], ['listArchivedPreview', 5], ['listArchivedPage', 5, 0],
      ['sql', archived('a', '1', { labels: '["x","y"]' }), archived('b', '2', { labels: '["y"]' }), archived('c', '3', { labels: '["z"]' }), archived('d', '4', { labels: 'broken' }), task('e', { labels: '["x"]' })], ['countAll'], ['countArchived'], ['listArchived'],
      ['listArchivedPreview', 1.9], ['listArchivedPreview', 0], ['listArchivedPreview', 100], ['listArchivedPage', 2, 1], ['listArchivedPage', 2, 1.9], ['listArchivedPage', -1, -5], ['listArchivedPage', 1000, 3], ['listArchivedPage', 2, 9],
      ['sql', ...Array.from({ length: 98 }, (_, index) => archived(`old-${index}`, '0'))], ['archivePageSizes', 1000], ['archivePageSizes', 99],
    ],
    // Labels and priorities.
    [
      ['sql', task('a', { labels: '["one","two","one"]', priority: 1 }), task('b', { labels: '["two"]', priority: 2 }), task('c', { labels: '["three","two"]', priority: 9 }), task('d', { labels: JSON.stringify(['keep', 'cut \ud83d']) })], ['getById', 'd'],
      ['renameLabel', 'two', 'three'], ['renameLabel', 'gone', 'x'], ['deleteLabel', 'three'], ['deleteLabel', 'three'], ['remapPriorities', { 1: 2, 2: 1, 9: 9 }], ['remapPriorities', {}],
    ],
    // Membership of a workflow.
    [
      board, ['setWorkflowMembership', 'gone', membership()], ['setWorkflowMembership', 'a', fullMembership], ['sql', "UPDATE tasks SET automations_disabled = 1 WHERE id = 'b'"], ['setWorkflowMembership', 'b', membership()], ['setWorkflowMembership', 'a', null],
      ['setRoute', 'a', { route_start_swimlane_id: PLANNING, route_last_swimlane_id: DONE, skipped_swimlane_ids: [TESTS] }], ['setRoute', 'a', { route_start_swimlane_id: null, route_last_swimlane_id: null, skipped_swimlane_ids: [] }],
      ['setWaits', 'a', [TESTS]], ['setWaits', 'a', []], ['setCanvasPosition', 'a', 1.5, -2], ['setCanvasPosition', 'a', null, null], ['setPlanApproval', 'a', 'automatic'], ['setPlanApproval', 'a', null],
    ],
    // A deleted task.
    [
      ['sql', task('a', { position: 0 }), task('b', { position: 1, workflow_id: 'flow', workflow_project_id: 'home' }), task('c', { position: 2 }), task('fails', { position: 3, workflow_id: 'flow', workflow_project_id: 'home' }), task('homeless', { position: 4, workflow_id: 'flow' }), task('early', { position: 5, workflow_id: 'flow', workflow_project_id: 'home' }), session('s', 'a'),
        row('workflows', { id: 'flow', title: 'x', created_at: 't' }), ...[['a', 'c'], ['b', 'c'], ['c', 'b'], ['fails', 'homeless']].map(([blocker, blocked]) => row('task_links', { id: `${blocker}-${blocked}`, workflow_id: 'flow', blocker_project_id: 'p', blocker_task_id: blocker, blocked_project_id: 'p', blocked_task_id: blocked, created_at: 't' })),
        row('task_issue_links', { id: 'l-1', task_id: 'a', tracker: 'jira', issue_id: '1', display_id: '1', url: 'u', created_at: 't' }), row('task_moves', { id: 'm', task_id: 'a', to_swimlane_id: TO_DO, origin: 'create', at: 't' })],
      ['delete', 'gone'], ['delete', 'a'], ['delete', 'b'], ['delete', 'fails'], ['delete', 'homeless'], ['delete', 'early', 'before the workflow engine starts'],
      // Its sessions go first, as every caller sees to. The rest goes with the task.
      ['sql', 'DELETE FROM sessions', "INSERT INTO session_messages_sent (id, task_id, message, status, created_at) VALUES ('held', 'a', 'Hello', 'held', 't')"], ['delete', 'a'],
    ],
    // What its sessions cost stays in the history, which the totals of a stretch of time read.
    [
      ['sql', task('a'), row('usage_history', { id: 'u', session_record_id: 's', recorded_at: 't', session_started_at: 't', total_cost_usd: 1.5 })], ['delete', 'a'],
    ],
    // Artifacts.
    [
      board, ['applyArtifactChanges', 'gone', { add: [{ url: PAGE }] }], ['applyArtifactChanges', 'a', {}], ['applyArtifactChanges', 'a', { add: [{ url: PAGE, name: 'The page é🚀' }, { url: DRAWING }, { url: SITE, name: 'Site' }, { url: SPACED, name: 'Plan' }], source: 'user' }],
      ['at', '2026-12-24T00:00:00.000Z'], ['applyArtifactChanges', 'b', { add: [{ url: PAGE }, { url: SITE }, { url: SPACED }, { url: OTHER_PAGE }], source: 'agent' }], ['applyArtifactChanges', 'b', { add: [{ url: PAGE }] }],
      ['applyArtifactChanges', 'a', { remove: [PAGE] }], ['getDismissedArtifacts', 'a'], ['getDismissedArtifacts', 'b'], ['getDismissedArtifacts', 'gone'], ['applyArtifactChanges', 'a', { add: [{ url: PAGE }], source: 'detected' }], ['applyArtifactChanges', 'a', { rename: [{ url: DRAWING, name: 'Drawing' }] }],
      ['create', input('Linked', { description: `See [The page](${OTHER_PAGE}) and ${DOCUMENT}` })], ['create', input('Given', { description: `See ${DRAWING}`, artifacts: [{ url: PAGE }], dismissedArtifacts: [DRAWING] })], ['create', input('By an agent', { artifacts: [{ url: PAGE, name: 'Mine' }], artifactSource: 'agent' })],
      ['create', input('Many', { dismissedArtifacts: Array.from({ length: 201 }, (_, index) => `d-${index}`) })],
      ['update', { id: 'c', description: `Now ${PAGE}` }], ['update', { id: 'c', description: `Now ${PAGE}`, title: 'Same' }], ['update', { id: 'c', artifactChanges: { add: [{ url: DOCUMENT, name: 'Doc' }], source: 'user' }, description: `Both ${DRAWING}` }], ['update', { id: 'c', artifactChanges: {} }],
      // A link that is in the description already is not looked for again.
      ['sql', task('f', { description: PAGE })], ['update', { id: 'f', title: 'T' }], ['update', { id: 'f', description: PAGE }],
      ['setLocalArtifacts', 'a', []], ['setLocalArtifacts', 'a', []], ['setLocalArtifacts', 'a', [{ id: 'x', name: 'Page é🚀', kind: 'html', latestVersion: 2, originalKind: null, originalUrl: null, published: null, createdAt: 't', updatedAt: 't' }]], ['setLocalArtifacts', 'gone', []], ['getById', 'a'],
    ],
    // Whose name a page takes: the oldest task's.
    [
      ['sql', ...[['z', '1', 'First'], ['y', '1', 'Before'], ['x', '0', null], ['w', '3', 'Late']].map(([taskId, createdAt, name]) => task(taskId as string, { created_at: createdAt, artifacts: JSON.stringify([stored(PAGE, name as string | null)]) })), task('a')], ['applyArtifactChanges', 'a', { add: [{ url: `${PAGE}/` }] }],
    ],
    // A stored link with its path as the page wrote it, and a path that cannot be decoded.
    [
      ['sql', task('z', { artifacts: JSON.stringify([stored(decodeURI(ACCENTED), 'The plan')]) }), task('y', { artifacts: JSON.stringify([stored(BROKEN, 'Broken')]) }), task('a')],
      ['applyArtifactChanges', 'a', { add: [{ url: ACCENTED }, { url: BROKEN }] }],
    ],
  ]) },
  'profile-exclusivity': {
    call: applyProfileExclusivity,
    inputs: [
      [exclusive({ ...own, profile_id: 'p' }), { profile_id: 'p', model_override: 'x' }], [exclusive({ ...own, profile_id: 'p' }), { profile_id: null }], [exclusive({ ...own, profile_id: 'p' }), {}],
      ...Object.entries(own).map(([name, value]) => [exclusive({ [name]: value, profile_id: 'p' }), { [name]: value }]), [exclusive({ profile_id: 'p' }), { agent_override: null, run_mode: 'agent_override' }], [exclusive({ ...own, profile_id: 'p', run_mode: 'agent_override' }), { run_mode: 'column_settings' }],
    ],
  },
};
