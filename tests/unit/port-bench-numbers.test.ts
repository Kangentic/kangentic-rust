/**
 * scripts/port-bench.mjs compares two programs, so an error in its arithmetic would look like a
 * difference between them. This pins that arithmetic, and the checks that keep the script away from
 * the daily app's data and from an updater that could replace the installed app.
 */
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { programsOfFolder } from '../../scripts/port-bench/app-window.mjs';
import { pageOfProgram } from '../../scripts/port-bench/cdp.mjs';
import {
  drawsAtFullRate, droppedShare, growthOf, growthTable, kindOfProcess, ladderTable, lostPictures, median, middleStep, partsByKind, partsTable, passesStep, runOrder, startCell, startSteps, summarizeFrames, summarizeRuns,
} from '../../scripts/port-bench/numbers.mjs';
import { readableName, whereTimeWent } from '../../scripts/port-bench/profile.mjs';
import { buildEnvironment, homeFolders, liveDataFolders, refuseLiveFolder, refuseUpdatingPackage } from '../../scripts/port-bench/programs.mjs';
import { cardsPerLane, copyHome } from '../../scripts/port-bench/seed.mjs';
import { partOfStart, readMarks, startEntries, stopWithCore } from '../../scripts/port-bench/start.mjs';
import { programProcesses } from '../../scripts/port-bench/system.mjs';
import { readRollup, readStat } from '../../scripts/port-bench/system-linux.mjs';
import { firstProject, purposeOf, testProjectName, testProjectOfThisRun } from '../../scripts/port-bench/test-project.mjs';
import { byName } from '../../scripts/port-bench/trace.mjs';

const REFRESH_MS = 10;

describe('the numbers', () => {
  it('takes the middle value whatever the order', () => {
    expect(median([9, 1, 5])).toBe(5);
    expect(median([10, 1, 2, 9])).toBe(5.5);
    expect(median([])).toBeNull();
  });

  it('gives the middle, the spread and the other use, and leaves out a run without a value', () => {
    const summary = summarizeRuns([
      { value: 30, outsidePercent: 4, slowPage: true },
      { value: 10, outsidePercent: 6 },
      { value: Number.NaN, outsidePercent: 90 },
      { value: 20, outsidePercent: 15 },
    ]);
    expect(summary).toEqual({
      runs: 3, middle: 20, lowest: 10, highest: 30, outsideMiddle: 6, outsideHighest: 15, slowPageRuns: 1, rough: false,
    });
    expect(summarizeRuns([])).toBeNull();
  });

  it('marks a number rough when one run had more than 15% other use, or none was read', () => {
    expect(summarizeRuns([{ value: 1, outsidePercent: 2 }, { value: 1, outsidePercent: 15.1 }])?.rough).toBe(true);
    expect(summarizeRuns([{ value: 1, outsidePercent: Number.NaN }])?.rough).toBe(true);
  });

  it('takes turns between programs, reverses every other round, and warms each up once', () => {
    const order = runOrder(2, 3);
    expect(order.map((entry) => entry.program)).toEqual([0, 1, 1, 0, 0, 1, 1, 0]);
    expect(order.filter((entry) => entry.warmUp).map((entry) => entry.program)).toEqual([0, 1]);
    expect(order.filter((entry) => !entry.warmUp)).toHaveLength(6);
  });
});

describe('a trace of the page', () => {
  it('gives each name its own time, without what ran inside it, on the page thread alone', () => {
    const span = (name: string, ts: number, dur: number, tid = 1) => ({ ph: 'X', pid: 7, tid, name, ts, dur });
    const events = [
      { ph: 'M', pid: 7, tid: 1, name: 'thread_name', args: { name: 'CrRendererMain' } },
      span('FunctionCall', 1000, 4000), span('Frame', 0, 10_000), span('Layout', 6000, 3000), span('Layout', 11_000, 1000), span('Raster', 0, 9000, 2),
    ];
    expect(byName(events)).toEqual([
      { name: 'FunctionCall', milliseconds: 4, count: 1 },
      { name: 'Layout', milliseconds: 4, count: 2 },
      { name: 'Frame', milliseconds: 3, count: 1 },
    ]);
    expect(byName([])).toEqual([]);
  });
});

