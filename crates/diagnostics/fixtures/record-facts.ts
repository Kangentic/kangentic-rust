// The small facts: descriptors, the Linux zygote, reloads of a dead page, and holds of the database.
import {
  bucketDescriptorReading,
  bucketUptime,
  classifyDescriptorLink,
  createDescriptorTableProbe,
  getDescriptorKindsContext,
  readDescriptorKinds,
  readLowestFreeDescriptor,
  refreshDescriptorKinds,
  resetDescriptorKindsCache,
  type DescriptorKindCounts,
} from '../../../src/main/diagnostics/descriptor-table';
import { configureDebugDumpResolver, resolveDebugDumpDir } from '../../../src/main/diagnostics/debug-dump-resolver';
import {
  createLinuxGpuZygoteProbe,
  findUnsandboxedZygotePid,
  parseProcStat,
  readZygoteState,
} from '../../../src/main/diagnostics/linux-gpu-zygote';
import {
  createRendererReloadGate,
  formatHostMemoryDetailLine,
  isRecoverableRendererDeath,
} from '../../../src/main/diagnostics/renderer-recovery';
import {
  bucketWriteHold,
  buildSqliteBusyContext,
  longestRetrievalWriteHoldWithin,
  recordRetrievalWriteHold,
  resetRetrievalWriteHolds,
  type PtyHostHeld,
} from '../../../src/main/diagnostics/sqlite-busy-holders';
import type { DescriptorReading, HostMemorySample } from '../../../src/shared/types';

const MINUTE = 60;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

/** Each step is one reading. Says what the probe holds after it, and whether it was reported. */
function descriptorProbe(readings: DescriptorReading[], uptimes: number[]) {
  let index = 0;
  const happened: string[] = [];
  const probe = createDescriptorTableProbe({
    read: () => readings[index],
    uptimeSeconds: () => uptimes[Math.min(index, uptimes.length - 1)],
    readKinds: () => { happened.push('kinds'); },
    onHigh: (tags) => { happened.push(`report ${JSON.stringify(tags)}`); },
  });
  return readings.map((_, step) => {
    index = step;
    probe.tick();
    return { ...probe.reading(), tags: probe.tags(), happened: happened.splice(0) };
  });
}

/** Links of `/proc/self/fd` by name. `null` is one that closed during the read. */
function linuxKinds(links: Record<string, string | null> | null) {
  return readDescriptorKinds({
    platform: 'linux',
    listDirectory: () => {
      if (!links) throw new Error('EMFILE');
      return Object.keys(links);
    },
    readLink: (path) => {
      const target = links?.[path.slice('/proc/self/fd/'.length)];
      if (target === null || target === undefined) throw new Error('ENOENT');
      return target;
    },
    statDescriptor: () => { throw new Error('not on Linux'); },
  });
}

/** Each step is one look at the table by kind, for a report. */
function kindsContext(steps: (Record<string, string | null> | null)[], platform: NodeJS.Platform) {
  resetDescriptorKindsCache();
  const uptime = process.uptime;
  process.uptime = () => 26 * HOUR;
  try {
    return steps.map((links) => getDescriptorKindsContext(() => linuxKinds(links), platform));
  } finally {
    process.uptime = uptime;
  }
}

function keptKinds(socketCount: number, keptUptime: number) {
  resetDescriptorKindsCache();
  const counts = { ...(linuxKinds({}) as DescriptorKindCounts), socket: socketCount };
  refreshDescriptorKinds(() => counts, keptUptime);
  return getDescriptorKindsContext(() => null, 'linux');
}

function lowestFree(answer: number | string) {
  return readLowestFreeDescriptor({
    open: () => {
      if (typeof answer === 'number') return answer;
      throw Object.assign(new Error('open failed'), { code: answer });
    },
    close: () => { throw new Error('EBADF'); },
    devNull: 'null-device',
  });
}

