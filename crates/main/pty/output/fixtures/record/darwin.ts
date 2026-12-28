import * as darwin from '../../../../../../src/main/pty/process-tag/darwin-reader';
import type { SocketRow } from '../../../../../../src/main/pty/process-tag/local-connections';
import type { ScannedProcess, ToolRun } from '../../../../../../src/main/pty/process-tag/process-scan';
import { OTHER_TASK, STRANGER, TASK, seeds, shownScan } from './processes';
import { pick } from './random';

type Next = (limit: number) => number;

const OWN_USER = 501;

/** What the kernel of a made-up Mac answers, by pid. */
type Mac = {
  pids: number[] | { failed: string };
  rows: Record<string, darwin.DarwinProcessRow>;
  folders: Record<string, string>;
  arguments: Record<string, number[]>;
  sockets: Record<string, SocketRow[]>;
  /** What each run of lsappinfo gives. The last one comes again. */
  windows: ToolRun[];
};

/** Runs `work` on a made-up Mac, and gives its answer and every call, in order. */
async function onMac(mac: Mac, work: (reader: darwin.DarwinTaggedProcessReader) => Promise<unknown>): Promise<unknown> {
  const calls: string[] = [];
  let runs = 0;
  const noted = <Answer>(name: string, pid: number, answers: Record<string, Answer>): Answer | null => {
    calls.push(`${name} ${pid}`);
    return answers[pid] ?? null;
  };
  const reader = new darwin.DarwinTaggedProcessReader({
    uid: OWN_USER,
    loadKernel: async () => ({
      listPids: () => {
        calls.push('list');
        if ('failed' in mac.pids) throw new Error(mac.pids.failed);
        return mac.pids;
      },
      processRow: (pid) => noted('row', pid, mac.rows),
      workingDirectory: (pid) => noted('folder', pid, mac.folders),
      procArgs: (pid) => { const record = noted('arguments', pid, mac.arguments); return record && Buffer.from(record); },
      tcpSockets: (pid) => noted('sockets', pid, mac.sockets),
    }),
    runTool: async (program, args, timeoutMs) => {
      calls.push(`${program} ${args.join(' ')} ${timeoutMs}`);
      runs += 1;
      return mac.windows[Math.min(runs, mac.windows.length) - 1];
    },
    signal: (pid, name) => {
      if (pid % 5 === 0) throw new Error('not permitted');
      calls.push(`${name} ${pid}`);
    },
  });
  const answer = await work(reader).catch((error) => ({ failed: error.code, cause: error.failureCause, message: error.message }));
  return { answer, calls };
}

const APPLE = ['ptr_munge=', '\0'.repeat(18), 'main_stack=', '\0'.repeat(42), 'executable_file=0x1a01000009,0x2b', 'dyld_file=0x1a01000009,0x3c', 'executable_cdhash=ab12', 'th_port=0x103'].join('\0');

function argumentsRecord(program: string, argv: string[], environment: string[], withheld = false, count = argv.length): number[] {
  const tail = withheld ? '' : `${environment.map((entry) => `${entry}\0`).join('')}${'\0'.repeat(20)}${APPLE}\0\0\0`;
  const head = Buffer.alloc(4);
  head.writeInt32LE(count, 0);
  return [...Buffer.concat([head, Buffer.from(`${program}\0\0\0\0${argv.map((entry) => `${entry}\0`).join('')}${tail}`)])];
}

const PROGRAMS: Array<[string, string[]]> = [
  ['/usr/local/bin/node', ['node', 'server.js', '--token=secret']],
  ['/usr/local/bin/node', ['npm run dev', '', '']],
  ['/opt/homebrew/bin/tmux', ['tmux']],
  ['/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', ['Google Chrome']],
  ['/bin/zsh', ['-zsh']],
  ['/bin/sh', ['sh', '-c', `echo KANGENTIC_TASK_ID=${TASK}`]],
];
const PIDS = Array.from({ length: 16 }, (_, index) => 501 + index);
const key = (pid: number) => `17900000${String(pid).slice(-2)}.000100`;

