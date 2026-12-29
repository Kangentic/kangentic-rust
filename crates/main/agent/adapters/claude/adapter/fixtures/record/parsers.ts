import { CLAUDE_FILE_CHANGE_TOOLS } from '../../../../../../../../src/main/agent/adapters/claude/file-change-tools';
import { buildModelCapabilityFields, buildModelDisplayNames, CLAUDE_ALIAS_ID_PATTERN, CLAUDE_MODEL_ID_PATTERN, claudeCoreOf, configuredModelFromClaudeCommand, humanizeClaudeModelId, parseModelFromClaudeCommand, toClaudeModelArgument } from '../../../../../../../../src/main/agent/adapters/claude/model-display-name';
import { unwrapPastedContent } from '../../../../../../../../src/main/agent/adapters/claude/pasted-content';
import { ClaudeStatusParser, RATE_LIMIT_WINDOWS } from '../../../../../../../../src/main/agent/adapters/claude/status-parser';
import { decodeThinkingSignatureKind, isNarrationSignature } from '../../../../../../../../src/main/agent/adapters/claude/thinking-signature';
import { estimateImageTokens, estimateToolResultTokens, readImageDimensions } from '../../../../../../../../src/main/agent/adapters/claude/tool-result-tokens';
import type { ModelAliasOption } from '../../../../../../../../src/shared/types';
import narrationTurn from '../../../../../../../../tests/fixtures/claude-narration-turn.jsonl';
import { each, withLast } from './disk';

// Pasted content.
const wrapped = (text: string, id = 'af6a') => `<pasted_content id="${id}">\n${text}\n</pasted_content id="${id}">`;
const inner = '<pasted_content id="b2">\ninner\n</pasted_content id="b2">';
const pastes = [
  '', 'signed off', wrapped('Line one.\nLine two.'), `Before\n${wrapped('first', 'a1')}\nbetween\n${wrapped('sécond 🙂', 'b2')} after`,
  '<pasted_content>\nhello\n</pasted_content>', '<pasted_content id="a1">\nhello\n</pasted_content id="b2">',
  '<pasted_content id="a1">\r\nhello\r\n</pasted_content id="a1">', '<pasted_content id="a1">\nhello\n</pasted_content>',
  '<pasted_content>\nhello\n</pasted_content id="a1">', '<pasted_content id="">\nhello\n</pasted_content>',
  '<pasted_content id="a1">\nx\n</pasted_content>\ny\n</pasted_content id="a1">', '<pasted_content id="a1">\nx\n</pasted_content id="a1">\ny\n</pasted_content>',
  '<pasted_content id="a1">\r\n\r\nhello\r\n\r\n</pasted_content id="a1">', `see <pasted_content id="a1">\nunclosed\n${wrapped('kept', 'b2')}`,
  'see <pasted_content id="a1">\nhello', '<pasted_content id="a1">\n'.repeat(40), `${'<pasted_content id="a1">\n'.repeat(40)}</pasted_content id="zz">`,
  `<pasted_content id="a1">\nouter ${inner} tail\n</pasted_content id="a1">`, `<pasted_content id="a1">\none\n${wrapped('two', 'a1')}`,
  '</pasted_content id="a1">\nx\n<pasted_content id="a1">', '<pasted_content id="a1"></pasted_content id="a1">', '<pasted_content id="a1">\n</pasted_content id="a1">',
  `${wrapped('long id', 'x'.repeat(64))}${wrapped('too long', 'x'.repeat(65))}`, '<pasted_content other>\nx\n</pasted_content>',
];

