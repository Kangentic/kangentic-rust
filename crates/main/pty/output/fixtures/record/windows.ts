import * as win32 from '../../../../../../src/main/pty/process-tag/win32-reader';
import type { ScannedProcess } from '../../../../../../src/main/pty/process-tag/process-scan';
import { OTHER_TASK, STRANGER, TASK, seeds, shownScan } from './processes';
import { pick } from './random';

type Next = (limit: number) => number;
type Api = Awaited<ReturnType<NonNullable<ConstructorParameters<typeof win32.Win32TaggedProcessReader>[0]>>>;

const OWN_PID = 5;
const INSUFFICIENT_BUFFER = 122;

/** One process of a made-up computer, and what every call on it answers. A missing answer is a call that fails. */
type MadeProcess = {
  pid: number;
  ppid: number;
  image: string;
  session?: number;
  /** The accesses it can be opened with, as one number. */
  opens: number;
  creation?: string;
  exit?: string;
  exitCode?: number;
  token?: number[];
  isWow64: boolean;
  /** What `NtQueryInformationProcess` fills in, by class. */
  information: Record<string, number[]>;
  /** What is at an address, and how long the region is. The rest of it is zeros. */
  memory: Record<string, { bytes: number[]; size?: number }>;
  commit?: number;
  windows: Array<{ width: number; height: number }>;
};

type Computer = {
  processes: MadeProcess[];
  ownSession?: number;
  ownToken?: number[];
  longPaths: Record<string, string>;
  /** By family. */
  tables: Record<string, number[]>;
  /** How often a table is too long for its buffer first. */
  growths: number;
  tableStatus?: number;
  /** How many listings come back empty first. */
  emptyListings: number;
};

/** The original's Windows calls on a made-up computer. `calls` gets each one that opens, reads or ends something. */
function apiOf(computer: Computer, calls: string[]): Api {
  type Made = { address: bigint; process: MadeProcess | null; isOpen: boolean };
  let handles = 0n;
  let cursor = 0;
  let { growths, emptyListings } = computer;
  const made = (handle: unknown) => handle as Made;
  const open = (process: MadeProcess | null): Made => { handles += 1n; return { address: handles, process, isOpen: true }; };
  const fill = (entry: Record<string, unknown>) => {
    const process = computer.processes[cursor];
    if (process) Object.assign(entry, { th32ProcessID: process.pid, th32ParentProcessID: process.ppid, szExeFile: process.image });
    return process ? 1 : 0;
  };
  const processOf = (handle: unknown) => {
    if (!made(handle).isOpen) throw new Error('a closed handle was used');
    return made(handle).process!;
  };
  const api: Partial<Api> = {
    koffi: { address: (handle: unknown) => made(handle).address } as never,
    processEntrySize: 568,
    createSnapshot: async () => {
      calls.push('list');
      emptyListings -= 1;
      return emptyListings >= 0 ? null : { address: 1_000_000n, process: null, isOpen: true };
    },
    processFirst: (_, entry) => { cursor = 0; return fill(entry as never); },
    processNext: (_, entry) => { cursor += 1; return fill(entry as never); },
    openProcess: (access, _, pid) => {
      calls.push(`open ${pid} ${access}`);
      const process = computer.processes.find((candidate) => candidate.pid === pid);
      return process && (process.opens & access) === access ? open(process) : null;
    },
    closeHandle: (handle) => {
      if (!made(handle).isOpen) throw new Error('a handle was closed twice');
      made(handle).isOpen = false;
      if (made(handle).process) calls.push(`close ${made(handle).process!.pid}`);
      return 1;
    },
    getCurrentProcess: () => ({ address: 2_000_000n, process: null, isOpen: true }),
    processIdToSessionId: (pid, out) => {
      const session = pid === OWN_PID ? computer.ownSession : computer.processes.find((candidate) => candidate.pid === pid)?.session;
      out[0] = session ?? 0;
      return session === undefined ? 0 : 1;
    },
    isWow64Process: (handle, out) => { out[0] = processOf(handle).isWow64 ? 1 : 0; return 1; },
    getProcessTimes: (handle, creation, exit) => {
      const process = processOf(handle);
      if (process.creation === undefined) return 0;
      creation[0] = BigInt(process.creation);
      exit[0] = BigInt(process.exit ?? 0);
      return 1;
    },
    getExitCodeProcess: (handle, out) => { out[0] = processOf(handle).exitCode ?? 0; return processOf(handle).exitCode === undefined ? 0 : 1; },
    // A token has no process, so that closing it is not noted.
    openProcessToken: (handle, _, out) => {
      const process = made(handle).process;
      const token = process ? process.token : computer.ownToken;
      out[0] = token ? { ...open(null), token } : null;
      return token ? 1 : 0;
    },
    getTokenInformation: (handle, _, buffer, __, returned) => {
      const token = (handle as { token: number[] }).token;
      Buffer.from(token).copy(buffer);
      returned[0] = token.length;
      return 1;
    },
    queryInformationProcess: (handle, infoClass, buffer) => {
      calls.push(`query ${processOf(handle).pid} ${infoClass}`);
      const information = processOf(handle).information[infoClass];
      if (!information) return 1;
      Buffer.from(information).copy(buffer);
      return 0;
    },
    readProcessMemory: (handle, address, buffer, size) => {
      calls.push(`read ${processOf(handle).pid} ${address} ${size}`);
      const region = processOf(handle).memory[String(address)];
      if (!region || (region.size ?? region.bytes.length) < size) return 0;
      Buffer.from(region.bytes).copy(buffer, 0, 0, size);
      return 1;
    },
    terminateProcess: (handle) => { calls.push(`end ${processOf(handle).pid}`); return processOf(handle).pid % 5 === 0 ? 0 : 1; },
    getLongPathName: (short, buffer) => {
      calls.push(`long path of ${short}`);
      const long = computer.longPaths[short];
      if (long === undefined) return 0;
      if (long.length > 32767) return long.length;
      buffer.write(long, 0, 'utf16le');
      return long.length;
    },
    getProcessMemoryInfo: (handle, counters) => {
      const { pid, commit } = processOf(handle);
      calls.push(`memory of ${pid}`);
      if (commit === undefined) return 0;
      counters.writeBigUInt64LE(BigInt(commit), 72);
      return 1;
    },
    visibleWindows: () => { calls.push('windows'); return computer.processes.flatMap(({ pid, windows }) => windows.map((size) => ({ pid, ...size }))); },
    getExtendedTcpTable: (table, size, _, family) => {
      calls.push(`table ${family} ${table.length}`);
      if (computer.tableStatus !== undefined) return computer.tableStatus;
      growths -= 1;
      if (growths >= 0) { size[0] = table.length + 1000; return INSUFFICIENT_BUFFER; }
      Buffer.from(computer.tables[family]).copy(table);
      return 0;
    },
  };
  return api as Api;
}

