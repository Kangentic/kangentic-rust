import { AiderAdapter, aiderAnswerUsage, extractAiderAnswer } from '../../../../../../../src/main/agent/adapters/aider/aider-adapter';
import { helpListsModelFlag } from '../../../../../../../src/main/agent/adapters/aider/capability-discovery';
import * as markdown from '../../../../../../../src/main/agent/adapters/aider/chat-history-markdown';
import { createAiderCommandInjectionVerifier, extractLastAiderUserPrompt } from '../../../../../../../src/main/agent/adapters/aider/command-injection-verifier';
import { aiderHistoryPath } from '../../../../../../../src/main/agent/adapters/aider/history-paths';
import { AiderSessionHistoryParser } from '../../../../../../../src/main/agent/adapters/aider/session-history-parser';
import { aiderTranscriptUsage, parseAiderHistoryMarkdown, parseAiderTranscript } from '../../../../../../../src/main/agent/adapters/aider/transcript-parser';
import type { SettingsChangeSpec, SpawnCommandOptions } from '../../../../../../../src/main/agent/agent-adapter';
import type { CliTarget } from '../../../../../../../src/main/agent/shared/cli-target';
import { clearTranscriptTailCache } from '../../../../../../../src/main/agent/shared/transcript-tail-cache';
import { setParseWindowBytesForTests } from '../../../../../../../src/main/agent/shared/transcript-truncation';
import type { PermissionMode, SubmissionContext } from '../../../../../../../src/shared/types';
import aiderHelp from '../../../../../../../tests/fixtures/aider-help-0.86.2.txt';
import sessionHistory from '../../../../../../../tests/fixtures/aider-chat-history-session.md' with { type: 'text' };
import olderHistory from '../../../../../../../tests/fixtures/aider-chat-history.md' with { type: 'text' };
import publishedHistory from '../../../../../../../tests/fixtures/aider-published-chat-history.md' with { type: 'text' };
import { each, inTypeOrder, onDisk, put, withLast } from '../../../codex/fixtures/record/disk';

const ID = '3f1c2b7e-1d2a-4c55-9a7e-0b5e1c9d8f00';
const CWD = '/home/dev/project';
const HISTORY = `${CWD}/.aider.chat.history.${ID}.md`;
const NOW = '2026-01-01T00:00:00.000Z';
const NOW_MS = Date.parse(NOW);
const plain = <Value>(value: Value): Value => JSON.parse(JSON.stringify(value)) as Value;

const lines = [
  '', '>', '> ', '>  two', '>text', '> a\rb', ' > a', '\u2028> a', '> Tokens: 1 sent, 2 received.',
  '# aider chat started at 2026-04-12 14:30:00', '# aider chat started at 2026-04-12 14:30:00  \t', '# aider chat started at ', '# aider chat started at  ', '# aider chat started at a\rb', '# aider chat started at a\r', ' # aider chat started at x',
  'Main model: anthropic/claude-sonnet-4-5 with diff edit format, infinite output', 'Models: gpt-4o with diff edit format, weak model gpt-4o-mini  ', '  Model: a b c with x edit format', 'Main Model: gpt with ask edit format', 'model: gpt with ask edit formats', 'main model: gpt with ask edit format', 'Model:  x with y edit format', 'Weak model: x with y edit format', 'Model: a with b with c edit format',
  'Tokens: 1.2k sent, 300 received.', 'Tokens: 2.5k sent, 800 cache write, 1.1k cache hit, 400 received.', 'Tokens: 1.5M sent, 50k received.', 'Tokens: 1.5m sent, 50K received.', 'Tokens: 1,234 sent, 5,678 received.', 'Tokens: 1.2.3k sent, 1,,2 received', 'Tokens: 1. sent, 1.5 received', 'Tokens: 2.5 sent, 0 received', 'Tokens: 0 sent, 0 received', 'Tokens: x sent', 'Tokens:', 'Tokens: \n', 'Tokens:5sent, 7 received', 'Tokens: 5 SENT', '  Tokens: 5 k  sent', `Tokens: ${'9'.repeat(400)} sent, 4 received`, 'Tokens: 12 sent, 4 cache Write, 3 \u017fent', 'tokens: 5 sent',
  'Cost: $0.02 message, $0.05 session.', 'Cost: $0.02 message, $0.05 session', '  Cost: $0.02 message, $0.05 session.  ', 'Cost: $0.02 request, $0.05 session.', 'Cost: $0.07 message, $0.07 session. Use --no-stream for accurate caching costs.  ', 'Cost: $0.00024 message, $0.00024 session.Use --no-stream for accurate caching costs.', 'Cost: roughly five dollars', 'Cost: $0.02 message, $0.05 session. and more',
  'Cost:$1,000.5 message,$2,000.25 session', 'x Cost: $1..2 message, $3.4.5 session', `Cost: $${'9'.repeat(400)} message, $1 session`, 'Cost: $.5 message, $1 session', 'Tokens: 1 sent, 2 received. Cost: $0.01 message, $0.02 session.',
];

