// A phone reads a board, its changes and the checks of a pull request.
import type { AppConfig, GitDiffFileEntry, PRChecks, QueueSnapshot, QueueTask, Session, Task } from '../../../../../../src/shared/types';
import { startBlockedReasonsOf } from '../../../../../../src/main/mobile-bridge/handlers/read-board';
import { toWireJson } from '../../../../../../src/main/mobile-bridge/handlers/wire-mappers';
import type { World } from './app';
import { runPhone, type Step } from './phone';
import { archived, item, lane, project, session, summary, task, terminal, waiting, workflow, workflowSummary } from './rows';

const BOARD = 'read-board';
const DIFF = 'read-diff';
const READ: Step = ['asks', BOARD, { projectId: 'p1' }];
const SESSIONS: Step = ['asks', BOARD, { projectId: 'p1', view: 'sessions' }];
const KEYS: Step = ['keys'];
const archivedPage = (more: object = {}): Step => ['asks', BOARD, { projectId: 'p1', action: 'archived', ...more }];

const COLUMNS = [
  lane('todo', 0, { role: 'todo' }), lane('doing', 1, { description: 'Work', icon: 'zap' }), lane('review', 2, { auto_spawn: false }), lane('done', 3, { role: 'done' }),
];
const queued = (taskId: string, projectId = 'p1'): QueueTask => ({ sessionId: `s-${taskId}`, taskId, projectId, projectName: 'Alpha', title: taskId, displayId: 1 });
const queue: QueueSnapshot = {
  columns: [{ projectId: 'p1', swimlaneId: 'doing', columnName: 'Doing', maxAgents: 2, holders: [queued('a')], waiting: [queued('c')] }],
  global: [queued('x', 'p2'), queued('d')],
};
const world = (more: World = {}): World => ({ projects: [project('p1'), project('p2', { path: '' })], columns: { p1: COLUMNS, p2: [] }, ...more });
const agents = (maxConcurrentSessions: number): Partial<AppConfig> => ({ agent: { maxConcurrentSessions } as AppConfig['agent'] });

const link = (url: string, name: string | null = null): Task['artifacts'][number] => ({ url, name, source: 'user', added_at: '2026-01-01T00:00:00.000Z' } as never);
const issue = (number: number, url = `https://example.com/issues/${number}`): Task['issue_links'][number] => ({
  url, tracker: 'github', issue_id: String(number), display_id: `#${number}`, repository: 'acme/app', title: `Issue ${number}`,
} as never);
const range = (count: number): number[] => Array.from({ length: count }, (_, index) => index);

