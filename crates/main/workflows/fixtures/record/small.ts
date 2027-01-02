// What the small modules answer: a task's workflow, its lock, its waits, its plan approval and who hears of a change.
import { EventEmitter } from 'node:events';
import type { SessionManager } from '../../../../../src/main/pty/session-manager';
import { announceBoardChange } from '../../../../../src/main/workflows/workflow-board-announce';
import { requestWorkflowCatchUp } from '../../../../../src/main/workflows/workflow-catch-up';
import { notifyWorkflowChanged, notifyWorkflowOfTask, onWorkflowChanged, setWorkflowChangedWindow } from '../../../../../src/main/workflows/workflow-changed';
import { announceWorkflowComplete } from '../../../../../src/main/workflows/workflow-complete';
import { isInWorkflow, isRunningWorkflowStepTask, isTaskHeldByWorkflowPause, isTaskWorkflowPaused, taskWorkflowState, workflowOfTask } from '../../../../../src/main/workflows/workflow-home';
import { safeLanes } from '../../../../../src/main/workflows/workflow-lanes';
import {
  checkWorkflowMove, checkWorkflowMoveForAgent, isReopenMove, isWorkflowTaskStopped, readTaskForWorkflowPrecheck, taskHoldRefusal, workflowTitleOf,
} from '../../../../../src/main/workflows/workflow-lock-check';
import { isNeverStarted } from '../../../../../src/main/workflows/workflow-never-started';
import { pausedWorkflowTasks } from '../../../../../src/main/workflows/workflow-paused-tasks';
import { readWorkflowPromptFacts } from '../../../../../src/main/workflows/workflow-prompt-facts';
import { requireStarted, requireWorkflow } from '../../../../../src/main/workflows/workflow-requests';
import { requireWorkflowRuntimeContext, workflowRuntimeContext } from '../../../../../src/main/workflows/workflow-runtime';
import { registerWorkflowSessionRefresh } from '../../../../../src/main/workflows/workflow-session-refresh';
import { setTaskPlanApproval } from '../../../../../src/main/workflows/workflow-task-plan-approval';
import { hiddenBoardsOf, linkEndState, readWorkflowTasks, workflowBoardProjectIds } from '../../../../../src/main/workflows/workflow-tasks';
import {
  PERSON_GATE_LINE, askedWaits, columnPurpose, readBoardWaits, resolveWaitNames, splitPlanStepWaits, waitsAt, waitsOnRoute,
} from '../../../../../src/main/workflows/workflow-wait';
import { wakeWorkflowEngine } from '../../../../../src/main/workflows/workflow-wake';
import type { WorkflowMoveOrigin } from '../../../../../src/shared/workflows/workflow-lock';
import type { BoardProfile, PlanApproval, Session } from '../../../../../src/shared/types';
import {
  B_DONE, B_EXECUTING, B_PLANNING, B_TO_DO, CODE_REVIEW, DONE, EXECUTING, MERGE, PLANNING, TESTING, TO_DO,
  automation, link, liveSession, row, scenarios, session, task, workflow, type App, type Call, type Methods, type World,
} from './app';

type Place = [projectId: string, taskId: string];
const refreshes = new WeakMap<App, EventEmitter>();
const listeners = new Map<string, () => void>();

