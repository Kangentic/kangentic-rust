import diagnosticsChannel from 'node:diagnostics_channel';
import { mock } from 'node:test';
import { mobileBridgeReporter } from '../../../../../src/main/mobile-bridge/mobile-bridge-report';
import { RelayClient, RelayDialError, type RelayClientOptions, type RelayWebSocketConstructor } from '../../../../../src/main/mobile-bridge/transport/relay-client';

/** A step: its name, then its arguments. */
type Step = [string, ...unknown[]];

interface Setup {
  relayUrl?: string;
  slotId?: string;
  logLabel?: string;
  maxBytesPerSession?: number;
  /** The name of the first stack. `node` reads the global constructor, as the app does. */
  primary?: 'node' | 'chromium' | 'injected';
  /** The first stack refuses to make a socket. */
  primaryThrows?: string;
  fallback?: boolean;
}

const START = Date.parse('2026-01-01T23:30:00.000Z');
const SLOT = 'a1b2c3d4e5f6-slot';
const MINUTE = 60_000;

const settle = (): Promise<void> => new Promise((resolve) => setImmediate(resolve));

interface MadeSocket {
  url: string;
  stack: string;
  binaryType: string;
  closes: number;
  sent: number[];
  bufferedAmount: number;
  onopen: (() => void) | null;
  onmessage: ((event: { data: unknown }) => void) | null;
  onerror: ((event: unknown) => void) | null;
  onclose: ((event: { code: number; reason: string; wasClean: boolean }) => void) | null;
}

function describeRejection(error: unknown): unknown {
  const { name, message } = error as Error;
  return { name, message, dialCause: error instanceof RelayDialError ? error.dialCause : null };
}

/** Drives one client. Dial ids are random, so the recording calls them `dial-0` and on. */
async function runRelayClient(setup: Setup, steps: Step[]): Promise<unknown> {
  const sockets: MadeSocket[] = [];
  const logs: string[] = [];
  const outcomes: unknown[] = [];
  const reports: unknown[] = [];
  const connects: unknown[] = [];
  const after: unknown[] = [];
  const dialIds: string[] = [];
  let states: string[] = [];
  let frames: number[][] = [];
  let isPreferred = false;
  let kickOn: string | null = null;

  const named = (text: string): string =>
    text.replace(/\b[0-9a-f]{16}\b/g, (dialId) => {
      if (!dialIds.includes(dialId)) dialIds.push(dialId);
      return `dial-${dialIds.indexOf(dialId)}`;
    });
  const stackOf = (stack: string, throws?: string): RelayWebSocketConstructor => {
    class FakeSocket {
      closes = 0;
      sent: number[] = [];
      bufferedAmount = 0;
      binaryType = 'blob';
      stack = stack;
      constructor(readonly url: string) {
        if (throws !== undefined) throw new Error(throws);
        sockets.push(this as unknown as MadeSocket);
      }
      send(frame: ArrayBufferView | ArrayBuffer): void {
        this.sent.push(frame.byteLength);
      }
      close(): void {
        this.closes += 1;
      }
    }
    return FakeSocket as unknown as RelayWebSocketConstructor;
  };

  const realSocket = globalThis.WebSocket;
  const { log, warn } = console;
  const { report } = mobileBridgeReporter;
  mock.timers.enable({ apis: ['Date', 'setTimeout'], now: START });
  console.log = (line: string) => logs.push(`log ${named(line)}`);
  console.warn = (line: string) => logs.push(`warn ${named(line)}`);
  mobileBridgeReporter.report = (error, options) => {
    const { name, cause } = error as Error;
    reports.push({ name, cause: cause instanceof Error ? cause.name : null, tags: options?.tags ?? {}, fingerprint: options?.fingerprint ?? null });
    return true;
  };
  try {
    const primary = setup.primary ?? 'node';
    const primaryConstructor = stackOf(primary, setup.primaryThrows);
    const options: RelayClientOptions = {
      relayUrl: setup.relayUrl ?? 'wss://relay.example.com',
      slotId: setup.slotId ?? SLOT,
      logLabel: setup.logLabel,
      maxBytesPerSession: setup.maxBytesPerSession,
      onDialOutcome: (outcome) => outcomes.push({ ...outcome, dialId: named(outcome.dialId) }),
    };
    if (primary === 'node') globalThis.WebSocket = primaryConstructor as typeof WebSocket;
    else options.webSocketConstructor = primaryConstructor;
    if (primary === 'chromium') options.webSocketStack = 'chromium';
    if (setup.fallback) options.fallbackWebSocket = { webSocketConstructor: stackOf('chromium'), stack: 'chromium', isPreferred: () => isPreferred };
    const client = new RelayClient(options);
    client.onFrame((frame) => frames.push([...frame]));
    const stopStates = client.onStateChange((state) => {
      states.push(state);
      if (state !== kickOn) return;
      kickOn = null;
      client.redialNow({ reason: 'kick from a listener' });
    });

    for (const [name, first, second, third] of steps) {
      let thrown: string | null = null;
      const socket = sockets[first as number];
      if (name === 'connect') {
        const index = connects.push('waits') - 1;
        client.connect().then(
          () => (connects[index] = 'opened'),
          (error: unknown) => (connects[index] = describeRejection(error)),
        );
      } else if (name === 'open') socket.onopen?.();
      else if (name === 'error') socket.onerror?.({ type: 'error', message: second ?? '' });
      else if (name === 'closed') socket.onclose?.({ code: second as number, reason: (third as string) ?? '', wasClean: second !== 1006 });
      else if (name === 'frame') socket.onmessage?.({ data: new Uint8Array(second as number[]).buffer });
      else if (name === 'ping') diagnosticsChannel.channel('undici:websocket:ping').publish({ payload: undefined, websocket: socket });
      else if (name === 'buffered') socket.bufferedAmount = second as number;
      else if (name === 'send') {
        try {
          client.send(new Uint8Array(first as number));
        } catch (error) {
          thrown = (error as Error).message;
        }
      } else if (name === 'redial') client.redialNow(first as { force?: boolean; reason?: string });
      else if (name === 'close') client.close();
      else if (name === 'prefer') isPreferred = first as boolean;
      else if (name === 'kickOn') kickOn = first as string;
      else if (name === 'stopStates') stopStates();
      else if (name === 'wait') {
        for (let left = first as number; left > 0; left -= 500) {
          mock.timers.tick(Math.min(left, 500));
          await settle();
        }
      } else throw new Error(`no step ${name}`);
      await settle();
      after.push({
        state: client.state,
        states,
        frames,
        sockets: sockets.length,
        dialId: client.currentDialId === null ? null : named(client.currentDialId),
        pingAge: client.relayPingAgeMs,
        buffered: client.bufferedAmount,
        thrown,
      });
      states = [];
      frames = [];
    }
    client.close();
    return {
      after,
      connects,
      outcomes,
      reports,
      logs,
      sockets: sockets.map(({ url, stack, closes, sent }) => ({ url: named(url), stack, closes, sent })),
    };
  } finally {
    mock.timers.reset();
    globalThis.WebSocket = realSocket;
    Object.assign(console, { log, warn });
    mobileBridgeReporter.report = report;
  }
}

