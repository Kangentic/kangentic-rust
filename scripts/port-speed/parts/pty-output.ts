// What a terminal wrote, on its way through the host. The screen that main keeps of it is switched off here on both
// sides, because the port's has not landed. Reading output into a screen is the part `terminal-view`.
import { PtyBufferManager } from '../../../src/main/pty/buffer/pty-buffer-manager';
import { HeadlessFrameBuffer } from '../../../src/main/pty/buffer/headless-frame';
import { TranscriptWriter } from '../../../src/main/pty/buffer/transcript-writer';
import { findSafeStartIndex } from '../../../src/main/pty/buffer/scrollback-utils';
import { caseFrom, read, speedCase } from '../kit';

const { agent, log } = JSON.parse(read('output.json')) as { agent: string[]; log: string[] };

HeadlessFrameBuffer.prototype.write = () => undefined;
// The timers of the original, run by hand.
let waiting: (() => void)[] = [];
globalThis.setTimeout = ((work: () => void) => { waiting.push(work); return 0; }) as unknown as typeof setTimeout;
globalThis.clearTimeout = (() => undefined) as typeof clearTimeout;
const runTimers = (): void => { const due = waiting; waiting = []; for (const work of due) work(); };

interface Held { manager: PtyBufferManager; sent: { units: number } }
const started = (sessions: number): Held => {
  const sent = { units: 0 };
  waiting = [];
  const manager = new PtyBufferManager({
    onFlush: (_session: string, text: string) => { sent.units += text.length; },
    onDrain: () => undefined,
    onPendingChange: () => undefined,
    hasFlushConsumer: () => true,
  } as unknown as ConstructorParameters<typeof PtyBufferManager>[0]);
  for (let session = 0; session < sessions; session += 1) manager.initSession(`session-${session}`, '', 154, 37);
  return { manager, sent };
};
// A flush comes every 16 ms, and a busy terminal writes about four times in between.
const play = ({ manager, sent }: Held, chunks: string[], sessions: number): number => {
  chunks.forEach((chunk, index) => {
    manager.onData(`session-${index % sessions}`, chunk);
    if (index % (4 * sessions) === 0) runTimers();
  });
  while (waiting.length > 0) runTimers();
  return sent.units;
};

export default (async (): Promise<void> => {
  await caseFrom('hold 1 MB of an agent', () => started(1), (held) => play(held, agent, 1), String);
  await caseFrom('hold 1 MB of a build log', () => started(1), (held) => play(held, log, 1), String);
  await caseFrom('hold 1 MB for 20 terminals', () => started(20), (held) => play(held, agent, 20), String);

  const whole = log.join('');
  const flood = whole.repeat(8);
  await caseFrom('send a backlog of 8 MB', () => started(1), (held) => play(held, [flood], 1), String);

  const full = started(1);
  play(full, log, 1);
  await speedCase('give a window the last 512 KB', () => full.manager.getScrollback('session-0'), (text) => String(text.length));
  await speedCase('find where a replay may start', () => findSafeStartIndex(whole), String);

  const transcript = (chunks: string[]) => (stored: { units: number }): number => {
    const writer = new TranscriptWriter(() => 'project', () => ({ appendChunk: (_session, chunk) => { stored.units += chunk.length; } }));
    for (const chunk of chunks) writer.onData('session', chunk);
    writer.flush('session');
    return stored.units;
  };
  await caseFrom('keep the transcript of 1 MB of a build log', () => ({ units: 0 }), transcript(log), String);
  await caseFrom('keep the transcript of 1 MB of an agent', () => ({ units: 0 }), transcript(agent), String);
})();