const BROWSER = 3037;
const ZYGOTE = 3041;
const SANDBOXED = 3042;
const UNSANDBOXED_FLAGS = '/opt/app\0--type=zygote\0--no-zygote-sandbox\0--enable-crash-reporter\0';
const SANDBOXED_FLAGS = '/opt/app\0--type=zygote\0--enable-crash-reporter\0';
const stat = (pid: number, state: string, parent: number, name = 'app') => `${pid} (${name}) ${state} ${parent} ${parent} 0 -1 4194624\n`;
const LIMITS = [
  'Limit                     Soft Limit           Hard Limit           Units     ',
  'Max processes             123561               123561               processes ',
  'Max open files            1024                 524288               files     ',
  '',
].join('\n');

const healthy: Record<string, string> = {
  [`/proc/${BROWSER}/stat`]: stat(BROWSER, 'S', 1),
  [`/proc/${BROWSER}/cmdline`]: '/opt/app\0',
  [`/proc/${ZYGOTE}/stat`]: stat(ZYGOTE, 'S', BROWSER, 'my (weird) app'),
  [`/proc/${ZYGOTE}/cmdline`]: UNSANDBOXED_FLAGS,
  [`/proc/${SANDBOXED}/stat`]: stat(SANDBOXED, 'S', BROWSER),
  [`/proc/${SANDBOXED}/cmdline`]: SANDBOXED_FLAGS,
  '/proc/3067/stat': stat(3067, 'S', ZYGOTE),
  '/proc/3067/cmdline': UNSANDBOXED_FLAGS,
  '/proc/loadavg': '0.52 0.58 0.59 3/970 3041\n',
  '/proc/self/limits': LIMITS,
};
const withTasks = {
  ...healthy,
  [`/proc/${BROWSER}/task/${BROWSER}/children`]: `${SANDBOXED} ${ZYGOTE} `,
  [`/proc/${BROWSER}/task/3040/children`]: '',
};
const without = (files: Record<string, string>, start: string) => Object.fromEntries(Object.entries(files).filter(([path]) => !path.startsWith(start)));
const titled = {
  ...withTasks,
  [`/proc/${ZYGOTE}/cmdline`]: '/opt/app --type=zygote --no-zygote-sandbox --enable-crash-reporter\0\0\0',
  [`/proc/${SANDBOXED}/cmdline`]: '/opt/app --type=zygote --enable-crash-reporter\0\0\0',
};

/** `files` is what /proc holds, so it stands in the input and in the disk of the case. */
function zygote(_files: Record<string, string>, browserPid: number, discover: boolean) {
  const probe = createLinuxGpuZygoteProbe(browserPid);
  if (discover) probe.discover();
  return {
    found: findUnsandboxedZygotePid('/proc', browserPid),
    state: readZygoteState('/proc', ZYGOTE, browserPid),
    snapshot: probe.snapshot(),
  };
}

const sample = (overrides: Partial<HostMemorySample>): HostMemorySample => ({
  ts: '2026-09-16T14:24:24.000Z',
  platform: 'win32',
  commitLimitBytes: null,
  commitRemainingBytes: null,
  physicalTotalBytes: 34_060_931_072,
  physicalFreeBytes: 5_005_045_760,
  physicalAvailableBytes: null,
  ...overrides,
});

/** Each step is a hold told of, or a question for the longest one. */
function writeHolds(steps: ({ heldMs: number; at: number } | { askedAt: number; windowMs: number; ptyHost: PtyHostHeld })[]) {
  resetRetrievalWriteHolds();
  return steps.flatMap((step) => {
    if ('heldMs' in step) {
      recordRetrievalWriteHold(step.heldMs, step.at);
      return [];
    }
    return [{
      longest: longestRetrievalWriteHoldWithin(step.windowMs, step.askedAt),
      context: buildSqliteBusyContext(step.ptyHost, step.askedAt),
    }];
  });
}

