import { createBufferedPush } from '../../../../src/preload/buffered-push';
import { createLocalFontList, listMonospaceFontFamilies, type LocalFontDependencies } from '../../../../src/preload/local-fonts';
import { suppressConditionalMediation } from '../../../../src/preload/passkey-conditional-shim';
import { PtyPortClient, type PtyPortEndpoint } from '../../../../src/preload/pty-port-client';
import { guardPushCallbacks } from '../../../../src/preload/push-callback-guard';
import type { ScrollbackInvokeResult, ToPtyHostPortMessage } from '../../../../src/shared/pty/pty-port-protocol';

/** Lets every promise that can settle do so. */
const settle = () => new Promise((resolve) => { setImmediate(resolve); });

type Step = [action: string, ...values: unknown[]];

/** `reactions` are the steps a subscriber takes itself when it hears a message: `{ 'one:a': [...] }`. */
function bufferedPush(steps: Step[], reactions: Record<string, Step[]>): string[] {
  const push = createBufferedPush<[message: string]>();
  const stops = new Map<string, () => void>();
  const log: string[] = [];
  const take = ([action, value]: Step): void => {
    const name = String(value);
    if (action === 'deliver') push.deliver(name);
    else if (action === 'stop') stops.get(name)?.();
    else {
      stops.set(name, push.subscribe((message) => {
        log.push(`${name}:${message}`);
        (reactions[`${name}:${message}`] ?? []).forEach(take);
      }));
    }
  };
  steps.forEach(take);
  return log;
}

async function pushGuard(outcome: 'returns' | 'throws' | 'resolves' | 'rejects'): Promise<unknown> {
  const failures: string[] = [];
  const work = {
    returns: () => 42,
    throws: () => { throw new Error('boom'); },
    resolves: async () => 42,
    rejects: async () => { throw new Error('boom'); },
  }[outcome];
  const api = { config: { onChanged: (callback: () => unknown) => callback } };
  guardPushCallbacks(api, (method, error) => { failures.push(`${method}: ${(error as Error).message}`); });
  const returned = await Promise.resolve(api.config.onChanged(work)()).catch(() => undefined);
  await settle();
  return { returned: returned ?? null, failures };
}

async function ptyPort(steps: Step[]): Promise<string[]> {
  const log: string[] = [];
  const answers = new Map<number, { resolve(value: ScrollbackInvokeResult | string): void; reject(error: unknown): void }>();
  const heard = new Map<string, Set<(event: { data: unknown }) => void>>();
  const stops = new Map<string, () => void>();
  const client = new PtyPortClient((sessionId, requestId) => {
    log.push(`asked ${sessionId} ${requestId}`);
    return new Promise((resolve, reject) => { answers.set(requestId, { resolve, reject }); });
  });
  const port = (name: string): PtyPortEndpoint => {
    const listeners = new Set<(event: { data: unknown }) => void>();
    heard.set(name, listeners);
    return {
      postMessage: (message: ToPtyHostPortMessage) => { log.push(`${name} sent ${JSON.stringify(message)}`); },
      addEventListener: (_type, listener) => { listeners.add(listener); },
      removeEventListener: (_type, listener) => { listeners.delete(listener); },
      start: () => { log.push(`${name} started`); },
      close: () => { log.push(`${name} closed`); },
    };
  };
  let asked = 0;
  const take = ([action, ...values]: Step): void => {
    const name = String(values[0]);
    if (action === 'attach') client.attachPort(port(name));
    else if (action === 'write') client.write(name, String(values[1]));
    else if (action === 'ack') client.ack(name, Number(values[1]));
    else if (action === 'stop') stops.get(name)?.();
    else if (action === 'answer') answers.get(Number(values[0]))?.resolve(values[1] as ScrollbackInvokeResult);
    else if (action === 'refuse') answers.get(Number(values[0]))?.reject(new Error(String(values[1])));
    else if (action === 'ask') {
      const request = ++asked;
      client.getScrollback(name).then(
        (data) => log.push(`${request} answered ${data}`),
        (error) => log.push(`${request} failed ${error.message}`),
      );
    } else if (action === 'hear') {
      for (const listener of [...heard.get(name) ?? []]) listener({ data: values[1] });
    } else {
      stops.set(name, client.onData((sessionId, data) => {
        log.push(`${name} heard ${sessionId} ${data}`);
        ((values[1] ?? []) as Step[]).forEach(take);
        if (values[2]) throw new Error(String(values[2]));
      }));
    }
  };
  const real = console.error;
  console.error = (text: string, error: Error) => { log.push(`${text} ${error.message}`); };
  try {
    for (const step of steps) {
      take(step);
      await settle();
    }
  } finally {
    console.error = real;
  }
  return log;
}

