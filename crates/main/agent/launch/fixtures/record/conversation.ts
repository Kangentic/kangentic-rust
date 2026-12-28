import { withoutByteOrderMark } from '../../../../../../src/main/accounts/byte-order-mark';
import { heldBytes, touchBounded } from '../../../../../../src/main/agent/shared/bounded-lru';
import { formatConversationTail } from '../../../../../../src/main/agent/shared/conversation-tail';
import { assistantMessagePreviews, lastAssistantPreview, MESSAGE_PREVIEW_MAX_CHARS } from '../../../../../../src/main/agent/shared/message-preview';
import { sessionStartOfLine } from '../../../../../../src/main/agent/shared/session-start-hook';
import { sliceKeepingPairs } from '../../../../../../src/main/agent/shared/slice-keeping-pairs';
import { buildTruncationMarker, capToNewestEntries, MAX_PARSE_SOURCE_BYTES, prependTruncationMarker, setParseWindowBytesForTests } from '../../../../../../src/main/agent/shared/transcript-truncation';
import type { TruncatedHistory } from '../../../../../../src/main/agent/shared/transcript-truncation';
import type { SessionStartReport, TranscriptBlock, TranscriptEntry } from '../../../../../../src/shared/types';

const user = (uuid: string, text: string, ts = 1): TranscriptEntry => ({ kind: 'user', uuid, ts, text });
const assistant = (uuid: string, blocks: TranscriptBlock[], ts = 2): TranscriptEntry => ({ kind: 'assistant', uuid, ts, blocks });
const say = (text: string): TranscriptBlock => ({ type: 'text', text });
const result = (uuid: string, content: string): TranscriptEntry => ({ kind: 'tool_result', uuid, ts: 3, toolUseId: 'x', content });

const conversation: TranscriptEntry[] = [
  user('u1', 'First ask'),
  assistant('a1', [{ type: 'thinking', text: 'hidden' }, say('First answer')]),
  result('t1', 'tool output'),
  assistant('a2', [{ type: 'tool_use', id: 'x', name: 'Read', input: {} }]),
  user('u2', 'Second ask'),
  assistant('a3', [say('Second answer')]),
];
const longTurn = [user('u', `${'a'.repeat(499)}z`)];
const rooms = [0, 1, 2, 3, 4, 5, 18, 21, 39, 40, 41, 42, 60, 61, 80, 200, 1_000, 10_000];
const tailInputs: [TranscriptEntry[], number][] = [
  [[], 1_000],
  ...rooms.map((room): [TranscriptEntry[], number] => [conversation, room]),
  ...[1, 2, 3, 4, 50].map((room): [TranscriptEntry[], number] => [longTurn, room]),
  [[user('u', ' \n\uFEFF'), assistant('a', []), assistant('b', [say('  '), say('')])], 100],
  [[user('u', 'x'.repeat(1_200))], 5_000],
  [[user('u', 'x'.repeat(1_201))], 5_000],
  [[user('u', `${'x'.repeat(1_196)}🚀🚀🚀`)], 5_000],
  [[user('u', 'x🚀🚀🚀🚀🚀')], 8],
  [[user('u', 'x🚀🚀🚀🚀🚀')], 9],
  [[assistant('a', [say(' one'), { type: 'tool_use', id: 'x', name: 'Read', input: {} }, say('two ')]), { kind: 'system', uuid: 's', ts: 1, subtype: 'command', text: 'x' }], 100],
];

const previewTexts = [
  '', '   ', 'Plain words.', '  Two   spaces\tand a tab  ', 'Line one\nLine two\n\nLine three', 'a\r\nb',
  '# Heading', '###### Six', '####### Seven', '> quote', '>> twice', '- item', '* item', '+ item', '1. one', '12) two', '1234. too long', '- [ ] task', '> - 1. nested', '#no space',
  '```ts\nconst x = 1;\n```', '~~~\ncode\n~~~', '``` two words', '````', '---', '***', '===', '|---|---|', '│ ─ ╿ ▀ ▟', '· · ·', '… ― ‒ − ⋯ ⎯ ⏤', '----- x',
  '[link](https://example.test/a)', 'See [the docs](https://example.test) and [more](x).', '[](x)', '[a]b(c)', '[a [b](c)', '**bold** and `code` and *one*', '*`*', '***`x`***',
  'icon \u23F5 here', 'private \uE0B0 glyph', 'bad \uFFFD char', 'selector \u2764\uFE0F heart', 'emoji 🚀 stays', 'nbsp\u00A0here', 'next\u0085line', 'bom\uFEFFhere',
  'x'.repeat(200), 'x'.repeat(201), `${'x'.repeat(199)}🚀`, '\u23F5', '- ', '-', 'Ünïcödé Σ',
];
const trail = [
  ...conversation,
  assistant('a4', [say('---')]),
  assistant('a5', [say('One'), { type: 'thinking', text: 'no' }, say('Two')], 9),
  assistant('a6', [say('')]),
];

