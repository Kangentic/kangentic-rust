import { cursorProjectSlug } from '../../../../../../../src/main/agent/adapters/cursor/session-paths';
import { clearGrokCapabilityMemo } from '../../../../../../../src/main/agent/adapters/grok/capability-discovery';
import { GrokAdapter } from '../../../../../../../src/main/agent/adapters/grok/grok-adapter';
import { removeMcpConfig, writeMcpConfig } from '../../../../../../../src/main/agent/adapters/grok/mcp-config';
import { locateGrokUpdatesFile } from '../../../../../../../src/main/agent/adapters/grok/session-paths';
import { parseGrokTranscript, parseGrokTranscriptWindow, readGrokTranscriptPage } from '../../../../../../../src/main/agent/adapters/grok/transcript-parser';
import { isFolderTrusted } from '../../../../../../../src/main/agent/adapters/grok/trust-manager';
import type { AnswerFromContextOptions, SpawnCommandOptions, TranscriptPageReadRequest } from '../../../../../../../src/main/agent/agent-adapter';
import type { AnswerStreamEvent } from '../../../../../../../src/main/agent/shared/cli-answer';
import { cliPathForTarget, toStoredCliTarget, type CliPlace } from '../../../../../../../src/main/agent/shared/cli-target';
import { setParseWindowBytesForTests } from '../../../../../../../src/main/agent/shared/transcript-truncation';
import type { SubmissionContext } from '../../../../../../../src/shared/types';
import { besideDistro, homeOf, JANUARY, linux, logging, memory, on, ssh, waiting, windows, withCli, withPrograms, wsl, type Answer, type Printed } from '../../../gemini/fixtures/record/computer';
import { hooked } from '../../../gemini/fixtures/record/hook-programs';
import { inCapabilityOrder, inEntryOrder } from '../../../gemini/fixtures/record/plain';

const NOW = '2026-01-01T00:00:00.000Z';
const line = (value: unknown) => `${JSON.stringify(value)}\n`;
const lines = (...values: unknown[]) => values.map(line).join('');
type Files = Record<string, string>;
const slashed = (path: string) => path.replaceAll('\\', '/');
const homeAt = (place: CliPlace | null) => `${slashed(place?.kind === 'wsl' ? place.facts.homeUnc : place?.kind === 'ssh' ? place.localHome : homeOf(process.platform))}/.grok`;

