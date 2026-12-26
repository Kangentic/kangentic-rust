/**
 * scripts/port-actions.mjs says which actions of the port miss their goal, and the speed cards start from that
 * list. An error in its rules would send them to the wrong place, or hide a row nobody measured.
 */
import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { ACTIONS } from '../../scripts/port-actions/actions.mjs';
import { buildTable, compareRuns, heldTable, lateChanges, meetsGoal, missesByAFrame, ratioOf, skippedRows } from '../../scripts/port-actions/numbers.mjs';
import { busiest, busiestWithCallees } from '../../scripts/port-actions/profile.mjs';
import { callOf, checkSwitches, PROBES } from '../../scripts/port-actions/probes.mjs';
import rows from '../../scripts/port-actions/rows.json';
import { costByKind, countsSince } from '../../scripts/port-actions/running-cost.mjs';
import { conversationFolder, conversationLines } from '../../scripts/port-actions/seed.mjs';

const REFRESH_MS = 7;

const run = (kind: string, values: Record<string, number>) => ({
  numbers: Object.fromEntries(Object.entries(values).map(([name, value]) => [name, { kind, row: 'a-row', value, outsidePercent: 5 }])),
});

describe('the goals', () => {
  it('wants an action twice as fast, or within two frames, and never slower', () => {
    expect(meetsGoal('action', 100, 50, REFRESH_MS)).toBe(true);
    expect(meetsGoal('action', 100, 51, REFRESH_MS)).toBe(false);
    expect(meetsGoal('action', 15, 14, REFRESH_MS)).toBe(true);
    expect(meetsGoal('action', 3, 14, REFRESH_MS)).toBe(false);
    expect(meetsGoal('action', 0.1, 0.9, REFRESH_MS)).toBe(true);
    expect(meetsGoal('action', 10, 13, REFRESH_MS)).toBe(true);
  });

  it('gives an answer to a program no frames to hide behind', () => {
    expect(meetsGoal('call', 8.5, 8.8, REFRESH_MS)).toBe(false);
    expect(meetsGoal('call', 8.5, 4.2, REFRESH_MS)).toBe(true);
    expect(meetsGoal('call', 0.5, 0.9, REFRESH_MS)).toBe(true);
  });

  it('takes the goal of a drag for dropped frames, and half of Electron for what the app costs', () => {
    expect(meetsGoal('frames', 0, 0.2, REFRESH_MS)).toBe(true);
    expect(meetsGoal('frames', 0, 0.3, REFRESH_MS)).toBe(false);
    expect(meetsGoal('frames', 20, 10, REFRESH_MS)).toBe(true);
    expect(meetsGoal('frames', 20, 11, REFRESH_MS)).toBe(false);
    expect(meetsGoal('cost', 10, 5, REFRESH_MS)).toBe(true);
    expect(meetsGoal('cost', 10, 6, REFRESH_MS)).toBe(false);
  });

  it('judges nothing that was measured in one program only', () => {
    expect(meetsGoal('action', undefined, 5, REFRESH_MS)).toBeNull();
    expect(meetsGoal('cost', 5, undefined, REFRESH_MS)).toBeNull();
    expect(meetsGoal('fact', 5, 50, REFRESH_MS)).toBeNull();
  });

  it('names a miss that one frame decides, and no larger one', () => {
    expect(missesByAFrame('action', 20, 15, REFRESH_MS)).toBe(true);
    expect(missesByAFrame('action', 20, 22, REFRESH_MS)).toBe(false);
    expect(missesByAFrame('action', 100, 56, REFRESH_MS)).toBe(true);
    expect(missesByAFrame('action', 100, 58, REFRESH_MS)).toBe(false);
    expect(missesByAFrame('action', 20, 14, REFRESH_MS)).toBe(false);
    expect(missesByAFrame('call', 20, 11, REFRESH_MS)).toBe(false);
  });
});

