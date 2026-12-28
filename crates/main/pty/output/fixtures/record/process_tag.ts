import { promises as disk } from 'node:fs';
import * as connections from '../../../../../../src/main/pty/process-tag/local-connections';
import type { SocketRow } from '../../../../../../src/main/pty/process-tag/local-connections';
import * as census from '../../../../../../src/main/pty/process-tag/memory-census';
import type { CensusLiveRoot } from '../../../../../../src/main/pty/process-tag/memory-census';
import * as label from '../../../../../../src/main/pty/process-tag/process-label';
import { seedsAndDescendants, type LocalConnectionRead, type ScannedProcess } from '../../../../../../src/main/pty/process-tag/process-scan';
import * as plan from '../../../../../../src/main/pty/process-tag/reap-plan';
import type { ReapTaskScope } from '../../../../../../src/main/pty/process-tag/reap-plan';
import { isUsableReapRoot, resolveTaskDirectories } from '../../../../../../src/main/pty/process-tag/task-directories';
import * as tag from '../../../../../../src/main/pty/process-tag/task-process-tag';
import * as probe from '../../../../../../src/main/pty/process-tag/task-tree-probe';
// What the original's own tests hand to these functions, written down while those tests ran.
import agentLabels from './inputs/agent-labels.json';
import directories from './inputs/directories.json';
import plans from './inputs/plans.json';
import subtrees from './inputs/subtrees.json';
import { MAIN_PID, OTHER_TASK, PROJECT, STRANGER, TASK, TASKS, later, randomConnections, randomProcesses, seeds } from './processes';
import { numbers, pick } from './random';

type PlanInput = {
  processes: ScannedProcess[];
  tasks: ReadonlyArray<readonly [string, ReapTaskScope]>;
  mainPid: number;
  liveRootPids: number[];
  caseInsensitivePaths?: boolean;
  connections?: LocalConnectionRead;
  keepIdentities?: string[];
  keptOutsideIdentities?: string[];
  signalledIdentities?: string[];
};

const setOf = (values?: string[]) => (values ? new Set(values) : undefined);
const pidsOf = (processes: Iterable<ScannedProcess>) => [...processes].map((scanned) => scanned.pid);
const ascending = (values: Iterable<number>) => [...values].sort((left, right) => left - right);

const asPlanInput = (input: PlanInput): plan.ReapPlanInput => ({
  ...input,
  tasks: new Map(input.tasks),
  keepIdentities: setOf(input.keepIdentities),
  keptOutsideIdentities: setOf(input.keptOutsideIdentities),
  signalledIdentities: setOf(input.signalledIdentities),
});

function planReap(input: PlanInput): unknown {
  const asked = asPlanInput(input);
  const planned = plan.planReapDetailed(asked);
  const query = plan.connectionQueryOf(asked);
  const reported = (entry: plan.ReportedProcess) => ({ pid: entry.process.pid, taskId: entry.taskId });
  return {
    targets: pidsOf(planned.targets),
    roots: planned.roots.map(reported),
    kept: planned.kept.map((entry) => ({ ...reported(entry), reason: entry.reason, because: entry.because })),
    keptIdentities: [...planned.keptIdentities].sort(),
    keptOutsideIdentities: [...planned.keptOutsideIdentities].sort(),
    listeners: pidsOf(query.listeners),
    clients: pidsOf(query.clients),
    protected: ascending(plan.buildProtectedPids(asked)),
    safetyProtected: ascending(plan.buildSafetyProtectedPids(asked)),
  };
}

const randomPlans = seeds(260).flatMap((next): [PlanInput][] => {
  const processes = randomProcesses(next);
  const first: PlanInput = { processes, tasks: TASKS, mainPid: MAIN_PID, liveRootPids: [1100, 1200], caseInsensitivePaths: next(2) === 0 };
  if (next(5) > 0) first.connections = randomConnections(next, processes);
  if (next(3) > 0) return [[first]];
  const planned = plan.planReapDetailed(asPlanInput(first));
  const second: PlanInput = { ...first, processes: later(next, processes) };
  second.connections = randomConnections(next, second.processes);
  second.keepIdentities = [...planned.keptIdentities];
  second.keptOutsideIdentities = [...planned.keptOutsideIdentities];
  second.signalledIdentities = planned.targets.map(plan.processIdentity);
  return [[first], [second]];
});