export const methods: Methods = {
  // workflow-home.ts, workflow-never-started.ts, workflow-requests.ts, workflow-lanes.ts, workflow-runtime.ts
  home: (app, ...[projectId, taskId]: Place) => {
    const member = app.task(projectId, taskId);
    const lanes = app.columns(projectId);
    return [
      isInWorkflow(member, projectId), taskWorkflowState(member, projectId), isTaskWorkflowPaused(member, projectId),
      isTaskHeldByWorkflowPause(member, projectId), isRunningWorkflowStepTask(projectId, taskId), isNeverStarted(projectId, member, lanes),
    ];
  },
  workflowOfTask: (app, ...[projectId, taskId]: Place) => workflowOfTask(app.task(projectId, taskId), projectId),
  isRunningStepTask: (_app, ...[projectId, taskId]: Place) => isRunningWorkflowStepTask(projectId, taskId),
  requireWorkflow: (_app, projectId: string, workflowId: string) => requireWorkflow(projectId, workflowId).title,
  requireStarted: (_app, projectId: string, workflowId: string) => requireStarted(requireWorkflow(projectId, workflowId), 'linking tasks'),
  safeColumns: (_app, projectId: string) => safeLanes(projectId).map((lane) => lane.name),
  ready: () => { requireWorkflowRuntimeContext(); return workflowRuntimeContext() !== null; },
  // workflow-tasks.ts
  readTasks: (app, projectId: string, workflowId: string) => {
    const { tasks, unreadProjectIds, hiddenTasks } = readWorkflowTasks(app.context, projectId, workflowId);
    return [tasks.map((entry) => [entry.projectId, entry.task.id]), [...unreadProjectIds].sort(), hiddenTasks.map((entry) => [entry.projectId, entry.board, entry.task.id]), hiddenBoardsOf(hiddenTasks)];
  },
  boardProjectIds: (app, projectId: string, workflowId: string) => workflowBoardProjectIds(app.context, projectId, requireWorkflow(projectId, workflowId)),
  linkEndState: (app, projectId: string, taskId: string, present: string[], unread: string[]) => linkEndState(app.context, { projectId, taskId }, 'w', new Set(present), new Set(unread)),
  pausedTasks: (app, projectId: string, workflowId: string) => pausedWorkflowTasks(app.context, readWorkflowTasks(app.context, projectId, workflowId).tasks, safeLanes),
  // workflow-lock-check.ts
  checkMove: (app, ...[projectId, taskId, toSwimlaneId, origin, moverIsTaskAgent]: [...Place, string, WorkflowMoveOrigin, boolean]) =>
    checkWorkflowMove(app.context, { projectId, task: app.task(projectId, taskId), toSwimlaneId, origin, moverIsTaskAgent }),
  isReopenMove: (app, ...[projectId, taskId, toSwimlaneId, origin]: [...Place, string, WorkflowMoveOrigin]) => isReopenMove(projectId, app.task(projectId, taskId), toSwimlaneId, origin),
  checkMoveForAgent: (app, ...[projectId, taskId, toSwimlaneId, moverIsTaskAgent]: [...Place, string, boolean]) =>
    checkWorkflowMoveForAgent(projectId, app.task(projectId, taskId), toSwimlaneId, moverIsTaskAgent),
  titleAndHold: (app, ...[projectId, taskId]: Place) => [workflowTitleOf(app.task(projectId, taskId), projectId), taskHoldRefusal(app.task(projectId, taskId), projectId)],
  precheck: (_app, ...[projectId, taskId]: Place) => readTaskForWorkflowPrecheck(projectId, taskId)?.title,
  isStopped: (app, ...[projectId, taskId]: Place) => {
    const member = app.task(projectId, taskId);
    return isWorkflowTaskStopped(app.context, member, app.columns(projectId).find((lane) => lane.id === member.swimlane_id)!);
  },
  // workflow-prompt-facts.ts, workflow-task-plan-approval.ts
  promptFacts: (app, taskProjectId: string, taskId: string, projectId: string | null) => readWorkflowPromptFacts(app.task(taskProjectId, taskId), projectId),
  setPlanApproval: (app, projectId: string, workflowId: string, on: { projectId: string; taskId: string }, planApproval: PlanApproval | null) =>
    setTaskPlanApproval(app.context, projectId, workflowId, on, planApproval),
  // workflow-wait.ts
  purposes: (app, projectId: string) => app.columns(projectId).map(columnPurpose),
  boardWaits: (app, ...[projectId, taskId]: [string, string | null]) => readBoardWaits(projectId, projectId === 'gone' ? [] : app.columns(projectId), taskId ? app.task(projectId, taskId) : null),
  askedWaits: (app, ...[projectId, taskId, waitIds]: [...Place, string[]]) => askedWaits(projectId, app.columns(projectId), app.task(projectId, taskId), waitIds),
  waitsAt: (app, ...[projectId, taskId]: Place) => app.columns(projectId).filter((lane) => waitsAt(app.task(projectId, taskId), lane, [])).map((lane) => lane.name),
  waitNames: (app, ...[projectId, taskId, names]: [...Place, string[]]) => resolveWaitNames(app.columns(projectId), app.task(projectId, taskId), names, '#7', 'Task 7: '),
  splitWaits: (app, projectId: string, waitIds: string[], planStepIds: string[], planApproval: PlanApproval | null) => {
    const split = splitPlanStepWaits(app.columns(projectId), waitIds, new Set(planStepIds), planApproval, 'Task 7: ');
    return [split.waits, split.planApproval, split.namesPlanStep];
  },
  waitsOnRoute: (app, ...[projectId, taskId, waitIds]: [...Place, string[]]) => waitsOnRoute(app.columns(projectId), app.task(projectId, taskId), waitIds),
  personGateLine: () => PERSON_GATE_LINE,
  // workflow-board-announce.ts, workflow-complete.ts, workflow-changed.ts, workflow-catch-up.ts, workflow-wake.ts, workflow-session-refresh.ts
  announceBoard: (app, projectId: string) => announceBoardChange(app.context, projectId),
  announceComplete: (app, projectId: string, workflowId: string, count: number) => announceWorkflowComplete(app.context, projectId, workflowId, count),
  notify: (_app, projectId: string, workflowId: string) => notifyWorkflowChanged(projectId, workflowId),
  notifyTask: (app, taskProjectId: string, taskId: string, projectId: string | null) => notifyWorkflowOfTask(app.task(taskProjectId, taskId), projectId),
  window: (app, shown: boolean) => setWorkflowChangedWindow(shown ? () => app.context.mainWindow : null),
  listen: (app, name: string, fails: boolean) => {
    listeners.set(name, onWorkflowChanged(() => {
      app.log.push(['listener', name]);
      if (fails) throw new Error('This listener failed.');
    }));
  },
  unlisten: (_app, name: string) => listeners.get(name)?.(),
  catchUp: (app, sessionId: string) => requestWorkflowCatchUp(app.context, app.session(sessionId)),
  wake: (_app, workflowId: string | null) => wakeWorkflowEngine(workflowId ?? undefined),
  sessionEvent: (app, name: string, sessionId: string, changes: Partial<Session>) => {
    let events = refreshes.get(app);
    if (!events) {
      events = new EventEmitter();
      registerWorkflowSessionRefresh(events as unknown as SessionManager);
      refreshes.set(app, events);
    }
    events.emit(name, sessionId, { ...app.session(sessionId), ...changes });
  },
};

