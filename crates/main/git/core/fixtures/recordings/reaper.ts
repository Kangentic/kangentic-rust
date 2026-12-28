import {
  buildSelfSkipSet,
  commandLineReferencesPath,
  descendsFrom,
  describeHolder,
  findWorktreePathHolders,
  findWorktreePathProcesses,
  findZombies,
  parseCimCreationDate,
  parseLivePidsFromJson,
  parseLivePidsFromPs,
  parseProcessRowsFromJson,
  processImageName,
  type ProcessRow,
} from '../../../../../../src/main/git/zombie-reaper';
import capturedDates from '../../../../../../tests/fixtures/win32-process-rows-creation-date.jsonl';

const WINDOWS = 'C:\\Users\\dev\\proj';
const LINUX = '/home/dev/proj';
const started = 1_792_057_142_367;

/** What the original's own tests scan, and the edges they leave out. */
function rowsUnder(project: string): ProcessRow[] {
  const separator = project === WINDOWS ? '\\' : '/';
  const under = (...names: string[]) => [project, ...names].join(separator);
  const worktree = (folder: string, ...names: string[]) => under('.kangentic', 'worktrees', folder, ...names);
  const electron = ['node_modules', 'electron', 'dist', 'electron.exe'];
  return [
    { pid: 1, ppid: 0, commandLine: 'init' },
    { pid: 4, ppid: 0, commandLine: '' },
    { pid: 10, ppid: 1, commandLine: 'shell', startedAtMs: started },
    { pid: 20, ppid: 4, commandLine: worktree('24', ...electron), startedAtMs: started + 1 },
    { pid: 21, ppid: 5, commandLine: worktree('24', ...electron) },
    { pid: 22, ppid: 10, commandLine: worktree('24', ...electron) },
    { pid: 23, ppid: 1, commandLine: worktree('24-extra', ...electron) },
    { pid: 24, ppid: 1, commandLine: worktree('24', ...electron).toUpperCase() },
    { pid: 30, ppid: 1, commandLine: `${under(...electron)} --type=gpu-process`, startedAtMs: started + 2 },
    { pid: 31, ppid: 1, commandLine: '/elsewhere/node_modules/electron/dist/electron' },
    { pid: 40, ppid: 1, commandLine: `node ${worktree('24', 'scripts', 'serve.js')}` },
    { pid: 41, ppid: 1, commandLine: `node -e "serve" ${worktree('24')}` },
    { pid: 42, ppid: 1, commandLine: `cmd /c cd "${worktree('24')}"` },
    { pid: 43, ppid: 1, commandLine: 'func start', executablePath: worktree('24', 'tools', 'func.exe') },
    { pid: 44, ppid: 1, commandLine: 'func start', executablePath: worktree('24') },
    { pid: 45, ppid: 1, commandLine: '', executablePath: worktree('24', 'é', 'func.exe') },
    { pid: 46, ppid: 1, commandLine: 'func start --port 5003' },
    { pid: 47, ppid: 10, commandLine: `"${worktree('24', 'a b', 'node.exe')}" server.js` },
  ];
}

const CHAIN: ProcessRow[] = [
  { pid: 100, ppid: 50, commandLine: 'electron', startedAtMs: 4 },
  { pid: 50, ppid: 10, commandLine: 'npm', startedAtMs: 3 },
  { pid: 10, ppid: 1, commandLine: 'shell', startedAtMs: 2 },
  { pid: 1, ppid: 0, commandLine: 'init', startedAtMs: 1 },
  { pid: 60, ppid: 60, commandLine: 'own parent' },
  { pid: 61, ppid: 62, commandLine: 'a' },
  { pid: 62, ppid: 61, commandLine: 'b' },
  { pid: 70, ppid: 50, commandLine: 'older than its parent', startedAtMs: 2 },
  { pid: 71, ppid: 70, commandLine: 'no creation time' },
  { pid: 80, ppid: 81, commandLine: 'parent not scanned' },
];
/** Each the child of the next, for the limit of 32 steps. */
const LONG: ProcessRow[] = Array.from({ length: 40 }, (_, index) => ({ pid: 1000 + index, ppid: 1001 + index, commandLine: 'x' }));
/** The later row wins. */
const TWICE: ProcessRow[] = [{ pid: 9, ppid: 8, commandLine: 'x' }, { pid: 9, ppid: 7, commandLine: 'y' }];

