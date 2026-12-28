// The record of a GPU process that dies, the readings of the computer's memory, and the census of who holds it.
import fs from 'node:fs';
import {
  bucketCensus,
  bucketCensusBytes,
  bucketCensusCount,
  censusDetailLines,
  censusLine,
  createHostMemoryCensusSendRecord,
  type CensusTaskStanding,
} from '../../../../src/main/diagnostics/host-memory-census';
import {
  buildGpuProcessContext,
  clearGpuEscalation,
  gpuEndedPreviousRun,
  isEscalationFromCurrentRun,
  readPendingGpuEscalation,
  recordGpuModeObservation,
  recordGpuProcessGone,
  resetGpuHealthForTests,
  resolveWebglAvailability,
  shouldReportEscalation,
  summarizeGpuFaults,
  type EscalationReportContext,
  type GpuReportFacts,
} from '../../../../src/main/diagnostics/gpu-health';
import {
  createLowMemorySpellState,
  memoryHeadroom,
  parseMacFreePercent,
  pressureThreshold,
  recoveryLine,
  sampleHostMemory,
  simulateLowMemorySample,
  trackLowMemorySpell,
  type MemoryHeadroom,
} from '../../../../src/main/diagnostics/host-memory';
import type { LinuxProcessSnapshot } from '../../../../src/main/diagnostics/linux-gpu-zygote';
import type { HostMemoryCensusResult } from '../../../../src/main/pty/process-tag/memory-census';
import type { HostMemorySample } from '../../../../src/shared/types';

const FOLDER = '/config/kangentic';
const GPU_FILE = `${FOLDER}/gpu-health.json`;
const CENSUS_FILE = `${FOLDER}/host-memory-census.json`;
const NOW = '2026-11-24T04:00:00.000Z';
const START = Date.parse(NOW);
const files = { [`${FOLDER}/kept`]: '' };

type Status = Record<string, string>;
/** `status: null` cannot be read. `at` is in ms from the start, and `times` repeats a step every `every` ms. */
export type GpuStep = { at: number; status: Status | null; times?: number; every?: number } & (
  | { do: 'gone'; reason: string; code: number | null; quit?: boolean }
  | { do: 'mode'; linux?: LinuxProcessSnapshot | null }
);

const textOf = (path: string): string | null => (fs.existsSync(path) ? fs.readFileSync(path, 'utf-8') : null);

function gpuRun(steps: GpuStep[]): Array<string | null> {
  resetGpuHealthForTests();
  fs.rmSync(GPU_FILE, { force: true });
  return steps.map((step) => {
    for (let index = 0; index < (step.times ?? 1); index += 1) {
      const options = {
        now: () => START + step.at + index * (step.every ?? 0),
        getFeatureStatus: (): Status => {
          if (step.status === null) throw new Error('not ready');
          return step.status;
        },
      };
      if (step.do === 'gone') {
        recordGpuProcessGone(GPU_FILE, step.reason, step.code, '0.74.0', { ...options, quitBegun: step.quit });
      } else {
        const { linux } = step;
        recordGpuModeObservation(GPU_FILE, '0.74.0', { ...options, ...(linux ? { readLinuxProcessSnapshot: () => linux } : {}) });
      }
    }
    return textOf(GPU_FILE);
  });
}

const hardware: Status = { gpu_compositing: 'enabled', webgl: 'enabled', rasterization: 'enabled_force' };
const software: Status = { webgl: 'unavailable_software', gpu_compositing: 'disabled_software', rasterization: 'disabled_software' };
const off: Status = { gpu_compositing: 'unavailable_off' };
const dead: LinuxProcessSnapshot = { zygote: 'dead', schedulingEntities: 812, maxUserProcesses: '31000' };
const alive: LinuxProcessSnapshot = { zygote: 'alive', schedulingEntities: null, maxUserProcesses: null };
const minute = 60_000;

