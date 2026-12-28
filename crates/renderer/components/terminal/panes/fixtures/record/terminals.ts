// What the bottom panel, a terminal, the shell pane and the activity log are drawn with.
import { ACTIVITY_TAB, EventType, IdleReason } from '../../../../../../../src/shared/types';
import type { Session, SessionEvent } from '../../../../../../../src/shared/types';
import { PROJECT, project, reasons, session, task } from '../../../../board/fixtures/record/scenarios';
import type { Scenario } from './draw';
import { AGENTS, NOW, base, usage } from './scenarios';

const flags = [false, true];
const event = (type: string, more: Partial<SessionEvent> = {}, at = 0) => ({ ts: NOW - 60_000 + at, type, ...more }) as SessionEvent;

export const EVENTS: SessionEvent[] = [
  ...Object.values(EventType).flatMap((type) => [event(type), event(type, { tool: 'Bash', detail: 'npm test' }), event(type, { tool: '', detail: '' })]),
  event(EventType.Idle, { detail: IdleReason.Timeout }),
  event(EventType.ToolStart, { tool: 'mcp__a__b' }),
  event('mystery', { detail: 'later' }),
];

const TASKS = [
  task(),
  task({ id: 'task-2', display_id: 42, title: 'Label the *tabs* & keep them short, even when the title goes on' }),
  task({ id: 'task-3', display_id: 43, title: '???' }),
];
export const second = (more: Partial<Session> = {}) => session({ id: 'session-2', taskId: 'task-2', ...more });
export const third = (more: Partial<Session> = {}) => session({ id: 'session-3', taskId: 'task-3', ...more });
type Changes = Omit<Partial<Scenario>, 'props'>;

export const panel = (sessionFields: object = {}, props: object = {}, { board, session: _, ...more }: Changes = {}): Scenario => base({
  component: 'TerminalPanel', props, board: { tasks: TASKS, ...board },
  session: { sessions: [session(), second()], sessionUsage: { 'session-1': usage() }, sessionFirstOutput: { 'session-1': true }, ...sessionFields }, ...more,
});
const withActivity = (activity: string, reason?: object, more: object = {}) => panel({
  activeSessionId: 'session-1', sessionActivity: { 'session-1': activity }, ...(reason ? { sessionActivityReason: { 'session-1': reason } } : {}), ...more,
});

export const panels: Scenario[] = [
  panel(),
  panel({ sessions: [] }),
  panel({ sessions: [session({ status: 'exited' }), second({ status: 'suspended' })] }),
  panel({ sessions: [session({ status: 'queued' }), second({ status: 'running' })] }),
  panel({ sessions: [session({ projectId: 'project-2' })] }),
  panel({ sessions: [session({ transient: true })] }),
  ...['session-1', 'session-2', 'session-9', ACTIVITY_TAB, null].map((activeSessionId) => panel({ activeSessionId })),
  // Sessions that another window shows.
  panel({ activeSessionId: 'session-1', dialogSessionIds: ['session-1'] }),
  panel({ activeSessionId: 'session-2', dialogSessionIds: ['session-1'] }),
  panel({ activeSessionId: 'session-1', dialogSessionIds: ['session-1', 'session-2'] }),
  panel({ activeSessionId: ACTIVITY_TAB, dialogSessionIds: ['session-1', 'session-2'] }),
  panel({ activeSessionId: 'session-1', remoteDetailTaskIds: ['task-1'] }),
  panel({ activeSessionId: 'session-1', mobileTerminalStreamedSessionIds: ['session-1'] }),
  // The strip.
  ...flags.flatMap((collapsed) => flags.map((canToggle) => panel({ activeSessionId: 'session-1' }, { collapsed, canToggle }))),
  panel({ activeSessionId: 'session-1' }, { collapsed: true, showContent: false, canToggle: true }),
  panel({ activeSessionId: ACTIVITY_TAB }, { showContent: false }),
  // The labels.
  panel({ sessions: [session(), second(), third(), session({ id: 'session-4', taskId: 'a-task-nobody-knows' })] }),
  // What the marks say.
  ...['thinking', 'idle', 'permission'].map((activity) => withActivity(activity)),
  ...Object.values(reasons).map((reason) => withActivity(['idle', 'permission'].includes(reason.kind) ? reason.kind : 'thinking', reason)),
  withActivity('idle', reasons.idle, { sessions: [session({ resuming: true }), second()] }),
  withActivity('idle', reasons.idle, { sessionUsage: {} }),
  panel({ sessionUsage: {}, spawnProgress: { 'task-1': 'Creating worktree...' } }),
  panel({ sessions: [session({ isolatedSwimlaneId: 'lane-review' }), second({ isolatedSwimlaneId: null } as never)] }),
  panel({ activeSessionId: 'session-1' }, {}, { projects: { currentProject: project({ remote: { hostId: 'build', path: '/srv/sample' } } as never) } }),
  panel({ activeSessionId: 'session-2' }, {}, { projects: { currentProject: project({ default_agent: 'aider' }) } }),
];

