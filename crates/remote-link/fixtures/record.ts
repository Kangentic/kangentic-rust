import { crc32 } from 'node:zlib';
import { FRAME_OVERFLOW_MESSAGE, FrameDecoder, FrameError, FrameKind, FrameTooLargeError, encodeFrame, isSequencedKind } from '../../../src/main/remote/protocol/frame-codec';
import { HostReplyTooLargeError } from '../../../src/main/remote/protocol/host-reply-too-large-error';
import { MessagePartError, MessagePartJoiner, packedMessageBytes, splitMessage } from '../../../src/main/remote/protocol/message-parts';
import {
  HELPER_METHOD_SINCE,
  hostCommandReplyOf,
  isHostCommandNotStarted,
  joinPortMessage,
  parseHelperMessage,
  parseLinkMessage,
  splitPortMessage,
  type PortBody,
} from '../../../src/main/remote/protocol/messages';
import { fromPtyHostError, toPtyHostError, type PtyHostError } from '../../../src/main/pty/host/protocol';
import type { FromPtyHostPortMessage } from '../../../src/shared/pty/pty-port-protocol';
import { ENDPOINT_SCRIPTS, runEndpointScript } from './endpoint-script';

const bytes = (hex: string): Buffer => Buffer.from(hex, 'hex');
const hexOf = (text: string): string => Buffer.from(text, 'utf8').toString('hex');

function encode(kind: number, offset: number, json: unknown, rawHex: string | null): string {
  return encodeFrame({ kind, offset, json, raw: rawHex === null ? undefined : bytes(rawHex) }).toString('hex');
}

/** What decoding each chunk gives. The original's words for a body that does not parse are its parser's. */
function decode(expectedOffset: number, chunks: string[]): unknown {
  const decoder = new FrameDecoder({ expectedOffset });
  const pushed = chunks.map((chunk) => {
    try {
      return decoder.push(bytes(chunk)).map((frame) => ({ ...frame, raw: frame.raw.toString('hex') }));
    } catch (error) {
      if (!(error instanceof FrameError)) throw error;
      return { code: error.code, message: error.code === 'bad-json' ? null : error.message };
    }
  });
  return { pushed, nextOffset: decoder.nextOffset, bufferedBytes: decoder.bufferedBytes };
}

const frame = (kind: number, offset: number, json?: unknown, raw?: string): Buffer => encodeFrame({ kind, offset, json, raw: raw === undefined ? undefined : Buffer.from(raw) });
const joined = (...parts: Uint8Array[]): string => Buffer.concat(parts).toString('hex');
const changed = (source: Buffer, at: number, mask: number): Buffer => {
  const copy = Buffer.from(source);
  copy[at] ^= mask;
  return copy;
};
const first = frame(FrameKind.message, 0, { n: 1 }, 'one');
const second = frame(FrameKind.message, first.length, { text: 'caf\u00e9 \u{1f600}' }, 'two');
const third = frame(FrameKind.message, first.length + second.length, undefined, 'three');
const stream = Buffer.concat([first, second, third]);

function catchOverflow(jsonTextLength: number, rawLength: number): unknown {
  try {
    encodeFrame({ kind: FrameKind.message, offset: 0, json: 'x'.repeat(jsonTextLength), raw: Buffer.alloc(rawLength) });
    return null;
  } catch (error) {
    if (!(error instanceof FrameTooLargeError)) throw error;
    return { message: error.message, jsonBytes: error.jsonBytes, rawBytes: error.rawBytes, packed: packedMessageBytes(error.jsonBytes, error.rawBytes) };
  }
}

type PartStep = 'abandon' | { splitId: number; index: number; last: boolean; hex: string };

function join(maxBytes: number | null, steps: PartStep[]): unknown {
  const joiner = maxBytes === null ? new MessagePartJoiner() : new MessagePartJoiner(maxBytes);
  return steps.map((step) => {
    if (step === 'abandon') return joiner.abandon() ?? null;
    try {
      const message = joiner.push(step, bytes(step.hex));
      return message && { json: message.json, raw: message.raw.toString('hex') };
    } catch (error) {
      if (!(error instanceof MessagePartError)) throw error;
      return { error: error.message };
    }
  });
}

