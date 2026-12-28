import { promises as disk } from 'node:fs';
import * as linux from '../../../../../../src/main/pty/process-tag/linux-reader';
import type { ScannedProcess } from '../../../../../../src/main/pty/process-tag/process-scan';
import { OTHER_TASK, STRANGER, TASK, seeds, shownScan } from './processes';
import { pick } from './random';

type Next = (limit: number) => number;

/** One entry of `/proc`, by its path there: a file's text or bytes, where a link points, or how a read of it fails. */
type Entry = string | { bytes: number[] } | { link: string } | { error: string };
type Proc = Record<string, Entry>;

const OWN_USER = 1000;
const ROOT = '/proc';

/** Runs `work` on a made-up `/proc`, and gives its answer and everything it read, in order of name. */
async function onProc<Answer>(proc: Proc, work: (reader: linux.LinuxTaggedProcessReader, signals: string[]) => Promise<Answer>): Promise<unknown> {
  const reads: string[] = [];
  const signals: string[] = [];
  const entryOf = (file: unknown): Entry | undefined => {
    const name = String(file).slice(ROOT.length + 1);
    reads.push(name);
    const entry = proc[name];
    if (entry && typeof entry === 'object' && 'error' in entry) throw Object.assign(new Error(`cannot read ${name}`), { code: entry.error });
    return entry;
  };
  const missing = () => Object.assign(new Error('nothing there'), { code: 'ENOENT' });
  Object.assign(disk, {
    readdir: async (folder: string) => {
      if (entryOf(folder) !== undefined) throw Object.assign(new Error('not a folder'), { code: 'ENOTDIR' });
      const start = folder === ROOT ? '' : `${folder.slice(ROOT.length + 1)}/`;
      const names = Object.keys(proc).filter((name) => name.startsWith(start)).map((name) => name.slice(start.length).split('/')[0]);
      if (names.length === 0) throw missing();
      return [...new Set(names)];
    },
    readFile: async (file: string, encoding?: BufferEncoding) => {
      const entry = entryOf(file);
      if (entry === undefined || (typeof entry === 'object' && 'link' in entry)) throw missing();
      const bytes = Buffer.from(typeof entry === 'string' ? entry : (entry as { bytes: number[] }).bytes as never);
      return encoding ? bytes.toString(encoding) : bytes;
    },
    readlink: async (file: string) => {
      const entry = entryOf(file);
      if (typeof entry !== 'object' || !('link' in entry)) throw missing();
      return entry.link;
    },
  });
  const reader = new linux.LinuxTaggedProcessReader({
    procRoot: ROOT,
    uid: OWN_USER,
    littleEndian: true,
    signal: (pid, name) => {
      if (pid % 5 === 0) throw new Error('not permitted');
      signals.push(`${name} ${pid}`);
    },
  });
  const answer = await work(reader, signals);
  return { answer, signals, reads: [...new Set(reads)].sort() };
}

const hex = (value: number, digits: number) => value.toString(16).toUpperCase().padStart(digits, '0');
const LOOPBACK = '0100007F';
const ANY = '00000000';
const MAPPED = `0000000000000000FFFF0000${LOOPBACK}`;
const ANY6 = '0'.repeat(32);
const tcpLine = (index: number, local: string, localPort: number, remote: string, remotePort: number, state: string, inode: number) =>
  `  ${index}: ${local}:${hex(localPort, 4)} ${remote}:${hex(remotePort, 4)} ${state} 00000000:00000000 00:00000000 00000000  1000        0 ${inode} 1 0000000000000000 100 0 0 10 0`;
const HEADER = '  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode';

const stat = (pid: number, name: string, state: string, parent: number, ticks: number | string) =>
  `${pid} (${name}) ${state} ${parent} ${pid} ${parent} 0 -1 4194304 1 0 0 0 0 0 0 0 20 0 1 0 ${ticks} 0 0\n`;
const environ = (entries: string[]) => entries.map((entry) => `${entry}\0`).join('');

const PIDS = Array.from({ length: 34 }, (_, index) => 10 + index);