function randomMac(next: Next): Mac {
  const seldom = (chance: number) => next(chance) === 0;
  const pids = [0, 1, ...PIDS.slice(0, 4 + next(PIDS.length - 4)), 700];
  const mac: Mac = {
    pids: seldom(30) ? { failed: 'proc_listallpids failed' } : pids,
    rows: { 0: { pid: 0, ppid: 0, uid: 0, startKey: '' }, 1: { pid: 1, ppid: 0, uid: 0, startKey: '' } },
    folders: {}, arguments: {}, sockets: {},
    windows: [],
  };
  const listing: ToolRun = { ok: true, output: PIDS.filter(() => seldom(5)).map((pid) => `    pid = ${pid} type="${pick(next, ['Foreground', 'UIElement', 'BackgroundOnly'])}" flavor=3\n`).join('') };
  const failure = (): ToolRun => ({ ok: false, cause: pick(next, ['spawn_error', 'exit_code', 'signal', 'timeout']) });
  mac.windows = pick(next, [[listing], [listing], [listing], [failure(), listing], [failure(), failure()]]);
  for (const pid of pids.slice(2, -1)) {
    const own = !seldom(6);
    if (!seldom(15)) mac.rows[pid] = { pid: seldom(20) ? pid + 1 : pid, ppid: pick(next, [1, 1, 501, 502, 503, pid - 1]), uid: own ? OWN_USER : 0, startKey: own ? key(pid) : '' };
    if (!seldom(10)) mac.folders[pid] = pick(next, ['/Users/dev/project', '/Users/dev']);
    if (!seldom(10)) {
      const [program, argv] = pick(next, PROGRAMS);
      const tag = pick(next, [[], [], [`KANGENTIC_TASK_ID=${TASK}`], [`KANGENTIC_TASK_ID=${OTHER_TASK}`], [`KANGENTIC_TASK_ID=${STRANGER}`], ['KANGENTIC_TASK_ID=']]);
      mac.arguments[pid] = argumentsRecord(program, argv, ['HOME=/Users/dev', ...tag], seldom(4));
    }
  }
  const holders = pids.slice(2, -1);
  const row = (state: SocketRow['state'], owner: number, address: string, localPort: number, remoteAddress: string, remotePort: number) =>
    (mac.sockets[owner] ??= []).push({ state, localAddress: address, localPort, remoteAddress, remotePort, ownerPids: [owner] });
  for (let index = 0; index < next(5); index += 1) {
    const [port, clientPort] = [5000 + index, 52000 + index];
    const listener = pick(next, holders);
    const address = pick(next, ['127.0.0.1', '0:0:0:0:0:0:0:1']);
    row('listen', listener, address === '127.0.0.1' ? '0.0.0.0' : '0:0:0:0:0:0:0:0', port, '0.0.0.0', 0);
    if (seldom(4)) continue;
    const state = seldom(6) ? 'other' : 'established';
    row(state, listener, address, port, address, clientPort);
    if (!seldom(5)) row(state, pick(next, holders), address, clientPort, address, port);
  }
  return mac;
}

const asProcess = (pid: number, startKey = key(pid)): ScannedProcess => ({ pid, ppid: 1, startKey, startedAtMs: null, tagValue: TASK, workingDirectory: '/Users/dev/project' });
const files = { '/Users/dev/project/server.js': '' };

function numbers(size: number, values: Array<[number, 'u32' | 'i32' | 'u64' | 'port' | 'bytes', number | number[]]>): number[] {
  const record = Buffer.alloc(size);
  for (const [offset, kind, value] of values) {
    if (kind === 'bytes') Buffer.from(value as number[]).copy(record, offset);
    else if (kind === 'u64') record.writeBigUInt64LE(BigInt(value as number), offset);
    else if (kind === 'port') record.writeUInt16BE(value as number, offset);
    else if (kind === 'i32') record.writeInt32LE(value as number, offset);
    else record.writeUInt32LE(value as number, offset);
  }
  return [...record];
}
const bsdInfo = (size: number) => numbers(size, size < 136 ? [] : [[12, 'u32', 502], [16, 'u32', 501], [20, 'u32', 501], [120, 'u64', 1790000000], [128, 'u64', 4200]]);
const text = (value: string) => [...Buffer.from(value)];
const socket = (kind: number, ipv4: boolean, state: number, local: number[], remote: number[]) => numbers(792, [
  [256, 'i32', kind], [264, 'port', 52000], [268, 'port', 5037], [288, 'bytes', [ipv4 ? 1 : 2]],
  [296 + (ipv4 ? 12 : 0), 'bytes', remote], [312 + (ipv4 ? 12 : 0), 'bytes', local], [344, 'i32', state],
]);
const LOOPBACK6 = [...new Array<number>(15).fill(0), 1];
const bytes = <Rest extends unknown[], Answer>(call: (record: Buffer, ...rest: Rest) => Answer) => (record: number[], ...rest: Rest) => call(Buffer.from(record), ...rest);

