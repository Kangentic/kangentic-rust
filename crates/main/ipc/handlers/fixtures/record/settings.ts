// A session that is paused, and one that starts again because its task, its column or its Board Profile changed.
import { deliverAgentMessageInBackground } from '../../../../../../src/main/automations/turn-end/agent-message-delivery';
import { markRecapSession, recapKindOf, resetRecapSessionsForTests } from '../../../../../../src/main/automations/turn-end/recap-turns';
import { projectDbs } from '../../../../../../src/main/db/database';
import { autoSpawnForTask, createTransitionEngine, resolveInjectionVerifier } from '../../../../../../src/main/ipc/helpers/agent-spawn';
import { planAutoSpawnReconcile } from '../../../../../../src/main/ipc/handlers/auto-spawn-reconcile';
import { getProjectRepos } from '../../../../../../src/main/ipc/helpers';
import * as reconcile from '../../../../../../src/main/ipc/handlers/session-reconcile';
import * as propagation from '../../../../../../src/main/ipc/handlers/strategy-propagation';
import { withTaskLock } from '../../../../../../src/main/ipc/task-lifecycle-lock';
import * as override from '../../../../../../src/main/ipc/handlers/task-runtime-override';
import type { SpawnPhase } from '../../../../../../src/main/transition-engine/spawn-progress';
import type { BoardProfile, Session, Swimlane, Task } from '../../../../../../src/shared/types';
import { session } from '../../../task-lifecycle/fixtures/record/small';
import { closeDatabase, contextOf, Fake, openDatabases, replace, type World } from '../../../task-lifecycle/fixtures/record/world';
import { scenarios, type Call, type Log } from '../../../../automations/fixtures/record/steps';
import { CODE_REVIEW, DONE, EXECUTING, PLANNING, session as sessionRow, task as taskRow, TO_DO } from '../../../../db/repositories/fixtures/record/harness';
import { lane, task } from '../../../../transition-engine/engine/fixtures/recordings/rows';
import { boardConfig, setPaths, settings, standInChurn } from './churn';
import { provideElectron } from './electron';
import { CLAUDE, meteredSessions, standInReads, usage } from './metrics';

type Overrides = { agent?: string; model?: string | null; effort?: string | null; isolatedSwimlaneId?: string | null; forceFresh?: boolean; keepSessionMode?: boolean; accountId?: string; sessionStartContext?: string };
type Report = { outcome: string; reason?: string };
type Sent = { taskId: string; sessionId: string; message: string; mode: string; freshlySpawned?: boolean; onOutcome: (report: Report) => void };

type Handlers = Record<string, (...values: unknown[]) => unknown>;
type Parts = Record<string, unknown>;

