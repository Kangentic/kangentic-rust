/** The hook scripts, over the payloads the CLIs sent and the commands the original's adapters write. */
import { backgroundShellHintReply } from '../../../../../../src/main/agent/background-shell-hint-bridge';
import { browserPolicyReply } from '../../../../../../src/main/agent/browser-policy-bridge';
import { designEditReply } from '../../../../../../src/main/agent/design-edit-bridge';
import { hookReplyFrom, transformHookEvent } from '../../../../../../src/main/agent/event-bridge';
import { planApprovalAnswer } from '../../../../../../src/main/agent/plan-approval-bridge';
import { backgroundShellHintSpecOf } from '../../../../../../src/main/agent/shared/background-command-hooks';
import { browserPolicySpec } from '../../../../../../src/main/agent/shared/browser-policy-hook';
import { appendPermissionWaitForTool, replyJson } from '../../../../../../src/main/agent/shared/directive-builders';
import { buildHooks as antigravityHooks } from '../../../../../../src/main/agent/adapters/antigravity/hook-manager';
import { buildHooks as claudeHooks, CLAUDE_PLAN_APPROVAL_SPEC } from '../../../../../../src/main/agent/adapters/claude/hook-manager';
import { claudePlanToolApprovalSpec } from '../../../../../../src/main/agent/adapters/claude/plan-tool-approval';
import { codexHookCommands } from '../../../../../../src/main/agent/adapters/codex/hook-manager';
import { COPILOT_BACKGROUND_COMMAND_SPEC, COPILOT_HOOK_EVENTS } from '../../../../../../src/main/agent/adapters/copilot/hook-manager';
import { buildDroidHookSettings } from '../../../../../../src/main/agent/adapters/droid/hook-manager';
import { buildHooks as geminiHooks, GEMINI_BACKGROUND_COMMAND_SPEC } from '../../../../../../src/main/agent/adapters/gemini/hook-manager';
import { buildGooseHooks } from '../../../../../../src/main/agent/adapters/goose/hook-manager';
import { buildGrokHooks, GROK_BACKGROUND_COMMAND_SPEC } from '../../../../../../src/main/agent/adapters/grok/hook-manager';
import { buildHooks as qwenHooks, QWEN_BACKGROUND_COMMAND_SPEC } from '../../../../../../src/main/agent/adapters/qwen-code/hook-manager';

import agyMcpTool from '../../../../../../tests/fixtures/antigravity-hooks/agy-1.5.28-pre-tool-use-mcp-tool.json';
import agyPreInvocation from '../../../../../../tests/fixtures/antigravity-hooks/agy-1.5.13-pre-invocation.json';
import agyQuestion from '../../../../../../tests/fixtures/antigravity-hooks/agy-1.3.4-pre-tool-use-ask-question.json';
import agyStart from '../../../../../../tests/fixtures/antigravity-hooks/agy-1.5.19-session-start.json';
import agyStop from '../../../../../../tests/fixtures/antigravity-hooks/agy-1.5.13-stop.json';
import agyStopRunning from '../../../../../../tests/fixtures/antigravity-hooks/agy-1.5.28-stop-background-running.json';
import agySubagentStop from '../../../../../../tests/fixtures/antigravity-hooks/agy-1.5.28-subagent-stop.json';
import claudePlanExit from '../../../../../../tests/fixtures/plan-exit/claude-2.1.302-permission-request-exit-plan-mode.json';
import claudeMcpPrompt from '../../../../../../tests/fixtures/plan-exit/claude-2.1.306-permission-request-mcp-tool.json';
import claudeSubagentPrompt from '../../../../../../tests/fixtures/plan-exit/claude-2.1.306-permission-request-mcp-tool-subagent.json';
import claudePrompt from '../../../../../../tests/fixtures/claude-user-prompt-submit.json';
import claudeStop from '../../../../../../tests/fixtures/claude-stop.json';
import codexPost from '../../../../../../tests/fixtures/codex-hooks/codex-0.154.0-post-tool-use-foreground.json';
import codexPre from '../../../../../../tests/fixtures/codex-hooks/codex-0.154.0-pre-tool-use-yielded-launch.json';
import codexStart from '../../../../../../tests/fixtures/codex-hooks/codex-0.154.0-session-start.json';
import codexPrompt from '../../../../../../tests/fixtures/codex-hooks/codex-0.154.0-user-prompt-submit.json';
import codexStop from '../../../../../../tests/fixtures/codex-hooks/codex-0.154.0-stop.json';
import codexSubagentStart from '../../../../../../tests/fixtures/codex-hooks/codex-0.171.0-subagent-start.json';
import codexSubagentStop from '../../../../../../tests/fixtures/codex-hooks/codex-0.171.0-subagent-stop.json';
import copilotApproved from '../../../../../../tests/fixtures/plan-exit/copilot-1.0.98-post-tool-use-approved.json';
import copilotAsync from '../../../../../../tests/fixtures/copilot-hooks/copilot-1.0.100-post-tool-use-async-launch.json';
import copilotDetached from '../../../../../../tests/fixtures/copilot-hooks/copilot-1.0.100-post-tool-use-detached-launch.json';
import copilotElicitation from '../../../../../../tests/fixtures/copilot-hooks/copilot-1.0.100-notification-elicitation.json';
import copilotFlagged from '../../../../../../tests/fixtures/copilot-hooks/copilot-1.0.100-post-tool-use-flagged-launch.json';
import copilotPermission from '../../../../../../tests/fixtures/copilot-hooks/copilot-1.0.100-notification-permission.json';
import copilotRejected from '../../../../../../tests/fixtures/plan-exit/copilot-1.0.98-post-tool-use-rejected.json';
import copilotRunning from '../../../../../../tests/fixtures/copilot-hooks/copilot-1.0.100-post-tool-use-sync-still-running.json';
import copilotStop from '../../../../../../tests/fixtures/copilot-hooks/copilot-1.0.100-post-tool-use-stop.json';
import droidFireAndForget from '../../../../../../tests/fixtures/droid-hooks/droid-0.218.0-post-tool-use-fire-and-forget.json';
import droidPre from '../../../../../../tests/fixtures/droid-hooks/droid-0.218.0-pre-tool-use-execute.json';
import droidStart from '../../../../../../tests/fixtures/droid-hooks/droid-0.218.0-session-start.json';
import geminiAsk from '../../../../../../tests/fixtures/gemini-hooks/gemini-0.66.0-notification-ask-user.json';
import geminiExec from '../../../../../../tests/fixtures/gemini-hooks/gemini-0.66.0-notification-exec.json';
import geminiFlagged from '../../../../../../tests/fixtures/gemini-hooks/gemini-0.64.0-after-tool-flagged-launch.json';
import geminiForeground from '../../../../../../tests/fixtures/gemini-hooks/gemini-0.64.0-after-tool-foreground-shell.json';
import geminiLaunch from '../../../../../../tests/fixtures/gemini-hooks/gemini-0.64.0-after-tool-background-launch.json';
import grokFlagged from '../../../../../../tests/fixtures/grok-hooks/grok-1.0.0-post-tool-use-flagged-launch.json';
import grokIdle from '../../../../../../tests/fixtures/grok-hooks/grok-docs-1.0.45-notification-idle-prompt.json';
import grokKill from '../../../../../../tests/fixtures/grok-hooks/grok-1.0.0-post-tool-use-kill.json';
import grokLaunch from '../../../../../../tests/fixtures/grok-hooks/grok-1.0.0-post-tool-use-background-launch.json';
import grokPermission from '../../../../../../tests/fixtures/grok-hooks/grok-docs-1.0.45-notification-permission-prompt.json';
import grokQuestion from '../../../../../../tests/fixtures/grok-hooks/grok-docs-1.0.45-pre-tool-use-ask-user-question.json';
import grokStop from '../../../../../../tests/fixtures/grok-hooks/grok-1.0.0-stop-with-background-tasks.json';
import qwenApproved from '../../../../../../tests/fixtures/plan-exit/qwen-0.25.2-post-tool-use-approved.json';
import qwenFlagged from '../../../../../../tests/fixtures/qwen-hooks/qwen-0.25.3-post-tool-use-flagged-launch.json';
import qwenForeground from '../../../../../../tests/fixtures/qwen-hooks/qwen-0.25.3-post-tool-use-foreground-shell.json';
import qwenLaunch from '../../../../../../tests/fixtures/qwen-hooks/qwen-0.25.3-post-tool-use-background-launch.json';
import qwenPermission from '../../../../../../tests/fixtures/qwen-hooks/permission-request-shell.json';
import qwenStop from '../../../../../../tests/fixtures/qwen-hooks/stop-main.json';
import qwenSubagentStop from '../../../../../../tests/fixtures/qwen-hooks/subagent-stop.json';
import qwenTaskStop from '../../../../../../tests/fixtures/qwen-hooks/qwen-0.25.3-post-tool-use-task-stop.json';

