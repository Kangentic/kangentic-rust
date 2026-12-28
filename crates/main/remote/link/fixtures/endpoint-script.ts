// Runs a script of steps against real endpoints over streams the script controls, and returns what each
// endpoint told its owner and what it put on each stream. tests/resume_endpoint.rs runs the same script.
import { mock } from 'node:test';
import type { Duplex } from 'node:stream';
import { crc32 } from 'node:zlib';
import { ResumeEndpoint, type ResumeEndpointOptions } from '../../../../../src/main/remote/protocol/resume-endpoint';
import { FrameKind, encodeFrame } from '../../../../../src/main/remote/protocol/frame-codec';

export interface SideOptions {
  role: 'link' | 'helper';
  protocol?: { min: number; max: number };
  identity?: Record<string, string | number>;
  /** `accept`, `refuse` or `newBoot`: start a new stream for a peer whose identity.name changed. */
  vet?: string;
  limits?: Partial<Pick<ResumeEndpointOptions, 'retainLimitBytes' | 'ackEveryBytes' | 'ackIntervalMs' | 'heartbeatMs' | 'deadAfterMs' | 'maxWritableBytes'>>;
}

export type Step =
  /** Send `json` with `bytes` raw bytes of value `fill`. */
  | { do: 'send'; side: string; json: unknown; bytes?: number; fill?: number }
  /** A new wire between two sides. The first one of a script is wire 0. */
  | { do: 'connect'; first: string; second: string }
  /** A new wire whose other end the script plays. */
  | { do: 'dial'; side: string }
  /** Hand over what is queued on every wire until nothing moves, after losing `drop` bytes sent by `from`. */
  | { do: 'deliver'; wire?: number; from?: string; drop?: number; onlyChunks?: number }
  /** Hand a scripted frame, or damaged bytes, to the side on a wire. */
  | { do: 'frame'; wire: number; to: string; kind: number; offset: number; json?: unknown; bytes?: number }
  | { do: 'bytes'; wire: number; to: string; hex: string }
  | { do: 'streamEvent'; wire: number; to: string; event: 'end' | 'close' | 'error' }
  | { do: 'advance'; ms: number }
  | { do: 'detach'; side: string; reason: string }
  | { do: 'beginNewStream'; side: string }
  | { do: 'stats'; side: string };

class FakeStream {
  readonly listeners = new Map<string, (value?: unknown) => void>();
  readonly written: string[] = [];
  queue: Buffer[] = [];
  open = true;

  get writableLength(): number {
    return this.queue.reduce((total, chunk) => total + chunk.length, 0);
  }

  on(event: string, listener: (value?: unknown) => void): this {
    this.listeners.set(event, listener);
    return this;
  }

  write(frame: Buffer): boolean {
    const kind = frame.readUInt8(4);
    this.written.push(`${kind} @${frame.readUInt32BE(20)} +${frame.length} #${crc32(frame).toString(16)}`);
    this.queue.push(frame);
    return true;
  }

  end(): void {
    this.written.push('end');
  }

  destroy(): void {
    this.written.push('destroy');
    this.open = false;
  }
}

export function runEndpointScript(sides: Record<string, SideOptions>, steps: Step[]): unknown {
  mock.timers.enable({ apis: ['setInterval', 'setTimeout', 'Date'], now: 1_000_000 });
  try {
    return run(sides, steps);
  } finally {
    mock.timers.reset();
  }
}

