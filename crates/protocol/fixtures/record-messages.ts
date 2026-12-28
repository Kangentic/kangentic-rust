import { deflateSync } from 'fflate';
import { withCountingRandom } from './record-crypto';
import {
  openPushClear,
  PUSH_CLEAR_DATA_KEY,
  PUSH_ENVELOPE_DATA_KEY,
  sealedPushBlobLength,
  sealPushClear,
} from '../../../packages/protocol/src/crypto/push-clear';
import {
  openPushEnvelope,
  PUSH_CATEGORIES,
  PUSH_ENVELOPE_MAX_AGE_MS,
  PUSH_ENVELOPE_MAX_FUTURE_SKEW_MS,
  PUSH_SESSION_KINDS,
  sealPushEnvelope,
  sealPushJson,
} from '../../../packages/protocol/src/crypto/push-envelope';
import { ed25519 } from '@noble/curves/ed25519.js';
import { decodePairingQrPayload, encodePairingQrPayload, PAIRING_URI_SCHEME } from '../../../packages/protocol/src/pairing/qr';
import {
  capabilitySetToRosterCapabilities,
  encodeRosterEntryForSigning,
  findRosterDevice,
  isRosterEntryExpired,
  rosterDeviceCapabilitySet,
  signRosterEntry,
  verifyRosterEntry,
  type RosterDeviceEntry,
} from '../../../packages/protocol/src/roster/roster';
import * as framing from '../../../packages/protocol/src/wire/framing';
import type { BridgeMessage } from '../../../packages/protocol/src/wire/messages';

const hex = (bytes: Uint8Array): string => Buffer.from(bytes).toString('hex');
const unhex = (text: string): Uint8Array => Uint8Array.from(Buffer.from(text, 'hex'));
const key = (start: number): string => hex(Uint8Array.from({ length: 32 }, (_unused, index) => (start + index * 7) & 0xff));
const publicKeyOf = (secret: string): string => hex(ed25519.getPublicKey(unhex(secret)));
const utf8 = (text: string): Uint8Array => new TextEncoder().encode(text);

// === The QR code ===

interface QrInput { key: string; token: string; relayAddress: string; expiresAt: string; protocolVersion: string }
const qr: QrInput = { key: key(1), token: key(2), relayAddress: 'wss://relay.example.com', expiresAt: '2026-07-13T00:05:00.000Z', protocolVersion: '3' };
const encodeQr = (input: QrInput): string =>
  encodePairingQrPayload({ ...input, desktopStaticPublicKey: unhex(input.key), pairingToken: unhex(input.token) });
const uri = (body: Uint8Array | number[]): string => `kangentic-pair://${Buffer.from(body).toString('base64url')}`;
const length = (value: number): number[] => [value >>> 24, (value >>> 16) & 0xff, (value >>> 8) & 0xff, value & 0xff];
const qrHead = [1, ...unhex(key(1)), ...unhex(key(2))];
const wholeQr = [...Buffer.from(encodeQr(qr).slice('kangentic-pair://'.length), 'base64url')];

// === The roster ===

type RosterInput = Omit<RosterDeviceEntry, 'signature' | 'staticPublicKey'> & { key: string };
const device = {
  deviceId: 'd-1', key: key(1), displayName: 'A phone é😀', capabilities: ['read-stream', 'move-task', 'board-tool-read'], pairedAt: '2026-07-13T00:00:00.000Z', expiresAt: null,
} as RosterInput;
const deviceOf = ({ key: publicKey, ...rest }: RosterInput): Omit<RosterDeviceEntry, 'signature'> => ({ ...rest, staticPublicKey: unhex(publicKey) });
const devices = [
  device,
  { ...device, expiresAt: '2027-01-01T00:00:00.000Z' },
  { ...device, deviceId: '', displayName: '', capabilities: [], pairedAt: '' },
  // A name from a newer version stays in what is signed. The last two sort by UTF-16 unit, not by code point.
  { ...device, capabilities: ['zz-later', 'move-task', 'Move-task', '\uFFFD', '😀'] },
] as RosterInput[];