const member = { workflow_id: 'w' };
const elsewhere = { workflow_id: 'w', workflow_project_id: 'a' };
/** Everything the readers do with a database that is closed, gone, or without the table. */
const reads = (projectId: string, taskId: string): Call[] => [['home', projectId, taskId], ['titleAndHold', projectId, taskId], ['checkMove', projectId, taskId, DONE, 'agent', false]];

const HOME: Array<[World, Call[]]> = [
  [{
    rows: { a: [
      workflow('w'), workflow('p', { state: 'paused', reopened_tasks: '[{"taskId":"reopened","reopenedAt":"t"}]' }), workflow('d', { state: 'draft' }), workflow('f', { state: 'done' }), workflow('x', { state: 'later' }),
      task('none', { swimlane_id: EXECUTING }), task('running', { ...member, swimlane_id: EXECUTING }), task('todo', member), task('paused', { workflow_id: 'p', swimlane_id: EXECUTING }),
      task('reopened', { workflow_id: 'p', swimlane_id: EXECUTING }), task('drafted', { workflow_id: 'd' }), task('finished', { workflow_id: 'f', swimlane_id: DONE, archived_at: 't' }), task('later', { workflow_id: 'x' }),
      task('missing', { workflow_id: 'nothing' }), task('archived', { ...member, swimlane_id: EXECUTING, archived_at: 't' }), task('empty', { workflow_id: '' }),
      task('worked', member), session('s1', 'worked'), task('moved', member), row('task_moves', { id: 'm1', task_id: 'moved', from_swimlane_id: TO_DO, to_swimlane_id: EXECUTING, origin: 'renderer', at: 't' }),
      task('back', member), row('task_moves', { id: 'm2', task_id: 'back', from_swimlane_id: TO_DO, to_swimlane_id: TO_DO, origin: 'renderer', at: 't' }),
      task('tree', { ...member, worktree_path: '/tree' }), task('live', { ...member, session_id: 's9' }),
    ] },
  }, [
    ...['none', 'running', 'todo', 'paused', 'reopened', 'drafted', 'finished', 'later', 'missing', 'archived', 'empty', 'worked', 'moved', 'back', 'tree', 'live'].map((taskId): Call => ['home', 'a', taskId]),
    ['workflowOfTask', 'a', 'running'], ['workflowOfTask', 'a', 'none'], ['isRunningStepTask', 'a', 'nobody'], ['isRunningStepTask', 'gone', 'nobody'],
    ['requireWorkflow', 'a', 'w'], ['requireWorkflow', 'a', 'nothing'], ['requireWorkflow', 'gone', 'w'],
    ...['w', 'p', 'd', 'f', 'x'].map((workflowId): Call => ['requireStarted', 'a', workflowId]),
    ['safeColumns', 'a'], ['safeColumns', 'gone'], ['ready'],
  ]],
  // The workflow lives in another project.
  [{ projects: [{ id: 'a' }, { id: 'b' }], rows: { a: [workflow('w')], b: [task('far', { ...elsewhere, swimlane_id: B_EXECUTING }), task('lost', { workflow_id: 'w', workflow_project_id: 'gone', swimlane_id: B_EXECUTING })] } }, [
    ...reads('b', 'far'), ...reads('b', 'lost'), ['checkMove', 'b', 'far', B_DONE, 'renderer', false],
  ]],
  // Its database is closed, which is no error of SQLite, or has no workflows table, which is one.
  [{ projects: [{ id: 'a', at: 'closed' }, { id: 'b' }], rows: { b: [task('far', { ...elsewhere, swimlane_id: B_EXECUTING })] } }, [...reads('b', 'far'), ['safeColumns', 'a'], ['requireWorkflow', 'a', 'w'], ['isRunningStepTask', 'a', 'x'], ['checkMoveForAgent', 'b', 'far', B_DONE, false], ['promptFacts', 'b', 'far', 'b']]],
  [{ rows: { a: [task('here', { ...member, swimlane_id: EXECUTING }), task('todo', member), 'DROP TABLE workflows'] } }, [
    ...reads('a', 'here'), ['requireWorkflow', 'a', 'w'], ['checkMoveForAgent', 'a', 'here', DONE, false], ['promptFacts', 'a', 'here', 'a'],
    ['sql', 'a', 'DROP TABLE sessions'], ['home', 'a', 'todo'],
  ]],
  [{ notReady: true }, [['ready']]],
];

