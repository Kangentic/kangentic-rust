import { flushAllForTest, resetForTest } from '../../../../src/main/diagnostics/async-file-queue';
import type { EventLoopLagReport, LagRecord } from '../../../../src/main/diagnostics/event-loop-lag';
import { evaluateDiagnosticsBudget } from '../../../../src/devtools/main/diagnostics-budget';
import { LagJournal, type LagJournalLaunchFacts, lagJournalDirectory, launchIdOf } from '../../../../src/devtools/main/lag-journal';
import { isJournalLine, listLaunches, pruneLaunches, resolveLaunchId } from '../../../../src/devtools/main/lag-journal-reader';
import { type StallProfileSummary, summarizeBusyProfile, summarizeProfile } from '../../../../src/devtools/main/stall-profiler';

const LAUNCH = Date.UTC(2026, 10, 24, 4, 0, 0);
const at = (offsetMs: number): string => new Date(LAUNCH + offsetMs).toISOString();

const FACTS: LagJournalLaunchFacts = {
  versions: { kangentic: '0.74.0', electron: '45.4.1', node: '24.22.3', chrome: '156.0.0.0' },
  platform: 'win32',
  arch: 'x64',
  ephemeralPreview: false,
  diagnostics: { stallProfiler: true, recordIpcTraffic: false },
};

const stall = (detectedAt: string, maxDelayMs: number): StallProfileSummary => ({
  detectedAt,
  maxDelayMs,
  slowSpans: [{ label: 'db:transaction', ms: 64 }],
  stalledChecks: 1,
  longestBusyRunMs: maxDelayMs === 143 ? 142.3 : null,
  topFrames: [{ functionName: 'parse', location: 'build/index.js:1200', selfMs: 96.9 }],
  heaviestStack: ['dispatch build/index.js:10', 'parse build/index.js:1200'],
  profileMs: 21_000,
  saveMs: 0.4,
  summaryMs: 2.1,
  file: null,
});

const longFrame = (offsetMs: number) => ({
  at: at(offsetMs), durationMs: 180, blockingMs: 130, renderMs: 12, styleLayoutMs: 9,
  scripts: [{ sourceURL: 'http://localhost/a.tsx', sourceFunctionName: 'onClick', invokerType: 'event-listener', invoker: 'DIV#root.onclick', durationMs: 90, forcedLayoutMs: 4 }],
});

/** One call of the journal, at `now` milliseconds after the launch. */
type Step = { now: number } & (
  | { launch: LagJournalLaunchFacts }
  | { backfill: Pick<EventLoopLagReport, 'recentSpikes' | 'recentSlowSyncWork' | 'recentRelayedSlowSyncWork' | 'recentDelayWindows'> }
  | { lag: LagRecord; from: string | null }
  | { stall: StallProfileSummary }
  | { startup: Array<{ label: string; elapsedMs: number }> }
  | { renderer: Parameters<LagJournal['recordRenderer']>[0] }
  | { exit: string }
);

/** Runs the steps, each written before the next, and leaves the files. `null` keeps the original's own limits. */
async function writeJournal(maxRunFileBytes: number | null, steps: Step[]): Promise<string> {
  resetForTest();
  let now = 0;
  const journal = new LagJournal({
    directory: '/config/logs/lag', launchStartedAtMs: LAUNCH, pid: 4242, now: () => LAUNCH + now, ...(maxRunFileBytes === null ? {} : { launchWindowMs: 10_000, maxRunFileBytes }),
  });
  for (const step of steps) {
    now = step.now;
    if ('launch' in step) journal.recordLaunch(step.launch);
    else if ('backfill' in step) journal.backfill(step.backfill as EventLoopLagReport);
    else if ('lag' in step) journal.recordLag(step.lag, step.from);
    else if ('stall' in step) journal.recordStall(step.stall);
    else if ('startup' in step) journal.recordStartup(step.startup);
    else if ('renderer' in step) journal.recordRenderer(step.renderer);
    else journal.recordExit(step.exit);
    await flushAllForTest();
  }
  return journal.launchId;
}

const quiet = { kind: 'window' as const, at: at(9_000), maxMs: 17, p99Ms: 16.2, meanMs: 13.9 };
const spike = (lagMs: number): LagRecord => ({ kind: 'spike', at: at(11_000), lagMs });
const span = (label: string, relayed: boolean): LagRecord => ({ kind: 'span', relayed, at: at(3_000), label, ms: 64 });

