// The list of what a finished task left running, and its Stop.
import { trackEvent } from '../../../../../../src/main/analytics/analytics';
import { registerLeftoverProcessHandlers } from '../../../../../../src/main/ipc/handlers/leftover-processes';
import { leftoverProcessReports } from '../../../../../../src/main/ipc/helpers/leftover-process-reports';
import { retryDoneWorktreeRemoval } from '../../../../../../src/main/ipc/helpers/task-cleanup';
import type { LeftoverProcessEntry } from '../../../../../../src/main/pty/process-tag/tagged-reap';
import { contextOf, Fake, replace, type World } from '../../../task-lifecycle/fixtures/record/world';
import { scenarios, type Call, type Log } from '../../../../automations/fixtures/record/steps';
import { Messages } from './messages';

type Entry = LeftoverProcessEntry;

function app(world: World, log: Log) {
  const fake = new Fake(world, log);
  const late: Array<(outcome: string) => void> = [];
  const context = contextOf(fake, {
    stopReportedProcess: (pid: number, startKey: string, onLate: (outcome: string) => void) => {
      late.push(onLate);
      return fake.later('stop', pid, startKey);
    },
    checkReportedProcesses: (identities: object[]) => fake.later('check', identities),
  });
  // The app has one for its whole run, and each list of calls starts with a new one.
  Object.assign(leftoverProcessReports, { pending: new Map(), identities: new Map(), unreportedLeft: new Map(), reapsInFlight: 0, reportListener: null });
  const restore = replace({
    trackEvent: (name: string, properties: object) => { log(['track', name, properties]); },
    retryDoneWorktreeRemoval: (_context: unknown, projectPath: string | null, taskId: string, options: { caller: string }) => fake.later('retry', projectPath, taskId, options.caller),
  }, () => ({ trackEvent, retryDoneWorktreeRemoval }));
  const messages = new Messages(() => registerLeftoverProcessHandlers(context));
  return {
    end: restore,
    add: (entries: Entry[], stopping: boolean, projectPath: string | null) => leftoverProcessReports.add(() => {}, entries, new Map(), stopping, projectPath),
    stop: (processId: unknown) => messages.send({ id: 1 }, 'leftoverProcesses:stop', processId),
    check: (processIds: unknown) => messages.send({ id: 1 }, 'leftoverProcesses:check', processIds),
    'check-many': (count: number, last: string) => messages.send({ id: 1 }, 'leftoverProcesses:check', [...Array.from({ length: count }, (_, index) => `x${index}`), last]),
    'check-numbers': (count: number, last: string) => messages.send({ id: 1 }, 'leftoverProcesses:check', [...Array.from({ length: count }, (_, index) => index), last]),
    late: (index: number, outcome: string) => late[index](outcome),
  };
}

const id = (number: number) => `00000000-0000-4000-8000-${String(number).padStart(12, '0')}`;
const left = (pid: number, taskId: string, outcome: string): Entry => ({ taskId, pid, startKey: `at-${pid}`, label: 'node', outcome, reason: null, place: 'worktree' }) as unknown as Entry;
const LEFT: Call[] = [
  ['add', [left(1, 't', 'kept'), left(2, 't', 'failed'), left(3, 'u', 'stopped'), left(4, 'u', 'kept')], true, '/p'],
  ['add', [left(5, 't', 'kept')], false, null],
];
const LEFTOVERS: Array<[World, Call[]]> = [
  [{ answers: { stop: { $each: ['stopped', 'ended', 'failed'] } } }, [
    ...LEFT, ['tick', 400], ['stop', 'nobody'], ['stop', ''], ['stop', id(1)], ['stop', id(5)], ['stop', id(2)], ['late', 2, 'failed'], ['late', 0, 'stopped'],
  ]],
  [{ answers: { stop: { $after: 100, $value: 'stopped' }, retry: { $after: 50 } } }, [...LEFT, ['stop', id(3)], ['tick', 100], ['tick', 50]]],
  [{ answers: { check: { $each: [[false, true, null, false], [false, false, false, false, false], [], [true], [false]] } } }, [
    ...LEFT, ['check', []], ['check', ['nobody']], ['check', [id(1), id(2), 'nobody', id(1), id(3), id(4)]], ['check', [id(5), id(4), id(3), id(2), id(1)]], ['check', [id(1)]], ['check', [id(1)]],
    ['check-many', 499, id(1)], ['check-many', 500, id(1)],
  ]],
  // What is no list of ids. Only so many of a list are looked at, whatever they are.
  [{ answers: { check: [true] } }, [
    ...LEFT, ['stop', 5], ['stop', null], ['stop', [id(1)]], ['check', [5, null, id(1), [id(2)]]], ['check', 'text'], ['check', null], ['check', { length: 1 }], ['check-numbers', 499, id(1)], ['check-numbers', 500, id(1)],
  ]],
];

export default { leftovers: scenarios(app, LEFTOVERS) };