describe('a profile of the page', () => {
  const node = (id: number, functionName: string, children: number[] = []) => ({ id, callFrame: { functionName }, children });

  it('counts a function with what it calls, once when it calls itself, and leaves the rest out', () => {
    const nodes = [node(1, '(root)', [2, 5]), node(2, 'draw', [3]), node(3, 'draw', [4]), node(4, 'compare'), node(5, '(idle)')];
    const { busyMs, itself, withCalls } = whereTimeWent({ nodes, samples: [2, 3, 4, 5], timeDeltas: [1000, 2000, 4000, 9000] });
    expect(busyMs).toBe(7);
    expect(itself).toEqual([['compare', 4], ['draw', 3]]);
    expect(withCalls).toEqual([['draw', 7], ['compare', 4]]);
  });

  it('reads the names the compiler gives', () => {
    expect(readableName('_ZN5board4card17h0123456789abcdefE')).toBe('board::card');
    expect(readableName('_ZN23_$LT$A$u20$as$u20$B$GT$4draw17h0123456789abcdefE')).toBe('<A as B>::draw');
    expect(readableName('(garbage collector)')).toBe('(garbage collector)');
  });
});

describe('the start', () => {
  it('counts every step from the moment the program was started, whoever noted it', () => {
    const steps = startSteps({
      spawnedAt: 1000,
      marks: { 'window-runs': 1040 },
      page: { origin: 1300, steps: { program: 200, board: 450 } },
      shown: { window: 1100, board: 1790, click: 1850, 'all-cards': 1900 },
    });
    // The page knows better than the script when its board was on the screen.
    expect(steps).toEqual({
      started: 0, 'window-runs': 40, window: 100, page: 300, program: 500, board: 750, click: 850, 'all-cards': 900,
    });
  });

  it('takes the script\'s own time for a page that notes no board, and gives an empty page neither', () => {
    const page = { origin: 1300, steps: {} };
    expect(startSteps({ spawnedAt: 1000, marks: {}, page, shown: { board: 1790 } })).toEqual({ started: 0, page: 300, board: 790 });
    expect(startSteps({ spawnedAt: 1000, marks: {}, page, shown: {} })).toEqual({ started: 0, page: 300 });
  });

  it('takes a part from one step to the next, and none when a step is missing', () => {
    const part = { from: 'page', to: 'board' };
    expect(partOfStart({ page: 300, board: 750 }, part)).toBe(450);
    expect(partOfStart({ page: 0, board: 750 }, part)).toBe(750);
    expect(partOfStart({ page: 300 }, part)).toBeUndefined();
  });

  it('says when a number comes from fewer starts than were made, and leaves a missing step empty', () => {
    const summary = summarizeRuns([{ value: 120, outsidePercent: 1 }, { value: undefined, outsidePercent: 1 }, { value: 80, outsidePercent: 1 }]);
    expect(startCell(summary, 3)).toBe('100 (80.0 to 120), only 2 of 3 starts');
    expect(startCell(summary, 2)).toBe('100 (80.0 to 120)');
    expect(startCell(null, 3)).toBe('');
  });

  it('takes the first time a step was noted', () => {
    const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'port-bench-marks-'));
    try {
      const file = path.join(folder, 'marks.txt');
      expect(readMarks(file)).toEqual({});
      fs.writeFileSync(file, 'window-runs 5\ncore-found 7\ncore-found 9\n');
      expect(readMarks(file)).toEqual({ 'window-runs': 5, 'core-found': 7 });
    } finally {
      fs.rmSync(folder, { recursive: true, force: true });
    }
  });

  it('measures an empty page beside the port, and a running core only for the port', () => {
    const programs = [{ kind: 'electron-build', label: 'Electron' }, { kind: 'port', label: 'Port' }];
    const entries = startEntries(programs, null);
    for (const entry of entries.filter((one) => one.isEmpty)) expect(entry.program.argumentsFor()).toEqual(['empty']);
    const kinds = entries.map((entry) => `${entry.program.label} ${entry.case.id}`);
    expect(kinds).toEqual([
      'Electron later', 'Electron first', 'Port running', 'Port later', 'Port first', 'Empty page later', 'Empty page first',
    ]);
    expect(startEntries(programs, ['running'])).toHaveLength(1);
  });

  it('keeps the shares of the columns for any number of cards', () => {
    const total = (count: number) => cardsPerLane(count).reduce((sum, [, cards]) => sum + Number(cards), 0);
    expect(total(100)).toBe(100);
    expect(total(500)).toBe(500);
    expect(() => cardsPerLane(30)).toThrow(/multiple of 20/);
  });
});