// A conversation, as each version of Grok writes one.
const clocked = (clock: string, text: string) => `<timestamp>${clock}</timestamp>\n<user_query>\n${text}\n</user_query>`;
const spoken = (role: string, content: unknown) => ({ role, message: { content } });
const typed = (text: string) => spoken('user', [{ type: 'text', text }]);
const tool = { type: 'tool_use', name: 'read_file', input: { path: 'a', 2: 'b', 1: 'a' } };
const agentHost = lines(
  spoken('assistant', 'Before any clock.'), typed('no clock yet'), typed(clocked('Monday, Aug 24, 2026, 3:16 PM (UTC+8)', 'Fix \u6f22 it \u{1F680}')), spoken('assistant', [{ type: 'text', text: ' Hi. ' }, tool, { ...tool, id: 'call-1' }, { type: 'other' }, null]), spoken('user', ''), spoken('user', 5), spoken('assistant', []), spoken('assistant', undefined), { role: 'user' }, { role: 'system', message: { content: 'x' } },
  typed('no clock here'), typed('<timestamp>Monday, Aug 24, 2026, 3:20 PM (UTC+8)</timestamp>\n<available_subagent_types>\n- x\n</available_subagent_types>'), spoken('assistant', 'After it.'), typed(clocked('Monday, Aug 24, 2026, 4:05 PM (UTC-5)', 'Later')), typed(clocked('Monday, Aug 24, 1960, 4:05 PM (UTC-5)', 'an old clock')), typed(clocked('never', 'a bad clock')), spoken('assistant', 'Half \ud83d'), spoken('assistant', 'The end.'),
);
const called = (more: object) => ({ id: 'c1', name: 'read_file', ...more });
const older = lines(
  { type: 'system', content: 'You are Grok' }, { type: 'user', content: '<user_query>\nFix it\n</user_query>' }, { type: 'user', content: [{ type: 'text', text: 'one' }, 'two', 5] }, { type: 'user', synthetic_reason: 'system_reminder', content: 'hidden' }, { type: 'user', synthetic_reason: '', content: { text: 'shown' } }, { type: 'user', content: '' }, { type: 'user' },
  ...['thinking', ['a', { text: 'b' }, 5], [], '', { text: 'an object' }, null].map((summary) => ({ type: 'reasoning', summary, model_id: 'grok-4.6' })), { type: 'reasoning', summary: 'no model', model_id: '' },
  { type: 'assistant', content: 'Look.', model_id: 'grok-4.6', tool_calls: [called({ arguments: '{"b":1,"2":0,"a":[1,null,1.0]}' }), called({ arguments: 'not json' }), called({ arguments: '' }), called({ arguments: '5' }), called({ arguments: '["\\ud83d", "\\ud83d\\ude00", "\\\\ud83d"]' }), called({ arguments: '"\\ude00"' }), called({ arguments: '{"a":1}\u00a0' }), called({ arguments: { 1: 'x', b: 'y' } }), called({ arguments: null }), called({ arguments: false }), called({}), { id: 5, name: 5 }, 5, null, [1]] }, { type: 'assistant', content: 'plain', model_id: 5 }, { type: 'assistant', content: '', tool_calls: [] }, { type: 'assistant', tool_calls: [called({})] }, { type: 'assistant', content: 'x', tool_calls: 'x' },
  { type: 'tool_result', tool_call_id: 'c1', content: 'caf\u00e9' }, { type: 'tool_result', tool_call_id: 5, content: [{ text: 'a' }, { text: 'b' }] }, { type: 'tool_result' }, { type: 'other' }, { type: 5 }, 5, null, [1], { role: 'user', type: 'user', content: 'of the older form' }, { role: 'tool', message: {}, type: 'assistant', content: 'both' }, { type: 'assistant', content: 'The end' },
);
const texts: (string | null)[] = [null, '', '\n\n', agentHost, older, older + agentHost, `not json\n\n${older}`, agentHost.replaceAll('\n', '\r\n'), older.replaceAll('\n', '\r\n'), agentHost.slice(0, -20), older.slice(0, -20)];
const FILE = '/home/dev/.grok/sessions/%2Fp/c-1/chat_history.jsonl';
const oneFile = (text: string | null): Files => (text === null ? { '/s/x': '' } : { [FILE]: text });
const shown = (entries: Parameters<typeof inEntryOrder>[0][]) => entries.map(inEntryOrder);
const whole = on(async (_text: string | null, bytes: number | null) => {
  setParseWindowBytesForTests(bytes ?? undefined);
  try {
    const { entries, sourcePath } = await parseGrokTranscript('c-1', '/p');
    return { entries: shown(entries), sourcePath };
  } finally {
    setParseWindowBytesForTests();
  }
});
const inWindows = on(async (_text: string | null, windows: [number, number][]) => {
  const answers = [];
  for (const [start, bytes] of windows) {
    const { entries, ...rest } = await parseGrokTranscriptWindow('c-1', FILE, start, bytes);
    answers.push({ entries: shown(entries), ...rest });
  }
  return answers;
});
const inPages = on(async (_text: string | null, requests: TranscriptPageReadRequest[]) => {
  const pages = [];
  for (const request of requests) pages.push(await readGrokTranscriptPage('c-1', FILE, request));
  return pages;
});
const requestsFor = (text: string | null): TranscriptPageReadRequest[] => {
  const size = Buffer.byteLength(text ?? '');
  return [
    { direction: 'before', cursor: `j:${size}`, maxBytes: 900 }, { direction: 'after', cursor: 'j:0', maxBytes: 900 }, { direction: 'around', position: Math.floor(size / 2), maxBytes: 900 }, { direction: 'around', maxBytes: 900 }, { direction: 'after', cursor: 'x', maxBytes: 900 }, { direction: 'after', cursor: 'j:0', maxBytes: 1_000_000 },
  ];
};
const lineStarts = (text: string | null) => [...Buffer.from(text ?? '').entries()].filter(([, byte]) => byte === 0x0a).map(([index]) => index + 1);
const windowsFor = (text: string | null): [number, number][] => [[0, 1_000_000], [0, 700], ...lineStarts(text).filter((_, index) => index % 4 === 1).map((start): [number, number] => [start, 900]), [3, 1500], [1_000_000, 100]];

// Where a session's files are, for each way the app asks.
const cwdAt = () => (process.platform === 'win32' ? 'C:\\shop\\App' : '/shop/App');
const insideAt = (place: CliPlace | null, cwd: string) => (place ? cliPathForTarget(cwd, place) : cwd);
const olderAt = (place: CliPlace | null, cwd: string, id: string, name = 'chat_history.jsonl') => `${homeAt(place)}/sessions/${encodeURIComponent(insideAt(place, cwd))}/${id}/${name}`;
const agentHostAt = (place: CliPlace | null, cwd: string, id: string) => `${homeAt(place)}/agent-host/projects/${cursorProjectSlug(insideAt(place, cwd))}/agent-transcripts/${id}/${id}.jsonl`;
const usageAt = (place: CliPlace | null, id: string) => `${homeAt(place)}/agent-host/sessions/${id}/usage.json`;
const placed = (_id: string, _cwd: string, place: CliPlace | null): Files => ({
  [agentHostAt(place, cwdAt(), 'both')]: agentHost, [olderAt(place, cwdAt(), 'both')]: older, [agentHostAt(place, cwdAt(), 'new')]: agentHost, [olderAt(place, cwdAt(), 'old')]: older, [usageAt(place, 'both')]: '{"totalInputTokens":5,"totalOutputTokens":6}', [usageAt(place, 'none')]: '{"inputTokens":7,"outputTokens":8}',
});
const page: TranscriptPageReadRequest = { direction: 'after', cursor: 'j:0', maxBytes: 65_536 };
type Look = [id: string, cwd: string, place: CliPlace | null];
const looks = (places: (CliPlace | null)[], cwds: string[]): Look[] => places.flatMap((place) => ['both', 'new', 'old', 'none', ''].flatMap((id) => cwds.map((cwd): Look => [id, cwd, place])));
const reads = on(async (...[id, cwd, place]: Look) => {
  const grok = new GrokAdapter();
  const parsed = await grok.parseTranscript(id, cwd, place);
  const window = await grok.parseTranscriptWindow(id, cwd, 0, 1500, undefined, place);
  const paged = await grok.readTranscriptPage(id, cwd, page, place);
  const input = { agentSessionId: id, cwd, place };
  return {
    located: await grok.locateSessionHistoryFile(id, cwd, place), parsed: [parsed.sourcePath, parsed.entries.length], window: [window.sourcePath, window.entries.length, window.nextByteOffset, window.totalBytes, window.firstByteOffset, window.endByte], page: paged.status === 'ok' ? paged.page.entries.length : paged,
    usage: await grok.transcriptUsage(input), counts: await grok.transcriptToolCounts(input), withoutId: await grok.transcriptUsage({ cwd, place }), withoutFolder: await grok.transcriptUsage({ agentSessionId: id, place }),
  };
}, { fileTime: JANUARY });
const usages = [
  null, '', '{', '[]', '{}', '{"totalInputTokens":5}', '{"totalInputTokens":5,"outputTokens":6}', '{"totalInputTokens":null,"inputTokens":1,"totalOutputTokens":2,"outputTokens":3}', '{"totalInputTokens":"5","inputTokens":1,"outputTokens":2}', '{"inputTokens":0,"outputTokens":1.5}',
];
const usage = on((_text: string | null) => new GrokAdapter().transcriptUsage({ agentSessionId: 'c-1', cwd: '/p' }));

