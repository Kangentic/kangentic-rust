import { CURSOR_KANGENTIC_BRIDGE_MCP_ENTRY, CURSOR_KANGENTIC_MCP_ENTRY, removeCursorChat, writeCursorAnswerWorkspace } from '../../../../../../../src/main/agent/adapters/cursor/answer-workspace';
import { resetCursorCapabilityCacheForTests } from '../../../../../../../src/main/agent/adapters/cursor/capability-discovery';
import { CursorAdapter } from '../../../../../../../src/main/agent/adapters/cursor/cursor-adapter';
import { removeCursorProjectHooks, writeCursorProjectHooks } from '../../../../../../../src/main/agent/adapters/cursor/hook-config';
import { cursorProjectMcpConfigProblem, removeCursorProjectMcpConfig, writeCursorProjectMcpConfig } from '../../../../../../../src/main/agent/adapters/cursor/project-mcp-config';
import { cursorTranscriptFilePath, locateCursorTranscriptFile, resolveCursorTranscriptReadPath } from '../../../../../../../src/main/agent/adapters/cursor/session-paths';
import { cursorTimestampBefore, parseCursorTranscript, readCursorTranscriptPage } from '../../../../../../../src/main/agent/adapters/cursor/transcript-parser';
import type { AnswerFromContextOptions, SpawnCommandOptions, TranscriptPageReadRequest } from '../../../../../../../src/main/agent/agent-adapter';
import type { AnswerStreamEvent } from '../../../../../../../src/main/agent/shared/cli-answer';
import { toStoredCliTarget, type CliPlace } from '../../../../../../../src/main/agent/shared/cli-target';
import { setParseWindowBytesForTests } from '../../../../../../../src/main/agent/shared/transcript-truncation';
import type { SessionContext } from '../../../../../../../src/shared/types';
import capturedLog from '../../../../../../../tests/fixtures/cursor-agent-transcript.jsonl';
import { besideDistro, each, homeOf, linux, logging, memory, on, ssh, windows, withCli, withPrograms, wsl, type Answer, type Printed, type Request } from '../../../copilot/fixtures/record/computer';
import { hooked } from '../../../copilot/fixtures/record/hook-programs';
import { inCapabilityOrder, inEntryOrder } from '../../../copilot/fixtures/record/plain';

const NOW = '2026-01-01T00:00:00.000Z';
const ID = '11111111-2222-4333-8444-555555555555';
const line = (value: unknown) => `${JSON.stringify(value)}\n`;
const pretty = (value: unknown) => JSON.stringify(value, null, 2);

const REPORTED = '/reported/x.jsonl';
const conversationAt = (projects: string, slug: string, id: string) => `${projects}/.cursor/projects/${slug}/agent-transcripts/${id}/${id}.jsonl`;
const placed = { [conversationAt('/home/dev', 'p-shop', 'a')]: '', [conversationAt('C:/Users/dev', 'C-p-shop', 'a')]: '', [conversationAt('//wsl.localhost/Ubuntu/home/dev', 'mnt-c-p-shop', 'a')]: '', [conversationAt('C:/hosts/host-1/home', 'home-dev-shop-x', 'a')]: '', [REPORTED]: '' };
const locate = on(async (cwd: string, place: CliPlace | null, id: string, reported: string | null) => [cursorTranscriptFilePath(cwd, id, place), await locateCursorTranscriptFile(id, cwd, place, reported), await resolveCursorTranscriptReadPath(id, cwd, place, reported)]);
type Locate = Parameters<typeof locate>;
const reports: [string, string | null][] = [['a', null], ['a', REPORTED], ['b', REPORTED], ['b', '/reported/none.jsonl'], ['b', ''], ['b', null]];
const locations = (places: [string, CliPlace | null][]) => places.flatMap(([cwd, place]) => reports.map(([id, reported]): Locate => [cwd, place, id, reported]));
const onHost = on((place: CliPlace, cwd: string) => new CursorAdapter().remoteTranscriptFiles({ agentSessionId: 'a', cwd, cliTarget: toStoredCliTarget(place) as NonNullable<ReturnType<typeof toStoredCliTarget>> }));

