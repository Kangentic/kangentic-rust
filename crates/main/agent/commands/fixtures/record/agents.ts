// The accounts, the activity, the handoffs and the ports of a task's agents.
import type { TaskAccountSwitchResult } from '../../../../../../src/main/accounts/account-task-switch';
import { B_TO_DO, NOW, type Step, type Values, type World, row, scenarios, session, task } from './world';

const REMOTE = { hostId: 'host-1-long-id', path: '/home/dev/a' };

const refused = (reason: string, more: Values = {}) => ({ ok: false, reason, runnable: ['dev@a.dev', 'ops@a.dev'], current: 'me@a.dev', ...more }) as unknown as TaskAccountSwitchResult;
const REASONS = ['unavailable', 'no-session', 'no-accounts', 'stays-on-account', 'unknown-account', 'not-signed-in', 'no-subscription', 'already-on-account'];
const account = (switched?: TaskAccountSwitchResult): Step => ['switch_account', { account: ' Dev@a.dev ' }, { account: switched, caller: { callerTaskId: 't1' } }];

const started = Date.parse(NOW);
const interval = (sessionId: string, disposition: string, values: Values = {}) => row('session_activity_intervals', {
  session_id: sessionId, task_id: 't1', disposition, state: disposition === 'active' ? 'thinking' : 'idle', previous_state: 'idle', enter_trigger: 'event:prompt', started_ms: started - 90_000, started_at: 's', recorded_at: 'r', ...values,
});
const ended = (duration: number) => ({ ended_ms: started - 90_000 + duration, ended_at: 'e', duration_ms: duration, exit_trigger: 'event:idle' });
const activity = (params: Values, changes?: World): Step => ['get_activity_intervals', params, changes];

const handoff = (handoffId: string, taskId: string, values: Values = {}) => row('handoffs', { id: handoffId, task_id: taskId, from_agent: 'claude', to_agent: 'codex', trigger: 'move', created_at: `2026-01-0${handoffId.length}`, ...values });
const HANDOFFS: World = { rows: { a: [
  task('t1', 1), task('t2', 2), task('t3', 3), task('t4', 4), session('s1', 't1'), session('s2', 't2', { cli_target: 'ssh:host-1' }), session('s3', 't3'),
  handoff('h', 't1', { from_session_id: 's1', session_history_path: '/old' }), handoff('hh', 't1', { from_session_id: 's1', to_session_id: 's3', session_history_path: '/a/.kangentic/sessions/x.jsonl' }),
  handoff('hhh', 't2', { from_session_id: 's2', session_history_path: '/a/.kangentic/remote/x.jsonl' }), handoff('hhhh', 't3', { session_history_path: '' }), handoff('hhhhh', 't4'), task('t5', 5),
] } };
const handoffSteps: Step[] = [...[{}, { taskId: '' }, { taskId: 'nope' }, { taskId: 't1' }, { taskId: '1' }, { taskId: '#2' }, { taskId: 't3' }, { taskId: 't4' }, { taskId: 't5' }].map((params): Step => ['get_handoff_context', params]), ['sql', 'DROP TABLE handoffs'], ['get_handoff_context', { taskId: 't1' }]];

const lease = (port: number, taskId = 't1') => ({ port, projectId: 'a', taskId });
const reserve = (params: Values, changes?: World): Step => ['reserve_dev_ports', params, changes];
const check = (params: Values, changes?: World): Step => ['check_dev_ports', params, changes];
const PORT_TASKS = { a: [task('t1', 1), task('t2', 2), task('t3', 3)], b: [task('other', 1, { swimlane_id: B_TO_DO })] };
const forwards = [{ port: 7300, state: 'forwarding' }, { port: 7302, state: 'blocked', detail: 'taken' }, { port: 7303, state: 'blocked' }, { port: 7304, state: 'waiting' }, { port: 9000, state: 'forwarding' }] as never;

