import * as order from '../../../../../src/shared/sessions/column-run-order';
import type { RunGroup, RunOrderAnchor } from '../../../../../src/shared/sessions/column-run-order';
import { isContextOccupancyKnown, isContextWindowKnown } from '../../../../../src/shared/sessions/context-occupancy';
import { queuePlaceOf, queuePlacesByTaskId, queuePlacesOf } from '../../../../../src/shared/sessions/queue-place';
import { isLiveSessionStatus, preferSessionForTask } from '../../../../../src/shared/sessions/session-liveness';
import * as owners from '../../../../../src/shared/sessions/session-owner';
import * as resume from '../../../../../src/shared/sessions/session-resume-eligibility';
import type { SessionLifecyclePhase } from '../../../../../src/shared/sessions/session-resume-eligibility';
import { snapSpawnStrategyToTarget } from '../../../../../src/shared/sessions/session-track';
import { englishText } from '../../../../../src/shared/i18n/english';
import type { ActivityState, QueueSnapshot, QueueTask, Session, SessionSpawnStrategy, SessionStatus, SessionTarget, ShellPaneOwner, SwimlaneRole, Task } from '../../../../../src/shared/types';
import { constant, each, pairs } from './helpers';
import { task } from './task';

const STATUSES: SessionStatus[] = ['running', 'queued', 'exited', 'suspended'];
const ACTIVITIES: (ActivityState | null)[] = ['idle', 'permission', 'thinking', null];
const ROLES: (SwimlaneRole | null)[] = ['todo', 'done', null];
const PHASES: SessionLifecyclePhase[] = ['active', 'paused', 'ended'];

const session = (changes: Partial<Session>): Session => ({
  id: 'x', taskId: 't1', projectId: 'p1', pid: null, status: 'running', shell: 'bash', cwd: '/mock', startedAt: '2026-08-01T00:00:00.000Z', exitCode: null, resuming: false, agentSessionId: null, ...changes,
});
const slot = (name: string): ShellPaneOwner => ({ kind: 'command-terminal', slot: name });
const ofTask = (taskId: string): ShellPaneOwner => ({ kind: 'task', taskId });

const sessions: Session[] = [
  session({ id: 'agent' }),
  session({ id: 'null-owners', transient: false, workflowId: null, shellFor: null, designAgentFor: null, commandTerminalSlot: null }),
  session({ id: 'empty-owners', transient: true, workflowId: '', designAgentFor: '', commandTerminalSlot: 'slot-9' }),
  session({ id: 'ended-shell', transient: true, shellFor: ofTask('t1'), status: 'exited' }),
  session({ id: 'shell', transient: true, shellFor: ofTask('t1'), status: 'queued' }),
  session({ id: 'slot-shell', transient: true, shellFor: slot('slot-1'), commandTerminalSlot: 'slot-1' }),
  session({ id: 'workflow', transient: true, workflowId: 'w1', commandTerminalSlot: 'slot-1' }),
  session({ id: 'design', transient: true, designAgentFor: 't1' }),
  session({ id: 'ended-terminal', transient: true, commandTerminalSlot: 'slot-1', status: 'exited' }),
  session({ id: 'terminal', transient: true, commandTerminalSlot: 'slot-1' }),
  session({ id: 'other-project', transient: true, commandTerminalSlot: 'slot-2', projectId: 'p2' }),
];

const paused = (id: string, taskId: string, changes: Partial<Session> = {}) => session({ id, taskId, status: 'suspended', ...changes });
const sessionLists: Session[][] = [
  [],
  [paused('a', 't1')],
  [paused('a', 't1'), session({ id: 'b', taskId: 't1' })],
  [session({ id: 'b', taskId: 't1', status: 'queued' }), paused('a', 't1')],
  [paused('a', 't1'), paused('b', 't2'), paused('c', 't1'), session({ id: 'd', taskId: 't3' })],
  [paused('a', 't1', { transient: true }), paused('b', ''), session({ id: 'c', taskId: 't2', status: 'exited' })],
  [paused('z', 't2'), paused('a', 't1'), session({ id: 'c', taskId: 't2', transient: true })],
  [paused('a', 't1', { transient: false })],
];