/** Runs `work` on a made-up computer, and gives its answer and every call, in order. */
async function onComputer(computer: Computer, work: (api: Api) => Promise<unknown>): Promise<unknown> {
  const calls: string[] = [];
  Object.defineProperty(process, 'pid', { value: OWN_PID, configurable: true });
  const answer = await work(apiOf(computer, calls)).catch((error) => ({ failed: error.code ?? null, message: error.message }));
  return { answer, calls };
}
const onReader = (computer: Computer, work: (reader: win32.Win32TaggedProcessReader) => Promise<unknown>) =>
  onComputer(computer, (api) => work(new win32.Win32TaggedProcessReader(async () => api)));

const little = (value: number | bigint, size: 4 | 8): number[] => Array.from({ length: size }, (_, index) => Number((BigInt(value) >> BigInt(index * 8)) & 0xffn));
const wide = (text: string): number[] => [...Buffer.from(text, 'utf16le')];
const token = (user: number, parts = 1, revision = 1): number[] => [...new Array<number>(16).fill(0), revision, parts, 0, 0, 0, 0, 0, 5, ...little(user, 4)];
const OWN_TOKEN = token(1001);
const QUERY = 0x1000;
const ALL = 0x1011;
const creationOf = (pid: number) => String(134_000_000_000_000_000n + BigInt(pid) * 12_345_678n);

type Memory = { tag?: string | null; folder?: string; image?: string; command?: string; claimedEnvironment?: number; claimedFolder?: number; environment?: string[] };

