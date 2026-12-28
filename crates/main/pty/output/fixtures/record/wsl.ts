import * as wsl from '../../../../../../src/main/pty/process-tag/wsl-reap';
import type { WslReapTask } from '../../../../../../src/main/pty/process-tag/wsl-reap';
import { OTHER_TASK, STRANGER, TASK } from './processes';

const task = (taskId: string, ...directories: string[]): WslReapTask => ({ taskId, directories });
const taskNumber = (index: number) => `7a1f2c3d-4b5e-4f60-8a71-${String(index).padStart(12, '0')}`;
/** Enough tasks to fill several command lines. */
const many = Array.from({ length: 60 }, (_, index) => task(taskNumber(index), `/home/dev/${'long-'.repeat(120)}${index}`, 'C:\\repo', `/home/dev/caf\u00e9-\u{1f600}-${index}`));

type Run = {
  distro: string | null;
  tasks: WslReapTask[];
  /** What each run of the program prints, or how it fails, and how long it takes. The last one comes again. */
  answers: Array<{ output?: string; failed?: string; took?: number }>;
  /** Tasks started again once this many runs are over. */
  startedAgain?: Record<string, number>;
};

async function reapInWsl({ distro, tasks, answers, startedAgain = {} }: Run): Promise<unknown> {
  const calls: unknown[] = [];
  const failures: string[] = [];
  let now = 1_000;
  const realNow = Date.now;
  Date.now = () => now;
  try {
    const killed = await wsl.reapTaggedProcessesInWsl(
      { distro },
      tasks,
      async (file, args, options) => {
        const answer = answers[Math.min(calls.length, answers.length - 1)];
        const script = wsl.buildWslReapInvocation([task(TASK, '/x')])?.script;
        calls.push({ file, args: args.map((argument) => (argument === script ? '<the script>' : argument.length > 200 ? argument.length : argument)), ...options });
        now += answer.took ?? 0;
        if (answer.failed !== undefined) throw new Error(answer.failed);
        return answer.output ?? '';
      },
      (error) => { failures.push((error as Error).message); },
      (taskId) => startedAgain[taskId] === undefined || calls.length < startedAgain[taskId],
    );
    return { killed, failures, calls };
  } finally {
    Date.now = realNow;
  }
}

const RUNNING = 'Ubuntu\r\nDebian\r\n';
const LISTED = '  NAME      STATE           VERSION\r\n* Ubuntu    Running         2\r\n  Debian    Stopped         2\r\n';
const wide = (text: string) => [...text].map((character) => `${character}\0`).join('');
const one = [task(TASK, '/home/dev/project')];

const runs: Run[] = [
  { distro: 'Ubuntu', tasks: one, answers: [{ output: RUNNING }, { output: '12 13 14\n' }] },
  { distro: 'ubuntu', tasks: one, answers: [{ output: wide(RUNNING) }, { output: '12  13\r\n12 x7 7x 4194304 \u00a044' }] },
  { distro: null, tasks: one, answers: [{ output: RUNNING }, { output: LISTED }, { output: '' }] },
  { distro: null, tasks: one, answers: [{ output: RUNNING }, { output: wide(LISTED) }, { output: '5' }] },
  { distro: null, tasks: one, answers: [{ output: RUNNING }, { output: 'nothing marked' }] },
  { distro: null, tasks: one, answers: [{ output: 'Debian' }, { output: LISTED }] },
  { distro: '', tasks: one, answers: [{ output: RUNNING }] },
  { distro: 'Alpine', tasks: one, answers: [{ output: RUNNING }] },
  { distro: 'Ubuntu', tasks: one, answers: [{ output: '\r\n' }] },
  { distro: 'Ubuntu', tasks: one, answers: [{ failed: 'no such program' }] },
  { distro: null, tasks: one, answers: [{ output: RUNNING }, { failed: 'timed out' }] },
  { distro: 'Ubuntu', tasks: one, answers: [{ output: RUNNING }, { failed: 'grep has no -z' }] },
  { distro: 'Ubuntu', tasks: [task('not-a-task', '/x'), task(TASK)], answers: [{ output: RUNNING }] },
  { distro: 'Ubuntu', tasks: [], answers: [{ output: RUNNING }] },
  { distro: 'Ubuntu', tasks: [...one, task(OTHER_TASK, '/home/dev/other')], answers: [{ output: RUNNING }, { output: '8' }], startedAgain: { [TASK]: 1 } },
  { distro: 'Ubuntu', tasks: one, answers: [{ output: RUNNING }], startedAgain: { [TASK]: 1 } },
  { distro: 'Ubuntu', tasks: many, answers: [{ output: RUNNING, took: 4_900 }, { output: '1', took: 100 }, { output: '2 1', took: 3_000 }] },
  { distro: 'Ubuntu', tasks: many, answers: [{ output: RUNNING }, { output: '1', took: 9_999 }, { output: '2', took: 1 }, { output: '3' }] },
  { distro: 'Ubuntu', tasks: many, answers: [{ output: RUNNING }, { output: '1', took: 100 }, { failed: 'timed out', took: 9_900 }] },
  { distro: 'Ubuntu', tasks: many, answers: [{ output: RUNNING }, { output: '1', took: 20_000 }], startedAgain: Object.fromEntries(many.slice(20).map(({ taskId }) => [taskId, 2])) },
];

export default {
  'build-wsl-reap-invocation': {
    call: wsl.buildWslReapInvocation,
    inputs: [
      [one],
      [[]],
      [[task('not-a-task', '/x'), task(TASK)]],
      [[task(TASK, '/a', '/a', 'C:\\Repo'), task(OTHER_TASK, '/b'), task(TASK, '/c', '/a'), task(STRANGER)]],
    ],
  },
  'batch-wsl-reap-tasks': {
    call: (tasks: WslReapTask[], budget?: number) => wsl.batchWslReapTasks(tasks, budget).map((batch) => batch.map(({ taskId }) => taskId)),
    inputs: [[[]], [many], [one, 1], [many.slice(0, 5), 1], [[...one, ...one], 128], [[...one, ...one], 124], [[...one, ...one], 125], [[...one, ...one], 126], [[task(TASK, '\u{1f600}'), task(TASK, '\u{1f600}')], 96], [[task(TASK, '\u{1f600}'), task(TASK, '\u{1f600}')], 97], [[task(TASK, '\u{1f600}'), task(TASK, '\u{1f600}')], 95]],
  },
  'wsl-reap-specs': {
    call: wsl.wslReapSpecs,
    inputs: [[null, []], [{ distro: null }, ['Ubuntu']], [{ distro: 'Ubuntu' }, ['ubuntu', 'Debian', 'debian', '']], [null, ['A', 'a', 'B']], [{ distro: '' }, ['A']]],
  },
  'parse-running-distros': { call: wsl.parseRunningDistros, inputs: [[RUNNING], [wide(RUNNING)], [''], ['\n\n A B \n'], ['\ufeffUbuntu\nDebian']] },
  'parse-default-distro': { call: wsl.parseDefaultDistro, inputs: [[LISTED], [wide(LISTED)], [''], ['*'], ['*\n* Second'], ['  *Ubuntu Running'], ['* \tdocker-desktop\u00a0x'], ['no star']] },
  'reap-in-wsl': { call: reapInWsl, inputs: runs.map((run) => [run]) },
};