// === Push ===

const now = '2026-07-14T00:00:00.000Z';
const nowMs = Date.parse(now);
const day = 24 * 60 * 60 * 1000;
const clearEntry = { category: 'turn-complete', projectId: 'p-1', taskId: 't-1', sessionId: 's-1', notifiedAt: nowMs - 5 } as const;
const envelope = { category: 'input-required', projectId: 'p-1', taskId: 't-1', sessionId: 's-1', taskTitle: 'Fix é😀', detail: 'Text', sentAt: nowMs } as const;
const wholeEnvelope = { ...envelope, sessionKind: 'command-terminal', waitKind: 'question', title: 'A title', body: 'A body', clears: [clearEntry, { ...clearEntry, sessionKind: 'command-terminal' }] } as const;
const seal = (plaintext: unknown): string => withCountingRandom(() => sealPushJson(unhex(key(3)), unhex(key(1)), plaintext as object));
const sentAts = [nowMs - day - 1, nowMs - day, nowMs - 1, nowMs + 300_000, nowMs + 300_001];
const flipLast = (blob: string): string => {
  const bytes = Buffer.from(blob, 'base64url');
  bytes[bytes.length - 1] ^= 1;
  return bytes.toString('base64url');
};
const badBlobs = ['', 'A', '!!', 'A'.repeat(52), 'A'.repeat(54), seal([]), seal({ sentAt: nowMs }), flipLast(seal(envelope))];

// === Messages ===

const terminalEvent = { kind: 'terminal', sessionId: 's-1', taskId: 't-1', payload: { data: 'a\u001b[0m é😀' } };
const events: unknown[] = [
  terminalEvent,
  { kind: 'transcript', sessionId: 's-1', taskId: 't-1', payload: { mode: 'delta', revision: 1, totalEntries: 1, upserts: [{ index: 0, entry: { kind: 'user', uuid: 'u', ts: 1, text: 'hi' } }] } },
  { kind: 'transcript', sessionId: 's-1', taskId: 't-1', payload: { mode: 'reset', revision: 1, totalEntries: 1 } },
  { kind: 'activity', sessionId: 's-1', taskId: 't-1', payload: { type: 'activity', state: 'idle', reason: { kind: 'idle', since: 5, stopped: true } }, at: 1.5 },
  { kind: 'activity', sessionId: 's-1', taskId: 't-1', payload: { type: 'status', status: 'running', resuming: false, resumable: false } },
  { kind: 'terminal-resize', sessionId: 's-1', taskId: 't-1', payload: { cols: 80, rows: 24 } },
  { kind: 'board', projectId: 'p-1', payload: { change: 'task-updated', ids: ['t-1'] } },
  { kind: 'board', projectId: 'p-1', taskId: 't-1', payload: { change: 'grant-changed', ids: [] } },
  { kind: 'diff', taskId: 't-1', payload: null },
  { kind: 'diff', projectId: 'p-1', payload: null },
];
const request = { type: 'capability-request', requestId: 'r-1', verb: 'read-board', payload: { projectId: 'p-1', b: [1, 1.5, null] } };
const response = { type: 'capability-response', requestId: 'r-1', ok: false, payload: null, error: 'No', code: 'not-granted' };
const messages: unknown[] = [
  { type: 'heartbeat' }, request, { ...request, payload: null }, response, { type: 'capability-response', requestId: 'r-1', ok: true, payload: { a: 1 } },
  { type: 'capability-response', requestId: 'r-1', ok: false, code: 'a-newer-code' }, ...events.map((event) => ({ type: 'event', event })),
];