// Signatures: Protocol Buffers messages in base64.
interface FixtureBlock { type?: string; signature?: string }
const realSignatures = narrationTurn.split('\n').filter((line) => line.trim() !== '').flatMap((line) => {
  const content = (JSON.parse(line) as { message?: { content?: unknown } }).message?.content;
  return Array.isArray(content) ? (content as FixtureBlock[]).filter((block) => block.type === 'thinking').map((block) => block.signature ?? '') : [];
});
const varint = (value: number): number[] => (value >= 128 ? [(value % 128) | 0x80, ...varint(Math.floor(value / 128))] : [value]);
const field = (number: number, payload: number[]) => [...varint(number * 8 + 2), ...varint(payload.length), ...payload];
const varintField = (number: number, value: number) => [...varint(number * 8), ...varint(value)];
const fixed64 = (number: number) => [...varint(number * 8 + 1), 1, 2, 3, 4, 5, 6, 7, 8];
const fixed32 = (number: number) => [...varint(number * 8 + 5), 1, 2, 3, 4];
const utf8 = (text: string) => [...Buffer.from(text)];
const kind = (text: string) => field(8, utf8(text));
const signed = (...metadata: number[][]) => field(2, metadata.flatMap((bytes) => field(1, bytes)));
const full = (...kinds: string[]) => [...varintField(1, 4), ...signed([...varintField(1, 18), ...varintField(3, 2), ...kinds.flatMap(kind)]), ...varintField(3, 1)];
const base64 = (bytes: number[]) => Buffer.from(bytes).toString('base64');
const narration = base64(full('narration'));
const badTails = [[0x80], [...varint(24), ...Array<number>(10).fill(0x80), 1], [27], [28], [...varint(26), 0x7f, 1, 2], [25, 1, 2, 3], [29, 1], [...varint(26), ...Array<number>(9).fill(0xff), 0x7f]];
const signatures = [
  ...realSignatures, narration, base64(full('thinking')), base64(full('thinking', 'narration')), base64(full('narration', 'thinking')),
  base64(field(2, kind('narration'))), base64(kind('narration')), base64(signed(varintField(1, 18))), ...badTails.map((tail) => base64([...full('narration'), ...tail])),
  base64([...signed(kind('thinking')), ...signed(kind('narration'))]), base64(signed(kind('narration'), kind('thinking'))),
  base64([...fixed64(6), ...fixed32(7), ...field(2, [...fixed32(6), ...fixed64(7), ...field(1, [...fixed64(4), ...fixed32(5), ...kind('narration')])])]),
  base64(signed([...varint(24), ...Array<number>(9).fill(0x80), 1, ...kind('narration')])), base64(signed([...kind('narration'), 0x80])),
  base64(signed(kind('\uFEFFnarration'))), base64(signed(kind('é🙂'))), base64(signed(field(8, [0xff, 0xe2, 0x80, 65]))), base64(signed(kind(''))),
  base64(field(2 ** 40, kind('narration'))), 'ErcCCmIIDB...', 'fixture-signature', 'sig', 'enc', '', 'not base64 at all!', base64(utf8('narration')),
  `${narration.slice(0, 9)}*${narration.slice(9)}`, `${narration.slice(0, 9)} \n\t${narration.slice(9)}\r\f`, narration.replace(/=+$/, ''), `${narration.replace(/=+$/, '')}=`, `${narration.replace(/=+$/, '')}===`,
  narration.replaceAll('=', '').slice(0, -1), '====', '=', 'A', 'AA=A', 'é',
];

// Images.
const png = (width: number, height: number) => {
  const header = Buffer.alloc(24);
  header.writeUInt32BE(0x89504e47, 0);
  header.writeUInt32BE(0x0d0a1a0a, 4);
  header.writeUInt32BE(width, 16);
  header.writeUInt32BE(height, 20);
  return header.toString('base64');
};
const gif = (width: number, height: number) => {
  const header = Buffer.alloc(13);
  header.write('GIF89a', 0, 'ascii');
  header.writeUInt16LE(width, 6);
  header.writeUInt16LE(height, 8);
  return header.toString('base64');
};
const segment = (marker: number, payload: Buffer) => {
  const head = Buffer.from([0xff, marker, 0, 0]);
  head.writeUInt16BE(2 + payload.length, 2);
  return Buffer.concat([head, payload]);
};
const frame = (marker: number, width: number, height: number) => {
  const payload = Buffer.alloc(15);
  payload.writeUInt16BE(height, 1);
  payload.writeUInt16BE(width, 3);
  return segment(marker, payload);
};
const jpeg = (...segments: Buffer[]) => Buffer.concat([Buffer.from([0xff, 0xd8]), ...segments]).toString('base64');
const app0 = segment(0xe0, Buffer.alloc(14));
const images = [
  png(1920, 1080), png(0, 5), png(5, 0), png(4_294_967_295, 1), png(1, 1).slice(0, 30), gif(64, 32), gif(0, 1), gif(64, 32).slice(0, 12), jpeg(app0, frame(0xc0, 800, 450)),
  ...[0xc4, 0xc8, 0xcc].map((marker) => jpeg(frame(marker, 1110, 291), frame(0xc2, 640, 480))), jpeg(frame(0xcf, 7, 9)), jpeg(frame(0xd0, 7, 9), frame(0xc1, 3, 4)),
  jpeg(Buffer.from([0xff, 0xff]), frame(0xc0, 800, 450)), jpeg(app0), jpeg(app0, frame(0xc0, 800, 450).subarray(0, 6)), jpeg(app0, Buffer.from([0x12, 0, 0, 2]), frame(0xc0, 800, 450)), jpeg(),
  jpeg(segment(0xe1, Buffer.alloc(60_000)), frame(0xc0, 800, 450)), jpeg(segment(0xe1, Buffer.alloc(65_500)), frame(0xc0, 800, 450)), jpeg(segment(0xe1, Buffer.alloc(65_520)), frame(0xc0, 800, 450)),
  '', 'A', 'é', Buffer.from('RIFF....WEBP').toString('base64'), `  ${png(7, 9).slice(0, 10)}\n*${png(7, 9).slice(10)}`, png(7, 9).replaceAll('+', '-').replaceAll('/', '_'), png(16_777_215, 63).replaceAll('+', '-').replaceAll('/', '_'),
  `${gif(3, 4).slice(0, 8)}====${gif(3, 4).slice(8)}`, `${gif(3, 4)}${gif(5, 6)}`,
];
const sources = [...[[200, 200], [1000, 1000], [1092, 1092], [1920, 1080], [2000, 1500], [3840, 2160], [5152, 140], [8000, 8000], [1, 1], [1, 100_000], [2577, 13]].map(([width, height]) => ({ data: png(width, height) })), { data: 'bm90IGFuIGltYWdl' }, undefined, null, 7, { data: 7 }, [png(1, 1)]];
const contents = ['a'.repeat(400), 'abcde', '', 'é🙂🙂', undefined, null, 7, { type: 'text' }, [], [{ type: 'text', text: 'a'.repeat(41) }, { type: 'image', source: { data: png(756, 112) } }, 'text', null, [1], { type: 'image' }, { type: 'other', text: 'abc' }, { type: 'text', text: 7 }]];

