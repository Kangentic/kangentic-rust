/**
 * What `system.mjs` reads from Windows, read from `/proc` in the test container (`scripts/port-box.mjs bench`). A number
 * from there never stands beside one from Windows.
 */
import fs from 'node:fs';
import path from 'node:path';

/** `CLK_TCK` of every Linux the container runs on. */
const TICKS_PER_SECOND = 100;
const MS_PER_TICK = 1000 / TICKS_PER_SECOND;

/** One line of `/proc/<pid>/stat`. A name can hold spaces and brackets, so the rest is counted from the last bracket. */
export function readStat(text) {
  const end = text.lastIndexOf(')');
  const fields = text.slice(end + 2).split(' ');
  return {
    pid: Number.parseInt(text, 10),
    name: text.slice(text.indexOf('(') + 1, end),
    parentPid: Number(fields[1]),
    cpuMs: (Number(fields[11]) + Number(fields[12])) * MS_PER_TICK,
    threads: Number(fields[17]),
    startedAt: BigInt(fields[19]),
  };
}

/** Bytes of the fields of a `smaps_rollup`, which has them in kB. */
export function readRollup(text) {
  const field = (name) => Number(new RegExp(`^${name}:\\s+(\\d+) kB$`, 'm').exec(text)?.[1] ?? 0) * 1024;
  return { privateBytes: field('Private_Clean') + field('Private_Dirty'), shareBytes: field('Pss') };
}

function read(file) {
  try {
    return fs.readFileSync(file, 'utf8');
  } catch {
    // It ended since the list was read, or it is somebody else's.
    return '';
  }
}

const rollupOf = (pid) => readRollup(read(`/proc/${pid}/smaps_rollup`));

/** As `readProcesses` of `system.mjs`. Memory is read when it is asked for, because the kernel walks every page for it. */
export function readProcesses() {
  return fs.readdirSync('/proc').filter((name) => /^\d+$/.test(name)).flatMap((name) => {
    const text = read(`/proc/${name}/stat`);
    if (!text) return [];
    const stat = readStat(text);
    let rollup;
    const memory = () => { rollup ??= rollupOf(stat.pid); return rollup; };
    return [{
      ...stat,
      // The kernel cuts a name after 15 letters.
      name: path.basename(executableOf(stat.pid) ?? stat.name),
      exactCpuMs: stat.cpuMs,
      get privateBytes() { return memory().privateBytes; },
      /** Linux counts nothing like the commit of Windows. This is its share of the pages it has with others too. */
      get commitBytes() { return memory().shareBytes; },
    }];
  });
}

export function executableOf(pid) {
  try {
    return fs.readlinkSync(`/proc/${pid}/exe`);
  } catch {
    return null;
  }
}

/** Chromium writes a title over its own, with spaces, so both kinds are joined with spaces. */
export function commandLineOf(pid) {
  return read(`/proc/${pid}/cmdline`).split('\0').filter(Boolean).join(' ');
}

/** The processor time of the whole container so far, and what its limit held up. Everything else on the computer is not in it. */
export function containerUse(folder = '/sys/fs/cgroup') {
  const stat = read(path.join(folder, 'cpu.stat'));
  const field = (name) => Number(new RegExp(`^${name} (\\d+)$`, 'm').exec(stat)?.[1] ?? 0);
  return {
    busyMs: field('usage_usec') / 1000,
    heldUpMs: field('throttled_usec') / 1000,
    /** Without the cache of files, which the kernel gives back. */
    memoryBytes: Number(/^anon (\d+)$/m.exec(read(path.join(folder, 'memory.stat')))?.[1] ?? 0),
  };
}
