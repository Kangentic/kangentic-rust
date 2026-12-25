// The Linux machine Docker Desktop runs its containers in, as far as its memory goes.
//
// It keeps the files it read as cache, up to 10 GB after a run, and Windows gets none of that back by itself. So
// port-box.mjs asks it to let go of the cache after every run, and every few minutes of a long one. That stops
// nothing and changes no setting. It makes the next read of a file slow, so it waits while a container of the user
// runs, or another Linux system of WSL: they all share one kernel, and so one cache.
import { spawnSync } from 'node:child_process';
import { PLACES, runDocker } from './docker.mjs';

/** The name of Docker's machine among the Linux systems of WSL. */
const MACHINE = 'docker-desktop';
const GIGABYTE_IN_KILOBYTES = 1024 ** 2;
const LOOK_EVERY = 20_000;
const GIVE_BACK_EVERY = 3 * 60_000;

/** The second one matters: Windows gets back only whole blocks, and the free memory lies in pieces. */
const LET_GO = 'sync; echo 3 > /proc/sys/vm/drop_caches; echo 1 > /proc/sys/vm/compact_memory';

/** Runs a command in the machine. Only after `docker ps` answered, or it would start a machine that is off. */
function runInMachine(args) {
  const { status, stdout, error } = spawnSync('wsl', ['-d', MACHINE, '--', ...args], { encoding: 'utf8', windowsHide: true, timeout: 60_000 });
  return { status: error ? null : status, stdout: stdout ?? '' };
}

/** The Linux systems of WSL that run, or nothing when it does not say. WSL writes this list in UTF-16. */
function runningSystems() {
  const { status, stdout, error } = spawnSync('wsl', ['--list', '--running', '--quiet'], { encoding: 'utf16le', windowsHide: true, timeout: 60_000 });
  return error || status !== 0 ? undefined : stdout.split(/\r?\n/).map((name) => name.trim()).filter(Boolean);
}

/** What `/proc/meminfo` says, in GB: all that is taken, and how much of it is only cache. */
export function memoryOf(text) {
  const kilobytes = (name) => Number(text.match(new RegExp(`^${name}:\\s+(\\d+) kB$`, 'm'))?.[1] ?? Number.NaN);
  const used = (kilobytes('MemTotal') - kilobytes('MemFree')) / GIGABYTE_IN_KILOBYTES;
  const cache = (kilobytes('Buffers') + kilobytes('Cached') + kilobytes('SReclaimable')) / GIGABYTE_IN_KILOBYTES;
  return Number.isFinite(used) && Number.isFinite(cache) ? { used, cache } : undefined;
}

export function openMachine({ docker = runDocker, inside = runInMachine, systems = runningSystems, platform = process.platform } = {}) {
  let peak;

  /** The names of the containers that run, or nothing when Docker does not answer. */
  function running() {
    if (platform !== 'win32') return undefined;
    const { status, stdout } = docker(['ps', '--format', '{{.Names}}']);
    return status === 0 ? stdout.split(/\r?\n/).filter(Boolean) : undefined;
  }

  function look() {
    if (!running()) return undefined;
    const { status, stdout } = inside(['cat', '/proc/meminfo']);
    const found = status === 0 ? memoryOf(stdout) : undefined;
    if (found && !(peak?.used >= found.used)) peak = found;
    return found;
  }

  /** Whether it let go of the cache. */
  function giveBack() {
    const names = running();
    if (!names || names.some((name) => !PLACES.includes(name))) return false;
    const others = systems()?.filter((name) => name !== MACHINE);
    if (!others || others.length > 0) return false;
    return inside(['sh', '-c', LET_GO]).status === 0;
  }

  return {
    giveBack,
    /** Looks and gives back until the function it returns is called. */
    watch() {
      const timers = [setInterval(look, LOOK_EVERY), setInterval(giveBack, GIVE_BACK_EVERY)];
      return () => timers.forEach(clearInterval);
    },
    /** Gives back a last time, and says in one line what the machine used. */
    end() {
      const before = look();
      const hasGivenBack = giveBack();
      const after = look();
      if (!before || !after) return undefined;
      const most = `Docker's whole machine used ${peak.used.toFixed(1)} GB at its peak, ${peak.cache.toFixed(1)} of them file cache`;
      return hasGivenBack
        ? `${most}. It has ${after.used.toFixed(1)} GB now, after it let go of the cache`
        : `${most}. It keeps ${after.used.toFixed(1)} GB, because another container or Linux system runs, or it did not answer`;
    },
  };
}