const gpuRuns: GpuStep[][] = [
  [
    { do: 'gone', at: 0, reason: 'crashed', code: -2147483645, status: hardware },
    { do: 'gone', at: 10, reason: 'killed', code: 1, status: null },
    { do: 'gone', at: 20, reason: 'abnormal-exit', code: null, status: software, quit: true },
    { do: 'gone', at: 5 * minute + 19, reason: 'oom', code: 0, status: {} },
    { do: 'gone', at: 10 * minute + 19, reason: 'launch-failed', code: 18, status: off },
  ],
  [{ do: 'gone', at: 0, reason: 'crashed', code: 5, status: hardware, times: 27, every: 1000 }],
  [
    { do: 'mode', at: 0, status: software },
    { do: 'mode', at: 1, status: hardware },
    { do: 'mode', at: 2, status: software },
    { do: 'mode', at: 3, status: { ...software } },
    { do: 'mode', at: 4, status: { ...software, webgl: 'disabled_off' } },
    { do: 'mode', at: 5, status: { gpu_compositing: 'something_new' } },
    { do: 'mode', at: 6, status: null },
    { do: 'mode', at: 7, status: {} },
    { do: 'mode', at: 8, status: hardware },
    { do: 'mode', at: 9, status: software, linux: alive },
    { do: 'gone', at: 10, reason: 'crashed', code: 7, status: off },
    { do: 'mode', at: 6 * minute, status: off },
    { do: 'gone', at: 7 * minute, reason: 'killed', code: 9, status: off },
  ],
  [
    { do: 'mode', at: 0, status: software, linux: alive },
    { do: 'mode', at: 1, status: software, linux: dead },
    { do: 'mode', at: 2, status: software, linux: dead },
  ],
  Array.from({ length: 12 }, (_, index): GpuStep[] => [
    { do: 'mode', at: index * 10, status: hardware },
    { do: 'mode', at: index * 10 + 5, status: software },
  ]).flat(),
  [
    { do: 'mode', at: 0, status: hardware },
    { do: 'mode', at: 1, status: software },
    // The same status in another order is no change.
    { do: 'mode', at: 2, status: Object.fromEntries(Object.entries(software).reverse()) },
  ],
];

const at = (ms: number): string => new Date(START + ms).toISOString();
const record = (change: Record<string, unknown>) => ({
  reason: 'crashed', exitCode: 5, count: 3, firstAt: at(0), lastAt: at(minute), appVersion: '0.73.0', featureStatus: hardware, deaths: [], modeChanges: [], ...change,
});
const death = (change: Record<string, unknown>) => ({ reason: 'crashed', exitCode: 5, at: at(minute), compositing: 'enabled', webgl: 'enabled', ...change });
const change = (ms: number, more: Record<string, unknown> = {}) => ({ at: at(ms), compositing: 'disabled_software', webgl: 'unavailable_software', ...more });

const odd: unknown[] = [
  null,
  [],
  'text',
  {},
  record({}),
  record({ reason: 5 }),
  record({ count: '3' }),
  record({ firstAt: undefined }),
  record({ lastAt: null }),
  record({ appVersion: 74 }),
  record({ exitCode: '5', featureStatus: ['a'], deaths: 'none', modeChanges: { at: at(0) } }),
  record({ exitCode: undefined, featureStatus: null, deaths: undefined, modeChanges: undefined, extra: true }),
  record({
    deaths: [null, 'text', [], {}, { reason: 'crashed' }, { reason: 'oom', at: 'whenever', exitCode: 'x', compositing: 1, quitBegun: 'yes' }, death({ quitBegun: true }), death({ quitBegun: false })],
    modeChanges: [null, 5, {}, { at: 'whenever' }, change(0, { linux: [] }), change(0, { linux: {} }), change(0, { linux: { zygote: 'gone', schedulingEntities: '5', maxUserProcesses: 5 } }), change(0, { linux: dead })],
  }),
];

const records: unknown[] = [
  record({}),
  record({ count: 2 }),
  record({ count: 0 }),
  record({ count: 5, lastAt: 'whenever' }),
  record({ deaths: [death({}), death({ at: at(0) }), death({ exitCode: null, at: 'whenever' })] }),
  record({ deaths: [death({}), death({ quitBegun: true }), death({ reason: 'killed' })] }),
  record({ deaths: [0xc000026b, 0xc000026b - 2 ** 32, 0x40010004, 0xc000013a, 0xc000013a - 2 ** 32, 0xc0000005 - 2 ** 32].map((exitCode) => death({ exitCode })) }),
  record({ deaths: ['crashed', 'abnormal-exit', 'launch-failed', 'integrity-failure', 'oom', 'memory-eviction'].map((reason, index) => death({ reason, at: at(index) })) }),
  record({ count: 0, reason: 'hardware-fallback', exitCode: null, modeChanges: [change(minute)] }),
  record({ count: 0, modeChanges: [change(0, { linux: dead }), change(5, { linux: alive })] }),
  record({ deaths: [death({ reason: 'killed', at: at(1000) })], modeChanges: [change(6000)] }),
  record({ deaths: [death({ reason: 'killed', at: at(1000) })], modeChanges: [change(6001)] }),
  record({ deaths: [death({ reason: 'killed', at: at(1000) })], modeChanges: [change(999), change(1000), { at: 'whenever' }] }),
];