/** A chain deeper than the walk up goes, so both ends of the limit show. */
const chain = (length: number): ScannedProcess[] => [
  { pid: MAIN_PID, ppid: 1, startKey: 'main', startedAtMs: null, tagValue: null },
  ...Array.from({ length }, (_, index): ScannedProcess => ({
    pid: 2001 + index, ppid: index === 0 ? 1 : 2000 + index, startKey: `s${index}`, startedAtMs: null, tagValue: TASK, workingDirectory: '/home/dev/project',
  })),
];
const chainPlan = (length: number, last: Partial<ScannedProcess>): [PlanInput] => {
  const processes = chain(length);
  Object.assign(processes[processes.length - 1], last);
  return [{ processes, tasks: TASKS, mainPid: MAIN_PID, liveRootPids: [], connections: { pairs: [], listeningPids: [] } }];
};

/** Above main: what counts as its parent, where the walk up ends, and how far it goes. */
const above = (processes: Array<Partial<ScannedProcess> & { pid: number; ppid: number }>, liveRootPids: number[] = []): [PlanInput] => [{
  processes: processes.map((scanned) => ({ startKey: `s${scanned.pid}`, startedAtMs: null, tagValue: scanned.pid === MAIN_PID ? null : TASK, workingDirectory: PROJECT, ...scanned })),
  tasks: TASKS, mainPid: MAIN_PID, liveRootPids, connections: { pairs: [], listeningPids: [] },
}];
const abovePlans = [
  above([{ pid: MAIN_PID, ppid: 900, startedAtMs: 100 }, { pid: 900, ppid: 1, startedAtMs: 200 }]),
  above([{ pid: MAIN_PID, ppid: 900, startedAtMs: 200 }, { pid: 900, ppid: 1, startedAtMs: 100 }]),
  above([{ pid: MAIN_PID, ppid: 900 }, { pid: 900, ppid: 800 }, { pid: 800, ppid: 1 }], [900]),
  above([{ pid: MAIN_PID, ppid: 900 }, { pid: 900, ppid: 800 }, { pid: 800, ppid: 1 }]),
  above([{ pid: MAIN_PID, ppid: 3001 }, ...Array.from({ length: 70 }, (_, index) => ({ pid: 3001 + index, ppid: 3002 + index }))]),
];

function sumCensus(input: { processes: ScannedProcess[]; electronPids: number[]; liveRoots: CensusLiveRoot[]; labels: Record<number, string>; agentProcessNames: string[] }): unknown {
  const summed = census.sumCensus(input.processes, { electronPids: new Set(input.electronPids), liveRoots: input.liveRoots });
  const labels = new Map(Object.entries(input.labels).map(([pid, text]) => [Number(pid), text]));
  return {
    describes: pidsOf(census.censusLabelTargets(summed)),
    census: census.labelCensusDetail(census.countLabeledParts(summed, labels, input.agentProcessNames), labels, 'process'),
  };
}

const randomCensuses = seeds(90, 40_000).map((next): [Parameters<typeof sumCensus>[0]] => {
  const processes = randomProcesses(next, { commit: true });
  const labels = Object.fromEntries(processes.filter(() => next(5) > 0).map((scanned) => [scanned.pid, pick(next, ['claude', 'Claude', 'node (vite)', 'node (codex.exe)', 'node (claude)', 'bash', 'BASH'])]));
  return [{
    processes,
    electronPids: pick(next, [[MAIN_PID], [MAIN_PID, 2003], [MAIN_PID, 5555]]),
    liveRoots: [{ pid: 1100, taskId: TASK }, { pid: 1200, taskId: pick(next, [STRANGER, TASK, null, '']) }, { pid: 6666, taskId: OTHER_TASK }],
    labels,
    agentProcessNames: ['claude', 'Codex'],
  }];
});