/** The app with the messages of a task's settings. `more` gives the parts that other messages need beside those. */
export function appWith(world: World, log: Log, more: (fake: Fake) => { board?: Parts; config?: Parts; context?: Parts } = () => ({})) {
  const fake = new Fake(world, log);
  openDatabases(world);
  const { board, config, context: others } = more(fake);
  resetRecapSessionsForTests();
  const live = () => ((fake.quiet('sessions') ?? []) as Session[]);
  const context = contextOf(fake, {
    ...meteredSessions(fake),
    getFirstReportedEffort: (id: string) => fake.quiet('first-effort', id) ?? null,
    findLiveSessionByTaskId: (taskId: string) => live().find((one) => one.taskId === taskId && (one.status === 'running' || one.status === 'queued')),
    suspend: (id: string) => fake.later('suspend', id),
    holdColumnSlot: (projectId: string, taskId: string) => { fake.ask('hold-slot', projectId, taskId); return () => { fake.ask('release-slot', taskId); }; },
    markIdleAuthoritative: (id: string) => { fake.ask('idle', id); },
    rebuildQueuedCommand: (id: string, to: { model: string | null; effort: string | null }) => fake.ask('rebuild', id, to.model, to.effort) ?? false,
    drainQueue: () => { fake.ask('drain'); },
  }, {
    boardConfigManager: { ...boardConfig(fake), getBoardProfiles: (path?: string) => fake.ask('profiles', path ?? null) ?? [], ...board },
    configManager: { ...settings(fake), ...config },
    boardEvents: { emitBoardChanged: (event: object) => { fake.ask('board-changed', event); } },
    terminalSubmitScheduler: { cancel: (taskId: string) => { fake.ask('cancel-typing', taskId); } },
    ...others,
  });
  const restoreReads = standInReads(fake);
  const restoreChurn = standInChurn(fake);
  const db = projectDbs.get('p')!;
  let told: ((report: Report) => void) | undefined;
  const restore = replace({
    createTransitionEngine: (...parts: unknown[]) => ({
      resumeSuspendedSession: async (of: Task, permission: string | null | undefined, skipsTemplate: boolean, prompt: string | undefined, signal: unknown, agent: unknown, prefix: unknown, overrides: Overrides) => {
        if (!skipsTemplate || signal || agent || prefix) throw new TypeError('A restart passes none of these.');
        const { agent: runs, model, effort, isolatedSwimlaneId, forceFresh, keepSessionMode, accountId, sessionStartContext } = overrides;
        const asked = { runs, model: model ?? null, effort: effort ?? null, isolated: isolatedSwimlaneId ?? null, fresh: forceFresh ?? false, keeps: keepSessionMode ?? false, account: accountId ?? null, context: sessionStartContext ?? null };
        let answer: Record<string, string | null> | null;
        try {
          answer = await fake.later('resume', of.id, of.swimlane_id, of.session_id, permission ?? null, prompt ?? null, asked, parts.slice(6)) as typeof answer;
        } catch (error) {
          throw error instanceof Error && error.message === 'aborted' ? new DOMException('This operation was aborted', 'AbortError') : error;
        }
        if (answer?.session) db.prepare('UPDATE tasks SET session_id = ? WHERE id = ?').run(answer.session, of.id);
        return { unsentPrompt: answer?.unsent ?? null, typedOpening: answer?.opening ?? null };
      },
    }),
    autoSpawnForTask: (_context: unknown, projectId: string, of: { id: string; title: string }, laneId: string) => fake.later('auto-spawn', of.id, projectId, of.title, laneId),
    deliverAgentMessageInBackground: (_context: unknown, sent: Sent) => { fake.ask('message', sent.taskId, sent.sessionId, sent.message, sent.mode, sent.freshlySpawned === true); told = sent.onOutcome; },
    resolveInjectionVerifier: () => null,
  }, () => ({ createTransitionEngine, autoSpawnForTask, deliverAgentMessageInBackground, resolveInjectionVerifier }));
  const handlers: Handlers = {};
  provideElectron({ ipcMain: { handle: (channel: string, handler: (...values: unknown[]) => unknown) => { handlers[channel] = handler; } } });
  override.registerTaskRuntimeOverrideHandlers(context);
  setPaths(fake.quiet('paths'));
  const repos = (projectId = 'p') => getProjectRepos(context, projectId);
  const methods = {
    end: () => { restore(); restoreChurn(); restoreReads(); resetRecapSessionsForTests(); },
    now: (name: string, answer: unknown) => { world.answers = { ...world.answers, [name]: answer }; },
    sql: (statement: string) => { db.exec(statement); },
    rows: (query: string) => db.prepare(query).all(),
    close: (projectId: string) => { closeDatabase(projectId); },
    lock: (taskId: string, milliseconds: number) => { void withTaskLock(taskId, () => new Promise<void>((resolve) => { setTimeout(resolve, milliseconds); })); },
    recap: (id: string) => { markRecapSession(id, 'return'); },
    'recap-of': (id: string) => recapKindOf(id),
    told: (report: Report) => { told!(report); },
    suspend: (projectId: string, taskId: string, source: 'user' | 'system' | 'auto') => { reconcile.applySuspendDbWrites(context, projectId, taskId, source); },
    restart: (projectId: string, taskId: string, options: { phase: SpawnPhase; resumePrompt?: string; accountId?: string; sessionStartContext?: string }) => reconcile.restartSessionForSettingsChange(context, projectId, '/p', taskId, options),
    link: (projectId: string, taskId: string) => {
      const found = reconcile.reconcileTaskSessionRef(context, projectId, taskId);
      return [found.task.session_id, found.liveSession?.id ?? null];
    },
    pick: (sender: { id: number; gone?: boolean } | null, input: object, projectId?: string | null) =>
      handlers['task:setRuntimeOverride'](sender && { sender: { id: sender.id, isDestroyed: () => sender.gone ?? false } }, input, projectId),
    apply: (taskId: string, changed: { model: boolean; effort: boolean }) => override.applyTaskSettingsToLiveSession(context, 'p', '/p', taskId, changed),
    propagate: (label: string, changes: propagation.StrategyChange[], projectId: string | null) => { propagation.propagateStrategyToLiveSessions(context, label, changes, projectId); },
    // The change of a stored column, with the tasks as they are now.
    edit: (projectId: string, laneId: string, before: Partial<Swimlane> | null, after: Partial<Swimlane>) => {
      const stored = repos(projectId).swimlanes.getById(laneId)!;
      const changes = propagation.buildColumnStrategyChanges({ context, projectId, before: before && { ...stored, ...before }, after: { ...stored, ...after } });
      propagation.propagateStrategyToLiveSessions(context, 'COLUMN', changes, projectId);
    },
    changes: (projectId: string | null, before: Swimlane | null, after: Swimlane) => propagation.buildColumnStrategyChanges({ context, projectId, before, after })
      .map(({ task: of, before: was, after: is, sourceName }) => [of.id, was && [was.model_override, was.effort_override, was.auto_spawn], is && [is.model_override, is.effort_override, is.auto_spawn], sourceName]),
    profiles: (previous: BoardProfile[], next: BoardProfile[], projectId: string | null) => { propagation.propagateBoardProfileChange(context, previous, next, projectId); },
  };
  return { fake, context, handlers, methods };
}
const app = (world: World, log: Log) => appWith(world, log).methods;

