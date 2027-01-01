// What reaches an agent or the user after a move: messages, files, the list of processes left running. And two passes
// over a project that is opened.
import { holdTaskMessage } from '../../../../../../src/main/held-messages/held-messages';
import { remoteWorktreeBackendFor } from '../../../../../../src/main/git/remote-worktree';
import { worktreeSkipBeforeBase } from '../../../../../../src/main/git/worktree-manager';
import * as carry from '../../../../../../src/main/ipc/helpers/exit-message-carry';
import { deliverExitMessage } from '../../../../../../src/main/ipc/helpers/exit-message-delivery';
import { LeftoverProcessReports, leftoverProcessReports, publishLeftoverProcesses } from '../../../../../../src/main/ipc/helpers/leftover-process-reports';
import { getProjectRepos } from '../../../../../../src/main/ipc/helpers/project-repos';
import { captureName } from '../../../../../../src/main/ipc/helpers/session-file-delivery';
import * as spares from '../../../../../../src/main/ipc/helpers/spare-worktrees';
import { repairToolBreakdownDurations } from '../../../../../../src/main/ipc/helpers/tool-breakdown-repair';
import type { VerifiedOwnership } from '../../../../../../src/main/project-ownership/project-ownership';
import type { LeftoverProcessEntry } from '../../../../../../src/main/pty/process-tag/tagged-reap';
import type { InjectionReport } from '../../../../../../src/main/transition-engine/terminal-submit-scheduler';
import type { PerToolStat, Task } from '../../../../../../src/shared/types';
import { scenarios, sorted, type Call, type Log } from '../../../../automations/fixtures/record/steps';
import { row, session as sessionRow, task as taskRow } from '../../../../db/repositories/fixtures/record/harness';
import { task } from '../../../../transition-engine/engine/fixtures/recordings/rows';
import { closeDatabase, contextOf, Fake, openDatabases, replace, reportsTo, type World } from './world';

type Fate = carry.CarryingFate;
type Entry = LeftoverProcessEntry;