const DIRECTORY = '/config/logs/lag';
const FOLDER = {
  '/config/logs/lag/2026-11-24T04-00-00-000Z-4242.launch.jsonl': 'four',
  '/config/logs/lag/2026-11-24T04-00-00-000Z-4242.jsonl': 'seven77',
  '/config/logs/lag/2026-11-24T04-00-00-000Z-4242.jsonl.1': 'x',
  '/config/logs/lag/2026-11-24T03-00-00-000Z-9.launch.jsonl': 'é',
  '/config/logs/lag/2026-11-23T03-00-00-120Z-77.jsonl.1': '',
  '/config/logs/lag/2026-11-23T03-00-00-120Z-x.jsonl': 'no pid',
  '/config/logs/lag/terminal-trace.jsonl': 'other',
  '/config/logs/lag/notes.txt': 'other',
};
const CURRENT = '2026-11-24T04-00-00-000Z-4242';

const cost = (count: number, totalMs: number, maxMs: number) => ({
  count, totalMs, maxMs, atLeastMs: Object.fromEntries([4, 8, 16, 32, 64, 128, 256].map((edge) => [String(edge), maxMs >= edge ? 1 : 0])),
});
const HOUR = 3_600_000;
/** The part of a report the budget reads. */
const judged = (syncWorkByLabel: Record<string, ReturnType<typeof cost>>, recentDelayWindows: object[] = [], monitoringForMs: number | null = HOUR) =>
  ({ monitoringForMs, syncWorkByLabel, recentDelayWindows }) as unknown as EventLoopLagReport;
const marked = (maxMs: number, note?: string) => ({ at: '2026-11-24T04:27:10.000Z', maxMs, p99Ms: 16.4, meanMs: 6.2, ...(note === undefined ? {} : { note }) });

const frame = (functionName: string, url: string, lineNumber: number) => ({ functionName, scriptId: '1', url, lineNumber, columnNumber: 0 });
const NODES = [
  { id: 1, callFrame: frame('(root)', '', -1), children: [2, 3, 5, 6, 7] },
  { id: 2, callFrame: frame('(idle)', '', -1) },
  { id: 3, callFrame: frame('dispatch', 'file:///app/main/ipc/router.js', 9), children: [4] },
  { id: 4, callFrame: frame('parseTranscript', 'C:\\app\\agent\\transcript-parser.js', 41), children: [8] },
  { id: 5, callFrame: frame('startCpuProfile', 'node:v8', 196) },
  { id: 6, callFrame: frame('', '', 0) },
  { id: 7, callFrame: frame('(garbage collector)', '', -1) },
  { id: 8, callFrame: frame('dispatch', 'file:///app/main/ipc/router.js', 9) },
];
const profileOf = (samples: number[], timeDeltas = samples.map(() => 1000)) =>
  ({ nodes: NODES, startTime: 0, endTime: 0, samples, timeDeltas });
/** Twenty functions under each other, each a little faster than the last. */
const deep = {
  nodes: [
    { id: 1, callFrame: frame('(root)', '', -1), children: [2] },
    ...Array.from({ length: 20 }, (_, index) => ({ id: index + 2, callFrame: frame(`f${index}`, `file:///app/f${index}.js`, index), children: index < 19 ? [index + 3] : [] })),
  ],
  startTime: 0,
  endTime: 0,
  samples: Array.from({ length: 20 }, (_, index) => index + 2),
  timeDeltas: Array.from({ length: 20 }, (_, index) => 1000 + index * 137),
};
const PROFILES = [
  profileOf([2, 2, 4, 4, 4, 3, 2, 4, 2]),
  profileOf([3, 3, 3, 2, 2, 2, 2, 4, 4, 2]),
  profileOf([5, 5, 5, 4, 4, 2]),
  profileOf([4, 3, 4]),
  profileOf([2, 2, 2]),
  profileOf([2, 4, 8, 3, 2]),
  profileOf([6, 7, 7, 1, 99, 2]),
  profileOf([2, 4, 4, 2, 3, 3], [1000, 333, 334]),
  profileOf([]),
  { nodes: NODES, startTime: 0, endTime: 0 },
  deep,
];