// The command and the variables of a launch, and with them the project's files.
const options = (more: Partial<SpawnCommandOptions>): SpawnCommandOptions => ({ agentPath: '/usr/bin/cursor-agent', taskId: 't', cwd: '/p', permissionMode: 'default', ...more }) as SpawnCommandOptions;
const elsewhere = (place: CliPlace | null): Partial<SpawnCommandOptions> => (place ? { cliTarget: { ...place, linuxCliPath: '/home/dev/my bin/cursor-agent' } as SpawnCommandOptions['cliTarget'] } : {});
const build = on((given: Partial<SpawnCommandOptions>, place: CliPlace | null) => hooked(() => logging(() => {
  const adapter = new CursorAdapter();
  const all = options({ ...given, ...elsewhere(place) });
  return { command: adapter.buildCommand(all), env: adapter.buildEnv(all), reportsId: adapter.reportsLaunchSessionId(all) };
})));
type Build = Parameters<typeof build>;
const MODES = ['default', 'acceptEdits', 'plan', 'bypassPermissions', 'dontAsk', 'auto'] as const;
const launches: Partial<SpawnCommandOptions>[] = [
  ...MODES.flatMap((permissionMode): Partial<SpawnCommandOptions>[] => [{ permissionMode }, { permissionMode, prompt: 'go' }, { permissionMode, prompt: 'go', nonInteractive: true, model: 'gpt-5' }, { permissionMode, sessionId: ID, resume: true, prompt: 'never given', model: 'gpt-5' }]),
  { permissionMode: 'plan', nonInteractive: true, prompt: ' \n ' }, { sessionId: ID, prompt: 'go' }, { sessionId: 'a b', resume: true }, { sessionId: '', resume: true, prompt: 'go' }, { model: ' gpt-5 ' }, { model: '  ' }, { model: 'a b' }, { agentPath: "C:\\Program Files\\it's\\cursor-agent.cmd" },
];
const shells = [undefined, '', 'bash', 'powershell', 'cmd', 'fish', 'nu', 'C:\\Program Files\\Git\\bin\\bash.exe', 'wsl -d Ubuntu'];
const quotings: Partial<SpawnCommandOptions>[] = [{ prompt: 'Fix the "login" page\nand `this` $HOME 100% it\'s \\ done!', permissionMode: 'bypassPermissions', model: 'a b' }, { prompt: 'plain', sessionId: ID }];
const builds: Build[] = [...launches.map((given): Build => [given, null]), ...quotings.flatMap((given) => shells.map((shell): Build => [shell === undefined ? given : { ...given, shell }, null]))];

const paths = { eventsOutputPath: '/p/.kangentic/sessions/r9/events.jsonl' };
const server = { mcpServerEnabled: true, mcpServerUrl: 'http://127.0.0.1:4100/mcp/p/s', mcpServerToken: 'secret' };
const sessions: Partial<SpawnCommandOptions>[] = [
  paths, { ...paths, ...server }, { ...paths, ...server, mcpServerEnabled: undefined, prompt: 'go' }, { ...paths, ...server, mcpServerEnabled: false }, { ...paths, ...server, mcpServerToken: '' }, server, { ...paths, ...server, permissionMode: 'bypassPermissions', prompt: 'go' }, { ...paths, ...server, permissionMode: 'bypassPermissions', sessionId: ID, resume: true }, { eventsOutputPath: '' },
];
const inside = (given: Partial<SpawnCommandOptions>): Partial<SpawnCommandOptions> => Object.fromEntries(Object.entries({ cwd: '/p', shell: 'bash', ...given }).map(([name, value]) => [name, typeof value === 'string' && value.startsWith('/p') ? `C:\\shop${value.slice(2).replaceAll('/', '\\')}` : value]));
const mirrored = (place: CliPlace): CliPlace => (place.kind === 'wsl' ? { ...place, facts: { ...place.facts, networkingMode: 'mirrored' } } : place);
const repository = { '/p/.git/HEAD': 'x', 'C:/shop/.git/HEAD': 'x' };

