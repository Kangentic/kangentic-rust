import { describe, expect, it } from 'vitest';
import { readChecks, watch } from '../../scripts/port-ci/watch.mjs';

// The skills of the Testing and Merge columns act on the last line and the number this ends with. A red check that reads as green
// would merge a broken change.
//
// Tier: Unit.

type Row = { name: string; bucket: string };

/** `gh` that gives these answers one after the other, and the last one from then on. A text is a complaint. */
const answers = (...given: (Row[] | string)[]) => {
  const left = [...given];
  return async (): Promise<string> => {
    const answer = left.length > 1 ? left.shift() : left[0];
    if (typeof answer === 'string') throw new Error(answer);
    return JSON.stringify(answer);
  };
};

const check = (name: string, bucket: string): Row => ({ name, bucket });

async function play(ask: () => Promise<string>, toTheEnd = false): Promise<{ line: string; status: number; said: string[] }> {
  let time = 0;
  const said: string[] = [];
  const ended = await watch('pr', '1', {
    toTheEnd,
    ask,
    say: (line: string) => said.push(line),
    now: () => time,
    wait: async (milliseconds: number) => { time += milliseconds; },
  });
  return { ...ended, said };
}

describe('waiting for the checks of GitHub', () => {
  it('says each result once, and green only when all are over', async () => {
    const ended = await play(answers(
      'no checks reported on the branch',
      [check('Clippy', 'pending'), check('Chosen part', 'skipping')],
      // GitHub does not list the last check before its turn.
      [check('Clippy', 'pass')],
      [check('Clippy', 'pass'), check('Complete', 'pending')],
      [check('Clippy', 'pass'), check('Complete', 'pass'), check('Chosen part', 'skipping')],
    ));
    expect(ended).toEqual({ line: 'Checks: green', status: 0, said: ['pass  Clippy', 'pass  Complete'] });
  });

  it('ends at the first red one, or waits for the rest when asked to', async () => {
    const run = (): (() => Promise<string>) => answers(
      [check('Clippy', 'fail'), check('Tests', 'pending')],
      [check('Clippy', 'fail'), check('Tests', 'cancel'), check('Complete', 'fail')],
    );
    expect((await play(run())).line).toBe('Checks: red: Clippy');
    expect(await play(run(), true)).toMatchObject({ line: 'Checks: red: Clippy, Tests, Complete', status: 1 });
  });

  it('takes the check that a merge needs for red when it was skipped', async () => {
    expect((await play(answers([check('Clippy', 'pass'), check('Complete', 'skipping')]))).line).toBe('Checks: red: Complete');
  });

  it('stops after nine minutes with what still runs', async () => {
    expect(await play(answers([check('Tests', 'pending'), check('Complete', 'pending')]))).toMatchObject({ line: 'Checks: still running: Tests, Complete', status: 8 });
    expect(await play(answers('no checks reported on the branch'))).toMatchObject({ line: 'Checks: still running: none has begun', status: 8 });
  });

  it('goes on after a question that failed, and gives up at the third in a row', async () => {
    expect((await play(answers('timeout', 'timeout', [check('Complete', 'pass')]))).status).toBe(0);
    await expect(play(answers('not signed in'))).rejects.toThrow('not signed in');
  });

  it('counts a run as open until GitHub says it is over, because later jobs are not in its list yet', async () => {
    const run = (status: string) => async (): Promise<string> => JSON.stringify({
      status,
      jobs: [
        { name: 'Page', status: 'completed', conclusion: 'success' },
        { name: 'Screens', status: 'completed', conclusion: 'timed_out' },
        { name: 'Chosen part', status: 'completed', conclusion: 'skipped' },
      ],
    });
    const rows = [{ name: 'Page', state: 'pass' }, { name: 'Screens', state: 'fail' }, { name: 'Chosen part', state: 'skipping' }];
    expect(await readChecks('run', '7', run('completed'))).toEqual(rows);
    expect(await readChecks('run', '7', run('in_progress'))).toEqual([...rows, { name: 'the run', state: 'pending' }]);
  });
});