const lines = (text: string): string[] => text.split('\n').filter((line) => line.trim() !== '');

/**
 * A scan as Windows PowerShell prints it, of programs that do not exist: one with neither text, a quoted path, one with a
 * pipe behind it, and one started by its bare name. The second is a scan with one row, which is no list.
 */
const PRINTED_ROWS = [
  String.raw`[{"ProcessId":4,"ParentProcessId":0,"CommandLine":null,"ExecutablePath":null},{"ProcessId":5120,"ParentProcessId":3348,"CommandLine":"\"C:\\WINDOWS\\System32\\DriverStore\\FileRepository\\samplecache.inf_amd64_0123456789abcdef\\samplecacheUser.exe\"","ExecutablePath":"C:\\WINDOWS\\System32\\DriverStore\\FileRepository\\samplecache.inf_amd64_0123456789abcdef\\samplecacheUser.exe"},{"ProcessId":5264,"ParentProcessId":4816,"CommandLine":"\"C:\\Program Files\\Sample Input\\x64\\SampleInputService.exe\" /session=\\\\.\\pipe\\SampleInputSession-0011223344556677-00000001","ExecutablePath":"C:\\Program Files\\Sample Input\\x64\\SampleInputService.exe"},{"ProcessId":8036,"ParentProcessId":7912,"CommandLine":"SampleTray.exe","ExecutablePath":"C:\\Program Files\\Sample\\SampleTray\\SampleTray.exe"}]`,
  String.raw`{"ProcessId":8036,"ParentProcessId":7912,"CommandLine":"SampleTray.exe","ExecutablePath":"C:\\Program Files\\Sample\\SampleTray\\SampleTray.exe"}`,
];

const ROWS = [
  ...PRINTED_ROWS, ...lines(capturedDates),
  '', '{ truncated', 'null', '7', '"text"', '[]', '[null, 7, "text", [], {"ProcessId":3}]',
  '[{"ParentProcessId":4,"CommandLine":"no pid"},{"ProcessId":"5"},{"ProcessId":200,"ParentProcessId":"4","CommandLine":7,"ExecutablePath":false}]',
  '[{"ProcessId":100,"ParentProcessId":4,"CommandLine":"a.exe \u001a\t tail","CreationDate":"\\/Date(1792057142367)\\/"}]\r\n',
  '[{"ProcessId":100,\n"CommandLine":"a.exe \u001a"}]',
  '[{"ProcessId":1,"ProcessId":2,"ExecutablePath":""}]',
];

const COMMAND_LINES = [
  '"C:\\Program Files\\nodejs\\node.exe" server.js', '/usr/local/bin/node server.js', 'node', '   ', '', '"unclosed\\a b', '""', '"" x',
  '\u00a0node\u2003x', 'C:\\a/b\\c.exe', 'a/', '"é\\😀.exe" x',
];

const NEEDLE = '/p/.kangentic/worktrees/24/';
const ROOT = NEEDLE.slice(0, -1);
const HAYSTACKS = [
  ROOT, `${ROOT} --wait`, `cd "${ROOT}"`, `cd '${ROOT}'`, `x\t${ROOT}\ty`, `${ROOT}\n`, `node ${NEEDLE}server.js`, `${ROOT}-extra`,
  `${ROOT}-extra ${ROOT}-extra`, `${ROOT}-extra ${ROOT}`, `${ROOT}é`, '', '/somewhere/else',
];

const sorted = (pids: Set<number>): number[] => [...pids].sort((left, right) => left - right);
const zombies = (rows: ProcessRow[], projectPath: string, skipPids: number[], livePids: number[]) =>
  findZombies(rows, projectPath, new Set(skipPids), new Set(livePids));
const pinners = (rows: ProcessRow[], worktreePath: string, skipPids: number[]) => findWorktreePathProcesses(rows, worktreePath, new Set(skipPids));
/** `fromKangentic` is left out, because it asks for the pid of the recorder. */
const holders = (rows: ProcessRow[], worktreePath: string, skipPids: number[]) =>
  findWorktreePathHolders(rows, worktreePath, new Set(skipPids)).map((holder) => ({
    pid: holder.pid, image: holder.image, commandLine: holder.commandLine, label: describeHolder(holder),
  }));