const TASKS: Array<[World, Call[]]> = [
  [{
    projects: [{ id: 'a' }, { id: 'b' }, { id: 'hid', hidden: true }, { id: 'bare', hidden: true }, { id: 'nofile', at: 'gone' }, { id: 'old' }],
    unlisted: ['old'],
    rows: {
      a: [workflow('w', { agent_read_project_ids: '["old","a"]', draft_json: JSON.stringify({ tasks: [{ key: 'k', title: 'K', project_id: 'planned' }, { key: 'l', title: 'L', project_id: null }], links: [] }) }), workflow('other'), task('here', member), task('otherwise', { workflow_id: 'other' }), task('foreign', { workflow_id: 'w', workflow_project_id: 'b' })],
      b: [task('far', { ...elsewhere, swimlane_id: B_TO_DO }), task('near', { workflow_id: 'w', swimlane_id: B_TO_DO }), task('left', { swimlane_id: B_TO_DO })],
      hid: [task('hidden', { ...elsewhere, swimlane_id: '00000000-0000-4000-8000-000000000015' }), task('hidden2', { ...elsewhere, swimlane_id: '00000000-0000-4000-8000-000000000015' })],
    },
  }, [
    ['readTasks', 'a', 'w'], ['readTasks', 'b', 'w'], ['readTasks', 'a', 'other'], ['readTasks', 'a', 'nothing'], ['boardProjectIds', 'a', 'w'],
    ['linkEndState', 'a', 'here', ['here'], ['a']], ['linkEndState', 'b', 'far', [], ['b']], ['linkEndState', 'b', 'far', [], []], ['linkEndState', 'b', 'left', [], []], ['linkEndState', 'b', 'nobody', [], []],
    ['linkEndState', 'a', 'otherwise', [], []], ['linkEndState', 'old', 'x', [], []], ['linkEndState', 'hid', 'hidden', [], []], ['linkEndState', 'nofile', 'x', [], []], ['linkEndState', 'never', 'x', [], []],
    ['sql', 'b', 'DROP TABLE tasks'], ['readTasks', 'a', 'w'], ['linkEndState', 'b', 'far', [], []],
  ]],
  [{ projects: [{ id: 'a' }, { id: 'b', at: 'closed' }], rows: { a: [workflow('w'), task('here', member)] } }, [['readTasks', 'a', 'w'], ['boardProjectIds', 'a', 'w'], ['linkEndState', 'b', 'far', [], []]]],
  [{
    rows: { a: [
      workflow('w'), ...['byUser', 'byAuto', 'bySystem', 'running', 'both', 'odd'].map((taskId) => task(taskId, { ...member, swimlane_id: EXECUTING })), task('inTodo', member), task('inDone', { ...member, swimlane_id: DONE }), task('nowhere', { ...member, swimlane_id: CODE_REVIEW }),
      session('s-user', 'byUser', { suspended_at: '2026-12-22T00:00:00.000Z' }), session('s-auto-row', 'byAuto', { agent_session_id: 's-auto', suspended_at: 'later' }),
    ] },
    sessions: [
      liveSession('s-user', 'byUser', { status: 'suspended', suspendedBy: 'user' }), liveSession('s-auto', 'byAuto', { status: 'suspended', suspendedBy: 'auto' }), liveSession('s-system', 'bySystem', { status: 'suspended', suspendedBy: 'system' }),
      liveSession('s-running', 'running'), liveSession('s-both', 'both', { status: 'suspended', suspendedBy: 'user' }), liveSession('s-both-live', 'both'), liveSession('s-odd', 'odd', { status: 'suspended', suspendedBy: null }),
      liveSession('s-todo', 'inTodo', { status: 'suspended', suspendedBy: 'user' }), liveSession('s-done', 'inDone', { status: 'suspended', suspendedBy: 'user' }), liveSession('s-nowhere', 'nowhere', { status: 'suspended', suspendedBy: 'user', transient: true }),
    ],
  }, [['pausedTasks', 'a', 'w'], ['pausedTasks', 'a', 'nothing']]],
  [{ rows: { a: [workflow('w'), task('byUser', { ...member, swimlane_id: EXECUTING })] }, sessions: [liveSession('s-user', 'byUser', { status: 'suspended', suspendedBy: 'user' })] }, [['pausedTasks', 'a', 'w']]],
];

