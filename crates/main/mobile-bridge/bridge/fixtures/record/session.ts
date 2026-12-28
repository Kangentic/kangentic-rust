// One phone's session through scripted steps. `src/tests/session.rs` runs the port through the same ones.
//
// The keys are random, so the log holds what the phone can read of each frame and never its bytes.
import { mock } from 'node:test';
import {
  createKKHandshake, decodeMessage, deriveSecretstreamPair, encodeMessage, FrameTag, generateEd25519KeyPair, generateX25519KeyPair,
  SessionFrameKind, unwrapSessionFrame, wrapSessionFrame, type BridgeMessage, type SecretstreamDirectionPair, type Transport, type TransportState,
} from '../../../../../../packages/protocol/src/index';
import { mobileBridgeReporter } from '../../../../../../src/main/mobile-bridge/mobile-bridge-report';
import { BridgeSession, responseTooLargeRefusal } from '../../../../../../src/main/mobile-bridge/session/bridge-session';

type Step = [string, (string | number | Record<string, unknown> | null)?];

const START_MS = 1_000_000;
const EVENTS = [
  'transportState', 'connectionState', 'established', 'handshakeFailed', 'frameRejected', 'message', 'unsupportedVerb', 'peerAbsent', 'remoteClosed', 'forcedRedial', 'rekeyHoldReleased',
];

/** A text no compression makes much shorter, the same one in the port. */
function noise(length: number): string {
  let state = 1;
  let text = '';
  for (let index = 0; index < length; index += 1) {
    state = (Math.imul(state, 1103515245) + 12345) >>> 0;
    text += String.fromCharCode(33 + ((state >>> 16) % 90));
  }
  return text;
}
/** The words for a text that is no JSON are the reader's own, and only the log has them. */
const said = (value: unknown): unknown => (value instanceof SyntaxError ? 'not JSON' : value instanceof Error ? value.message : value);
const large = (length: number): BridgeMessage => ({ type: 'capability-response', requestId: 'large', ok: false, error: noise(length) });