describe('the table', () => {
  it('has a ratio for zero in both programs, and none for a number that is missing', () => {
    expect(ratioOf(0, 0)).toBe(1);
    expect(ratioOf(0, 3)).toBe(Infinity);
    expect(ratioOf(4, 1)).toBe(0.25);
    expect(ratioOf(undefined, 1)).toBeNull();
  });

  it('puts the largest gap first and what was not measured last', () => {
    const rows = compareRuns(
      [run('frames', { fast: 10, same: 0, worse: 0, worst: 0, 'only in Electron': 4 })],
      [run('frames', { 'only in the port': 1, fast: 2, same: 0, worse: 3, worst: 3 })],
      REFRESH_MS,
    );
    expect(rows.map((row) => row.name)).toEqual(['worse', 'worst', 'same', 'fast', 'only in Electron', 'only in the port']);
    const table = buildTable(rows).join('\n');
    expect(table).toContain('| worse | 0.0 (0.0 to 0.0) % dropped | 3.0 (3.0 to 3.0) % dropped | Electron has 0 | missed | 5 (5) | 5 (5) |');
    expect(table).toContain('| only in the port | not measured |');
  });

  it('says when a number comes from fewer runs, a slow page or a busy computer', () => {
    const number = { kind: 'action', row: 'a-row', value: 20, outsidePercent: 10 };
    const electron = [{ numbers: { open: number } }, { numbers: { open: { ...number, outsidePercent: 90, slowPage: true } } }, { numbers: {} }];
    const [, , row] = buildTable(compareRuns(electron, [run('action', { open: 15 })], REFRESH_MS));
    expect(row).toBe('| open | 20.0 (20.0 to 20.0) ms, only 2 of 3 runs, the page drew slowly in 1 | 15.0 (15.0 to 15.0) ms | 0.75 | missed by under a frame | 50 (90) | 5 (5) |');
  });

  it('names a page that still changed two frames after its time ended', () => {
    const ended = (settledMs: number) => [{ numbers: { open: { kind: 'action', row: 'a-row', value: 20, settledMs } } }];
    expect(lateChanges(compareRuns(ended(33), ended(70), REFRESH_MS), REFRESH_MS)).toEqual(['- open: Electron no, port 50.0 ms']);
    expect(lateChanges(compareRuns(ended(33), ended(12), REFRESH_MS), REFRESH_MS)).toEqual([]);
  });

  it('keeps a row that has no number in any run, with the reason', () => {
    const runs = [{ skipped: { diff: 'the page closed\nat a line' } }, { skipped: {} }];
    expect(skippedRows('Electron', runs)).toEqual(['- Electron, diff, 1 of 2 runs: the page closed']);
  });

  it('shows what a held thread added, for times only, and in whichever run they are', () => {
    const free = run('action', { open: 20 });
    const held = run('action', { open: 121 });
    Object.assign(free.numbers, run('call', { ask: 5 }).numbers);
    Object.assign(held.numbers, run('frames', { scroll: 9 }).numbers);
    expect(heldTable([free], [held, run('call', { ask: 105 })], 100).slice(2)).toEqual(['| ask | 5.0 | 105 | 100 |', '| open | 20.0 | 121 | 101 |']);
  });
});

describe('the rows', () => {
  // An action can name two beginnings, and one of them is enough.
  it('has a probe for every row of rows.json, and a row for every probe', () => {
    expect(rows.filter((row) => !ACTIONS.some((action) => action.rows.some((begins) => row.startsWith(begins))))).toEqual([]);
    expect(ACTIONS.filter((action) => !rows.some((row) => action.rows.some((begins) => row.startsWith(begins)))).map((action) => action.id)).toEqual([]);
  });

  it('starts no agent on this computer', () => {
    for (const action of ACTIONS) expect('run' in action, action.id).toBe(!action.needsAgents);
  });
});

describe('what a program costs while it runs', () => {
  it('counts a process and a thread that are new whole, also under the number of one that ended', () => {
    const before = new Map([
      ['1:started', { writes: 10, writtenBytes: 1000, threads: new Map([['a', 5], ['ended', 50]]) }],
      ['2:started', { writes: 99, writtenBytes: 9999, threads: new Map([['c', 9]]) }],
    ]);
    const after = new Map([
      ['1:started', { writes: 12, writtenBytes: 1500, threads: new Map([['a', 8], ['new', 4]]) }],
      ['2:started later', { writes: 1, writtenBytes: 7, threads: new Map([['c', 2]]) }],
    ]);
    expect(countsSince(before, after)).toMatchObject({ writes: 3, writtenBytes: 507, switches: 9 });
  });

  it('gives each kind of process its own part, for a minute and for a second', () => {
    const counts = (writes: number, writtenBytes: number, switches: number) => ({ writes, writtenBytes, threads: new Map([['a', switches]]) });
    const before = new Map([['1:s', counts(0, 0, 0)], ['11:s', counts(0, 0, 0)], ['2:s', counts(5, 100, 5)]]);
    const after = new Map([['1:s', counts(1, 1024, 10)], ['11:s', counts(2, 4096, 20)], ['2:s', counts(5, 100, 65)]]);
    const kinds = new Map([[1, 'core'], [11, 'page'], [2, 'core']]);
    expect(costByKind(before, after, kinds, 30)).toMatchObject([
      { kind: 'page', kilobytesPerMinute: 8, writesPerMinute: 4, wakeUpsPerSecond: 20 / 30 },
      { kind: 'core', kilobytesPerMinute: 2, writesPerMinute: 2, wakeUpsPerSecond: 70 / 30 },
    ]);
  });
});