const ORIGINS: WorkflowMoveOrigin[] = ['renderer', 'agent', 'mobile', 'auto-move', 'automation', 'workflow'];
const LOCK: Array<[World, Call[]]> = [
  ...(['running', 'paused', 'done', 'draft', 'later'].map((state): [World, Call[]] => [{
    rows: { a: [workflow('w', { state }), task('working', { ...member, swimlane_id: EXECUTING }), task('waiting', member), task('finished', { ...member, swimlane_id: DONE }), task('archived', { ...member, swimlane_id: EXECUTING, archived_at: 't' }), task('free', { swimlane_id: EXECUTING })] },
    starting: ['busy'],
  }, [
    ...ORIGINS.flatMap((origin) => [
      ...['working', 'waiting', 'finished', 'archived'].flatMap((taskId) => [TO_DO, CODE_REVIEW, DONE].map((to): Call => ['checkMove', 'a', taskId, to, origin, false])),
      ...['working', 'finished', 'archived', 'free'].flatMap((taskId) => [TO_DO, CODE_REVIEW, DONE, 'nowhere'].map((to): Call => ['isReopenMove', 'a', taskId, to, origin])),
    ]),
    ['checkMove', 'a', 'working', CODE_REVIEW, 'agent', true], ['checkMove', 'a', 'free', DONE, 'renderer', false], ['checkMove', 'a', 'working', 'nowhere', 'renderer', false],
    ...['working', 'waiting', 'finished', 'archived', 'free'].flatMap((taskId): Call[] => [['checkMoveForAgent', 'a', taskId, TO_DO, false], ['checkMoveForAgent', 'a', taskId, CODE_REVIEW, true], ['checkMoveForAgent', 'a', taskId, 'nowhere', false], ['titleAndHold', 'a', taskId]]),
    ['precheck', 'a', 'working'], ['precheck', 'a', 'nobody'],
  ]])),
  // The board cannot be read.
  [{ projects: [{ id: 'a', at: 'closed' }] }, [['precheck', 'a', 'x']]],
  [{ rows: { a: [workflow('w'), task('finished', { ...member, swimlane_id: DONE }), 'PRAGMA foreign_keys = OFF', 'DROP TABLE swimlanes'] } }, [['isReopenMove', 'a', 'finished', EXECUTING, 'renderer'], ['checkMoveForAgent', 'a', 'finished', TO_DO, false]]],
  // What keeps a person from moving a card whose agent is not finished.
  ...((): Array<[World, Call[]]> => {
    const tasks = ['idle', 'none', 'thinking', 'prompt', 'silent', 'queued', 'starting', 'turnEnd', 'followUp', 'message', 'submit', 'spawn', 'blocked'];
    return [[{
      rows: { a: [workflow('w'), ...tasks.map((taskId) => task(taskId, { ...member, swimlane_id: EXECUTING })), task('todo', member), task('done', { ...member, swimlane_id: DONE })] },
      sessions: ['idle', 'thinking', 'prompt', 'silent', 'turnEnd', 'followUp', 'message', 'submit', 'spawn', 'blocked'].map((taskId) => liveSession(`s-${taskId}`, taskId)).concat(liveSession('s-queued', 'queued', { status: 'queued' })),
      activity: { 's-idle': 'idle', 's-thinking': 'thinking', 's-prompt': 'permission', 's-queued': 'idle', 's-turnEnd': 'idle', 's-followUp': 'idle', 's-message': 'idle', 's-submit': 'idle', 's-spawn': 'idle', 's-blocked': 'idle' },
      blockedKeys: ['s-blocked'], starting: ['starting'], pending: { turnEnd: ['turnEnd'], followUp: ['followUp'], message: ['message'], submit: ['submit'], spawn: ['spawn'] },
    }, [...tasks, 'todo', 'done'].flatMap((taskId): Call[] => [['isStopped', 'a', taskId], ['checkMove', 'a', taskId, CODE_REVIEW, 'renderer', false]])]];
  })(),
];

