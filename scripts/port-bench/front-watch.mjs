/**
 * Who has the front of the screen, and with it the keyboard, looked at every 20 ms while a script opens windows. A failure then
 * says which window took it, which one had it before, and at which step. Windows only.
 *
 * It looks in a thread of its own, because a script stands still while it reads the processes or waits for a command.
 */
import { isMainThread, parentPort, Worker, workerData } from 'node:worker_threads';
import { describeWindow, frontHandle, stateOf } from './system.mjs';

const EVERY_MS = 20;
const LONGEST_ANSWER_MS = 10_000;

/** Whether the window that had the front went away or was minimized. Windows then picks the next one, and no program asked for it. */
export const wasLeft = ({ before }) => before === null || !before.now.isThere || !before.now.isVisible || (before.now.isMinimized && !before.isMinimized);

const named = (window) => (window === null
  ? 'no window'
  : `${window.pid === 0 ? `${window.handle.toString(16)} ` : ''}"${window.title}" (class ${window.className}${window.isMinimized ? ', minimized' : ''}) of ${window.program}, process ${window.pid}`);

const nowOf = ({ before }) => {
  if (before === null) return '';
  if (!before.now.isThere) return ', which is gone';
  if (!before.now.isVisible) return ', which is hidden now';
  return before.now.isMinimized ? ', which is minimized now' : ', which is still there';
};

/** The changes and the steps in their order, as lines. The times are from the first of them. */
export function storyOf(changes, steps = []) {
  const all = [
    ...changes.map((change) => ({ at: change.at, text: change.isFirst ? `in front: ${named(change.window)}` : `in front now: ${named(change.window)}. Before: ${named(change.before)}${nowOf(change)}` })),
    ...steps.map(({ at, step }) => ({ at, text: `-- ${step}` })),
  ].sort((one, other) => one.at - other.at);
  return all.map(({ at, text }) => `${String(at - all[0].at).padStart(8)} ms  ${text}`).join('\n');
}

/**
 * The window that has the front now, by its handle, or null while none has it. It is `last` itself when nothing has changed, and `last` is
 * undefined at the first look. Windows can name a window that nobody can describe yet. It counts as another one as soon as somebody can.
 */
export function inFrontNow(last, handle, describe) {
  const isSame = last !== undefined && handle === (last?.handle ?? 0);
  if (isSame && last?.pid !== 0) return last;
  const now = handle === 0 ? null : describe(handle);
  return isSame && now?.pid === 0 ? last : now;
}

/** Starts to look, and answers once the first look is done. The thread ends with the script. */
export async function watchFront() {
  const worker = new Worker(new URL(import.meta.url), { workerData: { watchesFront: true } });
  worker.unref();
  const changes = [];
  const steps = [];
  const waiting = [];
  let broken = null;
  const settle = (error) => { for (const { resolve, reject } of waiting.splice(0)) (error ? reject(error) : resolve()); };
  worker.on('message', ({ change }) => { if (change) changes.push(change); else waiting.shift()?.resolve(); });
  worker.on('error', (error) => { broken = error; settle(error); });
  /** Has it look once more, so that what happened until now is in the list. */
  const look = async () => {
    if (broken) throw broken;
    let timer;
    await new Promise((resolve, reject) => {
      timer = setTimeout(() => reject(new Error('nobody looks at the front any more')), LONGEST_ANSWER_MS);
      waiting.push({ resolve, reject });
      worker.postMessage('look');
    }).finally(() => clearTimeout(timer));
  };
  await look();
  return {
    /** Says in the story where the script is. */
    step: (step) => { steps.push({ at: Date.now(), step }); },
    /** Every change until now whose window `isMeant` picks. */
    async changesTo(isMeant) {
      await look();
      return changes.filter(({ window }) => window !== null && isMeant(window));
    },
    async story(from = 0) {
      await look();
      return storyOf(changes.filter(({ at }) => at >= from), steps.filter(({ at }) => at >= from));
    },
    end: () => worker.terminate(),
  };
}

if (!isMainThread && workerData?.watchesFront) {
  let last;
  const look = () => {
    const window = inFrontNow(last, frontHandle(), describeWindow);
    if (window === last) return;
    const before = last ? { ...last, now: stateOf(last.handle) } : null;
    parentPort.postMessage({ change: { at: Date.now(), window, before, isFirst: last === undefined } });
    last = window;
  };
  parentPort.on('message', () => { look(); parentPort.postMessage({ looked: true }); });
  setInterval(look, EVERY_MS);
}