// Models.
const commands = [
  '& "C:/claude.cmd" --settings "x.json" --model claude-opus-4-8 --effort xhigh', 'claude --model "claude-opus-4-8[1m]"', "claude --model 'claude-fable-5'", 'claude --resume abc-123 --effort xhigh',
  '& "C:/claude.cmd" --resume abc --print -- "<task>Fix the --model flag parsing</task>"', '& "C:/claude.cmd" --model claude-opus-4-8 --print -- "<task>rework the --model regex</task>"',
  'claude --model " " x', 'claude --model "" x', 'claude --model', 'claude --model  \t opus\u2028--', "claude --model '20251001'", 'claude --model=opus', 'claude --\n--model opus', 'claude --model "a\'b"',
  "wsl.exe -d Ubuntu -e env 'PATH=/usr/bin' /home/dev/.local/bin/claude --model 'claude-opus-4-8[1m]' -- '<task>use --model opus</task>'",
];
const ids = [
  'claude-opus-4-8', 'claude-fable-5', 'opus', 'claude-haiku-4-5-20251001', 'claude-opus-4-12345', '20251001', 'claude-opus-4-8[1m]', '', '   ', 'us.anthropic.claude-sonnet-4-6[1m]', 'us.anthropic.claude-opus-4-1-20250805-v1:0',
  'us.anthropic.claude-opus-4-6-v1', 'us.anthropic.claude-opus-4-6-v1[1m]', 'claude-haiku-4-5@20251001', 'claude-haiku-4-5@20251001[1m]', 'arn:aws:bedrock:us-west-2:111122223333:inference-profile/us.anthropic.claude-opus-5-5', 'vendor/claude-haiku-4-5', 'vendor:claude-haiku-4-5',
  'team-claude-proxy-v2', 'databricks-claude-sonnet-4-5', 'my-gateway-model', 'claude-', 'claude-opus-5-v٣', 'a/claude-x/claude-y', 'claude-a\nb', 'x\n.claude-opus-5', 'opus[1m]', 'Opus', 'a b', 'é', `${'x'.repeat(256)}`, `${'x'.repeat(257)}`, '🙂'.repeat(200), '[1m]', 'opus[1m][1m]', 'opus\n',
];
const arn = 'arn:aws:bedrock:us-west-2:111122223333:inference-profile/custom-7f3a';
const aliases: ModelAliasOption[] = [{ id: 'opus', resolvesTo: 'claude-opus-4-8' }, { id: 'haiku' }];

