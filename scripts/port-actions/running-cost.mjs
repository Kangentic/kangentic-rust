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
import { programProcesses, readProcesses } from '../port-bench/system.mjs';

const SYSTEM_PROCESS_INFORMATION = 5;
const STATUS_INFO_LENGTH_MISMATCH = 0xc0000004;
/** Where SYSTEM_PROCESS_INFORMATION and its SYSTEM_THREAD_INFORMATION keep the counts, on 64-bit Windows. */
const THREAD_COUNT = 4;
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
      counts.set(pid, {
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

/** The same from `/proc`. A process that ended since the list was read is left out. */
function readLinuxCounts(pids) {
  const counts = new Map();
  for (const pid of pids) {
    try {
      const io = fs.readFileSync(`/proc/${pid}/io`, 'utf8');
      const field = (name) => Number(new RegExp(`^${name}: (\\d+)$`, 'm').exec(io)?.[1] ?? 0);
      const threads = new Map(fs.readdirSync(`/proc/${pid}/task`).map((thread) => {
        const status = fs.readFileSync(`/proc/${pid}/task/${thread}/status`, 'utf8');
        return [thread, [...status.matchAll(/ctxt_switches:\s+(\d+)/g)].reduce((sum, match) => sum + Number(match[1]), 0)];
      }));
      counts.set(pid, { writes: field('syscw'), writtenBytes: field('wchar'), diskBytes: field('write_bytes'), threads });
    } catch (error) {
      if (!['ENOENT', 'ESRCH'].includes(error.code)) throw error;
    }
  }
  return counts;
}

/** What a set of processes added between two readings. A process or thread that is new counts whole. */
export function countsSince(before, after) {
  const total = { writes: 0, writtenBytes: 0, diskBytes: 0, switches: 0 };
  for (const [pid, now] of after) {
    const then = before.get(pid);
    total.writes += now.writes - (then?.writes ?? 0);
    total.writtenBytes += now.writtenBytes - (then?.writtenBytes ?? 0);
    total.diskBytes += (now.diskBytes ?? 0) - (then?.diskBytes ?? 0);
    for (const [thread, switches] of now.threads) total.switches += switches - (then?.threads.get(thread) ?? 0);
  }
  return total;
}

/** The processes of a program, without the agents and shells it runs. */
const pidsOf = (running) => new Set(programProcesses(readProcesses(), running.root, running.options).program.map((entry) => entry.pid));

/** Watch a program for `milliseconds`, and say what it cost in a minute and in a second. */
export async function watchCost(running, home, milliseconds) {
  const changes = new Map();
  const watcher = fs.watch(home, { recursive: true }, (_kind, name) => {
    if (name) changes.set(path.normalize(name), (changes.get(path.normalize(name)) ?? 0) + 1);
  });
  watcher.on('error', () => {});
  const startedAt = performance.now();
  const before = readCounts(pidsOf(running));
  await sleep(milliseconds);
  const after = readCounts(pidsOf(running));
  const seconds = (performance.now() - startedAt) / 1000;
  watcher.close();
  const { writes, writtenBytes, diskBytes, switches } = countsSince(before, after);
  return {
    kilobytesPerMinute: (writtenBytes / 1024 / seconds) * 60,
    ...(process.platform === 'linux' ? { diskKilobytesPerMinute: (diskBytes / 1024 / seconds) * 60 } : {}),
    writesPerMinute: (writes / seconds) * 60,
    wakeUpsPerSecond: switches / seconds,
    changedFiles: [...changes].sort((left, right) => right[1] - left[1]).slice(0, 12),
  };
}
