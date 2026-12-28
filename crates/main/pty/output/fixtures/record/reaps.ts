import * as reap from '../../../../../../src/main/pty/process-tag/tagged-reap';
import type { CensusLiveRoot, HostMemoryCensusRequest } from '../../../../../../src/main/pty/process-tag/memory-census';
import { ScanStepError, type LocalConnectionRead, type ProcessScan, type ScannedProcess } from '../../../../../../src/main/pty/process-tag/process-scan';
// What the original's own tests hand to these functions, and what their readers answered.
import censuses from './inputs/censuses.json';
import probes from './inputs/probes.json';
import reaps from './inputs/reaps.json';
import stops from './inputs/stops.json';
import { MAIN_PID, OTHER_TASK, PROJECT, TASK, TASKS, WORKTREE, later, randomConnections, randomProcesses, seeds } from './processes';
import { pick } from './random';

type Failure = { failed: string; code?: string | null; cause?: string | null };
type Next = (limit: number) => number;

/** One run: what is asked, and what the computer answers. The last answer of a list is given again. */
type Script<Request> = {
  request: Request;
  scans: Array<ProcessScan | Failure>;
  connections?: Array<LocalConnectionRead | Failure>;
  /** By `pid:start key`. */
  labels?: Record<string, string>;
  /** Kills that do not work, as `pid:strength`. */
  refused?: string[];
  notReady?: string;
  liveRoots?: CensusLiveRoot[];
  liveRootPids?: number[];
  /** What runs in a terminal at each scan, for one that opens or ends during a reap. */
  liveRootsByScan?: CensusLiveRoot[][];
  /** Only the census asks for it. `win32` when it is left out. */
  platform?: string;
  caseInsensitivePaths?: boolean;
};

const HOME = '/home/dev';

function answerOf<Answer>(answers: Array<Answer | Failure>, asked: number, otherwise: Answer): Answer {
  const answer = answers.length > 0 ? answers[Math.min(asked, answers.length - 1)] : otherwise;
  if (answer && typeof answer === 'object' && 'failed' in answer) {
    throw answer.code ? new ScanStepError(answer.code as never, answer.failed, (answer.cause ?? null) as never) : new Error(answer.failed);
  }
  return answer as Answer;
}

const pidsOf = (processes: readonly ScannedProcess[]) => processes.map((scanned) => scanned.pid).join(' ');

/** Runs the original on a script, and gives its answer and everything it did, in order. */
async function play<Request, Answer>(
  run: (request: Request, deps: reap.TaggedReaperDeps) => Promise<Answer>,
  script: Script<Request>,
): Promise<{ answer: Answer; calls: string[] }> {
  const calls: string[] = [];
  let scans = 0;
  let reads = 0;
  const roots = script.liveRoots ?? (script.liveRootPids ?? []).map((pid) => ({ pid, taskId: null }));
  const rootsNow = () => {
    const byScan = script.liveRootsByScan;
    return byScan ? byScan[Math.min(Math.max(scans, 1), byScan.length) - 1] : roots;
  };
  const deps: reap.TaggedReaperDeps = {
    reader: {
      async ready() {
        if (script.notReady !== undefined) throw new Error(script.notReady);
      },
      async scan(options) {
        calls.push(options?.readCommit ? 'scan with memory' : 'scan');
        scans += 1;
        return answerOf(script.scans, scans - 1, { processes: [], unreadableCount: 0 });
      },
      async kill(target, strength) {
        calls.push(`${strength} ${target.pid}:${target.startKey}`);
        return !script.refused?.includes(`${target.pid}:${strength}`);
      },
      async describe(targets) {
        calls.push(`describe ${pidsOf(targets)}`);
        return new Map(targets.flatMap((target) => {
          const label = script.labels?.[`${target.pid}:${target.startKey}`];
          return label === undefined ? [] : [[target.pid, label] as const];
        }));
      },
      async connections(listeners, clients) {
        calls.push(`connections ${pidsOf(listeners)} from ${pidsOf(clients)}`);
        reads += 1;
        return answerOf(script.connections ?? [], reads - 1, { pairs: [], listeningPids: [] });
      },
    },
    liveRootPids: () => rootsNow().map((root) => root.pid),
    liveRoots: () => rootsNow(),
    platform: (script.platform ?? 'win32') as NodeJS.Platform,
    wait: async (milliseconds) => { calls.push(`wait ${milliseconds}`); },
    caseInsensitivePaths: script.caseInsensitivePaths ?? false,
    homeDirectory: HOME,
    handledErrors: { report: (code, error) => { calls.push(`report ${code}: ${(error as Error).message}`); } },
  };
  return { answer: await run(script.request, deps), calls };
}

const tasks = TASKS.map(([taskId, scope]) => ({ taskId, directories: [...scope.directories], worktreePath: scope.worktreePath }));
const LABELS = ['claude', 'node (vite)', 'bash', 'chrome', 'node (server.js)'];

