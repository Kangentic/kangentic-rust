import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

import pluginEvents from '../../../../../../../tests/fixtures/kilo-plugin-events-7.8.40.json';
import resumeMissing from '../../../../../../../tests/fixtures/kilo-7.8.40-resume-missing.txt';
import emptyFolder from '../../../../../../../tests/fixtures/kilo-serve/file-list-empty.json';
import health from '../../../../../../../tests/fixtures/kilo-serve/global-health.json';
import sessionCreated from '../../../../../../../tests/fixtures/kilo-serve/session-created.json';

import { buildKiloCommand, buildKiloEnv } from '../../../../../../../src/main/agent/adapters/kilo/command-builder';
import { KiloDetector } from '../../../../../../../src/main/agent/adapters/kilo/detector';
import { parseKiloEvent, parseKiloSessionStart } from '../../../../../../../src/main/agent/adapters/kilo/event-parser';
import { KiloAdapter, kiloAnswerArgs, kiloAnswerEnv } from '../../../../../../../src/main/agent/adapters/kilo/kilo-adapter';
import { kiloAuthPath, kiloDataDirectory, kiloDbPath } from '../../../../../../../src/main/agent/adapters/kilo/paths';
import { abandonKiloServerSession, createKiloServerSession, kiloAuthHeaders, kiloServerTarget, probeKiloServer } from '../../../../../../../src/main/agent/adapters/kilo/remote-client';
import { isKiloSessionId } from '../../../../../../../src/main/agent/adapters/kilo/session-id';
import { describeKiloStartupFailure, kiloNamesMissingConversation } from '../../../../../../../src/main/agent/adapters/kilo/startup-failure';
import { cleanKiloTranscript } from '../../../../../../../src/main/agent/adapters/kilo/transcript-cleanup';
import { kiloSupportsAutoApprove, kiloVersionParts } from '../../../../../../../src/main/agent/adapters/kilo/version';
import { resolvePluginScript } from '../../../../../../../src/main/agent/shared/bridge-utils';
import type { FreshLaunch, SpawnCommandOptions } from '../../../../../../../src/main/agent/agent-adapter';
import type { KangenticMcpServer } from '../../../../../../../src/main/agent/shared/kangentic-mcp-server';
import type { AgentExecutionServerAuth, PermissionMode, ResolvedExecutionTarget } from '../../../../../../../src/shared/types';

const ones = <Value>(values: Value[]): [Value][] => values.map((value) => [value]);
const json = (value: unknown) => JSON.stringify(value);
const SESSION = 'ses_f19901e1fffekSE4Do8fuQuTEb';