function runSession(startState: TransportState, steps: Step[]): unknown {
  mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'], now: START_MS });
  const awake = Date.now;
  let slept = 0;
  Date.now = () => awake() + slept;
  const log: unknown[] = [];
  const note = (entry: Record<string, unknown>): void => { log.push({ at: Date.now() - START_MS, ...entry }); };
  mobileBridgeReporter.report = (error, options) => {
    note({ report: (error as Error).name, tags: options?.tags ?? {} });
    return true;
  };

  let state = startState;
  let lastPing: number | null = null;
  let refuses = false;
  let dropsAfter: number | null = null;
  const frameListeners = new Set<(frame: Uint8Array) => void>();
  const stateListeners = new Set<(state: TransportState) => void>();
  const setState = (next: TransportState): void => {
    if (state === next) return;
    state = next;
    if (next === 'connected') lastPing = null;
    for (const listener of stateListeners) listener(next);
  };

  const desktopKeys = generateX25519KeyPair();
  const phoneKeys = generateX25519KeyPair();
  const handshakes: Uint8Array[] = [];
  const replies: Uint8Array[] = [];
  let phone: SecretstreamDirectionPair | null = null;
  const arrives = (frame: Uint8Array): void => { for (const listener of [...frameListeners]) listener(frame); };
  const read = (payload: Uint8Array): unknown => {
    if (!phone) return 'nobody there';
    try {
      const { tag, plaintext } = phone.receive.open(payload);
      if (tag === FrameTag.Final) return 'goodbye';
      return plaintext.byteLength > 4096 ? 'something large' : decodeMessage(plaintext);
    } catch {
      return 'lost';
    }
  };

  const transport = {
    get state() { return state; },
    connect: () => Promise.resolve(),
    send: (frame: Uint8Array) => {
      if (refuses || state !== 'connected') throw new Error('RelayClient.send() called while not connected');
      if (dropsAfter !== null) {
        dropsAfter -= 1;
        if (dropsAfter < 0) {
          dropsAfter = null;
          setState('reconnecting');
          return;
        }
      }
      const { kind, payload } = unwrapSessionFrame(frame);
      if (kind === SessionFrameKind.Handshake) {
        handshakes.push(payload);
        note({ handshake: handshakes.length - 1, bytes: frame.byteLength });
      } else note({ sent: read(payload) });
    },
    close: () => { note({ closed: true }); setState('closed'); },
    onFrame: (listener: (frame: Uint8Array) => void) => { frameListeners.add(listener); return () => frameListeners.delete(listener); },
    onStateChange: (listener: (state: TransportState) => void) => { stateListeners.add(listener); return () => stateListeners.delete(listener); },
    get relayPingAgeMs() { return lastPing === null || state !== 'connected' ? null : Date.now() - lastPing; },
    get currentDialId() { return 'dial'; },
    bufferedAmount: 7,
    redialNow: (options: { force: boolean; reason: string }) => { note({ redial: options.reason, force: options.force }); setState('reconnecting'); },
  };

  const session = new BridgeSession({
    identity: { staticKeyPair: desktopKeys, masterSigningKeyPair: generateEd25519KeyPair(), createdAt: '' },
    deviceId: 'phone-1', remoteStaticPublicKey: phoneKeys.publicKey, capabilities: new Set(['read-board']), transport: transport as unknown as Transport,
  });
  let shown = '';
  const show = (): void => {
    const now = { shows: session.connectionState, link: session.relayLinkState, transport: session.transportState, established: session.isEstablished };
    if (JSON.stringify(now) === shown) return;
    shown = JSON.stringify(now);
    note(now);
  };
  for (const event of EVENTS) {
    session.on(event, (value: unknown) => {
      note({ event, ...(value === undefined ? {} : { value: said(value) }) });
      show();
    });
  }
  const send = (message: BridgeMessage, says: boolean): void => {
    try {
      const bytes = session.sendMessage(message);
      note({ sends: says ? bytes : 'something large' });
    } catch (error) {
      note({ sends: (error as Error).name, message: (error as Error).message });
    }
  };
  /** The phone answers handshake `number` and changes its keys. The answer may be late. */
  const answer = (number: number): Uint8Array => {
    const handshake = createKKHandshake({ initiator: false, localStatic: phoneKeys, remoteStatic: desktopKeys.publicKey });
    handshake.readMessage(handshakes[number < 0 ? handshakes.length + number : number]);
    const { message } = handshake.writeMessage(new Uint8Array(0));
    phone = deriveSecretstreamPair(handshake.getChainingKey(), false);
    return wrapSessionFrame(SessionFrameKind.Handshake, message);
  };
  const says = (plaintext: Uint8Array, tag?: FrameTag): void => {
    if (phone) arrives(wrapSessionFrame(SessionFrameKind.Application, phone.send.seal(plaintext, tag)));
  };

  show();
  for (const [what, value] of steps) {
    if (what === 'start') session.start();
    else if (what === 'wait') {
      for (let passed = 0; passed < (value as number); passed += 100) {
        mock.timers.tick(100);
        show();
      }
    } else if (what === 'sleeps') slept += value as number;
    else if (what === 'state') setState(value as TransportState);
    else if (what === 'ping') lastPing = Date.now();
    else if (what === 'answer') arrives(answer(value as number));
    else if (what === 'answers-late') replies.push(answer(value as number));
    else if (what === 'reply') arrives(replies[value as number]);
    else if (what === 'raw') arrives(Uint8Array.from(Buffer.from(value as string, 'hex')));
    else if (what === 'says') says(encodeMessage(value as unknown as BridgeMessage));
    else if (what === 'says-text') says(new TextEncoder().encode(value as string));
    else if (what === 'says-goodbye') says(new Uint8Array(0), FrameTag.Final);
    else if (what === 'send') send(value as unknown as BridgeMessage, true);
    else if (what === 'send-large') send(large(value as number), false);
    else if (what === 'goodbye') session.sendGoodbye();
    else if (what === 'refuses') refuses = value === 1;
    else if (what === 'drops-after') dropsAfter = value as number;
    else if (what === 'resume') note({ resumed: session.resumeFromSleep('the computer woke up') });
    else if (what === 'probe') {
      try {
        note({ probed: session.probePresenceNow() });
      } catch {
        // The socket refused it. The port answers that nothing went out.
        note({ probed: false });
      }
    }
    else if (what === 'redial') session.redialTransport('asked for');
    else session.dispose();
    show();
  }
  note({ dial: session.relayDialId, buffered: session.transportBufferedBytes });
  session.dispose();
  mock.timers.reset();
  return log;
}

