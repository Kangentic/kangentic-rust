import { crc32 } from 'node:zlib';
import { FRAME_OVERFLOW_MESSAGE, FrameDecoder, FrameError, FrameKind, FrameTooLargeError, encodeFrame, isSequencedKind } from '../../../../../src/main/remote/protocol/frame-codec';
import { HostReplyTooLargeError } from '../../../../../src/main/remote/protocol/host-reply-too-large-error';
import { MessagePartError, MessagePartJoiner, packedMessageBytes, splitMessage } from '../../../../../src/main/remote/protocol/message-parts';
import {
  HELPER_METHOD_SINCE,
  hostCommandReplyOf,
  isHostCommandNotStarted,
  joinPortMessage,
  parseHelperMessage,
  parseLinkMessage,
  splitPortMessage,
  type PortBody,
} from '../../../../../src/main/remote/protocol/messages';
import { fromPtyHostError, toPtyHostError, type PtyHostError } from '../../../../../src/main/pty/host/protocol';
import type { FromPtyHostPortMessage } from '../../../../../src/shared/pty/pty-port-protocol';
import { applyJsonPatch, type JsonPatchOp } from '../../../../../src/main/remote/helper/json-patch';
import { fitHookRecord, publishedNames } from '../../../../../src/main/remote/helper/hook-watcher';
import { planHostCommand, readBracketedOutput } from '../../../../../src/main/remote/helper/host-command';
import { isReachableThroughLocalhost, parseListeningPorts, readListeningPorts } from '../../../../../src/main/remote/helper/listening-ports';
import { listInstalledVersions, programDirectoryOf, pruneOldVersions } from '../../../../../src/main/remote/helper/program-versions';
import {
  HostRequestUnansweredError,
  hostRequestWaitOf,
  isHostLinkDownError,
  isHostLinkStoppedError,
  isHostNoAnswerError,
  isHostReplyLostError,
  noteHostRequestWait,
  type HostRequestUnansweredReason,
} from '../../../../../src/main/remote/link/host-request-unanswered-error';
import { isRepeatSafeRequest } from '../../../../../src/main/remote/link/repeat-safe-request';
import { HOOK_SCRIPTS, PATCH_SCRIPTS, TAIL_SCRIPTS, runDiskScript } from './disk-script';
import { ENDPOINT_SCRIPTS, runEndpointScript } from './endpoint-script';
import { HELPER_SCRIPTS, runHelperScript } from './helper-script';
import { HUB_SCRIPTS, LINK_SCRIPTS, runLinkScript } from './link-script';
import { forwardArguments } from '../../../../../src/main/remote/link/port-forward';
import { posixShellCommand } from '../../../../../src/main/remote/link/ssh-run';
import { FORWARD_SCRIPTS, INSTALLS, RUN_SCRIPTS, STREAM_SCRIPTS, runForwards, runInstall, runSshRun, runSshStream } from './ssh-script';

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
const longBytes = long.reduce((total, step) => total + (step === 'abandon' ? 0 : step.hex.length / 2), 0);
const next = partSteps(2, { n: 2 }, 'second', 20);

const wire = (error: Record<string, unknown>): PtyHostError => error as unknown as PtyHostError;

const PORT_ROW = '00000000:00000000 00:00000000 00000000  1000        0 11111 1 0000000000000000 100 0 0 10 0';
const portTable = (...rows: string[]): string => ['  sl  local_address rem_address   st tx_queue', ...rows].join('\n');
const portRow = (local: string, state = '0A'): string => `   0: ${local} 00000000:0000 ${state} ${PORT_ROW}`;
const TCP = portTable(portRow('0100007F:1C84'), portRow('00000000:0016'), portRow('0100007F:1C85', '01'), portRow('0500000A:1F90'), portRow('0100007F:1C84'));
const TCP6 = portTable(portRow('00000000000000000000000001000000:1C86'), portRow('00000000000000000000000000000000:0016'), portRow('0000000000000000FFFF00000100007F:1C88'), portRow('B80D0120000000000000000001000000:1C89'));