const partSteps = (splitId: number, json: unknown, raw: string, partBytes: number): PartStep[] => (
  splitMessage(splitId, json, Buffer.from(raw), partBytes).map((part) => ({ splitId, index: part.json.index, last: part.json.last, hex: part.raw.toString('hex') }))
);
const long = partSteps(1, { n: 1, text: 'caf\u00e9 \u{1f600}' }, 'first '.repeat(10), 20);
const next = partSteps(2, { n: 2 }, 'second', 20);

const wire = (error: Record<string, unknown>): PtyHostError => error as unknown as PtyHostError;

export default {
  'encode-frame': {
    call: encode,
    inputs: [
      [FrameKind.message, 0x0102030405, { a: 1 }, hexOf('xyz')],
      [FrameKind.hello, 0, { protocol: { min: 1, max: 1 }, role: 'link', identity: { name: 'caf\u00e9 \u{1f600}', 'a"b': 1.5 } }, null],
      [FrameKind.heartbeat, 0, undefined, null],
      [FrameKind.message, 7, null, ''],
      [FrameKind.ack, 5 * 0x1_0000_0000 + 17, undefined, null],
      [FrameKind.message, Number.MAX_SAFE_INTEGER, { text: '\u0000\u001f\u007f\n\t"\\/\u2028' }, '00ff0a0d'],
    ],
  },
  'encode-frame-overflow': {
    call: catchOverflow,
    inputs: [[256 * 1024 - 2, 1024 * 1024], [256 * 1024 - 1, 10], [300_000, 2_000_000], [5, 1024 * 1024 + 1]],
  },
  'frame-overflow-size': {
    call: (message: string) => {
      const size = FRAME_OVERFLOW_MESSAGE.exec(message)?.[1];
      return size === undefined ? null : Number(size);
    },
    inputs: [
      ['a 300002 byte JSON body is over the 262144 byte limit'],
      ['a 1048577 byte raw body is over the 1048576 byte limit'],
      ['a  byte raw body is over the 1048576 byte limit'],
      ['a 5 byte text body is over the 1048576 byte limit'],
      ['a 5 byte raw body is over the  byte limit'],
      ['a 5 byte raw body is over the 10 byte limit.'],
      ['Error: a 5 byte raw body is over the 10 byte limit'],
      ['frame kind 256 does not fit one byte'],
      [''],
    ],
  },
  'is-sequenced-kind': { call: isSequencedKind, inputs: [[0], [1], [5], [0x7e], [0x7f], [0x80], [0x81], [0xfe], [0xff]] },
  'decode-frames': {
    call: decode,
    inputs: [
      [0, [stream.toString('hex')]],
      [0, [...stream].map((byte) => Buffer.of(byte).toString('hex'))],
      [0, ['', joined(first, second.subarray(0, 5)), joined(second.subarray(5), third.subarray(0, 40)), joined(third.subarray(40))]],
      [0, [joined(frame(FrameKind.hello, 99, { protocol: 1 }), frame(FrameKind.message, 0, undefined, 'a'))]],
      [4096, [joined(frame(FrameKind.message, 4096, undefined, 'x'))]],
      [0, [joined(frame(FrameKind.message, 4096, undefined, 'x')), joined(first)]],
      [0, [joined(frame(FrameKind.reset, 5000, { cause: 'retention' }), frame(FrameKind.message, 5000, undefined, 'later')), joined(first)]],
      [0, [joined(frame(0x7e, 0, { whatever: 1 }), frame(0xfe, 0, { future: true }), frame(FrameKind.message, frame(0xfe, 0, { future: true }).length, undefined, 'ok'))]],
      [0, [joined(changed(first, 0, 0xff)), joined(first)]],
      [0, [joined(changed(first, 13, 0x01).subarray(0, 32))]],
      [0, [joined(changed(first, 34, 0x20))]],
      [0, [joined(first, first)]],
      [0, [joined(first), joined(first)]],
      // Lost bytes in the middle, and a login banner before the first frame.
      [0, [joined(stream.subarray(0, 50), stream.subarray(57))]],
      [0, [hexOf('Welcome to Ubuntu 24.04 LTS\r\n\r\n'), joined(first)]],
      // Text that is no JSON, half an emoji, and an announced length over the cap, each with good checksums.
      ...['{"a":', '7b7d', '"\\ud83d"', '"\\ud83d\\ude00"', '{"a":1,"a":2,"b":{"z":1,"y":[1.0,1e2,-0]}}'].map((text): [number, string[]] => {
        const body = frame(FrameKind.message, 0, undefined, text);
        body.writeUInt32BE(Buffer.byteLength(text), 8);
        body.writeUInt32BE(0, 12);
        body.writeUInt32BE(crc32(body.subarray(0, 28)), 28);
        return [0, [joined(body)]];
      }),
      [0, [(() => {
        const header = Buffer.from(frame(FrameKind.message, 0));
        header.writeUInt32BE(1024 * 1024 + 1, 12);
        header.writeUInt32BE(crc32(header.subarray(0, 28)), 28);
        return header.toString('hex');
      })()]],
    ],
  },
  'split-message': {
    call: (splitId: number, json: unknown, rawHex: string, partBytes: number) => (
      splitMessage(splitId, json, bytes(rawHex), partBytes).map((part) => ({ json: part.json, raw: part.raw.toString('hex') }))
    ),
    inputs: [
      [1, { t: 'reply', id: 3, ok: true }, hexOf('hello'), 512 * 1024],
      [2, { text: 'caf\u00e9 \u{1f600}' }, hexOf('\u{1f600}'.repeat(9)), 7],
      [3, null, '', 8],
      [4, null, '', 4],
    ],
  },
  'join-parts': {
    call: join,
    inputs: [
      [null, [...long, ...next]],
      [null, [long[0], long[1], ...next]],
      [null, [long[0], { ...long[1], splitId: 99 }, long[2], ...next]],
      [null, [long[0], long[2], long[3], long[4], ...next]],
      [50, [...long, ...next]],
      [null, [long[0], 'abandon', long[1], long[2], ...next]],
      [null, ['abandon', ...next]],
      [null, [long[2], long[3], ...next]],
      [null, [{ splitId: 1, index: 0, last: true, hex: '000001' }]],
      [null, [{ splitId: 1, index: 0, last: true, hex: '000001f400000000' }]],
      [null, [{ splitId: 1, index: 0, last: true, hex: `0000000b${hexOf('{"a": SECRET')}` }, ...next]],
      [null, [{ splitId: 1, index: 0, last: true, hex: `00000004${hexOf('null')}` }]],
    ],
  },
  'host-reply-too-large': {
    call: (method: string, byteCount: number) => {
      const error = new HostReplyTooLargeError(method, byteCount);
      return { name: error.name, code: error.code, message: error.message };
    },
    inputs: [['getRawScrollback', 7_000_000]],
  },
  'parse-link-message': {
    call: parseLinkMessage,
    inputs: [
      [{ t: 'command', command: { type: 'write', ptyId: 3, data: 'ls\r', later: { kept: true } } }],
      [{ t: 'command', command: { ptyId: 3 } }],
      [{ t: 'command', command: null }],
      [{ t: 'command' }],
      [{ t: 'request', id: 4, method: 'snapshot', params: {} }],
      [{ t: 'request', id: 5, method: 'aMethodFromANewerLink', params: { sessionId: 'a', b: [1] } }],
      [{ t: 'request', id: '4', method: 'snapshot', params: {} }],
      [{ t: 'request', id: 4, params: {} }],
      [{ t: 'port', message: { type: 'write', sessionId: 'a' } }],
      [{ t: 'port', message: { sessionId: 'a' } }],
      [{ t: 'port', message: 'write' }],
      [{ t: 'other' }],
      [{}],
      [null],
      ['command'],
    ],
  },
  'parse-helper-message': {
    call: parseHelperMessage,
    inputs: [
      [{ t: 'event', event: { type: 'exit', ptyId: 1, sessionId: 'a', exitCode: 0, signal: null } }],
      [{ t: 'event', event: { ptyId: 1 } }],
      [{ t: 'reply', id: 1, ok: true, result: { z: 1, a: [null] } }],
      [{ t: 'reply', id: 1, ok: true, result: null }],
      [{ t: 'reply', id: 1, ok: true }],
      [{ t: 'reply', id: 1, ok: true, rawResult: true }],
      [{ t: 'reply', id: 1, ok: false, error: { message: 'no such file', name: 'Error', code: 'ENOENT', errno: -2 } }],
      [{ t: 'reply', id: 1, ok: false, error: { message: 'gone', name: 'Error', hostGap: 'yes', hostTookRequest: 'no' } }],
      [{ t: 'reply', id: 1, ok: false, error: { name: 'Error' } }],
      [{ t: 'reply', id: 1, ok: false }],
      [{ t: 'reply', id: 1 }],
      [{ t: 'reply', id: 'one', ok: true }],
      [{ t: 'port', message: { type: 'data', sessionId: 'a' } }],
      [{ t: 'port', message: { sessionId: 'a' } }],
      [{ t: 'part', splitId: 4, index: 2, last: false }],
      [{ t: 'part', splitId: 4, index: -1, last: false }],
      [{ t: 'part', splitId: -1, index: 2, last: false }],
      [{ t: 'part', splitId: 4, index: '2', last: false }],
      [{ t: 'part', splitId: 4, index: 1.5, last: false }],
      [{ t: 'part', splitId: null, index: 2, last: false }],
      [{ t: 'part', index: 2, last: false }],
      [{ t: 'part', splitId: 4, index: 2 }],
      [{ t: 'part', splitId: 4, index: 2, last: 'true' }],
      [{ t: 'part', splitId: 2 ** 53, index: 2, last: true }],
      [[]],
      [null],
    ],
  },
  'split-port-message': {
    call: (message: FromPtyHostPortMessage) => {
      const { body, raw } = splitPortMessage(message);
      return { body, raw: raw === undefined ? null : raw.toString('hex') };
    },
    inputs: [
      [{ type: 'data', sessionId: 'a', data: 'caf\u00e9 \u{1f600}\u001b[0m' }],
      [{ type: 'data', data: 'x\ud83d', sessionId: 'a' }],
      [{ type: 'scrollback', requestId: 4, data: '' }],
      [{ type: 'ack', sessionId: 'a', bytes: 12 }],
      [{ type: 'scrollbackFailed', requestId: 4, message: 'gone' }],
    ],
  },
  'join-port-message': {
    call: (body: PortBody, rawHex: string) => joinPortMessage<FromPtyHostPortMessage>(body, bytes(rawHex)),
    inputs: [
      [{ type: 'data', sessionId: 'a' }, hexOf('caf\u00e9 \u{1f600}')],
      [{ type: 'write', sessionId: 'a' }, 'e29482ff'],
      [{ type: 'scrollback', requestId: 4 }, ''],
      [{ type: 'data', data: 'old', sessionId: 'a' }, hexOf('new')],
      [{ type: 'ack', sessionId: 'a', bytes: 12 }, hexOf('left out')],
      [{ sessionId: 'a' }, hexOf('left out')],
    ],
  },
  'host-command-reply-of': {
    call: hostCommandReplyOf,
    inputs: [
      ['{"id":2,"result":{"b":1,"a":2}}', 2],
      ['{"id":2,"error":{"message":"no"}}', 2],
      ['{"id":2,"result":null}', 2],
      ['{"id":3,"result":{}}', 2],
      ['{"id":"2","result":{}}', 2],
      ['{"id":2,"method":"ask","result":{}}', 2],
      ['{"id":2}', 2],
      ['{"result":{}}', 2],
      ['[2]', 2],
      ['null', 2],
      ['a warning', 2],
      ['', 2],
    ],
  },
  'is-host-command-not-started': {
    call: isHostCommandNotStarted,
    inputs: [['spawn codex ENOENT'], ['ENOENT'], ['ENOENTRY'], ['xENOENT'], ['_ENOENT'], ['\u00e9ENOENT\u00e9'], ['(ENOENT)'], ['enoent'], ['the folder is not there'], ['']],
  },
  'helper-method-since': { call: () => HELPER_METHOD_SINCE, inputs: [[]] },
  // An error from the wire and back on it. The stack is a JavaScript one, so it is left out.
  'pty-host-error': {
    call: (error: Record<string, unknown>) => {
      const { stack: _stack, ...rest } = toPtyHostError(fromPtyHostError(wire(error)));
      return rest;
    },
    inputs: [
      [{ message: 'plain' }],
      [{ message: '', name: 'RangeError', code: 'ENOTDIR', errno: -20 }],
      [{ message: 'm', name: 'Not A Name' }],
      [{ message: 'm', name: '$Ab_9' }],
      [{ message: 'm', name: '9ab' }],
      [{ message: 'm', name: '' }],
      [{ message: 'm', name: 'caf\u00e9' }],
      [{ message: 'm', name: 'a'.repeat(64) }],
      [{ message: 'm', name: 'a'.repeat(65) }],
      [{ message: 'm', name: 'Error\n' }],
      [{ message: 'm', hostGap: 'yes', hostTookRequest: 'no' }],
      [{ message: 'm', hostGap: 'maybe', hostTookRequest: true }],
    ],
  },
  'endpoint-script': { call: runEndpointScript, inputs: ENDPOINT_SCRIPTS },
};
