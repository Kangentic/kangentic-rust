import { CipherState } from '../../../packages/protocol/src/crypto/noise/cipher-state';
import { HandshakeState } from '../../../packages/protocol/src/crypto/noise/handshake-state';
import { IKPSK0_PATTERN, KK_PATTERN } from '../../../packages/protocol/src/crypto/noise/patterns';
import {
  aeadDecrypt,
  aeadEncrypt,
  bytesToHex,
  deriveLabeledKey,
  ed25519Sign,
  ed25519Verify,
  generateEd25519KeyPair,
  generateX25519KeyPair,
  hexToBytes,
  x25519PublicKeyFrom,
  x25519SharedSecret,
  xaeadDecrypt,
  xaeadEncrypt,
  type X25519KeyPair,
} from '../../../packages/protocol/src/crypto/primitives';
import { deriveShortAuthenticationString } from '../../../packages/protocol/src/crypto/sas';
import { deriveSecretstreamPair, type FrameTag } from '../../../packages/protocol/src/crypto/secretstream';
import { derivePairingSlotId, deriveSessionSlotId } from '../../../packages/protocol/src/crypto/slot';
import { openPairingConfirm, sealPairingConfirm } from '../../../packages/protocol/src/pairing/confirm';
import { encodeProtocolVersion } from '../../../packages/protocol/src/version';

const hex = (bytes: Uint8Array): string => Buffer.from(bytes).toString('hex');
const unhex = (text: string): Uint8Array => Uint8Array.from(Buffer.from(text, 'hex'));
/** 32 bytes that count up from `start`: a different, repeatable key for each number. */
const key = (start: number): string => hex(Uint8Array.from({ length: 32 }, (_unused, index) => (start + index * 7) & 0xff));
const keyPair = (secret: string): X25519KeyPair => ({ secretKey: unhex(secret), publicKey: x25519PublicKeyFrom(unhex(secret)) });
const flip = (text: string, at: number): string => {
  const bytes = unhex(text);
  bytes[at < 0 ? bytes.length + at : at] ^= 1;
  return hex(bytes);
};

/** Runs `call` with the browser's random bytes counting up from 1. */
export function withCountingRandom<Result>(call: () => Result): Result {
  let next = 1;
  const original = Object.getOwnPropertyDescriptor(globalThis.crypto, 'getRandomValues');
  Object.defineProperty(globalThis.crypto, 'getRandomValues', {
    configurable: true,
    value: (bytes: Uint8Array): Uint8Array => bytes.fill(0).map((_unused, index, all) => { all[index] = next++ & 0xff; return all[index]; }),
  });
  try {
    return call();
  } finally {
    if (original) Object.defineProperty(globalThis.crypto, 'getRandomValues', original);
    else delete (globalThis.crypto as { getRandomValues?: unknown }).getRandomValues;
  }
}

interface HandshakeSetup {
  pattern: 'KK' | 'IKpsk0';
  phone: string;
  desktop: string;
  /** What the phone takes for the desktop's secret, and the other way round. */
  phoneExpects?: string;
  desktopExpects?: string;
  /** The key the phone takes for the desktop's, as it is and not made from a secret. */
  phoneExpectsPublic?: string;
  phoneToken?: string;
  desktopToken?: string;
  phoneVersion?: string;
  desktopVersion?: string;
  /** Not named, the phone starts. */
  desktopStarts?: boolean;
}

/**
 * Two sides and a script. `write` makes the next message from a payload, `read` reads the last one, and
 * `flip`, `cut`, `add` and `set` change it on the way. A step that throws gives its error.
 */