const contexts: EscalationReportContext[] = [
  { previousRunExit: 'abrupt', lastKnownAliveAt: at(minute + 90_000) },
  { previousRunExit: 'abrupt', lastKnownAliveAt: at(minute + 90_001) },
  { previousRunExit: 'abrupt', lastKnownAliveAt: null },
  { previousRunExit: 'abrupt', lastKnownAliveAt: 'whenever' },
  { previousRunExit: 'clean', lastKnownAliveAt: at(0) },
  { previousRunExit: null, lastKnownAliveAt: at(0) },
];

const info = {
  gpuDevice: [
    { active: true, vendorId: 4318, deviceId: 9348, driverVersion: '32.0.15', driverVendor: 'NVIDIA' },
    { active: false, vendorId: 0x10000, deviceId: 0, driverVersion: 5 },
    { vendorId: '4318' },
    null,
    { vendorId: 1 },
  ],
  machineModelName: '',
  auxAttributes: { glRenderer: 'ANGLE', glVersion: null, isSoftwareRendering: false, other: 'dropped' },
};
const facts: GpuReportFacts[] = [
  { featureStatusOnReport: software, previousRunExit: 'abrupt', gpuInfoOnReport: info, killedTheLastRun: true, softwareRenderingEngaged: false },
  { featureStatusOnReport: {}, previousRunExit: null, gpuInfoOnReport: null, killedTheLastRun: false, softwareRenderingEngaged: true },
  { featureStatusOnReport: {}, previousRunExit: 'clean', gpuInfoOnReport: { gpuDevice: 'none', auxAttributes: null, machineModelVersion: '16,1' }, killedTheLastRun: false, softwareRenderingEngaged: true },
];

const readRecord = (text: string) => {
  fs.writeFileSync(GPU_FILE, text);
  return readPendingGpuEscalation(GPU_FILE);
};

const KB = 1024;
const GB = KB * KB * KB;
type Counters = ReturnType<typeof process.getSystemMemoryInfo>;
function sampleOn(counters: Counters, level: number | null, percent: string, privateKilobytes: Array<number | undefined>, sessions: number | null) {
  Object.assign(process, { getSystemMemoryInfo: () => counters });
  const sample = sampleHostMemory({
    memoryPressureLevel: level,
    memoryFreePercent: parseMacFreePercent(percent),
    appMetrics: () => privateKilobytes.map((privateBytes) => ({ memory: { privateBytes } })),
    liveSessionCount: () => sessions,
  });
  return { sample, headroom: memoryHeadroom(sample), low: simulateLowMemorySample(sample) };
}
const sampleInputs: Array<Parameters<typeof sampleOn>> = [
  [{ total: 16_000_000, free: 4_000_000, available: 9_000_000, swapTotal: 24_000_000, swapFree: 1_500_000 } as Counters, 1, '88', [100, undefined, 250], 3],
  [{ total: 16_000_000, free: 4_000_000 } as Counters, 2, '7', [undefined], null],
  [{ total: 0, free: 0, available: 0, swapTotal: 0, swapFree: 0 } as Counters, 2, '100', [], 0],
  [{ total: 8_000_000, free: 1, available: 5, swapTotal: 0, swapFree: 0 } as Counters, 4, '101', [0], 1],
  [{ total: 8_000_000, free: 1 } as Counters, 3, '50', [1.5], 1],
  [{ total: 8_000_000, free: 1 } as Counters, null, '', [1], 1],
  [{ total: 8_000_000, free: 1 } as Counters, 2, '', [1], 1],
  [{ total: 8_000_000, free: 1 } as Counters, null, '3', [1], 1],
  [{ total: 16_000_000, free: 4_000_000, available: 9_000_000, swapTotal: 0, swapFree: 0 } as Counters, null, '', [1], 1],
];
const samples = (platform: string) => ({ call: sampleOn, platform, now: NOW, inputs: sampleInputs });