function app(world: World, log: Log) {
  const fake = new Fake(world, log);
  openDatabases(world);
  let onOutcome: ((report: InjectionReport) => void) | undefined;
  let abort = new AbortController();
  const context = contextOf(fake, {}, {
    terminalSubmitScheduler: {
      scheduleKeystrokes: (taskId: string, sessionId: string, commands: Array<{ text: string; verify: string }>, options: { mode: string; verifier: unknown; onOutcome: (report: InjectionReport) => void }) => {
        fake.ask('schedule', taskId, sessionId, commands.map(({ text, verify }) => [text, verify]), options.mode, options.verifier !== null);
        onOutcome = options.onOutcome;
      },
    },
    configManager: { getEffectiveConfig: () => ({ git: fake.quiet('git') }) },
    boardConfigManager: { getDefaultBaseBranchForPath: () => fake.quiet('board-branch') ?? null },
    spareWorktrees: world.answers?.['no-pool'] ? undefined : {
      stop: (projectPath: string) => fake.later('stop-spares', projectPath),
      sweep: async (projectPath: string, inputs: object | null, folders: () => Set<string>) => { await fake.later('sweep-spares', projectPath, inputs, [...folders()].sort()); },
    },
  });
  Object.assign(carry.exitMessageCarryReporter, { report: reportsTo(log, 'exit_message_carry') });
  const restore = replace({
    holdTaskMessage: (_context: unknown, input: { projectId: string; taskId: string; message: string }) => {
      const refused = fake.ask('hold', input.projectId, input.taskId, input.message);
      return refused ? { status: 'refused', error: refused } : { status: 'held' };
    },
    remoteWorktreeBackendFor: () => (fake.quiet('remote') ? {} : null),
  }, () => ({ holdTaskMessage, remoteWorktreeBackendFor }));
  const carried: carry.CarriedExitMessage[] = [];
  const reports = new LeftoverProcessReports();
  // The app has one for its whole run, and each list of calls starts with a new one.
  Object.assign(leftoverProcessReports, { pending: new Map(), identities: new Map(), unreportedLeft: new Map(), reapsInFlight: 0, reportListener: null });
  const releases: Array<() => void> = [];
  const tasks = { list: () => (fake.quiet('tasks') ?? []) as Task[], listArchived: () => (fake.quiet('archived') ?? []) as Task[] };
  return {
    end: restore,
    carry: (message: string, runId: string, fate: Fate) => carry.carryExitMessage(carried, { message, runId, fate, columnName: 'Review' }),
    'hold-carried': (projectId: string, restartFailed?: boolean) => {
      carry.holdCarriedExitMessages(context, { projectId, taskId: 'task-1234567890', columnName: 'Review', carried, automationRuns: getProjectRepos(context, projectId).automationRuns, restartFailed });
      return carried.length;
    },
    runs: () => (getProjectRepos(context, 'p').tasks as unknown as { db: { prepare: (sql: string) => { all: () => unknown } } }).db.prepare('SELECT id, detail FROM automation_runs').all(),
    deliver: (message: string, mode: 'immediate' | 'deferred', reason?: string) => deliverExitMessage(context, 't', 's', message, mode, null, abort.signal, reason),
    outcome: (report: Partial<InjectionReport>) => onOutcome?.(report as InjectionReport),
    abort: () => abort.abort(),
    'new-signal': () => { abort = new AbortController(); },
    begin: () => { releases.push(reports.beginReap()); },
    release: (index: number) => releases[index](),
    add: (name: string, entries: Entry[], titles: Record<string, string>, stopping: boolean, projectPath?: string) =>
      reports.add((report) => { fake.ask(name, report); }, entries, new Map(Object.entries(titles)), stopping, projectPath),
    remember: (entries: Entry[], projectPath: string) => reports.rememberLeft(entries, projectPath),
    left: (projectPath: string, taskId: string) => reports.leftInWorktree(projectPath, taskId),
    resolve: (processId: string) => reports.resolve(processId),
    listen: () => reports.setReportListener((report) => { fake.ask('heard', report.id); }),
    unlisten: () => reports.setReportListener(null),
    publish: (entries: Entry[], projectPath: string | null) => publishLeftoverProcesses(context.mainWindow, entries, new Map(), true, projectPath),
    repair: (projectId: string) => repairToolBreakdownDurations(
      (getProjectRepos(context, projectId).tasks as unknown as { db: never }).db, '/p/sessions',
      (sessionsDir, sessionIds) => fake.later('replay', sessionsDir, sessionIds) as never,
    ),
    breakdowns: () => (getProjectRepos(context, 'p').tasks as unknown as { db: { prepare: (sql: string) => { all: () => unknown } } }).db
      .prepare("SELECT id, tool_breakdown FROM sessions WHERE tool_breakdown LIKE '%:1,%' ORDER BY id").all(),
    saved: () => (getProjectRepos(context, 'p').tasks as unknown as { db: { prepare: (sql: string) => { all: () => unknown } } }).db
      .prepare("SELECT key, value FROM schema_meta WHERE key LIKE 'tool_breakdown%' ORDER BY key").all(),
    close: closeDatabase,
    'sweep-at-open': (projectPath: string) => spares.sweepSpareWorktreesAtOpen(context, { projectPath } as VerifiedOwnership, tasks),
    'discard-spares': (projectPath: string, withTasks: boolean) => spares.discardProjectSpares(context, projectPath, withTasks ? tasks : null),
  };
}

const run = (runId: string) => row('automation_runs', { id: runId, automation_id: 'a', automation_name: 'Ask', type: 'send_message', task_id: 't', swimlane_id: 'l', trigger: 'exit', status: 'succeeded', detail: 'As it was', started_at: 't' });
const board = [taskRow('t', { display_id: 1 }), run('r1'), run('r2')];
const kept = "CREATE TRIGGER keep_runs BEFORE UPDATE ON automation_runs BEGIN SELECT RAISE(ABORT, 'The runs are kept'); END";
const restart = (reason: string) => ({ kind: 'restart', reason });
const both: Call[] = [['carry', '/one', 'r1', restart('model')], ['carry', 'two', 'r2', { kind: 'yield' }]];
const CARRIED: Array<[World, Call[]]> = [
  [{ sql: { p: board } }, [
    ...both, ['carry', 'x', 'r', restart('effort')], ['carry', 'x', 'r', restart('plan-mode')], ['hold-carried', 'p'], ['hold-carried', 'p'], ['runs'],
    ['carry', '\u{1F680}'.repeat(10_000), 'r1', restart('model')], ['carry', '\u{1F680}'.repeat(10_001), 'r1', restart('model')], ['carry', 'x'.repeat(20_001), 'r1', { kind: 'yield' }],
  ]],
  [{ sql: { p: board } }, [...both, ['hold-carried', 'p', true], ['runs']]],
  [{ sql: { p: board }, answers: { hold: { $each: ['No task found.', { $throws: 'The board cannot be read' }] } } }, [...both, ['hold-carried', 'p'], ['runs']]],
  [{ sql: { p: board }, answers: { hold: { $each: ['No task found.', { $throws: 'The board cannot be read' }] } } }, [...both, ['hold-carried', 'p', true], ['runs']]],
  [{ sql: { p: [...board, kept] }, answers: { hold: 'No task found.' } }, [...both, ['hold-carried', 'p'], ['runs']]],
];

