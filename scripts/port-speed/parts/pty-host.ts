// What the host does with a terminal's output when it keeps a screen of it: hold, read, send, and make a frame of it.
import { PtyBufferManager } from '../../../src/main/pty/buffer/pty-buffer-manager';
import { HeadlessFrameBuffer } from '../../../src/main/pty/buffer/headless-frame';
import { caseFrom, read, speedCase } from '../kit';

const { agent, log } = JSON.parse(read('output.json')) as { agent: string[]; log: string[] };
console.warn = () => undefined;

interface Screen { terminal: { _core: { writeSync(text: string): void } }; serializer: { serialize(options: { scrollback: number }): string }; scrollRegionSuffix(): string }
const screenOf = (frame: unknown): Screen => frame as Screen;
// The original reads and serializes on a later turn. Here both run at once, so the numbers are the work alone.
HeadlessFrameBuffer.prototype.write = function write(this: HeadlessFrameBuffer, text: string): void { screenOf(this).terminal._core.writeSync(text); };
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
const play = ({ manager, sent }: Held, chunks: string[], sessions: number): number => {
  chunks.forEach((chunk, index) => {
    manager.onData(`session-${index % sessions}`, chunk);
    if (index % (4 * sessions) === 0) runTimers();
  });
  while (waiting.length > 0) runTimers();
  return sent.units;
};
const frameOf = (held: Held): string => {
  const { headless } = (held.manager as unknown as { buffers: Map<string, { headless: unknown }> }).buffers.get('session-0') as { headless: unknown };
  const screen = screenOf(headless);
  return screen.serializer.serialize({ scrollback: 500 }) + screen.scrollRegionSuffix();
};
/** FNV-1a, so a long frame can be compared. */
const sum = (text: string): string => {
  let hash = 0x811c9dc5;
  for (const byte of Buffer.from(text)) hash = Math.imul(hash ^ byte, 0x01000193) >>> 0;
  return `${text.length} ${hash}`;
};

export default (async (): Promise<void> => {
  await caseFrom('hold and read 1 MB of an agent', () => started(1), (held) => play(held, agent, 1), String);
  await caseFrom('hold and read 1 MB of a build log', () => started(1), (held) => play(held, log, 1), String);
  await caseFrom('hold and read 1 MB for 20 terminals', () => started(20), (held) => play(held, agent, 20), String);
  const [ofAgent, ofLog] = [agent, log].map((chunks) => { const held = started(1); play(held, chunks, 1); return held; });
  await speedCase('make a frame of an agent', () => frameOf(ofAgent), sum);
  await speedCase('make a frame of a build log', () => frameOf(ofLog), sum);
  await speedCase('peek at the last lines', () => ofLog.manager.getOutputPeek('session-0'), JSON.stringify);
})();
