import * as answers from '../../../../../../src/main/agent/shared/cli-answer';
import type { AgentCallUsage } from '../../../../../../src/shared/types';
import askStream from '../../../../../../tests/fixtures/claude-ask-stream.jsonl';
import refusedKeyStream from '../../../../../../tests/fixtures/claude-refused-api-key-stream.jsonl';
import titlePlanStream from '../../../../../../tests/fixtures/antigravity-answer-title-plan-mode.jsonl';
import conditionCheck from '../../../../../../tests/fixtures/claude-print-result-condition-check.json';
import olderCapture from '../../../../../../tests/fixtures/claude-print-result-success.json';

const line = (record: unknown): string => JSON.stringify(record);
const assistant = (content: unknown, more: Record<string, unknown> = {}): string => line({ type: 'assistant', message: { content }, ...more });
const text = (value: unknown): Record<string, unknown> => ({ type: 'text', text: value });
const part = (event: unknown): string => line({ type: 'stream_event', event });
const delta = (value: unknown): string => part({ type: 'content_block_delta', delta: { type: 'text_delta', text: value } });
const tool = { type: 'tool_use', name: 'mcp__kangentic__kangentic_search', input: {} };
const result = (more: Record<string, unknown>): string => line({ type: 'result', ...more });

const streams: string[][] = [
  [assistant([text('The sphere ')])],
  [assistant([text('Let me check.'), tool, text(''), text(7), { type: 'tool_use', name: 3 }, null, 'x', ['text'], { text: 'no type' }])],
  ['{"type":"assistant","message":{"content":[{"type":"te', '', 'not json', '[1]', '  {"type":"assistant","message":{"content":[{"type":"text","text":"spaced"}]}}  \r', '\uFEFF{"type":"assistant","message":{"content":[{"type":"text","text":"bom"}]}}'],
  [assistant('not an array'), line({ type: 'assistant', message: 'a string' }), line({ type: 'assistant', message: null }), line({ type: 'assistant' }), line({ type: 'assistant', message: [1] })],
  [line({ type: 'system', subtype: 'init' }), result({ result: 'Done.' }), line({ type: 'user', message: { content: [text('hits')] } }), line({ type: 5 })],
  [delta('hello '), delta('world'), assistant([text('hello world')]), part({ type: 'message_stop' })],
  [part({ type: 'content_block_start', content_block: tool }), assistant([tool])],
  [assistant([text('Let me search.')]), delta('x'), assistant([text('late')])],
  [part({ type: 'message_start' }), assistant([text('dropped')])],
  [delta(''), delta(null), part({ type: 'content_block_delta', delta: null }), part({ type: 'content_block_delta', delta: 'x' }), part({ type: 'content_block_delta', delta: { type: 'input_json_delta', text: 'q' } }), part({ type: 'content_block_delta', delta: { text: 'q' } })],
  [part({ type: 'content_block_start', content_block: { type: 'text', text: '', name: 'n' } }), part({ type: 'content_block_start', content_block: { type: 'tool_use' } }), part({ type: 'content_block_start' }), part('x'), part(null), part([]), part({})],
  [assistant([text('Invalid key')], { is_api_error_message: true }), assistant([text('kept')], { is_api_error_message: 'true' }), line({ type: 'assistant', message: { model: '<synthetic>', content: [text('Invalid key')] } }), line({ type: 'assistant', message: { model: 'm', content: [text('kept too')] } })],
  askStream.split('\n'),
  refusedKeyStream.split('\n'),
  titlePlanStream.split('\n'),
];

const chunks: string[][] = [
  ['a\nb\r\nc'],
  ['a', 'b\n', '\n', 'c\r', '\nd'],
  ['x\r\r\n\ry\n'],
  ['', 'tail'],
  ['\n\n'],
];