export const PROJECT = { id: 'p', name: 'Project', path: '/p', github_url: null, default_agent: 'claude', default_model: null, default_effort: null, group_id: null, position: 0, last_opened: 't', created_at: 't' };
export const running = (id = 's', taskId = 't', changes: Partial<Session> = {}) => session(id, { taskId, ...changes });
const AGENTS = { $by: { claude: CLAUDE, keeps: { ...CLAUDE, agent: 'keeps', resumeKeepsSessionModel: true } } };
const HERE = '/p/.kangentic/worktrees/w';
let cards = 0;
export const card = (values: object = {}, id = 't') => taskRow(id, { display_id: (cards += 1), swimlane_id: EXECUTING, session_id: 's', agent: 'claude', created_at: '2026-12-01T00:00:00.000Z', updated_at: '2026-12-01T00:00:00.000Z', ...values });
export const recordOf = (values: object = {}, id = 's', taskId = 't') => sessionRow(id, taskId, { status: 'running', applied_model: 'opus', applied_effort: 'high', agent_session_id: 'c', ...values });
export const given = (rows: string[], answers: object = {}, more: Partial<World> = {}): World => ({
  open: { id: 'p', path: '/p' }, projects: [PROJECT], sql: { p: rows }, ...more,
  answers: { sessions: [running()], agents: AGENTS, resume: { session: 's2' }, ...answers },
});
export const now = (name: string, answer: unknown): Call => ['now', name, answer];
export const TASKS: Call = ['rows', 'SELECT id, session_id, model_override, effort_override, profile_id, swimlane_id FROM tasks ORDER BY id'];
const RECORDS: Call = ['rows', 'SELECT id, status, suspended_by, suspended_at, exited_at, agent_session_id, applied_model, applied_effort, total_cost_usd, lines_added FROM sessions ORDER BY id'];
const lines = { linesAdded: 1, linesRemoved: 2, filesChanged: 3 };
const suspend = (projectId = 'p', taskId = 't', source = 'user'): Call => ['suspend', projectId, taskId, source];

const SUSPENDS: Array<[World, Call[]]> = [
  // Everything that is written down of one that ran.
  [given([card({ worktree_path: HERE, base_branch: 'dev' }), recordOf()], { usage: usage(), 'agent-name': 'claude', paths: [HERE, `${HERE}/.git`, '/p/.git'], churn: lines, index: null }), [suspend(), TASKS, RECORDS, suspend()]],
  // The branch a count is from comes from the settings, and a project can be gone.
  [given([card(), recordOf()], { 'board-branch': 'trunk', paths: ['/p/.git'], churn: lines }), [suspend('p', 't', 'auto'), RECORDS]],
  [given([card(), recordOf()], { paths: ['/p/.git'], churn: lines }, { projects: [] }), [suspend('p', 't', 'system'), RECORDS]],
  // One that waited keeps its prompt, unless it has no conversation.
  ...[{}, { agent_never_ran_at: 't' }, { agent_session_id: null }].map((values): [World, Call[]] => [given([card(), recordOf({ status: 'queued', ...values })]), [suspend(), TASKS, RECORDS]]),
  ...['suspended', 'exited', 'orphaned'].map((status): [World, Call[]] => [given([card(), recordOf({ status })]), [suspend(), TASKS, RECORDS]]),
  [given([card(), recordOf({ agent_session_id: null })]), [suspend(), TASKS, RECORDS]],
  // No task, no session, no record, and another task's record.
  [given([card({ session_id: null }), recordOf(), card({ session_id: '' }, 'empty'), card({ session_id: 'nobody' }, 'lost')]), [suspend('p', 'gone'), suspend(), suspend('p', 'empty'), suspend('p', 'lost'), TASKS, RECORDS, suspend('nowhere')]],
];