const wait = (ms: number): Step => ['wait', ms];
const answer = (number = -1): Step => ['answer', number];
const START: Step = ['start'];
const UP: Step[] = [START, answer()];
const HEARTBEAT: Step = ['send', { type: 'heartbeat' }];
const PHONE_HEARTBEAT: Step = ['says', { type: 'heartbeat' }];
const REQUEST = { type: 'capability-request', requestId: 'r1', verb: 'read-board', payload: { projectId: 'p1' } };
const RECONNECT: Step[] = [['state', 'reconnecting'], wait(500), ['state', 'connected']];
const repeated = (count: number, ...steps: Step[]): Step[] => Array.from({ length: count }, () => steps).flat();
/** Two minutes after the handshake the next one goes out. */
const REKEY = wait(120_000);

const sessionInputs: Array<[TransportState, Step[]]> = [
  // The ordinary way, from before the first dial.
  ['idle', [START, ['state', 'connecting'], ['state', 'connected'], answer(), PHONE_HEARTBEAT, ['says', REQUEST], HEARTBEAT, ['dispose'], HEARTBEAT, ['goodbye'], ['dispose']]],
  ['connected', [HEARTBEAT, ['goodbye'], ['probe'], answer(), START, HEARTBEAT, wait(1000), answer(), HEARTBEAT]],
  // Frames nobody can read.
  ['connected', [...UP, ['raw', ''], ['raw', '07aa'], ['raw', '01aabb'], ['raw', '00aabb'], ['raw', `01${'aa'.repeat(60)}`], HEARTBEAT]],
  ['connected', [START, ['raw', '01aabb'], ['raw', '00aabb'], wait(1000), ['raw', '00aabb'], ['raw', '00aabb'], wait(2000), answer(), wait(10_000), HEARTBEAT]],
  // A newer phone, a message that is none, and one too long to send.
  ['connected', [...UP, ['says-text', '{"type":"capability-request","requestId":"r2","verb":"make-coffee","payload":{}}'], ['refuses', 1], ['says-text', '{"type":"capability-request","requestId":"r3","verb":"make-coffee","payload":{}}'], ['refuses', 0],
    ['says-text', '{"type":"capability-request","verb":"make-coffee","payload":{}}'], ['says-text', '{half'], ['says-text', '{"type":"new"}'], ['says-text', ''], ['says-text', 'x'], HEARTBEAT]],
  ['connected', [...UP, ['send-large', 1_300_000], HEARTBEAT, ['send-large', 5_000_000], ['send-large', 5000], ['send', responseTooLargeRefusal('r4') as unknown as Record<string, unknown>]]],
  // Nobody there: offline after two questions, one handshake for each connection.
  ['connected', [START, wait(4900), wait(200), wait(5000), wait(50_000), ...RECONNECT, wait(12_000), answer()]],
  ['connected', [START, wait(6000), ...RECONNECT, wait(6000), wait(5000)]],
  // Broken frames do not put the verdict off.
  ['connected', [START, ...repeated(24, ['raw', '00aabb'], wait(500)), answer()]],
  // New keys every two minutes, and one that gets no answer while the phone still talks.
  ['connected', [...UP, REKEY, answer(), REKEY, ...repeated(6, wait(3000), PHONE_HEARTBEAT), wait(3000), answer(-2)]],
  ['connected', [...UP, REKEY, wait(20_000), ...RECONNECT, answer()]],
  // The phone unpairs.
  ['connected', [...UP, ['says-goodbye'], HEARTBEAT, wait(130_000)]],
  ['connected', [...UP, ['goodbye'], HEARTBEAT, ['refuses', 1], ['goodbye'], HEARTBEAT]],
  ['connected', [...UP, REKEY, ['send', { type: 'heartbeat' }], ['goodbye'], ['dispose']]],
  ['connected', [...UP, ['state', 'reconnecting'], ['goodbye'], HEARTBEAT]],
  // A short gap does not show, a long one does.
  ['connected', [...UP, ...RECONNECT, wait(200), answer(), wait(3000)]],
  ['connected', [...UP, ['state', 'reconnecting'], wait(2500), ['state', 'connected'], answer()]],
  ['connected', [...UP, ['state', 'reconnecting'], wait(1000), ['state', 'closed'], wait(2000)]],
  ['connected', [START, wait(11_000), ...RECONNECT, wait(3000), ['state', 'reconnecting'], wait(3000)]],
  ['connected', [START, wait(1000), ['state', 'reconnecting'], wait(3000)]],
  ['connected', [START, wait(11_000), ['state', 'reconnecting'], ['dispose'], wait(5000)]],
  ['connected', [...UP, ['state', 'reconnecting'], ['dispose'], wait(5000)]],
  ['connected', [START, wait(1000), ['dispose'], wait(200_000)]],
  ['connected', [START, ['raw', '00aabb'], ['dispose'], wait(5000), ['redial'], ['resume'], ['probe']]],
  // What waits for new keys.
  ['connected', [...UP, REKEY, HEARTBEAT, ['send', { type: 'capability-response', requestId: 'r5', ok: true, payload: [1, 'two'] }], wait(1300), answer(), HEARTBEAT]],
  ['connected', [...UP, REKEY, ['answers-late', -1], HEARTBEAT, wait(6000), HEARTBEAT, ['answers-late', -1], ['reply', 0], HEARTBEAT, ['reply', 1], HEARTBEAT]],
  ['connected', [...UP, REKEY, HEARTBEAT, PHONE_HEARTBEAT, wait(11_000), HEARTBEAT]],
  ['connected', [...UP, REKEY, HEARTBEAT, ['raw', '00aabb'], HEARTBEAT, wait(6000), answer()]],
  ['connected', [...UP, REKEY, HEARTBEAT, ['state', 'reconnecting'], wait(500), ['state', 'connected'], answer(), HEARTBEAT]],
  ['connected', [...UP, REKEY, HEARTBEAT, HEARTBEAT, HEARTBEAT, ['drops-after', 1], answer(), wait(500), ['state', 'connected'], answer(), HEARTBEAT]],
  ['connected', [...UP, REKEY, ...repeated(12, ['send-large', 950_000]), HEARTBEAT]],
  ['connected', [...UP, REKEY, HEARTBEAT, ['probe'], ['answers-late', -2], ['answers-late', -1], ['reply', 0], wait(1000), ['reply', 1]]],
  // A handshake that never left.
  ['connected', [...UP, ['refuses', 1], ['probe'], ['refuses', 0], HEARTBEAT, ['refuses', 1], ...repeated(10, ['probe']), ['refuses', 0], ['probe'], answer(), HEARTBEAT]],
  ['connected', [...UP, REKEY, HEARTBEAT, ['refuses', 1], ['probe'], ['refuses', 0], HEARTBEAT, answer(), HEARTBEAT]],
  // The same reply twice, and one to a handshake that is over.
  ['connected', [START, ['answers-late', 0], ['reply', 0], ['reply', 0], REKEY, ['reply', 0], HEARTBEAT, wait(6000), answer(), HEARTBEAT]],
  // At eight unanswered no more go out.
  ['connected', [...UP, ...repeated(12, ['probe'], PHONE_HEARTBEAT, wait(1000)), answer(-1)]],
  // The phone went silent on a socket it answered on.
  ['connected', [...UP, REKEY, wait(10_000), wait(500), ['state', 'connected'], answer()]],
  ['connected', [...UP, REKEY, wait(1000), ['raw', '07'], wait(10_000), wait(120_000)]],
  ['connected', [...UP, wait(119_000), ['state', 'reconnecting'], wait(1000), wait(20_000)]],
  // A parked socket with no pings to read is asked every two minutes.
  ['connected', [START, wait(126_000), wait(500), ['state', 'connected'], wait(12_000), wait(115_000)]],
  // With pings it is judged by them.
  ['connected', [START, wait(20_000), ...repeated(20, ['ping'], wait(30_000)), wait(100_000), ['state', 'connected'], wait(130_000)]],
  ['connected', [START, wait(118_000), ['ping'], answer(), wait(60_000), wait(70_000), answer(), wait(130_000)]],
  ['connected', [START, wait(1000), ['ping'], wait(2000), ['dispose'], wait(100_000)]],
  // The computer slept, so the pings that wait are read before the socket is judged.
  ['connected', [START, ['ping'], ['sleeps', 100_000], wait(15_000), ['ping'], wait(30_000)]],
  // Silent for exactly as long as it may be, and one check longer.
  ['connected', [START, wait(15_000), ['ping'], wait(75_000), wait(15_000)]],
  // The computer woke up, or somebody asks.
  ['connected', [START, wait(11_000), ['resume']]],
  ['connected', [START, ['resume'], wait(500), ['state', 'connected'], ['probe'], answer(), ['resume'], ['resume'], wait(11_000)]],
  ['connected', [...UP, ['state', 'reconnecting'], wait(500), ['resume'], ['state', 'connected'], ['resume'], answer(), ['redial'], ['redial'], wait(3000)]],
  ['idle', [START, ['probe'], ['resume'], ['redial']]],
];

export default {
  session: { call: runSession, inputs: sessionInputs },
};