describe('the probes of the test container', () => {
  const call = (probe: string, options: object) => callOf(probe, { executable: '/app', runs: '3', folder: '/out', options }).slice(1);

  it('gives each one only the switches it takes', () => {
    const options = { against: 'abc', steps: '1,20', profile: true, minutes: undefined, runs: '3' };
    expect(checkSwitches(['agents', 'ladder'], options)).toEqual(['--against', 'abc', '--steps', '1,20', '--profile']);
    expect(call('agents', options)).toEqual(['/app', '3', '/out', '--against', 'abc']);
    expect(call('ladder', { ...options, program: 'port' })).toEqual(['--build', '/app', '--rounds', '3', '--out', '/out', '--only', 'port', '--against', 'abc', '--steps', '1,20', '--profile']);
    expect(call('soak', { minutes: '150' })).toEqual(['/app', '/out', '--minutes', '150']);
  });

  it('refuses what no probe takes, what a shell would read, and parts of two probes', () => {
    expect(() => checkSwitches(['nothing'], {})).toThrow(/no probe nothing/);
    expect(() => checkSwitches(['constructor'], {})).toThrow(/no probe/);
    expect(() => checkSwitches(['agents'], { steps: '1' })).toThrow('--steps is for ladder');
    expect(() => checkSwitches(['launch'], { against: 'a; rm' })).toThrow(/letters, digits/);
    expect(() => checkSwitches(['agents', 'launch'], { only: 'idle' })).toThrow(/one probe/);
  });

  it('has the script of each', () => {
    for (const { script } of Object.values(PROBES)) expect(fs.existsSync(path.join(__dirname, '..', '..', script)), script).toBe(true);
  });
});

describe('the profile', () => {
  it('adds up the own time of each function inside the span, the largest first', () => {
    const node = (id: number, functionName: string, url = '') => ({ id, callFrame: { functionName, url } });
    const profile = {
      startTime: 1000,
      nodes: [node(1, 'draw', 'http://page/app.wasm'), node(2, 'layout'), node(3, '')],
      samples: [1, 2, 2, 3, 1],
      timeDeltas: [0, 1000, 2000, 3000, 4000],
    };
    // The samples are taken at 1000, 2000, 4000, 7000 and 11000, and each lasts until the next one.
    expect(busiest(profile, 1500, 8000)).toEqual([
      { name: 'layout', milliseconds: 5 },
      { name: '(no name)', milliseconds: 4 },
    ]);
    expect(busiest(profile, 0, 20_000, 1)).toEqual([{ name: 'layout', milliseconds: 5 }]);
  });

  it('gives a function the time of what it called, once even when it calls itself', () => {
    const node = (id: number, functionName: string, children: number[] = []) => ({ id, callFrame: { functionName, url: '' }, children });
    const profile = {
      startTime: 0,
      nodes: [node(1, 'board', [2]), node(2, 'card', [3, 4]), node(3, 'card'), node(4, 'layout')],
      samples: [1, 3, 4, 1],
      timeDeltas: [0, 1000, 2000, 3000],
    };
    expect(busiestWithCallees(profile, 0, 5000)).toEqual([
      { name: 'board', milliseconds: 6 },
      { name: 'card', milliseconds: 5 },
      { name: 'layout', milliseconds: 3 },
    ]);
  });
});

describe('the seeded conversation', () => {
  it('is a chain of messages whose last one alone holds the last words', () => {
    const lines = conversationLines({ sessionId: 'session', project: '/mock/project', turns: 3, topic: 'a file', lastWords: 'quokka', startedAt: 0 })
      .trim().split('\n').map((line) => JSON.parse(line) as { uuid: string; parentUuid: string | null; type: string });
    expect(lines.map((line) => line.type)).toEqual(['user', 'assistant', 'user', 'assistant', 'user', 'assistant']);
    expect(lines.map((line) => line.parentUuid)).toEqual([null, ...lines.slice(0, -1).map((line) => line.uuid)]);
    expect(lines.map((line) => JSON.stringify(line).includes('quokka'))).toEqual([false, false, false, false, false, true]);
  });

  it('lies in the folder Claude gives the project', () => {
    expect(conversationFolder('C:\\Users\\dev\\my.project')).toBe('C--Users-dev-my-project');
  });
});