const restart = (options: object = {}, taskId = 't', projectId = 'p'): Call => ['restart', projectId, taskId, { phase: 'switching-model', ...options }];
const fast = { id: 'fast', name: 'Fast', columns: { [EXECUTING]: { modelOverride: 'haiku', permissionMode: 'plan' } } };
const after = (milliseconds: number, value: unknown) => ({ $after: milliseconds, $value: value });
const RESTARTS: Array<[World, Call[]]> = [
  [given([card(), recordOf()], { suspend: after(10, null), resume: after(10, { session: 's2' }) }), [restart(), TASKS, ['tick', 10], ['tick', 10], TASKS, RECORDS]],
  // With a message, which is typed when the command could not carry it.
  [given([card(), recordOf()]), [restart({ resumePrompt: 'Go on', accountId: 'a', sessionStartContext: 'You moved.' }), ['sql', "UPDATE tasks SET session_id = 's'"], restart({ resumePrompt: '', accountId: '', sessionStartContext: '' })]],
  [given([card(), recordOf()], { resume: { session: 's2', opening: 'Open', unsent: 'Go on' } }), [
    restart({ resumePrompt: 'Go on' }), ...['confirmed', 'unconfirmed', 'failed', 'cancelled'].map((outcome): Call => ['told', { outcome }]), ['told', { outcome: 'failed', reason: 'why' }],
    now('resume', { session: 's3', unsent: ' ', opening: '' }), restart(), now('resume', { session: 's4', unsent: 'Left' }), restart(), now('resume', { unsent: 'Lost' }), restart(), TASKS,
  ]],
  // The column, the profile and the project say what it runs with.
  [given([card({ profile_id: 'fast' }), recordOf(), `UPDATE swimlanes SET model_override = 'opus', effort_override = 'low', permission_mode = 'acceptEdits', session_target = 'isolated', session_spawn_strategy = 'always_spawn_new' WHERE id = '${EXECUTING}'`], { profiles: [fast] }), [
    restart(), now('profiles', { $throws: 'The board file cannot be read' }), restart(), ['sql', "UPDATE tasks SET profile_id = NULL, model_override = 'sonnet', effort_override = 'max', agent_override = 'codex'"], restart(),
  ]],
  [given([card(), recordOf()], {}, { projects: [{ ...PROJECT, default_model: 'opus', default_effort: 'high' } as never] }), [restart(), ['sql', "UPDATE tasks SET agent_override = 'codex'"], restart()]],
  [given([card(), recordOf()], {}, { projects: [] }), [restart()]],
  // What can go wrong.
  [given([card({ session_id: null }), recordOf()]), [restart(), restart({}, 'gone'), restart({}, 't', 'nowhere')]],
  [given([card(), recordOf()], { suspend: { $throws: 'It holds on' } }), [restart(), TASKS, RECORDS]],
  [given([card(), recordOf()], { suspend: after(10, null) }), [restart(), ['sql', 'DELETE FROM sessions; DELETE FROM tasks'], ['tick', 10]]],
  [given([card(), recordOf()], { suspend: after(10, null) }), [restart(), ['sql', `UPDATE tasks SET swimlane_id = '${CODE_REVIEW}'`], ['tick', 10], TASKS]],
  [given([card(), recordOf()], { suspend: after(10, null) }), [restart(), ['sql', 'ALTER TABLE tasks RENAME TO lost'], ['tick', 10]]],
  // The project is removed meanwhile.
  [given([card(), recordOf()], { suspend: after(10, null) }), [restart(), ['close', 'p'], ['tick', 10]]],
  [given([card(), recordOf()], { resume: after(10, { session: 's2' }) }), [restart(), ['close', 'p'], ['tick', 10]]],
  // What comes after the start fails.
  [given([card(), recordOf()], { resume: after(10, { session: 's2' }) }), [restart(), ['sql', 'DROP TABLE sessions'], ['tick', 10], TASKS]],
  [given([card(), recordOf()], { resume: { $throws: 'No such agent' } }), [restart(), TASKS, RECORDS]],
  [given([card(), recordOf()], { resume: { $throws: 'aborted' } }), [restart(), TASKS, RECORDS]],
];