const patched = (root: Record<string, unknown>, ops: JsonPatchOp[]): unknown => {
  try {
    return { changed: applyJsonPatch(root, ops), root };
  } catch (error) {
    return { error: (error as Error).message };
  }
};

function describeUnanswered(reason: HostRequestUnansweredReason, depth: number, facts: Record<string, 'yes' | 'no'>): unknown {
  const made = new HostRequestUnansweredError('m', reason, facts);
  noteHostRequestWait(made, { method: 'snapshot', waitedMs: 5, linkState: 'dropped', hostGap: 'no' });
  let error: Error = made;
  for (let wrapped = 0; wrapped < depth; wrapped += 1) error = new Error('outer', { cause: error });
  return {
    code: made.code, stopped: isHostLinkStoppedError(error), down: isHostLinkDownError(error),
    noAnswer: isHostNoAnswerError(error), replyLost: isHostReplyLostError(error), wait: hostRequestWaitOf(error),
  };
}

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
      [longBytes, [...long, ...next]],
      [longBytes - 1, [...long, ...next]],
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
  'unanswered-errors': {
    call: describeUnanswered,
    inputs: (['link_stopped', 'link_down', 'no_answer', 'reply_lost'] as const).flatMap((reason) => [[reason, 0, {}], [reason, 1, { hostGap: 'yes' }], [reason, 2, { hostTookRequest: 'yes' }]]),
  },
  'repeat-safe-request': {
    call: isRepeatSafeRequest,
    inputs: [
      ...Object.keys(HELPER_METHOD_SINCE), 'spawn', 'write', 'kill', 'resize', 'snapshot', 'rebind', 'drainWrites', 'getScrollback', 'getScrollbackForRenderer', 'getSerializedFrame',
      'getSeedFrame', 'getRawScrollback', 'getOutputPeek', 'getPromptDraft', 'unknown',
    ].filter((method) => method !== 'writeFiles').map((method) => [method, {}]).concat([
      ['writeFiles', { files: [] }], ['writeFiles', { files: [{ path: '/a' }, { path: '/b' }] }], ['writeFiles', { files: [{ path: '/a' }, { path: '/b', expect: null }] }],
      ['writeFiles', { files: [{ path: '/a', expect: 'x' }] }],
    ]),
  },
  'apply-json-patch': {
    call: patched,
    inputs: [
      [{ projects: { '/parent': { servers: ['a'] } } }, [
        { op: 'copyIfAbsent', from: ['projects', '/parent', 'servers'], at: ['projects', '/child', 'servers'], fallback: [] },
        { op: 'setDefault', at: ['projects', '/child', 'tools'], value: [] },
        { op: 'set', at: ['projects', '/child', 'trusted'], value: true },
        { op: 'addToArray', at: ['projects', '/child', 'servers'], value: 'k' },
        { op: 'set', at: ['open'], value: false },
      ]],
      [{ a: 1, b: null, c: [{ x: 1 }], d: { y: 1, z: 2 } }, [
        { op: 'set', at: ['a'], value: 1 }, { op: 'setDefault', at: ['b'], value: 2 }, { op: 'addToArray', at: ['c'], value: { x: 1 } }, { op: 'copyIfAbsent', from: ['a'], at: ['d'], fallback: 3 },
      ]],
      [{ d: { y: 1, z: 2 } }, [{ op: 'set', at: ['d'], value: { z: 2, y: 1 } }]],
      [{}, [{ op: 'copyIfAbsent', from: ['x', 'y', 'z'], at: ['a'], fallback: { n: 1 } }, { op: 'copyIfAbsent', from: ['a'], at: ['b'], fallback: 'no array' }]],
      [{ a: 1 }, [{ op: 'copyIfAbsent', from: ['a', 'y'], at: ['b'], fallback: 1 }]],
      [{ a: [] }, [{ op: 'set', at: ['a', 'b'], value: 1 }]],
      [{ a: {} }, [{ op: 'addToArray', at: ['a'], value: 1 }]],
      [{ a: null }, [{ op: 'addToArray', at: ['a'], value: 1 }]],
      [{}, [{ op: 'set', at: [], value: 1 }]],
      [{}, [{ op: 'set', at: ['a', '__proto__', 'b'], value: 1 }]],
      [{}, [{ op: 'setDefault', at: ['constructor'], value: 1 }]],
      [{}, [{ op: 'copyIfAbsent', from: ['prototype'], at: ['a'], fallback: 1 }]],
      [{}, [{ op: 'other', at: ['a'] } as never]],
      [{}, [{ op: 'set', at: ['toString'], value: 1 }]],
      [{}, []],
    ],
  },
  'published-names': {
    call: publishedNames,
    inputs: [[['20-b.rec', '10-a.rec', '.5.rec', 'x.req', '.rec', 'Z.rec', '\ufffd.rec', '\u{1f600}.rec', 'rec'], '.rec'], [[], '.req']],
  },
  'fit-hook-record': {
    call: fitHookRecord,
    inputs: [
      ['a\nb\nc\n{}', 100],
      ['a\nb\nc\n{}', 12],
      ['no lines at all, and longer than fits', 30],
      ['two\nlines, and longer than fits', 5],
      [`a\nb\nc\n{"tool":"${'x'.repeat(500)}","n":1,"list":["${'y'.repeat(250)}",{"z":null}]}`, 600],
      [`a\nb\nc\n{"tool":"${'x'.repeat(500)}","n":1,"list":["${'y'.repeat(250)}",{"z":null}]}`, 160],
      [`a\nb\nc\n{"tool":"${'x'.repeat(500)}","n":1,"list":["${'y'.repeat(250)}",{"z":null}]}`, 60],
      // The two longest steps, each of which is enough.
      [`a\nb\nc\n{"tool":"${'x'.repeat(21_000)}"}`, 20_500],
      [`a\nb\nc\n{"tool":"${'x'.repeat(3_000)}"}`, 2_500],
      [`a\nb\nc\nnot json ${'x'.repeat(500)}`, 60],
      [`a\nb\nc\n"${'caf\u00e9 '.repeat(90)}"`, 300],
    ],
  },
  'reachable-through-localhost': {
    call: isReachableThroughLocalhost,
    inputs: ['0100007F', '0200007f', '00000000', '0500000A', '00000000000000000000000001000000', '0'.repeat(32), '0000000000000000FFFF00000100007F', '0000000000000000ffff000000000000', '0000000000000000FFFF00000500000A', 'B80D0120000000000000000001000000', 'not hex', ''].map((address) => [address]),
  },
  'parse-listening-ports': {
    call: parseListeningPorts,
    inputs: [[TCP], [TCP6], [''], [portTable('   0: garbage', portRow('0100007F:ZZZZ'), portRow('0100007F:0000'), portRow('0100007F:1FFFF'), portRow('0100007F:16ZZ'), portRow('0100007F'), portRow('0100007F:17:18'), '', '')]],
  },
  'read-listening-ports': {
    call: async (folder: string) => readListeningPorts(folder).catch((error: Error) => ({ failed: error.message })),
    platform: 'linux',
    files: (folder: string) => ({
      '/both/net/tcp': TCP, '/both/net/tcp6': TCP6, '/four/net/tcp': TCP, '/six/net/tcp6': TCP6, '/odd/net/tcp': TCP, '/odd/net/tcp6/x': folder,
    }),
    inputs: [['/both'], ['/four'], ['/six'], ['/odd']],
  },
  'program-directory-of': {
    call: programDirectoryOf,
    platform: 'linux',
    inputs: [['/home/dev/.kangentic/host/0.53.0/app/host.js'], ['/home/dev/checkout/dist/app/host.js'], ['/host/1/app/../app/host.js'], ['/host/app/host.js'], ['/host.js']],
  },
  'installed-versions': {
    call: async (root: string, keep: string[], olderThanDays: number, nowMs: number) => ({
      listed: await listInstalledVersions(root), removed: await pruneOldVersions({ root, keep: new Set(keep), olderThanDays, nowMs }),
    }),
    platform: 'linux',
    files: Object.fromEntries(['0.53.0', '0.51.0', '0.52.0_rc-1', 'run', '1.0.partial', '1.0.upload', '-x', '.hidden', 'a b', 'running'].map((name) => [`/host/${name}/.complete`, ''])
      .concat([['/host/0.50.0/app/host.js', ''], ['/host/0.49.0', 'a stray file']])),
    // The files in memory all say 2026-01-01.
    inputs: [['/host', ['0.51.0'], 30, Date.UTC(2026, 1, 1)], ['/host', [], 31, Date.UTC(2026, 1, 1) - 1], ['/host', [], 31, Date.UTC(2026, 1, 1)], ['/absent', [], 1, Date.UTC(2027, 1, 1)]],
  },
  'plan-host-command': {
    call: planHostCommand,
    platform: 'linux',
    inputs: ['/bin/bash', '/usr/bin/zsh', '/usr/bin/KSH', '/bin/sh', '/usr/bin/dash', '/bin/ash', '/usr/bin/fish', '/usr/bin/nu', '/bin/tcsh', '/opt/odd/shell', 'bash', '/bin/bash/', ''].map((shell) => [shell, { file: 'tool', args: ['$(touch /tmp/x)', '; true', '"quoted"'] }]),
  },
  'read-bracketed-output': {
    call: readBracketedOutput,
    inputs: [
      ['Welcome\nnvm is ready\n__KANGENTIC_BEGIN__\n{"ok":true}\n\n__KANGENTIC_END__ 0\n'],
      ['__KANGENTIC_BEGIN__\nabc\n__KANGENTIC_END__ 3\n'],
      ['__KANGENTIC_BEGIN__\n\n__KANGENTIC_END__ 0\n'],
      ['__KANGENTIC_BEGIN__\n__KANGENTIC_END__ 4\n'],
      ['__KANGENTIC_BEGIN__\npartial'],
      ['bash: cannot start\n'],
      ['__KANGENTIC_BEGIN__\nabc\n__KANGENTIC_END__ 0\nlogout\nbye\n'],
      ['__KANGENTIC_BEGIN__\na\n__KANGENTIC_END__ 1\nb\n__KANGENTIC_END__ -15 \r\n'],
      ['__KANGENTIC_BEGIN__\na\n__KANGENTIC_END__ x1\n'],
      ['__KANGENTIC_BEGIN__\na\n__KANGENTIC_END__ '],
      ['\n__KANGENTIC_END__ 1\n__KANGENTIC_BEGIN__\ntext'],
    ],
  },
  'tail-script': { call: runDiskScript, platform: 'linux', files: {}, inputs: TAIL_SCRIPTS },
  'hook-script': { call: runDiskScript, platform: 'linux', files: {}, inputs: HOOK_SCRIPTS },
  'patch-script': { call: runDiskScript, platform: 'linux', files: {}, inputs: PATCH_SCRIPTS },
  'helper-script': { call: runHelperScript, platform: 'linux', files: {}, inputs: HELPER_SCRIPTS },
  'endpoint-script': { call: runEndpointScript, inputs: ENDPOINT_SCRIPTS },
  'posix-shell-command': { call: posixShellCommand, inputs: [['uname -s; echo "$HOME"'], [''], ["it's"], ['a\\b'], ['a\nb'], ['a\rb']] },
  'forward-arguments': { call: forwardArguments, inputs: [[['-o', 'BatchMode=yes', '-i', '/keys/host', 'dev@build-box'], 7300], [['lab'], 1]] },
  'ssh-run-script': { call: runSshRun, inputs: RUN_SCRIPTS },
  // On Linux, where the original ends a program with a signal and not with another program.
  'ssh-stream-script': { call: runSshStream, inputs: STREAM_SCRIPTS, platform: 'linux' },
  'install-host': { call: runInstall, inputs: INSTALLS },
  'forward-script': { call: runForwards, inputs: FORWARD_SCRIPTS },
  'link-script': { call: runLinkScript, inputs: LINK_SCRIPTS },
  'hub-script': { call: runLinkScript, inputs: HUB_SCRIPTS },
};