// The file a new session writes, which the app waits for.
type Wait = [id: string, place: CliPlace | null, attempts: number | null, left: string[]];
const locate = on(async (agentSessionId: string, place: CliPlace | null, maxAttempts: number | null, _left: string[]) => waiting(() => locateGrokUpdatesFile({ agentSessionId, cwd: cwdAt(), cliTarget: toStoredCliTarget(place) ?? null, maxAttempts: maxAttempts ?? undefined })));
const waited = (_id: string, place: CliPlace | null, _attempts: number | null, left: string[]): Files => Object.fromEntries([`${homeAt(place)}/x`, ...left.map((folder) => `${homeAt(place)}/sessions/${folder}`)].map((path) => [path, '']));
const waits = (place: CliPlace | null): Wait[] => {
  const here = `${encodeURIComponent(insideAt(place, process.platform === 'win32' || place ? 'C:\\shop\\App' : '/shop/App'))}/s-1/updates.jsonl`;
  return [['s-1', place, 2, [here]], ['s-1', place, 2, ['other/s-1/updates.jsonl', here]], ['s-1', place, 2, []], ['s-1', place, 2, ['b/s-1/updates.jsonl', 'a/s-1/updates.jsonl']], ['s-1', place, 2, ['a/s-1/chat_history.jsonl']]];
};
const linuxHere = '%2Fshop%2FApp/s-1/updates.jsonl';
const longWaits: Wait[] = [['s-1', null, 12, ['a/s-1/updates.jsonl']], ['s-1', null, 10, ['a/s-1/updates.jsonl']], ['s-1', null, null, ['a/s-2/updates.jsonl']], ['s-1', null, 0, ['a/s-1/updates.jsonl']]];

// Whether a text became a message of the user.
const submitted = on((_text: string | null, context: SubmissionContext) => new GrokAdapter().getSubmissionVerifier('command-injection')?.(context));
const context = (text: string, more: object = {}): SubmissionContext => ({ type: 'command-injection', text, sentAt: JANUARY, agentSessionId: 'c-1', cwd: '/p', ...more }) as SubmissionContext;
const submissions: [string | null, SubmissionContext][] = [
  ...['Fix it', ' Fix it\n', 'Fix', 'shown', 'hidden', 'one\ntwo', '', ' ', 'of the older form'].map((text): [string, SubmissionContext] => [older, context(text)]), ...['Fix \u6f22 it \u{1F680}', 'Later', 'no clock here', '- x', '<user_query>\nLater\n</user_query>'].map((text): [string, SubmissionContext] => [agentHost, context(text)]),
  [null, context('Fix it')], ['', context('Fix it')], [older, context('Fix it', { agentSessionId: undefined })], [older, context('Fix it', { agentSessionId: '' })], [older, context('Fix it', { cwd: undefined })], [older, context('Fix it', { cwd: '/other' })], [older, context('Fix it', { sentAt: undefined })], [older, { type: 'paste' } as SubmissionContext],
];
/** In a distro, whose Grok names the folder in its own way. */
const inDistro: [string | null, SubmissionContext][] = ['Fix it', 'Other'].map((text) => [older, context(text, { cwd: 'C:\\shop\\App', cliTarget: toStoredCliTarget(wsl()) })]);