const link = (taskId = 't', projectId = 'p'): Call => ['link', projectId, taskId];
const LINKS: Array<[World, Call[]]> = [
  [given([card(), card({ session_id: null }, 'free'), card({ session_id: 'ended' }, 'over')]), [
    link(), link('free'), link('over'), TASKS, now('sessions', [running('s', 't', { status: 'queued' }), running('new', 'over'), running('f', 'free', { status: 'suspended' })]), link(), link('over'), link('free'), TASKS,
    now('sessions', [running('s', 't', { status: 'exited' }), running('s3', 't')]), link(), now('sessions', [running('s3', 't', { status: 'suspended' })]), link(), TASKS, link('gone'), link('t', 'nowhere'),
    ['sql', "UPDATE tasks SET session_id = ''"], link(),
  ]],
];

const pick = (input: object, projectId?: string | null, sender: object | null = { id: 1 }): Call => ['pick', sender, { taskId: 't', ...input }, ...(projectId === undefined ? [] : [projectId])];
const LINE: Call = ['rows', "SELECT model_override, effort_override, profile_id, session_id FROM tasks WHERE id = 't'"];
const again: Call = ['sql', "UPDATE tasks SET session_id = 's'"];
const PICKS: Array<[World, Call[]]> = [
  // Nowhere to write to.
  [given([card()], {}, { open: { id: null, path: null } }), [pick({ model: 'haiku' }), pick({ model: 'haiku' }, null), pick({ model: 'haiku' }, 'unknown'), pick({ model: 'haiku' }, 'p'), LINE]],
  [given([card(), recordOf()]), [pick({ taskId: 'gone', model: 'haiku' }), pick({ model: 'haiku' }, 'p', { id: 2 }), pick({}, 'p', null), LINE]],
  // A model, an effort, and what the session runs with already.
  [given([card(), recordOf()]), [
    pick({ model: 'opus' }), pick({ effort: 'high' }), LINE, pick({ model: 'haiku' }), LINE, again, pick({ model: 'opus', effort: 'low' }), again, pick({ effort: 'max' }), again, pick({ model: null, effort: null }), LINE, pick({}),
    now('usage', usage({ model: { effort: 'low' } })), again, pick({ effort: 'low' }), again, pick({ effort: 'high' }), now('first-effort', 'low'), again, pick({ effort: 'high' }), again, pick({ model: 'opus' }),
  ]],
  // A pick takes a task off its profile.
  [given([card({ profile_id: 'fast' }), recordOf({ applied_model: 'haiku' })], { profiles: [fast] }), [['apply', 't', { model: false, effort: false }], ['apply', 't', { model: true, effort: true }], pick({ model: null }), LINE, pick({ effort: 'low' }), LINE]],
  [given([card({ profile_id: 'fast' }), recordOf({ applied_model: 'haiku' }), `UPDATE swimlanes SET model_override = 'opus' WHERE id = '${EXECUTING}'`], { profiles: [fast] }), [pick({ effort: 'high' }), LINE]],
  // Which agent it is.
  [given([card({ agent: null }), recordOf()], { resume: after(10, { session: 's2' }) }), [pick({ model: 'haiku' }), LINE, now('agent-name', 'claude'), pick({ model: 'haiku' }), ['tick', 10], LINE]],
  [given([card({ agent: 'nobody' }), recordOf(), card({ agent: null, session_id: null }, 'free')]), [pick({ model: 'haiku' }), pick({ taskId: 'free', model: 'haiku' }), ['sql', "UPDATE tasks SET agent = ''"], pick({ model: 'haiku' }), TASKS]],
  [given([card({ agent: 'keeps' }), recordOf()]), [pick({ model: 'haiku', effort: 'low' }), LINE]],
  // It ended by itself, or waits for its turn.
  [given([card(), recordOf()], { sessions: [running('s', 't', { status: 'exited' })] }), [pick({ model: 'haiku' }), LINE]],
  [given([card(), recordOf({ status: 'queued' })], { sessions: [running('s', 't', { status: 'queued' })] }), [pick({ model: 'haiku' }), RECORDS, now('rebuild', true), pick({ effort: 'low' }), RECORDS]],
  [given([card(), sessionRow('s', 't')]), [pick({ model: 'haiku' })]],
  // It has no conversation yet.
  [given([card(), recordOf({ agent_session_id: null })]), [pick({ model: 'haiku' }), LINE, RECORDS]],
  // It does not come back, and two at once.
  [given([card(), recordOf()], { resume: { $throws: 'No such agent' }, 'board-changed': { $throws: 'A listener failed' } }), [pick({ model: 'haiku' }, 'p', { id: 1, gone: true }), LINE, RECORDS]],
  [given([card(), recordOf()], { suspend: after(10, null), resume: after(10, { session: 's' }) }), [pick({ model: 'haiku' }), pick({ effort: 'high' }), LINE, ['tick', 10], LINE, ['tick', 10], LINE]],
  // The task is just being started.
  [given([card({ session_id: null }), recordOf()], { sessions: [] }), [['lock', 't', 10], pick({ model: 'haiku' }), LINE, again, now('sessions', [running()]), ['tick', 10], LINE]],
  // A recap that is not answered yet goes along.
  [given([card(), recordOf()]), [['recap', 's'], pick({ model: 'haiku' }), ['recap-of', 's'], ['recap-of', 's2']]],
  [given([card(), recordOf()], { resume: { $throws: 'No' } }), [['recap', 's'], pick({ model: 'haiku' }), ['recap-of', 's']]],
];