// The files of a project, in every state the app may find them in.
const oldHook = { command: 'node "C:/app/event-bridge.js" "C:/x/.kangentic/sessions/1/events.jsonl" tool_start tool:tool_name', timeout: 10 };
const oldScript = { command: 'if [ -n "$KANGENTIC_EVENTS_PATH_INTERACTIVE" ]; then sh \'/mnt/c/shop/.kangentic/cursor-wsl-hook.sh\' event idle || true; fi' };
const namesake = { command: 'node "C:/mine/event-bridge.js" x' };
const mine = { command: './mine.sh', matcher: 'Shell' };
const hookFiles: (string | null)[] = [
  null, '', 'no json', '{ // mine\n "hooks": {} }', 'null', '[]', '5', '{}', '{"version":1}', pretty({ version: 1, hooks: [] }), pretty({ version: 1, hooks: '' }), pretty({ hooks: null }), pretty({ hooks: { stop: 'text' } }), pretty({ hooks: { stop: {} } }), pretty({ hooks: {} }),
  pretty({ version: 1, hooks: { stop: [mine], afterFileEdit: [mine] } }), pretty({ hooks: { stop: [mine, oldHook], preToolUse: [oldHook] }, theme: 'x' }), pretty({ version: 2, hooks: { stop: [oldHook], other: [oldScript] } }), pretty({ hooks: { stop: [], other: [oldHook], preToolUse: [namesake, 'text', null, [oldHook], { command: 5 }, { bash: oldHook.command }] }, last: 1 }), pretty({ hooks: { stop: [oldHook] } }), '{"10":1,"b":2,"1":3,"n":1e21,"hooks":{"stop":[{"command":"\\u00e9"}]}}',
];
const mcpFiles: (string | null)[] = [
  null, '', 'no json', '{ // mine\n "mcpServers": {} }', 'null', '[]', '5', '{}', pretty({ mcpServers: [] }), pretty({ mcpServers: 'x' }), pretty({ mcpServers: null, a: 1 }), pretty({ mcpServers: {} }), pretty({ mcpServers: { mine: { url: 'x' } }, theme: 'x' }), pretty({ theme: 'x', mcpServers: { kangentic: { url: 'old' }, mine: {} } }),
  line({ mcpServers: { kangentic: CURSOR_KANGENTIC_MCP_ENTRY } }), pretty({ mcpServers: { kangentic: CURSOR_KANGENTIC_BRIDGE_MCP_ENTRY } }), pretty({ mcpServers: { kangentic: { headers: CURSOR_KANGENTIC_MCP_ENTRY.headers, url: CURSOR_KANGENTIC_MCP_ENTRY.url } }, last: 1 }), pretty({ mcpServers: { kangentic: null } }),
];
type Steps = ('write' | 'bridge' | 'remove' | 'problem')[];
const mcpFile = on((_text: string | null, steps: Steps) => logging(() => steps.map((step) => {
  if (step === 'remove') return removeCursorProjectMcpConfig('/p') ?? null;
  if (step === 'problem') return [cursorProjectMcpConfigProblem('/p'), new CursorAdapter().kangenticMcpBlockedReason('/p')];
  return writeCursorProjectMcpConfig('/p', step === 'bridge' ? CURSOR_KANGENTIC_BRIDGE_MCP_ENTRY : undefined);
})));
const hookFile = on((_text: string | null, steps: Steps) => hooked(() => logging(() => steps.map((step) => (step === 'remove' ? removeCursorProjectHooks('/p') ?? null : writeCursorProjectHooks('/p'))))));
const projectFile = (name: string) => (text: string | null): Record<string, string> => ({ '/p/.git/HEAD': 'x', ...(text === null ? {} : { [`/p/.cursor/${name}`]: text }) });
const inSteps = (texts: (string | null)[], all: Steps[]) => texts.flatMap((text) => all.map((steps): [string | null, Steps] => [text, steps]));

// Starts sessions and ends them as the app does: `one@/p`, `one@/p!` for a run that prints, and `-one@/p` or `-@/p` for the end.
const ending = on((_hooks: string | null, steps: string[]) => hooked(() => logging(() => {
  const adapter = new CursorAdapter();
  return steps.map((step) => {
    const [id, cwd] = step.replace(/^-/, '').replace(/!$/, '').split('@');
    if (step.startsWith('-')) adapter.removeHooks(cwd, id || undefined);
    else adapter.buildCommand(options({ cwd, ptySessionId: id, ...server, eventsOutputPath: `/p/.kangentic/sessions/${id}/events.jsonl`, ...(step.endsWith('!') ? { permissionMode: 'bypassPermissions', prompt: 'go' } : {}) }));
    return ['hooks.json', 'mcp.json'].map((name) => memory().files.has(`${cwd.replace(/\/$/, '')}/.cursor/${name}`));
  });
})));