/** A computer whose processes hold sockets of each other. */
function randomProc(next: Next): Proc {
  const seldom = (chance: number) => next(chance) === 0;
  const proc: Proc = { 'self': { link: '10' }, 'net/arp': '', '1/stat': stat(1, 'systemd', 'S', 0, 1), '1/status': 'Name:\tsystemd\nUid:\t0\t0\n', '1/environ': { error: 'EACCES' } };
  const failure = () => ({ error: pick(next, ['EACCES', 'ENOENT', 'ESRCH', 'EIO']) });
  const count = 6 + next(PIDS.length - 6);
  for (const pid of PIDS.slice(0, count)) {
    const own = !seldom(6);
    proc[`${pid}/stat`] = seldom(20) ? pick(next, [failure(), '', 'garbage', `${pid} (x) S y`, stat(pid, 'x', 'S', 1, 'soon')])
      : stat(pid, pick(next, ['node', 'a (b) c', ') Z 7', 'caf\u00e9 \u{1f600}']), pick(next, ['S', 'S', 'S', 'S', 'R', 'D', 'Z', 'X']), pick(next, [1, 1, 10, 11, 12, pid - 1, pid]), 500 + pid);
    if (!seldom(12)) proc[`${pid}/status`] = `Name:\tnode\nUmask:\t0022\nUid:\t${own ? OWN_USER : 0}\t0\t0\t0\n`;
    if (!seldom(12)) proc[`${pid}/environ`] = !own || seldom(10) ? failure() : environ(['PATH=/usr/bin', ...pick(next, [[], [], [`KANGENTIC_TASK_ID=${TASK}`], [`KANGENTIC_TASK_ID=${OTHER_TASK}`, 'TOKEN=secret'], [`KANGENTIC_TASK_ID=${STRANGER}`], ['KANGENTIC_TASK_ID='], ['XKANGENTIC_TASK_ID=x', 'KANGENTIC_TASK_IDS=y']])]);
    if (!seldom(8)) proc[`${pid}/cwd`] = seldom(10) ? failure() : { link: pick(next, ['/home/dev/project', '/home/dev/project (deleted)', '/', '/home/dev/caf\u00e9']) };
    if (!seldom(8)) proc[`${pid}/exe`] = seldom(10) ? failure() : { link: pick(next, ['/usr/bin/node', '/usr/bin/tmux', '/usr/bin/tmux (deleted)', '/opt/tmux/bin/x', '/usr/bin/python3']) };
    if (!seldom(8)) proc[`${pid}/maps`] = `7f00 r-xp 00000000 08:01 1 /usr/lib/${pick(next, ['libc.so.6', 'libc.so.6', 'libX11.so.6.4.0', 'libgtk-3.so.0', 'libQt5Gui.so', 'libQt7Gui.so', 'libwayland-client.so.0', 'xlibxcb.so'])}\n`;
    if (!seldom(8)) proc[`${pid}/cmdline`] = pick(next, ['node\0server.js\0--token=secret\0', 'python3\0-m\0http.server\0', 'node\0missing.js', '', '\0', 'npm run dev\0\0\0', 'node\0/srv/node_modules/vite/bin/vite.js\0']);
    if (seldom(15)) proc[`${pid}/fd`] = failure();
    else {
      proc[`${pid}/fd/0`] = { link: '/dev/null' };
      proc[`${pid}/fd/1`] = pick<Entry>(next, [{ link: 'pipe:[77]' }, { link: 'socket:[x]' }, failure()]);
    }
  }
  const lines = { tcp: [HEADER], tcp6: [HEADER] };
  let inode = 1000;
  const holders = PIDS.slice(0, count).filter((pid) => `${pid}/fd/0` in proc);
  const add = (table: 'tcp' | 'tcp6', owner: number | null, ...row: [string, number, string, number, string]) => {
    inode += 1;
    lines[table].push(tcpLine(lines[table].length - 1, ...row, inode));
    if (owner !== null) proc[`${owner}/fd/${inode}`] = { link: `socket:[${inode}]` };
  };
  for (let index = 0; index < 1 + next(5); index += 1) {
    const [port, clientPort] = [5000 + index, 52000 + index];
    const listener = pick(next, holders);
    const mapped = seldom(3);
    if (mapped) add('tcp6', listener, ANY6, port, ANY6, 0, '0A');
    else add('tcp', listener, ANY, port, ANY, 0, '0a');
    if (seldom(4)) continue;
    const state = pick(next, ['01', '01', '01', '01', '06']);
    if (mapped) add('tcp6', pick(next, [listener, listener, pick(next, holders)]), MAPPED, port, MAPPED, clientPort, state);
    else add('tcp', listener, LOOPBACK, port, LOOPBACK, clientPort, state);
    add('tcp', pick(next, [...holders, null]), LOOPBACK, clientPort, LOOPBACK, port, state);
  }
  lines.tcp.push('  9: garbage', '');
  proc['net/tcp'] = seldom(20) ? failure() : lines.tcp.join('\n');
  if (!seldom(6)) proc['net/tcp6'] = seldom(20) ? failure() : lines.tcp6.join('\n');
  return proc;
}