const model = (more: Record<string, unknown>): Record<string, unknown> => ({ inputTokens: 40, outputTokens: 3, cacheReadInputTokens: 1, cacheCreationInputTokens: 2, costUSD: 0.0002, ...more });
const usages: Record<string, unknown>[] = [
  {},
  { type: 'result', result: 'hi' },
  { total_cost_usd: 0.012, modelUsage: { haiku: model({}), sonnet: model({ outputTokens: 220, costUSD: 0.0118 }) } },
  { modelUsage: { haiku: model({}), sonnet: model({ costUSD: 0.1 }) } },
  { modelUsage: { b: model({}), '2': model({}), a: model({}), '1': model({}) } },
  { modelUsage: { haiku: model({ costUSD: null }) } },
  { modelUsage: { haiku: {}, sonnet: 'x', opus: null } },
  { modelUsage: { haiku: model({ inputTokens: -4, outputTokens: '7', cacheReadInputTokens: 1.5, cacheCreationInputTokens: null }) }, total_cost_usd: '1' },
  { modelUsage: { haiku: [], sonnet: 4 }, usage: { input_tokens: 9 } },
  { modelUsage: {}, usage: { input_tokens: 3, output_tokens: 4 } },
  { modelUsage: null, usage: { input_tokens: 5, cache_creation_input_tokens: 6, cache_read_input_tokens: 7, output_tokens: -1 }, total_cost_usd: 0 },
  { modelUsage: 'x', usage: [1] },
  { usage: 'x' },
  { usage: null },
  { usage: {}, total_cost_usd: -1 },
  { modelUsage: [model({}), 'x', model({ outputTokens: 9 })] },
  { modelUsage: [], usage: { input_tokens: 9 } },
];

const outputs: string[] = [
  '',
  "error: unknown option '--bogus'\n",
  '{"type":"system","subtype":"init"}\n',
  line(conditionCheck),
  line(olderCapture),
  askStream,
  refusedKeyStream,
  titlePlanStream,
  result({ result: 'first' }) + '\r\n' + result({ result: 'second', usage: { input_tokens: 1 } }) + '\n' + line({ type: 'system' }),
  result({ result: ' spaced ' }),
  result({ result: '   ' }),
  result({ result: 4 }),
  ...[
    { result: 'API Error: 529 overloaded', usage: { input_tokens: 5 } }, { result: '  ', error: ' boom ' }, { error: '  ', errors: ['a', ' b ', '', 3, { message: 'c' }, [], ['d', 'e']] }, { error: { message: ' deep ' } }, { error: { message: '' }, errors: [], message: 'last' },
    { errors: [''], subtype: 'error_during_execution' }, { subtype: 'success' }, { subtype: '' }, {}, { subtype: 7, message: null }, { error: true, errors: { message: 5 } },
  ].map((more) => result({ is_error: true, ...more })),
  result({ is_error: 'true', result: 'fine' }),
  [assistant([text('Let me look.'), tool]), assistant([text('The '), text('answer.')]), result({ result: 'The answer.' })].join('\n'),
  [assistant([text('Let me look.')]), assistant([text('The answer.')]), result({})].join('\n'),
  [assistant([text('Let me look.')]), assistant([tool]), assistant([text('Cut off')])].join('\r\n'),
  [assistant([text('narration')]), result({ result: '' }), assistant([text('after')]), result({ result: 'whole' }), result({ result: 'later' })].join('\n'),
  [result({ result: 'only' }), result({ result: '' })].join('\n'),
];

const withUsage = (read: (stdout: string, onUsage: (usage: AgentCallUsage) => void) => string) => (stdout: string) => {
  const seen: AgentCallUsage[] = [];
  try {
    return { answer: read(stdout, (usage) => seen.push(usage)), usage: seen };
  } catch (error) {
    return { failed: (error as Error).message, usage: seen };
  }
};

export default {
  'answer-budgets': { call: () => [answers.ANSWER_TIMEOUT_MS, answers.ANSWER_STREAM_OUTPUT_BUDGET, answers.ANSWER_JSON_OUTPUT_BUDGET], inputs: [[]] },
  'answer-stream': {
    call: (lines: string[]) => {
      const reduce = answers.createAnswerStreamReducer();
      return lines.map((each) => reduce(each));
    },
    inputs: streams.map((lines) => [lines]),
  },
  'answer-stream-lines': {
    call: (parts: string[]) => {
      const lines: string[] = [];
      const forward = answers.forwardStreamLines((each) => lines.push(each));
      return parts.map((each) => {
        forward(each);
        return lines.splice(0);
      });
    },
    inputs: chunks.map((parts) => [parts]),
  },
  'answer-usage': { call: answers.usageFromResultRecord, inputs: usages.map((record) => [record]) },
  'answer-json-result': { call: withUsage((stdout, onUsage) => answers.createJsonResultExtractor(onUsage)(stdout)), inputs: outputs.map((stdout) => [stdout]) },
  'answer-streamed': { call: withUsage(answers.extractStreamedAnswer), inputs: outputs.map((stdout) => [stdout]) },
  'answer-last-turn': { call: answers.extractLastTurnAnswer, inputs: outputs.map((stdout) => [stdout]) },
  'answer-clean': { call: answers.cleanAnswerOutput, inputs: [[''], [' \n a b\uFEFF '], ['\u0085x']] },
};