/** Two terminals of one task, and what was started before and after the newer one. */
const twoRoots = ([[1100, 1200], [1200, 1100]]).map((pids): [Parameters<typeof sumCensus>[0]] => [{
  processes: [[MAIN_PID, 1, 50], [1100, MAIN_PID, 100], [1200, MAIN_PID, 600], [2001, 1, 550], [2002, 1, 650], [2003, 1, 90]].map(([pid, ppid, startedAtMs]) => ({
    pid, ppid, startKey: `s${pid}`, startedAtMs, tagValue: pid === MAIN_PID ? null : TASK, commitBytes: 1_000_000 + pid,
  })),
  electronPids: [MAIN_PID],
  liveRoots: pids.map((pid) => ({ pid, taskId: TASK })),
  labels: {},
  agentProcessNames: [],
}]);

const isFileIn = (files: string[]) => async (candidate: string) => {
  if (candidate === 'denied.js') throw new Error('denied');
  return files.includes(candidate);
};
const labelProcess = (input: { executablePath: string | null; argv: string[]; files: string[] }) =>
  label.labelProcess({ ...input, isFile: isFileIn(input.files) });

const SECRET = 'sk-live-0123456789abcdef';
const labelled: Array<[string | null, string[], string[]?]> = [
  ['C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe', ['chrome.exe', `--token=${SECRET}`]],
  ['/usr/bin/tmux', ['tmux', 'new', '-d']],
  ['/usr/bin/node', ['node', '/repo/node_modules/vite/bin/vite.js', '--port', '5173'], ['/repo/node_modules/vite/bin/vite.js']],
  ['C:\\Program Files\\nodejs\\node.exe', ['C:\\Program Files\\nodejs\\node.exe', 'server.js'], ['server.js']],
  ['/usr/bin/node', ['node', '--inspect', '-r', 'dotenv/config', 'server.js'], ['server.js']],
  ['/usr/bin/python3.12', ['python3', '-m', 'http.server', '8000']],
  ['/usr/bin/python3.12', ['python3', '-m']],
  ['/usr/bin/python3.12', ['python3', '-m', 'not a module']],
  ['/usr/bin/python3.12', ['python3', '-m', '\u00e9clair']],
  ['/usr/bin/python3.12', ['python3', '-m', `m${'x'.repeat(80)}`]],
  ['/usr/bin/python3.12', ['python3', '-m', `m${'x'.repeat(81)}`]],
  ['/usr/bin/node', ['node', '-e', `fetch('https://example.invalid/?key=${SECRET}')`]],
  ['/usr/bin/python3', ['python3', '-c', `print('${SECRET}')`]],
  ['/usr/bin/node', ['node', `--api-key=${SECRET}`, `/tmp/${SECRET}`, SECRET]],
  ['/usr/bin/node', [`npm run deploy --token=${SECRET}`]],
  ['/usr/bin/node', ['next-server (v14.2.3)']],
  ['/usr/bin/node', ['NODE is my title']],
  ['/usr/bin/node', ['\u00e9 title']],
  ['/usr/bin/node', ['']],
  ['/usr/bin/node', ['   ']],
  ['/usr/bin/node', []],
  ['/usr/bin/node', ['node', '-a', '-b', '-c2', '-d', 'late.js'], ['late.js']],
  ['/usr/bin/node', ['node', '-a', '-b', '', 'fourth.js'], ['fourth.js']],
  ['/usr/bin/node', ['node', 'denied.js', 'server.js'], ['server.js']],
  ['/usr/bin/node', ['node', 'folder/', '/'], ['folder/']],
  ['/usr/bin/node', ['node', '/'], ['/']],
  [null, ['ruby', 'app.rb'], ['app.rb']],
  [null, []],
  [null, [`myapp --api-key=${SECRET}`]],
  [null, [`/opt/app/bin/server --token=${SECRET}`]],
  [null, ['/usr/local/bin/redis-server']],
  [null, ['x'.repeat(40)]],
  [null, ['x'.repeat(41)]],
  ['', ['C:\\tools\\Python3.11.EXE', 'run.py'], ['run.py']],
  ['C:\\tools\\DENO.EXE', ['DENO', 'run', 'main.ts'], ['main.ts']],
  ['/usr/bin/python3.', ['python3.', 'x.py'], ['x.py']],
  ['  /usr/bin/node  ', ['/usr/bin/bun', 'node_modules/.bin/next.CMD'], ['node_modules/.bin/next.CMD']],
];