/** A computer that is looked at three times, and sometimes fails to answer. */
function randomScript<Request>(next: Next, request: Request, commit = false): Script<Request> {
  const first = randomProcesses(next, { commit });
  const second = later(next, first);
  const third = next(3) === 0 ? second : later(next, second);
  const failure = (code: string): Failure => pick(next, [{ failed: `${code} failed`, code, cause: pick(next, ['timeout', 'signal', null]) }, { failed: 'something else failed' }]);
  const scans: Array<ProcessScan | Failure> = [first, second, third].map((processes, index) => ({ processes, unreadableCount: index + next(3) }));
  if (next(8) === 0) scans[next(3)] = pick(next, [failure('process_list'), failure('window_list'), { processes: [], unreadableCount: 4 }]);
  const connections: Array<LocalConnectionRead | Failure> = [randomConnections(next, first), randomConnections(next, second)];
  if (next(10) === 0) connections[next(2)] = failure('connection_list');
  const everybody = [...first, ...second, ...third];
  return {
    request,
    scans,
    connections,
    labels: Object.fromEntries(everybody.filter(() => next(4) > 0).map((scanned) => [`${scanned.pid}:${scanned.startKey}`, pick(next, LABELS)])),
    refused: everybody.filter(() => next(12) === 0).map((scanned) => `${scanned.pid}:${pick(next, ['graceful', 'force'])}`),
    liveRoots: [{ pid: 1100, taskId: TASK }, { pid: 1200, taskId: null }],
  };
}

const running = (pid: number, ppid: number, fields: Partial<ScannedProcess> = {}): ScannedProcess =>
  ({ pid, ppid, startKey: `s${pid}`, startedAtMs: null, tagValue: TASK, workingDirectory: PROJECT, ...fields });
const main = running(MAIN_PID, 1, { tagValue: null });
const scanOf = (...processes: ScannedProcess[]): ProcessScan => ({ processes: [main, ...processes], unreadableCount: 0 });

/** The folders of the processes and of the task differ in their capitals only. */
const inCapitals = [running(2001, 1, { workingDirectory: PROJECT.toUpperCase() }), running(2002, 1, { workingDirectory: `${WORKTREE.toUpperCase()}/web` }), running(2003, 1)];
const capitals = <Request>(request: Request): Script<Request> => ({ request, scans: [scanOf(...inCapitals), scanOf(...inCapitals), scanOf()] });

/** A terminal opens between the first scan and the second, and another one ends. */
const opened = [running(2001, 777), running(1300, 777, { startKey: 'new' }), running(1301, 1300, { startKey: 'new' })];
const terminalOpens = (liveRootsByScan: CensusLiveRoot[][]): Script<reap.TaggedReapRequest> => ({
  request: { tasks, mainPid: MAIN_PID, stop: true },
  scans: [scanOf(running(2001, 777), running(1100, 777)), scanOf(...opened, running(1100, 777)), scanOf(...opened, running(1100, 777))],
  liveRootsByScan,
});
const terminal = (pid: number): CensusLiveRoot => ({ pid, taskId: TASK });

/** What outlives the reap has this many parents between it and what was reported. */
function deepSurvivor(parents: number, isReported: boolean): Script<reap.TaggedReapRequest> {
  const all = Array.from({ length: parents + 1 }, (_, index) => running(2001 + index, index === 0 ? 1 : 2000 + index));
  const first = isReported ? all : [running(9001, 1)];
  return { request: { tasks, mainPid: MAIN_PID, stop: true }, scans: [scanOf(...first), scanOf(...all), scanOf(all[parents])] };
}

/** The original's tests measure memory in parts of a byte. Windows does not. */
const wholeBytes = (script: Script<HostMemoryCensusRequest>): Script<HostMemoryCensusRequest> => ({
  ...script,
  scans: script.scans.map((scan) => ('failed' in scan ? scan : {
    ...scan,
    processes: scan.processes.map((scanned) => (typeof scanned.commitBytes === 'number' ? { ...scanned, commitBytes: Math.round(scanned.commitBytes) } : scanned)),
  })),
});

const oneTask = { tasks: tasks.slice(0, 1), mainPid: MAIN_PID };
const refusedFolders = [
  { ...oneTask, tasks: [{ taskId: 'not-a-task', directories: ['/home/dev/project'], worktreePath: null }], stop: true },
  { ...oneTask, tasks: [{ taskId: TASK, directories: [HOME, '/', 'relative'], worktreePath: '/home/dev/project' }], stop: true },
  { ...oneTask, tasks: [], stop: true },
  { ...oneTask, tasks: [{ taskId: TASK, directories: ['/home/dev/project'], worktreePath: HOME }, { taskId: TASK, directories: ['/home/dev/other'], worktreePath: '/home/dev/other/w' }, { taskId: TASK, directories: [HOME], worktreePath: '/home/dev/x' }], stop: true },
];