describe('the end of a measured program', () => {
  /** How the window was asked to stop, in order. The program file is not there, so no core can be asked. */
  async function stopsOf(kind: string) {
    const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'port-bench-stop-'));
    const log = vi.spyOn(console, 'log').mockImplementation(() => {});
    const asked: unknown[] = [];
    try {
      await stopWithCore({
        program: { kind, executable: path.join(folder, 'no-such-program.exe') },
        stop: async (how?: object) => { asked.push(how); },
      }, path.join(folder, 'home'));
    } finally {
      log.mockRestore();
      fs.rmSync(folder, { recursive: true, force: true });
    }
    return asked;
  }

  it('closes the port\'s window before its core, and ends by force a core that cannot be asked', async () => {
    expect(await stopsOf('port')).toEqual([{ keepCore: true }, { closes: false }]);
  });

  it('only stops a program that has no core of its own', async () => {
    expect(await stopsOf('electron-build')).toEqual([undefined]);
  });
});

describe('the frames', () => {
  it('counts the refreshes a late frame covered', () => {
    // Gaps of 10, 10, 30 and 10 ms: the third frame is two refreshes late.
    const summary = summarizeFrames([0, 10, 20, 50, 60], REFRESH_MS);
    expect(summary).toMatchObject({ frames: 4, dropped: 2, usualGapMs: 10, longestGapMs: 30 });
  });

  it('gives the dropped share of several drags by their frames, not as a mean of each share', () => {
    expect(droppedShare([{ frames: 4, dropped: 2 }, { frames: 14, dropped: 0 }])).toBeCloseTo((2 / 20) * 100);
  });

  it('does not count a frame that is only a little late', () => {
    expect(summarizeFrames([0, 10, 25, 35], REFRESH_MS)?.dropped).toBe(0);
    expect(summarizeFrames([0], REFRESH_MS)).toBeNull();
  });

  it('tells a page at the display\'s rate from one that was slowed down', () => {
    expect(drawsAtFullRate(10.4, REFRESH_MS)).toBe(true);
    expect(drawsAtFullRate(16.7, REFRESH_MS)).toBe(false);
    expect(drawsAtFullRate(1000, REFRESH_MS)).toBe(false);
  });
});