const SCRIPTS = [
  '/repo/node_modules/vite/bin/vite.js', 'node_modules/.bin/vite', 'C:\\repo\\node_modules\\.bin\\next.cmd', '/repo/node_modules/@angular/cli/bin/ng.js',
  '/repo/server.js', 'manage.py', 'C:\\repo\\node_modules\\.bin\\\\..\\expo\\bin\\cli', '/repo/node_modules/.bin/../@expo/cli/build/bin/cli',
  '/repo/node_modules/./vite/bin/vite.js', '/repo/tools/../server.js', '', '/', '..', '../..', '../../a', 'node_modules', 'node_modules/one.mjs',
  'node_modules/.bin', 'node_modules/@scope', 'node_modules/@scope/name', 'node_modules/@scope/name/x', 'a/node_modules/b/node_modules/c/d.js', 'x.JS', 'node_modules/\u00e9/x',
];
const PROGRAMS = ['C:\\Program Files\\nodejs\\node.exe', '/usr/bin/python3.12', '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', '', ' node.EXE ', '\ufeffa.exe', 'exe', '.exe', 'a.exe.exe', '/bin/', 'a\\b/c'];

const COMMAND_LINES = [
  '"C:\\Program Files\\nodejs\\node.exe" server.js --port 3000', 'node "a b.js" c', 'node "a\\"b"', 'node a\\\\"b c"', 'node C:\\dir\\file.js', 'node "say ""hi"""', '   ', '',
  '"unclosed program', '"program"attached next', 'node "unclosed \\', 'node "" x', 'node a""b', 'node """"', 'node \\\\\\"x y\\\\\\\\"', 'node\ta\u00a0b\nc', 'node caf\u00e9 \u{1f600}', 'a\\"b c\\"d', '  lead "x"', 'node "a"""b" c',
];
const randomCommandLines = (() => {
  const next = numbers(77);
  return Array.from({ length: 120 }, () => Array.from({ length: 4 + next(16) }, () => pick(next, ['a', 'b', ' ', '"', '"', '\\', '\\', '\t'])).join(''));
})();

