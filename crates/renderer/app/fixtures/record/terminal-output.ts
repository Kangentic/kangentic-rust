/** How output gets into a terminal and keys out of it, and the wait for the agent's frame after a new size. */
import * as queue from '../../../../../src/renderer/utils/incoming-write-queue';
import * as repaint from '../../../../../src/renderer/utils/terminal-repaint-wait';
// Their inputs come from a row of random numbers that other recordings there share.
import { terminalOutputEntries } from '../../../utils/text/fixtures/record/terminal-state';

function driveReplay(data: string, chunkSize: number, asksBeforeAbort: number | null) {
  const log: string[] = [];
  const written: (() => void)[] = [];
  let asks = 0;
  queue.writeChunkedToTerminal(
    { write: (slice: string, done: () => void) => { log.push(`write ${slice}`); written.push(done); } } as never,
    data,
    () => { log.push('done'); },
    chunkSize,
    () => { asks += 1; return asksBeforeAbort !== null && asks > asksBeforeAbort; },
  );
  while (written.length > 0) written.shift()?.();
  return log;
}

// The recorder also shows a name the original keeps to itself. What it does is in the other recordings.
const upperCase = (modules: object[]) => Object.fromEntries(modules.flatMap((module) => Object.entries(module))
  .filter(([name, value]) => /^[A-Z0-9_]+$/.test(name) && typeof value !== 'object' && name !== 'SYNCHRONIZED_UPDATE_END').sort(([left], [right]) => (left < right ? -1 : 1)));

export default {
  ...terminalOutputEntries,
  'write-chunked': {
    call: driveReplay,
    inputs: ['', 'abc', 'abcd', 'abcde', 'ab\u{1f680}\u{1f680}c\u{1f680}', 'x'.repeat(20)].flatMap((data) => [2, 3, 4].flatMap((size) => [null, 0, 1, 2, 3].map((asks) => [data, size, asks]))),
  },
  'repaint-settles': {
    call: repaint.msUntilRepaintSettles,
    inputs: [0, 100, 189, 190, 230, 499, 500, 700].flatMap((now) => [0, 60, 170, 480].flatMap((lastOutputAt) => [null, 95, 130, 490].map((frameAt) => [1000 + now, 1000, 900 + lastOutputAt, frameAt === null ? null : 1000 + frameAt]))),
  },
  'agent-finished-frame': { call: repaint.isAgentFinishedFrame, inputs: ['', 'x\x1b[?2026ly', '\x1b[?2026h'].flatMap((data) => [89.9, 90].map((since) => [data, since])) },
  'terminal-output-constants': { call: () => upperCase([queue, repaint]), inputs: [[]] },
};
