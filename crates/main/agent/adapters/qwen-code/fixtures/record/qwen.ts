// What Qwen's modules answer about a text.
import { QWEN_ACCOUNT_SUPPORT } from '../../../../../../../src/main/agent/adapters/qwen-code/accounts';
import { extractQwenUserTurn } from '../../../../../../../src/main/agent/adapters/qwen-code/command-injection-verifier';
import { supportsAutoApprovalMode, supportsMcpConfigFlag } from '../../../../../../../src/main/agent/adapters/qwen-code/command-builder';
import { QwenAdapter } from '../../../../../../../src/main/agent/adapters/qwen-code/qwen-adapter';
import { qwenProjectSlug, QwenSessionHistoryParser } from '../../../../../../../src/main/agent/adapters/qwen-code/session-history-parser';
import { QwenStatusParser } from '../../../../../../../src/main/agent/adapters/qwen-code/status-parser';
import { cleanQwenTranscript } from '../../../../../../../src/main/agent/adapters/qwen-code/transcript-cleanup';
import { qwenFunctionResponseText, qwenTurnUsage } from '../../../../../../../src/main/agent/adapters/qwen-code/transcript-parser';
import session from '../../../../../../../tests/fixtures/qwen-0.25.2-session/chats/00000000-0000-4000-8000-000000000001.jsonl';
import realSession from '../../../../../../../tests/fixtures/qwen-real-session.jsonl';
import realTools from '../../../../../../../tests/fixtures/qwen-real-session-tools.jsonl';
import { each, inApp } from '../../../antigravity/fixtures/record/app';

const json = JSON.stringify;
const ID = '6f0c1a52-4c1e-4b6e-9d7f-0a1b2c3d4e5f';
const OTHER = '11111111-2222-4333-8444-555555555555';
const lines = (text: string) => text.split(/\r?\n/).filter((line) => line.trim().length > 0);

const answer = (members: object) => json({ type: 'assistant', model: 'qwen3-max', contextWindowSize: 1000, usageMetadata: { promptTokenCount: 125, candidatesTokenCount: 5, cachedContentTokenCount: 100 }, ...members });
const histories = [
  session, realSession, realTools, '', '\n\n', 'no json', '[]\nnull\n5', json({ type: 'user' }), answer({}), `${answer({ model: 'old' })}\r\n${answer({})}\r\n{"type":"assist`, `${answer({})}\n${json({ type: 'system', subtype: 'ui_telemetry', model: 'x' })}\n[1]\n`, answer({ model: 5, contextWindowSize: undefined, usageMetadata: undefined }), answer({ contextWindowSize: -5, usageMetadata: [1] }), answer({ contextWindowSize: '9', usageMetadata: { promptTokenCount: '1', candidatesTokenCount: null } }), answer({ contextWindowSize: 3, usageMetadata: { promptTokenCount: 1 } }),
];

const counts = (prompt: unknown, cached?: unknown, candidates?: unknown, thoughts?: unknown, total?: unknown) => ({ promptTokenCount: prompt, cachedContentTokenCount: cached, candidatesTokenCount: candidates, thoughtsTokenCount: thoughts, totalTokenCount: total });
const usages = [null, 'x', [], {}, counts(0, 0, 0, 0, 5), counts(10), counts(10, 4, 5), counts(10, 40, 5), counts(10, 0, 5, 3, 18), counts(10, 0, 5, 3, 15), counts(10, 0, 5, 3, 19), counts(10, 0, 5, 3, 12), counts(-10, 0, -5, 3, 3), counts('10', null, 5), counts(1.5, 0.5, 2.25), counts(0, 0, 0, 7, 7)];
const responses = [null, '', 'text', { output: 'out' }, { output: '' }, { output: 5 }, { error: 'no', '2': [1, {}], '1': [] }, [], [1, 'a'], { output: { a: 1 } }, 0, false, 'caf\u00e9\u{1F680}'];

const turn = (members: object) => json({ type: 'user', timestamp: '2026-12-24T10:00:00.123Z', message: { role: 'user', parts: [{ text: '/mo' }, { text: 'del x' }] }, ...members });
const turns = [
  ...lines(session), ...lines(realSession), turn({}), `  ${turn({ provenance: 'real_user' })}\r`, turn({ provenance: 'hook' }), turn({ provenance: null }), turn({ timestamp: 5 }), turn({ timestamp: 'never' }), turn({ message: null }), turn({ message: { role: 'model', parts: [] } }), turn({ message: { role: 'user' } }), turn({ message: { role: 'user', parts: [] } }), turn({ message: { role: 'user', parts: [null, 5, { text: 5 }, { functionResponse: {} }, { text: ' a ' }] } }), turn({ type: 'tool_result' }), '', '[]', 'text', '{',
];
const userTurn = (line: string) => {
  try {
    return extractQwenUserTurn(line);
  } catch (error) {
    // The reader of the tail takes a line that is not JSON for one of no user.
    if (error instanceof SyntaxError) return null;
    throw error;
  }
};