const eventLines = [
  // The plugin cuts a long text, and here in the middle of an emoji. A space JSON does not know makes a line no JSON.
  '{"ts":1,"type":"prompt","detail":"half \\ud83d"}', ...['\ufeff', '\u00a0'].map((space) => `${space}{"ts":1,"type":"idle"}`), ' {"ts":1,"type":"idle"}\t\r',
  ...Object.values(pluginEvents as Record<string, unknown>).filter((lines): lines is unknown[] => Array.isArray(lines)).flat().map(json),
  '', '{"ts":1,"type":"idle"', 'null', '[]', '5', '"x"', '{"ts":1,"type":"prompt"}\r', json({ ts: 1, type: 'prompt', agent: 'plan' }), json({ ts: 1, type: 'prompt', agent: 'code', detail: 'é🚀' }), json({ ts: 1, type: 'prompt', agent: '' }), json({ ts: 1, type: 'prompt', agent: 5 }), json({ ts: 1, type: 'tool_start', tool: 'bash', agent: 'plan' }),
  ...['continue', 'newSession', 'keepRefining'].map((answer) => json({ ts: 1.5, type: 'notification', detail: 'question.replied', toolId: 'q1', questionKey: 'plan.followup.question', answerKey: `plan.followup.answer.${answer}` })),
  json({ ts: 1, type: 'notification', detail: 'question.replied', questionKey: 'other.question', answerKey: 'plan.followup.answer.continue' }), json({ ts: 1, type: 'notification', detail: 'question.asked', questionKey: 'plan.followup.question', answerKey: 'plan.followup.answer.continue' }),
  json({ ts: 1, type: 'notification', detail: 'question.replied', questionKey: 'plan.followup.question' }), json({ ts: 1, type: 'idle', detail: 'permission', waitKind: 'question', questionKey: 'plan.followup.question' }), json({ ts: 1, type: 'idle', detail: 'permission', waitKind: 'question' }), json({ ts: 1, type: 'idle', questionKey: 'plan.followup.question' }),
];
const contexts = [json({ sessionID: SESSION }), json({ session_id: SESSION }), json({ sessionID: null, session_id: SESSION }), json({ sessionID: '', session_id: SESSION }), json({ sessionID: 'not-a-kilo-id' }), json({ sessionID: `../${SESSION}` }), json({ sessionID: 12345678 }), '{}', 'null', '[]', '"x"', '', 'not json'];
const sessionIds = [`ses_${'a'.repeat(8)}`, SESSION, `ses_${'Z9'.repeat(32)}`, `abc_${SESSION.slice(4)}`, SESSION.slice(4), `ses_${'a'.repeat(7)}`, `ses_${'a'.repeat(65)}`, 'ses_abc-defgh12345', 'ses_abcdefgh 12345', 'ses_abcdefgh12345\n', '', 'ses_éééééééé'];
const MISS = `Error: Session not found: ${SESSION}`;
const endings = [resumeMissing.replaceAll('\r\n', '\n'), '', MISS, `\x1b[31m${MISS}\x1b[0m\r\n`, `> ${MISS}`, `${MISS}.`, 'Error: Session not found: ses_short', `${MISS}\n${'later\n'.repeat(11)}`, `${MISS}\n${'later\n'.repeat(12)}`, `Error: Session not found: ses_aaaaaaaaaaaa\n${MISS}`];
const versions = [null, '', ' ', 'dev', '7', 'v7', '7.8', '7.8.39', '7.8.40', 'v7.8.40', 'kilo 7.8.40', 'KILO  v7.10.0\n', '7.9', '7.8.100', '6.99.99', '10.0.0', '8', '7.8.40-beta', '7.x', '7beta', 'kilocode 7.8.40', '7..5', '99999999999999999999999.1'];

const PROMPT = 'Fix the "broken" test\r\nit\'s 100% $HOME `x` é🚀\\';
const MODES = ['plan', 'dontAsk', 'default', 'acceptEdits', 'auto', 'bypassPermissions', 'someRetiredMode'] as PermissionMode[];
const basic = { url: 'http://10.0.0.5:4096/', auth: { kind: 'basic', username: ' ', password: 'server-secret' }, workingDirectory: '/srv/my project' } as ResolvedExecutionTarget;
const named = { ...basic, url: 'https://kilo.example.com', auth: { kind: 'basic', username: ' me é ', password: 'x' }, workingDirectory: ' /srv/é ' } as ResolvedExecutionTarget;
const open = { ...basic, auth: { kind: 'none' }, workingDirectory: null } as unknown as ResolvedExecutionTarget;
const odd = { ...basic, url: 'http://10.0.0.5:4096/base?x=1', auth: { kind: 'basic', username: 'kilo', password: '' }, workingDirectory: '' } as ResolvedExecutionTarget;
const bearer = { ...basic, auth: { kind: 'bearer-env', envVarName: 'TOKEN' }, workingDirectory: '  ' } as unknown as ResolvedExecutionTarget;
const mcp = { mcpServerEnabled: true, mcpServerUrl: 'http://127.0.0.1:4100/mcp/project/session', mcpServerToken: 'token-7d20' };