const entry = { taskId: TASK, pid: 63776, startKey: 'start-63776', label: 'cmd', place: 'project' };
const reasons = ['window', 'multiplexer', 'shared', 'outside', null];
const because = [
  null,
  ...['role', 'descendant', 'connection', 'children'].flatMap((basis) => [
    { basis, evidencePid: 118916, evidenceLabel: 'node (preview-trash-delete.js)' },
    { basis, evidencePid: 3001, evidenceLabel: null },
    { basis, evidencePid: null, evidenceLabel: null },
  ]),
];

export default {
  'reap-tagged-once': {
    platform: 'linux',
    call: (script: Script<reap.TaggedReapRequest>) => play(reap.reapTaggedOnce, script),
    inputs: [
      ...(reaps as unknown as Array<Script<reap.TaggedReapRequest>>),
      ...seeds(140, 60_000).map((next) => randomScript(next, { tasks, mainPid: MAIN_PID, stop: next(6) > 0 })),
      ...refusedFolders.map((request) => randomScript(seeds(1, 3)[0], request)),
      { ...randomScript(seeds(1, 5)[0], { ...oneTask, stop: true }), notReady: 'the library did not load' },
      capitals({ ...oneTask, stop: true }),
      terminalOpens([[terminal(1100)], [terminal(1100), terminal(1300)]]),
      terminalOpens([[terminal(1100)]]),
      terminalOpens([[terminal(1100)], [terminal(1300)]]),
      ...[62, 63, 64, 65].flatMap((parents) => [deepSurvivor(parents, true), deepSurvivor(parents, false)]),
    ].map((script) => [script]),
  },
  'reap-tagged-once-win32': {
    platform: 'win32',
    call: (script: Script<reap.TaggedReapRequest>) => play(reap.reapTaggedOnce, script),
    inputs: [[{ ...capitals({ ...oneTask, stop: true }), caseInsensitivePaths: true }]],
  },
  'stop-process-tree': {
    platform: 'linux',
    call: (script: Script<reap.StopProcessRequest>) => play(reap.stopProcessTree, script),
    inputs: [
      ...(stops as unknown as Array<Script<reap.StopProcessRequest>>),
      ...seeds(60, 70_000).map((next) => {
        const pid = pick(next, [2001, 2002, 2003, 2004, 1100, 900]);
        const key = next(6) === 0 ? { startKey: '', startedAtMs: 500 + next(300) } : { startKey: `s${pid}` };
        return randomScript(next, { pid, ...key, mainPid: MAIN_PID });
      }),
    ].map((script) => [script]),
  },
  'probe-task-trees': {
    platform: 'linux',
    call: (script: Script<reap.TaskProbeRequest>) => play(reap.probeTaskTrees, script),
    inputs: [
      ...(probes as unknown as Array<Script<reap.TaskProbeRequest>>),
      ...seeds(50, 80_000).map((next) => randomScript(next, { tasks, mainPid: MAIN_PID, readConnections: next(4) > 0 })),
      { ...randomScript(seeds(1, 5)[0], { ...oneTask, readConnections: true }), notReady: 'the library did not load' },
      randomScript(seeds(1, 5)[0], { ...oneTask, tasks: [], readConnections: true }),
      capitals({ ...oneTask, readConnections: true }),
    ].map((script) => [script]),
  },
  'probe-task-trees-win32': {
    platform: 'win32',
    call: (script: Script<reap.TaskProbeRequest>) => play(reap.probeTaskTrees, script),
    inputs: [[{ ...capitals({ ...oneTask, readConnections: true }), caseInsensitivePaths: true }]],
  },
  'census-host-memory': {
    platform: 'linux',
    call: (script: Script<HostMemoryCensusRequest>) => {
      // The census adds its own process to Kangentic's.
      Object.defineProperty(process, 'pid', { value: 5, configurable: true });
      return play(reap.censusHostMemory, script);
    },
    inputs: [
      ...(censuses as unknown as Array<Script<HostMemoryCensusRequest>>).map(wholeBytes),
      ...seeds(25, 90_000).map((next) => randomScript(next, { electronPids: [MAIN_PID], agentProcessNames: ['claude'] }, true)),
      { ...randomScript(seeds(1, 5)[0], { electronPids: [], agentProcessNames: [] }), notReady: 'the library did not load' },
      // Its own process, and a system it does not measure.
      ...['win32', 'linux'].map((platform): Script<HostMemoryCensusRequest> => ({
        request: { electronPids: [MAIN_PID], agentProcessNames: ['claude'] },
        scans: [scanOf({ ...running(5, 1, { tagValue: null }), commitBytes: 7_000_000 }, { ...running(2001, 1), commitBytes: 3_000_000 })],
        platform,
      })),
    ].map((script) => [script]),
  },
  'leftover-log-line': {
    call: reap.leftoverLogLine,
    inputs: [
      ...reasons.flatMap((reason) => because.map((explained) => [{ ...entry, outcome: 'kept', reason, because: explained }])),
      [{ ...entry, outcome: 'failed', reason: null, because: null, place: 'worktree' }],
      [{ ...entry, outcome: 'stopped', reason: null, because: null }],
      [{ ...entry, taskId: OTHER_TASK.slice(0, 5), outcome: 'failed', reason: null, because: null }],
    ],
  },
};