/** One tagged process for each library that draws windows, and one with none. */
const windowed: Proc = Object.assign({}, ...['libX11.so.6', 'libxcb.so.1', 'libwayland-client.so.0', 'libgtk-3.so.0', 'libgtk-4.so.1', 'libQt5Gui.so.5', 'libQt6Gui.so.6', 'libxcb-shm.so.0', 'libgtk-5.so'].map((library, index) => {
  const pid = 11 + index;
  return {
    [`${pid}/stat`]: stat(pid, 'node', 'S', 1, 500 + pid),
    [`${pid}/status`]: `Name:\tnode\nUid:\t${OWN_USER}\t0\t0\t0\n`,
    [`${pid}/environ`]: environ([`KANGENTIC_TASK_ID=${TASK}`]),
    [`${pid}/cwd`]: { link: '/home/dev/project' },
    [`${pid}/exe`]: { link: '/usr/bin/node' },
    [`${pid}/maps`]: `7f00 r-xp 00000000 08:01 1 /usr/lib/${library}\n`,
  };
}));

/** A program and its child hold the same sockets, on both sides. */
const shared: Proc = {
  'net/tcp': [HEADER, tcpLine(0, ANY, 5000, ANY, 0, '0A', 1), tcpLine(1, LOOPBACK, 5000, LOOPBACK, 52000, '01', 2), tcpLine(2, LOOPBACK, 52000, LOOPBACK, 5000, '01', 3), ''].join('\n'),
  ...Object.fromEntries([[11, 1], [11, 2], [12, 1], [12, 2], [13, 3], [15, 3]].map(([pid, inode]) => [`${pid}/fd/${inode}`, { link: `socket:[${inode}]` }])),
};

const asProcess = (pid: number, startKey = String(500 + pid)): ScannedProcess => ({
  pid, ppid: 1, startKey, startedAtMs: null, tagValue: TASK, workingDirectory: pid % 7 === 0 ? null : '/home/dev/project',
});
const targets = (next: Next) => PIDS.slice(0, 20).filter(() => next(3) > 0).map((pid) => (next(8) === 0 ? asProcess(pid, pick(next, ['', '1'])) : asProcess(pid)));
/** Only what the original turns into an answer is recorded of a failure: its text is the system's. */
const failedStep = (error: unknown) => ({ failed: (error as { code: string | null }).code });
const files = { '/home/dev/project/server.js': '', '/srv/node_modules/vite/bin/vite.js': '' };