const ended = (outcome: string, more: object = {}) => ({ outcome, reachedPermissionPrompt: false, ...more });
const DELIVERED: Array<[World, Call[]]> = [
  [{}, [
    ['deliver', '/a', 'immediate'], ['outcome', ended('confirmed')], ['outcome', ended('failed')], ['abort'], ['new-signal'],
    ['deliver', 'b', 'deferred'], ['outcome', ended('unconfirmed')],
    ['deliver', 'c', 'immediate'], ['outcome', ended('failed', { reason: 'The session exited' })],
    ['deliver', 'd', 'immediate'], ['outcome', ended('failed')],
    ['deliver', 'e', 'immediate'], ['outcome', ended('cancelled')],
    ['deliver', 'f', 'immediate'], ['outcome', ended('cancelled', { reason: '' })],
    ['deliver', 'g', 'immediate'], ['outcome', ended('confirmed', { reachedPermissionPrompt: true })],
    ['deliver', 'h', 'immediate'], ['abort'], ['outcome', ended('confirmed')],
    ['deliver', 'i', 'immediate'], ['abort'], ['outcome', ended('confirmed')], ['new-signal'],
    ['deliver', 'j', 'immediate', 'The task moved on.'], ['abort'],
  ]],
];

const left = (pid: number, changes: Partial<Entry> = {}): Entry => ({ taskId: 't', pid, startKey: `at-${pid}`, label: 'node (vite)', outcome: 'kept', reason: 'window', because: null, place: 'worktree', ...changes });
const LEFT: Array<[World, Call[]]> = [
  [{}, [
    ['listen'], ['add', 'show', [], {}, true], ['tick', 10_000],
    ['add', 'show', [left(1), left(2, { taskId: 'u', outcome: 'stopped', reason: null, place: 'project' })], { t: 'Fix it' }, true, '/p'], ['tick', 399],
    ['add', 'show-later', [left(3, { outcome: 'failed', reason: null })], { t: 'Fix it' }, true, '/p'], ['tick', 399], ['tick', 1], ['tick', 10_000],
    ['resolve', '00000000-0000-4000-8000-000000000001'], ['resolve', 'gone'],
    ['add', 'show', [left(4)], {}, true], ['add', 'show', [left(5)], {}, false], ['tick', 400],
    ['unlisten'], ['add', 'show', [left(6)], {}, true], ['tick', 400],
  ]],
  [{}, [
    ['add', 'show', [left(0)], {}, true], ...[1, 2, 3, 4, 5, 6, 7, 8].map((): Call => ['tick', 0]),
    ...Array.from({ length: 20 }, (_, index): Call[] => [['tick', 399], ['add', 'show', [left(index + 1)], {}, true]]).flat(), ['tick', 20], ['tick', 400],
  ]],
  [{}, [
    ['begin'], ['begin'], ['add', 'show', [left(1)], {}, false], ['add', 'show', [left(2)], {}, true], ['tick', 1000], ['release', 0], ['release', 0], ['tick', 1000],
    ['release', 1], ['tick', 400], ['begin'], ['add', 'show', [left(3)], {}, true], ['tick', 7999], ['tick', 1], ['release', 2], ['tick', 400],
  ]],
  [{ answers: { show: { $throws: 'The page is gone' } } }, [['listen'], ['add', 'show', [left(1)], {}, true], ['tick', 400]]],
  [{}, [
    ['add', 'show', [left(1), left(2, { outcome: 'stopped' }), left(3, { place: 'project' }), left(4, { taskId: 'u' }), left(5, { startKey: '' })], {}, true, '/p'], ['add', 'show', [left(6)], {}, true],
    ['remember', [left(1), left(7), left(8, { outcome: 'stopped' }), left(9, { place: 'project' })], '/p'], ['remember', [left(7), left(10)], '/other'],
    ['left', '/p', 't'], ['left', '/other', 't'], ['left', '/p', 'u'], ['left', '/p', 'v'],
  ]],
  [{}, [['publish', [left(1)], '/p'], ['tick', 400], ['publish', [], '/p'], ['publish', [left(2)], null], ['tick', 400]]],
  [{ windowGone: true }, [['publish', [left(1)], '/p'], ['tick', 400]]],
];

