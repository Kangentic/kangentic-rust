import { PtyHostExitedError, PtyHostTimeoutError } from '../../../../../../src/main/pty/host/pty-host-request-errors';
import {
  TaskReapReportHold, holdOutcomeAfterReap, hostFailureCodeOf, reportOrHoldTaskReapFailure, reportTaskReapFailure, resetTaskReapFailureReports, settleTaskReapFailure,
  type HeldTaskReapReport, type LaterReapOutcome, type TaskReapFailureToSettle,
} from '../../../../../../src/main/pty/task-reap-failure-report';
import { aroundSteps, randomOf, rest, scene } from './app';

type Step = [string, ...unknown[]];

/** Failures of clean-ups. A hold is made the first time it is named. */
const reapStory = (steps: Step[]) => scene(async ({ time, log }) => {
  resetTaskReapFailureReports();
  const holds: Record<string, TaskReapReportHold> = {};
  const holdOf = (name: string | null) => (name === null ? null : (holds[name] ??= new TaskReapReportHold()));
  const steppers: Record<string, (...values: never[]) => unknown> = {
    ...aroundSteps as never,
    report: (report: HeldTaskReapReport, laterFailed: boolean) => { reportTaskReapFailure({ ...report, ...(laterFailed ? { laterReap: 'failed' as const } : {}) }); },
    held: (report: HeldTaskReapReport, hold: string | null) => { reportOrHoldTaskReapFailure(report, holdOf(hold)); },
    fails: (report: HeldTaskReapReport, hold: string | null, mayRetry: boolean) => {
      const failure: TaskReapFailureToSettle = { ...report, hold: holdOf(hold), mayRetry, hostGapMark: { tail: {}, seen: 0 } as never };
      void settleTaskReapFailure(failure).then((settlement) => log('settled', settlement));
    },
    ends: (hold: string, outcome: LaterReapOutcome) => { holdOf(hold)!.settle(outcome); },
    wait: (milliseconds: number) => time.advanceAsync(milliseconds),
  };
  for (const [name, ...values] of steps) {
    const answer = steppers[name](...values as never[]);
    if (name === 'wait') await answer;
    await rest();
  }
  await time.advanceAsync(10_000);
  await rest();
});

const codes = ['reader_load', 'empty_scan', 'process_list', 'window_list', 'connection_list', 'reap_error', 'host_timeout', 'host_exited', 'host_error', 'wsl_error'] as const;
const callers = ['done_move', 'task_cleanup', 'mcp_delete', 'project_delete', 'startup_sweep', 'command_terminal', 'lost_command_terminal', 'leftover_list'] as const;
const outcomes = ['failed', 'done', 'skipped', 'none_due'] as const;
const loadErrors = ['Cannot find module C:\\Users\\dev\\app\\koffi.node', 'dlopen(/Users/dev/app/koffi.node): not found, write to dev@example.com', `long ${'x'.repeat(300)}`, ''];

const randomStory = (seed: number): Step[] => {
  const { chance, pick, between } = randomOf(seed);
  const report = (): HeldTaskReapReport => ({
    stage: chance(0.7) ? 'reap' : 'stop', code: pick(codes), caller: pick(callers), ...(chance(0.4) ? { loadError: pick(loadErrors) } : {}), ...(chance(0.6) ? { pass: pick(['first', 'first', 'second', 'last'] as const) } : {}),
    ...(chance(0.6) ? { cause: pick(['timeout', 'timeout', 'spawn_error', 'exit_code', 'signal'] as const) } : {}), ...(chance(0.3) ? { retried: chance(0.7) } : {}),
  });
  const hold = () => (chance(0.6) ? pick(['one', 'two']) : null);
  return Array.from({ length: between(4, 16) }, (): Step => {
    const kind = pick(['report', 'held', 'held', 'fails', 'fails', 'fails', 'ends', 'gap', 'wait']);
    if (kind === 'report') return [kind, { ...report(), ...(chance(0.4) ? { hostGap: pick(['yes', 'no', 'unknown'] as const) } : {}) }, chance(0.3)];
    if (kind === 'held') return [kind, report(), hold()];
    if (kind === 'fails') return [kind, report(), hold(), chance(0.5)];
    if (kind === 'ends') return [kind, pick(['one', 'two']), pick(outcomes)];
    if (kind === 'gap') return [kind, pick(['yes', 'no', 'unknown', null])];
    return ['wait', between(1, 2_500)];
  }).flatMap((step): Step[] => (chance(0.03) ? [step, ['quit']] : [step]));
};

export const recordings = {
  'task-reap-stories': { call: reapStory, platform: 'win32' as const, inputs: Array.from({ length: 120 }, (_, index) => [randomStory(5_000 + index)] as [Step[]]) },
  'task-reap-words': {
    call: () => [
      (['first', 'later'] as const).flatMap((attempt) => [true, false].map((finished) => holdOutcomeAfterReap(attempt, finished))),
      [new PtyHostTimeoutError('reap'), new PtyHostExitedError(), new Error('no')].map(hostFailureCodeOf),
    ],
    inputs: [[]],
  },
};
