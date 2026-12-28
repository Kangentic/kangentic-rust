// The relay and the phones at its other end, for the service's scripts. `src/tests/relay.rs` has the same for the port.
//
// Every key is a made-up one. What two ends agree on is random all the same, so the log holds what a phone reads.
import { x25519 } from '@noble/curves/ed25519.js';
import {
  bytesToHex, createKKHandshake, createPairingInitiatorHandshake, decodeMessage, deriveSecretstreamPair, deriveShortAuthenticationString, encodeMessage,
  FrameTag, openPushClear, openPushEnvelope, sealPairingConfirm, SessionFrameKind, unwrapSessionFrame, wrapSessionFrame,
  type CipherState, type HandshakeState, type SecretstreamDirectionPair, type Transport, type TransportState, type X25519KeyPair,
} from '../../../../../../packages/protocol/src/index';
import type { WakeMessage, WakeResult } from '../../../../../../src/main/mobile-bridge/push/wake-channel';
import { note } from './app';

const keysOf = (byte: number): X25519KeyPair => {
  const secretKey = new Uint8Array(32).fill(byte);
  return { secretKey, publicKey: x25519.getPublicKey(secretKey) };
};
export const DESKTOP = keysOf(0x11);
/** The third one is the phone that a script pairs. */
const PHONES: Record<string, X25519KeyPair> = { 'phone-1': keysOf(0x21), 'phone-2': keysOf(0x22), paired: keysOf(0x23) };
export const keyOfPhone = (name: string): Uint8Array => PHONES[name].publicKey;
export const PAIRED_ID = bytesToHex(PHONES.paired.publicKey);
/** What a phone chose for its notifications. */
const PUSH_KEY = new Uint8Array(32).fill(0x55);
export const PUSH_KEY_HEX = bytesToHex(PUSH_KEY);

const NOT_CONNECTED = 'RelayClient.send() called while not connected';
type Dialing = 'opens' | 'fails' | 'waits';

export class End {
  state: TransportState = 'idle';
  buffered = 0;
  private handshake = new Uint8Array(0);
  private streams: SecretstreamDirectionPair | null = null;
  private pairing: HandshakeState | null = null;
  private confirms: CipherState | null = null;
  private dialed: ((how: Dialing) => void) | null = null;
  private readonly frames = new Set<(frame: Uint8Array) => void>();
  private readonly states = new Set<(state: TransportState) => void>();

  constructor(readonly name: string) {}

  set(next: TransportState): void {
    if (this.state === next) return;
    this.state = next;
    for (const listener of [...this.states]) listener(next);
  }

  arrives(frame: Uint8Array): void {
    for (const listener of [...this.frames]) listener(frame);
  }

  /** The dial that waits ends. */
  ends(how: Dialing): void {
    this.dialed?.(how);
  }

  /** The phone answers the desktop's last handshake. */
  answers(): void {
    const handshake = createKKHandshake({ initiator: false, localStatic: PHONES[this.name], remoteStatic: DESKTOP.publicKey });
    handshake.readMessage(this.handshake);
    const { message } = handshake.writeMessage(new Uint8Array(0));
    this.streams = deriveSecretstreamPair(handshake.getChainingKey(), false);
    this.arrives(wrapSessionFrame(SessionFrameKind.Handshake, message));
  }

  says(plaintext: Uint8Array, tag?: FrameTag): void {
    if (!this.streams) throw new Error('the phone has no keys yet');
    this.arrives(wrapSessionFrame(SessionFrameKind.Application, this.streams.send.seal(plaintext, tag)));
  }

  /** The phone read the QR code. */
  scans(pairingToken: Uint8Array, name: string): void {
    this.pairing = createPairingInitiatorHandshake({ localStatic: PHONES.paired, remoteStatic: relay.desktopKey, pairingToken });
    this.arrives(this.pairing.writeMessage(new TextEncoder().encode(name)).message);
  }

  confirmsPairing(): void {
    this.arrives(sealPairingConfirm(this.confirms!));
  }