// The command and the variables of a launch, and with them the files of the folder.
const options = (more: Partial<SpawnCommandOptions>): SpawnCommandOptions => ({ agentPath: '/usr/bin/grok', taskId: 't', cwd: '/p', permissionMode: 'default', ...more }) as SpawnCommandOptions;
const elsewhere = (place: CliPlace | null): Partial<SpawnCommandOptions> => (place ? { cliTarget: { ...place, linuxCliPath: '/home/dev/my bin/grok' } as SpawnCommandOptions['cliTarget'] } : {});
type Build = [given: Partial<SpawnCommandOptions>, place: CliPlace | null, config: string | null];
const build = on((...[given, place]: Build) => hooked(() => logging(() => {
  const grok = new GrokAdapter();
  const all = options({ ...given, ...elsewhere(place) });
  return { command: grok.buildCommand(all), env: grok.buildEnv(all) };
})));
const account = { kind: 'folder' } as unknown as SpawnCommandOptions['account'];
const launches: Partial<SpawnCommandOptions>[] = [
  {}, ...(['plan', 'dontAsk', 'acceptEdits', 'auto', 'bypassPermissions'] as const).map((permissionMode) => ({ permissionMode })), { sessionId: 's-1' }, { sessionId: 's-1', prompt: 'go' }, { sessionId: 'a b', resume: true, prompt: 'never given' }, { sessionId: '', resume: true, prompt: 'go' }, { sessionId: 's-1', resume: true, nonInteractive: true, prompt: 'go' }, { nonInteractive: true, prompt: 'go' }, { nonInteractive: true }, { prompt: '' }, { model: ' grok-4.6 ', effort: ' high ' }, { model: '  ', effort: '\t' }, { model: 'a b', effort: 'x y' },
  { account }, { account, nonInteractive: true, prompt: 'go' }, { account, sessionId: 's-1', resume: true }, { account: { kind: 'default' } as unknown as SpawnCommandOptions['account'] }, { agentPath: "C:\\Program Files\\it's\\grok.exe" }, { prompt: 'Fix the "login" page\nand `this` $HOME 100% it\'s \\ done!', model: 'm', effort: 'low' }, { nonInteractive: true, prompt: '"q"' },
];
const shells = [undefined, '', 'bash', 'powershell', 'cmd', 'fish', 'nu', 'C:\\Program Files\\Git\\bin\\bash.exe', 'wsl -d Ubuntu'];
const builds = launches.flatMap((given) => shells.map((shell): Build => [shell === undefined ? given : { ...given, shell }, null, null]));
const events = { eventsOutputPath: '/p/.kangentic/sessions/r9/events.jsonl' };
const server = { mcpServerEnabled: true, mcpServerUrl: 'http://127.0.0.1:4100/mcp/p/s', mcpServerToken: 'secret' };
const sessions: Partial<SpawnCommandOptions>[] = [
  events, { ...events, ...server }, { ...events, ...server, mcpServerEnabled: undefined, prompt: 'go' }, { ...events, ...server, mcpServerEnabled: false }, { ...events, ...server, mcpServerToken: '' }, { ...events, ...server, mcpServerUrl: '' }, server, { ...server, eventsOutputPath: '' }, { statusOutputPath: '/p/x' },
];
const inside = (given: Partial<SpawnCommandOptions>): Partial<SpawnCommandOptions> => Object.fromEntries(Object.entries({ cwd: '/p', shell: 'bash', ...given }).map(([name, value]) => [name, typeof value === 'string' && value.startsWith('/p') ? `C:\\shop${value.slice(2).replaceAll('/', '\\')}` : value]));
const mirrored = (place: CliPlace): CliPlace => (place.kind === 'wsl' ? { ...place, facts: { ...place.facts, networkingMode: 'mirrored' } } : place);
/** The user's own file, and a repository to exclude the app's files in. */
const ownFiles = (...[, , config]: Build): Files => {
  const cwd = process.platform === 'win32' ? 'C:/shop' : '/p';
  return { [`${cwd}/.git/HEAD`]: 'x', [`${cwd}/.git/info/exclude`]: '# mine', ...(config === null ? {} : { [`${cwd}/.grok/config.toml`]: config }) };
};

// The app's part of the user's `config.toml`.
const BEGIN = '# BEGIN KANGENTIC MANAGED BLOCK (written by Kangentic; removed automatically)';
const END = '# END KANGENTIC MANAGED BLOCK';
const users = '[models]\ndefault = "grok-4.6"\n';
const configs = [
  null, '', ' \n', users, users.trimEnd(), `${BEGIN}\nold\n${END}\n`, `${BEGIN}\nold\n${END}`, `${BEGIN}\r\nold\r\n${END}\r\n\r\n${users}`, `${users}\n${BEGIN}\nold\n${END}\n[after]\n`, `${users}${BEGIN}\nold, with no end\n[after]\n`, `${END}\n${users}${BEGIN}\nold\n${END} x\n`, `${BEGIN}\n1\n${END}\n${BEGIN}\n2\n${END}\n`, `x ${BEGIN} y ${END} z`, ` \n${BEGIN}\nold\n${END}\n \n`,
];
type Steps = ('url' | 'bridge' | 'remove')[];
const mcpFile = on((_config: string | null, steps: Steps) => logging(() => { for (const step of steps) if (step === 'remove') removeMcpConfig('/p'); else writeMcpConfig('/p', step); }));