describe('the process tree', () => {
  const entry = (pid: number, parentPid: number, name: string, startedAt: number) => ({
    pid, parentPid, name, startedAt: BigInt(startedAt), privateBytes: 1, cpuMs: 1,
  });
  const names = (entries: { pid: number }[]) => entries.map((one) => one.pid).sort((left, right) => left - right);

  it('puts a terminal\'s shell and all below it on the agents\' side', () => {
    const processes = [
      entry(1, 0, 'app.exe', 10), entry(2, 1, 'app.exe', 11), entry(3, 2, 'conhost.exe', 12),
      entry(4, 2, 'powershell.exe', 13), entry(5, 4, 'other.exe', 14), entry(9, 0, 'unrelated.exe', 5),
    ];
    const split = programProcesses(processes, { pid: 1, startedAt: 10n }, { agentHosts: ['powershell.exe'] });
    expect(names(split.program)).toEqual([1, 2, 3]);
    expect(names(split.agents)).toEqual([4, 5]);
  });

  it('leaves out a process that is older than the parent whose id it names', () => {
    const processes = [entry(1, 0, 'app.exe', 10), entry(2, 1, 'editor.exe', 3)];
    expect(names(programProcesses(processes, { pid: 1, startedAt: 10n }, { agentHosts: [] }).program)).toEqual([1]);
  });

  it('counts a core that left the tree, but not one that ran before or the same name from another folder', () => {
    const processes = [
      entry(1, 0, 'app.exe', 10), entry(2, 0, 'app.exe', 11), entry(3, 0, 'app.exe', 4), entry(4, 0, 'app.exe', 12),
      entry(5, 0, 'app.exe', 13),
    ];
    // The path is asked only for a process that can be the core. 4 is the user's, and 5 cannot be read.
    const paths = new Map<number, string | null>([[2, path.join('Bench', 'App.exe')], [4, path.join('daily', 'app.exe')], [5, null]]);
    const split = programProcesses(processes, { pid: 1, startedAt: 10n }, {
      agentHosts: [], coreExecutable: path.join('bench', 'app.exe'), pathOf: (pid: number) => paths.get(pid) ?? null,
    });
    expect(names(split.program)).toEqual([1, 2]);
  });

  describe('at the end of a script', () => {
    const data = path.join('Temp', 'drive-1', 'data');
    const inside = path.join(data, 'core', 'app-1f-2.exe');
    const other = path.join('Temp', 'drive-12', 'data', 'core', 'app-1f-2.exe');
    const left = (processes: ReturnType<typeof entry>[], paths: Record<number, string>, commands: Record<number, string> = {}, windows: { pid: number; startedAt: bigint }[] = []) => (
      names(programsOfFolder(processes, { program: path.join('build', 'app.exe'), data, windows }, {
        pathOf: (pid: number) => paths[pid] ?? null, commandOf: (pid: number) => commands[pid] ?? '',
      })));

    it('finds what runs from the folder and all that it started, and nothing of another folder', () => {
      const processes = [
        entry(1, 0, 'app-1f-2.exe', 10), entry(2, 1, 'app-1f-2.exe', 11), entry(3, 1, 'app.exe', 12), entry(4, 3, 'browser.exe', 13),
        // Another script's, the user's own app, a program with no path, and one that got the number of a parent later.
        entry(5, 0, 'app-1f-2.exe', 10), entry(6, 0, 'app.exe', 10), entry(7, 0, 'app.exe', 10), entry(8, 1, 'editor.exe', 3),
      ];
      expect(left(processes, { 1: inside.toUpperCase(), 2: inside, 3: path.join('build', 'app.exe'), 5: other, 6: path.join('daily', 'app.exe') })).toEqual([1, 2, 3, 4]);
    });

    it('still finds a helper whose core is gone', () => {
      expect(left([entry(2, 1, 'app-1f-2.exe', 11)], { 2: inside })).toEqual([2]);
    });

    it('knows a core outside of the folder by the window that started it, and takes no other one', () => {
      const installed = path.join('Programs', 'app.exe');
      const processes = [entry(20, 9, 'app.exe', 11), entry(21, 20, 'app.exe', 12), entry(22, 8, 'app.exe', 11), entry(23, 9, 'app.exe', 11), entry(24, 9, 'app.exe', 4)];
      const paths = Object.fromEntries(processes.map(({ pid }) => [pid, installed]));
      const core = '"app.exe" core 1f-2';
      const commands = { 20: core, 21: 'app.exe terminals', 22: core, 23: 'app.exe --unfocused', 24: core };
      expect(left(processes, paths, commands, [{ pid: 9, startedAt: 10n }])).toEqual([20, 21]);
      expect(left(processes, paths, commands)).toEqual([]);
    });
  });
});