function run(sides: Record<string, SideOptions>, steps: Step[]): unknown {
  const told: Record<string, unknown[]> = {};
  const endpoints: Record<string, ResumeEndpoint> = {};
  const wires: Array<Record<string, FakeStream>> = [];
  for (const [name, side] of Object.entries(sides)) {
    const events: unknown[] = [];
    told[name] = events;
    let lastPeer: unknown = null;
    const endpoint: ResumeEndpoint = new ResumeEndpoint(
      {
        onMessage: (json, raw) => {
          events.push({ message: json, raw: `+${raw.length} #${crc32(raw).toString(16)}` });
          const ask = (json as { ask?: number } | null | undefined)?.ask;
          if (ask !== undefined) endpoint.send({ answer: ask });
        },
        onAttached: ({ protocolVersion, peer }) => events.push({ attached: protocolVersion, peer }),
        onDetached: (reason, { wasActive }) => {
          // The parser's own words follow, and the port has another parser.
          events.push({ detached: reason.replace(/(does not parse: ).*$/s, '$1...'), wasActive });
        },
        onGap: (info) => events.push({ gap: info }),
        onProtocolFault: (error) => events.push({ fault: (error as { code: string }).code }),
        ...(side.vet ? {
          vetPeer: (peer) => {
            events.push({ vet: peer });
            if (side.vet === 'refuse') return 'another installation owns this host';
            if (side.vet === 'newBoot') {
              if (lastPeer !== null && lastPeer !== peer.identity.name) endpoint.beginNewStream();
              lastPeer = peer.identity.name;
            }
            return null;
          },
        } : {}),
      },
      { role: side.role, protocol: side.protocol ?? { min: 1, max: 1 }, identity: side.identity ?? { name }, ...side.limits },
    );
    endpoints[name] = endpoint;
  }

  const attach = (wire: Record<string, FakeStream>, side: string): void => {
    wire[side] = new FakeStream();
    endpoints[side].attach(wire[side] as unknown as Duplex);
  };
  const deliver = (step: Extract<Step, { do: 'deliver' }>): void => {
    let toDrop = step.drop ?? 0;
    let chunksLeft = step.onlyChunks ?? Infinity;
    for (let moved = true; moved;) {
      moved = false;
      for (const [index, wire] of wires.entries()) {
        if (step.wire !== undefined && step.wire !== index) continue;
        const names = Object.keys(wire);
        for (const from of names) {
          const chunks = wire[from].queue;
          wire[from].queue = [];
          const to = names.find((name) => name !== from);
          for (let chunk of chunks) {
            moved = true;
            if (step.from === from) {
              const cut = Math.min(toDrop, chunk.length);
              chunk = chunk.subarray(cut);
              toDrop -= cut;
              if (chunksLeft === 0) continue;
              chunksLeft -= 1;
            }
            if (chunk.length > 0 && to !== undefined && wire[to].open) wire[to].listeners.get('data')?.(chunk);
          }
        }
        // A side that cut its end is seen as closed by the other.
        for (const name of names) {
          const other = names.find((candidate) => candidate !== name);
          if (other !== undefined && !wire[name].open && wire[other].open) {
            moved = true;
            wire[other].open = false;
            wire[other].listeners.get('close')?.();
          }
        }
      }
    }
  };

  for (const step of steps) {
    switch (step.do) {
      case 'send':
        endpoints[step.side].send(step.json, step.bytes === undefined ? undefined : Buffer.alloc(step.bytes, step.fill ?? 0));
        break;
      case 'connect': {
        const wire: Record<string, FakeStream> = {};
        wires.push(wire);
        attach(wire, step.first);
        attach(wire, step.second);
        break;
      }
      case 'dial': {
        const wire: Record<string, FakeStream> = {};
        wires.push(wire);
        attach(wire, step.side);
        break;
      }
      case 'deliver':
        deliver(step);
        break;
      case 'frame':
        wires[step.wire][step.to].listeners.get('data')?.(encodeFrame({
          kind: step.kind,
          offset: step.offset,
          json: step.json,
          raw: step.bytes === undefined ? undefined : Buffer.alloc(step.bytes),
        }));
        break;
      case 'bytes':
        wires[step.wire][step.to].listeners.get('data')?.(Buffer.from(step.hex, 'hex'));
        break;
      case 'streamEvent':
        wires[step.wire][step.to].listeners.get(step.event)?.(step.event === 'error' ? new Error('read ECONNRESET') : undefined);
        break;
      case 'advance':
        mock.timers.tick(step.ms);
        break;
      case 'detach':
        endpoints[step.side].detach(step.reason);
        break;
      case 'beginNewStream':
        endpoints[step.side].beginNewStream();
        break;
      case 'stats':
        told[step.side].push({ stats: endpoints[step.side].stats, connected: endpoints[step.side].connected });
        break;
    }
  }
  return {
    told,
    written: wires.map((wire) => Object.fromEntries(Object.entries(wire).map(([name, stream]) => [name, stream.written]))),
  };
}