export const agents = {
  accounts: scenarios([[{}, [
    ['switch_account', {}], ['switch_account', { account: ' ' }], ['switch_account', { account: 5 }], ['switch_account', { account: 'x' }], ['switch_account', { account: 'x' }, { caller: { callerTaskId: '' } }], account(), account({ ok: true, accountName: 'dev@a.dev', agent: 'claude' } as TaskAccountSwitchResult),
    ...REASONS.flatMap((reason) => [account(refused(reason)), account(refused(reason, { runnable: [], current: null }))]),
    account(refused('full', { freesAt: null })), account(refused('full', { freesAt: 1_800_000_000 })), account(refused('full', { freesAt: 1_800_000_000.5, runnable: [] })), account(refused('full', { freesAt: 0 })),
  ]]]),
  'activity-intervals': scenarios([[{ rows: { a: [
    task('t1', 1), task('t2', 2), task('t3', 3),
    interval('s1', 'active', ended(4000)), interval('s1', 'idle', ended(1500)), interval('s1', 'active', { ...ended(500), reason_kind: 'background-shell' }), interval('s1', 'idle', { state: 'permission', reason_kind: 'permission' }),
    interval('d1', 'active', { agent: 'design', task_id: 't1' }), interval('d2', 'idle', { agent: 'design', task_id: 't2', ...ended(7) }), interval('s9', 'active', { task_id: null }), interval('s9', 'odd', { task_id: null, ...ended(3) }),
  ] } }, [
    activity({}), activity({ taskId: '' }), activity({ taskId: 'nope' }), activity({ taskId: 't1' }), activity({ taskId: '#1', agent: 'design' }), activity({ taskId: 't2' }), activity({ taskId: 't2', agent: 'design' }), activity({ taskId: 't3' }), activity({ taskId: 't1', agent: 'other' }),
    activity({ sessionId: 's1' }), activity({ sessionId: 's9', taskId: 't1' }), activity({ sessionId: 'nope' }), activity({ sessionId: '', taskId: 't3' }), activity({ agent: 'design' }), activity({ agent: 'design' }, { caller: { callerTaskId: 't2' } }), activity({}), activity({ taskId: '', agent: 'design' }), activity({ sessionId: '', agent: 'design' }), activity({ sessionId: 5 }), activity({ sessionId: 0, taskId: 't3' }),
  ]]]),
  handoffs: scenarios([[HANDOFFS, handoffSteps], [{ ...HANDOFFS, remote: { ...REMOTE, hostId: 'host-1' } }, handoffSteps],
    // A handoff that names no session it came from.
    [{ rows: { a: [task('t1', 1), handoff('h', 't1', { session_history_path: '/a/.kangentic/sessions/x.jsonl' })] }, remote: { ...REMOTE, hostId: 'host-1' } }, [['get_handoff_context', { taskId: 't1' }]]]]),
  'dev-ports': scenarios([
    [{ rows: PORT_TASKS, ports: { leases: [lease(7301, 't2')], busy: [7300, 7302, 7301] } }, [
      reserve({}), reserve({ taskId: ' ' }), reserve({ taskId: 'nope' }), reserve({ taskId: 'other' }), reserve({ taskId: 't1' }), reserve({ taskId: ' #1 ', count: 3 }), reserve({ taskId: 't1', count: 2 }),
      ...[0, 11, 1.5, -1, '2', null, [1], { a: 1 }, 2.0].map((count) => reserve({ taskId: 't1', count })),
      reserve({}, { caller: { callerTaskId: 't3' } }), reserve({}, { caller: { callerTaskId: 'other' } }), reserve({ taskId: 't2', count: 3 }, { ports: { range: { rangeStart: 8000, rangeEnd: 8001 }, busy: [] } }), reserve({ taskId: 't3' }), check({ taskId: 't3' }),
      check({ taskId: 't2' }, { ports: { leases: [lease(7303, 't2'), lease(7301, 't2'), lease(7304), lease(7305)], busy: [7301, 7304, 7306] } }), check({ taskId: 't2', ports: [7307, 7306, 7305, 7304, 7303, 7303] }), check({ taskId: 't3', ports: [80, 65535, 1] }),
      ...[null, 'x', 5, { a: 1 }, [0], [65536], [1.5], ['80'], [80, null], [], Array.from({ length: 21 }, (_, index) => index + 1), Array.from({ length: 20 }, (_, index) => index + 1)].map((ports) => check({ taskId: 't3', ports })), check({ taskId: 'nope', ports: 5 }),
    ]],
    [{ rows: PORT_TASKS, remote: REMOTE, ports: { leases: [lease(7300), lease(7301, 't2')], busy: [7305] }, host: null }, [
      reserve({ taskId: 't1', count: 2 }), check({ taskId: 't1', ports: [7301] }), reserve({ taskId: 't1', count: 2 }, { host: { listening: 'The link is down.' } }), check({ taskId: 't1' }),
      reserve({ taskId: 't1', count: 4 }, { host: { listening: [7300, 7303, 7301], forwards } }), reserve({ taskId: 't1', count: 1 }), check({ taskId: 't1', ports: [7301, 7303, 7305, 7310] }), check({ taskId: 't3', ports: [7302] }),
      check({ taskId: 't2', ports: [7300] }, { host: { listening: [], forwards: 'No answer.' } }), reserve({ taskId: 't3', count: 2 }, { ports: { range: { rangeStart: 8000, rangeEnd: 8000 }, leases: [] } }), reserve({ taskId: 't2' }),
    ]],
  ]),
};