describe('the ladder of busy agents', () => {
  it('counts a terminal that does not show the last line of its agent, and an agent that said nothing', () => {
    const notes = [{ step: 100, rows: 14 }, { step: 100, rows: 14 }, { step: 90, rows: 14 }];
    expect(lostPictures(notes, [113, 103, 113], 3)).toEqual({ lost: 0 });
    expect(lostPictures(notes, [113, 103, 112], 3)).toEqual({ lost: 1 });
    expect(lostPictures(notes, [113, 103, 113, null], 4)).toEqual({ lost: 1 });
  });

  it('passes a step by the limits of the goals, and never one with a number missing', () => {
    const good = { key: 33, dropped: 0.9, lost: 0 };
    expect(passesStep(good)).toBe(true);
    for (const bad of [{ key: 33.1 }, { dropped: 1 }, { lost: 1 }, { failed: 'gone' }, { key: undefined }]) {
      expect(passesStep({ ...good, ...bad })).toBe(false);
    }
  });

  it('leaves a cell empty for a number that was not taken', () => {
    const [head, , row] = ladderTable([{ label: 'One', rows: [{ agents: 8, failed: 'only 3 started' }] }]);
    expect(row).toMatch(/^\| One \| 8 \| no: only 3 started \|  \|/);
    expect(row.split('|')).toHaveLength(head.split('|').length);
  });

  it('takes the middle of the rounds, and what any round lost', () => {
    const rounds = [{ agents: 80, key: 30, dropped: 4, lost: 0 }, { agents: 80, key: 34, dropped: 32, lost: 2 }, { agents: 80, key: 31, dropped: 1, lost: 0 }];
    const step = middleStep(rounds);
    expect(step).toMatchObject({ agents: 80, rounds: 3, key: 31, dropped: 4, lost: 2, spread: { dropped: { lowest: 1, highest: 32 } } });
    expect(ladderTable([{ label: 'One', rows: [step] }])[2]).toContain('| 31.0 [30.0 to 34.0] |');
    // One round is shown as it was, and one that failed does not take the others with it.
    expect(step.slowPage).toBeUndefined();
    expect(ladderTable([{ label: 'port', rows: [middleStep([rounds[0], { ...rounds[1], slowPage: true }])] }]).at(-1)).toContain('the page drew slowly');
    expect(middleStep([rounds[0]])).toBe(rounds[0]);
    expect(middleStep([rounds[0], { agents: 80, failed: 'only 3 started' }])).toMatchObject({ key: 30, failed: '1 of 2 rounds: only 3 started' });
  });

  it('reads a process of Linux, whatever its name holds', () => {
    const line = '42 (a (b) c) S 7 42 42 0 -1 4194560 100 0 0 0 150 50 0 0 20 0 9 0 12345 1000 200 184467';
    expect(readStat(line)).toEqual({ pid: 42, name: 'a (b) c', parentPid: 7, cpuMs: 2000, threads: 9, startedAt: 12345n });
    const rollup = 'Rss:  900 kB\nPss:                 300 kB\nPrivate_Clean:       10 kB\nPrivate_Dirty:      200 kB\n';
    expect(readRollup(rollup)).toEqual({ privateBytes: 210 * 1024, shareBytes: 300 * 1024 });
  });
});