// The status line.
const usage = { input_tokens: 100, output_tokens: 20, cache_creation_input_tokens: 3000, cache_read_input_tokens: 40_000 };
const statuses: unknown[] = [
  { context_window: { current_usage: usage, context_window_size: 200_000, used_percentage: 21.55, total_input_tokens: 5, total_output_tokens: 6 }, cost: { total_cost_usd: 1.25, total_duration_ms: 9 }, model: { id: 'claude-opus-5-5', display_name: 'Opus 5.5' }, session_id: 's-1', transcript_path: '/t/é.jsonl', effort: { level: 'high' }, rate_limits: { five_hour: { used_percentage: 42.5, resets_at: 1_800_000_000 }, seven_day: { used_percentage: 101 } } },
  {}, { context_window: { used_percentage: 12.5, context_window_size: 1001 } }, { context_window: { used_percentage: 12.5 } }, { context_window: { used_percentage: -3, context_window_size: 10 } }, { context_window: { used_percentage: 130, context_window_size: 10 } },
  { context_window: { current_usage: null, used_percentage: 0.25, context_window_size: 200 } }, { context_window: { current_usage: {}, used_percentage: 50, context_window_size: 200 } }, { context_window: null, cost: null, model: null, effort: null, rate_limits: null },
  { effort: { level: 3 }, session_id: 4, transcript_path: null, rate_limits: { five_hour: null, seven_day: { used_percentage: 'x', resets_at: null } } }, { rate_limits: { five_hour: [], seven_day: { used_percentage: -1, resets_at: 5 } } },
];
const starts = [
  ...[{ session_id: 'a', source: 'startup' }, { session_id: 'a', source: 'fork', transcript_path: '/t/a.jsonl' }, { session_id: 'a', source: 'resume', transcript_path: '' }, { session_id: 'a' }, { session_id: 'a', source: '' }, { session_id: 'a', source: 7 }, { session_id: '' }, { session_id: 7 }, {}, [], null, 'x'].map((value) => JSON.stringify(value)),
  '', '{"session_id":"a","source" : "clear","transcript_path":"/t', '{"source":"startup","session_id"\n:"é🙂","x', '{"session_id":"a\\u0041","source":"fork"', '{"session_id":"","source":"fork"', '{"session_id":"\\ud83d","source":"fork"}',
];

export default {
  'unwrap-pasted-content': { call: unwrapPastedContent, inputs: each(pastes) },
  'thinking-signature-kind': { call: (signature: string) => [decodeThinkingSignatureKind(signature) ?? null, isNarrationSignature(signature)], inputs: each(signatures) },
  'is-narration-signature': { call: isNarrationSignature, inputs: each([undefined, null, 42, { kind: 'narration' }, narration]) },
  'image-dimensions': { call: readImageDimensions, inputs: each(images) },
  'image-tokens': { call: estimateImageTokens, inputs: each(sources as unknown[]) },
  'tool-result-tokens': { call: estimateToolResultTokens, inputs: each(contents as unknown[]) },
  'model-of-command': { call: (command: string) => [parseModelFromClaudeCommand(command), configuredModelFromClaudeCommand(command)], inputs: each(commands) },
  'model-id': { call: (id: string) => [humanizeClaudeModelId(id), claudeCoreOf(id), CLAUDE_MODEL_ID_PATTERN.test(id), CLAUDE_ALIAS_ID_PATTERN.exec(id)?.[1] ?? null], inputs: each(ids) },
  'model-display-names': { call: buildModelDisplayNames, inputs: [[['my-gateway-model', arn, 'claude-opus-4-8', '20251001', 'opus'], { 'my-gateway-model': 'My Team Gateway', [arn]: 'Opus', opus: '' }], [[], {}], [['claude-opus-4-8'], undefined]] as [string[], Record<string, string> | undefined][] },
  'model-capability-fields': { call: buildModelCapabilityFields, inputs: [[['claude-opus-4-8'], aliases, undefined], [['claude-opus-4-8'], [], { 'claude-opus-4-8': 'Mine' }], [[], [{ id: 'sonnet' }], undefined]] as [string[], ModelAliasOption[], Record<string, string> | undefined][] },
  'model-argument': { call: (model: string, known: string[]) => toClaudeModelArgument(model, new Set(known)), inputs: ['Opus', 'Sonnet (1M)', 'Opus 5.5', 'opus', 'claude-opus-5-5', '  sonnet  ', 'Workhorse', 'OPUS', ''].flatMap((model): [string, string[]][] => [[model, ['opus', 'sonnet']], [model, []]]) },
  'file-change-tools': { call: () => CLAUDE_FILE_CHANGE_TOOLS, inputs: [[]] as [][] },
  'rate-limit-windows': { call: () => RATE_LIMIT_WINDOWS, inputs: [[]] as [][] },
  'parse-status': { call: (raw: string) => {
      const status = ClaudeStatusParser.parseStatusWithMeta(raw);
      const rateLimits = status?.usage.rateLimits;
      return status && { ...status, usage: { ...status.usage, ...(rateLimits ? { rateLimits: rateLimits.map((window) => withLast(window, 'windowDurationSeconds')) } : {}) } };
    }, inputs: each([...statuses.map((status) => JSON.stringify(status)), '', '{', 'null', '5', '"x"', '[]', 'true']) },
  'parse-session-start': { call: ClaudeStatusParser.parseSessionStart, inputs: each(starts) },
};
