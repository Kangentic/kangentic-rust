/** How `scripts/port-actions/launch.mjs` takes a start apart: which time belongs to git, the shell and the agent. */
import { describe, expect, it } from 'vitest';
import { covered, outsideTimes, partsOf } from '../../scripts/port-actions/launch-calls.mjs';

const call = (at: number, event: string, program: string, pid: number, args: string[] = []) => ({ at, event, program, pid, args, cwd: '/' });

const start = [
  call(1010, 'start', 'git', 1, ['fetch']),
  call(1030, 'start', 'git', 2, ['rev-parse']),
  call(1040, 'end', 'git', 2, ['rev-parse']),
  call(1060, 'end', 'git', 1, ['fetch']),
  call(1070, 'start', 'bash', 3),
  call(1071, 'drew', 'bash', 3),
  call(1180, 'line', 'bash', 3),
  call(1184, 'start', 'claude', 4),
  call(1185, 'drew', 'claude', 4),
];

describe('a start taken apart', () => {
  it('counts two programs that run together once', () => {
    const times = [{ from: 0, to: 10, what: 'a' }, { from: 5, to: 8, what: 'b' }, { from: 9, to: 20, what: 'c' }];
    expect(covered(times, 0, 100)).toBe(20);
    expect(covered(times, 6, 12)).toBe(6);
  });

  it('gives the shell the time from the typed line until the agent starts', () => {
    expect(outsideTimes(start).map(({ from, to }) => [from, to])).toEqual([[1010, 1060], [1030, 1040], [1070, 1071], [1180, 1184], [1184, 1185]]);
  });

  it('leaves the app what neither a program nor the wait on purpose took', () => {
    const { outside, wait, own, programs, git } = partsOf(start, 1000, 200);
    expect({ outside, wait, own, programs, git }).toEqual({ outside: 56, wait: 100, own: 44, programs: 4, git: 2 });
  });

  it('takes a wait beside a git of another task from the app only once', () => {
    const many = [
      call(1000, 'start', 'bash', 3),
      call(1010, 'drew', 'bash', 3),
      call(1012, 'start', 'git', 5, ['worktree', 'add']),
      call(1110, 'line', 'bash', 3),
      call(1200, 'end', 'git', 5, ['worktree', 'add']),
      call(1210, 'start', 'bash', 6),
      call(1212, 'drew', 'bash', 6),
      call(1262, 'line', 'bash', 6),
    ];
    // The programs have 0 to 10, 12 to 200 and 210 to 212. Of the first wait only 10 to 12 is left, and the second one is 50 long.
    expect(partsOf(many, 1000, 300, { isMany: true })).toMatchObject({ outside: 200, wait: 52, own: 48 });
  });

  it('gives the app the time of a git that nothing waits for', () => {
    const beside = [
      call(1010, 'start', 'git', 1, ['--no-optional-locks', 'status']),
      call(1050, 'end', 'git', 1, ['--no-optional-locks', 'status']),
      call(1070, 'start', 'bash', 3),
      call(1071, 'drew', 'bash', 3),
      call(1080, 'start', 'git', 5, ['remote']),
      call(1090, 'end', 'git', 5, ['remote']),
    ];
    expect(partsOf(beside, 1000, 100)).toMatchObject({ outside: 1, own: 99, git: 2, beside: 2 });
  });

  it('counts a program that still runs only until the start is over', () => {
    expect(partsOf([call(1050, 'start', 'git', 1)], 1000, 80).outside).toBe(30);
  });
});
