import type { ProcessScan, ScannedProcess } from '../../../../../../src/main/pty/process-tag/process-scan';
import { numbers, pick } from './random';

export const TASK = '7a1f2c3d-4b5e-4f60-8a71-92b3c4d5e6f7';
export const OTHER_TASK = '0b1c2d3e-4f50-4617-8829-3a4b5c6d7e8f';
export const STRANGER = '3f2b8c1e-5d7a-4c9b-8e1f-000000000001';
export const MAIN_PID = 1000;
export const PROJECT = '/home/dev/project';
export const WORKTREE = `${PROJECT}/.kangentic/worktrees/task-1`;
export const TASKS = [
  [TASK, { directories: [PROJECT, WORKTREE], worktreePath: WORKTREE }],
  [OTHER_TASK, { directories: ['/home/dev/other'], worktreePath: null }],
] as const;

type Next = (limit: number) => number;

/** One time in `chance`. */
const seldom = (next: Next, chance: number): boolean => next(chance) === 0;

/** A made-up computer: main at 1000 under a shell, live terminals at 1100 and 1200, and tasks' processes around them. */
export function randomProcesses(next: Next, options: { commit?: boolean } = {}): ScannedProcess[] {
  const pids = [1, 900, MAIN_PID, 1100, 1200, ...Array.from({ length: 6 + next(9) }, (_, index) => 2001 + index)];
  if (seldom(next, 4)) pids.push(3);
  const hasTimes = seldom(next, 2);
  return pids.map((pid, index): ScannedProcess => {
    const own = pid >= 2001 || pid === 3;
    const parent = own
      ? pick(next, [1, 1, 777, 900, MAIN_PID, 1100, 1200, ...pids.slice(5), ...pids.slice(5, index)])
      : pid === 1 ? 0 : pid === 900 ? 1 : pid === MAIN_PID ? 900 : MAIN_PID;
    const scanned: ScannedProcess = {
      pid,
      ppid: parent,
      startKey: seldom(next, 20) ? '' : `s${pid}`,
      startedAtMs: hasTimes && !seldom(next, 8) ? (own ? 500 + next(300) : 100 + index) : null,
      tagValue: own ? pick(next, [TASK, TASK, TASK, TASK, TASK, OTHER_TASK, STRANGER, null, '']) : pid >= 1100 ? pick(next, [TASK, STRANGER]) : null,
    };
    if (!own) return withCommit(next, scanned, options);
    scanned.workingDirectory = pick(next, [WORKTREE, WORKTREE, WORKTREE, `${WORKTREE}/web`, PROJECT, PROJECT, '/home/dev/other', '/home/dev', null, '']);
    if (seldom(next, 14)) scanned.environmentWithheld = true;
    if (scanned.environmentWithheld) scanned.tagValue = null;
    if (seldom(next, 14)) scanned.environmentUnreadable = true;
    if (seldom(next, 20)) scanned.exited = true;
    if (seldom(next, 7)) scanned.role = pick(next, ['visible-app', 'multiplexer', 'console-host']);
    return withCommit(next, scanned, options);
  });
}

function withCommit(next: Next, scanned: ScannedProcess, options: { commit?: boolean }): ScannedProcess {
  if (!options.commit || seldom(next, 10)) return scanned;
  return { ...scanned, commitBytes: seldom(next, 10) ? null : (1 + next(8)) * 1_000_000 };
}

/** The same computer a second later: some processes are gone, and a few are new. */
export function later(next: Next, processes: ScannedProcess[]): ScannedProcess[] {
  const left = processes.filter((scanned) => scanned.pid < 2001 || !seldom(next, 4));
  const fresh = randomProcesses(next).filter((scanned) => scanned.pid >= 2001 && seldom(next, 6)).map((scanned) => ({ ...scanned, startKey: `new${scanned.pid}` }));
  const taken = new Set(fresh.map((scanned) => scanned.pid));
  return [...left.filter((scanned) => !taken.has(scanned.pid)), ...fresh];
}

/** Connections between processes that are there, and one that is not. */
export function randomConnections(next: Next, processes: ScannedProcess[]): { pairs: Array<{ listenerPid: number; clientPid: number }>; listeningPids: number[] } {
  const pids = [...processes.map((scanned) => scanned.pid).filter((pid) => pid >= MAIN_PID), 4242];
  return {
    pairs: Array.from({ length: next(4) }, () => ({ listenerPid: pick(next, pids), clientPid: pick(next, pids) })),
    listeningPids: pids.filter(() => seldom(next, 6)),
  };
}

export const seeds = (count: number, first = 1): Next[] => Array.from({ length: count }, (_, index) => numbers(first + index * 7919));

/** A process with a value for every field, so an absent one and a missing one read the same. */
const shown = (scanned: ScannedProcess) => ({
  pid: scanned.pid,
  parent: scanned.ppid,
  startKey: scanned.startKey,
  startedAtMs: scanned.startedAtMs,
  tag: scanned.tagValue,
  folder: scanned.workingDirectory ?? null,
  flags: [scanned.environmentWithheld && 'withheld', scanned.environmentUnreadable && 'unreadable', scanned.exited && 'exited'].filter(Boolean),
  role: scanned.role ?? null,
  commit: scanned.commitBytes === undefined ? 'not read' : scanned.commitBytes ?? 'unreadable',
});

export const shownScan = (scan: ProcessScan) => ({ processes: scan.processes.map(shown), unreadableCount: scan.unreadableCount });