/** The object with one member left out, which is what `JSON.stringify` makes of `undefined`. */
const without = (value: Record<string, unknown>, field: string): Record<string, unknown> => ({ ...value, [field]: undefined });
const badMessages: unknown[] = [
  {}, { type: 5 }, { type: 'later' }, { type: 'heartbeat', extra: 1 }, { ...request, extra: 1 }, { ...response, extra: 1 },
  ...['requestId', 'verb', 'payload'].flatMap((field) => [without(request, field), { ...request, [field]: 5 }, { ...request, [field]: null }]),
  { ...request, verb: 'run-shell' }, { ...request, verb: '' }, { ...request, verb: 'run-shell', requestId: 5 }, { type: 'capability-request', requestId: 'r-1', verb: 'run-shell' },
  ...['requestId', 'ok', 'payload', 'error', 'code'].flatMap((field) => [without(response, field), { ...response, [field]: 5 }, { ...response, [field]: null }]),
  { type: 'event' }, { type: 'event', event: null }, { type: 'event', event: [] }, { type: 'event', event: {} }, { type: 'event', event: { kind: 5 } },
  { type: 'event', event: { kind: 'later', payload: 1 } }, { type: 'event', event: { kind: 'diff', taskId: 't-1', projectId: 'p-1', payload: null } }, { type: 'event', event: { kind: 'diff', payload: null } },
  // Two faults at once: the one the original looks for first is the one it names.
  { ...request, requestId: 5, verb: 5 }, { ...request, verb: 5, payload: undefined }, { ...request, verb: 'run-shell', payload: undefined },
  { ...response, requestId: 5, ok: 5 }, { ...response, ok: 5, error: 5 }, { ...response, error: 5, code: 5 },
  { type: 'event', event: { kind: 5 } }, { type: 'event', event: { kind: 'later' } }, { type: 'event', event: { kind: 'terminal', payload: 1 } },
  { type: 'event', event: { kind: 'terminal', sessionId: 5 } }, { type: 'event', event: { kind: 'board', taskId: 5, payload: 1 } },
  { type: 'event', event: { kind: 'diff', taskId: 5, projectId: 5, payload: null } }, { type: 'event', event: { kind: 'diff', taskId: 't-1', projectId: 5, payload: null } },
  // What the payload holds is not checked here.
  { type: 'event', event: { ...terminalEvent, payload: 5, extra: true } },
  ...(events as Record<string, unknown>[]).flatMap((event) => ['kind', 'sessionId', 'taskId', 'projectId', 'payload'].flatMap((field) =>
    [without(event, field), { ...event, [field]: 5 }, { ...event, [field]: null }].map((changed) => ({ type: 'event', event: changed })))),
];

const deflateFrame = (json: Uint8Array, declared = json.length): number[] => [1, ...Buffer.from(Uint32Array.of(declared).buffer), ...deflateSync(json)];
const heartbeat = utf8('{"type":"heartbeat"}');

/** A message whose JSON is `size` bytes, of one letter or of letters that do not pack well. */
function messageOfSize(size: number, packs: boolean): BridgeMessage {
  const empty = JSON.stringify({ type: 'capability-response', requestId: 'r', ok: true, payload: '' }).length;
  let state = 1;
  const next = (): string => {
    state = Math.imul(state, 48271) >>> 0;
    return String.fromCharCode(35 + ((state >>> 16) % 57));
  };
  const payload = packs ? 'a'.repeat(size - empty) : Array.from({ length: size - empty }, next).join('');
  return { type: 'capability-response', requestId: 'r', ok: true, payload };
}

const message = (error: unknown): string => (error as Error).message;

/** Whether the frame is read. When it is not, the text is the library's or the engine's own. */
const isRead = (frame: number[]): boolean => {
  try {
    framing.decodeMessage(Uint8Array.from(frame));
    return true;
  } catch {
    return false;
  }
};