const stat = (duration: number, more: Partial<PerToolStat> = {}): PerToolStat => ({ toolName: 'Bash', callCount: 2, totalDurationMs: duration, interruptedCount: 0, ...more });
const measured = (sessionId: string, breakdown: object[], values: object = {}) => sessionRow(sessionId, 't', { status: 'exited', tool_breakdown: JSON.stringify(breakdown), started_at: `2026-12-01T00:00:0${sessionId.slice(1)}.000Z`, ...values });
const RECORDS = [taskRow('t', { display_id: 1 }), measured('s1', [stat(90)]), measured('s2', [stat(90), stat(80, { toolName: 'Read', resultTokens: 7 })], { status: 'suspended' }), measured('s3', [stat(90)]), measured('s4', [stat(90)], { status: 'running' })];
const saved = (key: string, value: string) => row('schema_meta', { key, value });
const MANY = [taskRow('t', { display_id: 1 }), `WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 201)
  INSERT INTO sessions (id, task_id, session_type, command, cwd, started_at, status, tool_breakdown)
  SELECT printf('s%03d', i), 't', 'claude_agent', 'claude', '/repo', printf('%03d', i), 'exited', '${JSON.stringify([stat(90)])}' FROM n`];
const LOOK: Call[] = [['breakdowns'], ['saved']];
const REPAIRS: Array<[World, Call[]]> = [
  [{ sql: { p: RECORDS }, answers: { replay: { breakdowns: { s1: [stat(1)], s2: [stat(1, { callCount: 3 }), stat(1, { toolName: 'Read', waitedCount: 1 })], s4: [stat(1)] }, unreadable: [] } } }, [['repair', 'p'], ...LOOK, ['repair', 'p']]],
  [{ sql: { p: RECORDS }, answers: { replay: { $each: [{ breakdowns: { s1: [stat(1)] }, unreadable: ['s3', 's2'] }, { breakdowns: { s2: [stat(1)] }, unreadable: [] }] } } }, [['repair', 'p'], ...LOOK, ['repair', 'p'], ...LOOK]],
  // The project is removed while the logs are read.
  [{ sql: { p: RECORDS }, answers: { replay: { $after: 100, $value: { breakdowns: { s1: [stat(1)] }, unreadable: [] } } } }, [['repair', 'p'], ['close', 'p'], ['tick', 100]]],
  ...['not JSON', '{"s1":1}', '["s1",2]', '[]'].map((list): [World, Call[]] => [
    { sql: { p: [...RECORDS, saved('tool_breakdown_duration_repair_retry', list)] }, answers: { replay: { breakdowns: {}, unreadable: [] } } }, [['repair', 'p'], ['saved']],
  ]),
  [{ sql: { p: [taskRow('t', { display_id: 1 })] } }, [['repair', 'p'], ['saved']]],
  [{ sql: { p: MANY }, answers: { replay: { $each: [{ breakdowns: { s001: [stat(1)], s101: [stat(1)] }, unreadable: ['s002'] }, { breakdowns: { s001: [stat(1)], s101: [stat(1)] }, unreadable: [] }, { $throws: 'The worker is gone' }] } } }, [['repair', 'p'], ...LOOK]],
  [{ sql: { p: [...RECORDS, "CREATE TRIGGER keep_sessions BEFORE UPDATE ON sessions WHEN OLD.id = 's2' BEGIN SELECT RAISE(ABORT, 'The rows are kept'); END"] }, answers: { replay: { breakdowns: { s1: [stat(1)], s2: [stat(1)] }, unreadable: [] } } }, [['repair', 'p'], ...LOOK]],
  ...[[], ['s3']].map((unreadable): [World, Call[]] => [
    { sql: { p: [...RECORDS, "CREATE TRIGGER keep_flags BEFORE INSERT ON schema_meta BEGIN SELECT RAISE(ABORT, 'The flags are kept'); END"] }, answers: { replay: { breakdowns: { s1: [stat(1)] }, unreadable } } }, [['repair', 'p'], ...LOOK],
  ]),
];