// Starts and ends sessions.
type Step = { start: string; cwd: string; mcp?: boolean } | { end: string | null; cwd: string } | { write: string; text: string };
const life = on((steps: Step[]) => hooked(() => logging(() => {
  const grok = new GrokAdapter();
  for (const step of steps) {
    if ('start' in step) grok.buildCommand(options({ cwd: step.cwd, ptySessionId: step.start, ...(step.mcp ? server : { eventsOutputPath: `/p/.kangentic/sessions/${step.start}/events.jsonl` }) }));
    else if ('write' in step) memory().files.set(step.write, Buffer.from(step.text));
    else grok.removeHooks(step.cwd, step.end ?? undefined);
  }
})));
const start = (name: string, cwd = '/p', more: object = {}): Step => ({ start: name, cwd, ...more });
const end = (name: string | null, cwd = '/p'): Step => ({ end: name, cwd });
const lives: Step[][] = [
  [start('one'), start('two'), end('one')], [start('one'), start('two'), end('one'), end('one'), end('two')], [start('one'), start('two', '/q'), end('one')], [start('one', '/p', { mcp: true }), start('two'), end('two')], [start('one', '/p', { mcp: true }), end('one', '/p/')], [end('none'), end(null)], [start('one'), start('two'), end(null)], [{ write: '/p/.grok/hooks/mine.json', text: '{}' }, start('one'), end('one')],
  [{ write: '/p/.grok/config.toml', text: users }, start('one', '/p', { mcp: true }), end('one')], [{ write: '/p/.grok/hooks/kangentic.json', text: 'left' }, { write: '/p/.grok/config.toml', text: `${BEGIN}\nleft\n${END}\n` }, end(null)],
];

// Who trusts a folder.
type Trust = [folder: string, place: CliPlace | null, trusted: string | null];
const table = (folder: string, body = 'trusted = true\ndecided_at = 5\n') => `[folders.'${folder}']\n${body}`;
const trusts = (project: string, places: (CliPlace | null)[]): Trust[] => {
  const separator = project.includes('\\') ? '\\' : '/';
  const worktree = [project, '.kangentic', 'worktrees', 'One'].join(separator);
  return places.flatMap((place) => {
    const [root, folder] = [project, worktree].map((path) => insideAt(place, path));
    const own = [
      null, '', '# mine', '# mine\n', table(folder), table(folder, 'trusted = false\n'), table(folder, 'decided_at = 5\n'), table(folder, ''), table(folder, 'trusted = maybe\n'), table(folder, ' trusted=true \n'), table(folder, 'trusted = true # mine\n'), table(root), table(root, 'trusted = false\n'), table(root, 'trusted = false\n') + table(folder), table(folder) + table(root, 'trusted = false\n'), table(folder) + table(folder, 'trusted = false\n'),
      `[folders."${folder}"]\ntrusted = true\n`, `  [folders.'${folder}']  \r\ntrusted = true\r\n`, `[folders.'${folder}'] # mine\ntrusted = true\n`, table(`${folder}/`), table(slashed(folder)), table(folder.toLowerCase()), table(`${folder}x`), table(folder.slice(0, -1)), table('/'), `[other]\nx = 1\n\n${table(folder)}\n[other.x]\ntrusted = true\n`, `${table(folder, '')}[other]\ntrusted = true\n`, `x = 1\n\n\n${table(folder, '\n# mine\ntrusted = true\n')}`, `x = 1\n\n${table(folder)}\n\n${table(root)}`, `x = 1\n \n${table(folder)}`, table(folder).trimEnd(),
    ];
    return [...own.map((text): Trust => [worktree, place, text]), ...[project, `${worktree}${separator}`, `${worktree}${separator}src`, `${worktree}'s`, worktree.toLowerCase()].flatMap((name): Trust[] => [[name, place, null], [name, place, table(folder)]])];
  });
};
const trustFiles = (_folder: string, place: CliPlace | null, trusted: string | null): Files => ({ [`${homeAt(place)}/x`]: '', ...(trusted === null ? {} : { [`${homeAt(place)}/trusted_folders.toml`]: trusted }) });
const ensureTrust = on((...[folder, place]: Trust) => new GrokAdapter().ensureTrust(folder, place));
const removeTrust = on((...[folder, place]: Trust) => new GrokAdapter().onWorktreeRemoved(folder, place));
const isTrusted = on((...[folder, place]: Trust) => [isFolderTrusted(folder, place), new GrokAdapter().kangenticMcpBlockedReason(folder, place)]);

// A project that moved. The recorder cannot rename a folder, so only single files move here.
type Move = [before: string, after: string, files: Files];
const moves = (system: string): Move[] => {
  const here = (posix: string, win32: string) => (system === 'win32' ? win32 : posix);
  const [before, after] = [here('/shop/App', 'C:\\Shop\\App'), here('/new/App', 'C:\\New\\App')];
  const home = `${slashed(homeOf(system))}/.grok`;
  const worktree = here('/.kangentic/worktrees/One', '\\.kangentic\\worktrees\\One');
  const trusted = (text: string): Files => ({ [`${home}/trusted_folders.toml`]: text });
  const session = (folder: string, name: string): Files => ({ [`${home}/sessions/${encodeURIComponent(folder)}/${name}`]: folder });
  const agentHosted = (folder: string, name: string): Files => ({ [`${home}/agent-host/projects/${cursorProjectSlug(folder)}/${name}`]: folder });
  const styles = [before, slashed(before), before.toLowerCase(), `${before}${here('/', '\\')}`, `${before}2`];
  return [
    [before, after, {}], ...styles.map((style): Move => [before, after, trusted(`# mine\n${table(style)}\n${table('/other')}`)]), [before, after, trusted(`  [folders."${before}"]  \r\ntrusted = true\r\n`)], [before, `${after}'s`, trusted(table(before))], [before, after, trusted('[other]\n')], [before, before, trusted(table(before))],
    [before, after, { ...trusted(table(before) + table(before + worktree) + table(after)), [`${slashed(after + worktree)}/a`]: '' }], [before, after, { ...session(before, 'one'), ...session(before, 'two'), ...session(after, 'two') }], ...styles.map((style): Move => [before, after, { ...session(style, 'one'), ...session(after, 'two'), [`${home}/sessions/%zz/x`]: 'x' }]),
    [before, after, { ...agentHosted(before, 'agent-transcripts/one'), ...agentHosted(before, 'file'), ...agentHosted(after, 'agent-transcripts/two') }], [before, after, { ...agentHosted(before, 'agent-transcripts/one'), ...agentHosted(after, 'agent-transcripts/one') }],
  ];
};
const move = on((before: string, after: string, _files: Files) => logging(() => new GrokAdapter().onProjectRelocated(before, after)));

