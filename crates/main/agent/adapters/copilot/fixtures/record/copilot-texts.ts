import { createCopilotAnswerReducer, extractCopilotAnswer } from '../../../../../../../src/main/agent/adapters/copilot/answer-stream';
import { copilotModelFlagValue } from '../../../../../../../src/main/agent/adapters/copilot/command-builder';
import { readRecentCopilotCommands } from '../../../../../../../src/main/agent/adapters/copilot/command-injection-verifier';
import { COPILOT_REMOTE_SESSION_FILES, CopilotAdapter } from '../../../../../../../src/main/agent/adapters/copilot/copilot-adapter';
import { COPILOT_BACKGROUND_COMMAND_SPEC, COPILOT_HOOK_EVENTS } from '../../../../../../../src/main/agent/adapters/copilot/hook-manager';
import { isSessionFolderName } from '../../../../../../../src/main/agent/adapters/copilot/session-state';
import { CopilotStreamParser, prettifyModelId } from '../../../../../../../src/main/agent/adapters/copilot/stream-parser';
import type { SessionHistoryParseResult } from '../../../../../../../src/shared/types';
import { each, linux, windows } from './computer';
import { inReadingOrder } from './plain';

const line = (value: unknown) => `${JSON.stringify(value)}\n`;
const adapter = new CopilotAdapter();

const parseVersion = (raw: string) => (adapter as unknown as { detector: { config: { parseVersion: (raw: string) => string | null } } }).detector.config.parseVersion(raw);
const versions = ['GitHub Copilot CLI 1.0.88.\n', 'github copilot cli  0.0.1-beta. \nmore', '1.0.88', '', '\n1.0.88', 'GitHub Copilot CLI ', 'GitHub Copilot CLI', ' GitHub Copilot CLI 1.0', 'GitHub Copilot CLI 1.0.88.\r\nCommit: x', '1.0..', '. .', 'GitHub Copilot CLI\u00a01.0.'];

const models = ['gpt-5', 'gpt-5-mini', 'GPT-5.3-codex-max', 'gpt-', 'gpt-x-y', 'gpt-4.1', 'claude-', 'claude-opus', 'claude-sonnet-4.6', 'Claude-opus-4.6-fast', 'claude-\u00e9clair-x', 'claude-a_b-c', 'o4-mini', '', 'Gpt-5-', 'gpt-5--mini', 'gemini-3-pro', '\u0130gpt-5'];

const update = (model: unknown) => line({ type: 'session.tools_updated', data: { model } });
const change = (newModel: unknown) => line({ type: 'session.model_change', data: { newModel } });
const ended = (usage: unknown) => line({ type: 'result', exitCode: 0, usage });
const labels = ['Claude Opus 4.6 Fast', 'Claude-Opus-4.6', 'claude opus 4.6   fast', 'Claude Opus 4.5', 'Claude Sonnet 4.6', 'Claude Sonnet 4.5', 'Claude Sonnet 4', 'Claude Sonnet 4.7', 'Claude Haiku 4.5', 'GPT-5.4 mini', 'GPT 5.4', 'GPT-5.3 Codex', 'gpt-5.2-codex', 'GPT-5.2', 'GPT-5.1', 'GPT 5 mini', 'GPT-4.1', 'GPT-5'];
const streams: string[][] = [
  [''], [update('gpt-5-mini')], [change('claude-sonnet-4.6')], [ended({ totalApiDurationMs: 8512, premiumRequests: 1 })], [update('gpt-5-mini') + ended({ totalApiDurationMs: 9000 })], [ended({ totalApiDurationMs: 0 })], [ended({ totalApiDurationMs: -1 })], [ended({ totalApiDurationMs: '5' })], [ended(undefined)], [ended([])], [ended({ totalApiDurationMs: 0.5 })],
  [update('gpt-5-mini').slice(0, 40), update('gpt-5-mini').slice(40)], [update('gpt-5-mini'), change('claude-sonnet-4.6'), 'Claude Opus 4.5', change('')], [update('') + update(5) + update(undefined), 'GPT-5.4'], [line({ type: 'session.tools_updated' }) + line({ type: 'session.tools_updated', data: [] }) + line({ type: 'other', data: { model: 'x' } }) + '[1]\nnull\n{broken}\n'],
  [`  ${update('a').trim()}  \r\n`], [update('b').trim()], [update('b').trim(), '\n'], ['x'.repeat(32 * 1024), `\n${update('gpt-5-mini')}`], [`{"type":"session.tools_updated","pad":"${'x'.repeat(8300)}`, `","data":{"model":"lost"}}\n`], [`{"type":"session.tools_updated","pad":"${'x'.repeat(8000)}`, `","data":{"model":"kept"}}\n`], [change('a') + ended({ totalApiDurationMs: 1 }) + change('b') + ended({ totalApiDurationMs: 2 })],
  ...labels.map((label) => [`Model: ${label} (medium)`]), ['GPT-5 mini', 'GPT-5 mini', update('gpt-5')], [ended({ totalApiDurationMs: 7 }).trim() + ' GPT-5 mini\n'], [`${ended({ totalApiDurationMs: 7 })}GPT-5 mini`],
  ['\x1b[25;1H ~\\shop [\u2387 main%] GPT-5 mini (medium) '], ['\x1bPsome dcs payload\x1b\\ GPT-5 mini (medium) '], ['\x1b= \x1b> Claude Sonnet 4.6 ready'], ['\x07Status: GPT-5\x7fmini'], ['GPT-5\x1b[1m mini'], ['GPT-5\x1b]0;title\x07 mini'], ['GPT-5\x1b]8;;x\x1b\\ mini'], ['GPT-5\x1b[?25l mini'], ['GPT-5\nmini'], ['GPT-5\x1b[>1u mini'], ['Claude\u00a0Sonnet 4.6'],
  // A status bar that comes in two parts, and words of the conversation before it.
  ['~/shop [main] GPT-5 ', 'mini (medium)', '~/shop [main] GPT-5 mini (medium)'], ['Ask Claude Sonnet 4.6 about it', '~/shop [main] GPT-5 mini (medium)'],
];