/** The dial fails as Node's `WebSocket` lets it. */
const fails = (index: number): Step[] => [['error', index], ['closed', index, 1006]];

export default {
  'relay-client': {
    call: runRelayClient,
    inputs: [
      // One connection, its frames, and its end.
      [{}, [['send', 3], ['connect'], ['send', 3], ['open', 0], ['send', 5], ['frame', 0, [1, 2, 3]], ['frame', 0, []], ['buffered', 0, 2048], ['close'], ['frame', 0, [9]], ['send', 1], ['close']]],
      [{ logLabel: 'abcd1234' }, [['connect'], ['open', 0], ['wait', 60_000], ['closed', 0, 4408, 'park_timeout'], ['wait', 500], ['open', 1], ['wait', 1_499], ['closed', 1, 1006], ['wait', 500], ...fails(2), ['wait', 1_000], ['open', 3], ['wait', 43_500], ['closed', 3, 1011, 'relay "went" away']]],
      // Addresses.
      [{ relayUrl: 'not a url' }, [['connect'], ['wait', 60_000], ['redial', { force: true }], ['connect']]],
      [{ relayUrl: '' }, [['connect']]],
      ...['ws://127.0.0.1:1', 'wss://relay.example.com/some/path?slot=old&a=b%20c&slot=older&x', 'wss://RELAY.example.com:443/?role=phone&dial=1#', 'wss://user:pass@relay.example.com/caf\u00e9?q=\u00e9'].map((relayUrl) => [{ relayUrl, slotId: 'slot &\u00e9+/' }, [['connect']]]),
      // Every way a dial ends before it opens.
      [{}, [['connect'], ['error', 0, `Received network error or non-101 status code. ${SLOT}`], ['closed', 0, 1006]]],
      [{}, [['connect'], ['closed', 0, 1002, `reason quoting ${SLOT}`]]],
      [{}, [['connect'], ['closed', 0, 1006]]],
      [{}, [['connect'], ['error', 0], ['closed', 0, 1006, 'Error in connection establishment: net::ERR_CONNECTION_REFUSED']]],
      [{}, [['connect'], ['close'], ['closed', 0, 1006], ['wait', 60_000]]],
      [{}, [['connect'], ['wait', 29_999], ['wait', 1], ['closed', 0, 1006], ['wait', 499], ['wait', 1], ['open', 1], ['wait', 60_000]]],
      [{ primaryThrows: `construction refused for ${SLOT}` }, [['connect'], ['wait', 500], ['wait', 1_000], ['close'], ['wait', 60_000]]],
      // The waits between dials, up to the longest, and back to the first after one opens.
      [{}, [['connect'], ...[500, 1_000, 2_000, 4_000, 8_000, 16_000, 30_000, 30_000].flatMap((delay, index): Step[] => [...fails(index), ['wait', delay - 1], ['wait', 1]]), ['open', 8], ['closed', 8, 1006], ['wait', 500]]],
      // Dialing now.
      [{}, [['redial', { force: true, reason: 'test' }], ['connect'], ['redial', { reason: 'test' }], ['open', 0], ['redial', {}], ['redial', { force: true }], ['closed', 0, 1006], ['open', 1], ['wait', 60_000]]],
      [{}, [['connect'], ['open', 0], ['closed', 0, 1006], ['redial', { reason: 'resume' }], ['open', 1], ['wait', 60_000]]],
      [{}, [['connect'], ...fails(0), ['wait', 500], ...fails(1), ['wait', 1_000], ...fails(2), ['redial', { reason: 'test' }], ...fails(3), ['wait', 499], ['wait', 1]]],
      [{}, [['connect'], ['wait', 10_000], ['redial', { force: true, reason: 'mid-dial' }], ['wait', 20_001], ['open', 1], ['wait', 60_000]]],
      [{}, [['connect'], ['open', 0], ['close'], ['redial', { force: true }], ['connect'], ['closed', 0, 1006], ['open', 1], ['close']]],
      // Pings.
      [{ logLabel: 'pings' }, [['connect'], ['ping', 0], ['open', 0], ['redial', { force: true, reason: 'unpinged' }], ['open', 1], ['ping', 1], ['wait', 12_000], ['redial', { force: true, reason: 'pinged' }], ['open', 2], ['ping', 1], ['wait', 3_000], ['ping', 2], ['wait', 40_000], ['closed', 2, 1006]]],
      ...['chromium', 'injected'].map((primary) => [{ primary }, [['connect'], ['open', 0], ['ping', 0], ['wait', 500], ['redial', { force: true, reason: 'silent' }], ...fails(1), ['wait', 500], ['wait', 30_000]]]),
      // The cap on one connection's bytes.
      [{ maxBytesPerSession: 100 }, [['connect'], ['open', 0], ['send', 60], ['send', 40], ['send', 1], ['send', 1], ['open', 1], ['send', 101], ['open', 2], ['send', 100]]],
      // Two stacks.
      [{ fallback: true }, [['connect'], ['open', 0], ['closed', 0, 4408], ['wait', 500]]],
      [{ fallback: true, logLabel: 'hold' }, [['connect'], ...fails(0), ['wait', 500], ...fails(1), ['wait', 1_000], ['open', 2], ['closed', 2, 4408], ['wait', 500], ['open', 3], ['wait', 20 * MINUTE], ['closed', 3, 4408], ['wait', 500], ['open', 4], ['wait', 10 * MINUTE], ['closed', 4, 4408], ['wait', 500]]],
      [{ fallback: true }, [['connect'], ...fails(0), ['wait', 500], ['open', 1], ['closed', 1, 4408], ['wait', 500], ...fails(2), ['wait', 1_000]]],
      [{ fallback: true }, [['prefer', true], ['connect'], ...fails(0), ['wait', 500], ...fails(1), ['prefer', false], ['wait', 1_000], ...fails(2), ['wait', 2_000]]],
      [{ fallback: true }, [['prefer', true], ['connect'], ['open', 0], ['prefer', false], ['closed', 0, 4408], ['wait', 500]]],
      [{ fallback: true }, [['connect'], ...fails(0), ['wait', 500], ...fails(1), ['prefer', true], ['wait', 1_000], ['open', 2], ['prefer', false], ['closed', 2, 1006], ['wait', 500]]],
      [{ fallback: true }, [['connect'], ...[0, 1, 2, 3, 4].flatMap((index): Step[] => [...fails(index), ['wait', 30_000]])]],
      [{ fallback: true }, [['connect'], ['wait', 30_500], ['wait', 31_000], ['wait', 32_000]]],
      [{ fallback: true, primaryThrows: 'construction refused' }, [['connect'], ['wait', 500], ['wait', 1_000], ['open', 0]]],
      // Listeners.
      [{}, [['connect'], ['open', 0], ['stopStates'], ['closed', 0, 1006], ['wait', 500]]],
      [{}, [['kickOn', 'reconnecting'], ['connect'], ['open', 0], ['closed', 0, 1006], ['wait', 1_000]]],
    ],
  },
};