const bytes = (remainingGb: number, limitGb = 64): MemoryHeadroom => ({ kind: 'bytes', remainingBytes: remainingGb * GB, limitBytes: limitGb * GB });
const level = (low: boolean): MemoryHeadroom => ({ kind: 'level', low });
type Reading = [atMs: number, headroom: MemoryHeadroom | null];
function spellRun(readings: Reading[]): Array<string | null> {
  const state = createLowMemorySpellState();
  return readings.map(([atMs, headroom]) => trackLowMemorySpell(headroom, state, atMs));
}
const spellRuns: Reading[][] = [
  [[0, bytes(30)], [1, bytes(2)], [2, bytes(1.999)], [3, bytes(3.9)], [4, null], [90_000, bytes(4)], [90_001, bytes(3)]],
  [[0, bytes(0.25)], [minute, bytes(0.15)], [2.5 * minute, bytes(2.25, 70)], [3.5 * minute, bytes(9, 72.25)]],
  [[0, bytes(1)], [10, bytes(9)], [20, bytes(1.05)], [150_020, bytes(9)]],
  [[0, level(false)], [1, level(true)], [2, level(true)], [3 * minute, level(false)]],
  [[0, level(true)], [minute, bytes(1)], [2 * minute, bytes(1.5, 80)], [3 * minute, bytes(8, 80)]],
  [[0, bytes(0.39, 8)], [1, bytes(0.7, 8)], [2, level(false)]],
  [[0, level(true)], [1, bytes(8)]],
];

const none = { bytes: 0, count: 0 };
const sum = (gigabytes: number, count: number) => ({ bytes: Math.round(gigabytes * GB), count });
type Tagged = HostMemoryCensusResult['tagged'][number];
const tagged = (taskId: string, hasLiveSession: boolean, gigabytes: number, count: number, more: Partial<Tagged> = {}): Tagged => ({
  taskId, hasLiveSession, ...sum(gigabytes, count),
  earlierSession: none, parentGone: none, earlierAgent: none, earlierUnlabeled: none, parentGoneRepeated: none, parentGoneUnlabeled: none, detail: [],
  ...more,
});
const census = (more: Partial<HostMemoryCensusResult>): HostMemoryCensusResult => ({
  supported: true, failed: false, kangentic: none, livePty: none, kangenticChildren: none, tagged: [], otherSameUser: none, unmeasuredCount: 0, ...more,
});
const detail = (label: string, megabytes: number, predatesSession: boolean | null, linkBroken: boolean) => ({ label, bytes: Math.round(megabytes * KB * KB), predatesSession, linkBroken });

/** A task whose id starts with `done` is in Done, and one with `gone` is on no board. */
const standingOf = (taskId: string): CensusTaskStanding => {
  if (taskId.startsWith('done')) return 'terminal';
  return taskId.startsWith('gone') ? 'unknown' : 'mid_board';
};
const censuses: HostMemoryCensusResult[] = [
  census({}),
  census({ failed: true, unmeasuredCount: 7 }),
  census({
    kangentic: sum(1.2, 11), livePty: sum(9, 63), kangenticChildren: sum(0.3, 2), otherSameUser: sum(33, 240), unmeasuredCount: 100,
    tagged: [
      tagged('gone-aaaa-1', false, 0.1, 1, { detail: [detail('node.exe', 102.5, null, true)] }),
      tagged('live-aaaa-1', true, 0.7, 4, {
        earlierSession: sum(0.6, 3), parentGone: sum(0.1, 1), earlierAgent: sum(0.5, 1), earlierUnlabeled: sum(0.1, 2), parentGoneRepeated: sum(0.05, 1), parentGoneUnlabeled: sum(0.02, 1),
        detail: [detail('vite', 400, true, false), detail('esbuild', 300.4, false, true), detail('other', 0.4, null, false)],
      }),
      tagged('live-bbbb-2', true, 1.5, 16, { earlierSession: sum(1.5, 16), detail: [detail('node.exe', 1536, true, true)] }),
      tagged('idle-aaaa-1', false, 2, 5, { detail: [detail('vite', 2048, null, false)] }),
      tagged('done-aaaa-1', true, 4, 20, { earlierSession: sum(4, 20), detail: [detail('vite', 4096, true, false)] }),
      tagged('done-bbbb-2', false, 4, 1, { detail: [detail('tsc', 4096, null, false)] }),
      tagged('done-cccc-3', false, 5, 1),
    ],
  }),
];