// Copilot's own words while it answers a question.
const record = (type: string, data?: unknown, more: object = {}) => line({ type, ...(data === undefined ? {} : { data }), ...more });
const said = (content: unknown, messageId?: unknown) => record('assistant.message', { messageId, content });
const part = (deltaContent: unknown, messageId?: unknown) => record('assistant.message_delta', { messageId, deltaContent });
const stopped = (exitCode?: unknown) => line({ type: 'result', exitCode });
const answers = [
  '', said('One.', 'm1'), part('On', 'm1') + part('e.', 'm1') + said('One.', 'm1'), part('', 'm1') + said('One.', 'm1'), part('One.') + said('One.'), part('x', 'm1') + said('Two.', 'm2'), said('One.', 'm1') + said('Two.', 'm2'), said('  ') + said(' padded \n'), said(5) + said(undefined) + record('assistant.message') + record('assistant.message', 'text') + record('assistant.message', null),
  record('tool.execution_start', { mcpToolName: 'kangentic_search', toolName: 'kangentic-kangentic_search' }) + record('tool.execution_start', { toolName: 'view' }) + record('tool.execution_start', { mcpToolName: '', toolName: 'grep' }) + record('tool.execution_start', {}) + record('tool.execution_complete', { toolName: 'x' }),
  said('One.') + stopped(0), said('One.') + stopped(1), stopped(2), stopped(1) + stopped('1'), stopped(1.5), record('session.error', { message: 'Rate limited' }), record('session.error', { message: 'Rate limited' }) + stopped(1), record('error', { error: 'Not found' }) + record('session.error', {}) + stopped(1), record('model.error', { message: '', error: 'E' }), said('One.') + record('session.error', { message: 'after' }), said('One.') + record('session.error', { message: 'after' }) + stopped(7), record('session.errors', { message: 'no' }),
  ` ${said('indented')}`, `${said('One.').trim()}\r\n${stopped(0).trim()}\r\n`, 'not json\n{broken\n[1]\n"x"\nnull\n{}\n', said('Half \ud83d'), said('\u00a0nbsp\u00a0'), line({ type: 5, data: { content: 'x' } }), line({ type: 'assistant.message', data: ['x'] }),
];
const reduced = (text: string) => {
  const reduce = createCopilotAnswerReducer();
  return text.split('\n').map((one) => reduce(one));
};