describe('a run of hours', () => {
  const samples = (values: number[]) => values.map((value, minute) => ({ minute, phase: 'work', values: { 'core: MB': value } }));

  it('says a number grows only when each quarter after the first is higher, and by enough', () => {
    const grows = (values: number[]) => growthOf(samples(values), 'core: MB').grows;
    expect(grows([10, 90, 100, 100, 110, 110, 120, 120])).toBe(true);
    // What warms up, one high moment, a level that is reached late, and one that moves by less than anybody would mind.
    expect(grows([10, 90, 100, 100, 100, 100, 100, 100])).toBe(false);
    expect(grows([90, 90, 100, 100, 180, 180, 101, 101])).toBe(false);
    expect(grows([90, 90, 100, 100, 100, 100, 120, 120])).toBe(false);
    expect(grows([90, 90, 100, 100, 102, 102, 104, 104])).toBe(false);
    expect(grows([1, 1, 1, 1, 2, 2, 3, 3])).toBe(false);
  });

  it('leaves a quarter without a sample empty, and says nothing of growth', () => {
    const [, , row] = growthTable(samples([10, 90, 120]));
    expect(row).toMatch(/^\| core: MB \|  \| 10\.0 \| 90\.0 \| 120 \|/);
    expect(row).toMatch(/ no \|$/);
  });

  it('gives what is added in an hour, and what is left with every agent paused', () => {
    const run = [...samples([90, 90, 100, 100, 110, 110, 120, 120]), { minute: 12, phase: 'quiet', values: { 'core: MB': 60 } }];
    const { perHour, quiet } = growthOf(run, 'core: MB');
    // 20 more in half of the seven minutes.
    expect(perHour).toBeCloseTo(20 / (3.5 / 60));
    expect(quiet).toBe(60);
    expect(growthTable(run)[2]).toBe('| core: MB | 90.0 | 100 | 110 | 120 | 343 | 60.0 | yes |');
  });
});

describe('what the memory is made of', () => {
  const megabytes = (count: number) => count * 1024 * 1024;

  it('tells a process by its name and what it was started with', () => {
    const program = '"C:\\Some Folder\\kangentic-app.exe"';
    expect(kindOfProcess('kangentic-app.exe', program)).toBe('window');
    expect(kindOfProcess('kangentic-app.exe', `${program} --unfocused`)).toBe('window');
    expect(kindOfProcess('kangentic-app.exe', `${program} core 1234`)).toBe('core');
    expect(kindOfProcess('kangentic-app.exe', 'kangentic-app.exe terminals')).toBe('terminal host');
    expect(kindOfProcess('kangentic_chromium_pane.exe', '"kangentic_chromium_pane.exe" data')).toBe('browser');
    expect(kindOfProcess('kangentic_chromium_pane.exe', '"kangentic_chromium_pane.exe" --type=gpu-process')).toBe('graphics');
    expect(kindOfProcess('electron.exe', '"electron.exe" index.js')).toBe('main process');
    expect(kindOfProcess('electron.exe', '"electron.exe" --type=utility --utility-sub-type=node.mojom.NodeService')).toBe('worker');
    expect(kindOfProcess('electron.exe', '"electron.exe" --type=utility --utility-sub-type=network.mojom.NetworkService')).toBe('helper: network');
    expect(kindOfProcess('conhost.exe', '')).toBe('console host');
  });

  it('adds up a kind, and leaves a cell empty for a program without it', () => {
    const entry = (name: string, size: number) => ({ name, privateBytes: megabytes(size), commitBytes: megabytes(size * 2), threads: 1 });
    const parts = partsByKind([entry('a', 1), entry('b', 5), entry('a', 2)], (one: { name: string }) => one.name);
    expect(parts.map((part) => [part.kind, part.count, part.privateBytes])).toEqual([['b', 1, megabytes(5)], ['a', 2, megabytes(3)]]);
    const only = partsByKind([entry('b', 7)], (one: { name: string }) => one.name);
    const busy = partsByKind([{ ...entry('b', 7), cores: 0.25 }, { ...entry('b', 7), cores: 1 }], (one: { name: string }) => one.name);
    expect(partsTable(['One'], [[busy]])[2]).toBe('| b | 14.0 / 28.0 (2), 1.25 cores |');
    expect(partsTable(['One', 'Two'], [[parts], [only]]).slice(2)).toEqual([
      '| b | 5.0 / 10.0 (1) | 7.0 / 14.0 (1) |', '| a | 3.0 / 6.0 (2) |  |', '| together | 8.0 / 16.0 (3) | 7.0 / 14.0 (1) |',
    ]);
  });

  it('drives the app and not a browser pane, which is a page of the same browser', () => {
    const target = (type: string, url: string) => ({ type, url });
    const own = target('page', 'http://tauri.localhost/');
    expect(pageOfProgram([target('page', 'https://example.invalid/'), own])).toBe(own);
    const electron = target('page', 'file:///index.html');
    expect(pageOfProgram([target('page', 'devtools://devtools/'), target('webview', 'https://example.invalid/'), electron])).toBe(electron);
    expect(pageOfProgram([])).toBeNull();
  });
});