  /** What the phone shows for the user to compare. */
  digits(): string {
    return deriveShortAuthenticationString(this.pairing!.getHandshakeHash()).digits;
  }

  private read(payload: Uint8Array): unknown {
    if (!this.streams) return 'nobody there';
    const { tag, plaintext } = this.streams.receive.open(payload);
    return tag === FrameTag.Final ? 'goodbye' : plaintext.byteLength > 100_000 ? 'something large' : decodeMessage(plaintext);
  }

  transport(): Transport {
    const state = (): TransportState => this.state;
    const buffered = (): number => this.buffered;
    return {
      get state() { return state(); },
      get bufferedAmount() { return buffered(); },
      currentDialId: null,
      relayPingAgeMs: null,
      connect: () => {
        this.set('connecting');
        const end = (how: Dialing): void => {
          if (how === 'fails') throw new Error(NOT_CONNECTED);
          this.set('connected');
        };
        if (relay.dials === 'waits') {
          return new Promise<void>((resolve, reject) => {
            this.dialed = (how) => {
              try {
                end(how);
                resolve();
              } catch (error) {
                reject(error as Error);
              }
            };
          });
        }
        try {
          end(relay.dials);
          return Promise.resolve();
        } catch (error) {
          return Promise.reject(error as Error);
        }
      },
      send: (frame: Uint8Array) => {
        if (this.state !== 'connected') throw new Error(NOT_CONNECTED);
        if (this.pairing) {
          this.confirms = this.pairing.readMessage(frame).split![0];
          note({ to: this.name, sent: 'the answer to a pairing' });
          return;
        }
        const { kind, payload } = unwrapSessionFrame(frame);
        if (kind === SessionFrameKind.Handshake) {
          this.handshake = Uint8Array.from(payload);
          note({ to: this.name, sent: 'a handshake' });
        } else note({ to: this.name, sent: this.read(payload) });
      },
      close: () => { note({ closes: this.name }); this.set('closed'); },
      onFrame: (listener: (frame: Uint8Array) => void) => { this.frames.add(listener); return () => { this.frames.delete(listener); }; },
      onStateChange: (listener: (state: TransportState) => void) => { this.states.add(listener); return () => { this.states.delete(listener); }; },
      redialNow: (options: { reason: string }) => { note({ redials: this.name, because: options.reason }); this.set('reconnecting'); },
    } as unknown as Transport;
  }
}

export const relay = {
  dials: 'opens' as Dialing,
  /** The last connection to each, and `earlier <name>` for the one before. */
  ends: new Map<string, End>(),
  desktopKey: DESKTOP.publicKey,
};

export function dial({ relayUrl, slotId, logLabel }: { relayUrl: string; slotId: string; logLabel: string }): Transport {
  const name = logLabel === PAIRED_ID.slice(0, 8) ? 'paired' : logLabel;
  // Only a pairing's slot is another one each time.
  note({ makes: name, over: relayUrl, slot: name === 'pairing' ? slotId.length : slotId });
  const end = new End(name);
  const earlier = relay.ends.get(name);
  if (earlier) relay.ends.set(`earlier ${name}`, earlier);
  relay.ends.set(name, end);
  return end.transport();
}

export const says = (end: End, text: string): void => end.says(new TextEncoder().encode(text));
export const saysGoodbye = (end: End): void => end.says(new Uint8Array(0), FrameTag.Final);
export const saysMessage = (end: End, message: Parameters<typeof encodeMessage>[0]): void => end.says(encodeMessage(message));

/** Expo's server, which hands the message to the phone it is for. */
export async function wake(message: WakeMessage): Promise<WakeResult> {
  const name = message.token.slice('ExponentPushToken['.length, -1);
  const open = message.dataKey === 'clear' ? openPushClear : openPushEnvelope;
  note({ wakes: name, title: message.title ?? null, with: message.dataKey, holds: open(PUSH_KEY, keyOfPhone(name), message.blob) });
  return { delivered: true };
}