function runHandshake(setup: HandshakeSetup, steps: string[][]): unknown {
  const pattern = setup.pattern === 'KK' ? KK_PATTERN : IKPSK0_PATTERN;
  const phone = keyPair(setup.phone);
  const desktop = keyPair(setup.desktop);
  const phoneInitiates = setup.desktopStarts !== true;
  const sides: Record<string, HandshakeState> = {
    phone: new HandshakeState({
      pattern,
      initiator: phoneInitiates,
      prologue: encodeProtocolVersion(setup.phoneVersion),
      s: phone,
      rs: setup.phoneExpectsPublic !== undefined ? unhex(setup.phoneExpectsPublic) : x25519PublicKeyFrom(unhex(setup.phoneExpects ?? setup.desktop)),
      ...(setup.phoneToken !== undefined ? { psk: unhex(setup.phoneToken) } : {}),
      generateEphemeral: () => keyPair(key(101)),
    }),
    desktop: new HandshakeState({
      pattern,
      initiator: !phoneInitiates,
      prologue: encodeProtocolVersion(setup.desktopVersion),
      s: desktop,
      ...(setup.pattern === 'KK' ? { rs: x25519PublicKeyFrom(unhex(setup.desktopExpects ?? setup.phone)) } : {}),
      ...(setup.desktopToken !== undefined ? { psk: unhex(setup.desktopToken) } : {}),
      generateEphemeral: () => keyPair(key(202)),
    }),
  };
  let message = '';
  return steps.map(([who, what, value]) => {
    if (who === 'wire') {
      if (what === 'flip') message = flip(message, Number(value));
      if (what === 'cut') message = message.slice(0, Number(value) * 2);
      if (what === 'add') message += value;
      if (what === 'set') message = value;
      return message;
    }
    const side = sides[who];
    try {
      const split = what === 'write' ? side.writeMessage(unhex(value)) : side.readMessage(unhex(message));
      const text = 'message' in split ? split.message : split.payload;
      if (what === 'write') message = hex(text);
      const remote = side.getRemoteStaticKey();
      return {
        text: hex(text),
        hash: hex(side.getHandshakeHash()),
        remote: remote ? hex(remote) : null,
        finished: split.split
          ? {
              chainingKey: hex(side.getChainingKey()),
              // Two each, because the second has another nonce.
              firstSeals: ['0203', '0203'].map((plaintext) => hex(split.split![0].encryptWithAd(unhex('01'), unhex(plaintext)))),
              secondSeals: ['04', '05'].map((plaintext) => hex(split.split![1].encryptWithAd(unhex(''), unhex(plaintext)))),
            }
          : null,
      };
    } catch (error) {
      return { error: (error as Error).message };
    }
  });
}

const session: HandshakeSetup = { pattern: 'KK', phone: key(1), desktop: key(50) };
const pairing: HandshakeSetup = { pattern: 'IKpsk0', phone: key(1), desktop: key(50), phoneToken: key(9), desktopToken: key(9) };
const wholeHandshake = [['phone', 'write', ''], ['desktop', 'read'], ['desktop', 'write', ''], ['phone', 'read']];
const desktopReads = (...changes: string[][]): string[][] => [['phone', 'write', 'aabb'], ...changes, ['desktop', 'read']];
const phoneReads = (...changes: string[][]): string[][] => [...wholeHandshake.slice(0, 3), ...changes, ['phone', 'read'], ['phone', 'read'], ['phone', 'write', '']];

/** Public keys that give every secret key the same all-zero answer. The last is the first with its top bit set. */
const lowOrderKeys = [
  '00'.repeat(32),
  `01${'00'.repeat(31)}`,
  'e0eb7a7c3b41b8ae1656e3faf19fc46ada098deb9c32b1fd866205165f49b800',
  '5f9c95bca3508c24b1d0b1559c83ef5b04445cc4581c8e86d8224eddd09f1157',
  `ec${'ff'.repeat(30)}7f`,
  `ed${'ff'.repeat(30)}7f`,
  `ee${'ff'.repeat(30)}7f`,
  `${'00'.repeat(31)}80`,
];

/** The key with its top bit the other way. The bit is ignored, so it is the same key in another form. */
const otherTopBit = (publicKey: string): string => {
  const bytes = unhex(publicKey);
  bytes[31] ^= 0x80;
  return hex(bytes);
};

const signingSecret = '9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60';
const signingPublic = 'd75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a';
const signature = hex(ed25519Sign(unhex('6869'), unhex(signingSecret)));

const allBytes = hex(Uint8Array.from({ length: 256 }, (_unused, index) => index));