const planProfile: BoardProfile = { id: 'planning', name: 'Planning', columns: { [EXECUTING]: { permissionMode: 'plan', sessionTarget: 'isolated' }, [PLANNING]: { permissionMode: 'default' } } };
const PROMPTS: Array<[World, Call[]]> = [
  [{
    projects: [{ id: 'a' }, { id: 'b' }],
    profiles: [planProfile],
    rows: {
      a: [
        `UPDATE swimlanes SET permission_mode = 'plan' WHERE id = '${PLANNING}'`, `UPDATE swimlanes SET session_target = 'isolated' WHERE id = '${CODE_REVIEW}'`, workflow('w'),
        task('planning', { ...member, swimlane_id: PLANNING, title: 'Plan it' }), task('skips', { ...member, swimlane_id: PLANNING, skipped_swimlane_ids: JSON.stringify([EXECUTING]), route_last_swimlane_id: TESTING }),
        task('profiled', { ...member, swimlane_id: EXECUTING, profile_id: 'planning' }), task('unknown', { ...member, swimlane_id: PLANNING, profile_id: 'missing' }), task('atodo', member),
        task('merged', { ...member, swimlane_id: DONE, archived_at: 't', branch_name: 'merged-1', pr_url: 'https://example.com/pull/1' }), task('nohome', { workflow_id: 'w', workflow_project_id: 'gone' }), task('free'), task('nowork', { workflow_id: 'nothing' }),
        link(['a', 'merged'], ['a', 'planning']), link(['b', 'far'], ['a', 'planning']), link(['gone', 'x'], ['a', 'planning']), link(['a', 'nobody'], ['a', 'planning']), link(['a', 'planning'], ['a', 'skips']), link(['a', 'planning'], ['b', 'far2']), link(['a', 'planning'], ['gone', 'y']),
      ],
      b: [task('far', { ...elsewhere, swimlane_id: B_PLANNING }), task('far2', { ...elsewhere, swimlane_id: B_EXECUTING }), 'PRAGMA foreign_keys = OFF', task('astray', { ...elsewhere, swimlane_id: 'deleted' }), task('astrayDone', { ...elsewhere, swimlane_id: 'deleted', archived_at: 't' }), 'PRAGMA foreign_keys = ON'],
    },
  }, [
    ...['planning', 'skips', 'profiled', 'unknown', 'atodo', 'merged', 'nohome', 'free', 'nowork'].map((taskId): Call => ['promptFacts', 'a', taskId, 'a']), ['promptFacts', 'a', 'planning', null], ['promptFacts', 'b', 'far', 'b'],
    ['sql', 'a', link(['b', 'astray'], ['a', 'atodo']), link(['b', 'astrayDone'], ['a', 'atodo'])], ['promptFacts', 'a', 'atodo', 'a'], ['promptFacts', 'b', 'astray', 'b'],
    ['sql', 'b', 'DROP TABLE tasks'], ['promptFacts', 'a', 'planning', 'a'],
  ]],
  [{ notReady: true, profiles: [planProfile], rows: { a: [workflow('w'), task('profiled', { ...member, swimlane_id: EXECUTING, profile_id: 'planning' })] } }, [['promptFacts', 'a', 'profiled', 'a']]],
];

