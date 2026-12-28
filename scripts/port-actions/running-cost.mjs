/**
 * What the system counts for a program while it runs: bytes and operations written, and how often its threads were
 * put on a processor. `scripts/port-bench/system.mjs` reads the same lists and leaves these out.
 *
 * It counts every write of a process, so one into a pipe or a socket is in it too. The files that changed in the
 * home folder are named beside it. Linux, in the test container, also says what reached the disk.
 */
import fs from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { sleep } from '../port-bench/cdp.mjs';
import { kindOfProcess } from '../port-bench/numbers.mjs';
import { commandLineOf, programProcesses, readProcesses } from '../port-bench/system.mjs';

const SYSTEM_PROCESS_INFORMATION = 5;
const STATUS_INFO_LENGTH_MISMATCH = 0xc0000004;
/** Where SYSTEM_PROCESS_INFORMATION and its SYSTEM_THREAD_INFORMATION keep the counts, on 64-bit Windows. */
const THREAD_COUNT = 4;
const PROCESS_CREATED = 32;
const PROCESS_ID = 80;
const WRITE_OPERATIONS = 216;
const WRITTEN_BYTES = 240;
const THREADS = 256;
const THREAD_BYTES = 80;
const THREAD_CREATED = 16;
const THREAD_ID = 48;
const THREAD_SWITCHES = 64;

let listProcesses = null;
let buffer = Buffer.alloc(4 * 1024 * 1024);

/** The counts of each process. Its key holds its start too, because the system gives the number of an ended one away again. */
function readCounts(pids) {
  if (process.platform === 'linux') return readLinuxCounts(pids);
  if (!listProcesses) {
    const koffi = createRequire(import.meta.url)('koffi');
    listProcesses = koffi.load('ntdll.dll').func('uint32_t NtQuerySystemInformation(int, void *, uint32_t, _Out_ uint32_t *)');
  }
  const needed = [0];
  let status = listProcesses(SYSTEM_PROCESS_INFORMATION, buffer, buffer.length, needed);
  while (status === STATUS_INFO_LENGTH_MISMATCH) {
    buffer = Buffer.alloc(needed[0] + 1024 * 1024);
    status = listProcesses(SYSTEM_PROCESS_INFORMATION, buffer, buffer.length, needed);
  }
  if (status !== 0) throw new Error(`Windows refused the process list (0x${status.toString(16)})`);
  const counts = new Map();
  for (let offset = 0; ;) {
    const pid = Number(buffer.readBigUInt64LE(offset + PROCESS_ID));
    if (pids.has(pid)) {
      const threads = new Map();
      for (let index = 0; index < buffer.readUInt32LE(offset + THREAD_COUNT); index += 1) {
        const thread = offset + THREADS + index * THREAD_BYTES;
        threads.set(`${buffer.readBigUInt64LE(thread + THREAD_ID)}:${buffer.readBigInt64LE(thread + THREAD_CREATED)}`, buffer.readUInt32LE(thread + THREAD_SWITCHES));
      }
      counts.set(`${pid}:${buffer.readBigInt64LE(offset + PROCESS_CREATED)}`, {
        writes: Number(buffer.readBigInt64LE(offset + WRITE_OPERATIONS)),
        writtenBytes: Number(buffer.readBigInt64LE(offset + WRITTEN_BYTES)),
        threads,
      });
    }
    const next = buffer.readUInt32LE(offset);
    if (next === 0) return counts;
    offset += next;
  }
}

/** What `read` gives, or null when its process or thread has ended since the list was read. */
function unlessEnded(read) {
  try {
    return read();
  } catch (error) {
    if (!['ENOENT', 'ESRCH'].includes(error.code)) throw error;
    return null;
  }
}