const histories = ['', 'null', '[]', '5', '{}', '{"commandHistory":{}}', '{"commandHistory":[]}', '{"commandHistory":["/a","b",5,null,"c","d","e","f","g"]}', '{"commandHistory":[" /a "]}', '\uFEFF{"commandHistory":[]}', '{"commandHistory":["a"]', '{"commandHistory":["a"],"commandHistory":["b"]}', '{"commandHistory":["a"]}\u00a0', '\r\n\t {"commandHistory":["a"]} \t\r\n'];
const commands = [
  'copilot --model=claude-sonnet-4 --yolo', 'copilot --model', 'copilot --model ""', "copilot --model 'a b' -i x", "copilot --model 'it'\\''s'", 'copilot -i "use --model x"', 'copilot -p x --model y', 'copilot --model gpt-5 -p x', 'copilot --model=', "copilot --model='  '", 'copilot --models x --model y', 'copilot "--model" z', 'copilot --mo"del" z', 'C:\\Users\\dev\\copilot.exe --model x', 'copilot --model a\\ b', 'copilot --model a\\"b', 'copilot --model  \t \n x', 'copilot --model "open', '', '--model\u00a0x', 'copilot --model x\\', 'copilot --model -i', "copilot '' --model x",
];
const outputs = ['Error: No authentication information found.', 'x\r\n  Error: No authentication information found.  \r\n', '\x1b[31mError: No authentication information found.\x1b[0m\n\nTo authenticate, you can use any of these', 'Error: No authentication information found', 'error: No authentication information found.', '', `Error: No authentication information found.\n${'line\n'.repeat(60)}`];
const events = ['{"ts":1,"type":"tool_start","tool":"view"}', '{"ts":1,"type":"idle"}', 'not json', '', JSON.stringify({ ts: 1, type: 'tool_start', tool: 'view', detail: 'half \ud83d' })];
const settings = [[true, 'gpt-5', true, 'high'], [true, 'gpt-5', false, 'high'], [false, 'gpt-5', true, 'high'], [true, null, true, null], [true, '', true, ''], [false, null, false, null]] as [boolean, string | null, boolean, string | null][];
const ids = ['a', '', '.', '..', '../escape', 'nested/child', 'nested\\child', 'a/', '...', 'C:', 'C:x', '/'];
const { statusFile, activity, reportsTurnEnd } = adapter.runtime;

export default {
  'copilot-version': { call: parseVersion, inputs: each(versions) },
  'copilot-model-name': { call: (id: string) => [prettifyModelId(id), adapter.modelDisplayName(` ${id} `)], inputs: each(models) },
  'copilot-stream': {
    call: (parts: string[]) => {
      const parser = new CopilotStreamParser();
      return parts.map((one) => {
        const answer = parser.parseTelemetry(one);
        return answer && inReadingOrder({ usage: answer.usage, events: [], activity: null } as unknown as SessionHistoryParseResult).usage;
      });
    },
    inputs: each(streams),
  },
  'copilot-answer-events': { call: reduced, inputs: each(answers) },
  'copilot-answer': { call: extractCopilotAnswer, inputs: each(answers) },
  'copilot-recent-commands': { call: readRecentCopilotCommands, inputs: each(histories) },
  'copilot-command-model': { call: (command: string) => [copilotModelFlagValue(command), adapter.configuredModelFromCommand(command)], inputs: each(commands) },
  'copilot-setup-failure': { call: (output: string) => adapter.identifyUserSetupFailure(output), inputs: each(outputs) },
  'copilot-event-line': { call: (text: string) => statusFile?.parseEvent(text), inputs: each(events) },
  'copilot-first-output': { call: (data: string) => adapter.detectFirstOutput(data), inputs: each(['', '\x1b[?25l', 'a\x1b[?25lb', '\x1b[?25h']) },
  'copilot-injection': { call: (modelChanged: boolean, model: string | null, effortChanged: boolean, effort: string | null) => adapter.getInjectionSequence({ modelChanged, model, effortChanged, effort }), inputs: settings },
  'copilot-session-folder-name-linux': { platform: linux, call: isSessionFolderName, inputs: each(ids) },
  'copilot-session-folder-name-win32': { platform: windows, call: isSessionFolderName, inputs: each(ids) },
  'copilot-hook-events': { call: () => COPILOT_HOOK_EVENTS.map(({ event, bridgeEventType, directives = [] }) => ({ event, type: bridgeEventType, directives })), inputs: [[]] as [][] },
  'copilot-facts': {
    call: () => ({
      name: adapter.name, displayName: adapter.displayName, reportsCompaction: adapter.reportsCompaction, sessionType: adapter.sessionType, processNames: adapter.processNames, supportsCallerSessionId: adapter.supportsCallerSessionId, resumePromptDelivery: adapter.resumePromptDelivery, kangenticMcp: adapter.kangenticMcp,
      backgroundCommands: adapter.backgroundCommands, permissions: adapter.permissions, defaultPermission: adapter.defaultPermission, supportsWslCli: adapter.supportsWslCli, remoteCliName: adapter.remoteCliName, remoteFiles: adapter.remoteFiles(), remoteSessionFiles: COPILOT_REMOTE_SESSION_FILES,
      isFullRewrite: statusFile?.isFullRewrite, reportsTurnEnd, activity: activity.kind, needsSessionIdToVerify: adapter.requiresAgentSessionIdForVerification(), escalates: adapter.canEscalateOnVerificationFailure(), verifies: (['paste', 'command-injection'] as const).map((type) => adapter.getSubmissionVerifier(type) !== null),
      exitSequence: adapter.getExitSequence(), answerCapabilities: adapter.answerCapabilities, backgroundCommandSpec: COPILOT_BACKGROUND_COMMAND_SPEC,
    }),
    inputs: [[]] as [][],
  },
};