const row = (state: SocketRow['state'], localAddress: string, localPort: number, remoteAddress: string, remotePort: number, ownerPids: number[]): SocketRow => ({ state, localAddress, localPort, remoteAddress, remotePort, ownerPids });
const link = (server: number, client: number, port: number, clientPort: number, address = '127.0.0.1'): SocketRow[] => [
  row('established', address, port, address, clientPort, [server]),
  row('established', address, clientPort, address, port, [client]),
];
const LOOPBACK_6 = '0:0:0:0:0:0:0:1';
const listening = row('listen', '0.0.0.0', 5037, '0.0.0.0', 0, [2001]);
const socketCases: Array<[SocketRow[], number[], number[]]> = [
  [[listening, ...link(2001, 3001, 5037, 52000)], [2001], [3001]],
  [[row('listen', '0:0:0:0:0:0:0:0', 8080, '0:0:0:0:0:0:0:0', 0, [2001]), ...link(2001, 3001, 8080, 52001, LOOPBACK_6)], [2001], [3001]],
  [[row('listen', '0.0.0.0', 3000, '0.0.0.0', 0, [2001]), row('established', '127.0.0.1', 3000, '127.0.0.1', 52003, [2002]), row('established', '127.0.0.1', 52003, '127.0.0.1', 3000, [3001])], [2001, 2002], [3001]],
  [[row('listen', '0.0.0.0', 3000, '0.0.0.0', 0, [2001]), row('established', '127.0.0.1', 3000, '127.0.0.1', 52004, [2001]), row('established', '127.0.0.1', 52004, '127.0.0.1', 3000, [3001, 3002])], [2001], [3001, 3002]],
  [[listening, ...link(2001, 3001, 5037, 52005), ...link(2001, 3002, 5037, 52006)], [2001], [3002]],
  [[listening, row('established', '192.168.1.5', 5037, '192.168.1.9', 52007, [2001])], [2001], [3001]],
  [[listening, ...link(2001, 3001, 5037, 52008)], [4001], [3001]],
  [[listening, ...link(2001, 2001, 5037, 65393)], [2001], [2001]],
  [[listening, row('other', '127.0.0.1', 5037, '127.0.0.1', 52009, [2001]), row('other', '127.0.0.1', 52009, '127.0.0.1', 5037, [3001])], [2001], [3001]],
  [[listening, ...link(2001, 3001, 5037, 52010)], [2001, 3001], [2001, 3001]],
  [[], [2001], [3001]],
  ...seeds(40, 9_000).map((next): [SocketRow[], number[], number[]] => {
    const ports = [3000, 3001, 52000, 52001];
    const some = () => [2001, 2002, 3001, 3002].filter(() => next(3) === 0);
    const rows = Array.from({ length: 6 + next(6) }, () => (next(3) === 0
      ? row('listen', '0.0.0.0', pick(next, ports), '0.0.0.0', 0, some())
      : row('established', '127.0.0.1', pick(next, ports), '127.0.0.1', pick(next, ports), some())));
    return [rows, [2001, 2002, 3001], [2002, 3001, 3002]];
  }),
];

const HOME = 'C:/Users/dev';
const ROOTS = [
  ['/', '/home/dev'], ['relative/project', '/home/dev'], ['/home/dev', '/home/dev'], ['/home/dev/', '/home/dev'], ['/home/DEV', '/home/dev'], ['/home/dev/project', '/home/dev'], ['//server/share', '/home/dev'],
  ['D:\\', HOME], ['D:', HOME], ['D:x', HOME], ['C:\\Users\\dev', HOME], ['c:\\users\\DEV\\', HOME], ['C:\\Users\\dev\\project', HOME],
  ['\\\\server\\share', HOME], ['\\\\server\\share\\', HOME], ['\\\\server\\share\\project', HOME], ['\\\\server', HOME],
  ...['//?/', '//./', '\\\\?\\', '\\\\.\\'].flatMap((prefix) => ['UNC/server/share', 'unc/server/share/', 'C:/', 'UNC/server/share/project', 'C:/work/project', 'C:/Users/dev', 'C:/Users/dev/', 'C:/Users/dev/project', 'UNC/?/C:/'].map((rest) => [prefix + rest, HOME])),
];
const FILE_QUESTIONS: Array<[string | null, string]> = [
  [null, '//host/share/app.js'], ['/work', '//host/share/app.js'], ['//host/share/work', 'app.js'], ['//host/share/work', './scripts/app.js'], [null, '\\\\host\\share\\app.js'],
  ['\\\\host\\share\\work', 'app.js'], ['\\\\?\\UNC\\host\\share\\work', 'app.js'], ['\\\\.\\UNC\\host\\share\\work', 'app.js'], [null, '//?/UNC/host/share/app.js'], [null, '//./unc/host/share/app.js'],
  ['/work', 'app.js'], ['/work/', './scripts/../app.js'], ['/work/deep', '../app.js'], ['/work', '../../../work/app.js'], ['/work', 'missing.js'], ['/work', '.'], [null, '/work/app.js'], [null, '/work'], [null, 'app.js'], ['', 'app.js'],
  ['C:\\work', 'app.js'], ['C:\\work\\deep', '..\\app.js'], ['C:\\work', 'deep/../app.js'], [null, 'C:/work/app.js'], [null, 'C:\\work\\app.js'], ['C:\\', 'work\\app.js'],
  // A drive with no slash after it means the folder that is open there.
  ['C:\\work', 'C:app.js'], ['C:\\work\\deep', 'c:..\\app.js'], ['C:\\work', 'C:missing.js'],
];

