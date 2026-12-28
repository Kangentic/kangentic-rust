import cryptoRecordings from './record-crypto';
import messageRecordings from './record-messages';
import payloadRecordings from './record-payloads';
import { BOARD_TOOL_READ_NAMES, BOARD_TOOL_WRITE_NAMES } from '../../../packages/protocol/src/capabilities/board-tools';
import {
  capabilitiesForLevel,
  levelForCapabilities,
  MOBILE_CONTROL_VERBS,
  MOBILE_VIEW_VERBS,
  sameVerbSet,
} from '../../../packages/protocol/src/capabilities/levels';
import { CAPABILITY_VERBS, capabilitySetFromArray } from '../../../packages/protocol/src/capabilities/verbs';
import { isSecureRelayAddress, MAX_RELAY_ADDRESS_LENGTH } from '../../../packages/protocol/src/pairing/relay-address';
import { formatKeyFingerprint } from '../../../packages/protocol/src/roster/fingerprint';
import { encodeProtocolVersion, PROTOCOL_VERSION } from '../../../packages/protocol/src/version';
import { base64UrlDecode, base64UrlEncode } from '../../../packages/protocol/src/wire/base64url';
import { SessionFrameKind, unwrapSessionFrame, wrapSessionFrame } from '../../../packages/protocol/src/wire/session-frame';

/** A recording holds JSON, so bytes go in as a list. */
const bytes = (values: number[]): Uint8Array => Uint8Array.from(values);
const everyByte = Array.from({ length: 256 }, (_unused, index) => index);

const allVerbs = [...CAPABILITY_VERBS];
const viewVerbs = [...MOBILE_VIEW_VERBS];