export default {
  'write-journal': {
    call: writeJournal,
    files: { '/config/index.db': '' },
    inputs: [
      [8_388_608, [
        { now: 100, launch: FACTS },
        { now: 200, backfill: {
          recentSpikes: [{ at: at(300), lagMs: 210 }],
          recentSlowSyncWork: [{ at: at(310), label: 'pty-host:not-relayed', ms: 205 }],
          recentRelayedSlowSyncWork: [{ at: at(400), label: 'pty-host:pty:spawn', ms: 23 }, { at: at(400), label: 'worker:index', ms: 24 }, { at: at(400), label: 'other', ms: 25 }],
          recentDelayWindows: [{ at: at(900), maxMs: 17, p99Ms: 16.2, meanMs: 13.9 }],
        } },
        { now: 300, startup: [{ label: 'process_start', elapsedMs: 0 }, { label: 'window_ready', elapsedMs: 3850.25 }] },
        ...[null, '', 'pty-host', 'worker', 'renderer', 'host'].flatMap((from) => [
          { now: 400, lag: spike(95), from },
          { now: 400, lag: span('worker:index', true), from },
          { now: 400, lag: span('worker:index', false), from },
          { now: 400, lag: quiet, from },
        ]),
        { now: 9_999, exit: 'quit "now"\n' },
      ]],
      // The first minutes are over: a quiet window goes nowhere.
      [8_388_608, [
        { now: 10_000, lag: quiet, from: null },
        { now: 10_000, lag: { ...quiet, note: '' }, from: null },
        { now: 10_000, lag: { ...quiet, maxMs: 24.9 }, from: null },
        { now: 10_000, lag: { ...quiet, maxMs: 25 }, from: null },
        { now: 10_000, lag: { ...quiet, note: 'stall-profiler' }, from: 'worker' },
        { now: 10_000, stall: stall(at(10_001), 143) },
        { now: 10_000, stall: { ...stall(at(10_002), 80), file: 'C:\\Users\\dev\\main.cpuprofile' } },
      ]],
      // Frames that were handed over before.
      [8_388_608, [
        { now: 1, renderer: { spikes: [{ at: at(5_000), lagMs: 120 }], longFrames: [longFrame(5_000)] } },
        { now: 2, renderer: { spikes: [], longFrames: [longFrame(5_000), longFrame(4_000)] } },
        { now: 3, renderer: { spikes: [], longFrames: [longFrame(6_000), { ...longFrame(7_000), scripts: [] }] } },
      ]],
      // The file turns over.
      [200, [100, 200, 300, 400].map((lagMs) => ({ now: 20_000, lag: spike(lagMs), from: null }))],
      [null, [299_999, 300_000].map((now) => ({ now, lag: quiet, from: null }))],
    ] as Array<[number | null, Step[]]>,
  },
  'launch-id-of': { call: launchIdOf, inputs: [[LAUNCH, 4242], [LAUNCH + 123, 1]] },
  'lag-journal-directory': { call: lagJournalDirectory, platform: 'win32', inputs: [['C:\\Users\\dev\\kangentic']] },
  'is-journal-line': {
    // JSON.parse gives no undefined, so a missing member is left out.
    call: (text: string): boolean => isJournalLine(JSON.parse(text)),
    inputs: [
      ...['launch', 'startup', 'spike', 'span', 'window', 'stall', 'long-frame', 'exit', 'future'].flatMap((type) => [
        { type, at: 't' }, { type }, { type, at: 5 },
      ]),
      { type: 'launch', at: 't', versions: {} }, { type: 'launch', at: 't', versions: [] }, { type: 'launch', at: 't', versions: null }, { type: 'launch', at: 't', versions: 'x' },
      { type: 'startup', at: 't', marks: [] }, { type: 'startup', at: 't', marks: {} },
      { type: 'spike', at: 't', lagMs: 1 }, { type: 'spike', at: 't', lagMs: '1' },
      { type: 'span', at: 't', label: 'x', ms: 1 }, { type: 'span', at: 't', label: 'x' }, { type: 'span', at: 't', ms: 1 },
      { type: 'window', at: 't', maxMs: 1.5 }, { type: 'window', at: 't', maxMs: null },
      { type: 'stall', at: 't', summary: {} }, { type: 'stall', at: 't', summary: null },
      { type: 'long-frame', at: 't', frame: {} }, { type: 'long-frame', at: 't', frame: 1 },
      { type: 'exit', at: 't', reason: '' }, { type: 'exit', at: 't', reason: null },
      { type: 5, at: 't' }, [], [1], null, 5, 'text', {},
    ].map((line) => [JSON.stringify(line)]),
  },
  'list-launches': {
    call: listLaunches,
    files: (directory: string) => (directory === DIRECTORY ? FOLDER : { '/config/index.db': '' }),
    inputs: [[DIRECTORY, null], [DIRECTORY, CURRENT], [DIRECTORY, '2026-01-01T00-00-00-000Z-1'], ['/config/none', null]],
  },
  'resolve-launch-id': {
    call: resolveLaunchId,
    files: FOLDER,
    inputs: ['current', 'previous', '2026-11-23T03-00-00-120Z-77', '2020-01-01T00-00-00-000Z-1', '']
      .flatMap((selector) => [[DIRECTORY, selector, CURRENT], [DIRECTORY, selector, null]]),
  },
  'prune-launches': {
    call: pruneLaunches,
    files: FOLDER,
    inputs: [[DIRECTORY, 2], [DIRECTORY, 1], [DIRECTORY, 0], [DIRECTORY, 9], [DIRECTORY], ['/none', 1]],
  },
  'summarize-profile': {
    call: (profile: Parameters<typeof summarizeProfile>[0], tailMs: number | null) => summarizeProfile(profile, tailMs ?? undefined),
    inputs: PROFILES.flatMap((profile) => [[profile, null], [profile, 4], [profile, 0], [profile, 100]]),
  },
  'summarize-busy-profile': {
    call: summarizeBusyProfile,
    inputs: PROFILES.flatMap((profile) => [[profile, 15], [profile, 1]]),
  },
  'evaluate-diagnostics-budget': {
    call: evaluateDiagnosticsBudget,
    inputs: [
      [judged({}), []],
      [judged({
        'diag:stall-profiler:roll': cost(240, 96, 2),
        'diag:stall-profiler:save': cost(8, 6, 1),
        'diag:ipc-record': cost(40_000, 400, 3),
        'db:transaction': cost(6_548, 11_573, 2_116),
        'diag:': cost(1, 400, 1),
      }), []],
      [judged({ 'diag:stall-profiler:save': cost(28, 5_600, 258), 'diag:a:b:c': cost(2, 16, 16) }), []],
      [judged({ 'diag:stall-profiler:start': cost(1, 212, 212) }), []],
      [judged({ 'diag:log-persist': cost(900_000, 4_000, 2) }), []],
      // Exactly at the share, and a run just short of long enough to judge.
      [judged({ 'diag:log-persist': cost(900_000, 3_600, 2) }), []],
      [judged({ 'diag:spawn-caller': cost(185, 4_000, 1) }, [], 599_999), []],
      [judged({ 'diag:spawn-caller': cost(185, 4_000, 1) }, [], 600_000), []],
      [judged({ 'diag:lag-journal': cost(3, 1, 1) }, [], null), []],
      [judged({ 'diag:lag-journal': cost(3, 1, 1) }, [], 0), []],
      ...[
        [stall('2026-11-24T04:27:03.345Z', 218.1)],
        [stall('2026-11-24T04:27:03.345Z', 26.8)],
        [stall('2026-11-24T04:27:03.345Z', 75)],
        [stall('2026-11-24T04:26:55.000Z', 300)],
        [stall('2026-11-24T04:26:54.999Z', 300)],
        [stall('2026-11-24T04:27:10.000Z', 300)],
        [stall('2026-11-24T04:27:10.001Z', 300)],
        [stall('2026-11-24T04:26:00.000Z', 300), stall('2026-11-24T04:27:11.000Z', 300)],
        // Out of order.
        [stall('2026-11-24T04:27:03.345Z', 90), stall('2026-11-24T04:27:09.000Z', 200), stall('2026-11-24T04:27:01.000Z', 300)],
        [],
      ].map((stalls) => [judged({}, [marked(197, 'stall-profiler')]), stalls]),
      [judged({}, [marked(16.8, 'stall-profiler'), marked(75, 'stall-profiler'), marked(300, 'scroll-latency'), marked(300)]), [stall('2026-11-24T04:20:00.000Z', 90)]],
    ],
  },
};