const cryptoRecordings = {
  'generate-key-pairs': {
    call: () => withCountingRandom(() => [generateX25519KeyPair(), generateEd25519KeyPair()].map((pair) => ({ secret: hex(pair.secretKey), public: hex(pair.publicKey) }))),
    inputs: [[]],
  },
  'x25519-public-key': {
    call: (secret: string) => hex(x25519PublicKeyFrom(unhex(secret))),
    inputs: [
      ['77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ac177fba51db92c2a'],
      [key(1)], ['00'.repeat(32)], ['ff'.repeat(32)], [''], ['01'], ['00'.repeat(33)],
    ],
  },
  'x25519-shared-secret': {
    call: (secret: string, peer: string) => hex(x25519SharedSecret(unhex(secret), unhex(peer))),
    inputs: [
      ['a546e36bf0527c9d3b16154b82465edd62144c0ac1fc5a18506a2244ba449ac4', 'e6db6867583030db3594c1a424b15f7c726624ec26b3353b10a903a6d0ab1c4c'],
      // The top bit of a public key is ignored.
      ['a546e36bf0527c9d3b16154b82465edd62144c0ac1fc5a18506a2244ba449ac4', 'e6db6867583030db3594c1a424b15f7c726624ec26b3353b10a903a6d0ab1ccc'],
      ...lowOrderKeys.flatMap((peer) => [[key(1), peer], [key(1), otherTopBit(peer)]]),
      [key(1), ''], [key(1), '00'.repeat(31)], ['', key(2)], ['00', '00'],
    ],
  },
  'ed25519-sign': {
    call: (message: string, secret: string) => hex(ed25519Sign(unhex(message), unhex(secret))),
    inputs: [['', signingSecret], ['6869', signingSecret], [allBytes, key(3)], ['', ''], ['', '00'.repeat(64)]],
  },
  'ed25519-verify': {
    call: (signed: string, message: string, publicKey: string) => ed25519Verify(unhex(signed), unhex(message), unhex(publicKey)),
    inputs: [
      [signature, '6869', signingPublic], [signature, '686a', signingPublic], [flip(signature, 0), '6869', signingPublic],
      [flip(signature, 40), '6869', signingPublic], [flip(signature, 63), '6869', signingPublic], ['ff'.repeat(64), '6869', signingPublic],
      [signature, '6869', flip(signingPublic, 0)], [signature, '6869', 'ff'.repeat(32)], [signature, '6869', `02${'00'.repeat(31)}`],
      ['', '6869', signingPublic], [signature.slice(2), '6869', signingPublic], [signature, '6869', ''], [signature, '6869', signingPublic + '00'],
    ],
  },
  'derive-labeled-key': {
    call: (secret: string, label: string, length: number) => hex(deriveLabeledKey(unhex(secret), label, length)),
    inputs: [[key(1), 'a-label', 32], [key(1), 'another-label', 32], [key(1), 'é😀', 9], ['', '', 24], [allBytes, 'a secret longer than one block', 100]],
  },
  aead: {
    call: (secret: string, counter: string, associatedData: string, plaintext: string) =>
      hex(aeadEncrypt(unhex(secret), BigInt(counter), unhex(associatedData), unhex(plaintext))),
    inputs: [[key(1), '0', '', ''], [key(1), '1', '01', allBytes], [key(1), '18446744073709551614', '', '00'], [key(1), '4294967296', '', '00']],
  },
  'aead-open': {
    call: (secret: string, counter: string, associatedData: string, ciphertext: string) =>
      hex(aeadDecrypt(unhex(secret), BigInt(counter), unhex(associatedData), unhex(ciphertext))),
    inputs: [
      ...['', '00', '00'.repeat(15), '00'.repeat(16), '00'.repeat(40), hex(aeadEncrypt(unhex(key(1)), 0n, unhex(''), unhex('aabb')))].map((ciphertext) => [key(1), '0', '', ciphertext]),
      ...[['5', '01'], ['0', '01'], ['5', '02']].map(([counter, associatedData]) => [key(1), counter, associatedData, hex(aeadEncrypt(unhex(key(1)), 5n, unhex('01'), unhex('aabb')))]),
    ],
  },
  xaead: {
    call: (secret: string, nonce: string, associatedData: string, plaintext: string) => {
      const sealed = xaeadEncrypt(unhex(secret), unhex(nonce), unhex(associatedData), unhex(plaintext));
      return { sealed: hex(sealed), opened: hex(xaeadDecrypt(unhex(secret), unhex(nonce), unhex(associatedData), sealed)) };
    },
    inputs: [
      // The example in the XChaCha draft.
      [
        '808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f',
        '404142434445464748494a4b4c4d4e4f5051525354555657',
        '50515253c0c1c2c3c4c5c6c7',
        '4c616469657320616e642047656e746c656d656e206f662074686520636c617373206f66202739393a204966204920636f756c64206f6666657220796f75206f6e6c79206f6e652074697020666f7220746865206675747572652c2073756e73637265656e20776f756c642062652069742e',
      ],
      [key(1), key(2).slice(0, 48), '', ''],
    ],
  },
  'xaead-open': {
    call: (secret: string, nonce: string, associatedData: string, ciphertext: string) =>
      hex(xaeadDecrypt(unhex(secret), unhex(nonce), unhex(associatedData), unhex(ciphertext))),
    inputs: [
      ...['', '00'.repeat(15), '00'.repeat(16), '00'.repeat(40)].map((ciphertext) => [key(1), key(2).slice(0, 48), '', ciphertext]),
      ...[[key(1), key(2), '01'], [key(3), key(2), '01'], [key(1), key(3), '01'], [key(1), key(2), '02']].map(([secret, nonce, associatedData]) =>
        [secret, nonce.slice(0, 48), associatedData, hex(xaeadEncrypt(unhex(key(1)), unhex(key(2).slice(0, 48)), unhex('01'), unhex('aabb')))]),
    ],
  },
  'hex-to-bytes': {
    call: hexToBytes,
    inputs: [[''], ['00ff'], ['00FF'], ['aBcD'], ['0'], ['abc'], ['zz'], ['00 1'], ['00g0'], ['000g'], ['é0'], ['😀'], ['0é😀']],
  },
  'bytes-to-hex': { call: (text: string) => bytesToHex(unhex(text)), inputs: [[''], [allBytes]] },
  handshake: {
    call: runHandshake,
    inputs: [
      [session, wholeHandshake],
      [session, [['phone', 'write', 'aabbcc'], ['desktop', 'read'], ['desktop', 'write', allBytes], ['phone', 'read'], ['phone', 'read'], ['desktop', 'write', '']]],
      [{ ...session, desktopStarts: true }, [['desktop', 'write', ''], ['phone', 'read'], ['phone', 'write', ''], ['desktop', 'read']]],
      [{ ...session, phoneVersion: '2' }, desktopReads()],
      [{ ...session, desktop: key(51), phoneExpects: key(50) }, desktopReads()],
      [{ ...session, desktopExpects: key(2) }, desktopReads()],
      ...[['flip', '0'], ['flip', '31'], ['flip', '32'], ['flip', '-1'], ['cut', '0'], ['cut', '31'], ['cut', '32'], ['cut', '47'], ['cut', '48'], ['add', '00']]
        .flatMap(([change, value]) => [[session, desktopReads(['wire', change, value])], [session, phoneReads(['wire', change, value])]]),
      ...lowOrderKeys.flatMap((peer) => [
        [session, desktopReads(['wire', 'set', peer + '00'.repeat(16)])],
        [session, phoneReads(['wire', 'set', peer + '00'.repeat(16)])],
        [pairing, desktopReads(['wire', 'set', peer + '00'.repeat(64)])],
      ]),
      // The phone finds out as it writes. A session's phone has the key from its roster, a pairing one from the QR code.
      ...lowOrderKeys.slice(0, 3).flatMap((phoneExpectsPublic) => [session, pairing].map((setup) => [{ ...setup, phoneExpectsPublic }, [['phone', 'write', '']]])),
      [pairing, wholeHandshake],
      [pairing, [['phone', 'write', 'aabbcc'], ['desktop', 'read'], ['desktop', 'write', allBytes], ['phone', 'read'], ['desktop', 'read'], ['phone', 'write', '']]],
      [{ ...pairing, desktopToken: key(10) }, desktopReads()],
      [{ ...pairing, desktopVersion: '4' }, desktopReads()],
      [{ ...pairing, phoneExpects: key(51) }, desktopReads()],
      ...[['flip', '0'], ['flip', '32'], ['flip', '79'], ['flip', '80'], ['flip', '-1'], ['cut', '0'], ['cut', '31'], ['cut', '32'], ['cut', '47'], ['cut', '48'], ['cut', '79'], ['cut', '80'], ['cut', '95'], ['cut', '96'], ['add', '00']]
        .map(([change, value]) => [pairing, desktopReads(['wire', change, value])]),
      ...[['flip', '0'], ['flip', '-1'], ['cut', '20'], ['cut', '40']].map(([change, value]) => [pairing, phoneReads(['wire', change, value])]),
      // Out of turn.
      [session, [['desktop', 'write', '']]], [pairing, [['desktop', 'write', '']]],
      [session, [['phone', 'write', ''], ['phone', 'write', '']]], [pairing, [['phone', 'write', ''], ['phone', 'write', '']]],
      [session, [['wire', 'set', '01'.repeat(48)], ['phone', 'read']]],
      [session, [['phone', 'write', ''], ['desktop', 'read'], ['desktop', 'read']]],
    ],
  },
  secretstream: {
    /** `seal` adds a frame, `open` opens one by number, `rekey` moves the sender, `rekey-receiver` the other. */
    call: (chainingKey: string, initiatorSends: boolean, steps: [string, string | number, number?][]) => {
      const initiator = deriveSecretstreamPair(unhex(chainingKey), true);
      const responder = deriveSecretstreamPair(unhex(chainingKey), false);
      const [sender, receiver] = initiatorSends ? [initiator.send, responder.receive] : [responder.send, initiator.receive];
      const frames: string[] = [];
      return steps.map(([what, value, tag]) => {
        try {
          if (what === 'seal') {
            frames.push(hex(sender.seal(unhex(value as string), tag as FrameTag | undefined)));
            return frames[frames.length - 1];
          }
          if (what === 'rekey') return sender.rekey() ?? null;
          if (what === 'rekey-receiver') return receiver.rekey() ?? null;
          const opened = receiver.open(unhex(what === 'open' ? frames[value as number] : value as string));
          return { tag: opened.tag, plaintext: hex(opened.plaintext) };
        } catch (error) {
          return { error: (error as Error).message };
        }
      });
    },
    inputs: [true, false].map((initiatorSends) => [key(77), initiatorSends, [
      ['seal', '', 0], ['seal', 'aabb', 0], ['seal', allBytes, 1], ['seal', '01', 2], ['seal', '02', 9],
      ['open', 0], ['open', 0], ['open', 2], ['open', 1], ['open-hex', ''], ['open-hex', '00'], ['open-hex', '00'.repeat(16)], ['open-hex', '00'.repeat(17)],
      ['open', 2], ['open', 3], ['open', 4],
      ['rekey', 0], ['seal', '03', 0], ['open', 5], ['rekey-receiver', 0], ['open', 5],
    ]]),
  },
  'secretstream-long-run': {
    call: (count: number) => {
      const { send } = deriveSecretstreamPair(unhex(key(77)), true);
      let last = '';
      for (let index = 0; index < count; index += 1) last = hex(send.seal(unhex('00'), 0));
      return last;
    },
    inputs: [[1], [256], [257], [1000]],
  },
  'short-authentication-string': {
    call: (hash: string) => deriveShortAuthenticationString(unhex(hash)),
    inputs: Array.from({ length: 40 }, (_unused, index) => [key(index)]),
  },
  'session-slot-id': {
    call: (desktop: string, phone: string) => deriveSessionSlotId(unhex(desktop), unhex(phone)),
    inputs: [[key(1), key(2)], [key(2), key(1)]],
  },
  'pairing-slot-id': { call: (token: string) => derivePairingSlotId(unhex(token)), inputs: [[key(1)], [key(2)]] },
  'pairing-confirm': {
    call: (secret: string, changes: string[]) => {
      const cipher = (): CipherState => {
        const state = new CipherState();
        state.initializeKey(unhex(secret));
        return state;
      };
      const desktop = cipher();
      const frame = hex(sealPairingConfirm(cipher()));
      const changed = (change: string): string => {
        if (change === 'flip') return flip(frame, 3);
        // Another text under the right key.
        if (change.startsWith('says ')) return hex(cipher().encryptWithAd(unhex(''), new TextEncoder().encode(change.slice(5))));
        return change;
      };
      // A frame that does not open costs nothing, and the same good one opens only once.
      return { frame, opened: [...changes, frame, frame].map((change) => openPairingConfirm(desktop, unhex(changed(change)))) };
    },
    inputs: [
      [key(4), []], [key(4), ['', '00', 'flip', '00'.repeat(44)]],
      // These open, so each uses up the good frame's turn.
      ...['says kangentic-pairing-confirm-v2', 'says kangentic-pairing-confirm-v', 'says kangentic-pairing-confirm-v1 ', 'says '].map((change) => [key(4), [change]]),
    ],
  },
};

export default cryptoRecordings;