/** The first `markSent` is `undefined` when nothing was sent. */
function sendRecord(text: string | null, asked: number, sentAt: number | null, askedAgain: number): unknown[] {
  if (text === null) fs.rmSync(CENSUS_FILE, { force: true });
  else fs.writeFileSync(CENSUS_FILE, text);
  const sent = createHostMemoryCensusSendRecord(CENSUS_FILE);
  const first = sent.isDue(START + asked);
  if (sentAt !== null) sent.markSent(START + sentAt);
  return [first, sent.isDue(START + askedAgain), textOf(CENSUS_FILE)];
}
const week = 7 * 24 * 60 * minute;
const sentAtStart = JSON.stringify({ lastSentAt: NOW });

export default {
  'gpu-run': { call: gpuRun, files, inputs: gpuRuns.map((steps) => [steps]) },
  'gpu-record-read': {
    call: readRecord,
    files,
    inputs: [...odd.map((value) => [JSON.stringify(value)]), [''], ['{"reason":'], ['{"reason":"a","count":1e999,"firstAt":"","lastAt":"","appVersion":""}']],
  },
  'gpu-record-judged': {
    call: (text: string, context: EscalationReportContext, processStart: string) => {
      const read = readRecord(text);
      if (read === null) return null;
      return {
        faults: summarizeGpuFaults(read),
        ended: gpuEndedPreviousRun(read, context),
        reported: shouldReportEscalation(read, context),
        own: isEscalationFromCurrentRun(read, processStart),
      };
    },
    files,
    inputs: records.flatMap((value) => contexts.map((context, index) => [JSON.stringify(value), context, [at(minute), at(minute + 1), 'whenever'][index % 3]])),
  },
  'gpu-process-context': {
    call: (text: string, more: GpuReportFacts) => {
      const read = readRecord(text);
      return read === null ? null : buildGpuProcessContext(read, more);
    },
    files,
    inputs: [records[9], odd[12], records[6]].flatMap((value) => facts.map((more) => [JSON.stringify(value), more])),
  },
  'gpu-record-clear': {
    call: (text: string | null, lastAt: string | null) => {
      if (text === null) fs.rmSync(GPU_FILE, { force: true });
      else fs.writeFileSync(GPU_FILE, text);
      clearGpuEscalation(GPU_FILE, lastAt === null ? {} : { onlyIfLastAt: lastAt });
      return textOf(GPU_FILE) !== null;
    },
    files,
    inputs: [[null, null], [JSON.stringify(record({})), null], [JSON.stringify(record({})), at(minute)], [JSON.stringify(record({})), at(0)], ['broken', at(0)]],
  },
  'webgl-availability': {
    call: (webgl: string | null) => resolveWebglAvailability(webgl === null ? {} : { webgl }),
    inputs: [null, 'enabled', 'enabled_readback', 'disabled_off', 'disabled_off_ok', 'unavailable_off', 'unavailable_off_ok', 'unavailable_software', 'disabled_software', ''].map((status) => [status]),
  },
  'host-memory-windows': samples('win32'),
  'host-memory-linux': samples('linux'),
  'host-memory-macos': samples('darwin'),
  'host-memory-lines': { call: (limit: number) => [pressureThreshold(limit), recoveryLine(limit)], inputs: [0, 8 * GB, 40 * GB, 41 * GB, 96_432_717_824].map((limit) => [limit]) },
  'low-memory-spells': { call: spellRun, inputs: spellRuns.map((readings) => [readings]) },
  'census-buckets': {
    call: (value: number) => [bucketCensusBytes(value * GB), bucketCensusCount(value)],
    inputs: [0, 0.4, 0.5, 1, 2, 4, 5, 8, 16, 19, 20, 32, 99, 100].map((value) => [value]),
  },
  'census-words': {
    call: (result: HostMemoryCensusResult) => {
      const tags = bucketCensus(result, standingOf);
      return { tags, line: censusLine(tags), details: censusDetailLines(result, standingOf) };
    },
    inputs: censuses.map((result) => [result]),
  },
  'census-send-record': {
    call: sendRecord,
    files,
    inputs: [
      [null, 0, 0, week - 1],
      [null, 0, 0, week],
      [null, 0, null, 1],
      [sentAtStart, week - 1, null, week],
      [sentAtStart, -1, null, 0],
      ['{"lastSentAt":5}', 0, null, 0],
      ['{"lastSentAt":"whenever"}', 0, null, 0],
      ['null', 0, null, 0],
      ['[]', 0, null, 0],
      ['broken', 0, null, 0],
    ],
  },
} satisfies Record<string, unknown>;

export type { HostMemorySample };