const usageOf = (content: string) => {
  const { usage, ...rest } = AiderSessionHistoryParser.parse(content, 'full');
  return plain({ usage: usage && withLast(usage, 'cost', 'model', 'contextWindow'), ...rest });
};
const histories = [
  sessionHistory, olderHistory, publishedHistory, sessionHistory.replace(/\n/g, '\r\n'), '', '  \n \n ',
  '# aider chat started at 2026-04-12 14:30:00\n\n#### Just a question\n\nJust an answer.',
  '# aider chat started at 2026-04-12 14:30:00\n\n#### Fix the bug\n\nI fixed it.\n\n> Tokens: 1.2k sent, 300 received.\n> Cost: $0.01 message, $0.05 session.',
  '> Cost: $0.01 message, $0.01 session.\n\n#### Another prompt\n\nAnother response.\n\n> Cost: $0.02 message, $0.03 session.',
  '> Tokens: 500 sent, 200 received.\n\n> Tokens: 1.5k sent, 800 received.', '#### how?\nTokens: 9k sent, 9k received is what it prints.\n> Tokens: 500 sent, 200 received.',
  '# aider chat started at 1\n> Tokens: 500 sent, 200 received. Cost: $0.01 message, $0.01 session.\n> Tokens: 600 sent, 100 received. Cost: $0.02 message, $0.03 session.\n\n# aider chat started at 2\n> Tokens: 900 sent, 100 received. Cost: $0.04 message, $0.04 session.',
  '> Main model: anthropic/claude-sonnet-4-5-20250929 with diff edit format, infinite output\n> Weak model: anthropic/claude-haiku-4-5-20251001\n#### /model anthropic/claude-opus-4-1\n> Main model: anthropic/claude-opus-4-1 with diff edit format',
  '# aider chat started at 1\n#### what does it cost?\nIt depends.\nCost: $5.00 message, $9.00 session.\n> Tokens: 500 sent, 200 received.',
  '# aider chat started at 1\n> Tokens: 500 sent, 200 received. Cost: $0.01 message, $0.02 session.\nCost: $5.00 message, $9.00 session.',
  '> Tokens: 1.8k sent, 500 cache write, 1.1k cache hit, 234 received.\nCost: $0.02 message, $0.05 session.', '> Tokens: 5 sent, 5 received.\n# aider chat started at 1\nCost: $0.02 message, $0.05 session.', '> Tokens: 5 sent, 5 received.\n\nCost: $0.02 message, $0.05 session.',
];
const markdowns: [string, string, number][] = [
  ...histories.map((text): [string, string, number] => [text, ID, 0]),
  ['#### /ask why does it fail?\n\nBecause the port is taken.\n', ID, 0], ['#### hi\nhello\n', ID, 40], ['rest of a long reply\n> Tokens: 1 sent, 2 received.\n#### next\nok', ID, 40], ['tail of a reply\nmore of it', ID, 40], ['rest of a long reply\n#### next\nok', '', 0],
  ['#### q\nanswer\n> Tokens: 1 sent, 2 received. Cost: $0.01 message, $0.02 session.\nCost: $5.00 message, $9.00 session.\n', ID, 0], ['#### q\n> Tokens: 1.8k sent, 500 cache write, 1.1k cache hit, 234 received.\nCost: roughly five dollars\n', ID, 0],
  ['#### /ask why?\n\nBecause.\n\n#### why?\n\nAgain, because.\n', ID, 0], ['#### /ask why?\n\n#### why?\n\nBecause.\n', ID, 0], ['#### /ask why?\n> x\n#### why?\nBecause.\n', ID, 0], ['#### /code a\n#### b\n> x\n#### a\n#### b\n', ID, 0],
  ['####\n#### \n#### a  \n####b\n####  c\n#####\n', ID, 0], ['#### /run x\n> out\n>\n> more  \n\n> again\nreply\n> not shown', ID, 0], ['#### /ask\n> out\n', ID, 0], ['#### /run\n\n> \n# a heading\n## another\n#### a\n# heading\ntext\n#tag\n', ID, 0],
  ['# aider chat started at 1\n# aider chat started at 2 \n#### a\n', ID, 0], ['text\n# aider chat started at 1\n> x\n#### a\r\nb\rc\r\n', ID, 3], ['#### a\u2028b\n\u2028\n\ufeffx\ufeff\n', ID, 0], ['#### 🙂\né', ID, 0],
  ['#### a\n> Tokens: 5 sent, 5 received.\n#### q\nCost: $0.02 message, $0.05 session.\n', ID, 0], ['#### a\n> Tokens: 5 sent, 5 received.\n\nCost: $0.02 message, $0.05 session.\nb\n', ID, 0], ['#### /architect why?\n\n#### why?\n\nBecause.\n', ID, 0], ['#### /context why?\n\n#### why?\n\nBecause.\n', ID, 0], ['#### /help why?\n\n#### why?\n\nBecause.\n', ID, 0],
];