describe('the environment of a measured program', () => {
  const home = path.join('bench', 'home');
  const environment: Record<string, string> = buildEnvironment(home, {}, {
    source: {
      SystemRoot: 'windows', APPDATA: 'real-roaming', USERPROFILE: 'real-user', PATH: 'real-path', Path: 'real-path',
      ANTHROPIC_API_KEY: 'a-login', GH_TOKEN: 'a-login', KANGENTIC_TASK_ID: 'a-task', KANGENTIC_DATA_DIR: 'real-data',
    },
    platform: 'win32',
    gitFolder: 'git-folder',
  });

  it('passes on no login, no KANGENTIC_ value and no folder of this session', () => {
    expect(JSON.stringify(environment)).not.toMatch(/real-|a-login|a-task/);
    const source = { PATH: '/usr/bin', DISPLAY: ':99', HOME: '/home/real-user', XDG_CONFIG_HOME: 'real-config', GH_TOKEN: 'a-login' };
    const onLinux: Record<string, string> = buildEnvironment(home, {}, { source, platform: 'linux' });
    expect(JSON.stringify(onLinux)).not.toMatch(/real-|a-login/);
    expect(onLinux).toMatchObject({ PATH: '/usr/bin', DISPLAY: ':99', HOME: homeFolders(home).user });
  });

  it('keeps the data, the user folder and every agent\'s settings inside the throwaway home', () => {
    expect(environment.KANGENTIC_DATA_DIR).toBe(homeFolders(home).data);
    for (const name of ['USERPROFILE', 'HOME', 'APPDATA', 'LOCALAPPDATA', 'TEMP', 'TMP', 'CLAUDE_CONFIG_DIR', 'CODEX_HOME']) {
      expect(path.relative(home, environment[name]), name).not.toMatch(/^\.\./);
    }
  });

  it('reaches no server: telemetry, error reports and the news feed are off', () => {
    expect(environment.KANGENTIC_TELEMETRY).toBe('0');
    expect(environment.KANGENTIC_ERROR_REPORTING).toBe('0');
    expect(new URL(environment.KANGENTIC_ANNOUNCEMENTS_URL).hostname).toBe('127.0.0.1');
  });
});