/** Widths of the three samples by the font list they are drawn in. `null` cannot be measured. */
type Widths = Record<string, [narrow: number, wide: number, space: number] | null>;
const PROPORTIONAL: [number, number, number] = [40, 160, 50];
const FIXED: [number, number, number] = [100, 100, 100];

function fonts(answers: (string[] | null)[], widths: Widths, clockStep: number) {
  const seen = { queries: 0, yields: 0, measured: [] as string[] };
  let clock = 0;
  const dependencies: LocalFontDependencies = {
    queryLocalFonts: async () => {
      const families = answers[Math.min(seen.queries++, answers.length - 1)];
      if (!families) throw new Error('denied');
      return families.map((family) => ({ family }));
    },
    measureTextWidth: (text, list) => {
      seen.measured.push(`${text} ${list}`);
      const face = list in widths ? widths[list] : PROPORTIONAL;
      if (!face) throw new Error('no canvas');
      return face['iM '.indexOf(text[0])];
    },
    yieldToEventLoop: async () => { seen.yields += 1; },
    now: () => (clock += clockStep),
  };
  return { dependencies, seen };
}

const many = Array.from({ length: 12 }, (_, index) => `Family ${String(index).padStart(2, '0')}`);
const fixed = (...families: string[]): Widths => Object.fromEntries(families.map((family) => [`"${family}", serif`, FIXED]));
const data = (text: string) => ({ type: 'data', sessionId: 's', data: text });