/** Lays out what a process was started with, as Windows does: at one place for a 64-bit program, at another for a 32-bit one. */
function memoryOf(pid: number, is32Bit: boolean, { tag, folder = 'C:\\work\\project', image = 'C:\\Tools\\tool.exe', command = 'tool.exe', claimedEnvironment, claimedFolder, environment = ['PATH=C:\\Windows'] }: Memory) {
  const base = pid * 0x100000;
  const [parameters, folderText, block, imageText, commandText] = [0x1000, 0x2000, 0x3000, 0x4000, 0x5000].map((offset) => base + offset);
  const entries = [...environment, ...(typeof tag === 'string' ? [`Kangentic_Task_Id=${tag}`] : [])];
  const environmentBytes = wide(`${entries.join('\0')}\0\0`);
  const size = is32Bit ? 4 : 8;
  const text = (length: number, address: number) => [length & 255, length >> 8, length & 255, length >> 8, ...(is32Bit ? [] : [0, 0, 0, 0]), ...little(address, size)];
  const at = (offset32: number, offset64: number) => String(parameters + (is32Bit ? offset32 : offset64));
  const claimed = claimedEnvironment ?? environmentBytes.length;
  const memory: MadeProcess['memory'] = {
    [String(base + (is32Bit ? 0x10 : 0x20))]: { bytes: little(parameters, size) },
    [at(0x24, 0x38)]: { bytes: text(claimedFolder ?? wide(folder).length, folderText) },
    [at(0x38, 0x60)]: { bytes: text(wide(image).length, imageText) },
    [at(0x40, 0x70)]: { bytes: text(wide(command).length, commandText) },
    [at(0x48, 0x80)]: { bytes: little(block, size) },
    [at(0x290, 0x3f0)]: { bytes: little(claimed, size) },
    [String(folderText)]: { bytes: wide(folder) },
    [String(block)]: { bytes: environmentBytes, size: Math.max(claimed, environmentBytes.length) },
    [String(imageText)]: { bytes: wide(image) },
    [String(commandText)]: { bytes: wide(command) },
  };
  return { memory, block: base };
}

function madeProcess(pid: number, fields: Partial<MadeProcess> & Memory & { is32Bit?: boolean } = {}): MadeProcess {
  const { is32Bit = false } = fields;
  const { memory, block } = memoryOf(pid, is32Bit, fields);
  const ppid = fields.ppid ?? 1;
  const basic = [...little(0, 8), ...little(is32Bit ? 0 : block, 8), ...new Array<number>(24).fill(0), ...little(ppid, 8)];
  return {
    pid, ppid,
    image: fields.image ? fields.image.split('\\').pop()! : 'tool.exe',
    session: 1, opens: ALL, creation: creationOf(pid), exitCode: 259, token: OWN_TOKEN, isWow64: is32Bit,
    information: is32Bit ? { 0: basic, 26: little(block, 8) } : { 0: basic },
    memory, windows: [],
    ...Object.fromEntries(Object.entries(fields).filter(([name]) => ['session', 'opens', 'creation', 'exit', 'exitCode', 'token', 'isWow64', 'information', 'commit', 'windows'].includes(name))),
  };
}

const LOOPBACK = [127, 0, 0, 1];
const ANY = [0, 0, 0, 0];
const MAPPED = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 255, 255, ...LOOPBACK];
const ANY6 = new Array<number>(16).fill(0);
type TcpRow = [state: number, local: number[], localPort: number, remote: number[], remotePort: number, pid: number];
const port = (value: number) => [value >> 8, value & 255, 0, 0];
const table4 = (rows: TcpRow[]) => [...little(rows.length, 4), ...rows.flatMap(([state, local, localPort, remote, remotePort, pid]) => [...little(state, 4), ...local, ...port(localPort), ...remote, ...port(remotePort), ...little(pid, 4)])];
const table6 = (rows: TcpRow[]) => [...little(rows.length, 4), ...rows.flatMap(([state, local, localPort, remote, remotePort, pid]) => [...local, 0, 0, 0, 0, ...port(localPort), ...remote, 0, 0, 0, 0, ...port(remotePort), ...little(state, 4), ...little(pid, 4)])];

const computerOf = (processes: MadeProcess[], fields: Partial<Computer> = {}): Computer => ({
  processes, ownSession: 1, ownToken: OWN_TOKEN, longPaths: {}, tables: { 2: table4([]), 23: table6([]) }, growths: 0, emptyListings: 0, ...fields,
});