// A conversation, read whole and in pages.
const clocked = (clock: string, text: string) => `<timestamp>${clock}</timestamp>\n<user_query>\n${text}\n</user_query>`;
const user = (content: unknown) => line({ role: 'user', message: { content } });
const typed = (text: string) => user([{ type: 'text', text }]);
const reply = (content: unknown) => line({ role: 'assistant', message: { content } });
const conversation = [
  reply('Before any clock.'), typed('no clock yet'), typed(clocked('Thursday, Jan 1, 2026, 9:00 AM (UTC+0)', 'Hello \u6f22')), reply([{ type: 'text', text: ' Hi. ' }, { type: 'tool_use', name: 'Read', input: { path: 'a', n: [1, null, 1.0], 2: 'b', 1: 'a' } }, { type: 'tool_use', name: 'Glob', id: 'call-1' }, { type: 'tool_use', name: 'Grep', id: '', input: null }, { type: 'tool_use', name: '' }, { type: 'text', text: ' ' }, { type: 'other' }, null, 'x']),
  typed('<available_subagent_types>\n- x\n</available_subagent_types>'), typed('no clock here'), reply(' text '), reply(''), reply([]), reply(5), user('a plain text'), user([{ type: 'text', text: 'one' }, { type: 'image' }, { type: 'text', text: 'two' }]), user(5), '\n', 'no json\n', '[1]\n', 'null\n', line({ role: 'user' }), line({ role: 'user', message: 'x' }), line({ role: 'system', message: { content: 'x' } }), line({ type: 'turn_ended' }),
  typed(clocked('Thursday, Jan 1, 1960, 9:00 AM (UTC+0)', 'an old clock')), typed(clocked('no clock', 'a bad clock')), typed(clocked('Thursday, Jan 1, 2026, 10:30 AM (UTC-5)', 'Later')), reply('Half \ud83d'), reply('The end.'),
].join('');
const FILE = '/s/a.jsonl';
const oneFile = (text: string | null): Record<string, string> => (text === null ? { '/s/x': '' } : { [FILE]: text });
const texts = [null, '', '\n', conversation, conversation.replaceAll('\n', '\r\n'), conversation.slice(0, -9), capturedLog];
const whole = on(async (_text: string | null, windowBytes: number | null) => {
  setParseWindowBytesForTests(windowBytes ?? undefined);
  try {
    const { entries, sourcePath } = await parseCursorTranscript('c-1', FILE);
    return { entries: entries.map(inEntryOrder), sourcePath };
  } finally {
    setParseWindowBytesForTests();
  }
});
const inPages = on(async (_text: string | null, requests: TranscriptPageReadRequest[]) => {
  const pages = [];
  for (const request of requests) pages.push(await readCursorTranscriptPage('c-1', FILE, request));
  return pages;
});
const size = Buffer.byteLength(conversation);
const requests: TranscriptPageReadRequest[] = [
  { direction: 'before', cursor: `j:${size}`, maxBytes: 600 }, { direction: 'before', cursor: `j:${size - 200}`, maxBytes: 400 }, { direction: 'after', cursor: 'j:0', maxBytes: 600 }, { direction: 'around', position: Math.floor(size / 2), maxBytes: 600 }, { direction: 'around', maxBytes: 600 }, { direction: 'after', cursor: 'x', maxBytes: 600 }, { direction: 'after', cursor: 'j:0', maxBytes: 1_000_000 },
];
/** A line the app put before the first words has a clock of its own, which is not the one the user typed at. */
const injected = typed(clocked('Thursday, Jan 1, 2026, 9:00 AM (UTC+0)', 'Hello')) + typed('<timestamp>Thursday, Jan 1, 2026, 11:00 AM (UTC+0)</timestamp>\n<available_subagent_types>\n- x\n</available_subagent_types>') + reply('Hi');
const before = on((_text: string | null, places: number[]) => places.map((place) => cursorTimestampBefore(FILE, place)));

