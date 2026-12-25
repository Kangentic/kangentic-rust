/**
 * scripts/port-speed.mjs says whether the port beats its original, so an error in its arithmetic would let a slow part
 * pass. This pins how the runs of both programs become one row.
 */
import { describe, expect, it } from 'vitest';
import { compare, readCases, size, table, time } from '../../scripts/port-speed/numbers.mjs';

const run = (name: string, processor: number, answer = '1') => ({ name, times: 10, processor, wall: processor, allocations: 3, bytes: 2048, answer });

describe('the cases of a program', () => {
  it('reads its own lines and lets everything else go past', () => {
    const output = `a warning\r\n@speed ${JSON.stringify(run('strip', 5))}\r\n@speeding\n`;
    expect(readCases(output)).toEqual([run('strip', 5)]);
  });
});

describe('a row', () => {
  it('pairs the cases by name and divides the middles', () => {
    const [row] = compare([[run('a', 30)], [run('a', 90)], [run('a', 40)]], [[run('a', 10)], [run('a', 8)], [run('a', 29)]]);
    expect(row).toMatchObject({ name: 'a', times: 4, clearly: true, same: true });
    expect(row.original?.processor).toEqual({ middle: 40, lowest: 30, highest: 90 });
  });

  it('does not call a gain clear when the ranges overlap', () => {
    expect(compare([[run('a', 30)], [run('a', 10)]], [[run('a', 5)], [run('a', 11)]])[0].clearly).toBe(false);
  });

  it('says so when the two gave different answers, or one gave two', () => {
    expect(compare([[run('a', 1, 'x')]], [[run('a', 1, 'y')]])[0].same).toBe(false);
    expect(compare([[run('a', 1, 'x')]], [[run('a', 1, 'x')], [run('a', 1, 'y')]])[0].same).toBe(false);
  });

  it('keeps a case that only one of them ran', () => {
    const rows = compare([], [[run('a', 1)]]);
    expect(rows[0]).toMatchObject({ original: null, times: null, same: null });
    expect(table(rows)).toContain('| a | not run | 1.00 us');
  });
});

describe('the table', () => {
  it('marks a slower port, an overlap and a different answer', () => {
    const text = table(compare([[run('slow', 1), run('wrong', 9, 'x')]], [[run('slow', 4), run('wrong', 1, 'y')]]));
    expect(text).toContain('0.25 x |');
    expect(text).toContain('| wrong **ANSWERS DIFFER** |');
  });

  it('picks a unit a person can read', () => {
    expect([0.0123, 12.34, 1234.5, 2_500_000].map(time)).toEqual(['12 ns', '12.3 us', '1.23 ms', '2.50 s']);
    expect([12, 2048, 3 * 1024 * 1024].map(size)).toEqual(['12 B', '2.00 KB', '3.00 MB']);
  });
});