type Options = Partial<SpawnCommandOptions>;
const launch = (options: Options, version: string | null, failure: string | null) => {
  const whole = { taskId: 'task-1', ...options } as SpawnCommandOptions;
  const script = resolvePluginScript('opencode', 'kangentic-activity');
  fs.mkdirSync(path.dirname(script), { recursive: true });
  fs.writeFileSync(script, '');
  let command: unknown;
  try { command = buildKiloCommand(whole, version, failure); } catch (thrown) { command = { error: (thrown as Error).message }; }
  try {
    return { command, env: JSON.parse(json(buildKiloEnv(whole)).replaceAll(pathToFileURL(script).href, 'PLUGIN')) as unknown };
  } finally { fs.rmSync(script); }
};
const launches = (agentPath: string): [Options, string | null, string | null][] => {
  const base = { agentPath, cwd: '/projects/my-app', shell: 'bash', permissionMode: 'acceptEdits', eventsOutputPath: '/sessions/s1/events.jsonl' } as Options;
  const on = (options: Options, version: string | null = '7.8.40', failure: string | null = null): [Options, string | null, string | null] => [{ ...base, ...options }, version, failure];
  return [
    ...[undefined, '', 'bash', 'fish', 'nu', 'powershell', 'cmd', 'wsl.exe -d Ubuntu'].map((shell) => on({ shell, prompt: PROMPT, model: ' kilo/anthropic/my model ', permissionMode: 'plan' })),
    ...MODES.flatMap((permissionMode) => [on({ permissionMode, prompt: 'go' }), on({ permissionMode, resume: true, sessionId: SESSION, prompt: 'dropped', model: 'p/m' }), on({ permissionMode, resume: true, sessionId: SESSION, keepSessionPermissionMode: true }), on({ permissionMode, readOnly: true, prompt: 'go', ...mcp })]),
    ...[null, '7.8.39', '7.10.0'].map((version) => on({ permissionMode: 'bypassPermissions' }, version)),
    on({ resume: true, prompt: 'go', keepSessionPermissionMode: true }), on({ resume: true, sessionId: '', prompt: 'go' }), on({ sessionId: SESSION, prompt: 'go' }), on({ prompt: '', model: '  ' }), on({ readOnly: true, resume: true, sessionId: SESSION, keepSessionPermissionMode: true, permissionMode: 'bypassPermissions' }),
    on(mcp), on({ ...mcp, mcpServerEnabled: undefined }), on({ ...mcp, mcpServerUrl: '' }), on({ ...mcp, mcpServerToken: undefined }), on({ eventsOutputPath: undefined }), on({ eventsOutputPath: '', ...mcp }), on({ eventsOutputPath: undefined, readOnly: true }),
    ...[basic, named, open, odd, bearer].flatMap((executionTarget) => [on({ executionTarget, sessionId: 'ses x', resume: true, prompt: 'go', model: 'p/m', permissionMode: 'bypassPermissions', ...mcp }), on({ executionTarget, sessionId: '' }, null), on({ executionTarget }, null, 'The server said no.')]),
  ];
};

/** An answer of a server: a status and a body, or why there is none. */
type Answer = [number, string] | 'down' | 'slow';
const served = (answers: Answer[]) => {
  const left = [...answers];
  const asked: unknown[] = [];
  const answer = (async (url: string, init: RequestInit) => {
    asked.push({ method: init.method, url, headers: init.headers, body: init.body ?? null });
    const next = left.shift();
    if (!next) throw new Error('no answer is left');
    if (next === 'down') throw new TypeError('fetch failed');
    if (next === 'slow') throw new DOMException('The operation was aborted due to timeout', 'TimeoutError');
    return new Response(next[0] === 204 ? null : next[1], { status: next[0] });
  }) as unknown as typeof fetch;
  return { asked, answer, left };
};
const found: Answer = [200, json(emptyFolder)];
const made: Answer = [200, json(sessionCreated)];
const started: Answer = [204, ''];
const plan: FreshLaunch = { permissionMode: 'plan', prompt: ' Plan the work é🚀 ' } as FreshLaunch;
const creations: [ResolvedExecutionTarget, FreshLaunch | undefined, Answer[]][] = [
  ...MODES.slice(0, 6).map((permissionMode): [ResolvedExecutionTarget, FreshLaunch, Answer[]] => [basic, { ...plan, permissionMode }, [found, made, started]]),
  [named, plan, [found, [200, '{"id":"a/b ?é"}'], started]], [open, plan, [made, [200, '']]], [odd, plan, [made, started]], [bearer, undefined, [made]],
  [basic, undefined, [found, made]], [basic, { ...plan, prompt: undefined }, [found, made]], [basic, { ...plan, prompt: ' \n' }, [found, made]],
  ...[401, 403, 404, 500].flatMap((status): [ResolvedExecutionTarget, FreshLaunch, Answer[]][] => [[basic, plan, [[status, '']]], [basic, plan, [found, [status, '{}']]], [basic, plan, [found, made, [status, '']]]]),
  ...(['down', 'slow'] as Answer[]).flatMap((failure): [ResolvedExecutionTarget, FreshLaunch, Answer[]][] => [[basic, plan, [failure]], [basic, plan, [found, failure]], [basic, plan, [found, made, failure]]]),
  ...['not json', '', 'null', '[]', '5', '{}', '{"id":""}', '{"id":5}'].map((body): [ResolvedExecutionTarget, FreshLaunch, Answer[]] => [open, plan, [[200, body]]]),
];
const auths = [basic, named, open, odd, bearer].map((target) => target.auth) as AgentExecutionServerAuth[];
const probes: [string | null, AgentExecutionServerAuth, Answer[]][] = [
  ...auths.map((auth): [string, AgentExecutionServerAuth, Answer[]] => [basic.url, auth, [[200, json(health)]]]), [null, auths[0], []], ['', auths[0], []],
  ...([[401, ''], [403, ''], [404, ''], [500, 'x'], [200, 'not json'], [200, ''], [200, 'null'], [200, '5'], [200, '{}'], [200, '{"healthy":false}'], [200, '{"healthy":0,"version":"1"}'], [200, '{"healthy":"yes"}'], [200, '{"healthy":true,"version":null}'], 'down', 'slow'] as Answer[]).map((answer): [string, AgentExecutionServerAuth, Answer[]] => ['http://10.0.0.5:4096', auths[2], [answer]]),
];