const NOW = 1_766_534_400_123;
const EVENTS = '/s/events.jsonl';
const BRIDGE = '/app/.kangentic/event-bridge.js';

/** Ordinary commands whose output has the words of a launch in the background. */
const geminiQuotesALaunch = { ...geminiForeground, tool_response: { llmContent: '<untrusted_context>\nOutput: Command moved to background (PID: 84272).\n</untrusted_context>' } };
const qwenQuotesALaunch = { ...qwenForeground, tool_response: { llmContent: 'Command: cat notes\nOutput: Background shell started.\nid: bg_bc67cecc\npid: 53132\nExit Code: 0' } };

const encode = (payload: unknown): string => Buffer.from(JSON.stringify(payload), 'utf8').toString('base64');
export const directive = (kind: string, payload: unknown): string => `${kind}:${encode(payload)}`;

/** Every event bridge command under one event of a hooks file: its event type and directives. */
function commandsIn(hooks: unknown): Array<[string, string[]]> {
  const found = new Map<string, [string, string[]]>();
  const visit = (value: unknown): void => {
    if (typeof value === 'string') {
      const tokens = value.replace(/["']/g, '').split(' ');
      const bridge = tokens.findIndex((token) => /event-bridge\.(c?js)$/.test(token));
      if (bridge >= 0) found.set(value, [tokens[bridge + 2], tokens.slice(bridge + 3)]);
    } else if (value && typeof value === 'object') {
      Object.values(value).forEach(visit);
    }
  };
  visit(hooks);
  return [...found.values()];
}

function under(hooks: object, event: string): Array<[string, string[]]> {
  const wanted = event.toLowerCase();
  const nested = Object.values(hooks).filter((value) => value && typeof value === 'object' && !Array.isArray(value));
  const members = [hooks, ...nested].flatMap((object) => Object.entries(object));
  const commands = commandsIn(members.filter(([key]) => key.toLowerCase() === wanted).map(([, value]) => value));
  if (commands.length === 0) throw new Error(`no commands under ${event} in ${Object.keys(hooks)}`);
  return commands;
}

type EventInput = [string, string[], string];

function pairs(hooks: object, payloads: Array<[string, unknown]>): EventInput[] {
  return payloads.flatMap(([event, payload]) => under(hooks, event)
    .map(([type, directives]): EventInput => [type, directives, typeof payload === 'string' ? payload : JSON.stringify(payload)]));
}

const claude = claudeHooks(BRIDGE, EVENTS, {}, { capturePromptText: true });
/** Payloads through the commands that Claude's adapter writes. */
export const claudeEvents = (payloads: Array<[string, unknown]>): EventInput[] => pairs(claude, payloads);
const claudeTool = (tool_name: string, tool_input: unknown, tool_response?: unknown, more: object = {}): object => (
  { session_id: 's', permission_mode: 'default', tool_name, tool_input, tool_response, tool_use_id: 'toolu_1', ...more });
const artifactUrl = 'https://claude.ai/code/artifact/1f0c';
const publish = (input: unknown, response: unknown): [string, unknown] => ['PostToolUse', claudeTool('Artifact', input, response)];

/** Copilot looks for the bridge on disk before it writes its commands, so this takes its table. */
const copilot = Object.fromEntries(COPILOT_HOOK_EVENTS.map(({ event, bridgeEventType, directives = [] }) => (
  [event, [BRIDGE, EVENTS, bridgeEventType, ...directives].join(' ')])));
const antigravity = antigravityHooks(BRIDGE, EVENTS, {});
/** Its tool start needs a node on PATH, which the recorder has none of: the tool end, a question wait and the reply. */
const agyToolStarts: EventInput[] = [agyQuestion, agyMcpTool].map((payload): EventInput => ['tool_start', [
  ...under(antigravity, 'PostToolUse')[0][1],
  appendPermissionWaitForTool({ toolPath: ['toolCall', 'name'], tool: 'ask_question', waitKind: 'question' }),
  replyJson({ decision: 'allow' }),
], JSON.stringify(payload)]);

const captured: EventInput[] = [
  ...pairs(claude, [
    ['UserPromptSubmit', claudePrompt],
    ['UserPromptSubmit', { ...claudePrompt, prompt: `${'é'.repeat(1999)}\u{1F600}tail` }],
    ['Stop', claudeStop],
    ['Stop', { ...claudeStop, permission_mode: 'plan' }],
    ['Stop', { ...claudeStop, agent_id: 'a1', agent_type: 'Explore' }],
    ['PermissionRequest', claudePlanExit],
    ['PermissionRequest', claudeMcpPrompt],
    ['PermissionRequest', claudeTool('AskUserQuestion', { questions: [] })],
    ['SessionStart', { session_id: 'one', source: 'startup', transcript_path: 'C:\\Users\\dev\\t.jsonl', text: 'a\u2028b\u0007é\u{1F600}' }],
    ['SessionStart', { session_id: 'one', long: `${'x'.repeat(2020)}\u{1F600}\u{1F600}\u{1F600}\u{1F600}` }],
    ['PreToolUse', claudeTool('Bash', { command: 'npm run dev', run_in_background: true })],
    ['PreToolUse', claudeTool('Bash', { command: 'ls -la', description: 'List' })],
    ['PreToolUse', claudeTool('Bash', { command: 'ls', run_in_background: false }, undefined, { agent_id: 'a1' })],
    ['PreToolUse', claudeTool('KillBash', { shell_id: 'bash_1', run_in_background: true })],
    ['PreToolUse', claudeTool('Task', { description: 'Look', prompt: 'p' })],
    ['PreToolUse', claudeTool('Read', { file_path: 'C:\\a b\\é.ts' })],
    ['PostToolUse', claudeTool('Bash', { command: 'npm run dev' }, { shellId: 'bcd123', stdout: '' })],
    ['PostToolUse', claudeTool('Bash', { command: 'npm run dev' }, { shell_id: 'bash_1' })],
    ['PostToolUse', claudeTool('Bash', { command: 'sleep 99' }, { backgroundTaskId: 'bcd123', assistantAutoBackgrounded: true })],
    ['PostToolUse', claudeTool('Bash', { command: 'ls' }, { stdout: 'a', status: 'completed' })],
    ['PostToolUse', claudeTool('Agent', { prompt: 'p' }, { status: 'completed', agentId: 'x' })],
    ['PostToolUse', claudeTool('BashOutput', { bash_id: 'b' }, { status: 'completed', shellId: 'b c' })],
    ['PostToolUse', claudeTool('Monitor', { command: 'tail' }, { taskId: 'm1', timeoutMs: 300000, persistent: false })],
    ['PostToolUse', claudeTool('Monitor', { command: 'tail' }, { taskId: 'm1', timeoutMs: 300000, persistent: true })],
    ['PostToolUse', claudeTool('Monitor', { command: 'tail' }, { taskId: 'm1', shellId: 'other' })],
    ['PostToolUse', claudeTool('Monitor', { command: 'tail' }, {})],
    ['PostToolUse', claudeTool('Other', {}, { taskId: 'm1', timeoutMs: 5 })],
    ['PostToolUse', claudeTool('TaskStop', { task_id: 'bcd123' }, { message: 'Stopped', task_id: 'bcd123', task_type: 'local_bash' })],
    publish({ action: 'publish', title: '  My page \u00a0' }, { url: artifactUrl, text: `Published at ${artifactUrl}.` }),
    publish({ title: 'T'.repeat(300) }, `Published to ${artifactUrl}. See (https://en.wikipedia.org/wiki/File_(v2)).`),
    publish({ title: 7 }, `See ${artifactUrl}), then http://a.b/c]}`),
    publish({ action: 'read' }, { url: artifactUrl }),
    publish({ action: 'publish' }, 'nothing'),
    publish({ action: 'publish' }, undefined),
    publish({ action: 'publish', title: ' ' }, `${artifactUrl}${'.'.repeat(6000)}`),
    ['PostToolUseFailure', claudeTool('Bash', { command: 'x' }, undefined, { error: 'Exit code 1', is_interrupt: true })],
    ['Notification', { message: 'Claude is waiting for your input', notification_type: 'idle_prompt' }],
    ['Notification', { message: 'CLAUDE IS WAITING FOR YOUR INPUT' }],
    ['Notification', { message: 'Claude needs your permission to use Bash' }],
    ['StopFailure', { error: 'rate_limit' }],
    ['StopFailure', { error: 'authentication_error' }],
    ['StopFailure', { error_details: 'overloaded_error: try later' }],
    ['SubagentStart', { agent_id: 'a1', agent_type: 'Explore' }],
    ['SubagentStop', { agent_id: 'a1', agent_type: 'Explore' }],
    ['PreCompact', { trigger: 'auto' }],
    ['PreToolUse', ''],
    ['PreToolUse', 'null'],
    ['PostToolUse', '{"tool_name":'],
    ['PostToolUse', '[1,2]'],
    ['PostToolUse', '"text"'],
    ['PostToolUse', '0'],
  ]),
  ...agyToolStarts,
  ...pairs(antigravity, [
    ['SessionStart', agyStart],
    ['PreInvocation', agyPreInvocation],
    ['PostToolUse', agyMcpTool],
    ['Stop', agyStop],
    ['Stop', agyStopRunning],
    ['Stop', agySubagentStop],
    ['Stop', { ...agyStop, fullyIdle: 'no' }],
    ['Stop', 'not json'],
  ]),
  ...pairs(copilot, [
    ['postToolUse', copilotApproved],
    ['postToolUse', copilotRejected],
    ['postToolUse', copilotAsync],
    ['postToolUse', copilotDetached],
    ['postToolUse', copilotFlagged],
    ['postToolUse', copilotRunning],
    ['postToolUse', copilotStop],
    ['notification', copilotElicitation],
    ['notification', copilotPermission],
    ['notification', { notification_type: 'agent_idle' }],
  ]),
  ...pairs(buildDroidHookSettings(BRIDGE, EVENTS) as object, [
    ['PreToolUse', droidPre],
    ['PostToolUse', droidFireAndForget],
    ['SessionStart', droidStart],
    ['Notification', { message: 'Droid needs your permission', notification_type: 'permission_prompt' }],
    ['Notification', { notification_type: 'elicitation_dialog' }],
    ['SubagentStop', { session_id: 's', message_id: '0f0c1f0c-0000-4000-8000-000000000000' }],
    ['SubagentStop', { session_id: 's' }],
  ]),
  ...pairs(geminiHooks(BRIDGE, EVENTS, {}), [
    ['Notification', geminiAsk],
    ['Notification', geminiExec],
    ['AfterTool', geminiLaunch],
    ['AfterTool', geminiFlagged],
    ['AfterTool', geminiForeground],
    ['AfterTool', geminiQuotesALaunch],
    ['AfterTool', { tool_name: 'exit_plan_mode', tool_response: { llmContent: 'Plan approved. Go on.' } }],
    ['AfterTool', { tool_name: 'exit_plan_mode', tool_response: { llmContent: 'Plan rejected.' } }],
  ]),
  ...pairs(buildGrokHooks(BRIDGE), [
    ['PostToolUse', grokLaunch],
    ['PostToolUse', grokFlagged],
    ['PostToolUse', grokKill],
    ['PreToolUse', grokQuestion],
    ['Notification', grokIdle],
    ['Notification', grokPermission],
    ['Stop', grokStop],
  ]),
  ...pairs(qwenHooks(BRIDGE, EVENTS, {}), [
    ['PostToolUse', qwenLaunch],
    ['PostToolUse', qwenFlagged],
    ['PostToolUse', qwenForeground],
    ['PostToolUse', qwenQuotesALaunch],
    ['PostToolUse', qwenTaskStop],
    ['PostToolUse', qwenApproved],
    ['PermissionRequest', qwenPermission],
    ['Stop', qwenStop],
    ['SubagentStop', qwenSubagentStop],
  ]),
  ...pairs(buildGooseHooks(BRIDGE), [
    ['PreToolUse', { tool_name: 'shell', tool_input: { command: 'ls' }, session_id: 'g' }],
    ['SessionStart', { session_id: 'g' }],
  ]),
];

const codexHooks = Object.fromEntries(codexHookCommands('node', 'extended').map(([event, command]) => [event, command]));
const codex = pairs(codexHooks, [
  ['PreToolUse', codexPre],
  ['PreToolUse', { ...codexPre, tool_name: 'request_user_input' }],
  ['PostToolUse', codexPost],
  ['SessionStart', codexStart],
  ['UserPromptSubmit', codexPrompt],
  ['Stop', codexStop],
  ['PermissionRequest', { tool_name: 'shell', tool_input: {} }],
  ['SubagentStart', codexSubagentStart],
  ['SubagentStop', codexSubagentStop],
  ['SessionEnd', { session_id: 's', reason: 'exit' }],
]);

const launch = {
  toolField: 'tool_name',
  tools: ['run'],
  when: [{ path: ['input', 'background'], equals: true }],
  unless: [{ path: ['input', 'detached'], equals: true }],
  idSources: [
    { path: ['result', 'id'] },
    { path: ['result', 'text'], before: 'id: ', after: '\n' },
  ],
  commandPath: ['input', 'command'],
  optOutFlag: '--hold-off',
};
const run = (result: unknown, input: object = { background: true, command: 'x' }, tool: unknown = 'run'): string => (
  JSON.stringify({ tool_name: tool, input, result }));
const source = (idSource: unknown): object => ({ ...launch, idSources: [idSource] });
export const long = (length: number): string => 'a'.repeat(length);

/** A match rule and a payload: what decides whether a call starts something in the background. */
const matches: Array<[unknown, string]> = [
  [launch, run({ id: 'bg_1' })],
  [launch, run({ id: 42 })],
  [launch, run({ id: 1.5 })],
  [launch, run({ id: -7 })],
  [launch, run({ id: true })],
  [launch, run({ id: long(64) })],
  [launch, run({ id: long(65) })],
  [launch, run({ id: 'no good', text: 'id: good\n' })],
  [launch, run({ id: 'café' })],
  [launch, run({ id: 'a\n' })],
  [launch, run({ text: 'id: \nid: two\n' })],
  [launch, run({ text: `id: ${long(64)}\n` })],
  [launch, run({ text: `id: ${long(65)}\n` })],
  [launch, run({ text: `${'\u{1F600}'.repeat(32760)}id: late\n` })],
  [launch, run({ text: `${'\u{1F600}'.repeat(32766)}id: late\n` })],
  [launch, run({ id: 'bg_1' }, { background: 'true' })],
  [launch, run({ id: 'bg_1' }, { background: true, detached: true })],
  [launch, run({ id: 'bg_1' }, { background: true, command: 'x # --hold-off' })],
  [launch, run({ id: 'bg_1' }, { background: true, command: 'x' }, 'other')],
  [launch, run({ id: 'bg_1' }, { background: true }, 7)],
  [launch, run(null)],
  [launch, 'null'],
  [launch, '[]'],
  [launch, 'nope'],
  [source({ path: ['result', 'text'], before: 'id: ', atStart: true }), run({ text: 'id: top rest' })],
  [source({ path: ['result', 'text'], before: 'id: ', atStart: true }), run({ text: ' id: top' })],
  [source({ path: ['result', 'text'], before: '' }), run({ text: 'top' })],
  [source({ path: ['result', 'text'], before: 'id: ' }), run({ text: 7 })],
  [source({ path: ['result', 'text'], pattern: '(srv-\\d+)' }), run({ text: 'srv-1' })],
  [source({ path: ['result', 0, 'id'] }), run([{ id: 'first' }])],
  [source({ path: [] }), run({ id: 'x' })],
  [source(null), run({ id: 'x' })],
  [source(0), run({ id: 'x' })],
  [{ ...launch, when: undefined, unless: undefined, optOutFlag: undefined }, run({ id: 'x' })],
  [{ ...launch, when: [null] }, run({ id: 'x' })],
  [{ ...launch, unless: [null] }, run({ id: 'x' })],
  [{ ...launch, when: [{ path: ['missing'] }] }, run({ id: 'x' })],
  [{ ...launch, when: [{ path: ['input'], equals: {} }] }, run({ id: 'x' })],
  [{ ...launch, optOutFlag: '' }, run({ id: 'x' })],
  [{ ...launch, tools: 'run' }, run({ id: 'x' })],
  [{ ...launch, toolField: 1 }, run({ id: 'x' })],
  [{ ...launch, idSources: undefined }, run({ id: 'x' })],
  [{}, run({ id: 'x' })],
];

export const context = (value: unknown): string => JSON.stringify(value);
export const one = (kind: string, payload: unknown, input: string, before: string[] = []): EventInput => (
  ['tool_start', [...before, directive(kind, payload)], input]);
const detail = (value: string): string[] => [directive('setDetail', { value })];
const urls = (payload: object, value: unknown): EventInput => one(
  'extractToolUrls', { toolField: 't', tools: ['a'], responsePath: ['r'], ...payload }, context({ t: 'a', r: value }));

const forged: EventInput[] = [
  ['idle', [], ''],
  ['session_start', [], '{}'],
  ['session_start', [], '[]'],
  ['session_start', [], '"é"'],
  ['session_start', [], '7'],
  ['session_start', [], '{"10":1,"b":1.0,"2":[1e21,1e-7,-0,1e400,0.1],"b":"\\ud83d","\\u00e9":"\\u2028/"}'],
  ['session_start', [], ' {"a" : 1}\n'],
  ['session_start', [], '\ufeff{"a":1}'],
  ['session_start', [directive('emitOnlyWhenDetailMatches', { pattern: 'x' })], '{"a":1}'],
  ['idle', ['noColon', ':x', 'extractTool:', 'extractTool:!!!!', 'extractTool:bnVsbA==', 'extractTool:Nw==', 'extractTool:W10='], '{}'],
  one('someFutureKind', {}, '{}'),
  one('extractTool', { field: 'a' }, context({ a: { b: 1 } })),
  one('extractTool', { field: 'a' }, context({ a: [1, null, [2, 'x'], {}] })),
  one('extractTool', { field: 'a' }, context({ a: false })),
  one('extractTool', { field: 'a' }, context({ a: 0 })),
  one('extractTool', { field: 'a' }, context({ a: 1e21 })),
  one('extractTool', { field: 'a' }, context({ a: '' })),
  one('extractTool', { field: '' }, context({ '': 'x' })),
  one('extractTool', { field: 0 }, context({ 0: 'x' })),
  one('extractTool', { field: 5 }, context({ 5: 'x' })),
  one('extractTool', { field: 'a' }, context({ a: `${long(1999)}\u{1F600}` })),
  one('extractToolPath', { path: ['a', 'b'] }, context({ a: { b: 'x' } })),
  one('extractToolPath', { path: ['a', 'b'] }, context({ a: 'text' })),
  one('extractToolPath', { path: ['a', '1'] }, context({ a: ['x', 'y'] })),
  one('extractToolPath', { path: 'a' }, context({ a: 'x' })),
  one('extractToolPath', { path: [] }, context({ a: 'x' })),
  one('extractToolId', { fields: ['x', 'y'], nested: 'n' }, context({ n: { x: null, y: 3 }, y: 'top' })),
  one('extractToolId', { fields: ['y'] }, context({ y: 'top' }), [directive('extractToolId', { fields: ['z'] }), directive('extractToolId', { fields: ['w'] })]),
  one('extractToolId', { fields: ['y'] }, context({ y: 'second', z: 'first' }), [directive('extractToolId', { fields: ['z'] })]),
  one('extractSubagentId', { fields: ['id'] }, context({ id: 'a' })),
  one('extractSubagentId', { fields: 'id' }, context({ id: 'a' })),
  one('extractPlanMode', { field: 'm', planValues: ['plan'] }, context({ m: 'plan' })),
  one('extractPlanMode', { field: 'm', planValues: ['plan'] }, context({ m: 'other' })),
  one('extractPlanMode', { field: 'm', planValues: ['plan'] }, context({ m: 1 })),
  one('extractPlanMode', { field: 'm', planValues: 'plan' }, context({ m: 'plan' })),
  one('extractPlanMode', { field: 'm', planValues: ['plan'], unlessField: 'u' }, context({ m: 'plan', u: '' })),
  one('extractPlanMode', { field: 'm', planValues: ['plan'], unlessField: 'u' }, context({ m: 'plan', u: null })),
  ...['12', ' 12.5 ', '0x1F', '0b11', '0o17', '1e3', '.5', '5.', '+7', '-7', '', 'abc', 'Infinity', 'inf', '1_0', '0x', true, false, [9], [1, 2], {}, 1e400, 250.75, '\ufeff8']
    .map((value) => one('extractHolderTimeout', { whenTool: 'M', field: 'ms' }, context({ tool_name: 'M', ms: value }))),
  one('extractHolderTimeout', { field: 'ms' }, context({ ms: 5 })),
  one('extractHolderTimeout', { whenTool: 'M', field: 'ms', nested: 'n', unlessField: 'p' }, context({ tool_name: 'M', n: { ms: 5, p: 'true' } })),
  one('extractHolderTimeout', { whenTool: 'M', field: 'ms', nested: 'n', unlessField: 'p' }, context({ tool_name: 'M', n: { ms: 5, p: true } })),
  one('extractDetail', { fields: ['a'], nested: 'n' }, context({ n: 'text' })),
  one('extractDetail', { fields: ['a'], whenTool: 'X' }, context({ a: 'v', tool_name: 'X' })),
  one('extractDetail', { fields: ['a'], whenTool: 'X' }, 'broken'),
  one('extractDetailWhenTool', { fields: ['a'], whenTool: 'X' }, context({ a: 'v', tool_name: 'Y' })),
  one('extractDetailPath', { parents: ['a', 'b'], fields: ['c', 'd'] }, context({ a: { b: { d: 'v' } } })),
  one('extractDetailPath', { parents: ['a', 'b'], fields: ['c'] }, context({ a: 7 })),
  one('extractDetailPath', { parents: [], fields: ['c'] }, context({ c: 7 })),
  one('extractDetailPath', { parents: ['a'], fields: ['c'] }, context({ a: { c: 'late' } }), detail('early')),
  one('captureHookContext', {}, context({ a: 1 })),
  one('captureHookContext', {}, '{}'),
  one('captureHookContext', {}, context({ a: `${long(2039)}\u{1F600}` })),
  one('captureHookContext', {}, context({ a: `${long(2040)}\u{1F600}` })),
  one('captureHookContextFields', { fields: ['b', 'a', 3, 'c', '1'] }, context({ a: `${long(1999)}\u{1F600}`, b: 'é', c: 7, 1: 'one' })),
  one('captureHookContextFields', { fields: ['z'] }, context({ a: 'x' })),
  one('captureHookContextFields', { fields: 'a' }, context({ a: 'x' })),
  one('setDetail', { value: 7 }, ''),
  one('setDetail', { value: null }, '', detail('kept')),
  one('setDetail', { value: 'new' }, '', detail('old')),
  one('setTypeWhen', { field: 'a', equals: 'undefined', to: 'x' }, context({})),
  one('setTypeWhen', { field: 'a', equals: 'null', to: 'x' }, context({ a: null })),
  one('setTypeWhen', { field: 'a', equals: 'true', to: 'x' }, context({ a: true })),
  one('setTypeWhen', { nested: ['n', 'a'], equals: '1', to: 'x' }, context({ n: { a: 1 } })),
  one('setTypeWhen', { nested: ['n', 'a'], equals: '1', to: 'x' }, context({ n: 1 })),
  one('setTypeWhen', { field: 'a', equals: 1, to: 'x' }, context({ a: 1 })),
  one('setTypeWhen', { field: 'a', equals: '1' }, context({ a: 1 })),
  // A type that was taken away comes back in its old place.
  one('setTypeWhen', { field: 'a', equals: '1', to: 'back' }, context({ a: 1, t: 'x' }), [directive('setTypeWhen', { field: 'a', equals: '1' }), directive('extractTool', { field: 't' })]),
  one('setToolWhen', { whenTool: 'e', nested: ['r'], startsWith: '', to: 'back' }, context({ tool_name: 'e', r: '' }), [directive('setToolWhen', { whenTool: 'e', nested: ['r'], startsWith: '' }), ...detail('d')]),
  one('markSubagentLaunch', { tools: ['Task'] }, context({ tool_name: 'Task' })),
  one('markSubagentLaunch', { tools: 'Task' }, context({ tool_name: 'Task' })),
  one('setToolWhen', { whenTool: 'e', nested: ['r', 't'], startsWith: 'ok', to: 'Exit' }, context({ tool_name: 'e', r: { t: 'ok then' } })),
  one('setToolWhen', { whenTool: 'e', nested: ['r', 't'], startsWith: 'ok', to: 'Exit' }, context({ tool_name: 'e', r: 'ok' })),
  one('setToolWhen', { whenTool: 'e', toolField: 'name', nested: ['r', 't'], startsWith: '', to: 'Exit' }, context({ name: 'e', r: { t: '' } })),
  one('setToolWhen', { whenTool: 'e', nested: 'r' }, context({ tool_name: 'e' })),
  one('setTypeWhenDetailContains', { contains: 'WAITING', to: 'idle_hint' }, '', detail('is waiting now')),
  one('setTypeWhenDetailContains', { to: 'x' }, '', detail('was Undefined')),
  one('setTypeWhenDetailContains', { contains: 'a' }, '', detail('a')),
  one('setTypeWhenDetailContains', { contains: 'İ', to: 'x' }, '', detail('i̇stanbul ΣΑΣ')),
  ...['^[\\w-]{1,64}$', '.', '(unclosed', '[', 'a{2,1}', '^\\d+$', '\\bcafé\\b', '(?=x)x', '(.)\\1', '\\p{L}', '(?i)x', '^$', '\u{1F600}']
    .flatMap((pattern) => ['bg_1', '', '\n', 'xx', '\u{1F600}'].map((text) => one('setTypeWhenDetailMatches', { pattern, to: 'hit' }, '', detail(text)))),
  one('setTypeWhenDetailMatches', { pattern: '.', to: 'hit' }, ''),
  one('setTypeWhenDetailMatches', { pattern: 7, to: 'hit' }, '', detail('7')),
  one('extractDetailPattern', { field: 'a', pattern: 'id: (\\w+)' }, context({ a: 'the id: x1 é' })),
  one('extractDetailPattern', { field: 'a', pattern: '(x)?y' }, context({ a: 'y' })),
  one('extractDetailPattern', { field: 'a', pattern: 'y' }, context({ a: 'y' })),
  one('extractDetailPattern', { field: 'a', pattern: '(' }, context({ a: 'y' })),
  one('extractDetailPattern', { field: 'a', pattern: '(' }, context({ a: 7 })),
  one('extractDetailPattern', { field: 'a', pattern: '^(.)' }, context({ a: '\u{1F600}' })),
  one('extractDetailPattern', { field: 'a', pattern: '(y)' }, context({ a: 'y' }), detail('early')),
  one('emitOnlyWhenDetailMatches', { pattern: '^a$' }, '', detail('a')),
  one('emitOnlyWhenDetailMatches', { pattern: '^a$' }, '', detail('b')),
  one('emitOnlyWhenDetailMatches', { pattern: '(' }, '', detail('b')),
  one('emitOnlyWhenDetailMatches', { pattern: 'a' }, ''),
  one('emitOnlyWhenDetailMatches', {}, '', detail('b')),
  ...matches.flatMap(([rule, input]) => [one('appendBackgroundLaunch', rule, input), one('appendBackgroundStop', rule, input)]),
  one('emitOnlyWhenDetailMatches', { pattern: 'a' }, run({ id: 'x' }), [directive('appendBackgroundLaunch', launch)]),
  ...[true, false, 'false', null].map((done) => one('appendBackgroundHold', { path: ['done'], holdId: 'h', expiresAfterMs: 60000 }, context({ done }))),
  ...['60000', -1, 0, null].map((expiresAfterMs) => one('appendBackgroundHold', { path: ['done'], holdId: 'h', expiresAfterMs }, context({ done: false }))),
  one('appendBackgroundHold', { path: ['done'], holdId: 'not good' }, context({ done: false })),
  one('appendBackgroundHold', { path: ['done'] }, context({ done: false })),
  one('dropWhenFieldsDiffer', { field: 'a', otherField: 'b' }, context({ a: '1', b: '2' }), [directive('appendBackgroundHold', { path: ['c'], holdId: 'h' })]),
  one('dropWhenFieldsDiffer', { field: 'a', otherField: 'b' }, context({ a: '1', b: '1' })),
  one('dropWhenFieldsDiffer', { field: 'a', otherField: 'b' }, context({ a: '1', b: 2 })),
  one('dropWhenFieldsDiffer', { field: 'a' }, context({ a: '1' })),
  ...['question', 'approval', 'other', undefined, 7, {}].map((kind) => one('setWaitKind', { kind }, '')),
  one('setWaitKindWhen', { path: ['a'], equals: '1', to: 'question' }, context({ a: 1 }), [directive('setWaitKind', { kind: 'approval' }), ...detail('d')]),
  one('setWaitKindWhen', { path: ['a'], equals: '[object Object]', to: 'question' }, context({ a: {} })),
  one('setWaitKindWhen', { path: ['a'], equals: '1', to: 'nope' }, context({ a: 1 })),
  one('setWaitKindWhen', { path: ['a'], equals: '1' }, context({ a: 1 })),
  one('appendPermissionWaitForTool', { toolPath: ['t', 'n'], tool: 'ask', waitKind: 'question' }, context({ t: { n: 'ask' } })),
  one('appendPermissionWaitForTool', { toolPath: ['t'], tool: 'ask', waitKind: 'question' }, context({ t: 'run' })),
  one('appendPermissionWaitForTool', { toolPath: ['t'], tool: 'ask', waitKind: 'x', n: 1.0 }, context({ t: 'ask' })),
  one('appendPermissionWaitForTool', { toolPath: ['t'], waitKind: 'question' }, context({ t: 'ask' })),
  urls({}, 'https://a.b/c. http://a.b/c, https:// https://a.b/c httpss://x HTTPS://x http://é.x/\u{1F600}y'),
  urls({}, Array.from({ length: 14 }, (_, index) => `http://a/${index}`)),
  urls({ limit: 2 }, 'http://a/1 http://a/1 http://a/2 http://a/3'),
  urls({ limit: 2.5 }, 'http://a/1 http://a/2 http://a/3'),
  urls({ limit: 99 }, Array.from({ length: 14 }, (_, index) => `http://a/${index}`)),
  urls({ limit: 0 }, 'http://a/1 http://a/2'),
  urls({}, `http://a/${long(2039)} http://a/${long(2040)}`),
  urls({}, `${long(65530)}http://a/cut`),
  urls({}, 'http://a/(b)) http://a/{b}} http://a/[b]] http://a/((b)!? http://(((. http://a/)))'),
  urls({}, 'http://a\u00a0b http://a\ufeffb http://a\u2028b http://a\u0085b'),
  urls({}, 7),
  urls({}, null),
  urls({}, { deep: ['http://a/"q"', 'http://a/\\n'] }),
  urls({ tools: ['b'] }, 'http://a/1'),
  urls({ tools: 'a' }, 'http://a/1'),
  urls({ actionPath: ['r', 'act'], actions: ['go'] }, { act: 'go', url: 'http://a/1' }),
  urls({ actionPath: ['r', 'act'], actions: 'go' }, { act: 'go', url: 'http://a/1' }),
  urls({ actionPath: ['r', 'act'], actions: ['go'] }, { url: 'http://a/1' }),
  urls({ actionPath: ['r', 'act'], allowNoAction: true }, { act: null, url: 'http://a/1' }),
  urls({ titlePath: ['r', 'title'] }, { title: `\ufeff ${long(199)}\u{1F600} `, url: 'http://a/1' }),
  ...[' \ufeff ', 7, null].map((title) => urls({ titlePath: ['r', 'title'] }, { title, url: 'http://a/1' })),
  one('replyJson', { reply: { decision: 'allow' } }, '{}'),
];

const hintV1 = {
  toolField: 'tool_name', tools: ['Bash'], inputField: 'tool_input', commandField: 'command', responseField: 'tool_response',
  idFields: ['shellId', 'shell_id'], optOutFlag: '--off', reply: { a: ['{{shellId}} and {{shellId}}', 1, null], b: { c: '{{shell' } },
};
const bash = (response: unknown, input: unknown = { command: 'x' }, tool: unknown = 'Bash'): string => (
  JSON.stringify({ tool_name: tool, tool_input: input, tool_response: response }));

const hintInputs: Array<[string, string]> = [
  [encode(hintV1), bash({ shellId: 'b1' })],
  [encode(hintV1), bash({ shellId: 7, shell_id: 'b2' })],
  [encode(hintV1), bash({ shellId: 'b 1' })],
  [encode(hintV1), bash({ shellId: 'b1' }, { command: 'x --off' })],
  [encode(hintV1), bash({ shellId: 'b1' }, 'x --off')],
  [encode(hintV1), bash({ shellId: 'b1' }, {}, 'Read')],
  [encode(hintV1), bash('b1')],
  [encode(hintV1), 'nope'],
  [encode(hintV1), '7'],
  [encode({ ...hintV1, optOutFlag: '' }), bash({ shellId: 'b1' })],
  [encode({ ...hintV1, idFields: 'shellId' }), bash({ shellId: 'b1' })],
  [encode({ ...hintV1, reply: 0 }), bash({ shellId: 'b1' })],
  [encode({ ...hintV1, reply: 'say {{shellId}}' }), bash({ shellId: 'b1' })],
  ['', bash({ shellId: 'b1' })],
  ['@@@', bash({ shellId: 'b1' })],
  ...matches.map(([rule, input]): [string, string] => [encode({ launch: rule, reply: { text: 'Shell {{shellId}}.' } }), input]),
  ...([
    [QWEN_BACKGROUND_COMMAND_SPEC, [qwenLaunch, qwenFlagged, qwenForeground]],
    [GEMINI_BACKGROUND_COMMAND_SPEC, [geminiLaunch, geminiFlagged, geminiForeground]],
    [COPILOT_BACKGROUND_COMMAND_SPEC, [copilotAsync, copilotRunning, copilotFlagged, copilotDetached]],
    [GROK_BACKGROUND_COMMAND_SPEC, [grokLaunch]],
  ] as const).flatMap(([spec, payloads]) => {
    const hint = backgroundShellHintSpecOf(spec);
    return hint ? payloads.map((payload): [string, string] => [encode(hint), JSON.stringify(payload)]) : [];
  }),
];

const policy = browserPolicySpec({
  toolField: 'tool_name',
  servers: ['web__tester', 'My Server', 'kangentic'],
  configPath: '/config.json',
  reply: { hookSpecificOutput: { permissionDecisionReason: 'Not {{tool}}, use ours. {{tool}}' } },
});
const calls = ['mcp__playwright__browser_click', 'mcp__PLAYWRIGHT-x__go', 'mcp__web__tester__navigate', 'mcp__web__other', 'mcp__My_Server__a',
  'mcp__kangentic__kangentic_browser_open_pane', 'mcp__github__get', 'mcp____x', 'mcp__playwright', 'Bash', '', 7];
const readsConfig = (config: string | null) => (): string => {
  if (config === null) throw Object.assign(new Error('gone'), { code: 'ENOENT' });
  if (config === 'locked') throw Object.assign(new Error('locked'), { code: 'EBUSY' });
  return config;
};
const denied = JSON.stringify({ tool_name: calls[0] });
const policyInputs: Array<[string, string, string | null]> = [
  ...calls.map((tool_name): [string, string, string | null] => [encode(policy), JSON.stringify({ tool_name }), '{}']),
  ...['{"browserAutomation":{"enabled":false}}', '{"browserAutomation":{"enabled":true}}', '{"browserAutomation":{"enabled":"no"}}', '{"browserAutomation":7}',
    'null', '', '{', '\ufeff{}', 'locked', null].map((config): [string, string, string | null] => [encode(policy), denied, config]),
  [encode({ ...policy, enabledDefault: false }), denied, null],
  [encode({ ...policy, enabledDefault: false }), denied, '{}'],
  [encode({ ...policy, enabledPath: undefined }), denied, 'false'],
  [encode({ ...policy, enabledPath: undefined }), denied, '{}'],
  [encode({ ...policy, serverSeparator: '' }), denied, '{}'],
  [encode({ ...policy, toolPrefix: undefined }), denied, '{}'],
  [encode({ ...policy, toolPrefix: '' }), JSON.stringify({ tool_name: 'playwright__x' }), '{}'],
  [encode({ ...policy, serverTokens: undefined }), denied, '{}'],
  [encode({ ...policy, serverTokens: ['Play', ''] }), denied, '{}'],
  [encode({ ...policy, servers: [''], serverTokens: [] }), denied, '{}'],
  [encode({ ...policy, toolField: 7 }), denied, '{}'],
  [encode({ ...policy, reply: undefined }), denied, '{}'],
  [encode(policy), 'nope', '{}'],
  [encode(policy), '[]', '{}'],
  ['', denied, '{}'],
];

const design = (pathStyle: string, folders: unknown): object => ({
  toolField: 'tool_name', inputField: 'tool_input', cwdField: 'cwd', tools: { Write: 'file_path', Edit: 'path' }, folders, pathStyle,
  reply: { deny: 'You only draw. é' },
});
const posix = design('posix', ['/repo/.kangentic/drawings/7', '/tmp']);
const win32 = design('win32', ['C:/repo/.kangentic/drawings/7', 'C:\\Users\\dev\\AppData\\Local\\Temp']);
const edit = (file_path: unknown, cwd: unknown = '/repo', tool_name: unknown = 'Write'): string => JSON.stringify({ tool_name, tool_input: { file_path, path: file_path }, cwd });
const designInputs: Array<[string | undefined, string]> = [
  ...['/repo/.kangentic/drawings/7/a.html', '/repo/.kangentic/drawings/7', '/repo/.kangentic/drawings/7/../8/a', '/repo/.kangentic/drawings/77/a',
    '/tmp/a', '/tmp/..cache/a', '/tmpx', '/repo/src/a.ts', '.kangentic/drawings/7/a', 'src/a', '../tmp/a', '/TMP/a', '', 7]
    .map((file): [string, string] => [encode(posix), edit(file)]),
  ...['C:\\repo\\.kangentic\\drawings\\7\\a.html', 'c:/REPO/.kangentic/Drawings/7/a', 'C:\\repo\\src\\a.ts', '.kangentic\\drawings\\7\\a', 'D:\\a',
    'C:\\repo\\.kangentic\\drawings\\7\\..\\..\\a', '\\repo\\.kangentic\\drawings\\7\\a', '\\\\server\\share\\a', 'C:\\Users\\dev\\AppData\\Local\\Temp\\x\\é']
    .map((file): [string, string] => [encode(win32), edit(file, 'C:\\repo')]),
  [encode(posix), edit('a', 'relative')],
  [encode(posix), edit('a', 7)],
  [encode(posix), edit('/tmp/a', 7)],
  [encode(posix), edit('/repo/a', '/repo', 'Read')],
  [encode(posix), edit('/tmp/a', '/repo', 'Edit')],
  [encode(posix), edit('/repo/a', '/repo', 'toString')],
  [encode(posix), edit('/repo/a', '/repo', 7)],
  [encode(posix), JSON.stringify({ tool_name: 'Write', tool_input: '/tmp/a', cwd: '/' })],
  [encode(posix), 'nope'],
  [encode(posix), 'null'],
  [encode(posix), '[]'],
  [encode(design('posix', '/tmp')), edit('/tmp/a')],
  [encode(design('posix', undefined)), edit('/tmp/a')],
  [encode(design('posix', ['', 7, '/tmp'])), edit('/tmp/a')],
  [encode(design('posix', [])), edit('/tmp/a')],
  [encode({ ...posix, tools: undefined }), edit('/tmp/a')],
  [encode({ ...posix, tools: null }), edit('/tmp/a')],
  [encode({ ...posix, tools: {} }), edit('/x')],
  [encode({ ...posix, reply: undefined }), edit('/tmp/a')],
  [encode({ ...posix, reply: 'no' }), edit('/x')],
  ...(['/', '/tmp/', '/tmp/../srv'].flatMap((folder) => ['/', '/tmp', '/tmp/a', '/srv/a', '/etc/a'].map((file): [string, string] => [encode(design('posix', [folder])), edit(file)]))),
  ...(['C:\\', 'C:/', 'C:', 'c:\\draw\\', '\\\\server\\share', '\\\\server\\share\\draw'].flatMap((folder) => ['C:\\', 'C:\\draw', 'C:\\draw\\a', 'D:\\draw\\a', '\\\\server\\share\\a', '\\\\SERVER\\share\\draw\\a', '\\\\server\\other\\a', 'draw\\a']
    .map((file): [string, string] => [encode(design('win32', [folder])), edit(file, 'C:\\')]))),
  ['', edit('/tmp/a')],
  ['####', edit('/tmp/a')],
];

const toolSpec = claudePlanToolApprovalSpec({
  tools: ['mcp__probe__lookup', 'mcp__probe__other'],
  prefixes: ['mcp__docs__'],
  excludedTools: ['mcp__probe__other'],
  excludedPrefixes: ['mcp__docs__write'],
  inputJudgedTools: [{ tool: 'Artifact', inputField: 'tool_input', actionField: 'action', allow: ['read', 'publish'], whenMissing: 'publish' }],
});
const approve = { approve: true, mode: 'acceptEdits', detail: 'Moved on' };
const prompt = (tool_name: unknown, tool_input: unknown = {}, permission_mode: unknown = 'plan'): string => (
  JSON.stringify({ ...claudeMcpPrompt, tool_name, tool_input, permission_mode }));
const planExit = JSON.stringify(claudePlanExit);
const planInputs: Array<[string, string, unknown]> = [
  ...[approve, { ...approve, detail: null }, { ...approve, detail: `${long(199)}\u{1F600}` }, { ...approve, approve: false }, { ...approve, approve: 1 },
    { approve: true }, null, 'text', []].map((decision): [string, string, unknown] => [encode(CLAUDE_PLAN_APPROVAL_SPEC), planExit, decision]),
  [encode(CLAUDE_PLAN_APPROVAL_SPEC), prompt('AskUserQuestion'), approve],
  [encode(CLAUDE_PLAN_APPROVAL_SPEC), prompt('ExitPlanMode', { plan: '{{mode}} \u{1F600}', 2: 1, 1: [1.50, null] }), approve],
  [encode(CLAUDE_PLAN_APPROVAL_SPEC), '{"tool_name":"ExitPlanMode","tool_input":{"plan":"half \\ud83d"}}', approve],
  [encode(CLAUDE_PLAN_APPROVAL_SPEC), '{"tool_name":"ExitPlanMode","tool_input":null}', approve],
  [encode(CLAUDE_PLAN_APPROVAL_SPEC), '{"tool_name":"ExitPlanMode"}', approve],
  [encode(CLAUDE_PLAN_APPROVAL_SPEC), '{"tool_name":"ExitPlanMode"}', null],
  [encode(CLAUDE_PLAN_APPROVAL_SPEC), 'nope', approve],
  [encode({ ...CLAUDE_PLAN_APPROVAL_SPEC, modes: { acceptEdits: 'edits' } }), planExit, approve],
  [encode({ ...CLAUDE_PLAN_APPROVAL_SPEC, modes: { acceptEdits: 7 } }), planExit, approve],
  [encode({ ...CLAUDE_PLAN_APPROVAL_SPEC, reply: undefined }), planExit, approve],
  [encode({ ...CLAUDE_PLAN_APPROVAL_SPEC, inputField: undefined }), planExit, approve],
  [encode({ reply: 'yes' }), '{}', approve],
  [encode(null), planExit, approve],
  ['', planExit, approve],
  [encode(toolSpec), JSON.stringify(claudeMcpPrompt), approve],
  [encode(toolSpec), JSON.stringify(claudeSubagentPrompt), approve],
  [encode(toolSpec), JSON.stringify(claudeMcpPrompt), { ...approve, approve: 'yes' }],
  [encode(toolSpec), JSON.stringify(claudeMcpPrompt), null],
  ...['mcp__probe__other', 'mcp__docs__read', 'mcp__docs__write_all', 'mcp__nobody__x', 'ExitPlanMode', 7]
    .map((tool): [string, string, unknown] => [encode(toolSpec), prompt(tool), approve]),
  ...[{ action: 'read' }, {}, { action: null }, { action: 'delete' }, { action: 42 }, 'read', null]
    .map((input): [string, string, unknown] => [encode(toolSpec), prompt('Artifact', input), approve]),
  [encode(toolSpec), prompt('mcp__docs__read', {}, 'default'), approve],
  [encode(toolSpec), prompt('mcp__docs__read', {}, null), approve],
  [encode({ ...toolSpec, tools: undefined, prefixes: undefined }), prompt('Artifact', {}), approve],
  [encode({ ...toolSpec, prefixes: undefined, inputJudgedTools: [null, 7] }), prompt('Artifact', {}), approve],
];

const jsonTexts = [
  '', ' ', '{}', '[]', 'null', 'true', 'false', '0', '-0', '1.0', '1.50', '-12.5e+2', '1e21', '1e-7', '123456789012345678901', '1e400', '-1e400', '5e-324', '0.1',
  '9007199254740993', '01', '1.', '.5', '+1', '-', '1e', '1e+', 'nul', 'nullx', 'NaN', 'Infinity', '"a', '"a\nb"', '"\\x"', '"\\u12"', '"\\u12g4"', '"\\ud83d"',
  '"\\ud83d\\ude00"', '"\\ude00\\ud83d"', '"\\"\\\\\\/\\b\\f\\n\\r\\t\\u0000\\u001f\\u007f\\u2028"', '"é\u{1F600}\u2029"', '{"a":1,}', '[1,]', '[,1]', '{a:1}',
  "{'a':1}", '{"a" 1}', '{"a":1 "b":2}', '{"b":1,"a":2,"b":3}', '{"2":1,"10":2,"1":3,"a":4,"01":5,"-1":6,"4294967294":7,"4294967295":8}', '{"__proto__":1,"b":2}',
  '[1,[2,[3,null]],"x",{}]', '[[],[[]],null]', '\ufeff{}', '\u00a0{}', '\t\r\n {"a" : [ 1 , 2 ] } \n', '{}x', '" 12 "', '"0x10"', '[5]', '["7"]', '["1","2"]', '""', '/**/1',
];

export function hookEvent(eventType: string, directives: string[], input: string) {
  const errors: string[] = [];
  const lines = transformHookEvent({ eventType, directives, input, now: NOW, logError: (message: string) => errors.push(message) });
  return { lines, errors, reply: hookReplyFrom(directives) };
}

export const recordings = {
  'hook-json': {
    call: (text: string) => {
      let value: unknown;
      try {
        value = JSON.parse(text);
      } catch {
        return null;
      }
      return {
        json: JSON.stringify(value),
        text: String(value),
        number: String(Number(value)),
        truthy: Boolean(value),
        keys: value === null ? 0 : Object.keys(value as object).length,
      };
    },
    inputs: jsonTexts.map((text) => [text]),
  },
  'hook-base64': {
    call: (text: string) => [...Buffer.from(text, 'base64')],
    inputs: ['', 'Y', 'YQ', 'YQ==', 'YWI', 'YWJj', 'YWJjZ', 'YQ==YQ==', 'YW Jj', 'YW*Jj', 'YWJ-_w', 'YWJ+/w', '=YWJj', 'YW=Jj', 'YWJj====YWJj', 'eyJh\nIjox fQ', 'é', 'YWJjZGU', 'YR']
      .map((text) => [text]),
  },
  'hook-event': {
    call: hookEvent,
    inputs: [...captured, ...codex, ...forged],
  },
  'hook-reply': {
    call: hookReplyFrom,
    inputs: [
      [[]],
      [[directive('setDetail', { value: 'x' })]],
      [[directive('setDetail', { value: 'x' }), directive('replyJson', { reply: { decision: 'allow', 2: 1, 1: 'é' } })]],
      [[directive('replyJson', { reply: 'allow' }), directive('replyJson', { reply: {} })]],
      [[directive('replyJson', {})]],
      [[directive('replyJson', null)]],
      [[directive('replyJson', { reply: [1] })]],
      [['replyJson:!!']],
      [['replyJson']],
    ],
  },
  'hook-background-hint': { call: backgroundShellHintReply, inputs: hintInputs },
  'hook-browser-policy': {
    call: (spec: string, input: string, config: string | null) => browserPolicyReply(spec, input, readsConfig(config)),
    inputs: policyInputs,
  },
  'hook-design-edit': { call: designEditReply, inputs: designInputs },
  'hook-plan-approval': {
    call: (encodedSpec: string, input: string, decision: unknown) => {
      let reads = 0;
      const answer = planApprovalAnswer({ encodedSpec, input, readDecision: () => { reads += 1; return decision; }, now: NOW });
      return answer ? { marker: JSON.stringify(answer.marker), reply: answer.reply, reads } : { reads };
    },
    inputs: planInputs,
  },
};