/** The same from `/proc`. */
function readLinuxCounts(pids) {
  const counts = new Map();
  for (const pid of pids) {
    unlessEnded(() => {
      const io = fs.readFileSync(`/proc/${pid}/io`, 'utf8');
      const field = (name) => Number(new RegExp(`^${name}: (\\d+)$`, 'm').exec(io)?.[1] ?? 0);
      const stat = fs.readFileSync(`/proc/${pid}/stat`, 'utf8');
      // The name can hold spaces, so count from the bracket that ends it. That is field 2, and the start is field 22.
      const startedAt = stat.slice(stat.lastIndexOf(')') + 2).split(' ')[19];
      const threads = new Map();
      for (const thread of fs.readdirSync(`/proc/${pid}/task`)) {
        const status = unlessEnded(() => fs.readFileSync(`/proc/${pid}/task/${thread}/status`, 'utf8'));
        if (status !== null) threads.set(thread, [...status.matchAll(/ctxt_switches:\s+(\d+)/g)].reduce((sum, match) => sum + Number(match[1]), 0));
      }
      counts.set(`${pid}:${startedAt}`, { writes: field('syscw'), writtenBytes: field('wchar'), diskBytes: field('write_bytes'), threads });
    });
  }
  return counts;
}

/** What a set of processes added between two readings. A process or thread that is new counts whole. */
export function countsSince(before, after) {
  const total = { writes: 0, writtenBytes: 0, diskBytes: 0, switches: 0 };
  for (const [key, now] of after) {
    const then = before.get(key);
    total.writes += now.writes - (then?.writes ?? 0);
    total.writtenBytes += now.writtenBytes - (then?.writtenBytes ?? 0);
    total.diskBytes += (now.diskBytes ?? 0) - (then?.diskBytes ?? 0);
    for (const [thread, switches] of now.threads) total.switches += switches - (then?.threads.get(thread) ?? 0);
  }
  return total;
}

/** The processes of a program, without the agents and shells it runs, and what each one is. */
const kindsOf = (running) => new Map(programProcesses(readProcesses(), running.root, running.options).program
  .map((entry) => [entry.pid, kindOfProcess(entry.name, commandLineOf(entry.pid))]));

const inMinutes = ({ writes, writtenBytes, diskBytes, switches }, seconds) => ({
  kilobytesPerMinute: (writtenBytes / 1024 / seconds) * 60,
  ...(process.platform === 'linux' ? { diskKilobytesPerMinute: (diskBytes / 1024 / seconds) * 60 } : {}),
  writesPerMinute: (writes / seconds) * 60,
  wakeUpsPerSecond: switches / seconds,
});

/** The same for each kind of process, the one that writes most first. */
export function costByKind(before, after, kinds, seconds) {
  const names = [...new Set(kinds.values())];
  return names.map((kind) => {
    const those = new Map([...after].filter(([key]) => kinds.get(Number(key.split(':')[0])) === kind));
    return { kind, ...inMinutes(countsSince(before, those), seconds) };
  }).sort((left, right) => right.kilobytesPerMinute - left.kilobytesPerMinute);
}

/** One line for each kind of process. */
export function costParts(parts) {
  return parts.map(({ kind, kilobytesPerMinute, diskKilobytesPerMinute, writesPerMinute, wakeUpsPerSecond }) => (
    `${kind}: ${Math.round(kilobytesPerMinute)} KB${diskKilobytesPerMinute === undefined ? '' : ` (${Math.round(diskKilobytesPerMinute)} KB to the disk)`} in ${Math.round(writesPerMinute)} writes a minute, ${wakeUpsPerSecond.toFixed(1)} wake-ups a second`
  ));
}

/** Watch a program for `milliseconds`, and say what it cost in a minute and in a second. */
export async function watchCost(running, home, milliseconds) {
  const changes = new Map();
  const watcher = fs.watch(home, { recursive: true }, (_kind, name) => {
    if (name) changes.set(path.normalize(name), (changes.get(path.normalize(name)) ?? 0) + 1);
  });
  watcher.on('error', () => {});
  const startedAt = performance.now();
  const before = readCounts(new Set(kindsOf(running).keys()));
  await sleep(milliseconds);
  const kinds = kindsOf(running);
  const after = readCounts(new Set(kinds.keys()));
  const seconds = (performance.now() - startedAt) / 1000;
  watcher.close();
  return {
    ...inMinutes(countsSince(before, after), seconds),
    parts: costByKind(before, after, kinds, seconds),
    changedFiles: [...changes].sort((left, right) => right[1] - left[1]).slice(0, 12),
  };
}