const APPLE_NAMES = [
  'ptr_munge', 'main_stack', 'executable_file', 'dyld_file', 'executable_cdhash', 'executable_boothash', 'th_port', 'security_config', 'ptrauth_disabled',
  'executable_path', 'stack_guard', 'malloc_entropy', 'arm64e_abi', 'has_sec_transition', 'dyld_flags', 'subsystem_root_path', 'vm_force_4k_pages', 'pfz',
];
/** The first process of all, as if it were the user's and had the tag. */
const ownFirstProcess: Mac = {
  pids: [1, 501],
  rows: { 1: { pid: 1, ppid: 0, uid: OWN_USER, startKey: key(1) }, 501: { pid: 501, ppid: 1, uid: OWN_USER, startKey: key(501) } },
  folders: { 1: '/Users/dev/project', 501: '/Users/dev/project' },
  arguments: Object.fromEntries([1, 501].map((pid) => [pid, argumentsRecord('/bin/zsh', ['-zsh'], [`KANGENTIC_TASK_ID=${TASK}`])])),
  sockets: {},
  windows: [{ ok: true, output: '' }],
};

const records = [
  ...PROGRAMS.flatMap(([program, argv]) => [
    argumentsRecord(program, argv, ['PATH=/usr/bin', `KANGENTIC_TASK_ID=${TASK}`]),
    argumentsRecord(program, argv, []),
    argumentsRecord(program, argv, [], true),
    argumentsRecord(program, argv, ['HOME=/Users/dev', 'pfzx=1', '=x', 'pfz=1', 'KANGENTIC_TASK_ID=after']),
  ]),
  argumentsRecord('/bin/caf\u00e9', ['caf\u00e9'], ['KANGENTIC_TASK_ID=caf\u00e9']),
  argumentsRecord('', ['x'], ['KANGENTIC_TASK_ID=x']),
  argumentsRecord('/bin/sh', ['sh'], ['HOME=/'], false, -1),
  argumentsRecord('/bin/sh', ['sh'], ['HOME=/'], false, 1000),
  // An argument that looks like one of the kernel's strings, and one that looks like the tag.
  argumentsRecord('/bin/sh', ['sh', 'pfz=1'], [`KANGENTIC_TASK_ID=${TASK}`]),
  argumentsRecord('/usr/bin/env', ['env', `KANGENTIC_TASK_ID=${TASK}`, 'node'], ['HOME=/Users/dev']),
  // Every name of a string of the kernel's, each as the first one there.
  ...APPLE_NAMES.map((name) => argumentsRecord('/bin/sh', ['sh'], ['HOME=/Users/dev', `${name}=1`, 'KANGENTIC_TASK_ID=after'])),
  [], [1, 0], [1, 0, 0, 0], [1, 0, 0, 0, 0], [1, 0, 0, 0, 47], [1, 0, 0, 0, 47, 0], [1, 0, 0, 0, 47, 0, 97],
];