const change = (id: string, before: Partial<Swimlane> | null, after_: Partial<Swimlane> | null, of: Partial<Task> = {}): propagation.StrategyChange => ({
  task: task({ id, title: `Task ${id}`, swimlane_id: EXECUTING, session_id: null, ...of }), before: before && lane({ id: EXECUTING, ...before }), after: after_ && lane({ id: EXECUTING, ...after_ }), sourceName: 'Executing',
});
const [ON, OFF] = [{ auto_spawn: true }, { auto_spawn: false }];
const PLANNED: Array<[propagation.StrategyChange[], string[], string[]]> = [
  [[], [], []],
  [[change('a', OFF, ON), change('held', OFF, ON), change('busy', OFF, ON), change('same', ON, ON), change('no-before', null, ON), change('no-after', OFF, null)], ['held'], ['busy']],
  [[change('todo', OFF, { ...ON, role: 'todo' }), change('done', OFF, { ...ON, role: 'done' })], [], []],
  [[change('a', ON, OFF), change('b', ON, OFF, { session_id: 's' }), change('c', ON, OFF, { session_id: '' }), change('d', { ...ON, role: 'done' }, { ...OFF, role: 'done' }, { session_id: 's' })], ['b'], ['b']],
];

export const edit = (before: Partial<Swimlane> | null, after_: Partial<Swimlane>, laneId = EXECUTING, projectId = 'p'): Call => ['edit', projectId, laneId, before, after_];
const paused = (id: string, taskId: string, by: string) => sessionRow(id, taskId, { status: 'suspended', suspended_by: by, suspended_at: '2026-12-02T00:00:00.000Z', agent_session_id: `c-${id}` });
export const model = (name: string | null) => ({ model_override: name });
const effort = (name: string | null) => ({ effort_override: name });
const EDITS: Array<[World, Call[]]> = [
  // A column begins to start agents.
  [given([
    card({ session_id: null }), card({ session_id: null }, 'held'), paused('h', 'held', 'user'), card({ session_id: null }, 'idle'), paused('i', 'idle', 'auto'), card({ session_id: null }, 'moved'), paused('m', 'moved', 'system'), card({ session_id: 'b' }, 'busy'), card({ session_id: 'e' }, 'ended'),
    card({ session_id: null }, 'elsewhere'),
  ], { sessions: [running('b', 'busy'), running('e', 'ended', { status: 'exited' }), running('o', 'elsewhere', { projectId: 'q' })], 'auto-spawn': { $by: { t: { $throws: 'No worktree' } } } }), [edit(OFF, ON), edit(ON, ON), edit(null, ON), edit(OFF, ON, TO_DO)]],
  [given([card({ session_id: null }), card({ session_id: null }, 'u')], { sessions: [], 'auto-spawn': after(10, null) }), [edit(OFF, ON), ['tick', 10], ['tick', 10]]],
  [given([card({ session_id: null })], { sessions: [] }, { windowGone: true }), [edit(OFF, ON)]],
  // One that waits or is paused already has the task.
  ...(['queued', 'suspended'] as const).map((status): [World, Call[]] => [given([card({ session_id: null })], { sessions: [running('x', 't', { status })] }), [edit(OFF, ON), TASKS]]),
  // One that waits, in a project that nobody knows.
  [given([card(), recordOf()], { sessions: [running('s', 't', { status: 'queued' })] }, { projects: [], open: { id: null, path: null } }), [edit(model('opus'), model('sonnet')), TASKS]],
  // It stops doing so.
  [given([card(), recordOf(), card({ session_id: 'e' }, 'ended'), card({ session_id: 'x' }, 'relinked'), recordOf({}, 'r', 'relinked')], { sessions: [running(), running('e', 'ended', { status: 'exited' }), running('r', 'relinked')] }), [edit(ON, OFF), TASKS, RECORDS]],
  [given([card(), recordOf(), card({ session_id: 's3' }, 'u'), recordOf({}, 's3', 'u'), card({ session_id: 's4' }, 'v')], { sessions: [running(), running('s3', 'u'), running('s4', 'v')], suspend: after(10, null) }), [
    edit(ON, OFF), ['sql', `UPDATE tasks SET swimlane_id = '${PLANNING}' WHERE id = 'u'`], ['sql', "DELETE FROM tasks WHERE id = 'v'"], ['tick', 10], TASKS,
  ]],
  [given([card(), recordOf()], { suspend: { $throws: 'It holds on' } }), [edit(ON, OFF), TASKS]],
  // The model and effort of a column.
  [given([card(), recordOf()]), [
    edit(model('sonnet'), model('opus')), edit(model('opus'), model('haiku')), TASKS, again, edit(model('opus'), model(null)), edit(effort('high'), effort('low')), again, edit(effort('low'), effort('high')), edit(model('opus'), model('opus')), edit(null, model('haiku')), edit(OFF, { ...OFF, name: 'New' }),
    // Another effort was set by hand, which only an edit of the effort takes back.
    now('usage', usage({ model: { effort: 'low' } })), edit({ ...model(null), ...effort('high') }, { ...model('opus'), ...effort('high') }), edit(effort('max'), effort('high')),
  ]],
  [given([card({ model_override: 'opus' }), recordOf(), card({ session_id: null }, 'free'), card({ session_id: 'nobody' }, 'lost'), card({ session_id: 'k', agent: 'keeps' }, 'kept'), recordOf({}, 'k', 'kept'), card({ session_id: 'n', agent: null }, 'plain'), card({ session_id: 'w' }, 'waits'), recordOf({ status: 'queued' }, 'w', 'waits'), card({ session_id: 'z' }, 'paused')], {
    sessions: [running(), running('k', 'kept'), running('n', 'plain'), running('w', 'waits', { status: 'queued' }), running('z', 'paused', { status: 'suspended' })], rebuild: true, suspend: after(10, null),
  }), [edit(model('opus'), model('haiku')), ['tick', 10], RECORDS]],
  // Another edit leaves a session alone that runs with another model.
  [given([card(), recordOf({ applied_model: 'haiku' })]), [edit({ ...model('opus'), permission_mode: 'default' }, { ...model('opus'), permission_mode: 'plan' }), TASKS]],
  // It moved, or has another session, before its turn came. Two edits are one restart after the other.
  ...[
    { resume: { session: 's' } }, {},
  ].map((answers): [World, Call[]] => [given([card(), recordOf()], answers), [['lock', 't', 10], edit(model('opus'), model('haiku')), edit(model('haiku'), model('sonnet')), ['tick', 10], TASKS]]),
  ...[
    `UPDATE tasks SET swimlane_id = '${PLANNING}'`, "UPDATE tasks SET session_id = 's9'", 'UPDATE tasks SET session_id = NULL', 'DELETE FROM sessions; DELETE FROM tasks', 'ALTER TABLE tasks RENAME TO lost',
  ].map((statement): [World, Call[]] => [given([card(), recordOf()]), [['lock', 't', 10], edit(model('opus'), model('haiku')), ['sql', statement], ['tick', 10]]]),
  ...['ALTER TABLE tasks RENAME TO lost', "UPDATE tasks SET session_id = 's9'"].map((statement): [World, Call[]] => [given([card(), recordOf()]), [['lock', 't', 10], edit(ON, OFF), ['sql', statement], ['tick', 10]]]),
  [given([card(), recordOf()], { resume: { $throws: 'No such agent' } }), [edit(model('opus'), model('haiku')), TASKS]],
  // The project has no folder, or there is none.
  [given([card(), recordOf()], {}, { projects: [] }), [edit(model('opus'), model('haiku'))]],
  [given([], {}, { sql: { p: [card(), recordOf()], broken: [] } }), [
    ['propagate', 'X', [], 'p'], ['propagate', 'X', [], null], ['propagate', 'X', [change('t', model('opus'), model('haiku'), { session_id: 's', agent: 'claude' })], null], ['propagate', 'X', [change('t', OFF, ON)], null], ['propagate', 'X', [change('t', model('opus'), null, { session_id: 's', agent: 'claude' })], 'p'],
    ['propagate', 'X', [change('t', model('opus'), model('haiku'), { session_id: 's', agent: 'claude' })], 'nowhere'], ['propagate', 'X', [change('t', model('opus'), model('haiku'), { session_id: 's', agent: 'claude' })], 'broken'],
  ]],
];