// What the CLI says about itself. `calls` are paths, with `!` for one that is asked again.
const HELP = '  --model <model>           Model to use (e.g., gpt-5, sonnet-4)\n  --list-models             List available models and exit\n';
const MODELS = 'Available models\n\nauto - Auto (default)\ngpt-5.3-codex-high - Codex 5.3 High\ncomposer-2.5 - Composer 2.5 (current)\ncursor-grok-4.5-high - Cursor Grok 4.5 High\nclaude-fable-5-high - Claude Fable 5 1M (NO ZDR)\n\nTip: use --model <id> to switch.\n';
interface Said { help: Answer; models: Answer; about?: Answer; chat?: Answer }
const cursorSays = (said: Said) => (request: Request): Answer => {
  const run = request.command ?? (request.args ?? []).join(' ');
  if (run.includes('--list-models')) return said.models;
  if (run.includes(' about ') || run.startsWith('about ')) return said.about ?? { missing: true };
  return (run.includes('create-chat') ? said.chat : said.help) ?? { missing: true };
};
const plainly = <Value>(value: Value): Value => JSON.parse(JSON.stringify(value)) as Value;
const beside = <Result>(said: Said, work: () => Promise<Result>, answers?: () => boolean) => (process.platform === 'win32' ? besideDistro(work, cursorSays(said), answers).then(({ result, asked }) => ({ result, asked })) : withPrograms(cursorSays(said), work));
/** The distro cannot be reached for the first `failing` calls. */
const discover = on((said: Said, calls: string[], failing?: number) => {
  resetCursorCapabilityCacheForTests();
  const answers: unknown[] = [];
  return beside(said, async () => {
    const adapter = new CursorAdapter();
    for (const call of calls) answers.push(inCapabilityOrder(plainly(await adapter.discoverCapabilities(call.replace(/!$/, ''), call.endsWith('!')))));
    return answers;
  }, () => answers.length >= (failing ?? 0));
});
type Discover = Parameters<typeof discover>;
const inUbuntu = '\\\\wsl.localhost\\Ubuntu\\usr\\bin\\cursor-agent';
const known: Said = { help: { stdout: HELP }, models: { stdout: MODELS } };
const failed: Answer = { exitCode: 1, stderr: 'signed out' };
const discoveries = (cli: string, other: string): Discover[] => [
  [known, [cli]], [known, [cli, cli]], [known, [cli, `${cli}!`, cli]], [known, [cli, other, cli]], [{ help: { missing: true }, models: failed }, [cli, cli, `${cli}!`]], [{ help: failed, models: failed }, [cli]], [{ help: { timedOut: true }, models: failed }, [cli]], [{ help: { stdout: HELP }, models: failed }, [cli]], [{ help: { stdout: HELP }, models: { stdout: 'none' } }, [cli]],
  [{ help: { stdout: '', stderr: '--model x' }, models: { stdout: 'a - (default)\n' } }, [cli]], [{ help: { stdout: '--list-models\n --models' }, models: { stdout: MODELS } }, [cli]], [{ help: { stdout: '--model 5' }, models: { stdout: MODELS } }, [cli]],
];

/** All that goes by the list of models, once there is one. */
const named = on((lists: boolean, name: string) => {
  resetCursorCapabilityCacheForTests();
  return withPrograms(cursorSays(known), async () => {
    const adapter = new CursorAdapter();
    if (lists) await adapter.discoverCapabilities('/usr/bin/cursor-agent');
    return { command: adapter.buildCommand(options({ model: name })), typed: adapter.getInjectionSequence({ modelChanged: true, model: name, effortChanged: true, effort: 'high' }), configured: adapter.configuredModelFromCommand(`cursor-agent --model "${name}"`), shown: adapter.usageFromOutput(line({ type: 'system', subtype: 'init', model: name })) };
  }).then(({ result }) => result);
});
const names = ['auto', 'Auto', 'composer 2.5', ' Composer   2.5 ', 'grok-4.5-high', 'Grok 4.5 High', 'high', 'claude_fable_5_high', 'unknown', ' ', 'gpt-5.3-codex-high'];

/** Until nothing is left to do. */
const settled = async () => { for (let turn = 0; turn < 20; turn += 1) await new Promise((resolve) => { setImmediate(resolve); }); };
const attach = on((given: Partial<SpawnCommandOptions>, place: CliPlace | null, about: Answer, more: { takingBack?: boolean; disposes?: boolean; lists?: boolean }) => {
  resetCursorCapabilityCacheForTests();
  return beside({ ...known, about }, async () => {
    const adapter = new CursorAdapter();
    if (more.lists) await adapter.discoverCapabilities('/usr/bin/cursor-agent');
    adapter.buildCommand(options({ ptySessionId: 's', ...given, ...elsewhere(place) }));
    const applied: unknown[] = [];
    const attachment = adapter.attachSession({ sessionId: 's', takingBack: more.takingBack, applyUsage: (usage: unknown) => { applied.push(usage); } } as unknown as SessionContext);
    if (more.disposes) attachment.dispose();
    await settled();
    return applied;
  });
});
type Attach = Parameters<typeof attach>;
const saidAuto: Answer = { stdout: '{"model":"Composer 2.5","version":"1"}' };
const attached: Attach[] = [
  [{}, null, saidAuto, {}], [{}, null, saidAuto, { lists: true }], [{ model: 'gpt-5' }, null, saidAuto, {}], [{ model: 'gpt-5', sessionId: ID, resume: true }, null, saidAuto, {}], [{}, null, saidAuto, { takingBack: true }], [{}, null, saidAuto, { disposes: true }],
  ...[failed, { stdout: 'no json' }, { stdout: 'null' }, { stdout: '{}' }, { stdout: '{"model":""}' }, { stdout: '{"model":5}' }].map((about): Attach => [{}, null, about, {}]),
];