const boardCases: Array<[World, string[], Step[]]> = [
  // The list of projects, and whether the app still has the phone's push token.
  [{ projects: [project('p1', { group_id: 'g1', position: 2 }), project('p2')], groups: [{ id: 'g1', name: 'Work', position: 1, is_collapsed: true }] }, [BOARD], [['asks', BOARD, {}], ['asks', BOARD, { projectId: '' }], KEYS]],
  [world(), [BOARD, 'register-push'], [['asks', BOARD, {}]]],
  [world({ files: { '/config/mobile-push-registrations.json': JSON.stringify({ 'phone-1': { expoPushToken: 't', pushKeyHex: 'ab'.repeat(32), platform: 'ios', registeredAt: 'then' } }) } }), [BOARD, 'register-push'], [['asks', BOARD, {}]]],
  [{}, ['move-task'], [['asks', BOARD, {}]]],
  // What cannot be read.
  [world(), [BOARD], [['asks', BOARD, { projectId: 'p9' }], ['asks', BOARD, { projectId: 7 }], KEYS]],
  [world({ columns: { p1: 'gone' } }), [BOARD], [READ, KEYS]],
  [world({ backlog: { p1: 'gone' } }), [BOARD], [SESSIONS, READ, KEYS]],
  // A board with nothing on it, and what a phone is offered.
  [world(), [BOARD, 'command-terminal', 'start-session', 'upload-attachment', 'read-diff'], [READ, ['asks', BOARD, { projectId: 'p2', view: 'board' }], KEYS]],
  [world({ settings: { '/work/p1': { showTaskNumbers: false, showTaskPriority: false, showTaskLabels: false, showTaskArtifacts: false, showTaskIssues: false, showTaskPullRequests: false, backlog: { priorities: [{ label: 'Low', color: '#111111' }, { label: 'High', color: '#222222' }] } as never } } }), [BOARD], [READ]],
  // Tasks in every state.
  [world({
    tasks: { p1: [
      task('a', { session_id: 's-a', display_id: 12, labels: ['bug'], priority: 3, agent: 'claude', worktree_path: '/work/p1/.kangentic/worktrees/12', branch_name: 'fix', base_branch: 'dev', attachment_count: 2, description: 'Words' }),
      task('b', { position: 1, pr_number: 7, pr_url: 'https://example.com/pull/7', pr_state: 'open', pr_merge_readiness: 'ready' }),
      task('c', { position: 2 }), task('d', { position: 3, automations_disabled: true }), task('e', { position: 4 }), task('f', { swimlane_id: 'todo' }), task('g', { swimlane_id: 'done' }), task('h', { swimlane_id: 'nowhere' }),
      archived('z'),
    ] },
    backlog: { p1: [item('i1'), item('i2', { position: 1, item_type: 'Bug', external_url: 'https://example.com/2', attachment_count: 3 })] },
    queue, settings: { '/work/p1': agents(5) },
    sessions: [
      session('s-a', 'a'), session('s-b', 'b', { status: 'suspended', suspendedBy: 'auto' }), session('s-c', 'c', { status: 'queued' }), session('s-e', 'e', { status: 'suspended', suspendedBy: 'user', startBlockedReason: 'folder-missing' }),
      session('s-f', 'f', { status: 'exited', startBlockedReason: 'never-started' }), session('s-g', 'g', { status: 'suspended', suspendedBy: 'low_memory' }), session('s-h', 'h', { status: 'suspended' }),
    ],
  }), [BOARD], [['words', 'd', 'Creating\nworktree...'], ['words', 'f', '\u200b'], READ, SESSIONS, ['asks', BOARD, { projectId: 'p1', view: 'board' }]]],
  // The order a column with a limit runs in.
  [world({
    columns: { p1: [lane('todo', 0, { role: 'todo' }), lane('doing', 1, { max_agents: 2 }), lane('review', 2)] },
    tasks: { p1: [task('parked'), task('line', { position: 1 }), task('holds', { position: 2 }), task('starts', { position: 3 }), task('other', { swimlane_id: 'review', position: 9 })] },
    holders: [{ projectId: 'p1', taskId: 'holds' }, { projectId: 'p2', taskId: 'parked' }], claims: { p1: ['holds', 'line'] },
  }), [BOARD], [['words', 'starts', 'Starting'], READ]],
  // The Command Terminals.
  [world({
    sessions: [
      terminal('t3', 'slot-3', { commandTerminalLabel: 'Fix the login' }), terminal('t1', 'slot-1'), terminal('t2', 'slot-2', { status: 'queued', commandTerminalLabel: null }), terminal('t4', 'slot-4', { status: 'exited' }), terminal('t5', null), terminal('t6', 'other'),
      terminal('t7', 'slot-7', { projectId: 'p2' }), terminal('t8', 'slot-8', { workflowId: 'w' }), session('s', 'a', { commandTerminalSlot: 'slot-9' }),
    ],
    activity: { t1: 'thinking', t3: 'permission' }, reasons: { t1: { kind: 'tool', pendingCount: 1, currentTool: 'Bash' }, t3: { kind: 'permission', since: 5, waitKind: 'question' } },
  }), [BOARD, 'command-terminal'], [READ]],
  // Links that do not fit.
  [world({ tasks: { p1: [
    task('a', { artifacts: [link('https://example.com/a', 'Plan'), link(`https://example.com/${'long'.repeat(600)}`), link('https://example.com/docs/report.pdf'), ...range(60).map((number) => link(`https://example.com/${number}`))] }),
    task('b', { issue_links: [issue(0, `https://example.com/${'long'.repeat(600)}`), ...range(25).map((number) => issue(number + 1))] }),
  ] } }), [BOARD], [READ]],
  // Finished tasks, a page at a time.
  [world({ tasks: { p1: [...range(28).map((number) => archived(`z${number}`)), task('a')] }, summaries: { z0: summary('s0'), z27: summary('s27', { exitedAt: null, exitCode: null }) } }), [BOARD], [archivedPage(), archivedPage({ limit: 2, offset: 26 }), archivedPage({ limit: 5, offset: 90 }), KEYS]],
  [world({ tasks: { p1: 'gone' } }), [BOARD], [archivedPage()]],
  // What a phone hears after it read the board.
  [world(), [BOARD], [
    ['board', 'p1', 'task-created', ['a']], READ, KEYS, ['board', 'p1', 'task-created', ['a', 'b']], ['board', 'p2', 'task-created', ['c']], ['board', 'p1', 'command-terminals-changed', ['t1']], ['board', 'p1', 'backlog-changed', []],
    ['words', 'a', 'One'], ['wait', 1500], ['now', { queue }], ['queue-changed'], ['wait', 500], ['link', false], ['board', 'p1', 'task-updated', ['a']], ['link', true], ['board-large', 5_000_000], ['board', 'p1', 'task-updated', ['a']],
    READ, KEYS, ['board', 'p1', 'task-deleted', ['a']], ['asks', BOARD, { projectId: 'p1', action: 'unsubscribe' }], KEYS, ['board', 'p1', 'task-updated', ['a']], ['words', 'a', 'Two'], ['wait', 1500],
  ]],
  [world(), [BOARD], [READ, ['asks', BOARD, { projectId: 'p2' }], KEYS, ['board', 'p2', 'swimlane-updated', ['todo']], ['leaves'], KEYS, ['board', 'p2', 'swimlane-updated', ['todo']], ['asks', BOARD, { projectId: 'p9', action: 'unsubscribe' }]]],
];