export const profile = (columns: object, name = 'Fast', id = 'fast') => ({ id, name, columns });
const inColumn = (values: object) => profile({ [EXECUTING]: values });
const PROFILES: Array<[World, Call[]]> = [
  [given([card({ profile_id: 'fast' }), recordOf(), card({ session_id: 'd' }, 'default'), recordOf({}, 'd', 'default'), card({ profile_id: 'gone', session_id: 'g' }, 'unnamed')], { sessions: [running(), running('d', 'default'), running('g', 'unnamed')], profiles: [inColumn({ modelOverride: 'haiku' })] }), [
    ['profiles', [inColumn({})], [inColumn({ modelOverride: 'haiku' })], 'p'], TASKS, ['profiles', [], [], null], ['profiles', [], [], ''], again, ['profiles', [inColumn({ autoSpawn: true })], [inColumn({ autoSpawn: false })], 'p'], TASKS,
  ]],
  [given([card({ profile_id: 'fast' }), recordOf({ applied_model: 'haiku' }), `UPDATE swimlanes SET model_override = 'opus' WHERE id = '${EXECUTING}'`]), [['profiles', [inColumn({ modelOverride: 'haiku' })], [], 'p'], TASKS]],
  [given([card({ profile_id: '' }), recordOf()], { profiles: [inColumn({ modelOverride: 'haiku' })] }), [['profiles', [], [inColumn({ modelOverride: 'haiku' })], 'p'], edit(model('opus'), model('sonnet')), TASKS]],
  // What the edit of a column is for each of its tasks.
  [given([card({ profile_id: 'fast' }), card({ profile_id: 'other' }, 'u'), card({}, 'v'), card({ swimlane_id: DONE }, 'far')], { profiles: [inColumn({ modelOverride: 'haiku', autoSpawn: false })] }), [
    ['changes', 'p', lane({ id: EXECUTING, model_override: 'opus' }), lane({ id: EXECUTING, model_override: 'sonnet', name: 'New' })], ['changes', 'p', null, lane({ id: EXECUTING })], ['changes', null, null, lane({ id: EXECUTING })], ['changes', '', null, lane({ id: EXECUTING })],
    now('profiles', { $throws: 'The board file cannot be read' }), ['changes', 'p', null, lane({ id: EXECUTING })], ['changes', 'nowhere', null, lane({ id: EXECUTING })],
  ]],
];

export const onLinux = (lists: Array<[World, Call[]]>) => ({ ...scenarios(app, lists), platform: 'linux' });

export default {
  'session-suspends': onLinux(SUSPENDS),
  'settings-restarts': onLinux(RESTARTS),
  'session-links': onLinux(LINKS),
  'setting-picks': onLinux(PICKS),
  'auto-spawn-plans': {
    call: (changes: propagation.StrategyChange[], held: string[], busy: string[]) => planAutoSpawnReconcile(changes, { heldPausedTaskIds: new Set(held), hasSessionForTask: (id) => busy.includes(id) }),
    inputs: PLANNED,
  },
  'column-edits': onLinux(EDITS),
  'profile-edits': onLinux(PROFILES),
};