export default {
  'summarize-proc-args': { call: bytes(darwin.summarizeProcArgs), inputs: records.map((record) => [record]) },
  'arguments-from-proc-args': { call: bytes(darwin.argumentsFromProcArgs), inputs: records.map((record) => [record]) },
  'parse-bsd-info': { call: bytes(darwin.parseBsdInfo), inputs: [[bsdInfo(136)], [bsdInfo(135)], [bsdInfo(200)], [[]]] },
  'parse-short-bsd-info': { call: bytes(darwin.parseShortBsdInfo), inputs: [[numbers(64, [[0, 'u32', 88], [4, 'u32', 1], [36, 'u32', 7]])], [numbers(63, [])]] },
  'parse-current-directory': {
    call: bytes(darwin.parseCurrentDirectory),
    inputs: [
      [numbers(2352, [[152, 'bytes', text('/Users/dev/with space')], [1328, 'bytes', text('/')]])], [numbers(2352, [])], [numbers(152, [])], [numbers(153, [[152, 'bytes', [47]]])],
      [numbers(2352, [[152, 'bytes', text('x'.repeat(1100))]])], [numbers(2352, [[152, 'bytes', text('y'.repeat(1024))]])], [numbers(2352, [[152, 'bytes', text(`${'y'.repeat(1023)}\u00e9`)]])],
    ],
  },
  'parse-socket-fd-info': {
    call: bytes(darwin.parseSocketFdInfo),
    inputs: [
      ...Array.from({ length: 11 }, (_, state) => [socket(2, true, state, [127, 0, 0, 1], [10, 0, 0, 2]), 2001]),
      [socket(2, false, 4, LOOPBACK6, LOOPBACK6), 3001],
      [socket(2, false, 4, [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 255, 255, 127, 0, 0, 1], LOOPBACK6), 3001],
      [socket(3, true, 1, [0, 0, 0, 0], [0, 0, 0, 0]), 1], [socket(2, true, 1, [1, 2, 3, 4], [0, 0, 0, 0]).slice(0, 347), 1], [socket(2, true, 1, [1, 2, 3, 4], [0, 0, 0, 0]).slice(0, 348), 1],
    ] as Array<[number[], number]>,
  },
  'parse-lsappinfo-ui-pids': {
    call: (output: string) => [...darwin.parseLsappinfoUiPids(output)].sort((left, right) => left - right),
    inputs: [[''], [' 1) "Google Chrome" ASN:0x0-0x1001:\n    pid = 3390 type="Foreground" flavor=3\n    pid = 412 type="UIElement"\n    pid = 413 type="BackgroundOnly"\n    pid = 3390 type="Foreground"']],
  },
  'is-top-level-app-executable': {
    call: darwin.isTopLevelAppExecutable,
    inputs: [
      '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', '/System/Applications/TextEdit.app/Contents/MacOS/TextEdit', '/Users/dev/Applications/Visual Studio Code.app/Contents/MacOS/Electron',
      '/Applications/Utilities/Terminal.app/Contents/MacOS/Terminal', '/Applications/a/b/Terminal.app/Contents/MacOS/Terminal',
      '/Applications/Xcode.app/Contents/Developer/Library/Frameworks/Python3.framework/Versions/3.9/Resources/Python.app/Contents/MacOS/Python',
      '/Users/dev/project/node_modules/electron/dist/Electron.app/Contents/MacOS/Electron', '/usr/local/bin/node', '', '/Applications/A.app/Contents/MacOS/a\n',
    ].map((path) => [path]),
  },
  'darwin-scan': {
    platform: 'darwin', files,
    call: (mac: Mac) => onMac(mac, async (reader) => shownScan(await reader.scan())),
    inputs: [...seeds(80, 400_000).map((next) => [randomMac(next)]), [ownFirstProcess]],
  },
  'darwin-connections': {
    platform: 'darwin', files,
    call: (mac: Mac, listeners: ScannedProcess[], clients: ScannedProcess[]) => onMac(mac, (reader) => reader.connections(listeners, clients)),
    inputs: seeds(80, 500_000).map((next) => {
      const chosen = (chance: number) => PIDS.filter(() => next(chance) > 0).map((pid) => (next(12) === 0 ? asProcess(pid, '') : asProcess(pid)));
      return [randomMac(next), chosen(2), chosen(5)];
    }),
  },
  'darwin-single': {
    platform: 'darwin', files,
    call: (mac: Mac, processes: ScannedProcess[]) => onMac(mac, async (reader) => {
      const each = async <Answer>(ask: (target: ScannedProcess) => Promise<Answer>) => {
        const answers: Answer[] = [];
        for (const target of processes) answers.push(await ask(target));
        return answers;
      };
      return {
        running: await each((target) => reader.isRunning(target)),
        killed: [await each((target) => reader.kill(target, 'graceful')), await each((target) => reader.kill(target, 'force'))],
        labels: [...await reader.describe(processes)].sort(([left], [right]) => left - right),
      };
    }),
    inputs: seeds(50, 600_000).map((next) => [randomMac(next), PIDS.filter(() => next(2) === 0).map((pid) => asProcess(pid, pick(next, [key(pid), key(pid), key(pid), '', '1.000001'])))]),
  },
};
