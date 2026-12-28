import { OpenCodeAdapter, openCodeAnswerArgs, openCodeAnswerConfig, openCodeSessionDeleteArgs } from '../../../../../../../src/main/agent/adapters/opencode/opencode-adapter';
import type { KangenticMcpServer } from '../../../../../../../src/main/agent/shared/kangentic-mcp-server';

const SESSION = 'ses_2349b5c91ffeKd6qajuUTR4clq';
const UUID = '11111111-2222-4333-8444-555555555555';
const event = { ts: 1717000000000, type: 'idle' };
const http: KangenticMcpServer = { kind: 'http', url: 'http://127.0.0.1:4100/mcp/p', token: 'token-7d20' };
const stdio: KangenticMcpServer = { kind: 'stdio', command: 'sh', args: ['/mnt/c/run/wsl-hook.sh', 'mcp'], tokenEnv: 'KANGENTIC_MCP_TOKEN', token: 'token-7d20' };
const one = (values: string[]) => values.map((value): [string] => [value]);

export default {
  'opencode-adapter-facts': {
    call: () => {
      const adapter = new OpenCodeAdapter();
      const { runtime } = adapter;
      return {
        name: adapter.name, displayName: adapter.displayName, reportsCompaction: adapter.reportsCompaction, sessionType: adapter.sessionType, processNames: adapter.processNames, supportsCallerSessionId: adapter.supportsCallerSessionId,
        resumePromptDelivery: adapter.resumePromptDelivery, resumeKeepsSessionModel: adapter.resumeKeepsSessionModel, capturesInteractiveSessionId: adapter.capturesInteractiveSessionId, kangenticMcp: adapter.kangenticMcp,
        permissions: adapter.permissions, defaultPermission: adapter.defaultPermission, supportsWslCli: adapter.supportsWslCli, remoteCliName: adapter.remoteCliName, remoteFiles: adapter.remoteFiles(), pastedImageNativeExtensions: adapter.pastedImageNativeExtensions,
        liveTelemetryUnsupported: adapter.liveTelemetryUnsupported, remoteExecutionInfo: adapter.remoteExecution.info, fileChangeTools: adapter.fileChangeTools, scopesTranscriptReadsByTime: adapter.scopesTranscriptReadsByTime,
        subagentSpawnToolName: adapter.subagentSpawnToolName, answerCapabilities: adapter.answerCapabilities, exitSequence: adapter.getExitSequence(), injectionSequence: adapter.getInjectionSequence({}), canVerifySlashSubmission: adapter.canVerifySlashSubmission(),
        canEscalateOnVerificationFailure: adapter.canEscalateOnVerificationFailure(), reportsTurnEnd: runtime.reportsTurnEnd, activity: runtime.activity.kind, isFullRewrite: runtime.statusFile?.isFullRewrite,
        conversationStartsAtFirstPrompt: runtime.sessionId?.conversationStartsAtFirstPrompt, firstOutput: ['', 'x\u001b[?25l', '\u001b[?25h'].map((data) => adapter.detectFirstOutput(data)),
        template: adapter.interpolateTemplate('{{title}} - {{unknown}}', { title: 'test' }),
      };
    },
    inputs: [[]] as [][],
  },
  'opencode-events': {
    call: (line: string) => new OpenCodeAdapter().runtime.statusFile?.parseEvent?.(line) ?? null,
    inputs: one([
      JSON.stringify(event), JSON.stringify({ ...event, agent: 'build', questionKey: 'q', answerKey: 'a', detail: 'permission', waitKind: 'question' }), JSON.stringify({ ts: 2, type: 'tool_start', tool: 'bash', detail: 'ls "é🚀"' }),
      '', 'not json', 'null', '[]', '"x"', '5', ' {"ts":1,"type":"prompt"}\r',
      JSON.stringify({ ts: 3, type: 'session_start', hookContext: JSON.stringify({ sessionID: SESSION }) }),
      JSON.stringify({ ts: 4, type: 'subagent_start', subagentId: SESSION }), JSON.stringify({ ts: 5, type: 'tool_end', tool: 'edit', toolId: 'call_1', subagentId: SESSION }),
    ]),
  },
  'opencode-session-ids-from-hooks': {
    call: (context: string) => new OpenCodeAdapter().runtime.sessionId?.fromHook?.(context) ?? null,
    inputs: one([
      JSON.stringify({ sessionID: SESSION }), JSON.stringify({ session_id: SESSION }), JSON.stringify({ sessionID: 'a', session_id: 'b' }), JSON.stringify({ sessionID: null, session_id: 'b' }), JSON.stringify({ sessionID: '', session_id: 'b' }),
      JSON.stringify({ sessionID: 5, session_id: 'b' }), '{}', 'null', '[]', '"x"', '', '{bad',
    ]),
  },
  'opencode-session-ids-from-output': {
    call: (data: string) => new OpenCodeAdapter().runtime.sessionId?.fromOutput?.(data) ?? null,
    inputs: one([
      `session id: ${SESSION}`, `{"sessionID":"${SESSION}"}`, `Session_ID = '${UUID.toUpperCase()}'`, `sid:${UUID}`, `session: ${UUID}`, `\u001b[1msession\u001b[0m \u001b[?25lid: \u001b[32m${SESSION}\u001b[0m`,
      `opencode --session ${SESSION}`, SESSION, UUID, 'session id: ses_short', `session id: ses_${'a'.repeat(70)}`, `SESSION-ID: SES_${'B'.repeat(16)}`, `é🚀 session\u00a0:\ufeff${SESSION}`, `sid: none\nsession id: ${UUID}`, '',
    ]),
  },
  'opencode-configured-models': {
    call: (command: string) => new OpenCodeAdapter().configuredModelFromCommand(command),
    inputs: one(['', 'opencode', 'opencode --model openai/gpt-4o --prompt "x"', "opencode --model 'a b/c'"]),
  },
  'opencode-answer-args': {
    call: (model: string | null, effort: string | null, version: string | null) => openCodeAnswerArgs({ model, effort, version }),
    inputs: [null, '1.18.31', 'v2.0.23', 'v2.2.5', 'v2.4.4', 'v2.4.5', 'opencode v3.0.0', 'unreadable'].flatMap((version) => ([
      [null, null], ['stub/model', null], [' stub/model ', ' high '], ['stub/model', 'x-high.2_b'], ['stub/model', 'a b'], ['stub/model', 'é'], ['stub/model', ''], ['  ', 'high'], ['', 'high'],
    ] as [string | null, string | null][]).map(([model, effort]): [string | null, string | null, string | null] => [model, effort, version])),
  },
  'opencode-delete-args': { call: openCodeSessionDeleteArgs, inputs: [[SESSION, false], [SESSION, true]] as [string, boolean][] },
  'opencode-answer-config': {
    call: openCodeAnswerConfig,
    inputs: [null, http, stdio].flatMap((server) => [false, true].map((openCode2): [KangenticMcpServer | null, boolean] => [server, openCode2])),
  },
};