export default {
  'find-tag-in-environ': {
    call: (bytes: number[]) => linux.findTagInEnviron(Buffer.from(bytes)),
    inputs: [
      environ(['PATH=/usr/bin', `KANGENTIC_TASK_ID=${TASK}`, 'API_TOKEN=secret']), environ(['PATH=/usr/bin', 'NOT_KANGENTIC_TASK_ID=x']),
      environ(['KANGENTIC_TASK_ID=']), 'KANGENTIC_TASK_ID=', 'KANGENTIC_TASK_ID', '', '\0\0KANGENTIC_TASK_ID=late', 'KANGENTIC_TASK_ID=no end',
      environ(['KANGENTIC_TASK_ID=caf\u00e9', 'KANGENTIC_TASK_ID=second']), 'kangentic_task_id=x',
    ].map((text) => [[...Buffer.from(text)]]).concat([[[...Buffer.from('KANGENTIC_TASK_ID=a'), 0xff, 0]]]),
  },
  'parse-proc-stat': {
    call: linux.parseProcStat,
    inputs: [
      ['4242 (node (worker) x) S 4100 4242 4100 0 -1 4194304 1 0 0 0 0 0 0 0 20 0 1 0 987654 0 0'], [stat(7, ') Z 1', 'R', 3, 12)], ['garbage'], [''], ['1 (x)'], ['1 (x) S'],
      [stat(7, 'x', 'S', 3, '12x')], [stat(7, 'x', 'S', 3, '')], ['7 (\u{1f600}) S 3 1 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 55'], ['7 (x)S 3 1 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 55 66'],
    ],
  },
  'address-from-proc-hex': {
    call: linux.addressFromProcHex,
    inputs: [[LOOPBACK, true], ['7F000001', false], [MAPPED, true], ['0000000000000000000000000' + '1000000', true], ['20010DB8000000000000000000000001', false], ['0100', true], ['', true], ['ZZ00007F', true], ['0100007f', true]],
  },
  'parse-proc-net-tcp': {
    call: linux.parseProcNetTcp,
    inputs: [
      [[HEADER, tcpLine(0, LOOPBACK, 5037, ANY, 0, '0A', 1001), tcpLine(1, LOOPBACK, 5037, LOOPBACK, 52000, '01', 1002), tcpLine(2, LOOPBACK, 5037, LOOPBACK, 52000, '06', 0), '  9: garbage', ''].join('\n'), true],
      [[HEADER, tcpLine(0, MAPPED, 8080, MAPPED, 52001, '0a', 2)].join('\n'), true],
      [[HEADER, tcpLine(0, '7F000001', 1, '7F000001', 65535, '01', 2), tcpLine(1, 'ZZ', 1, ANY, 2, '01', 3)].join('\n'), false],
      [HEADER, true], ['', true],
    ],
  },
  'linux-scan': {
    platform: 'linux', files,
    call: (proc: Proc) => onProc(proc, async (reader) => shownScan(await reader.scan())),
    inputs: [...seeds(60, 100_000).map((next) => [randomProc(next)]), [{ '': { error: 'EACCES' } }], [{ self: { link: '1' } }], [windowed]],
  },
  'linux-connections': {
    platform: 'linux', files,
    call: (proc: Proc, listeners: ScannedProcess[], clients: ScannedProcess[]) => onProc(proc, (reader) => reader.connections(listeners, clients).catch(failedStep)),
    inputs: [
      ...seeds(70, 200_000).map((next) => {
        const pids = PIDS.filter(() => next(3) > 0);
        return [randomProc(next), pids.filter(() => next(2) === 0).map((pid) => asProcess(pid)), PIDS.filter(() => next(5) > 0).map((pid) => asProcess(pid))];
      }),
      [shared, [asProcess(11), asProcess(12)], [asProcess(13), asProcess(15)]],
      [shared, [asProcess(12)], [asProcess(13)]],
    ],
  },
  'linux-single': {
    platform: 'linux', files,
    call: (proc: Proc, processes: ScannedProcess[]) => onProc(proc, async (reader) => ({
      running: await Promise.all(processes.map((target) => reader.isRunning(target))),
      killed: [await Promise.all(processes.map((target) => reader.kill(target, 'graceful'))), await Promise.all(processes.map((target) => reader.kill(target, 'force')))],
      labels: [...await reader.describe(processes)].sort(([left], [right]) => left - right),
    })),
    inputs: seeds(40, 300_000).map((next) => [randomProc(next), targets(next)]),
  },
};