export const bridgeRecordings = {
  'buffered-push': {
    call: bufferedPush,
    inputs: [
      [[['deliver', 'a'], ['deliver', 'b'], ['subscribe', 'one'], ['deliver', 'c'], ['subscribe', 'two'], ['deliver', 'd']], {}],
      [[['subscribe', 'one'], ['stop', 'one'], ['deliver', 'a'], ['stop', 'one'], ['subscribe', 'two']], {}],
      // One that leaves, or one that joins, while a message is on its way.
      [[['subscribe', 'one'], ['subscribe', 'two'], ['deliver', 'a'], ['deliver', 'b']], { 'one:a': [['stop', 'two']] }],
      [[['subscribe', 'one'], ['deliver', 'a'], ['deliver', 'b']], { 'one:a': [['subscribe', 'two']] }],
      // A message sent, and a second subscriber, while what waited is handed over.
      [[['deliver', 'a'], ['deliver', 'b'], ['subscribe', 'one']], { 'one:a': [['deliver', 'c']] }],
      [[['deliver', 'a'], ['deliver', 'b'], ['subscribe', 'one']], { 'one:a': [['subscribe', 'two'], ['deliver', 'c']] }],
    ] as [Step[], Record<string, Step[]>][],
  },
  'push-guard': { call: pushGuard, inputs: (['returns', 'throws', 'resolves', 'rejects'] as const).map((outcome): [typeof outcome] => [outcome]) },
  'pty-port': {
    call: ptyPort,
    inputs: ([
      [['write', 's', 'a'], ['ack', 's', 40], ['write', 's', 'b'], ['attach', 'P'], ['write', 's', 'c'], ['ack', 's', 1.5]],
      [['attach', 'P'], ['listen', 'one'], ['listen', 'two'], ['hear', 'P', data('x')], ['stop', 'one'], ['hear', 'P', data('y')]],
      // A listener that writes, leaves, removes another, adds one and fails.
      [['attach', 'P'], ['listen', 'one', [['ack', 's', 1], ['stop', 'two'], ['stop', 'one']]], ['listen', 'two'], ['listen', 'three'], ['hear', 'P', data('x')]],
      [['attach', 'P'], ['listen', 'one', [['listen', 'late'], ['stop', 'one']]], ['listen', 'two'], ['hear', 'P', data('x')], ['hear', 'P', data('y')]],
      [['attach', 'P'], ['listen', 'one', [], 'disposed terminal'], ['listen', 'two'], ['hear', 'P', data('x')]],
      // A listener that takes a new port, writes and asks on it, and then fails.
      [['attach', 'P'], ['listen', 'one', [['attach', 'Q'], ['write', 's', 'k'], ['ask', 't']], 'late'], ['listen', 'two'], ['hear', 'P', data('x')], ['stop', 'one'], ['hear', 'P', data('dead')], ['hear', 'Q', data('y')]],
      // Earlier output: through the port in either order, from main, as plain text, and failed.
      [['attach', 'P'], ['ask', 's'], ['answer', 1, { sentToPort: true }], ['hear', 'P', { type: 'scrollback', requestId: 1, data: 'x' }], ['hear', 'P', { type: 'scrollback', requestId: 1, data: 'twice' }]],
      [['attach', 'P'], ['ask', 's'], ['hear', 'P', { type: 'scrollback', requestId: 1, data: 'x' }], ['answer', 1, { sentToPort: true }]],
      [['ask', 's'], ['answer', 1, { sentToPort: false, data: 'x' }]],
      [['ask', 's'], ['ask', 't'], ['answer', 2, 'plain'], ['answer', 1, '']],
      [['ask', 's'], ['refuse', 1, 'no such session'], ['attach', 'P'], ['hear', 'P', { type: 'scrollback', requestId: 1, data: 'late' }]],
      [['attach', 'P'], ['ask', 's'], ['hear', 'P', { type: 'scrollbackFailed', requestId: 1, message: 'sample failed' }], ['answer', 1, { sentToPort: false, data: 'late' }]],
      [['attach', 'P'], ['ask', 's'], ['listen', 'one'], ...[
        'garbage', null, 7, [], {}, { type: 'other' }, { type: 'data', sessionId: 's' }, { type: 'data', sessionId: 1, data: 'x' },
        { type: 'scrollback', requestId: '1', data: 'x' }, { type: 'scrollback', requestId: 101, data: 'x' }, { type: 'scrollback', requestId: 1 },
        { type: 'scrollbackFailed', requestId: 1 }, { type: 'data', sessionId: 's', data: 'extra', more: 1 },
        ['data', 's', 'x'], ['scrollback', 1, 'x'], { type: 0, sessionId: 's', data: 'x' },
      ].map((message): Step => ['hear', 'P', message])],
      // A new port after the host restarted.
      [['attach', 'P'], ['listen', 'one'], ['ask', 's'], ['ask', 't'], ['answer', 1, { sentToPort: true }], ['attach', 'Q'], ['hear', 'P', data('dead')], ['hear', 'Q', data('new')],
        ['write', 's', 'k'], ['hear', 'Q', { type: 'scrollback', requestId: 2, data: 'x' }], ['answer', 2, { sentToPort: true }], ['attach', 'R']],
      [['ask', 's'], ['answer', 1, { sentToPort: true }], ['write', 's', 'a'], ['attach', 'P'], ['attach', 'Q']],
    ] as Step[][]).map((steps): [Step[]] => [steps]),
  },
  'monospace-font-families': {
    call: async (families: string[] | null, widths: Widths, clockStep: number) => {
      const { dependencies, seen } = fonts([families], widths, clockStep);
      const listed = await listMonospaceFontFamilies(dependencies);
      return { listed, yields: seen.yields, measured: seen.measured };
    },
    inputs: [
      [['Menlo', 'Arial', 'Consolas', 'Consolas', 'Menlo', '\u00e9clair', 'Zed', 'eclipse'], fixed('Menlo', 'Consolas', '\u00e9clair', 'Zed', 'eclipse'), 0],
      [['Webdings', 'Consolas'], { ...fixed('Consolas'), '"Webdings", serif': [320, 320, 160] }, 0],
      [['Near', 'Far', 'Nothing', 'Negative'], { '"Near", serif': [100, 100.4, 99.6], '"Far", serif': [100, 100.5, 100], '"Nothing", serif': [0, 0, 0], '"Negative", serif': [-1, -1, -1] }, 0],
      [['Georgia', 'Arial'], {}, 0],
      [['Arial', 'Consolas'], { serif: FIXED, 'sans-serif': FIXED }, 0],
      [['Consolas', 'Other'], { serif: FIXED, '"Consolas", sans-serif': FIXED }, 0],
      [['Odd "Mono", \\Regular', '', '   ', '\ufeff\u00a0'], fixed('Odd \\"Mono\\", \\\\Regular'), 0],
      [many, fixed(...many), 4], [many, fixed(...many), 6], [many, fixed(...many), 1],
      [[], {}, 0],
      [null, {}, 0],
      [['Consolas'], { '"Consolas", serif': null }, 0],
    ] as [string[] | null, Widths, number][],
  },
  'local-font-list': {
    // `asks` is how many callers arrive together, round after round.
    call: async (queryAnswers: (string[] | null)[], asks: number[]) => {
      const { dependencies, seen } = fonts(queryAnswers, fixed('Consolas'), 0);
      const list = createLocalFontList(dependencies);
      const rounds: string[][][] = [];
      for (const callers of asks) rounds.push(await Promise.all(Array.from({ length: callers }, () => list())));
      return { rounds, queries: seen.queries };
    },
    inputs: [[[['Consolas']], [1, 1]], [[['Consolas']], [2]], [[null, ['Consolas']], [1, 1, 1]], [[[]], [1, 1]], [[null, []], [3, 2]]] as [(string[] | null)[], number[]][],
  },
  'passkey-shim': { call: () => suppressConditionalMediation.toString(), inputs: [[]] },
};