const plan = (values: Partial<Record<'state' | 'plan_approval' | 'draft_json', string>> = {}): World => ({
  projects: [{ id: 'a' }, { id: 'b' }, { id: 'nofile', at: 'gone' }],
  rows: {
    a: [
      `UPDATE swimlanes SET permission_mode = 'plan', plan_approval = 'automatic', agent_override = 'planner' WHERE id = '${PLANNING}'`, workflow('w', values), workflow('other'),
      task('todo', member), task('planning', { ...member, swimlane_id: PLANNING }), task('past', { ...member, swimlane_id: EXECUTING }), task('done', { ...member, swimlane_id: DONE }), task('archived', { ...member, swimlane_id: EXECUTING, archived_at: 't' }),
      task('others', { workflow_id: 'other' }), task('noplan', { ...member, skipped_swimlane_ids: JSON.stringify([PLANNING]) }), task('own', { ...member, plan_approval: 'manual' }),
    ],
    b: [task('far', { ...elsewhere, swimlane_id: B_TO_DO })],
  },
});
const setEach = (taskIds: string[], values: Array<PlanApproval | null> = ['automatic', 'manual', null]): Call[] => taskIds.flatMap((taskId) => values.map((value): Call => ['setPlanApproval', 'a', 'w', { projectId: 'a', taskId }, value]));
const PLANS: Array<[World, Call[]]> = [
  [plan(), [
    ...setEach(['todo', 'planning', 'noplan', 'own']), ...setEach(['past', 'done', 'archived', 'others', 'nobody'], ['manual']), ['setPlanApproval', 'a', 'w', { projectId: 'b', taskId: 'far' }, 'manual'],
    ['setPlanApproval', 'a', 'w', { projectId: 'nofile', taskId: 'x' }, 'manual'], ['setPlanApproval', 'a', 'nothing', { projectId: 'a', taskId: 'todo' }, 'manual'], ['tick', 30],
  ]],
  // The workflow still holds the one approval 0.70 had for all its tasks.
  [plan({ plan_approval: 'manual' }), [...setEach(['todo'], [null]), ...setEach(['own', 'planning'], ['automatic', null])]],
  [plan({ plan_approval: 'automatic', state: 'paused' }), setEach(['own', 'todo'], [null])],
  [plan({ plan_approval: 'manual', state: 'done' }), setEach(['todo'], ['manual'])],
  [plan({ plan_approval: 'manual', state: 'draft', draft_json: '{"tasks":[{"key":"k","title":"K"}],"links":[]}' }), setEach(['todo'], ['manual'])],
  // One of its boards cannot be read, so the workflow keeps its approval and the task gets a value of its own.
  [plan({ plan_approval: 'manual' }), [['sql', 'b', 'DROP TABLE tasks'], ...setEach(['todo', 'planning'], [null, 'automatic'])]],
];

const words = (...finalLines: Array<[string, string]>) => finalLines.map(([columnId, target], index) =>
  automation(`${index}`, columnId, { position: index, final_line: `Line ${index}`, config_json: JSON.stringify({ targetColumn: target }) }));
const WAITS: Array<[World, Call[]]> = [
  [{
    rows: { a: [
      `UPDATE swimlanes SET description = '  Two\n\n lines \t here ' WHERE id = '${PLANNING}'`, `UPDATE swimlanes SET description = '   ' WHERE id = '${EXECUTING}'`,
      ...words([CODE_REVIEW, 'Executing'], [TESTING, 'Executing'], [TESTING, 'Next'], [MERGE, 'Nowhere']), automation('plain', PLANNING),
      task('whole', { wait_swimlane_ids: JSON.stringify([EXECUTING, TESTING]) }), task('part', { route_start_swimlane_id: EXECUTING, route_last_swimlane_id: TESTING, skipped_swimlane_ids: JSON.stringify([CODE_REVIEW]) }), task('toTests', { route_last_swimlane_id: TESTING }),
    ] },
  }, [
    ['personGateLine'], ['purposes', 'a'], ['boardWaits', 'a', null], ['boardWaits', 'a', 'whole'], ['boardWaits', 'a', 'part'], ['boardWaits', 'a', 'toTests'], ['boardWaits', 'gone', null],
    ['askedWaits', 'a', 'whole', []], ['askedWaits', 'a', 'whole', [CODE_REVIEW, EXECUTING, TESTING]], ['waitsAt', 'a', 'whole'], ['waitsAt', 'a', 'part'],
    ...[[], ['  '], [' executing ', 'EXECUTING', 'Testing'], ['Nope'], ['To Do'], ['Done'], ['Code Review'], ['Planning'], ['Merge']].flatMap((names): Call[] => [['waitNames', 'a', 'whole', names], ['waitNames', 'a', 'part', names]]),
    ['splitWaits', 'a', [EXECUTING], [PLANNING], 'automatic'], ['splitWaits', 'a', [PLANNING, EXECUTING], [PLANNING], null], ['splitWaits', 'a', [PLANNING], [PLANNING], 'manual'], ['splitWaits', 'a', [EXECUTING, PLANNING], [PLANNING], 'automatic'], ['splitWaits', 'a', ['deleted'], ['deleted'], 'automatic'],
    ['waitsOnRoute', 'a', 'whole', [PLANNING, TESTING, DONE]], ['waitsOnRoute', 'a', 'part', [PLANNING, CODE_REVIEW, TESTING, 'deleted']],
    ['sql', 'a', 'DROP TABLE column_automations'], ['boardWaits', 'a', null],
  ]],
];