const http: KangenticMcpServer = { kind: 'http', url: 'http://127.0.0.1:4100/mcp/p', token: 'token-7d20' };
const stdio: KangenticMcpServer = { kind: 'stdio', command: 'sh', args: ['/mnt/c/run/wsl-hook.sh', 'mcp'], tokenEnv: 'KANGENTIC_MCP_TOKEN', token: 'token-7d20' };
const paths = (dataHome: string, own: string | null) => {
  process.env.XDG_DATA_HOME = dataHome;
  if (own !== null) process.env.KILO_DB = own;
  try { return [kiloDataDirectory(), kiloDbPath(), kiloAuthPath()]; } finally { delete process.env.XDG_DATA_HOME; delete process.env.KILO_DB; }
};
const own = [null, '', ' ', ':memory:', ' :memory: ', 'other.db', ' sub/../other.db ', '/elsewhere/kilo.db', 'C:\\else where\\kilo.db', '..'];

export default {
  'kilo-facts': {
    call: () => {
      const adapter = new KiloAdapter();
      const { runtime } = adapter;
      return {
        name: adapter.name, displayName: adapter.displayName, reportsCompaction: adapter.reportsCompaction, sessionType: adapter.sessionType, processNames: adapter.processNames, supportsCallerSessionId: adapter.supportsCallerSessionId,
        resumePromptDelivery: adapter.resumePromptDelivery, capturesInteractiveSessionId: adapter.capturesInteractiveSessionId, kangenticMcp: adapter.kangenticMcp, permissions: adapter.permissions, defaultPermission: adapter.defaultPermission,
        restoresPermissionModeOnResume: adapter.restoresPermissionModeOnResume, statedPermissionModeWinsOnResume: adapter.statedPermissionModeWinsOnResume, supportsReadOnlyLaunch: adapter.supportsReadOnlyLaunch,
        pastedImageNativeExtensions: adapter.pastedImageNativeExtensions, liveTelemetryUnsupported: adapter.liveTelemetryUnsupported, remoteExecutionInfo: adapter.remoteExecution.info, fileChangeTools: adapter.fileChangeTools,
        provesConversationGoneWithoutReportedPath: adapter.provesConversationGoneWithoutReportedPath, scopesTranscriptReadsByTime: adapter.scopesTranscriptReadsByTime, subagentSpawnToolName: adapter.subagentSpawnToolName, answerCapabilities: adapter.answerCapabilities,
        exitSequence: adapter.getExitSequence(), canVerifySlashSubmission: adapter.canVerifySlashSubmission(), reportsTurnEnd: runtime.reportsTurnEnd, activity: runtime.activity.kind, isFullRewrite: runtime.statusFile?.isFullRewrite,
        followsSessionStartMoves: runtime.sessionId?.followsSessionStartMoves, conversationStartsAtFirstPrompt: runtime.sessionId?.conversationStartsAtFirstPrompt, firstOutput: ['', 'x\x1b[?25l', '\x1b[?25h'].map((data) => adapter.detectFirstOutput(data)),
      };
    },
    inputs: [[]] as [][],
  },
  // The keys in alphabetical order: the port's event writes them in one order, and nothing reads that order.
  'kilo-events': { call: (line: string) => { const event = parseKiloEvent(line); return event && Object.fromEntries(Object.entries(event).sort()); }, inputs: ones(eventLines) },
  'kilo-session-ids-from-hooks': { call: (context: string) => [new KiloAdapter().runtime.sessionId?.fromHook?.(context) ?? null, parseKiloSessionStart(context)], inputs: ones(contexts) },
  'kilo-session-ids': { call: (id: string) => isKiloSessionId(id), inputs: ones(sessionIds) },
  'kilo-endings': { call: (output: string) => [describeKiloStartupFailure(output, 1), kiloNamesMissingConversation(output, SESSION), kiloNamesMissingConversation(output, 'ses_short')], inputs: ones(endings) },
  'kilo-versions': { call: (version: string | null) => [kiloVersionParts(version), kiloSupportsAutoApprove(version)], inputs: ones<string | null>(versions) },
  'kilo-detected-versions': { call: (raw: string) => (new KiloDetector() as unknown as { config: { parseVersion(text: string): string | null } }).config.parseVersion(raw), inputs: ones(['7.8.40\n', 'kilo 7.8.40', 'KiloCode\tv7.8', 'kilo', '', '7', 'dev 7.8', ' kilo 7.8', ' 7.8 (abc)', 'kilocode kilo 7.8']) },
  'kilo-launch-linux': { platform: 'linux', files: { '/kept': '' }, call: launch, inputs: launches('/opt/my apps/kilo') },
  'kilo-launch-win32': { platform: 'win32', files: { 'C:/kept': '' }, call: launch, inputs: launches('C:\\Program Files\\kilo.cmd') },
  'kilo-paths-linux': { platform: 'linux', call: paths, inputs: own.map((name): [string, string | null] => ['/data home', name]) },
  'kilo-paths-win32': { platform: 'win32', call: paths, inputs: own.map((name): [string, string | null] => ['D:\\data home', name]) },
  'kilo-auth-headers': { call: (target: ResolvedExecutionTarget) => [kiloAuthHeaders(target.auth), kiloServerTarget(target)], inputs: ones([basic, named, open, odd, bearer]) },
  'kilo-server-sessions': {
    call: async (target: ResolvedExecutionTarget, fresh: FreshLaunch | undefined, answers: Answer[]) => {
      const server = served(answers);
      return { made: await createKiloServerSession(target, fresh, server.answer), asked: server.asked, left: server.left.length };
    },
    inputs: creations,
  },
  'kilo-server-probes': {
    call: async (url: string | null, auth: AgentExecutionServerAuth, answers: Answer[]) => {
      const server = served(answers);
      return { status: await probeKiloServer({ url, auth } as Parameters<typeof probeKiloServer>[0], server.answer), asked: server.asked };
    },
    inputs: probes,
  },
  'kilo-server-abandons': {
    call: async (target: ResolvedExecutionTarget, id: string, answers: Answer[]) => {
      const server = served(answers);
      await abandonKiloServerSession(target, id, server.answer);
      return server.asked;
    },
    inputs: [[basic, SESSION, [[200, ''], [200, '']]], [named, 'a/b é', [[500, ''], [404, '']]], [odd, SESSION, [[401, ''], 'down']], [open, SESSION, ['down']], [basic, SESSION, ['slow']]] as [ResolvedExecutionTarget, string, Answer[]][],
  },
  'kilo-answer-args': { call: kiloAnswerArgs, inputs: ones<string | null>([null, '', '  ', ' kilo/a/b ', 'my model']) },
  'kilo-answer-env': { call: kiloAnswerEnv, inputs: ones<KangenticMcpServer | null>([null, http, stdio]) },
  'kilo-cleanup': { call: cleanKiloTranscript, inputs: ones(['', 'hello\n\n\n\nworld\n', '\x1b[31mred\x1b[0m\r\nplain']) },
};