/** A host runs what it is asked to, and answers with the id of the chat. */
const connected = (place: CliPlace | null, chat: Answer, onHost: unknown[]): CliPlace | null => (place?.kind === 'ssh'
  ? { ...place, files: { runCommand: async (request: unknown) => { onHost.push(request); return { code: 0, stdout: 'stdout' in chat ? chat.stdout : '', stderr: '', timedOut: false }; } } } as unknown as CliPlace
  : place);
const createChat = on((chat: Answer, cliPath: string, place: CliPlace | null) => beside({ ...known, chat }, () => logging(async () => {
  const onHost: unknown[] = [];
  const { outcome, ...rest } = await new CursorAdapter().createSessionId(cliPath, '/p', connected(place, chat, onHost));
  return { outcome, ...rest, ...(place?.kind === 'ssh' ? { onHost } : {}) };
})));
type Chat = Parameters<typeof createChat>;
const chats: Answer[] = [{ stdout: `${ID}\n` }, { stdout: 'Created.\n0BE67127-E43C-49CA-959B-5EC0742AB328\r\nBye\n' }, { stdout: `${ID.replaceAll('1', 'A')}` }, { stdout: `id: ${ID}\n` }, { stdout: `  ${'long '.repeat(60)}` }, { stdout: '' }, { exitCode: 1 }, { missing: true }, { timedOut: true }];

// A question asked without a terminal. The chat it leaves is removed after the run.
interface Asked { model?: string; searches?: boolean; listens?: boolean; runDirectory?: string; inDistro?: boolean }
const CHAT = '0be67127-e43c-49ca-959b-5ec0742ab328';
const ask = on((asked: Asked, printed: Printed) => {
  resetCursorCapabilityCacheForTests();
  const events: AnswerStreamEvent[] = [];
  const { model, searches, listens, runDirectory, inDistro } = asked;
  const [cli, folder, home] = inDistro ? ['\\\\wsl.localhost\\Ubuntu\\usr\\bin\\cursor-agent', 'C:\\p', '//wsl.localhost/Ubuntu/home/dev'] : ['/usr/bin/cursor-agent', '/p', '/home/dev'];
  const given: AnswerFromContextOptions = { runDirectory, ...(searches ? { retrieval: { url: 'http://127.0.0.1:4100/mcp/p/answer-1', token: 'secret' } } : {}), ...(listens ? { onEvent: (event) => { events.push(event); } } : {}) } as AnswerFromContextOptions;
  const run = () => withCli(printed, async () => {
    try {
      return { answer: await new CursorAdapter().answerFromContext('Why?\n', cli, folder, model, given), events };
    } catch (error) {
      return { failed: (error as Error).message, events };
    }
  }, (_args, own) => {
    for (const workspace of ['w1', 'w2']) memory().files.set(`${home}/.cursor/chats/${workspace}/${workspace === 'w2' ? CHAT : 'other'}/x`, Buffer.from('x'));
    return { own };
  });
  return inDistro ? besideDistro(run).then(({ result, relays }) => ({ ...result, relays })) : run();
});
const says = (text: string, more: object = {}) => line({ type: 'assistant', message: { role: 'assistant', content: [{ type: 'text', text }] }, ...more });
const init = line({ type: 'system', subtype: 'init', session_id: CHAT, model: 'Auto' });
const spoken = init + says('Be', { timestamp_ms: 1 }) + line({ type: 'tool_call', subtype: 'started', tool_call: { mcpToolCall: { args: { toolName: 'kangentic_search' } } } }) + says('cause.', { timestamp_ms: 2 }) + says(' Because. ') + line({ type: 'result', subtype: 'success', is_error: false, result: 'BeBecause.' });
const summarize = on((prompt: string, printed: Printed, model: string | null) => {
  resetCursorCapabilityCacheForTests();
  return withCli(printed, async () => {
    try {
      return { title: await new CursorAdapter().summarize(prompt, '/usr/bin/cursor-agent', '/p', model === null ? undefined : { model }) };
    } catch (error) {
      return { failed: (error as Error).message };
    }
  });
});

