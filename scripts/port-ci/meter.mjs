// What a job of the workflow used at its peak: memory, disk and minutes. Each job prints it at its end, so a job that
// comes near the limit of its computer is seen before it fails.
import fs from 'node:fs';
import os from 'node:os';

const GIGABYTE = 1024 ** 3;
const GROUP = '/sys/fs/cgroup';

/** What the programs of a container hold, without the files that Linux keeps in its cache. Nothing outside of one. */
export function groupMemory(read = (file) => fs.readFileSync(file, 'utf8')) {
  try {
    // Only a group with a limit of its own has this file. The computer itself has none.
    read(`${GROUP}/memory.max`);
    const stat = read(`${GROUP}/memory.stat`);
    const bytes = (name) => Number(new RegExp(`^${name} (\\d+)$`, 'm').exec(stat)?.[1] ?? 0);
    return bytes('anon') + bytes('shmem');
  } catch {
    return undefined;
  }
}

/** What Linux could still give away. `os.freemem` counts the cache as taken there. */
function availableMemory() {
  if (process.platform !== 'linux') return os.freemem();
  const kilobytes = /^MemAvailable:\s+(\d+) kB$/m.exec(fs.readFileSync('/proc/meminfo', 'utf8'))?.[1];
  return kilobytes ? Number(kilobytes) * 1024 : os.freemem();
}

const memoryNow = () => groupMemory() ?? os.totalmem() - availableMemory();

export function openMeter(folder, { memory = memoryNow, freeDisk = () => { const { bavail, bsize } = fs.statfsSync(folder); return bavail * bsize; }, now = Date.now, every = 2000 } = {}) {
  const started = now();
  const freeAtStart = freeDisk();
  let peak = 0;
  let leastFree = freeAtStart;
  const look = () => {
    peak = Math.max(peak, memory());
    leastFree = Math.min(leastFree, freeDisk());
  };
  look();
  const timer = setInterval(look, every);
  timer.unref();
  return {
    look,
    end() {
      clearInterval(timer);
      look();
      return { minutes: (now() - started) / 60_000, peakMemory: peak / GIGABYTE, usedDisk: (freeAtStart - leastFree) / GIGABYTE, freeDisk: leastFree / GIGABYTE };
    },
  };
}

export function meterLine({ minutes, peakMemory, usedDisk, freeDisk }) {
  return `${minutes.toFixed(1)} minutes, ${peakMemory.toFixed(1)} GB of memory at the peak, ${usedDisk.toFixed(1)} GB of disk used, ${freeDisk.toFixed(1)} GB left`;
}

export function computerLine(folder) {
  const { bavail, bsize } = fs.statfsSync(folder);
  return `${os.type()} ${os.release()}, ${os.availableParallelism()} processors, ${(os.totalmem() / GIGABYTE).toFixed(1)} GB of memory, ${((bavail * bsize) / GIGABYTE).toFixed(1)} GB of disk free`;
}