// What Grok says about itself, by its own file or its help. `calls` are paths, with `!` for one that is asked again.
const model = (more: object) => ({ info: { name: 'Grok 4.6', context_window: 256_000, ...more } });
const efforts = (...ids: unknown[]) => ({ reasoning_efforts: ids.map((id) => ({ id })) });
const caches: (string | null)[] = [
  null, '{', '[]', '{}', '{"models":[]}', '{"models":{}}', JSON.stringify({ models: { 'grok-4.6': model({}) } }), JSON.stringify({ models: { b: model(efforts('xhigh', 'max', 'low', 'high', 'none', 'low')), a: model({ name: '', ...efforts(5, '', 'medium') }), Z: model({ name: 5, reasoning_efforts: 'high' }), '\u00e9': model({ reasoning_efforts: [5, null, 'low'] }), 7: model({ name: 'Seven' }) } }), JSON.stringify({ models: { old: model({ hidden: true, ...efforts('max') }), kept: model({ hidden: 'true', name: '' }), a: 5, b: { info: 5 }, c: null } }), JSON.stringify({ models: { old: model({ hidden: true }) } }),
];
const helps: Answer[] = [
  { stdout: '  --model <MODEL>\n  --reasoning-effort <EFFORT>\n' }, { stdout: '-m, --model [m]\n--effort x' }, { stdout: '--model=<m> --reasoning-effort=x' }, { stdout: '' }, { stdout: '', stderr: '--model <x>' }, { exitCode: 1 }, { missing: true }, { timedOut: true },
];
type Discover = [cache: string | null, help: Answer, calls: string[]];
const beside = <Result>(answer: Answer, work: () => Promise<Result>) => (process.platform === 'win32' ? besideDistro(work, () => answer).then(({ result, asked }) => ({ result, asked })) : withPrograms(() => answer, work));
const discover = on((_cache: string | null, help: Answer, calls: string[]) => {
  clearGrokCapabilityMemo();
  return beside(help, async () => {
    const grok = new GrokAdapter();
    const answers = [];
    for (const call of calls) answers.push(inCapabilityOrder(JSON.parse(JSON.stringify(await grok.discoverCapabilities(call.replace(/!$/, ''), call.endsWith('!'))))));
    return answers;
  });
});
const inUbuntu = '\\\\wsl.localhost\\Ubuntu\\usr\\bin\\grok';
const cacheFiles = (cache: string | null, _help: Answer, calls: string[]): Files => { const home = homeAt(calls[0].startsWith('\\\\') ? wsl() : null); return { [`${home}/x`]: '', ...(cache === null ? {} : { [`${home}/models_cache.json`]: cache }) }; };
const discoveries = (cli: string, other: string): Discover[] => [...caches.map((cache): Discover => [cache, helps[0], [cli]]), ...helps.map((help): Discover => [null, help, [cli]]), [caches[6], helps[0], [cli, cli]], ...[[cli, cli], [cli, `${cli}!`, cli], [cli, other, cli]].flatMap((calls): Discover[] => [[null, helps[0], calls], [null, helps[5], calls]])];
const probe = on((said: Answer, cli: string) => beside(said, () => new GrokAdapter().probeAuth(cli)));
const probes = (cli: string): [Answer, string][] => [{ stdout: 'grok-4.6\n' }, { stdout: 'You are NOT Authenticated.\n' }, { stdout: '' }, { stdout: 'grok-4.6', stderr: 'not authenticated' }, ...helps.slice(5)].map((said): [Answer, string] => [said, cli]);