const GIT = { worktreesEnabled: true, autoCleanup: true, defaultBaseBranch: 'trunk', copyFiles: ['.env'], initScript: ' npm ci\n', stopScript: null, linkNodeModules: true, linkFolders: ['cache'], holdPromptForInitScript: true, prAutoRefresh: true, autoFetch: true, prBypassCountsAsReady: false };
const placed = [task({ id: 'a', worktree_folder: '5' }), task({ id: 'b', worktree_path: '/p/.kangentic/worktrees/6' }), task({ id: 'c', worktree_folder: '', worktree_path: '' }), task({ id: 'd', worktree_folder: '7', worktree_path: '/p/.kangentic/worktrees/8-old' })];
const known = { tasks: placed.slice(0, 2), archived: placed.slice(2), git: GIT };
const SPARES: Array<[World, Call[]]> = [
  [{ answers: known }, [['sweep-at-open', '/p'], ['discard-spares', '/p', true], ['discard-spares', '/p', false]]],
  [{ answers: { ...known, 'board-branch': 'develop', 'sweep-spares': { $throws: 'The folder is held' } } }, [['sweep-at-open', '/p'], ['discard-spares', '/p', true]]],
  [{ answers: { ...known, remote: true } }, [['sweep-at-open', '/p'], ['discard-spares', '/p', true]]],
  [{ answers: { git: { $throws: 'The settings cannot be read' }, tasks: { $throws: 'The rows cannot be read' } } }, [['sweep-at-open', '/p'], ['discard-spares', '/p', true], ['discard-spares', '/p', false]]],
];

const inputsOf = (git: object, boardBranch: string | null) => sorted(spares.spareInputsFor({
  configManager: { getEffectiveConfig: () => ({ git }) }, boardConfigManager: { getDefaultBaseBranchForPath: () => boardBranch },
} as never, '/p'));

export default {
  'carried-exit-messages': scenarios(app, CARRIED),
  'exit-deliveries': scenarios(app, DELIVERED),
  'leftover-reports': scenarios(app, LEFT),
  'tool-breakdown-repairs': scenarios(app, REPAIRS),
  'spare-sweeps': scenarios(app, SPARES),
  'spare-inputs': {
    call: inputsOf,
    inputs: [
      [GIT, null], [GIT, 'develop'], [GIT, ''], [{ ...GIT, defaultBaseBranch: '' }, null], [{ ...GIT, initScript: '  ' }, null], [{ ...GIT, initScript: null }, null], [{ ...GIT, worktreesEnabled: false }, null],
      [{ ...GIT, linkNodeModules: false, copyFiles: [], linkFolders: [] }, null],
    ] as Array<[object, string | null]>,
  },
  'worktree-folders': { call: (rows: Task[]) => [...spares.worktreeFoldersOf(rows)].sort(), inputs: [[[]], [placed], [[placed[0], placed[0]]]] },
  'spare-unplaced': {
    call: (asked: Task) => {
      const restore = replace({ worktreeSkipBeforeBase: () => null }, () => ({ worktreeSkipBeforeBase }));
      const answer = spares.isSpareEligible(asked, '/p', true);
      restore();
      return answer;
    },
    inputs: [task(), ...placed, task({ branch_name: 'b' }), task({ base_branch: 'develop' }), task({ branch_name: '', base_branch: '' })].map((asked) => [asked]),
  },
  ...Object.fromEntries((['win32', 'linux'] as const).map((platform) => [`capture-names-${platform === 'win32' ? 'windows' : platform}`, {
    call: captureName, now: '2026-12-23T09:08:07.654Z', platform,
    inputs: [
      ['/tmp/shot one.png'], ['/tmp/..hidden'], ['/tmp/...'], ['/tmp/a:b*c?.txt'], ['/tmp/caf\u00e9 \u4e2d\u6587 \u0661.md'], ['/tmp/\u{1F680}x.png'], ['/tmp/ spaced '], [`/tmp/${'a'.repeat(130)}.png`],
      [`/tmp/${'\u{20000}'.repeat(61)}`], [`/tmp/${'\u{20000}'.repeat(60)}x`], ['C:\\Users\\dev\\shot.png'], ['/'], ['/tmp/e\u0301.txt'],
    ],
  }])),
};