const queued = (taskId: string, sessionId: string | null = `s-${taskId}`): QueueTask => ({ sessionId, taskId, projectId: 'p1', projectName: 'Sample', title: `Task ${taskId}`, displayId: 7 });
const line = (maxAgents: number, holders: string[], waiting: (string | QueueTask)[], swimlaneId = 'merge') => ({
  projectId: 'p1', swimlaneId, columnName: 'Merge', maxAgents, holders: holders.map((id) => queued(id)), waiting: waiting.map((entry) => (typeof entry === 'string' ? queued(entry) : entry)),
});
const snapshot = (columns: QueueSnapshot['columns'], global: (string | QueueTask)[]): QueueSnapshot => ({ columns, global: global.map((entry) => (typeof entry === 'string' ? queued(entry) : entry)) });
const snapshots: QueueSnapshot[] = [
  snapshot([], []),
  snapshot([], ['a', 'b', 'c']),
  snapshot([line(1, ['running'], ['a', 'b'])], ['b', 'a', 'free']),
  snapshot([line(1, [], ['a', 'b'])], ['free', 'a', 'b']),
  snapshot([line(2, ['running'], ['a', 'b'])], ['a', 'b']),
  snapshot([line(1, ['one', 'two'], ['a'])], ['a']),
  snapshot([line(1, ['one'], [queued('none', null), 'a'])], [queued('other', null), 'free', 'a']),
  snapshot([line(1, [], [queued('none', null)])], [queued('other', null), 'free']),
  snapshot([line(1, ['one'], ['a']), line(1, ['two'], ['a', 'b'], 'testing')], ['a', 'b']),
  snapshot([], [queued('a', null), queued('a', 'first'), queued('a', 'second'), queued('b', ''), queued('c', 'first')]),
];

const GROUPS: Record<string, RunGroup> = { h1: 'holding', h2: 'holding', l1: 'inLine', l2: 'inLine' };
const groupOf = (id: string): RunGroup => GROUPS[id] ?? 'parked';
const cards = (...ids: string[]) => ids.map((id, position) => ({ id, position }));
const boards = [cards(), cards('h1', 'h2', 'l1', 'l2', 'p1', 'p2'), cards('p1', 'p2'), cards('l1', 'p1'), cards('h1', 'p1')];
const mixed = [cards('p1', 'l2', 'h2', 'p2', 'l1', 'h1'), [{ id: 'p1', position: 2 }, { id: 'p2', position: 2 }, { id: 'p3', position: -1 }, { id: 'h1', position: 9.5 }], []];
const anchors: RunOrderAnchor[] = [{ kind: 'end' }, ...['a', 'b', 'c', 'gone'].flatMap((taskId): RunOrderAnchor[] => [{ kind: 'before', taskId }, { kind: 'after', taskId }])];