// A question asked without a terminal. The session it leaves is removed after the run.
interface Asked { model?: string; effort?: string; searches?: boolean; listens?: boolean; runDirectory?: string; inDistro?: boolean; trusted?: string }
const SESSION = '01a00b63-e666-71b3-8a30-a1829680cfdc';
const sessionFile = (home: string, folder: string, id: string) => `${home}/.grok/sessions/${encodeURIComponent(folder)}/${id}/x`;
const plant = (path: string) => { memory().files.set(path, Buffer.from('x')); };
const askFiles = ({ inDistro, trusted }: Asked): Files => (inDistro ? { 'C:/answers/a': '', 'C:/run/a': '', 'C:/Users/dev/Temp/a': '' } : { '/answers/a': '', '/run/a': '', ...(trusted === undefined ? {} : { '/home/dev/.grok/trusted_folders.toml': trusted }) });
const ask = on((asked: Asked, printed: Printed) => {
  const heard: AnswerStreamEvent[] = [];
  const { model: named, effort, searches, listens, runDirectory, inDistro } = asked;
  const [cli, cwd, home, folder] = inDistro ? [inUbuntu, 'C:\\answers', '//wsl.localhost/Ubuntu/home/dev', '/mnt/c/answers-wsl-Ubuntu'] : ['/usr/bin/grok', '/answers', '/home/dev', '/answers'];
  const given = { runDirectory, effort, ...(searches ? { retrieval: { url: 'http://127.0.0.1:4100/mcp/p/answer-1', token: 'secret' } } : {}), ...(listens ? { onEvent: (event: AnswerStreamEvent) => { heard.push(event); } } : {}) } as AnswerFromContextOptions;
  const run = () => withCli(printed, async () => {
    try {
      return { answer: await new GrokAdapter().answerFromContext('Why?\n', cli, cwd, named, given), events: heard };
    } catch (error) {
      return { failed: (error as Error).message, events: heard };
    }
  }, (_args, own) => {
    for (const id of [SESSION, 'other', 'a b']) plant(sessionFile(home, folder, id));
    return { own, prompts: [...memory().files].filter(([path]) => path.endsWith('kangentic-prompt.md')).map(([path, bytes]) => [path, bytes.toString()]) };
  });
  return inDistro ? besideDistro(run).then(({ result, relays }) => ({ ...result, relays })) : run();
});
const says = (text: string) => ({ type: 'assistant', message: { role: 'assistant', content: [{ type: 'text', text }] } });
const init = { type: 'system', subtype: 'init', session_id: SESSION };
const partial = (text: string) => ({ type: 'stream_event', event: { type: 'content_block_delta', delta: { type: 'text_delta', text } } });
const said = lines(init, partial('Be'), partial('cause.'), says('Look.'), says(' Because. '), { type: 'result', subtype: 'success', is_error: false, result: 'Because.' });
const printedAnswers: [Asked, Printed][] = [
  [{}, { stdout: said }], [{ model: 'grok-4.6', effort: 'low', listens: true }, { stdout: said }], [{ model: '', effort: '' }, { stdout: said }], [{ runDirectory: '/run' }, { stdout: said }], [{ searches: true, listens: true }, { stdout: said }], [{ searches: true, runDirectory: '/run' }, { stdout: said }], ...[table('/answers', 'trusted = false\n'), table('/answers'), '# mine'].map((trusted): [Asked, Printed] => [{ searches: true, trusted }, { stdout: said }]),
  [{}, { stdout: lines(says('No id.')) }], [{}, { stdout: lines({ ...init, session_id: 'a b' }, says('An odd id.')) }], [{}, { stdout: lines(init, { ...init, session_id: 'other' }, says('Two ids.')) }], [{ searches: true }, { stdout: lines(init), stderr: 'signed out', code: 1 }], [{ listens: true }, { stdout: lines(init, { type: 'result', is_error: true, subtype: 'error_during_execution' }) }], [{}, { stdout: '' }], [{ listens: true }, { stdout: said.trimEnd() }],
];
const inDistroAnswers: [Asked, Printed][] = [{}, { model: 'm' }, { searches: true }, { searches: true, runDirectory: 'C:\\run' }, { searches: true, runDirectory: '' }].map((asked): [Asked, Printed] => [{ ...asked, inDistro: true }, { stdout: said }]);
type Named = [prompt: string, printed: Printed, model: string | null, effort: string | null];
const summarizeWith = (cli: string, cwd: string, home: string, folder: string) => (...[prompt, printed, named, effort]: Named) => withCli(printed, async () => {
  try {
    return { title: await new GrokAdapter().summarize(prompt, cli, cwd, named === null && effort === null ? undefined : { model: named ?? undefined, effort: effort ?? undefined } as never) };
  } catch (error) {
    return { failed: (error as Error).message };
  }
}, (args) => { for (const id of [args[args.indexOf('-s') + 1], 'other']) plant(sessionFile(home, folder, id)); return {}; });
const summarize = on(summarizeWith('/usr/bin/grok', '/p', '/home/dev', '/p'));
const summarizeInDistro = on((...named: Named) => besideDistro(() => summarizeWith(inUbuntu, 'C:\\shop', '//wsl.localhost/Ubuntu/home/dev', '/mnt/c/shop')(...named)).then(({ result }) => result));