function zombieInputs(project: string): Array<[ProcessRow[], string, number[], number[]]> {
  const rows = rowsUnder(project);
  return [
    [rows, project, [], rows.map((row) => row.pid)],
    [rows, project, [20, 30], rows.map((row) => row.pid)],
    [rows, project, [], [1, 4, 5]],
    [rows, project === WINDOWS ? project.toUpperCase() : `${project}/`, [], [1]],
  ];
}

function worktreeInputs(project: string): Array<[ProcessRow[], string, number[]]> {
  const rows = rowsUnder(project);
  const separator = project === WINDOWS ? '\\' : '/';
  const worktree = [project, '.kangentic', 'worktrees', '24'].join(separator);
  return [[rows, worktree, []], [rows, `${worktree}${separator}`, [40, 41]], [rows, worktree.toLowerCase(), []], [rows, '/', []]];
}

export const recordings = {
  'cim-creation-date': {
    call: parseCimCreationDate,
    inputs: [
      '/Date(1792057142367)/', '/Date(-5)/', '/Date(abc)/', '/Date(1)/\n', ' /Date(1)/', '2026-10-21T12:00:00.1234567-05:00',
      '2026-10-15T05:39:02.36777-04:00', '2026-10-15T05:39:02.3-04:00', '2026-10-15T05:39:02Z', 'yesterday', '', null,
      undefined, 42,
    ].map((value) => [value]),
  },
  'live-pids-json': {
    call: (stdout: string) => sorted(parseLivePidsFromJson(stdout)),
    inputs: ['[123,456]', '789', '{"ProcessId":789}', '[{"ProcessId":1},{"ProcessId":2}]', '[{"ProcessId":"x"},{"ProcessId":5},null,"7",6]', '[123,', '', 'null'].map((stdout) => [stdout]),
  },
  'live-pids-ps': {
    call: (stdout: string) => sorted(parseLivePidsFromPs(stdout)),
    inputs: ['  123\n  456\r\n  789\n', '\n   \n100\n\n', 'abc\n123\nxyz\n456 x\n12ab\n', ''].map((stdout) => [stdout]),
  },
  'process-rows-json': { call: parseProcessRowsFromJson, inputs: ROWS.map((stdout) => [stdout]) },
  'self-skip-set': {
    call: (rows: ProcessRow[], ownPid: number) => sorted(buildSelfSkipSet(rows, ownPid)),
    inputs: [[CHAIN, 100], [CHAIN, 60], [CHAIN, 61], [CHAIN, 80], [CHAIN, 999], [LONG, 1000], [TWICE, 9]] as Array<[ProcessRow[], number]>,
  },
  'descends-from': {
    call: descendsFrom,
    inputs: [
      [CHAIN, 100, 10], [CHAIN, 100, 1], [CHAIN, 100, 100], [CHAIN, 10, 50], [CHAIN, 60, 60], [CHAIN, 61, 100], [CHAIN, 70, 50], [CHAIN, 71, 70],
      [CHAIN, 71, 50], [CHAIN, 80, 81], [CHAIN, 999, 1], [LONG, 1000, 1032], [LONG, 1000, 1033], [CHAIN, 1, 0],
    ] as Array<[ProcessRow[], number, number]>,
  },
  'references-path': { call: commandLineReferencesPath, inputs: [...HAYSTACKS.map((haystack): [string, string] => [haystack, NEEDLE]), ['a b', '/'], ['ab', '/'], ['', '/'], ['/ab/ab/a', '/ab/a/']] },
  'process-image-name': { call: processImageName, inputs: COMMAND_LINES.map((commandLine) => [commandLine]) },
  'zombies-win32': { call: zombies, platform: 'win32' as const, inputs: zombieInputs(WINDOWS) },
  'zombies-linux': { call: zombies, platform: 'linux' as const, inputs: zombieInputs(LINUX) },
  'worktree-pinners-win32': { call: pinners, platform: 'win32' as const, inputs: worktreeInputs(WINDOWS) },
  'worktree-pinners-linux': { call: pinners, platform: 'linux' as const, inputs: worktreeInputs(LINUX) },
  'worktree-holders-win32': { call: holders, platform: 'win32' as const, inputs: worktreeInputs(WINDOWS) },
  'worktree-holders-linux': { call: holders, platform: 'linux' as const, inputs: worktreeInputs(LINUX) },
};