const SHORT = 'C:\\Users\\RUNNER~1\\work';
const PIDS = Array.from({ length: 14 }, (_, index) => 700 + index);
const COMMANDS: Array<[string, string]> = [
  ['C:\\Program Files\\nodejs\\node.exe', '"C:\\Program Files\\nodejs\\node.exe" server.js --token=secret'],
  ['C:\\Program Files\\nodejs\\node.exe', 'node C:\\srv\\node_modules\\vite\\bin\\vite.js'],
  ['C:\\Windows\\System32\\PING.EXE', 'ping -t host'],
  ['C:\\Windows\\System32\\conhost.exe', '\\??\\C:\\Windows\\system32\\conhost.exe 0x4'],
  ['C:\\Program Files\\WindowsApps\\OpenConsole.exe', 'OpenConsole.exe'],
  ['C:\\Python\\python.exe', ''],
];

function randomComputer(next: Next): Computer {
  const seldom = (chance: number) => next(chance) === 0;
  const processes = PIDS.slice(0, 5 + next(PIDS.length - 5)).map((pid) => {
    const [image, command] = pick(next, COMMANDS);
    const made = madeProcess(pid, {
      ppid: pick(next, [1, 5, 700, 701, 702, pid - 1]),
      image, command,
      tag: pick(next, [null, null, TASK, TASK, OTHER_TASK, STRANGER, '']),
      folder: pick(next, ['C:\\work\\project', 'C:\\work\\project\\', SHORT, 'C:\\MISSIN~1', '']),
      is32Bit: seldom(4),
      session: seldom(10) ? pick(next, [0, undefined]) : 1,
      opens: seldom(8) ? pick(next, [0, QUERY]) : ALL,
      token: seldom(8) ? pick(next, [token(2002), undefined, token(1001, 1, 2), token(1001, 5)]) : OWN_TOKEN,
      ...(seldom(10) ? { creation: pick(next, [undefined, '0']) } : {}),
      ...(seldom(8) ? pick(next, [{ exitCode: 0, exit: creationOf(pid + 9) }, { exitCode: undefined }, { exitCode: 1 }]) : {}),
      ...(seldom(10) ? { claimedEnvironment: pick(next, [0, 50 * 1024 * 1024, 0xfffffff0]) } : {}),
      ...(seldom(12) ? { claimedFolder: pick(next, [65534, 65535, 7]) } : {}),
      commit: seldom(8) ? undefined : (1 + next(9)) * 1_000_000,
      windows: seldom(3) ? pick(next, [[{ width: 0, height: 0 }], [{ width: 0, height: 0 }, { width: 800, height: 600 }], [{ width: 160, height: -1 }]]) : [],
    });
    // One read of the walk fails.
    if (seldom(8)) delete made.memory[pick(next, Object.keys(made.memory))];
    // A 64-bit program that Windows calls 32-bit, and a 32-bit one whose block cannot be found.
    if (seldom(12)) made.isWow64 = true;
    if (seldom(12)) delete made.information[pick(next, ['0', '26'])];
    return made;
  });
  const holders = processes.map(({ pid }) => pid);
  const [rows4, rows6]: [TcpRow[], TcpRow[]] = [[], []];
  for (let index = 0; index < next(6); index += 1) {
    const [port_, clientPort, listener] = [5000 + index, 52000 + index, pick(next, holders)];
    const state = seldom(5) ? pick(next, [7, 8]) : 5;
    if (seldom(2)) rows4.push([2, ANY, port_, ANY, 0, listener], [state, LOOPBACK, port_, LOOPBACK, clientPort, listener]);
    else rows6.push([2, ANY6, port_, ANY6, 0, listener], [state, MAPPED, port_, MAPPED, clientPort, listener]);
    if (!seldom(5)) rows4.push([state, LOOPBACK, clientPort, LOOPBACK, port_, pick(next, holders)]);
  }
  return computerOf([{ ...madeProcess(0, { image: 'System Idle Process' }), ppid: 0 }, madeProcess(4, { image: 'System' }), ...processes], {
    longPaths: { [SHORT]: 'C:\\Users\\runneradmin\\work' },
    tables: { 2: table4(rows4), 23: table6(rows6) },
    growths: seldom(6) ? next(6) : 0,
    emptyListings: seldom(6) ? 1 : 0,
    ...(seldom(25) ? { tableStatus: 87 } : {}),
    ...(seldom(25) ? pick(next, [{ ownSession: undefined }, { ownToken: undefined }, { ownToken: token(1001, 16) }, { ownToken: OWN_TOKEN.slice(0, 20) }]) : {}),
  });
}