const LINK: SideOptions = { role: 'link' };
const HELPER: SideOptions = { role: 'helper' };
const PAIR = { link: LINK, helper: HELPER };
const connect: Step = { do: 'connect', first: 'link', second: 'helper' };
const deliver: Step = { do: 'deliver' };
const send = (side: string, n: number, bytes?: number): Step => ({ do: 'send', side, json: { n }, bytes, fill: n % 256 });
const sends = (side: string, from: number, to: number, bytes?: number): Step[] => Array.from({ length: to - from }, (_, index) => send(side, from + index, bytes));
const stats = (side: string): Step => ({ do: 'stats', side });
const drop = (side: string): Step => ({ do: 'detach', side, reason: 'network dropped' });
const hello = (offset: number, extra: Record<string, unknown> = {}): Omit<Extract<Step, { do: 'frame' }>, 'wire' | 'to'> => ({
  do: 'frame',
  kind: FrameKind.hello,
  offset,
  json: { protocol: { min: 1, max: 1 }, role: 'helper', identity: { name: 'peer' }, ...extra },
});

const damagedJson = (() => {
  const frame = encodeFrame({ kind: FrameKind.message, offset: 0, json: { a: 1 } });
  frame[32] = 0x7c;
  frame.writeUInt32BE(crc32(frame.subarray(32)), 24);
  frame.writeUInt32BE(crc32(frame.subarray(0, 28)), 28);
  return frame.toString('hex');
})();

const oneChunk = Buffer.concat([
  encodeFrame({ kind: FrameKind.hello, offset: 0, json: { protocol: { min: 1, max: 1 }, role: 'helper', identity: { name: 'peer' } } }),
  encodeFrame({ kind: FrameKind.message, offset: 0, json: { ask: 1 } }),
  encodeFrame({ kind: FrameKind.message, offset: 41, json: { ask: 2 } }),
  encodeFrame({ kind: FrameKind.close, offset: 0, json: { reason: 'done' } }),
  encodeFrame({ kind: FrameKind.message, offset: 82, json: { ask: 3 } }),
]).toString('hex');

/** A restarted link that queued frames before it met a helper that remembers the previous one. */
const restarted = (previousSizes: number[], queuedSizes: number[]): Step[] => [
  { do: 'connect', first: 'previous', second: 'helper' },
  deliver,
  ...previousSizes.map((size, index) => send('previous', 200 + index, size)),
  deliver,
  stats('previous'),
  drop('previous'),
  deliver,
  ...queuedSizes.map((size, index) => send('link', 100 + index, size)),
];
const THREE = { previous: LINK, link: LINK, helper: HELPER };