const inFlow = (id: string, more: Partial<Task> = {}): Task => task(id, { workflow_id: 'w1', ...more });
const flowSummaries = (state: 'draft' | 'running' | 'paused') => [workflowSummary(workflow('w1', { state }), { a: waiting(), b: waiting('#3', 'a task') })];

const workflowCases: Array<[World, string[], Step[]]> = [
  // Moving, stopped at a gate, in Done, and in a column that is gone.
  [world({
    tasks: { p1: [inFlow('a'), inFlow('b', { position: 1 }), inFlow('c', { swimlane_id: 'done' }), inFlow('d', { swimlane_id: 'nowhere' }), inFlow('e', { skipped_swimlane_ids: ['review'], route_start_swimlane_id: 'doing' }), inFlow('f', { route_last_swimlane_id: 'doing' }), task('g', { workflow_id: '' })] },
    workflows: { p1: flowSummaries('running') }, stopped: ['b in doing', 'e in doing', 'f in doing', 'd in nowhere'],
  }), [BOARD], [READ]],
  ...(['draft', 'paused'] as const).map((state): [World, string[], Step[]] => [world({ tasks: { p1: [inFlow('a')] }, workflows: { p1: flowSummaries(state) }, stopped: ['a in doing'] }), [BOARD], [READ]]),
  // Finished, deleted, and of another project.
  [world({
    tasks: { p1: [inFlow('a', { workflow_id: 'w2' }), inFlow('b', { workflow_id: 'w2' }), inFlow('c', { workflow_id: 'w3' }), inFlow('d', { workflow_project_id: 'p2' }), inFlow('e', { workflow_id: 'w4', workflow_project_id: 'p2' }), archived('z', { workflow_id: 'w2' })] },
    workflows: { p1: [], p2: [workflowSummary(workflow('w1', { color_slot: 5 }))] }, finished: { w2: workflow('w2', { state: 'done' }) },
  }), [BOARD], [READ, archivedPage()]],
  // One whose own project cannot be read.
  [world({ tasks: { p1: [inFlow('a', { workflow_project_id: 'p2' }), inFlow('b', { workflow_project_id: 'p2' }), inFlow('c', { workflow_id: 'w2' })] }, workflows: { p2: 'gone' }, finished: { w1: 'gone', w2: workflow('w2', { state: 'done' }) } }), [BOARD], [READ]],
];