const chatFiles = (home: string) => Object.fromEntries(['w1/a/x', 'w1/b-c/x', 'w2/a/x', 'w2/d_e/f/x', 'file'].map((name) => [`${home}/.cursor/chats/${name}`, 'x']));
const removeChat = on((id: string, place: CliPlace | null) => removeCursorChat(id, place));
const workspace = on((_files: Record<string, string>, bridge: boolean) => writeCursorAnswerWorkspace('/answers', bridge ? CURSOR_KANGENTIC_BRIDGE_MCP_ENTRY : undefined));

export default {
  'cursor-locate-linux': { platform: linux, files: placed, call: locate, inputs: locations([['/p/shop', null], ['/p/my shop!/', null], ['', null]]) },
  'cursor-locate-win32': { platform: windows, files: placed, call: locate, inputs: locations([['C:\\p\\shop', null], ['C:\\p\\shop', wsl()], ['C:\\shop\\x', ssh]]) },
  'cursor-on-host': { platform: windows, files: { 'C:/x': '' }, call: onHost, inputs: [[ssh, 'C:\\shop\\x'], [ssh, 'C:\\shop'], [wsl(), 'C:\\shop']] as [CliPlace, string][] },
  'cursor-command-linux': { platform: linux, files: { '/p/a': '' }, call: build, inputs: builds },
  'cursor-command-win32': { platform: windows, files: { 'C:/p/a': '' }, call: build, inputs: [...builds, [{ shell: 'wsl -d Ubuntu', prompt: 'a "b"', sessionId: ID }, wsl()], [{ shell: 'bash', ...server }, ssh]] as Build[] },
  'cursor-session-linux': { platform: linux, files: repository, call: build, inputs: sessions.map((given): Build => [given, null]) },
  'cursor-session-win32': { platform: windows, files: repository, call: build, inputs: sessions.flatMap((given) => [null, wsl(), mirrored(wsl()), ssh].map((place): Build => [inside(given), place])) },
  'cursor-mcp-file': { platform: linux, files: projectFile('mcp.json'), call: mcpFile, inputs: inSteps(mcpFiles, [['problem', 'write'], ['bridge'], ['remove'], ['write', 'write', 'remove']]) },
  'cursor-hooks-file': { platform: linux, files: projectFile('hooks.json'), call: hookFile, inputs: inSteps(hookFiles, [['write'], ['remove'], ['write', 'write', 'remove']]) },
  'cursor-session-end': {
    platform: linux, files: projectFile('hooks.json'), call: ending,
    inputs: [
      [null, ['one@/p', 'two@/p', '-one@/p', '-two@/p']], [null, ['one@/p', 'two@/p', '-@/p']], [null, ['one@/p', 'two@/p!', '-one@/p', '-two@/p']], [null, ['one@/p', 'two@/p!', '-two@/p', '-one@/p/']], [null, ['one@/p', '-none@/p', '-one@/q']], [null, ['one@/p', 'one@/q', '-one@/p', '-one@/q']], ['no json', ['one@/p', '-one@/p']], [pretty({ hooks: { stop: [mine] } }), ['one@/p', '-one@/p']],
    ] as [string | null, string[]][],
  },
  'cursor-transcript': { platform: linux, now: NOW, files: oneFile, call: whole, inputs: texts.flatMap((text): [string | null, number | null][] => [[text, null], [text, 700], [text, 200]]) },
  'cursor-transcript-pages': { platform: linux, now: NOW, files: oneFile, call: inPages, inputs: [[null, requests], [conversation, requests], ['', requests]] as [string | null, TranscriptPageReadRequest[]][] },
  'cursor-clock-before': { platform: linux, files: oneFile, call: before, inputs: [[null, [5]], [conversation, [0, 5, 200, 500, 900, 1400, size - 100, size, size + 50]], [injected, [Buffer.byteLength(injected)]]] as [string | null, number[]][] },
  'cursor-discover-linux': { platform: linux, call: discover, inputs: discoveries('/usr/bin/cursor-agent', '/opt/cursor-agent') },
  'cursor-discover-win32': { platform: windows, files: { 'C:/x': '' }, call: discover, inputs: [...discoveries('C:\\100% real\\cursor-agent.cmd', 'C:\\x\\agent.exe'), [known, [inUbuntu]], [known, [inUbuntu, inUbuntu, inUbuntu], 1]] as Discover[] },
  'cursor-named': { platform: linux, files: { '/p/a': '' }, call: named, inputs: names.flatMap((name): [boolean, string][] => [[false, name], [true, name]]) },
  'cursor-attach-linux': { platform: linux, files: { '/p/a': '' }, call: attach, inputs: attached },
  'cursor-attach-win32': { platform: windows, files: { 'C:/p/a': '' }, call: attach, inputs: [[{}, null, saidAuto, {}], [{ agentPath: '\\\\wsl.localhost\\Ubuntu\\usr\\bin\\cursor-agent' }, wsl(), saidAuto, {}]] as Attach[] },
  'cursor-create-chat-linux': { platform: linux, call: createChat, inputs: chats.map((chat): Chat => [chat, '/usr/bin/cursor-agent', null]) },
  'cursor-create-chat-win32': { platform: windows, files: { 'C:/x': '' }, call: createChat, inputs: [[chats[0], 'C:\\100% real\\cursor-agent.cmd', null], [chats[0], inUbuntu, null], [chats[0], '/usr/bin/cursor-agent', ssh], [chats[0], '/usr/bin/cursor-agent', { ...ssh, linuxCliPath: '/home/dev/my bin/cursor-agent' }]] as Chat[] },
  'cursor-ask': {
    platform: linux, now: NOW, files: { '/p/a': '', '/run/a': '' }, call: ask,
    inputs: [
      [{}, { stdout: spoken }], [{ model: ' gpt-5 ', listens: true }, { stdout: spoken }], [{ model: '' }, { stdout: spoken }], [{ searches: true, listens: true }, { stdout: spoken }], [{ searches: true, runDirectory: '/run' }, { stdout: spoken }], [{}, { stdout: says('No id.') }], [{ searches: true }, { stdout: init, stderr: 'error: signed out', code: 1 }], [{}, { stdout: init + line({ type: 'result', is_error: true, result: 'Rate limited' }) }], [{}, { stdout: '' }], [{ listens: true }, { stdout: spoken.trimEnd() }],
    ] as [Asked, Printed][],
  },
  'cursor-ask-distro': { platform: windows, now: NOW, files: { 'C:/p/a': '', 'C:/run/a': '' }, call: ask, inputs: [[{ inDistro: true }, { stdout: spoken }], [{ inDistro: true, searches: true, runDirectory: 'C:\\run' }, { stdout: spoken }], [{ inDistro: true, searches: true }, { stdout: spoken }]] as [Asked, Printed][] },
  'cursor-summarize': { platform: linux, now: NOW, files: { '/p/a': '' }, call: summarize, inputs: [['Fix\n the login', { stdout: 'Fix the login\n' }, null], ['a', { stdout: '"Title"' }, 'gpt-5'], ['a', { stdout: '' }, null]] as [string, Printed, string | null][] },
  'cursor-remove-chat-linux': { platform: linux, files: chatFiles('/home/dev'), call: removeChat, inputs: ['a', 'b-c', 'd_e', 'none', '', '..', '../w1', 'a/x', 'a ', '\u00e9'].map((id): [string, null] => [id, null]) },
  'cursor-remove-chat-win32': { platform: windows, files: { ...chatFiles(homeOf('win32').replaceAll('\\', '/')), ...chatFiles('//wsl.localhost/Ubuntu/home/dev') }, call: removeChat, inputs: [['a', null], ['a', wsl()]] as [string, CliPlace | null][] },
  'cursor-workspace': { platform: linux, files: (files: Record<string, string>) => files, call: workspace, inputs: [[{ '/x': '' }, false], [{ '/x': '' }, true], [{ '/answers/.cursor/mcp.json': 'old', '/answers/.cursor/other': 'kept' }, false]] as [Record<string, string>, boolean][] },
  'cursor-entries': { call: (bridge: boolean) => (bridge ? CURSOR_KANGENTIC_BRIDGE_MCP_ENTRY : CURSOR_KANGENTIC_MCP_ENTRY), inputs: each([false, true]) },
};