export default {
  'sorts-by-run-order': { call: (limit: number | null) => order.sortsByRunOrder({ max_agents: limit }), inputs: each([null, 0, 0.5, 1, 3, -1]) },
  'sort-by-run-order': { call: (list: { id: string; position: number }[]) => order.sortByRunOrder(list, groupOf).map((card) => card.id), inputs: each(mixed) },
  'run-drop-at': {
    call: (others: { id: string; position: number }[], slot: number, movedGroup: RunGroup) => order.runDropAt(others, groupOf, slot, movedGroup),
    inputs: boards.flatMap((board) => [0, 1, 2, 3, 4, 5, 6, 9].flatMap((at) => (['holding', 'inLine', 'parked'] as const).map((group): [typeof board, number, RunGroup] => [board, at, group]))),
  },
  'anchor-to-raw-position': { call: (anchor: RunOrderAnchor, movedFrom: number | null) => order.anchorToRawPosition([{ id: 'a', position: 0 }, { id: 'b', position: 2 }, { id: 'c', position: 5 }], anchor, movedFrom) ?? null, inputs: pairs(anchors, [null, 0, 1, 2, 9]) },
  'ids-with-task-at-anchor': { call: (anchor: RunOrderAnchor, taskId: string) => order.idsWithTaskAtAnchor(['a', 'b', 'c'], taskId, anchor), inputs: pairs(anchors, ['a', 'b', 'new']) },
  'context-occupancy': {
    call: (size: number, tokens: number, percentage: number) => [isContextWindowKnown(size), isContextOccupancyKnown(size, tokens, percentage)],
    inputs: [0, -1, 200_000].flatMap((size) => [0, 5, -5].flatMap((tokens) => [0, 12.5, -1].map((percentage): [number, number, number] => [size, tokens, percentage]))),
  },
  'queue-places': {
    call: (snap: QueueSnapshot) => ({ places: [...queuePlacesOf(snap)], byTask: [...queuePlacesByTaskId(snap)].map(([id, { queued: entry, place }]) => [id, entry, place]), first: queuePlaceOf(snap, 's-a'), none: queuePlaceOf(snap, 'x') }),
    inputs: each(snapshots),
  },
  'live-session-statuses': { call: isLiveSessionStatus, inputs: each(STATUSES) },
  'prefer-session-for-task': {
    call: (first: Session, second: Session) => preferSessionForTask(first, second).id,
    inputs: pairs(STATUSES, STATUSES).flatMap(([left, right]) => ['', '2026-07-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z', '2026-09-01T00:00:00.000Z'].map((startedAt): [Session, Session] => [session({ id: 'first', status: left }), session({ id: 'second', status: right, startedAt })])),
  },
  'session-owners': {
    call: (row: Session) => [owners.isDesignAgentSession(row), owners.isWorkflowAgentSession(row), owners.isShellPaneSession(row), owners.takesNoAgentSlot(row), owners.isCommandTerminalSession(row)],
    inputs: each(sessions),
  },
  'session-turns': {
    call: (row: Session, activity: ActivityState | null) => [owners.isWorkingDesignAgent(row, activity ?? undefined), owners.waitsAfterItsTurn(row, activity ?? undefined)],
    inputs: pairs([...STATUSES.map((status) => session({ status, designAgentFor: 't1' })), session({})], ACTIVITIES),
  },
  'find-live-sessions': {
    call: (projectId: string, owner: ShellPaneOwner, list: Session[]) => [owners.findLiveShellPaneSession(list, projectId, owner)?.id ?? null, owners.findLiveCommandTerminalSession(list, projectId, owner.kind === 'task' ? owner.taskId : owner.slot)?.id ?? null],
    inputs: pairs(['p1', 'p2', 'p3'], [ofTask('t1'), ofTask('t2'), ofTask('slot-1'), slot('slot-1'), slot('slot-2'), slot('slot-9'), slot('t1')]).map(([projectId, owner]): [string, ShellPaneOwner, Session[]] => [projectId, owner, sessions]),
  },
  'resume-block-reasons': constant((['todo', 'done', 'archived'] as const).map((reason) => [reason, resume.resumeBlockMessage(reason), englishText(resume.resumeBlockToastBody(reason)), resume.resumeBlockReasonOfMessage(resume.resumeBlockMessage(reason))])),
  'resume-hidden-roles': constant([...resume.RESUME_HIDDEN_ROLES]),
  'session-toggles': {
    call: (laneRole: SwimlaneRole | null, row: Task) => ({
      reason: resume.resumeBlockReasonForTask({ task: row, laneRole }),
      offers: PHASES.map((phase) => {
        const offer = resume.sessionToggleOffer({ phase, laneRole, task: row });
        return [offer, resume.isSessionToggleLive(offer)];
      }),
      resume: [true, false].map((hasPausedSession) => resume.isResumeOffered({ hasPausedSession, task: row, laneRole })),
      pause: [true, false].map((hasLiveSession) => resume.isPauseOffered({ hasLiveSession, laneRole })),
    }),
    inputs: pairs(ROLES, [task({}), task({ archived_at: '' }), task({ archived_at: '2026-08-02T00:00:00.000Z' })]),
  },
  'task-session-states': {
    call: (list: Session[]) => {
      const states = resume.taskSessionStatesOf(list);
      return { live: [...states.liveTaskIds], paused: [...states.pausedSessionIdByTaskId], taskIds: [...resume.pausedTaskIdsOf(list)], isPaused: ['t1', 't2', 't3'].map((id) => resume.isTaskPaused(list, id)) };
    },
    inputs: each(sessionLists),
  },
  'snap-spawn-strategy': {
    call: snapSpawnStrategyToTarget,
    inputs: pairs(pairs(['main', 'isolated'] as SessionTarget[], ['main', 'isolated'] as SessionTarget[]), ['create_or_resume', 'always_spawn_new'] as SessionSpawnStrategy[]).map(([[previous, next], current]): [SessionTarget, SessionTarget, SessionSpawnStrategy] => [previous, next, current]),
  },
};