export default {
  ...cryptoRecordings,
  ...messageRecordings,
  ...payloadRecordings,
  constants: {
    call: () => ({
      protocolVersion: PROTOCOL_VERSION,
      maxRelayAddressLength: MAX_RELAY_ADDRESS_LENGTH,
      capabilityVerbs: CAPABILITY_VERBS,
      viewVerbs: MOBILE_VIEW_VERBS,
      controlVerbs: MOBILE_CONTROL_VERBS,
      boardToolReadNames: BOARD_TOOL_READ_NAMES,
      boardToolWriteNames: BOARD_TOOL_WRITE_NAMES,
    }),
    inputs: [[]],
  },
  'encode-protocol-version': {
    call: encodeProtocolVersion,
    inputs: [['3'], ['2'], [''], ['é😀']],
  },
  'base64-url-encode': {
    call: (values: number[]) => base64UrlEncode(bytes(values)),
    inputs: [[[]], [[0]], [[255]], [[0, 1]], [[255, 254]], [[251, 255, 191]], [[1, 2, 3, 4]], [everyByte]],
  },
  'base64-url-decode': {
    call: base64UrlDecode,
    inputs: [
      [''], ['AA'], ['_w'], ['AAE'], ['-_-_'], ['AQIDBA'],
      // Bits left over after the last whole byte.
      ['AB'], ['_x'], ['AAF'], ['__9'],
      // One character over, which is checked before the alphabet.
      ['A'], ['AAAAA'], ['=AAAA'], ['é'], ['AAA😀'],
      ['AA=='], ['AA+/'], ['A A'], ['AA\n'], ['éA'], ['A😀'], ['😀'], ['ab"d'], ['\u0000A'],
    ],
  },
  // The two built-ins the original reads and writes messages with, on the inputs where Rust would differ.
  'json-text': {
    call: (text: string) => JSON.stringify(JSON.parse(text)),
    inputs: [
      '{"b":1,"a":[true,false,null,""]}', ' {\n "a" : 1 } ',
      '[0,-0,1.0,-1.0,1.5,100,1e2,1e20,1e21,1.5e21,123456789012345680000,1234567890123456789012]',
      '[0.1,0.000001,0.0000001,0.00000123,-0.0000001,1.7976931348623157e308,5e-324,0.1000000000000000055]',
      '[9007199254740991,9007199254740993,18446744073709551615,-9223372036854775808,12345678901234567890]',
      '["\\u0000\\u001f\\b\\f\\n\\r\\t\\"\\\\\\/\\u007f\\u2028é😀"]',
      '["\\ud83d\\ude00","\\uD83D\\uDE00","\\\\ud83d","\\\\\\u0041"]',
    ].map((text) => [text]),
  },
  'json-half-emoji': {
    call: (text: string) => JSON.parse(text),
    inputs: [
      '["\\ud83d"]', '["\\ude00"]', '["\\ud83d\\ud83d\\ude00"]', '["\\ud83dx"]', '["\\ud83d\\n"]', '["\\ude00\\ud83d"]',
    ].map((text) => [text]),
  },
  'decode-text': {
    call: (values: number[]) => new TextDecoder().decode(bytes(values)),
    inputs: [
      [], [0xef, 0xbb, 0xbf, 0x61], [0xef, 0xbb, 0xbf, 0xef, 0xbb, 0xbf], [0xef, 0xbb], [0x61, 0xff, 0x62], [0xf0, 0x9f, 0x98],
      [0xf0, 0x9f, 0x98, 0x80], [0xed, 0xa0, 0x80], [0xc0, 0x80], [0xe2, 0x82, 0x41],
    ].map((values) => [values]),
  },
  'wrap-session-frame': {
    call: (kind: SessionFrameKind, payload: number[]) => wrapSessionFrame(kind, bytes(payload)),
    inputs: [[0, [1, 2, 3]], [1, [1, 2, 3]], [0, []], [1, []]],
  },
  'unwrap-session-frame': {
    call: (frame: number[]) => unwrapSessionFrame(bytes(frame)),
    inputs: [[[0, 1, 2]], [[1, 1, 2]], [[0]], [[1]], [[]], [[2, 1]], [[255]]],
  },
  'is-secure-relay-address': {
    call: isSecureRelayAddress,
    inputs: [
      'wss://relay.example.com', 'wss://relay.example.com/?slot=abc', 'wss://relay.example.com:9443', 'wss://',
      'WSS://relay.example.com', 'wss:/relay.example.com', ' wss://relay.example.com',
      'ws://localhost', 'ws://localhost:8080', 'ws://localhost/path', 'ws://localhost?slot=abc', 'ws://localhost#x',
      'ws://LocalHost', 'ws://LOCALHOST:1', 'ws://127.0.0.1', 'ws://127.0.0.1:8080', 'ws://[::1]', 'ws://[::1]:8080',
      'WS://localhost', 'ws://', 'ws:///', 'ws://:8080', 'ws://localhost:', 'ws://localhost:80a', 'ws://localhost:80:80',
      'ws://localhost:٣', 'ws://localhost.', 'ws://localhost.evil.test', 'ws://127.0.0.1.evil.test', 'ws://[::1]evil.test',
      'ws://[::1]:', 'ws://[::1]:80a', 'ws://[::1', 'ws://[::1]]', 'ws://[]', 'ws://[::2]', 'ws://::1', 'ws://[::1]:80:80',
      'ws://127.0.0.1:8080@evil.test', 'ws://localhost@evil.test', 'ws://[::1]:8080@evil.test', 'ws://user:pass@127.0.0.1',
      'ws://localhost/@evil.test', 'ws://localhost?@evil.test', 'ws://localhost\\@evil.test', 'ws://localhost\\evil.test',
      'ws://relay.example.com', 'ws://0.0.0.0', 'ws://127.0.0.2', 'ws://localhost\n', 'ws://localhost:80\n', 'ws://ＬＯＣＡＬＨＯＳＴ',
      'https://relay.example.com', 'http://localhost:8080', 'not a url', '',
    ].map((address) => [address]),
  },
  'format-key-fingerprint': {
    call: formatKeyFingerprint,
    inputs: [
      ['a1b2c3d4e5f60718293a4b5c6d7e8f90', 4], ['A1B2C3D4E5F60718', 4], ['a1b2c3', 4], ['', 4], ['', 0], ['a1b2c3d4', 1],
      ['a1b2c3d4e5f60718', 2], ['é😀bcdefghijklmnop', 4], ['abc😀defghijklmnop', 4],
    ],
  },
  'capability-set-from-array': {
    call: (names: string[]) => [...capabilitySetFromArray(names)],
    inputs: [
      [[]], [allVerbs], [[...allVerbs].reverse()], [['move-task', 'read-board', 'move-task']],
      [['run-shell', 'read-board', '', 'READ-BOARD', ' read-board', 'toString']],
    ],
  },
  'capabilities-for-level': {
    call: capabilitiesForLevel,
    inputs: [['full'], ['view']],
  },
  'same-verb-set': {
    call: sameVerbSet,
    inputs: [
      [[], []], [['a'], []], [[], ['a']], [['a', 'b'], ['b', 'a']], [['a', 'a'], ['a']], [['a'], ['a', 'a']],
      [['a', 'a'], ['a', 'b']], [['a', 'b'], ['a', 'a']], [['a', 'b', 'c'], ['a', 'b']],
    ],
  },
  'level-for-capabilities': {
    call: levelForCapabilities,
    inputs: [
      [allVerbs], [[...allVerbs].reverse()], [[...allVerbs, 'read-board']], [[...allVerbs, 'a-newer-verb']], [allVerbs.slice(1)],
      [viewVerbs], [[...viewVerbs].reverse()], [[...viewVerbs, 'move-task']], [viewVerbs.slice(1)], [[]], [['nonsense']],
    ],
  },
};