export const tab = (sessionFields: object = {}, more: Changes & { props?: object } = {}): Scenario => {
  const { props, ...rest } = more;
  return base({
    component: 'TerminalTab', props: { sessionId: 'session-1', taskId: 'task-1', active: true, ...props },
    session: { sessions: [session()], sessionUsage: { 'session-1': usage() }, ...sessionFields }, ...rest,
  });
};
const ON_LANE = (swimlane_id: string) => ({ board: { tasks: [task({ session_id: 'session-1', swimlane_id })] } });

export const tabs: Scenario[] = [
  tab(), tab({ sessionFirstOutput: { 'session-1': true } }), tab({ sessionFirstOutput: { 'session-1': false } }),
  tab({ sessions: [] }), tab({}, { props: { active: false } }),
  ...['running', 'queued', 'suspended', 'exited'].map((status) => tab({ sessions: [session({ status } as never)] })),
  tab({ sessions: [session({ resuming: true })] }),
  tab({ pendingCommandLabel: { 'task-1': '/code-review' } }),
  tab({ pendingCommandLabel: { 'task-1': '' } }),
  tab({ pendingCommandLabel: { 'task-1': '/code-review' }, sessions: [session({ resuming: true })] }),
  tab({ spawnProgress: { 'task-1': 'Creating worktree...' } }),
  tab({}, ON_LANE('lane-review')), tab({ sessions: [session({ resuming: true })] }, ON_LANE('lane-code')), tab({}, ON_LANE('lane-gone')),
  tab({}, { board: { tasks: [task({ agent: 'aider' })] } }), tab({}, { board: { tasks: [] } }),
];

export const shell = (props: object = {}, sessions = [session({ transient: true, cwd: 'C:\\Users\\dev\\sample\\a "folder" & more' })]): Scenario => (
  base({ component: 'ShellPane', props: { sessionId: 'session-1', ...props }, session: { sessions }, config: { agentList: AGENTS } })
);
const params = { popOutParams: { taskId: 'task-1', projectId: PROJECT } };
export const shells: Scenario[] = [
  shell(), shell({}, []), shell(params),
  ...['split', 'expanded', undefined].flatMap((panelMode) => flags.flatMap((canExpand) => flags.map((canCollapse) => shell({ panelMode, canExpand, canCollapse })))),
  shell({ ...params, panelMode: 'split', canExpand: true }), shell({ ...params, panelMode: 'expanded', canCollapse: true }),
];

export const log = (sessionIds: string[], sessionEvents: object = {}, taskLabels: object = { 'session-1': 'fix-it', 'session-2': '' }, active = true): Scenario => (
  base({ component: 'ActivityLog', props: { active, sessionIds, taskLabels }, session: { sessions: [session(), second()], sessionEvents } })
);
export const logs: Scenario[] = [
  log(['session-1']), log(['session-1', 'session-2']), log(['session-1', 'a-session-with-no-label'], {}, {}),
  log(['session-1'], { 'session-1': EVENTS }), log(['session-1', 'session-2'], { 'session-1': EVENTS }, undefined, false),
  log(['session-1'], { 'session-2': EVENTS }), log(['session-1'], { 'session-1': [event(EventType.ToolEnd), event('mystery')] }),
];