const starts = [
  ...['startup', 'resume', 'clear', 'compact', 'branch', 5, undefined].map((source) => json({ session_id: ID, source })), json({ session_id: ID, source: 'resume', agent_id: 'a' }), json({ session_id: ID, source: 'resume', agent_id: '' }), json({ session_id: ID, agent_id: 5 }), json({ sessionId: ID }), json({ session_id: '' }), json({ session_id: 5 }), json({ session_id: 'a/b' }), json({ session_id: 'a\\b' }), json({ session_id: 'a..b' }), json({ session_id: 'a.b' }), '', '{', '[]', 'null', '"x"', json({ session_id: ID, transcript_path: '/x/y.jsonl' }),
];
const hookContexts = [json({ session_id: ID }), json({ sessionId: ID }), json({ session_id: OTHER, sessionId: ID }), json({ session_id: null, sessionId: ID }), json({ session_id: '', sessionId: ID }), json({ session_id: 5 }), '{}', 'null', '[]', '5', '', '{', `{"session_id":"${ID}","x":"\\ud83d"}`];
const outputs = ['', `To resume this session run qwen --resume ${ID}`, `gemini  --resume '${ID}'`, `qwen\n--resume ${ID}`, `Session ID:   ${OTHER}\nqwen --resume ${ID}`, `Session ID: ${OTHER}`, `Session ID:${OTHER}`, 'qwen --resume short', `qwen --resume "${ID}"`, `qwen --resume ${ID.toUpperCase()}`];
const box = '\u2570\u2500\u2500\u2500\u256f';
const idles = [box, '\u2570\u256f', `\x1b[2m\u2570\u2500\x1b[0m\u2500\u256f`, '\u2570\u2500 \u2500\u256f', `\x1b]0;${box}\x07`, "I'm ready.", "I'm ready", '\u256d\u2500\u256e', `\x1b]0;title\x1b${box}`, ''];
const commands = ['', 'qwen --model qwen3-max', 'qwen --model "my model" -i x', "qwen --model 'a' -p x", 'qwen -i "use --model gpt-4"', 'qwen -p x --model y', 'qwen --model=x', 'qwen --model " "', 'qwen --model " a " --resume x', 'qwen --model "open', 'qwen --model\uFEFFx'];

const screens = [
  '', 'No auth type is selected. Please configure an auth type (e.g. via settings or `--auth-type`) before running in non-interactive mode.', 'x\r\nMissing API key for OpenAI-compatible auth. Set the OPENAI_API_KEY environment variable.\r\n', 'Missing API key for OpenAI-compatible auth. Set the A B environment variable.', '\x1b[31mQwen OAuth credentials expired. Please use /auth to re-authenticate with qwen-oauth.\x1b[0m', "Refresh token expired or invalid. Please use '/auth' to re-authenticate.", "- Refresh token expired or invalid. Please use '/auth' to re-authenticate.",
];
const row = (text: string) => `\u2502 ${text}   \u2502`;
const terminals = [
  '', 'text only', '\u2580\u2584\u2580\u2584\nleft', [row('> first question'), row(''), '\u2726 answer one', row("I'm ready."), '> second question', '\u280b Thinking', '', '', '', '\u2726 answer two', '  more', '? for shortcuts', row('> Type your message')].join('\n'), ['\u2726 no prompt before it', 'end', '> later'].join('\n'), ['> asked', 'nothing answered'].join('\n'),
  ['YOLO  Ctrl+Y', 'workspace (/directory)', '~\\repo\\worktrees\\x', '~\\...\\x', 'no sandbox', 'branch main', 'sandbox off', 'Auto (Qwen 3)', '/model', '\u2139 Positional arguments', 'Authenticated with x', 'Tips for getting started', '1. Create QWEN.md', '2. Be specific', 'Shift+Tab to accept', 'Tip: x', 'esc to cancel', "I'm ready", 'I\u2019m ready.', `Session ID: ${ID}`, `qwen --resume ${ID}`, `gemini --resume '${ID}'`, 'Select Auth Method', '(Use arrow keys)', 'Sign in with Google', 'Use Gemini API Key', 'Vertex AI', 'Login with Qwen', 'OpenAI Compatible', 'Vertex AI is kept', 'branching out'].join('\n'),
  `${row('boxed\u00a0\uFEFF')}\n\u2502\u2502\n\u2502no space\u2502\r\n  \u2726 answer\n\n\n\n? for shortcuts\nlast`,
];

const idleDetector = (data: string) => {
  const { activity } = new QwenAdapter().runtime;
  if (activity.kind !== 'hooks_and_pty' || !activity.detectIdle) throw new Error('no idle detector');
  return activity.detectIdle(data);
};