const submitted = (more: object): SubmissionContext => ({ type: 'command-injection', text: '/review', cwd: CWD, agentSessionId: ID, sentAt: NOW_MS, mode: 'submitted', ...more }) as SubmissionContext;
/** What is in the file, how many seconds after the start of 2026 it was written, and what was sent. */
const verifications: [string | null, number, SubmissionContext][] = [
  ['#### an older prompt  \n\nAnswered.\n\n#### /review  \n', 0, submitted({})], ['#### /review  \n\nReviewed.\n', 0, submitted({})], ['#### /review\n\n#### something else  \n', 0, submitted({})], [null, 0, submitted({})], ['', 0, submitted({})],
  ['#### /review', 0, submitted({ sentAt: NOW_MS + 50 })], ['#### /review', 0, submitted({ sentAt: NOW_MS + 51 })], ['#### /review', -1, submitted({ sentAt: undefined })], ['#### /review', 5, submitted({ sentAt: undefined })],
  ['#### first  \n#### second  \n', 0, submitted({ text: ' first\nsecond ' })], ['#### /review', 0, submitted({ cwd: undefined })], ['#### /review', 0, submitted({ cwd: '' })], ['#### /review', 0, submitted({ agentSessionId: 'other' })], ['#### /review', 0, { type: 'paste' } as SubmissionContext],
];

const EVENTS = 'C:\\Users\\dev\\project\\.kangentic\\sessions\\s1\\events.jsonl';
const wslTarget: CliTarget = { kind: 'wsl', distro: 'Ubuntu', linuxCliPath: '/home/dev/.local/bin/aider', facts: { distro: 'Ubuntu', homeLinux: '/home/dev', homeUnc: '\\\\wsl.localhost\\Ubuntu\\home\\dev', uncRoot: '\\\\wsl.localhost\\Ubuntu', interactivePath: '/usr/bin', env: {}, networkingMode: 'nat' } };
const sshTarget: CliTarget = { kind: 'ssh', hostId: 'host-1', home: '/home/dev', shellName: 'bash', localHome: '', roots: [{ local: 'C:\\Users\\dev\\project', host: '/home/dev/shop' }], linuxCliPath: 'aider' };
const targets: Record<string, CliTarget | null> = { here: null, wsl: wslTarget, ssh: sshTarget };