function debugDump(overlay: boolean, projectRoot: string | null, dataDirectory: string | null) {
  configureDebugDumpResolver({ getProjectRoot: () => projectRoot, getActivityDebugOverlayEnabled: () => overlay });
  if (dataDirectory === null) delete process.env.KANGENTIC_DATA_DIR;
  else process.env.KANGENTIC_DATA_DIR = dataDirectory;
  return resolveDebugDumpDir() ?? null;
}

const debugDumpInputs = (root: string, data: string): Parameters<typeof debugDump>[] => [
  [false, root, null], [true, root, null], [true, null, null], [true, '', data], [true, null, data], [false, root, data], [true, root, data], [false, root, ''],
];

const links = {
  0: '/dev/null', 1: '/dev/pts/3', 2: 'socket:[48213]', 3: 'pipe:[9912]', 4: 'anon_inode:[eventfd]', 5: 'anon_inode:[eventpoll]',
  6: 'anon_inode:inotify', 7: 'anon_inode:[timerfd]', 8: '/memfd:v8-heap (deleted)', 9: '/dev/shm/.org.chromium.abc',
  10: '/home/dev/projects/caf\u00e9/config.json', 11: 'net:[4026531840]', 12: null, 13: 'socket:[1]', 14: '',
};

export default {
  'descriptor-reading-bucket': {
    call: bucketDescriptorReading,
    inputs: [0, 63, 64, 255, 256, 1023, 1024, 2047, 2048, 4095, 4096, 8191, 8192, 20000, 'full', null].map((reading) => [reading as DescriptorReading]),
  },
  'uptime-bucket': {
    call: bucketUptime,
    inputs: [0, 10 * MINUTE - 0.5, 10 * MINUTE, HOUR, 4 * HOUR, 12 * HOUR, DAY, 3 * DAY - 1, 3 * DAY].map((seconds) => [seconds]),
  },
  'descriptor-link-kind': {
    call: classifyDescriptorLink,
    inputs: [...Object.values(links).filter((link) => link !== null), '/dev', '/devices', '/dev/shm', 'anon_inode:', 'anon_inode:[eventfd] '].map((link) => [link]),
  },
  'descriptor-probe': {
    call: descriptorProbe,
    inputs: [
      [[300, 900, 120, null], [5 * HOUR]],
      [[9000, 'full', 50], [0]],
      [[2047, 2048, 100, 5000, 'full'], [MINUTE, HOUR, DAY, 2 * DAY, 4 * DAY]],
      [['full'], [0]],
      [[null, 0, 10], [0]],
    ],
  },
  'lowest-free-descriptor': { call: lowestFree, inputs: [[412], ['EMFILE'], ['ENFILE'], ['ENOENT']] },
  'linux-descriptor-kinds': { call: linuxKinds, inputs: [[links], [{}], [null]] },
  'descriptor-kinds-context': {
    call: kindsContext,
    inputs: [[[null, links, null, { 0: 'socket:[1]' }], 'linux'], [[links], 'win32']],
  },
  'kept-descriptor-kinds': { call: keptKinds, inputs: [[7000, 26 * HOUR], [0, 0]] },
  'proc-stat': {
    call: parseProcStat,
    inputs: [['123 (my (weird) name) Z 45 45 45 0 -1'], [stat(1, 'S', 2)], [''], ['123 no parens here'], ['123 (app) S notanumber'], ['1 (app)'], ['1 (app) S'], ['1 (app)\tS\t 7']],
  },
  'linux-gpu-zygote': {
    call: zygote,
    files: (files: Record<string, string>) => files,
    platform: 'linux',
    inputs: [
      [withTasks, BROWSER, true],
      [withTasks, BROWSER, false],
      [healthy, BROWSER, true],
      [titled, BROWSER, true],
      [withTasks, 9999, true],
      [without(healthy, `/proc/${ZYGOTE}/`), BROWSER, true],
      [{ ...withTasks, [`/proc/${ZYGOTE}/stat`]: stat(ZYGOTE, 'Z', BROWSER) }, BROWSER, true],
      [{ ...withTasks, [`/proc/${ZYGOTE}/stat`]: stat(ZYGOTE, 'X', BROWSER) }, BROWSER, true],
      [{ ...withTasks, [`/proc/${ZYGOTE}/stat`]: stat(ZYGOTE, 'S', 1) }, BROWSER, true],
      [{ ...withTasks, [`/proc/${ZYGOTE}/stat`]: 'garbage' }, BROWSER, true],
      [{ ...withTasks, '/proc/loadavg': '0.52 0.58 0.59 3 3041\n' }, BROWSER, true],
      [{ ...withTasks, '/proc/loadavg': '0.52 0.58 0.59 3/ 3041\n' }, BROWSER, true],
      [{ ...withTasks, '/proc/loadavg': '0.52 0.58 0.59 3/x 3041\n' }, BROWSER, true],
      [{ ...withTasks, '/proc/loadavg': '' }, BROWSER, true],
      [{ ...withTasks, '/proc/self/limits': 'Limit\nMax processes             unlimited            unlimited            processes \n' }, BROWSER, true],
      [{ ...withTasks, '/proc/self/limits': 'Limit\nMax processes' }, BROWSER, true],
      [{ ...withTasks, '/proc/self/limits': 'Limit\nMax open files 1024' }, BROWSER, true],
      [{}, BROWSER, true],
    ],
  },
  'recoverable-renderer-death': {
    call: isRecoverableRendererDeath,
    inputs: (['oom', 'crashed', 'clean-exit', 'abnormal-exit', 'killed', 'launch-failed', 'integrity-failure', 'memory-eviction'] as Parameters<typeof isRecoverableRendererDeath>[0][]).map((reason) => [reason]),
  },
  'renderer-reload-gate': {
    call: (times: number[]) => {
      const gate = createRendererReloadGate();
      return times.map((time) => gate.tryReload(time));
    },
    inputs: [[[0, 1000, 2000, 3000, 4000]], [[0, 100, 200, 599_999, 600_000, 600_001, 600_100]]],
  },
  'host-memory-detail-line': {
    call: formatHostMemoryDetailLine,
    inputs: [
      [null],
      [sample({})],
      [sample({ commitRemainingBytes: 2_256_896 })],
      [sample({ commitRemainingBytes: 0 })],
      [sample({ commitRemainingBytes: 1.5 * 1024 * 1024, physicalAvailableBytes: 9 * 1024 * 1024 })],
      [sample({ platform: 'linux', physicalAvailableBytes: 3_072 * 1024 * 1024 })],
    ],
  },
  'write-hold-bucket': {
    call: bucketWriteHold,
    inputs: [null, 0, 999.9, 1_000, 4_999, 5_000, 9_999, 10_000, 29_999, 30_000].map((held) => [held]),
  },
  'retrieval-write-holds': {
    call: writeHolds,
    inputs: [
      [[{ askedAt: 0, windowMs: 1000, ptyHost: 'unknown' }]],
      [[
        { heldMs: 7_000, at: 1_000 }, { heldMs: 2_000, at: 20_000 }, { heldMs: -1, at: 20_000 },
        { askedAt: 31_000, windowMs: 30_000, ptyHost: 'yes' }, { askedAt: 31_001, windowMs: 30_000, ptyHost: 'no' },
        { askedAt: 60_000, windowMs: 30_000, ptyHost: 'no' },
      ]],
      [[{ heldMs: 40_000, at: 0 }, ...Array.from({ length: 64 }, (_, index) => ({ heldMs: index, at: 1 })), { askedAt: 2, windowMs: 1000, ptyHost: 'no' }]],
    ],
  },
  'debug-dump-directory-windows': { call: debugDump, platform: 'win32', inputs: debugDumpInputs('C:\\Repos\\app', 'C:\\data\\copy') },
  'debug-dump-directory-linux': { call: debugDump, platform: 'linux', inputs: debugDumpInputs('/repos/app', '/data/copy/') },
};