export default {
  'message-constants': {
    call: () => ({
      maxFrameLength: framing.MAX_FRAME_LENGTH,
      maxDecodedLength: framing.MAX_DECODED_LENGTH,
      compressionThreshold: framing.COMPRESSION_THRESHOLD,
      errorCodes: Object.entries(framing).filter(([name]) => name.endsWith('_ERROR_CODE')).map(([, code]) => code as string).sort(),
      pairingUriScheme: PAIRING_URI_SCHEME,
      pushCategories: PUSH_CATEGORIES,
      pushSessionKinds: PUSH_SESSION_KINDS,
      pushMaxAgeMs: PUSH_ENVELOPE_MAX_AGE_MS,
      pushMaxFutureSkewMs: PUSH_ENVELOPE_MAX_FUTURE_SKEW_MS,
      pushDataKeys: [PUSH_ENVELOPE_DATA_KEY, PUSH_CLEAR_DATA_KEY],
    }),
    inputs: [[]],
  },
  'encode-pairing-qr': {
    call: encodeQr,
    inputs: [
      [qr], [{ ...qr, relayAddress: '', expiresAt: '', protocolVersion: '' }], [{ ...qr, relayAddress: 'é😀' }], [{ ...qr, relayAddress: 'a'.repeat(512) }],
      [{ ...qr, relayAddress: 'a'.repeat(513) }], [{ ...qr, relayAddress: 'é'.repeat(257) }],
      [{ ...qr, relayAddress: '', protocolVersion: '', expiresAt: 'a'.repeat(4096 - 77) }], [{ ...qr, relayAddress: '', protocolVersion: '', expiresAt: 'a'.repeat(4096 - 76) }],
    ],
  },
  'decode-pairing-qr': {
    call: (text: string) => {
      const payload = decodePairingQrPayload(text);
      return { ...payload, desktopStaticPublicKey: hex(payload.desktopStaticPublicKey), pairingToken: hex(payload.pairingToken) };
    },
    inputs: [
      uri(wholeQr), uri([...wholeQr, 1, 2, 3]), 'kangentic-pair://', 'KANGENTIC-PAIR://AAAA', 'https://example.com', '', 'kangentic-pair:/AAAA', 'kangentic-pair', ' kangentic-pair://AAAA',
      'kangentic-pair://!', 'kangentic-pair://A', `kangentic-pair://${'A'.repeat(8192)}`, `kangentic-pair://${'A'.repeat(8193)}`, `kangentic-pair://${'😀'.repeat(4096)}`, `kangentic-pair://${'😀'.repeat(4097)}`,
      uri(new Uint8Array(4096)), uri(new Uint8Array(4097)), uri(wholeQr.slice(0, 68)), uri(wholeQr.slice(0, 69)), uri([2, ...wholeQr.slice(1)]), uri([0, ...wholeQr.slice(1)]),
      ...Array.from({ length: wholeQr.length - 69 }, (_unused, cut) => uri(wholeQr.slice(0, 69 + cut))),
      uri([...qrHead, ...length(513), ...new Uint8Array(600)]), uri([...qrHead, ...length(0xffffffff)]), uri([...qrHead, ...length(0), ...length(0xffffffff)]),
      uri([...qrHead, ...length(0), ...length(0), ...length(0xffffffff)]), uri([...qrHead, ...length(0), ...length(0), ...length(0)]),
      uri([...qrHead, ...length(4), 0xef, 0xbb, 0xbf, 0x61, ...length(1), 0xff, ...length(0)]),
      uri([...qrHead, ...length(512), ...new Uint8Array(512).fill(97), ...length(0), ...length(0)]),
    ].map((text) => [text]),
  },
  'roster-entry': {
    call: (input: RosterInput, secret: string) => {
      const entry = signRosterEntry(unhex(secret), deviceOf(input));
      const verify = (publicKey: string, changed: RosterDeviceEntry): unknown => {
        try {
          return verifyRosterEntry(unhex(publicKey), changed);
        } catch (error) {
          return { error: message(error) };
        }
      };
      const own = publicKeyOf(secret);
      return {
        signingBytes: hex(encodeRosterEntryForSigning(deviceOf(input))),
        signature: hex(entry.signature),
        verified: [
          verify(own, entry), verify(publicKeyOf(key(9)), entry), verify(own, { ...entry, displayName: 'Another' }),
          verify(own, { ...entry, capabilities: [...entry.capabilities].reverse() }), verify('00', entry),
        ],
        capabilities: capabilitySetToRosterCapabilities(rosterDeviceCapabilitySet(entry)),
      };
    },
    inputs: devices.map((input) => [input, key(3)]),
  },
  'roster-entry-expired': {
    call: (expiresAt: string | null, at: string) => isRosterEntryExpired({ ...deviceOf(device), signature: new Uint8Array(), expiresAt }, new Date(at)),
    inputs: [
      null, '', 'soon', '2026-07-14T00:00:00.000Z', '2026-07-14T00:00:00.001Z', '2026-07-13T23:59:59.999Z', '2026-07-14', '2026-07-15', '2026-07-14T02:00:00+02:00', '2026-07-14T02:00:00.001+02:00',
      // Forms another date library may take, and JavaScript does not.
      '20260713', '2026-07-13T', '2026-07-13+00:00', '2026-07-13T00:00:00[UTC]', '2026-07-13T00:00:00Z[UTC]', '20260713T000000Z', '2026-07-13T000000Z', '2026-07-13T00Z', '2026-07-13T00:00Z',
      '2026-07-13T00:00:00+02', '2026-07-13T00:00:00+0200', '2026-07-13T00:00:00,5Z', '2026-13-01',
    ].map((expiresAt) => [expiresAt, now]),
  },
  'find-roster-device': {
    call: (ids: string[], wanted: string) => findRosterDevice({
      masterSigningPublicKey: new Uint8Array(), devices: ids.map((deviceId, index) => ({ ...deviceOf(device), signature: new Uint8Array(), deviceId, displayName: String(index) })),
    }, wanted)?.displayName ?? null,
    inputs: [[['a', 'b', 'b'], 'b'], [['a'], 'c'], [[], 'a']],
  },
  'seal-push': {
    call: (kind: 'envelope' | 'clear', plaintext: never) => ({
      blob: withCountingRandom(() => (kind === 'clear' ? sealPushClear : sealPushEnvelope)(unhex(key(3)), unhex(key(1)), plaintext)),
      length: sealedPushBlobLength(plaintext),
    }),
    inputs: [
      ['envelope', envelope], ['envelope', wholeEnvelope], ['envelope', { ...envelope, detail: 'a' }], ['envelope', { ...envelope, detail: 'ab' }],
      ['clear', { clears: [], sentAt: nowMs }], ['clear', { clears: [clearEntry], sentAt: nowMs }],
    ],
  },
  'open-push-envelope': {
    now,
    call: (pushKey: string, recipient: string, blob: string) => openPushEnvelope(unhex(pushKey), unhex(recipient), blob),
    inputs: [
      ...[envelope, wholeEnvelope, ...sentAts.map((sentAt) => ({ ...envelope, sentAt }))].map((plaintext) => [key(3), key(1), seal(plaintext)]),
      [key(4), key(1), seal(envelope)], [key(3), key(2), seal(envelope)], ...badBlobs.map((blob) => [key(3), key(1), blob]),
    ],
  },
  'open-push-clear': {
    now,
    call: (pushKey: string, recipient: string, blob: string) => openPushClear(unhex(pushKey), unhex(recipient), blob),
    inputs: [
      ...sentAts.map((sentAt) => [key(3), key(1), seal({ clears: [clearEntry], sentAt })]),
      [key(3), key(1), seal(envelope)], [key(4), key(1), seal({ clears: [], sentAt: nowMs })], ...badBlobs.map((blob) => [key(3), key(1), blob]),
    ],
  },
  'encode-message': {
    call: (value: BridgeMessage) => new TextDecoder().decode(framing.encodeMessage(value)),
    inputs: messages.map((value) => [value]),
  },
  'decode-message': {
    call: (json: string) => {
      try {
        return framing.decodeMessage(utf8(json));
      } catch (error) {
        return framing.isUnsupportedVerbError(error)
          ? { error: message(error), requestId: error.requestId, verb: error.verb }
          : { error: message(error) };
      }
    },
    inputs: [...messages, ...badMessages].map((value) => [JSON.stringify(value)]),
  },
  'decode-frame': {
    call: (frame: number[]) => framing.decodeMessage(Uint8Array.from(frame)),
    inputs: [
      [], [0], [2, 1], [255], [...utf8('[]')], [...utf8(' {}')], [1], [1, 1, 0, 0, 0], [1, 0, 0, 0, 0, 0], [1, 1, 0, 64, 0, 0], [1, 255, 255, 255, 255, 0],
      deflateFrame(heartbeat), [...deflateFrame(heartbeat), 1, 2, 3], deflateFrame(heartbeat, heartbeat.length + 1), deflateFrame(heartbeat, 4 * 1024 * 1024),
      // Cut at the length it declares, which leaves whole JSON.
      deflateFrame(utf8('{"type":"heartbeat"}   {}'), heartbeat.length), deflateFrame(utf8('5')), deflateFrame(utf8('[]')),
    ].map((frame) => [frame]),
  },
  'frame-limit': {
    /** A heartbeat with white space up to this many bytes. */
    call: (size: number) => {
      const [head, tail] = ['{"type":"heartbeat"', '}'];
      return framing.decodeMessage(utf8(head + ' '.repeat(size - head.length - tail.length) + tail));
    },
    inputs: [[framing.MAX_FRAME_LENGTH], [framing.MAX_FRAME_LENGTH + 1]],
  },
  'decode-corrupt-frame': {
    call: isRead,
    inputs: [
      deflateFrame(heartbeat).slice(0, -3), deflateFrame(heartbeat).slice(0, 6), deflateFrame(heartbeat, 5), [1, 5, 0, 0, 0, 7], [1, 5, 0, 0, 0, 255, 255, 255], [...utf8('{')], [...utf8('{"type":"heartbeat"')],
      [...utf8('{"type":"heartbeat"}x')], [...utf8('{"type":"heart\u0001"}')], deflateFrame(heartbeat),
    ].map((frame) => [frame]),
  },
  'decode-hand-made-frame': {
    /** Packed by hand, one stored block each. The port answers the other way on all three. */
    call: isRead,
    inputs: [
      // The block says 30 bytes, and holds the 20 the frame declares.
      [1, 20, 0, 0, 0, 1, 30, 0, 225, 255, ...heartbeat],
      // The only block is not marked as the last.
      [1, 20, 0, 0, 0, 0, 20, 0, 235, 255, ...heartbeat],
      // The check of the block's length is wrong.
      [1, 20, 0, 0, 0, 1, 20, 0, 0, 0, ...heartbeat],
    ].map((frame) => [frame]),
  },
  'message-size': {
    /** Which form a message of this size takes, that it reads back, and why it cannot be sent. */
    call: (size: number, packs: boolean) => {
      const value = messageOfSize(size, packs);
      const failure = framing.encodeMessageFailure(value);
      if (failure !== null) return { failure };
      const frame = framing.encodeMessage(value);
      return { failure, packed: frame[0] === 1, same: JSON.stringify(framing.decodeMessage(frame)) === JSON.stringify(value) };
    },
    inputs: [[4096, true], [4097, true], [100, true], [4097, false], [1024 * 1024, true], [1024 * 1024 + 1, true], [4 * 1024 * 1024, true], [4 * 1024 * 1024 + 1, true], [1024 * 1024 + 1, false], [2 * 1024 * 1024, false]],
  },
};