const base = { agentPath: '/usr/bin/aider', taskId: 'task-1', cwd: '/projects/my-app', permissionMode: 'default' as PermissionMode };
type Launch = Omit<SpawnCommandOptions, 'cliTarget'>;
const everything = { sessionId: ID, resume: true, prompt: 'Fix the "broken" test\nand $HOME `x` it\'s 100%', model: 'openrouter/x y', effort: 'high' };
const modes: PermissionMode[] = ['default', 'plan', 'acceptEdits', 'dontAsk', 'bypassPermissions', 'auto'];
const shells = [undefined, '', 'bash', 'pwsh', 'powershell', 'cmd.exe', 'fish', 'nu', 'wsl -d Ubuntu'];
const eventPaths = [EVENTS, 'C:\\Users\\dev\\My Project\\events.jsonl', '/home/dev/p/events.jsonl', '/home/dev/My Project/events.jsonl', "/home/dev/O'Brien Project/events.jsonl", '/home/dev/My $Project/events.jsonl', '/home/dev/a"b/events.jsonl', '/home/dev/a`b/events.jsonl'];
const launches: [Launch, string][] = [
  ...modes.map((permissionMode): [Launch, string] => [{ ...base, permissionMode }, 'here']),
  ...shells.flatMap((shell): [Launch, string][] => [[{ ...base, ...everything, shell }, 'here'], ...eventPaths.map((eventsOutputPath): [Launch, string] => [{ ...base, shell, eventsOutputPath }, 'here'])]),
  [{ ...base, agentPath: 'C:\\Program Files\\aider.exe', sessionId: '../../etc/🙂', cwd: 'C:\\Users\\dev\\My Project', shell: 'pwsh' }, 'here'], [{ ...base, sessionId: '', model: '', effort: '', prompt: '', nonInteractive: true }, 'here'], [{ ...base, resume: true }, 'here'],
  ...['wsl', 'ssh'].flatMap((target): [Launch, string][] => ['bash', 'wsl -d Ubuntu'].map((shell) => [{ ...base, ...everything, cwd: 'C:\\Users\\dev\\project', shell, eventsOutputPath: EVENTS }, target])),
];
/** The hook program takes the place of `node <script>`, so the two are one word here. A path that no quoting carries still leaves both flags out. */
const build = (options: Launch, target: string) => new AiderAdapter().buildCommand({ ...options, cliTarget: targets[target] }).replace(/node (["']?)[^ "']*event-bridge\.js\1/, 'HOOK event-bridge');

const facts = () => {
  const adapter = new AiderAdapter();
  const { runtime } = adapter;
  return {
    name: adapter.name, displayName: adapter.displayName, sessionType: adapter.sessionType, processNames: adapter.processNames, hooksRunNode: adapter.hooksRunNode, supportsCallerSessionId: adapter.supportsCallerSessionId, resumePromptDelivery: adapter.resumePromptDelivery,
    permissions: adapter.permissions, defaultPermission: adapter.defaultPermission, supportsWslCli: adapter.supportsWslCli, remoteCliName: adapter.remoteCliName, reportsTurnEnd: runtime.reportsTurnEnd, historyIsFullRewrite: runtime.sessionHistory?.isFullRewrite, transcriptHasTimestamps: adapter.transcriptHasTimestamps,
    canEscalate: adapter.canEscalateOnVerificationFailure(), requiresId: adapter.requiresAgentSessionIdForVerification(), answerCapabilities: adapter.answerCapabilities, exitSequence: adapter.getExitSequence(), firstOutput: [adapter.detectFirstOutput(''), adapter.detectFirstOutput(' ')],
    keyEnvVars: adapter.accounts.keyEnvVars, envFileVar: adapter.accounts.envFileVar, overriding: adapter.accounts.overridingCredentialEnvVars,
  };
};
const spec = (model: string | null, modelChanged: boolean, effort: string | null, effortChanged: boolean): [SettingsChangeSpec] => [{ model, modelChanged, effort, effortChanged }];
const publishedRun = publishedHistory.slice(publishedHistory.lastIndexOf('# aider chat started at')).split('\n').filter((line) => !line.startsWith('#') && !line.startsWith('> /home/dev')).map((line) => line.replace(/^> /, '')).join('\n');
const outputs = [
  '', '\n\n', 'Aider v0.86.1\nJust an answer.', publishedRun,
  'Aider v0.86.1\nMain model: anthropic/claude-sonnet-4-5-20250929 with ask edit format, infinite output\nWeak model: anthropic/claude-haiku-4-5-20251001\n\nTwo tasks changed the renderer.\n\nTokens: 12k sent, 1.5k cache write, 3.1k cache hit, 40 received.\nCost: $0.0123 message, $0.0123 session.',
  'Aider v0.86.1\nModel: gpt-4o with diff edit format\nThe answer.\n\nTokens: 12k sent, 40 received. Cost: $0.02 message, $0.07 session.', 'Models: gpt-4o with diff edit format, weak model gpt-4o-mini\r\nThe answer.\r\nTokens: 500 sent, 20 received.\r\n',
  'Aider v0.86.1\nMain model: gpt-5 with ask edit format\nGit repo: none\nRepo-map: disabled\n\nModel: Sonnet ran most of #529.\nCost: $136.74 across three sessions.\nTokens: about 2.9 billion, most of them cached.\n\nTokens: 12k sent, 3.1k cache hit, 40 received. Cost: $0.01 message, $0.01 session.',
  'Aider v0.86.1\n\nSpend so far:\nCost: $0.10 message, $0.20 session.\n', 'Warning: x\nAdded a to the chat\nUse /help\nhttps://aider.chat/x\nEditor model: a with b format\nmodel: a with b format', 'Tokens: 1 sent, 2 received.\nCost: $0.1 message, $0.2 session.', 'answer\nTokens: 1 sent, 2 received.\n\nCost: $0.1 message, $0.2 session.', 'answer\nTokens: 1 sent, 2 received.\nTokens: 3 sent, 4 received.\n',
];

const windowBytes = [null, 200, 90, 40];

export default {
  'aider-lines': {
    call: (line: string) => ({ header: markdown.AIDER_SESSION_HEADER.exec(line)?.[1] ?? null, quoted: markdown.stripBlockquote(line), model: markdown.parseModelAnnouncement(line), tokens: markdown.parseTokensReport(line), cost: markdown.parseCostReport(line), bareCost: markdown.isBareCostLine(line), split: markdown.isSplitTokensReport(line) }),
    inputs: each(lines),
  },
  'aider-history-summary': { call: markdown.summarizeAiderHistory, inputs: each(histories) },
  'aider-model-display-name': { call: markdown.aiderModelDisplayName, inputs: each(['openrouter/anthropic/claude-sonnet-4-5', 'openai/gpt-5', 'CLAUDE-opus-4-1', 'claude-', 'claude-x/', ' a/ ', '', ' ', 'x/y ', '/', 'anthropic/claude-3-5-sonnet-20240620', 'us.anthropic.claude-x']) },
  'aider-history-parse': { call: usageOf, inputs: each(histories) },
  'aider-history-markdown': { call: (text: string, id: string, first: number) => plain(inTypeOrder(parseAiderHistoryMarkdown(text, id, first))), inputs: markdowns },
  'aider-history-path-win32': { platform: 'win32', call: aiderHistoryPath, inputs: [['C:\\p', ID], ['C:\\p', ''], ['C:\\p', null], ['C:\\p\\..\\q', '../../etc/passwd'], ['', 'a_b🙂é']] as [string, string | null][] },
  'aider-history-path-linux': { platform: 'linux', call: aiderHistoryPath, inputs: [['/p', ID], ['/p/', ''], ['/p', 'a.b c']] as [string, string | null][] },
  'aider-locate-history': {
    platform: 'linux', files: { [HISTORY]: 'x', [`${CWD}/.aider.chat.history.md`]: 'x' },
    call: onDisk((id: string, cwd: string) => new AiderAdapter().locateSessionHistoryFile(id, cwd)), inputs: [[ID, CWD], ['', CWD], ['other', CWD], [ID, '/none']] as [string, string][],
  },
  'aider-transcript': {
    platform: 'linux', files: (text: string | null): Record<string, string> => (text === null ? {} : { [HISTORY]: text }),
    call: onDisk(async (_text: string | null, bytes: number | null) => {
      setParseWindowBytesForTests(bytes ?? undefined);
      const { entries, sourcePath } = await parseAiderTranscript(ID, CWD);
      const usage = await aiderTranscriptUsage(ID, CWD);
      setParseWindowBytesForTests();
      return plain({ transcript: { entries: inTypeOrder(entries), sourcePath }, usage });
    }),
    inputs: [null, '', '#### hi\nhello\n', sessionHistory, olderHistory, publishedHistory].flatMap((text) => windowBytes.map((bytes) => [text, bytes])) as [string | null, number | null][],
  },
  'aider-last-user-prompt': { call: extractLastAiderUserPrompt, inputs: each([[], [''], ['a'], ['#### a  ', ''], ['#### first  ', '#### second  '], ['x', '####', '#### b', '  ', '\u00a0'], ['#### do it  ', '', 'Done.'], ['####a', ' #### b'], ['#### '], ['####\u00a0é🙂']]) },
  'aider-command-submitted': {
    platform: 'linux', now: NOW, files: () => ({}),
    call: onDisk(async (text: string | null, seconds: number, context: SubmissionContext) => { clearTranscriptTailCache(); if (text !== null) put(HISTORY, text, seconds); return createAiderCommandInjectionVerifier()(context); }),
    inputs: verifications,
  },
  'aider-help-lists-model': { call: helpListsModelFlag, inputs: each([aiderHelp, aiderHelp.split('\n').filter((line) => !/--model MODEL\b/.test(line)).join('\n'), '', '--model', '\t--model,', 'x --model', '--models', '--model\u2028x', 'a\r--model=x']) },
  'aider-facts': { platform: 'linux', files: () => ({}), call: facts, inputs: [[]] as [][] },
  'aider-command-win32': { platform: 'win32', files: () => ({}), call: build, inputs: launches },
  'aider-command-linux': { platform: 'linux', files: () => ({}), call: build, inputs: launches.filter(([, target]) => target === 'here') },
  'aider-idle': {
    platform: 'linux', files: () => ({}),
    call: (data: string) => { const { activity } = new AiderAdapter().runtime; return activity.kind === 'pty' && activity.detectIdle(data); },
    inputs: each(['> ', '>', 'x> ', 'text\n> ', 'architect> ', 'ask>\n', 'help>', 'context> \r\n', 'code> ', '\x1b[32m> \x1b[0m', '\x1b[?25l> ', 'x\r> ', '> typed', '', 'a\n  ask>  ']),
  },
  'aider-configured-model': {
    platform: 'linux', files: () => ({}), call: (command: string) => new AiderAdapter().configuredModelFromCommand(command),
    inputs: each(['aider --model "openrouter/x-y" --message hi', "aider --model 'x/y' --message hi", 'aider --model gpt-5 --message hi', 'aider --no-auto-commits --model gpt-5', 'aider --message hi', 'aider --message "run --model other"', '--model x', 'a --model " "', 'a --model "" b', 'a --model openrouter/anthropic/claude-sonnet-4-5', 'a --model x/', 'é --model é/🙂 --message x']),
  },
  'aider-injection': { platform: 'linux', files: () => ({}), call: (change: SettingsChangeSpec) => new AiderAdapter().getInjectionSequence(change), inputs: [spec('gpt-5', true, 'low', true), spec('gpt-5', false, null, true), spec(null, true, 'low', true), spec('gpt-5', true, 'low', false), spec('gpt-4o\r/run echo hi', true, 'low', true), spec('gpt-5', true, 'low\n/run', true), spec('', true, '\x7f', true), spec('\u0085é', true, '', true)] },
  'aider-answer': { call: (stdout: string) => ({ answer: extractAiderAnswer(stdout), usage: aiderAnswerUsage(stdout) }), inputs: each(outputs) },
  'aider-remote-files': { platform: 'win32', files: () => ({}), call: (kind: string) => new AiderAdapter().remoteTranscriptFiles({ agentSessionId: ID, cwd: 'C:\\p', cliTarget: { kind } as never }), inputs: each(['ssh', 'wsl']) },
};