const NOTICES: Array<[World, Call[]]> = [
  [{ rows: { a: [workflow('w'), task('mine', member), task('free')] } }, [
    ['announceBoard', 'a'], ['announceComplete', 'a', 'w', 3], ['announceComplete', 'a', 'nothing', 3], ['wake', null], ['wake', 'w'],
    ['notify', 'a', 'w'], ['notify', 'b', 'v'], ['tick', 29], ['notify', 'c', 'w'], ['tick', 1], ['tick', 100],
    ['notifyTask', 'a', 'mine', 'a'], ['notifyTask', 'a', 'mine', null], ['notifyTask', 'a', 'free', 'a'], ['tick', 30],
    ['listen', 'one', true], ['listen', 'two', false], ['notify', 'a', 'w'], ['tick', 30], ['unlisten', 'one'], ['notify', 'a', 'w'], ['window', false], ['tick', 30], ['notify', 'a', 'w'], ['tick', 30],
    ['unlisten', 'two'], ['notify', 'a', 'w'], ['window', true], ['tick', 30], ['notify', 'a', 'w'], ['tick', 30],
  ]],
  [{ boardListenerFails: true }, [['announceBoard', 'a']]],
  [{
    rows: { a: [workflow('w'), task('mine', member), task('free')] },
    sessions: [liveSession('idle', 'mine', { agentSessionId: 'agent-1', isolatedSwimlaneId: EXECUTING }), liveSession('plain', 'free'), liveSession('unknown', 'mine'), liveSession('busy', 'mine'), liveSession('hidden', 'mine', { transient: true }), liveSession('taskless', ''), liveSession('astray', 'mine', { projectId: 'gone' })],
    activity: { idle: 'idle', plain: 'idle', unknown: 'idle', busy: 'thinking', hidden: 'idle' }, workSerials: { idle: 4, plain: 0, busy: 2 },
  }, [
    ...['idle', 'plain', 'unknown', 'busy'].map((sessionId): Call => ['catchUp', sessionId]),
    ...([['idle', {}], ['idle', {}], ['idle', { status: 'suspended', suspendedBy: 'user' }], ['idle', { status: 'suspended', suspendedBy: 'auto' }], ['idle', { status: 'suspended', suspendedBy: 'auto' }], ['plain', {}], ['hidden', {}], ['taskless', {}], ['astray', {}]] as Array<[string, Partial<Session>]>)
      .flatMap(([sessionId, changes]): Call[] => [['sessionEvent', 'session-changed', sessionId, changes], ['tick', 30]]),
    ['sessionEvent', 'session-removed', 'idle', {}], ['tick', 30], ['sessionEvent', 'session-changed', 'idle', { status: 'suspended', suspendedBy: 'auto' }], ['tick', 30],
    ['sql', 'a', 'DROP TABLE tasks'], ['sessionEvent', 'session-removed', 'idle', {}],
  ]],
];

export default {
  'task-home': scenarios(methods, HOME),
  'workflow-tasks': scenarios(methods, TASKS),
  'move-lock': scenarios(methods, LOCK),
  'prompt-facts': scenarios(methods, PROMPTS),
  'task-plan-approval': scenarios(methods, PLANS),
  'column-waits': scenarios(methods, WAITS),
  'change-notices': scenarios(methods, NOTICES),
};