const environments: Array<[Record<string, string>, string, { wslShell: boolean; inheritedWslEnv?: string }]> = [
  [{ KANGENTIC_EVENTS_PATH: '/x/events.jsonl' }, TASK, { wslShell: false }],
  [{ KANGENTIC_TASK_ID: OTHER_TASK, A: '1' }, TASK, { wslShell: false, inheritedWslEnv: 'B/p' }],
  [{}, TASK, { wslShell: true }],
  [{}, TASK, { wslShell: true, inheritedWslEnv: 'USERPROFILE/p:GOPATH/l' }],
  [{ WSLENV: 'KANGENTIC_TASK_ID/u' }, TASK, { wslShell: true }],
  [{ WSLENV: 'X/p', A: '1' }, TASK, { wslShell: true, inheritedWslEnv: 'USERPROFILE/p' }],
];

/** The folders of a task when some of them are links, by where each one leads. */
async function resolveLinked(project: string, worktree: string | null, home: string, links: Record<string, string>): Promise<unknown> {
  const { realpath } = disk;
  Object.assign(disk, { realpath: async (path: string) => links[path] ?? path });
  try {
    return await resolveTaskDirectories(project, worktree, home);
  } finally {
    Object.assign(disk, { realpath });
  }
}
const linked: Array<[string, string | null, string, Record<string, string>]> = [
  ['/link', null, '/home/dev', { '/link': '/repo' }],
  ['/link', '/link/w', '/home/dev', { '/link': '/repo', '/link/w': '/repo/w' }],
  ['/link', '/repo', '/home/dev', { '/link': '/repo' }],
  // To the home folder, and a home folder that is a link itself.
  ['/link', '/repo', '/home/dev', { '/link': '/home/dev' }],
  ['/data/dev', '/home/dev', '/home/dev', { '/home/dev': '/data/dev' }],
  ['/data/dev/project', '/home/dev/project', '/home/dev', { '/home/dev': '/data/dev', '/home/dev/project': '/data/dev/project' }],
  ['/link', null, '/home/dev', { '/link': '/' }],
];

const onPlatform = (platform: string) => ({
  [`resolve-linked-directories-${platform}`]: { platform, files: {}, call: resolveLinked, inputs: linked },
  [`is-usable-reap-root-${platform}`]: { platform, call: isUsableReapRoot, inputs: ROOTS },
  [`is-file-from-${platform}`]: {
    platform,
    files: { '/work/app.js': '', 'C:/work/app.js': '', '//host/share/app.js': '', '//host/share/work/app.js': '' },
    call: label.isFileFrom,
    inputs: FILE_QUESTIONS,
  },
  [`resolve-task-directories-${platform}`]: {
    platform,
    files: { '/repo/.kangentic/worktrees/a/x': '', '/home/dev/x': '', 'C:/repo/x': '', 'C:/Users/dev/x': '' },
    call: resolveTaskDirectories,
    inputs: [
      ['/repo', '/repo/.kangentic/worktrees/a', '/home/dev'], ['/repo', '/repo', '/home/dev'], ['/repo', '/gone', '/home/dev'], [null, null, '/home/dev'], ['', undefined, '/home/dev'],
      ['/home/dev', '/home/dev/project', '/home/dev'], ['/', 'relative', '/home/dev'], ['C:\\repo', 'C:\\repo\\', 'C:\\Users\\dev'], ['C:\\Users\\DEV', 'D:\\', 'C:\\Users\\dev'],
    ],
  },
});