const shopLooks = ['C:\\shop\\App', 'C:\\shop\\Other'];
export default {
  'grok-transcript': { platform: linux, now: NOW, files: oneFile, call: whole, inputs: texts.flatMap((text): [string | null, number | null][] => [[text, null], [text, 1500], [text, 300]]) },
  'grok-transcript-windows': { platform: linux, now: NOW, files: oneFile, call: inWindows, inputs: texts.map((text): [string | null, [number, number][]] => [text, windowsFor(text)]) },
  'grok-transcript-pages': { platform: linux, now: NOW, files: oneFile, call: inPages, inputs: texts.map((text): [string | null, TranscriptPageReadRequest[]] => [text, requestsFor(text)]) },
  'grok-reads-linux': { platform: linux, now: NOW, files: placed, call: reads, inputs: looks([null], ['/shop/App', '/shop/Other', '']) },
  'grok-reads-win32': { platform: windows, now: NOW, files: placed, call: reads, inputs: looks([null, wsl(), ssh], shopLooks) },
  'grok-usage-file': { platform: linux, files: (text: string | null) => (text === null ? { '/x': '' } : { '/home/dev/.grok/agent-host/sessions/c-1/usage.json': text }), call: usage, inputs: usages.map((text): [string | null] => [text]) },
  'grok-locate-linux': { platform: linux, files: waited, call: locate, inputs: [['s-1', null, 2, [linuxHere]], ['s-1', null, 2, []], ['s-1', null, 2, ['b/s-1/updates.jsonl', 'a/s-1/updates.jsonl']], ['s-1', null, 2, ['a/s-1/chat_history.jsonl']], ...longWaits] as Wait[] },
  'grok-locate-win32': { platform: windows, files: waited, call: locate, inputs: [wsl(), ssh].flatMap(waits) },
  'grok-submitted': { platform: linux, now: NOW, files: oneFile, call: submitted, inputs: submissions },
  'grok-submitted-win32': { platform: windows, now: NOW, files: (text: string | null): Files => ({ [olderAt(wsl(), 'C:\\shop\\App', 'c-1')]: text ?? '' }), call: submitted, inputs: inDistro },
  'grok-command-linux': { platform: linux, files: { '/p/a': '' }, call: build, inputs: builds },
  'grok-command-win32': { platform: windows, files: { 'C:/p/a': '' }, call: build, inputs: [...builds, [{ shell: 'bash', prompt: 'a "b"' }, wsl(), null], [{ prompt: 'a "b"' }, ssh, null]] as Build[] },
  'grok-session-linux': { platform: linux, files: ownFiles, call: build, inputs: [...sessions.map((given): Build => [given, null, null]), [{ ...events, ...server }, null, users]] as Build[] },
  'grok-session-win32': { platform: windows, files: ownFiles, call: build, inputs: sessions.flatMap((given) => [null, wsl(), mirrored(wsl()), ssh].map((place): Build => [inside(given), place, null])) },
  'grok-mcp-file': { platform: linux, files: (config: string | null) => (config === null ? { '/p/a': '' } : { '/p/.grok/config.toml': config }), call: mcpFile, inputs: configs.flatMap((config) => ([['url'], ['bridge'], ['remove'], ['url', 'bridge', 'remove']] as Steps[]).map((steps): [string | null, Steps] => [config, steps])) },
  'grok-session-life': { platform: linux, files: { '/p/a': '', '/q/a': '' }, call: life, inputs: lives.map((steps): [Step[]] => [steps]) },
  'grok-trust-ensure-linux': { platform: linux, now: NOW, files: trustFiles, call: ensureTrust, inputs: trusts('/shop/App', [null]) },
  'grok-trust-ensure-win32': { platform: windows, now: NOW, files: trustFiles, call: ensureTrust, inputs: trusts('C:\\shop\\App', [null, wsl(), ssh]) },
  'grok-trust-remove-linux': { platform: linux, files: trustFiles, call: removeTrust, inputs: trusts('/shop/App', [null]) },
  'grok-trust-remove-win32': { platform: windows, files: trustFiles, call: removeTrust, inputs: trusts('C:\\shop\\App', [null, wsl(), ssh]) },
  'grok-trusted-linux': { platform: linux, files: trustFiles, call: isTrusted, inputs: trusts('/shop/App', [null]) },
  'grok-trusted-win32': { platform: windows, files: trustFiles, call: isTrusted, inputs: trusts('C:\\shop\\App', [null, wsl(), ssh]) },
  'grok-relocate-linux': { platform: linux, files: (...[, , files]: Move) => ({ '/x': '', ...files }), call: move, inputs: moves('linux') },
  'grok-relocate-win32': { platform: windows, files: (...[, , files]: Move) => ({ 'C:/x': '', ...files }), call: move, inputs: moves('win32') },
  'grok-discover-linux': { platform: linux, files: cacheFiles, call: discover, inputs: discoveries('/usr/bin/grok', '/opt/grok') },
  'grok-discover-win32': { platform: windows, files: cacheFiles, call: discover, inputs: [...discoveries('C:\\100% real\\grok.cmd', 'C:\\x\\grok.exe'), [caches[6], helps[0], [inUbuntu]], [null, helps[0], [inUbuntu]]] as Discover[] },
  'grok-probe-linux': { platform: linux, files: { '/x': '' }, call: probe, inputs: probes('/usr/bin/grok') },
  'grok-probe-win32': { platform: windows, files: { 'C:/x': '' }, call: probe, inputs: [...probes('C:\\100% real\\grok.cmd'), ...probes(inUbuntu)] },
  'grok-ask': { platform: linux, now: NOW, files: askFiles, call: ask, inputs: printedAnswers },
  'grok-ask-distro': { platform: windows, now: NOW, files: askFiles, call: ask, inputs: inDistroAnswers },
  'grok-summarize': { platform: linux, now: NOW, files: { '/p/a': '' }, call: summarize, inputs: [['Fix\n the login', { stdout: 'Fix the login\n' }, null, null], ['a', { stdout: '"Title"' }, 'grok-4.6', 'low'], ['a', { stdout: '' }, null, 'high'], ['a', { stdout: 'x', stderr: 'signed out', code: 1 }, null, null]] as Named[] },
  'grok-summarize-distro': { platform: windows, now: NOW, files: { 'C:/shop/a': '' }, call: summarizeInDistro, inputs: [['a', { stdout: 'Title' }, 'grok-4.6', null]] as Named[] },
};