const asProcess = (pid: number, startKey = creationOf(pid), tagValue: string | null = TASK): ScannedProcess => ({ pid, ppid: 1, startKey, startedAtMs: null, tagValue, workingDirectory: 'C:\\work\\project' });
const chosen = (next: Next, chance: number) => PIDS.filter(() => next(chance) > 0).map((pid) => asProcess(pid));
const files = { 'C:\\work\\project\\server.js': '', 'C:\\srv\\node_modules\\vite\\bin\\vite.js': '' };
const each = async <Item, Answer>(items: Item[], ask: (item: Item) => Answer | Promise<Answer>) => {
  const answers: Answer[] = [];
  for (const item of items) answers.push(await ask(item));
  return answers;
};

const block = (text: string, end = '\0\0') => [[...wide(`${text}${end}`)]];

export default {
  'find-tag-in-windows-environment': {
    call: (bytes: number[]) => win32.findTagInWindowsEnvironment(Buffer.from(bytes)),
    inputs: [
      block(`=C:=C:\\\0Path=C:\\Windows\0kangentic_task_id=${TASK}\0SECRET_KEY=x`), block('Path=C:\\Windows'), block('XKANGENTIC_TASK_ID=nope\0Path=C:\\Windows'),
      block(`Path=C:\\Windows\0\0KANGENTIC_TASK_ID=${TASK}\0`), block('KANGENTIC_TASK_ID='), block('KANGENTIC_TASK_ID'), block('KANGENTIC_TASK_ID=no end', ''), block('', ''), block('\0KANGENTIC_TASK_ID=x'),
      block('KANGENT\u0131C_TA\u017fK_ID=other capitals'), block('KANGENTIC_TASK_\u{1f600}=x'), block('KANGENTIC_TASK_ID=caf\u00e9 \u{1f600}'), [[...wide('KANGENTIC_TASK_ID=a'), 0, 0xd8, 0, 0]], [[...wide('KANGENTIC_TASK_ID=odd'), 7]],
    ],
  },
  'window-size': { call: win32.windowSize, inputs: [[false, { left: 0, top: 0, right: 1280, bottom: 800 }], [true, { left: 0, top: 0, right: 1280, bottom: 800 }], [true, { left: -32000, top: -32000, right: -31840, bottom: -31972 }]] },
  'user-visible-window-pids': {
    call: (windows: win32.VisibleWindow[]) => [...win32.userVisibleWindowPids(windows)].sort((left, right) => left - right),
    inputs: [[[{ pid: 1, width: 0, height: 600 }, { pid: 2, width: 800, height: 0 }, { pid: 4, width: 1, height: 1 }, { pid: 3, width: 9, height: 9 }, { pid: 4, width: 0, height: 0 }]], [[]]],
  },
  'parse-tcp-owner-pid-table': {
    call: (bytes: number[], family: 'ipv4' | 'ipv6') => win32.parseTcpOwnerPidTable(Buffer.from(bytes), family),
    inputs: [
      [table4([[2, ANY, 5037, ANY, 0, 2001], [5, LOOPBACK, 5037, LOOPBACK, 52000, 2001], [8, LOOPBACK, 1, LOOPBACK, 65535, 7]]), 'ipv4'],
      [table6([[2, ANY6, 8080, ANY6, 0, 2002], [5, MAPPED, 8080, MAPPED, 52001, 2002]]), 'ipv6'],
      [table4([[2, ANY, 1, ANY, 0, 1], [2, ANY, 2, ANY, 0, 2]]).slice(0, 40), 'ipv4'], [[9, 0, 0, 0], 'ipv6'], [[1, 0, 0], 'ipv4'], [[1, 0, 0, 0, ...new Array<number>(60).fill(1)], 'ipv4'],
      [table4([[5, [192, 168, 1, 5], 5037, [10, 0, 0, 9], 52000, 2001]]), 'ipv4'],
      [table6([[5, [32, 1, 13, 184, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 5], 8080, [254, 128, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 9], 52001, 2002]]), 'ipv6'],
    ] as Array<[number[], 'ipv4' | 'ipv6']>,
  },
  'windows-scan': {
    platform: 'win32', files,
    call: (computer: Computer, readCommit: boolean) => onReader(computer, async (reader) => shownScan(await reader.scan({ readCommit }))),
    inputs: [
      ...seeds(110, 700_000).map((next): [Computer, boolean] => [randomComputer(next), next(3) === 0]),
      // The app's own session cannot be read. Nobody can then be told to be the user's own.
      [computerOf([madeProcess(700, { tag: TASK })], { ownSession: undefined }), false],
      // A service runs under the same name in another session, and has the tag.
      [computerOf([madeProcess(700, { tag: TASK }), madeProcess(701, { tag: TASK, session: 0 })]), false],
      // A 64-bit program that does not say where its block is, so neither its tag nor its folder can be read.
      [computerOf([madeProcess(700, { tag: TASK }), madeProcess(701, { tag: TASK, information: {} })]), false],
    ] as Array<[Computer, boolean]>,
  },
  'windows-connections': {
    platform: 'win32', files,
    call: (computer: Computer, listeners: ScannedProcess[], clients: ScannedProcess[]) => onReader(computer, (reader) => reader.connections(listeners, clients)),
    inputs: seeds(50, 800_000).map((next) => [randomComputer(next), chosen(next, 2), chosen(next, 5)]),
  },
  'windows-single': {
    platform: 'win32', files,
    call: (computer: Computer, processes: ScannedProcess[]) => onReader(computer, async (reader) => ({
      running: await each(processes, (target) => reader.isRunning(target)),
      killed: [await each(processes, (target) => reader.kill(target, 'graceful')), await each(processes, (target) => reader.kill(target, 'force'))],
      labels: [...await reader.describe(processes)].sort(([left], [right]) => left - right),
    })),
    inputs: seeds(80, 900_000).map((next) => [
      randomComputer(next),
      [...PIDS, 4].filter(() => next(3) > 0).map((pid) => asProcess(pid, pick(next, [creationOf(pid), creationOf(pid), creationOf(pid), creationOf(pid), '', '1']), pick(next, [TASK, TASK, '', null]))),
    ]),
  },
  'windows-running-checks': {
    platform: 'win32',
    /** Checks one pid after another, each at its own time. */
    call: (computer: Computer, checks: Array<{ pid: number; at: number }>) => {
      const realNow = Date.now;
      return onReader(computer, (reader) => each(checks, ({ pid, at }) => {
        Date.now = () => at;
        return reader.isRunning(asProcess(pid));
      })).finally(() => { Date.now = realNow; });
    },
    inputs: [
      computerOf([madeProcess(700, { opens: 0 }), madeProcess(710)]),
      computerOf([madeProcess(700, { opens: 0 })], { emptyListings: 1 }),
      computerOf([]),
      computerOf([madeProcess(700, { opens: 0 })], { ownSession: undefined }),
    ].map((computer) => [computer, [[700, 0], [800, 999], [700, 1000], [710, 1001], [800, 2000], [800, 1500]].map(([pid, at]) => ({ pid, at: 1_000_000 + at }))]),
  },
  'windows-orphans': {
    platform: 'win32',
    call: (computer: Computer, pids: number[], notBeforeMs: number) => onComputer(computer, async (api) => {
      const orphans = await win32.loadWin32OrphanApi(async () => api);
      const target = (pid: number, startKey: string) => ({ pid, ppid: 1, image: 'x.exe', startKey, startedAtMs: 0 });
      return {
        rows: (await orphans.listProcesses()).map(({ pid, ppid, image }) => [pid, ppid, image]),
        identities: pids.map((pid) => orphans.identityOf(pid)),
        ended: pids.map((pid, index) => orphans.terminate(target(pid, [creationOf(pid), creationOf(pid), '', '1'][index % 4]))),
        pins: pids.map((pid) => {
          const pin = orphans.pinRoot(pid, notBeforeMs);
          const seen = pin && { startedAtMs: pin.startedAtMs, exitedAtMs: pin.readExitedAtMs() };
          pin?.release();
          return seen;
        }),
      };
    }),
    inputs: seeds(50, 1_000_000).map((next) => [randomComputer(next), [4, 0, ...PIDS], next(3) === 0 ? Number((BigInt(creationOf(705)) - 116444736000000000n) / 10000n) : 0]),
  },
};