const file = (path: string, more: Partial<GitDiffFileEntry> = {}): GitDiffFileEntry => ({ path, status: 'M', insertions: 3, deletions: 1, oldPath: undefined, binary: false, ...more });
const changes = { files: [file('src/a.ts'), file('new.ts', { status: 'R', oldPath: 'old.ts' }), file('logo.png', { binary: true })], totalInsertions: 9, totalDeletions: 3 };
const diffWorld = world({
  projects: [project('p1'), project('p2', { path: '/work/p2/.kangentic/worktrees/9' })],
  tasks: { p1: [task('a', { worktree_path: '/trees/a', base_branch: 'dev' }), task('b'), task('c', { base_branch: '', worktree_path: '/trees/c' })] },
  baseBranches: { '/work/p1': 'trunk', '/work/p2': 'root' }, diffs: { '/trees/a': changes, '/work/p1': changes, '/trees/c': 'gone' },
  contents: { 'src/a.ts': { original: 'one', modified: 'two', language: 'typescript' } },
});
const asksDiff = (payload: object): Step => ['asks', DIFF, { projectId: 'p1', ...payload }];

const diffCases: Array<[World, string[], Step[]]> = [
  [diffWorld, [DIFF], [asksDiff({ taskId: 'a' }), KEYS, ['files-change', '/trees/a'], ['files-change', '/work/p1'], asksDiff({ taskId: 'b', scope: 'staged' }), ['files-change', '/work/p1'], asksDiff({ taskId: 'a', scope: 'working' }), ['files-change', '/trees/a'], asksDiff({ taskId: 'a', action: 'unsubscribe' }), KEYS, ['files-change', '/trees/a'], ['leaves'], KEYS]],
  [diffWorld, [DIFF], [asksDiff({}), asksDiff({ projectId: 'p2', scope: 'branch' }), KEYS, ['files-change', '/work/p1'], ['files-change', '/work/p2'], ['link', false], ['files-change', '/work/p1'], asksDiff({ action: 'unsubscribe' }), KEYS]],
  [diffWorld, [DIFF], [asksDiff({ taskId: 'a', filePath: 'src/a.ts' }), asksDiff({ taskId: 'a', filePath: 'src/a.ts', scope: 'working' }), asksDiff({ taskId: 'a', filePath: 'logo.png' }), asksDiff({ taskId: 'a', filePath: 'gone.ts' }), asksDiff({ filePath: 'src/a.ts' }), KEYS]],
  [diffWorld, [DIFF], [asksDiff({ taskId: 'a', filePath: 'new.ts' })]],
  [diffWorld, [DIFF], [asksDiff({ projectId: 'p9' }), asksDiff({ taskId: 'z' }), asksDiff({ taskId: 'c' }), KEYS]],
  [diffWorld, [DIFF], [['asks', DIFF, { taskId: 'a' }]]],
];

const checks: PRChecks = {
  checks: [
    { id: '1', name: 'build', group: 'CI', url: 'https://example.com/1', status: 'failed', hasLog: true }, { id: '2', name: 'lint', group: null, url: 'https://example.com/2', status: 'passed', hasLog: false },
    { id: '3', name: 'e2e', group: null, url: '', status: 'pending', hasLog: false }, { id: '4', name: 'docs', group: null, url: '', status: 'skipped', hasLog: false },
  ],
  checksPageUrl: 'https://example.com/checks',
};
const CHECKS = asksDiff({ taskId: 'a', action: 'pull-request-checks' });
const SEND: Step = ['asks', 'send-user-message', { action: 'pull-request-problems', projectId: 'p1', taskId: 'a' }];
const withPullRequest = (more: Partial<Task> = {}): World => world({ tasks: { p1: [task('a', { pr_number: 7, pr_state: 'open', pr_merge_readiness: 'ready', ...more }), task('b')] } });
const both = [DIFF, 'send-user-message'];