export default {
  'qwen-session-history': { call: (text: string) => QwenSessionHistoryParser.parse(text, 'full'), inputs: each(histories) },
  'qwen-turn-usage': { call: qwenTurnUsage, inputs: each<unknown>(usages) },
  'qwen-response-text': { call: qwenFunctionResponseText, inputs: each<unknown>(responses) },
  'qwen-user-turn': { call: userTurn, inputs: each(turns) },
  'qwen-session-start': { call: QwenStatusParser.parseSessionStart, inputs: each(starts) },
  'qwen-hook-session': { call: (context: string) => new QwenAdapter().runtime.sessionId?.fromHook?.(context), inputs: each(hookContexts) },
  'qwen-output-session': { call: (output: string) => new QwenAdapter().runtime.sessionId?.fromOutput?.(output), inputs: each(outputs) },
  'qwen-idle': { call: idleDetector, inputs: each(idles) },
  'qwen-model-from-command': { call: (command: string) => new QwenAdapter().configuredModelFromCommand(command), inputs: each(commands) },
  'qwen-injection': {
    call: (spec: Parameters<QwenAdapter['getInjectionSequence']>[0]) => new QwenAdapter().getInjectionSequence(spec),
    inputs: each([{ model: 'm x', modelChanged: true, effort: 'low', effortChanged: true }, { model: 'm', modelChanged: false, effort: 'low', effortChanged: false }, { model: null, modelChanged: true, effort: '', effortChanged: true }, { model: '', modelChanged: true, effort: null, effortChanged: false }]),
  },
  'qwen-startup': { platform: 'linux' as const, files: () => ({}), call: (text: string) => inApp(() => new QwenAdapter().identifyUserSetupFailure(text)), inputs: each(screens) },
  'qwen-cleanup': { call: cleanQwenTranscript, inputs: each(terminals) },
  'qwen-slug': {
    call: qwenProjectSlug,
    inputs: ['/home/dev/My App', 'C:\\Users\\dev\\My.App_1', '/caf\u00e9/\u{1F680}x', '', '/\u0130\u212A'].flatMap((cwd): [string, NodeJS.Platform][] => [[cwd, 'linux'], [cwd, 'win32'], [cwd, 'darwin']]),
  },
  'qwen-versions': { call: (version: string | null) => [supportsMcpConfigFlag(version), supportsAutoApprovalMode(version)], inputs: each([null, '', 'x', '0.15.9', '0.16.0', 'v0.16', ' 0.17.1-nightly ', '1.0.0', '0.9', '00.016', '01.2', 'qwen 0.15.1', '0', '0.16x', '\uFEFF0.15.0']) },
  'qwen-accounts': { call: () => ({ keys: QWEN_ACCOUNT_SUPPORT.keyEnvVars, overriding: QWEN_ACCOUNT_SUPPORT.overridingCredentialEnvVars, file: QWEN_ACCOUNT_SUPPORT.envFileVar ?? null }), inputs: [[]] as [][] },
  'qwen-facts': {
    call: () => {
      const adapter = new QwenAdapter();
      const { runtime } = adapter;
      return {
        name: adapter.name, displayName: adapter.displayName, sessionType: adapter.sessionType, processNames: adapter.processNames, reportsCompaction: adapter.reportsCompaction, supportsCallerSessionId: adapter.supportsCallerSessionId, resumePromptDelivery: adapter.resumePromptDelivery, kangenticMcp: adapter.kangenticMcp,
        backgroundCommands: adapter.backgroundCommands, supportsWslCli: adapter.supportsWslCli, remoteCliName: adapter.remoteCliName, remoteFiles: adapter.remoteFiles(), permissions: adapter.permissions, defaultPermission: adapter.defaultPermission, fileChangeTools: adapter.fileChangeTools, answerCapabilities: adapter.answerCapabilities,
        exitSequence: adapter.getExitSequence(), canEscalate: adapter.canEscalateOnVerificationFailure(), firstOutput: ['', 'x', 'a\x1b[?25lb'].map((data) => adapter.detectFirstOutput(data)), template: adapter.interpolateTemplate('{{name}} - {{unknown}} - {{name}}', { name: 'test' }),
        scopesTranscriptReadsByTime: adapter.scopesTranscriptReadsByTime, subagentSpawnToolName: adapter.subagentSpawnToolName, reportsTurnEnd: runtime.reportsTurnEnd, activity: runtime.activity.kind, statusIsFullRewrite: runtime.statusFile?.isFullRewrite, historyIsFullRewrite: runtime.sessionHistory?.isFullRewrite, followsSessionStartMoves: runtime.sessionId?.followsSessionStartMoves,
      };
    },
    inputs: [[]] as [][],
  },
};