const starts = (context: string): SessionStartReport | null => (context === 'none' ? null : { agentSessionId: context, movesConversation: true, inBackgroundSession: false });
const startLines = [
  '', 'session_start', '{"type":"session_start"', '[]', 'null', '"session_start"', '["session_start"]', '{"type":"session_start"}', '{"type":"session_start","hookContext":7}',
  '{"type":"prompt","hookContext":"session_start"}', '{"type":"session_start","hookContext":"abc"}', '{"type":"session_start","hookContext":"none"}', '{"type":"session_start","hookContext":""}',
  ' {"ts":1,"type":"session_start","hookContext":"{\\"a\\":1}"} ', '{"type":"session_start","hookContext":"half \\ud83d"}', '{"type":"session\\u005fstart","hookContext":"abc"}',
];

type Seed = [string, number][];
const touch = (seed: Seed, steps: Seed, limit: number, byteBudget: number, minRetained: number) => {
  const map = new Map(seed);
  const sizeOf = (size: number) => size;
  for (const [key, size] of steps) touchBounded(map, key, size, { limit, byteBudget, sizeOf, minRetained });
  return { left: [...map], held: heldBytes(map, sizeOf) };
};

const history = { conversationId: 'c-1', cursor: 'cur' };
const marker = (entry: TranscriptEntry) => {
  if (entry.kind !== 'system') return entry;
  const { kind, uuid, ts, subtype, text, earlierHistory } = entry;
  return { kind, uuid, ts, subtype, text, ...(earlierHistory ? { earlierHistory } : {}) };
};
const sized = [user('u1', 'x'.repeat(50)), assistant('a1', [say('é🚀"\n')]), result('t1', 'y'.repeat(20)), user('u2', 'last', 1.5)];
const cap = (entries: TranscriptEntry[], window: number) => {
  setParseWindowBytesForTests(window);
  try {
    return capToNewestEntries([...entries]).map(marker);
  } finally {
    setParseWindowBytesForTests();
  }
};

export default {
  'without-byte-order-mark': { call: withoutByteOrderMark, inputs: [[''], ['x'], ['\uFEFF'], ['\uFEFF{}'], ['\uFEFF\uFEFFx'], ['x\uFEFF']] },
  'slice-keeping-pairs': {
    call: sliceKeepingPairs,
    inputs: [['', 0], ['abc', 3], ['abc', 2], ['abc', 0], ['abc', -4], ['a🚀b', 1], ['a🚀b', 2], ['a🚀b', 3], ['a🚀b', 4], ['🚀', 1], ['é\u0301x', 2]],
  },
  'touch-bounded': {
    call: touch,
    inputs: [
      [[], [['k0', 1], ['k1', 1], ['k2', 1], ['k3', 1], ['k4', 1]], 3, 1_000_000, 1],
      [[['a', 100], ['b', 100], ['c', 100]], [['d', 100]], 32, 250, 1],
      [[['a', 1], ['b', 1], ['c', 1]], [['a', 1], ['d', 1]], 3, 1_000_000, 1],
      [[], [['huge', 10_000]], 32, 100, 1],
      [[], [['huge', 10_000]], 32, 100, 0],
      [[['a', 500], ['b', 500], ['c', 500], ['d', 500]], [['e', 500]], 4, 1200, 1],
      [[['a', 10], ['b', 200], ['c', 30]], [['d', 40]], 32, 100, 1],
      [[], [['a', 1]], 0, 10, 5],
      [[['a', 9]], [['a', 2]], 1, 2, 0],
    ],
  },
  'format-conversation-tail': { call: formatConversationTail, inputs: tailInputs },
  'message-preview-limit': { call: () => MESSAGE_PREVIEW_MAX_CHARS, inputs: [[]] },
  'last-assistant-preview': { call: lastAssistantPreview, inputs: [[[]], [conversation], [trail], ...previewTexts.map((text) => [[assistant('a', [say(text)])]])] },
  'assistant-message-previews': {
    call: assistantMessagePreviews,
    inputs: [
      ...[0, 1, 2, 3, 9].map((count) => [trail, { count, maxChars: 200 }]),
      [trail, { count: 2, maxChars: 3 }],
      [[assistant('a', [say('a🚀b')])], { count: 1, maxChars: 2 }],
    ],
  },
  'session-start-of-line': {
    call: (line: string) => sessionStartOfLine({ parseSessionStart: starts } as Parameters<typeof sessionStartOfLine>[0], line),
    inputs: startLines.map((line) => [line]),
  },
  'max-parse-source-bytes': { call: () => MAX_PARSE_SOURCE_BYTES, inputs: [[]] },
  'build-truncation-marker': {
    call: (omitted: number, total: number, ts: number | undefined, from: TruncatedHistory | undefined) => marker(buildTruncationMarker(omitted, total, ts, from)),
    inputs: [[1, 2, undefined, undefined], [5_000_000, 21_777_216, 7, undefined], [1024, 4096, 1.5, history], [0, 0, 0, undefined]],
  },
  'prepend-truncation-marker': {
    call: (entries: TranscriptEntry[], omitted: number, total: number, from: TruncatedHistory | undefined) => prependTruncationMarker([...entries], omitted, total, from).map(marker),
    inputs: [[[], 5, 10, undefined], [[user('u', 'x', 42)], 0, 10, undefined], [[user('u', 'x', 42)], 5, 10, history], [[result('t', 'x')], 5, 10, undefined]],
  },
  'cap-to-newest-entries': { call: cap, inputs: [[[], 0], ...[0, 1, 50, 51, 52, 130, 131, 132, 133, 134, 200, 210, 300, 400, 5_000].map((window) => [sized, window])] },
};