const checksCases: Array<[World, string[], Step[]]> = [
  // One read for everyone who asks at once, kept for a while.
  [withPullRequest(), both, [CHECKS, CHECKS, ['wait', 12_000], CHECKS, ['gives', checks], CHECKS, ['wait', 9900], CHECKS, ['wait', 100], CHECKS, ['gives', null], ['now', { tasks: withPullRequest({ pr_merge_readiness: 'blocked' }).tasks }], CHECKS, ['gives', { checks: [], checksPageUrl: null, signInRequired: { host: 'gitlab.com' } }]]],
  // A failure is not kept.
  [withPullRequest(), both, [CHECKS, CHECKS, ['fails', 'sign-in', 'gitlab.com'], CHECKS, ['fails', 'unavailable', 'gh: a long text'], CHECKS, ['fails', 'transient', 'timeout'], CHECKS, ['fails', 'other', 'something broke'], CHECKS, ['gives', checks]]],
  [withPullRequest(), both, [asksDiff({ projectId: 'p9', taskId: 'a', action: 'pull-request-checks' }), asksDiff({ taskId: 'z', action: 'pull-request-checks' }), asksDiff({ taskId: 'b', action: 'pull-request-checks' }), ['gives', null], KEYS]],
  // Tapped twice, the agent hears it once.
  [withPullRequest(), both, [SEND, SEND, ['gives', { outcome: 'sent', count: 2 }], SEND, ['gives', { outcome: 'held', count: 1 }], SEND, ['fails', 'sign-in', 'gitlab.com'], SEND, ['fails', 'transient', 'timeout'], SEND, ['fails', 'other', 'No check failed.'], ['asks', 'send-user-message', { action: 'pull-request-problems', projectId: 'p9', taskId: 'a' }], ['asks', 'send-user-message', { action: 'pull-request-problems', projectId: 'p1', taskId: 'gone' }], ['gives', { outcome: 'sent', count: 0 }]]],
];

type BlockedRow = Pick<Session, 'taskId' | 'status' | 'transient' | 'startBlockedReason'>;
const blocked = (rows: Session[], live: string[]): unknown => toWireJson([...startBlockedReasonsOf(rows as BlockedRow[], new Set(live))].sort());
const held = (id: string, startBlockedReason: Session['startBlockedReason'], more: Partial<Session> = {}): Session => session(id, 'a', { status: 'suspended', startBlockedReason, ...more });
const ended = (id: string, startBlockedReason: Session['startBlockedReason'], more: Partial<Session> = {}): Session => session(id, 'a', { status: 'exited', startBlockedReason, ...more });

const blockedCases: Array<[Session[], string[]]> = [
  [[ended('1', 'never-started'), ended('2', null), ended('3', 'folder-missing')], []],
  [[ended('1', 'never-started'), held('2', null)], []],
  [[held('1', 'worktree-missing'), ended('2', 'never-started'), held('3', 'spawn-failed')], []],
  [[held('1', 'worktree-missing'), held('2', null), ended('3', 'never-started')], []],
  [[held('1', 'worktree-missing'), session('2', 'b', { startBlockedReason: 'never-started' })], ['a']],
  [[ended('1', 'never-started', { transient: true }), ended('2', 'never-started', { taskId: '' }), ended('3', undefined)], []],
];

const files = (ofWorld: World): Record<string, string> => ofWorld.files ?? {};

export default {
  'read-board': { call: runPhone, files, inputs: boardCases },
  'workflow-facts': { call: runPhone, files, inputs: workflowCases },
  'read-diff': { call: runPhone, files, inputs: diffCases },
  'pull-request-checks': { call: runPhone, files, inputs: checksCases },
  'start-blocked-reasons': { call: blocked, inputs: blockedCases },
};