describe('the project of a test window', () => {
  const inWorktrees = (folder: string) => path.join(path.sep, 'repo', '.kangentic', 'worktrees', folder);

  it('is named after what the script does and the task it runs for', () => {
    expect(testProjectName('speed-test', inWorktrees('145'))).toBe('speed-test-145');
    expect(testProjectName('speed-test', inWorktrees('spare_1a2b'))).toBe('speed-test-spare_1a2b');
  });

  it('names no task in the main checkout and in the test container', () => {
    expect(testProjectName('speed-test', path.join(path.sep, 'repo'))).toBe('speed-test');
    expect(testProjectName('speed-test', path.join(path.sep, 'repo', 'worktrees', '145'))).toBe('speed-test');
  });

  it('says what each kind of script does', () => {
    const inApp = (name: string) => path.join(path.sep, 'repo', 'crates', 'app', name);
    expect(['drive.mjs', 'drive-places.mjs', 'compare-columns.mjs', 'board-both.mjs'].map(inApp).map(purposeOf))
      .toEqual(['drive', 'drive-places', 'compare-columns', 'board-both']);
    expect(['port-bench.mjs', 'port-actions.mjs', undefined].map(purposeOf)).toEqual(['speed-test', 'speed-test', 'speed-test']);
  });

  it('is the project of every measured home', () => {
    const { data, project } = homeFolders('home');
    expect(project).toBe(path.join(data, 'test-projects', testProjectOfThisRun()));
  });

  it('reaches the app by the variable that the app reads', () => {
    const [[variable, name]] = Object.entries(firstProject());
    expect(name).toBe(testProjectOfThisRun());
    const app = fs.readFileSync(path.join(__dirname, '..', '..', 'crates', 'main', 'core', 'src', 'desk.rs'), 'utf8');
    expect(app).toContain(`const TEST_PROJECT_IS: &str = "${variable}";`);
  });

  it('moves with a home that was seeded for another task', () => {
    const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'port-bench-home-'));
    try {
      const [from, to] = ['seeded', 'copy'].map((name) => path.join(folder, name));
      const seeded = path.join(homeFolders(from).data, 'test-projects', 'speed-test-7');
      fs.mkdirSync(seeded, { recursive: true });
      fs.writeFileSync(path.join(seeded, 'a-file.txt'), 'kept');
      const inDatabase = <T>(home: string, ask: (database: DatabaseSync) => T): T => {
        const database = new DatabaseSync(path.join(homeFolders(home).data, 'index.db'));
        try { return ask(database); } finally { database.close(); }
      };
      inDatabase(from, (database) => {
        database.exec('CREATE TABLE projects (path TEXT, name TEXT)');
        database.prepare('INSERT INTO projects VALUES (?, ?)').run(seeded, 'speed-test-7');
      });
      copyHome(from, to);
      const { project } = homeFolders(to);
      expect(fs.readFileSync(path.join(project, 'a-file.txt'), 'utf8')).toBe('kept');
      expect({ ...inDatabase(to, (database) => database.prepare('SELECT * FROM projects').get()) }).toEqual({ path: project, name: path.basename(project) });
      expect(fs.existsSync(seeded)).toBe(true);
    } finally {
      fs.rmSync(folder, { recursive: true, force: true });
    }
  });
});

describe('the refusals', () => {
  let folder: string;
  beforeEach(() => { folder = fs.mkdtempSync(path.join(os.tmpdir(), 'port-bench-test-')); });
  afterEach(() => { fs.rmSync(folder, { recursive: true, force: true }); });

  it('refuses a folder that is, holds or is inside the daily app\'s data', () => {
    const live = path.join(folder, 'Roaming', 'kangentic');
    expect(() => refuseLiveFolder(live, [live])).toThrow(/daily Kangentic/);
    expect(() => refuseLiveFolder(path.join(live, 'projects'), [live])).toThrow(/daily Kangentic/);
    expect(() => refuseLiveFolder(folder, [live])).toThrow(/daily Kangentic/);
    expect(() => refuseLiveFolder(path.join(folder, 'Roaming', 'KANGENTIC'), [live])).toThrow(/daily Kangentic/);
  });

  it('allows a folder beside it, one with a longer name included', () => {
    const live = path.join(folder, 'Roaming', 'kangentic');
    expect(() => refuseLiveFolder(path.join(folder, 'Roaming', 'kangentic-port'), [live])).not.toThrow();
    expect(() => refuseLiveFolder(path.join(folder, 'Temp'), [live])).not.toThrow();
  });

  it('looks in both places the daily app can keep its data, and refuses to guess', () => {
    expect(liveDataFolders({ APPDATA: 'a', USERPROFILE: 'u' })).toEqual([
      path.join('a', 'kangentic'), path.join('u', 'AppData', 'Roaming', 'kangentic'),
    ]);
    expect(() => liveDataFolders({})).toThrow(/cannot tell/);
  });

  it('refuses a packaged app that could update itself', () => {
    const executable = path.join(folder, 'app.exe');
    expect(() => refuseUpdatingPackage(executable, { autoUpdate: true })).toThrow(/autoUpdate/);
    expect(() => refuseUpdatingPackage(executable, { autoUpdate: false })).not.toThrow();
    fs.mkdirSync(path.join(folder, 'resources'));
    fs.writeFileSync(path.join(folder, 'resources', 'app-update.yml'), 'provider: github');
    expect(() => refuseUpdatingPackage(executable, { autoUpdate: false })).toThrow(/app-update\.yml/);
  });
});