export default {
  'plan-reap': {
    call: planReap,
    inputs: [
      ...(plans as unknown as PlanInput[]).map((input): [PlanInput] => [input]),
      ...randomPlans,
      chainPlan(63, { role: 'visible-app' }), chainPlan(64, { role: 'visible-app' }), chainPlan(65, { role: 'visible-app' }), chainPlan(66, { role: 'visible-app' }), chainPlan(67, { workingDirectory: '/' }),
      ...abovePlans,
    ],
  },
  'subtree-of': {
    call: (root: ScannedProcess, processes: ScannedProcess[], blocked: number[]) => pidsOf(plan.subtreeOf(root, processes, new Set(blocked))),
    inputs: [...subtrees, ...seeds(20, 500).map((next) => { const processes = randomProcesses(next); return [pick(next, processes), processes, [pick(next, processes).pid]]; })],
  },
  'normalize-directory': {
    call: (directory: string, root: string) => [plan.normalizeDirectory(directory, true), plan.normalizeDirectory(directory, false), plan.isInsideDirectory(directory, root, true), plan.isInsideDirectory(directory, root, false)],
    inputs: [
      ...directories.map(([directory, root]) => [directory, root]),
      ...ROOTS.map(([directory]) => [`${directory}/x`, directory]),
      ['/Home/\u00c9', '/home/\u00e9'], ['/a\u0130b', '/a\u0130b'], ['/\u03a3\u0391\u03a3', '/\u03c3\u03b1\u03c2'], ['', ''], ['/', '/'], ['/projects', '/project'], ['//?/x', 'x'],
    ],
  },
  'seeds-and-descendants': {
    call: (processes: ScannedProcess[], tagged: string) => pidsOf(seedsAndDescendants(processes, (scanned) => scanned.tagValue === tagged)),
    inputs: seeds(20, 700).map((next) => [randomProcesses(next), TASK]),
  },
  'task-tree-probe': {
    call: (processes: ScannedProcess[], protectedPids: number[], read: LocalConnectionRead, caseInsensitivePaths = false) => {
      const input = { processes, mainPid: MAIN_PID, liveRootPids: [], caseInsensitivePaths };
      const running = probe.runningInTaskFolders(input, new Set(protectedPids), TASK, new Map<string, ReapTaskScope>(TASKS as never).get(TASK)!);
      const query = probe.treeConnectionQueryOf(input, new Set(protectedPids), TASK);
      return {
        running: pidsOf(running),
        top: pidsOf(probe.topOfRunning(running)),
        tree: ascending(query.treePids),
        listeners: pidsOf(query.listeners),
        clients: pidsOf(query.clients),
        connected: probe.hasOutsideClient(read, query.treePids),
      };
    },
    inputs: [
      ...seeds(50, 900).map((next) => { const processes = randomProcesses(next); return [processes, [MAIN_PID, 1100, pick(next, [2001, 2002, 2003])], randomConnections(next, processes)]; }),
      ...[true, false].map((caseInsensitivePaths) => [
        [PROJECT, PROJECT.toUpperCase()].map((workingDirectory, index): ScannedProcess => ({ pid: 2001 + index, ppid: 1, startKey: `s${index}`, startedAtMs: null, tagValue: TASK, workingDirectory })),
        [MAIN_PID], { pairs: [], listeningPids: [] }, caseInsensitivePaths,
      ]),
    ],
  },
  'sum-census': { call: sumCensus, inputs: [...randomCensuses, ...twoRoots] },
  'label-is-agent': {
    call: census.labelIsAgent,
    inputs: [...agentLabels, ['node (claude) x', ['claude']], [' (claude)', ['claude']], ['x (claude.exe)', ['claude']], ['x (a) (Claude)', ['claude']], ['claude.exe', ['claude']], ['x (', ['']], ['', ['']]],
  },
  'label-process': { call: labelProcess, inputs: labelled.map(([executablePath, argv, files = []]) => [{ executablePath, argv, files }]) },
  'program-name': { call: label.programName, inputs: PROGRAMS.map((path) => [path]) },
  'script-name': { call: label.scriptName, inputs: SCRIPTS.map((path) => [path]) },
  'split-windows-command-line': { call: label.splitWindowsCommandLine, inputs: [...COMMAND_LINES, ...randomCommandLines].map((line) => [line]) },
  'local-connections': {
    call: (rows: SocketRow[], listenerPids: number[], clientPids: number[]) => ({
      listening: connections.listeningPidsOf(rows, new Set(listenerPids)),
      connections: connections.connectionsToListeners(rows, new Set(listenerPids)).map(({ server, listenerSide, peer }) => ({ server: rows.indexOf(server), listenerSide, peer: peer && rows.indexOf(peer) })),
      pairs: connections.pairLocalConnections(rows, new Set(listenerPids), new Set(clientPids)),
    }),
    inputs: socketCases,
  },
  'ipv6-from-bytes': {
    call: (bytes: number[]) => connections.ipv6FromBytes(Uint8Array.from(bytes)),
    inputs: [
      [...Array(15).fill(0), 1], Array(16).fill(0), [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 127, 0, 0, 1], [0xfe, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 127, 0, 0, 1],
      [0x20, 1, 0xd, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1], [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2, 3, 4],
    ].map((bytes) => [bytes]),
  },
  'is-valid-task-tag': {
    call: tag.isValidTaskTagValue,
    inputs: [TASK, TASK.toUpperCase(), '', 'task-1', `${TASK}; rm -rf /`, `'${TASK}'`, `${TASK} ${TASK}`, `${TASK}\n`, TASK.replace('7a', '\u00e9'), TASK.replaceAll('-', '_'), TASK.slice(1)].map((value) => [value]),
  },
  'parse-wsl-shell-spec': {
    call: tag.parseWslShellSpec,
    inputs: ['wsl -d Ubuntu', 'wsl.exe --distribution Debian', 'wsl', 'C:\\Program Files\\PowerShell\\7\\pwsh.exe', '/bin/bash', '', '  ', 'WSL.EXE  -d\tUbuntu-24.04 --cd ~', 'wsl -d', 'wsl -e -d', 'wsl -d -d Ubuntu', 'wsl -u root -d Alpine -d Other', '\ufeffwsl -d X'].map((shell) => [shell]),
  },
  'add-task-process-tag': { call: tag.addTaskProcessTag, inputs: environments },
  'list-in-wslenv': {
    call: tag.listInWslEnv,
    inputs: [
      [{}, ['CLAUDE_CODE_NO_FLICKER', 'KANGENTIC_TASK_ID'], 'USERPROFILE/p:GOPATH/l'], [{ WSLENV: 'KANGENTIC_TASK_ID/p' }, ['KANGENTIC_TASK_ID']], [{ WSLENV: 'KANGENTIC_TASK_ID' }, ['KANGENTIC_TASK_ID']],
      [{ WSLENV: 'A/u:KANGENTIC_TASK_ID/p:B/l' }, ['KANGENTIC_TASK_ID', 'C']], [{ WSLENV: 'KANGENTIC_TASK_ID_OTHER/u' }, ['KANGENTIC_TASK_ID']], [{ WSLENV: 'OWN_ONE/p' }, ['ADDED'], 'INHERITED/p'],
      [{ OTHER: 'x' }, ['ADDED'], 'INHERITED/p'], [{}, ['ADDED']], [{ WSLENV: ':A/u::B/p:' }, ['C']], [{}, ['C'], '::A/u:'], [{ WSLENV: '' }, ['C'], 'A/u'], [{ WSLENV: 'A/u', Z: '1' }, ['B', 'B']],
      [{}, ['KANGENTIC_EVENTS_PATH'], 'A/u', 'up'], [{ WSLENV: 'KANGENTIC_EVENTS_PATH/u' }, ['KANGENTIC_EVENTS_PATH'], undefined, 'up'], [{ A: '1' }, []],
    ],
  },
  ...onPlatform('win32'),
  ...onPlatform('darwin'),
  ...onPlatform('linux'),
};