export const ENDPOINT_SCRIPTS: Array<[Record<string, SideOptions>, Step[]]> = [
  // Messages both ways, and an answer sent from the handler.
  [PAIR, [connect, deliver, send('link', 1, 4), send('link', 2), send('helper', 3, 6), { do: 'send', side: 'link', json: { ask: 9 } }, deliver, stats('link'), stats('helper')]],
  // What is sent before a connection is up.
  [PAIR, [send('link', 1), send('link', 2), stats('link'), connect, deliver, stats('link')]],
  // Acknowledged at once, after the answer the message brought.
  [{ link: LINK, helper: { role: 'helper', limits: { ackEveryBytes: 1 } } }, [connect, deliver, ...sends('link', 0, 5, 100), { do: 'send', side: 'link', json: { ask: 1 } }, deliver, stats('link')]],
  // Acknowledged at the default 64 KiB, and by the interval.
  [PAIR, [connect, deliver, ...sends('link', 0, 5, 20_000), deliver, stats('link'), { do: 'advance', ms: 500 }, deliver, stats('link')]],
  // A drop with frames sent meanwhile on both sides.
  [PAIR, [connect, deliver, ...sends('link', 0, 5), deliver, drop('link'), deliver, ...sends('link', 5, 10), ...sends('helper', 100, 103), connect, deliver, stats('link'), stats('helper')]],
  // Frames lost whole, then a new connection.
  [PAIR, [connect, deliver, ...sends('link', 0, 4, 300), { do: 'deliver', from: 'link', drop: 1_000_000 }, drop('link'), deliver, connect, deliver]],
  // Damage in the middle of the stream.
  [PAIR, [connect, deliver, ...sends('link', 0, 6, 5_000), deliver, ...sends('link', 6, 12, 5_000), { do: 'deliver', from: 'link', drop: 40 }, connect, deliver, stats('helper')]],
  // Past the retention limit.
  [{ link: { role: 'link', limits: { retainLimitBytes: 3_000 } }, helper: HELPER }, [connect, deliver, send('link', 0, 900), deliver, drop('link'), deliver, ...sends('link', 1, 9, 900), stats('link'), connect, deliver, send('link', 9), deliver, stats('link'), stats('helper')]],
  // One frame larger than the retention limit is kept.
  [{ link: { role: 'link', limits: { retainLimitBytes: 100 } }, helper: HELPER }, [send('link', 0, 900), stats('link'), send('link', 1, 901), stats('link'), connect, deliver]],
  // A new boot takes over a helper that dropped the start of its stream.
  [
    { previous: { role: 'link', identity: { name: 'previous boot' }, limits: { ackEveryBytes: 1 } }, link: { role: 'link', identity: { name: 'new boot' } }, helper: { role: 'helper', vet: 'newBoot', limits: { retainLimitBytes: 3_000 } } },
    [{ do: 'connect', first: 'previous', second: 'helper' }, deliver, ...sends('helper', 0, 8, 900), deliver, stats('helper'), drop('previous'), deliver, connect, deliver, stats('helper'), send('helper', 50), deliver],
  ],
  // The same, with a leftover receive offset the hello already named, then a second dial after the reset was lost.
  [
    { previous: { role: 'link', identity: { name: 'previous boot' } }, link: { role: 'link', identity: { name: 'new boot' } }, helper: { role: 'helper', vet: 'newBoot' } },
    [{ do: 'connect', first: 'previous', second: 'helper' }, deliver, ...sends('previous', 200, 204, 400), send('helper', 50, 250), deliver, drop('previous'), deliver, ...sends('link', 100, 102, 500), connect, { do: 'deliver', from: 'link', onlyChunks: 1 }, drop('link'), deliver, connect, deliver, stats('helper'), stats('link')],
  ],
  // A restarted helper, with a link that no longer holds the start of its stream.
  [
    { link: LINK, old: { role: 'helper', limits: { ackEveryBytes: 1 } }, helper: HELPER },
    [{ do: 'connect', first: 'link', second: 'old' }, deliver, ...sends('link', 0, 5), deliver, stats('link'), drop('link'), deliver, send('link', 5), connect, deliver],
  ],
  // A peer that remembers more than this side ever sent.
  [
    { link: LINK, old: HELPER, helper: HELPER },
    [{ do: 'connect', first: 'link', second: 'old' }, deliver, ...sends('old', 0, 3, 200), deliver, drop('link'), deliver, connect, deliver, send('helper', 50), deliver, stats('link')],
  ],
  // The remembered offset past, on and inside a queued frame.
  [THREE, [...restarted([300, 300, 300, 300, 300], [10, 10]), connect, deliver, stats('link'), stats('helper')]],
  [THREE, [...restarted([300, 300], [300, 300, 300, 300]), connect, deliver, stats('link')]],
  [THREE, [...restarted([100], [2_000, 2_000]), connect, deliver, stats('link')]],
  // The same, when the first connection died before the peer read the reset. Then an ordinary drop.
  [THREE, [...restarted([300, 300], [300, 300, 300, 300]), connect, { do: 'deliver', from: 'link', onlyChunks: 1 }, stats('link'), drop('link'), deliver, connect, deliver, stats('link'), drop('link'), deliver, send('link', 104, 300), connect, deliver, stats('link')]],
  [THREE, [...restarted([100], [2_000, 2_000]), connect, { do: 'deliver', from: 'link', onlyChunks: 1 }, drop('link'), deliver, connect, deliver, stats('link')]],
  // Refusals.
  [{ link: { role: 'link', protocol: { min: 3, max: 4 } }, helper: { role: 'helper', protocol: { min: 1, max: 2 } } }, [connect, deliver, { do: 'advance', ms: 999 }, { do: 'advance', ms: 1 }, deliver]],
  [{ link: { role: 'link', protocol: { min: 1, max: 4 } }, helper: { role: 'helper', protocol: { min: 2, max: 3 } } }, [connect, deliver]],
  [{ link: LINK, helper: { role: 'helper', vet: 'refuse' } }, [connect, deliver, { do: 'advance', ms: 1_000 }, deliver]],
  // A newer connection replaces one that is active, and one still shaking hands.
  [PAIR, [connect, deliver, connect, deliver, send('link', 1), deliver]],
  [PAIR, [{ do: 'dial', side: 'link' }, connect, deliver, { do: 'dial', side: 'link' }, drop('link'), deliver]],
  // Silence, and heartbeats that keep a quiet connection.
  [{ link: { role: 'link', limits: { deadAfterMs: 4_000, heartbeatMs: 1_000 } } }, [{ do: 'dial', side: 'link' }, { do: 'advance', ms: 4_000 }, { do: 'advance', ms: 1_000 }]],
  [{ link: LINK }, [{ do: 'dial', side: 'link' }, { do: 'advance', ms: 20_000 }, { do: 'advance', ms: 500 }]],
  [PAIR, [connect, deliver, ...Array.from({ length: 12 }, (): Step[] => [{ do: 'advance', ms: 2_500 }, deliver]).flat(), stats('link'), stats('helper')]],
  [PAIR, [connect, deliver, { do: 'advance', ms: 4_900 }, send('link', 1), { do: 'advance', ms: 200 }, deliver, { do: 'advance', ms: 5_000 }, deliver]],
  // A peer that shook hands and then says nothing.
  [{ link: LINK }, [{ do: 'dial', side: 'link' }, { ...hello(0), wire: 0, to: 'link' }, ...Array.from({ length: 41 }, (): Step => ({ do: 'advance', ms: 500 })), stats('link')]],
  // A handshake, two messages that are answered, a close and one more message, all in one chunk.
  [{ link: LINK }, [{ do: 'dial', side: 'link' }, { do: 'bytes', wire: 0, to: 'link', hex: oneChunk }, stats('link')]],
  // A queue that stopped draining.
  [{ link: { role: 'link', limits: { maxWritableBytes: 10_000 } }, helper: HELPER }, [connect, deliver, ...sends('link', 0, 12, 1_000), stats('link'), connect, deliver, stats('link'), stats('helper')]],
  // A replay larger than the queue's limit, a send on top of it, and a stall once part of it has left.
  [{ link: { role: 'link', limits: { maxWritableBytes: 3_000 } }, helper: HELPER }, [...sends('link', 0, 10, 1_000), connect, { do: 'deliver', wire: 0, from: 'link', onlyChunks: 1 }, stats('link'), ...sends('link', 10, 15, 1_000), stats('link')]],
  // A peer's own words, and frames no peer of ours sends.
  [{ link: LINK }, [{ do: 'dial', side: 'link' }, { ...hello(0), wire: 0, to: 'link' }, { do: 'frame', wire: 0, to: 'link', kind: FrameKind.message, offset: 0, json: { n: 1 } }, { do: 'dial', side: 'link' }, { do: 'frame', wire: 0, to: 'link', kind: FrameKind.message, offset: 39, json: { n: 2 } }, { ...hello(0), wire: 1, to: 'link' }, { do: 'frame', wire: 1, to: 'link', kind: FrameKind.message, offset: 39, json: { n: 2 } }, stats('link')]],
  [{ link: LINK }, [{ do: 'dial', side: 'link' }, { ...hello(0), wire: 0, to: 'link' }, send('link', 1, 2_000), send('link', 2, 2_000), { do: 'streamEvent', wire: 0, to: 'link', event: 'error' }, { do: 'dial', side: 'link' }, { ...hello(100), wire: 1, to: 'link' }, stats('link')]],
  [{ link: LINK }, [{ do: 'dial', side: 'link' }, { do: 'frame', wire: 0, to: 'link', kind: FrameKind.heartbeat, offset: 0 }]],
  ...[undefined, null, [], {}, { protocol: { min: 1 } }, { protocol: { min: 1.5, max: 2 }, role: 'link' }, { protocol: { min: 1, max: 1 }, role: 'other' }].map((json): [Record<string, SideOptions>, Step[]] => (
    [{ link: LINK }, [{ do: 'dial', side: 'link' }, { do: 'frame', wire: 0, to: 'link', kind: FrameKind.hello, offset: 0, json }]]
  )),
  [{ link: LINK }, [{ do: 'dial', side: 'link' }, { ...hello(0, { identity: null }), wire: 0, to: 'link' }, { do: 'frame', wire: 0, to: 'link', kind: FrameKind.ack, offset: 5_000 }]],
  ...[undefined, null, {}, { reason: null }, { reason: '' }, { reason: 'the program is stopping' }].map((json): [Record<string, SideOptions>, Step[]] => (
    [{ link: LINK }, [{ do: 'dial', side: 'link' }, { ...hello(0), wire: 0, to: 'link' }, { do: 'frame', wire: 0, to: 'link', kind: FrameKind.close, offset: 0, json }]]
  )),
  ...[undefined, { cause: 'peer-ahead' }, { cause: 'other' }].map((json): [Record<string, SideOptions>, Step[]] => (
    [{ link: LINK }, [{ do: 'dial', side: 'link' }, { ...hello(0), wire: 0, to: 'link' }, { do: 'frame', wire: 0, to: 'link', kind: FrameKind.reset, offset: 700, json }, { do: 'frame', wire: 0, to: 'link', kind: 0xfe, offset: 700, json: { future: true } }, { do: 'frame', wire: 0, to: 'link', kind: 0x7e, offset: 3 }, stats('link'), { do: 'streamEvent', wire: 0, to: 'link', event: 'end' }, { do: 'streamEvent', wire: 0, to: 'link', event: 'close' }]]
  )),
  [{ link: LINK }, [{ do: 'dial', side: 'link' }, { ...hello(0), wire: 0, to: 'link' }, { do: 'bytes', wire: 0, to: 'link', hex: damagedJson }, { do: 'bytes', wire: 0, to: 'link', hex: damagedJson }]],
  [{ link: LINK }, [{ do: 'dial', side: 'link' }, { do: 'bytes', wire: 0, to: 'link', hex: '57656c636f6d6520746f205562756e74752032342e3034204c54530d0a0d0a5c6e' }]],
  // A new stream with a connection up.
  [PAIR, [connect, deliver, ...sends('link', 0, 3, 50), ...sends('helper', 10, 12, 50), deliver, { do: 'beginNewStream', side: 'helper' }, stats('helper'), drop('helper'), deliver, connect, deliver, stats('link'), stats('helper')]],
];
