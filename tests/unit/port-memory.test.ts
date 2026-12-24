import { describe, expect, it } from 'vitest';
import { memoryGate } from '../../scripts/port-memory.mjs';

function gate(readings: number[], longest: number) {
  const pauses: number[] = [];
  const lines: string[] = [];
  const wait = memoryGate({
    needed: 6,
    longest,
    free: () => (readings.length > 1 ? readings.shift() ?? 0 : readings[0]),
    pause: (milliseconds: number) => { pauses.push(milliseconds); },
    say: (line: string) => { lines.push(line); },
  });
  return { wait, pauses, lines };
}

describe('memoryGate', () => {
  it('goes on at once, and says nothing, with enough memory', () => {
    const { wait, pauses, lines } = gate([6], 60_000);
    wait();
    expect(pauses).toEqual([]);
    expect(lines).toEqual([]);
  });

  it('waits until enough is free, and says so once', () => {
    const { wait, pauses, lines } = gate([2, 3, 7], 60_000);
    wait();
    expect(pauses).toHaveLength(2);
    expect(lines).toHaveLength(1);
  });

  it('goes on after its longest wait, counted over every step', () => {
    const { wait, pauses } = gate([2], 60_000);
    wait();
    wait();
    expect(pauses.reduce((sum, milliseconds) => sum + milliseconds, 0)).toBe(60_000);
  });
});
