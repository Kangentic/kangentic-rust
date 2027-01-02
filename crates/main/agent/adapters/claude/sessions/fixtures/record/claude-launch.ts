import fs from 'node:fs';

import servedModels from '../../../../../../../../tests/fixtures/claude-initialize-models.json';

import { discoverHistoricalModels } from '../../../../../../../../src/main/agent/adapters/claude/capability-discovery';
import { answerArgs, answerEnv, ClaudeAdapter, isResultLine, makeStreamForwarder, writeAnswerSettings, writeScopedMcpConfig } from '../../../../../../../../src/main/agent/adapters/claude/claude-adapter';
import { ClaudeDetector } from '../../../../../../../../src/main/agent/adapters/claude/detector';
import { mapSupportedModels } from '../../../../../../../../src/main/agent/adapters/claude/model-list-handshake';
import { inputBoxPromptLine, isSameCli, isSelectDialogShowing, mergePickerFrames, parseModelPickerScreen, parsePersistedScan, probeScreenTail } from '../../../../../../../../src/main/agent/adapters/claude/model-picker-probe';
import { clearTranscriptTailCache, createSlashCommandVerifier, type SlashVerifyMode } from '../../../../../../../../src/main/agent/adapters/claude/slash-command-verifier';
import type { AnswerFromContextOptions, SettingsChangeSpec, SpawnCommandOptions } from '../../../../../../../../src/main/agent/agent-adapter';
import type { CliTarget } from '../../../../../../../../src/main/agent/shared/cli-target';
import { PATHS } from '../../../../../../../../src/main/config/paths';
import { sshTarget, wslTarget } from '../../../../droid/fixtures/record/droid';
import { each, HOME, onDisk, put, withLast } from '../../../adapter/fixtures/record/disk';

type Files = Record<string, string>;
const json = (value: unknown) => JSON.stringify(value);

// ---- the command line, the files of a session and its variables

/** `accountFolder` stands for `account`, whose other members are functions. */
type Options = Partial<Omit<SpawnCommandOptions, 'cliTarget' | 'account'>> & { accountFolder?: string };
export interface Launch { options: Options; files?: Files; target?: CliTarget; env?: Record<string, string> }

const READ_VARIABLES = ['CLAUDECODE', 'CLAUDE_CODE_NO_FLICKER', 'CLAUDE_CODE_DISABLE_ALTERNATE_SCREEN', 'CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG', 'FORCE_HYPERLINK', 'CLAUDE_CONFIG_DIR', 'CLAUDE_AX_SCREEN_READER'];
export const withVariables = <Result>(variables: Record<string, string>, work: () => Result): Result => {
  const before = READ_VARIABLES.map((name): [string, string | undefined] => [name, process.env[name]]);
  for (const name of READ_VARIABLES) delete process.env[name];
  Object.assign(process.env, variables);
  try { return work(); } finally {
    for (const [name, value] of before) if (value === undefined) delete process.env[name]; else process.env[name] = value;
  }
};
/** The original starts `node` with the path of a script. The port starts its own program with the script's name. */
const withoutScriptPath = (value: unknown): unknown => (typeof value === 'string' ? value.replace(/^node .*?([a-z-]+-bridge)\.js["']? /, '$1 ') : value);
export const launched = ({ options, target, env = {} }: Launch): SpawnCommandOptions => {
  PATHS.configDir = process.platform === 'win32' ? 'C:\\data' : '/data';
  void env;
  const { accountFolder, ...rest } = options;
  const account = accountFolder === undefined ? undefined : { kind: 'folder', env: { CLAUDE_CONFIG_DIR: accountFolder } };
  return { taskId: 'task-1', ...rest, account, cliTarget: target } as unknown as SpawnCommandOptions;
};
const command = onDisk((input: Launch, adapter = new ClaudeAdapter()) => withVariables(input.env ?? {}, () => {
  const whole = launched(input);
  let answer: unknown;
  try { answer = adapter.buildCommand(whole); } catch (thrown) { answer = { failed: (thrown as Error).name }; }
  const folder = whole.statusOutputPath?.replaceAll('\\', '/').replace(/\/[^/]*$/, '');
  const settings = `${folder}/settings.json`;
  if (folder && fs.existsSync(settings)) put(settings, JSON.stringify(JSON.parse(fs.readFileSync(settings, 'utf-8')), (_key, value: unknown) => withoutScriptPath(value), 2));
  return answer;
}));
/** One adapter starts several sessions, one after the other. */
const commands = async (...inputs: Launch[]) => {
  const adapter = new ClaudeAdapter();
  const answers: unknown[] = [];
  for (const input of inputs) answers.push(await command(input, adapter));
  return answers;
};
const variables = onDisk((input: Launch) => withVariables(input.env ?? {}, () => {
  const whole = launched(input);
  const adapter = new ClaudeAdapter();
  return [adapter.buildEnv(whole), adapter.firstPromptMayBeTyped(whole)];
}));

const ID = '2451ea6b-0035-47a3-bf0c-d2371074312c';
const PROMPT = '- fix the "login" test\r\nit\'s 100% $HOME `x` \u201cquoted\u201d \u00e9\ud83d\ude80\\';
const MODES = ['plan', 'dontAsk', 'default', 'acceptEdits', 'auto', 'bypassPermissions', 'someRetiredMode'];
const mcp = { mcpServerUrl: 'http://127.0.0.1:4100/mcp/project-1/session-1', mcpServerToken: 'token-7d20' };

/** The command lines that write no file. */
const plainLaunches = (agentPath: string, cwd: string): Launch[] => {
  const on = (options: Options): Launch => ({ options: { agentPath, cwd, shell: 'bash', permissionMode: 'default', ...options } });
  return [
    ...[undefined, '', 'bash', 'fish', 'nu', 'pwsh', 'cmd.exe', 'wsl.exe -d Ubuntu'].map((shell) => on({ shell, prompt: PROMPT, sessionId: ID, model: ' my "model" ', effort: ' high ', systemPrompt: "Don't stop", readOnly: true, readableDirectories: [`${cwd}/a b`] })),
    ...MODES.flatMap((permissionMode) => [{}, { resume: true, keepSessionPermissionMode: true }, { keepSessionPermissionMode: true }, { bypassAvailable: true }].map((more) => on({ ...more, permissionMode } as Options))),
    ...[{}, { readOnly: true }].flatMap((more) => [on({ ...more, browserAutomationEnabled: true }), on({ ...more, browserAutomationEnabled: true, systemPrompt: 'Draw.' }), on({ ...more, systemPrompt: '' })]),
    ...[ID, '', undefined].flatMap((sessionId) => [on({ sessionId, resume: true }), on({ sessionId })]),
    on({ sessionId: ID, resume: true, readOnly: true, prompt: 'Go on' }), on({ sessionId: ID, resume: true, readOnly: true, permissionMode: 'plan' } as Options),
    ...['opus', 'Opus', 'opus 5.5', 'claude-opus-5-5', 'sonnet[1m]', '  ', '', 'us.anthropic.claude-opus-5-5'].map((model) => on({ model, effort: model })),
    // A name that would start a second program, were its quote written as it is.
    ...['cmd.exe', 'pwsh'].map((shell) => on({ shell, model: 'x" & calc', effort: 'high" & calc' })),
    on({ nonInteractive: true, prompt: '--help' }), on({ prompt: '' }), on({ readableDirectories: [] }), on(mcp), on({ eventsOutputPath: '/s/1/events.jsonl' }), on({ statusOutputPath: '', ...mcp }),
  ];
};

const hook = (command: string, matcher = '') => [{ matcher, hooks: [{ type: 'command', command }] }];
interface Places { root: string; tree: string; home: string; session: string; separator: string }
const LINUX: Places = { root: '/p/app', tree: '/p/app/.kangentic/worktrees/fix', home: HOME, session: '/p/app/.kangentic/sessions/s 1', separator: '/' };
const WINDOWS: Places = { root: 'C:\\p\\app', tree: 'C:\\p\\app\\.kangentic\\worktrees\\fix', home: 'C:\\Users\\dev', session: 'C:\\p\\100% app\\sessions\\s 1', separator: '\\' };
const settingsLaunches = ({ root, tree, home, session, separator }: Places): Launch[] => {
  const under = (folder: string, ...names: string[]) => [folder, ...names].join(separator);
  const slashed = (files: Files): Files => Object.fromEntries([[under(home, 'x'), ''], ...Object.entries(files)].map(([file, text]) => [file.replaceAll('\\', '/'), text]));
  const own = (folder: string, name = 'settings.json') => under(folder, '.claude', name);
  const base = { agentPath: 'claude', shell: 'bash', permissionMode: 'default', statusOutputPath: under(session, 'status.json') } as Options;
  const inRoot = (files: Files, more: Options = {}): Launch => ({ options: { ...base, cwd: root, projectRoot: root, ...more }, files: slashed(files) });
  const inTree = (files: Files, more: Options = {}): Launch => inRoot(files, { cwd: tree, ...more });
  const events = { eventsOutputPath: under(session, 'events.jsonl') };
  const local = (value: unknown) => ({ [own(root, 'settings.local.json')]: typeof value === 'string' ? value : json(value) });
  const team = (value: unknown) => ({ [own(root)]: typeof value === 'string' ? value : json(value) });
  const trees = (value: unknown) => ({ [own(tree)]: typeof value === 'string' ? value : json(value) });
  const granted = (value: unknown) => ({ [own(tree, 'settings.local.json')]: typeof value === 'string' ? value : json(value) });
  const both = { ...team({ env: { A: '1' }, list: [1, 'a', { x: 1 }], other: true, permissions: { allow: ['Read'], deny: ['Bash(rm *)'], ask: ['Edit'], defaultMode: 'plan' } }), ...local({ env: { B: '2' }, list: ['a', 'b', { x: 1 }], permissions: { allow: ['Read', 'Write'], additionalDirectories: ['/x'] } }) };
  const permissions = [null, {}, 'text', 7, [], { allow: 'Read' }, { allow: null, deny: 5 }, { defaultMode: 'plan' }, { defaultMode: 42 }, { defaultMode: null }, { defaultMode: ['auto'] }, { defaultMode: 'auto', allow: ['a'] }, { defaultMode: 'bypassPermissions' }];
  return [
    inRoot({}), inRoot(both), inRoot(both, mcp), inTree(both), inTree({ ...both, ...trees({ permissions: { allow: ['Glob'] }, tui: 'default' }), ...granted({ permissions: { allow: ['Bash(ls)'], deny: ['x'] }, model: 'not read' }) }, mcp),
    ...['{', '[]', 'null', '5', '"x"', ''].flatMap((text) => [inRoot({ ...team({ a: 1 }), ...local(text) }), inTree({ ...team({ a: 1 }), ...trees(text) }), inTree({ ...team({ a: 1 }), ...granted(text) })]),
    ...permissions.flatMap((value) => [inRoot(team({ permissions: value })), inRoot(local({ permissions: value }), mcp), inTree({ ...team({ permissions: { deny: ['d'] } }), ...granted({ permissions: value }) })]),
    inRoot(team({ 2: 'b', 1: 'a', z: 1, statusLine: { type: 'static' }, a: 1.5, big: 1e21, 'é': '🚀' })),
    // The hooks of the user, beside the app's.
    inRoot({}, events), inRoot({ ...team({ hooks: { PreToolUse: hook('team', 'Bash'), Custom: hook('mine') } }), ...local({ hooks: { PreToolUse: hook('local'), Stop: hook('done') } }) }, events),
    ...[null, [], {}, 'text', { Stop: null }, { Stop: [] }, { Stop: 'ab' }].map((hooks) => inRoot({ ...team({ hooks }), ...local({ hooks: { Custom: hook('x') } }) }, events)),
    // What Claude kept in a worktree's own file is not read, but for its permissions.
    inTree({ ...team({ hooks: { Stop: hook('done') } }), ...granted({ hooks: { Stop: hook('stale'), Custom: hook('stale') }, permissions: { allow: ['Bash(ls)'] } }) }, events),
    inRoot({ ...team({ hooks: { Stop: 7 } }), ...local({ hooks: { Stop: hook('x') }, kept: false }) }), inRoot(team({ hooks: { Stop: 7 } }), events), inRoot(team({ hooks: { Custom: 7 } }), events),
    inRoot({}, { ...events, ...mcp, capturePromptText: true, sessionStartContext: 'You are "é🚀"\n%PATH% $HOME', editFolders: [under(root, '.kangentic', 'drawings', '1')], browserAutomationEnabled: true }),
    inRoot({}, { ...events, sessionStartContext: '', editFolders: [] }),
    inRoot({ ...team({ permissions: { deny: ['mcp__kangentic__*'], allow: ['mcp__github'] } }), [own(home)]: json({ permissions: { ask: ['mcp__github__create'], allow: ['mcp__docs__*', 'Artifact'] } }) }, { ...events, ...mcp }),
    ...[false, true].map((browserAutomationEnabled) => inRoot({ [under(root, '.mcp.json')]: json({ mcpServers: { 'e2e-browser': { command: 'npx', args: ['@playwright/mcp@latest'] }, docs: { url: 'https://docs.example.test' } } }), ...team({ permissions: { allow: ['mcp__e2e-browser'] } }) }, { ...events, browserAutomationEnabled })),
    // The app's server.
    ...[{ mcpServerEnabled: false }, { mcpServerEnabled: true }, { mcpServerUrl: '' }, { mcpServerToken: '' }, { mcpServerToken: undefined }].map((more) => inRoot({}, { ...events, ...mcp, ...more })),
    ...['http://127.0.0.1:4100/mcp/project-1', 'http://127.0.0.1:4100/mcp/project-1/answer-1', 'http://127.0.0.1:4100/mcp/project-1/workflow-1'].map((mcpServerUrl) => inRoot({}, { ...events, ...mcp, mcpServerUrl })),
    ...[{ allow: ['mcp__kangentic'] }, { allow: 'mcp__kangentic x' }, { allow: 'ab' }].map((value) => inRoot(team({ permissions: value }), mcp)),
    ...[null, {}, { allow: null }, { allow: [] }, { allow: ['mine'], environment: ['e'] }, 'text'].map((autoMode) => inRoot(team({ autoMode }), mcp)), inRoot(team({ autoMode: { allow: 5 } }), mcp), inRoot(team({ permissions: 5, autoMode: 5 }), mcp),
    // The account's folder, and the warning of the mode that asks for nothing.
    ...[under(home, '.kangentic-accounts', '1'), under(home, '.claude'), ''].map((accountFolder) => inRoot({}, { accountFolder })), inRoot(team({ autoMemoryDirectory: '/mine' }), { accountFolder: under(home, 'other') }),
    ...['bypassPermissions', 'plan'].map((permissionMode) => inRoot({}, { permissionMode, skipBypassWarning: true, bypassAvailable: true } as Options)),
    // A board task in bypass answers no warning for the user.
    inRoot({}, { permissionMode: 'bypassPermissions' } as Options),
  ];
};

/** The settings files of a project and a worktree, saved with a byte order mark as PowerShell 5.1 does. */
export const markedFiles = {
  'claude-marked-settings': {
    platform: 'linux', files: (input: Launch) => input.files ?? {}, call: command,
    inputs: each([LINUX.root, LINUX.tree].map((cwd): Launch => {
      const marked = (name: string, allow: string): Files => ({ [name]: `\ufeff${json({ permissions: { allow: [allow] } })}` });
      return {
        options: { agentPath: 'claude', shell: 'bash', permissionMode: 'default', cwd, projectRoot: LINUX.root, statusOutputPath: `${LINUX.session}/status.json` } as Options,
        files: { [`${HOME}/x`]: '', ...marked('/p/app/.claude/settings.json', 'Bash(team)'), ...marked('/p/app/.claude/settings.local.json', 'Bash(local)'), ...marked(`${LINUX.tree}/.claude/settings.local.json`, 'Bash(tree)') },
      };
    })),
  },
};

const SITE = 'C:\\Users\\dev\\site';
const elsewhere: Launch[] = [wslTarget('claude'), wslTarget('claude', 'mirrored'), sshTarget('/opt/my claude/claude')].flatMap((target): Launch[] => {
  const options = { agentPath: 'claude', cwd: SITE, projectRoot: SITE, shell: 'bash', permissionMode: 'plan', statusOutputPath: `${SITE}\\.kangentic\\sessions\\s 1\\status.json` } as Options;
  const events = { eventsOutputPath: `${SITE}\\.kangentic\\sessions\\s 1\\events.jsonl` };
  const files = { 'C:/Users/dev/site/.claude/settings.json': json({ hooks: { Stop: hook('mine') }, permissions: { allow: ['mcp__docs'] } }), 'C:/Users/dev/.claude/settings.json': json({ permissions: { allow: ['Artifact'] }, tui: 'default' }) };
  return [
    { target, options, files }, { target, options: { ...options, accountFolder: 'C:\\Users\\dev\\other', prompt: 'go "now"', model: 'opus' }, files },
    { target, files, options: { ...options, ...events, ...mcp, readableDirectories: [`${SITE}\\docs`], editFolders: [`${SITE}\\.kangentic\\drawings\\1`], sessionStartContext: 'Hello é🚀', capturePromptText: true, sessionId: ID, resume: true } },
  ];
});

const variableLaunches = (cwd: string, home: string, targets: CliTarget[]): Launch[] => {
  const options = { agentPath: 'claude', cwd, permissionMode: 'default' } as Options;
  const chose = (project: unknown, user: unknown): Files => ({ [`${home}/x`]: '', ...(project === undefined ? {} : { [`${cwd.replaceAll('\\', '/')}/.claude/settings.json`]: json({ tui: project }) }), ...(user === undefined ? {} : { [`${home}/.claude/settings.json`]: json({ tui: user }) }) });
  const choices = [undefined, null, 'auto', 'default', 'fullscreen', 7];
  const environments: Record<string, string>[] = [
    { CLAUDE_CODE_NO_FLICKER: '0' }, { CLAUDE_CODE_NO_FLICKER: ' Yes ' }, { CLAUDE_CODE_DISABLE_ALTERNATE_SCREEN: '1' }, { CLAUDE_CODE_DISABLE_ALTERNATE_SCREEN: 'off' }, { CLAUDE_CODE_DISABLE_ALTERNATE_SCREEN: 'no', CLAUDE_CODE_NO_FLICKER: 'on' }, { CLAUDE_CODE_DISABLE_ALTERNATE_SCREEN: 'TRUE', CLAUDE_CODE_NO_FLICKER: '1' },
    { CLAUDE_CODE_NO_FLICKER: '' }, { CLAUDECODE: '1', CLAUDE_CODE_NO_FLICKER: '0', CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG: '0' }, { CLAUDECODE: '', CLAUDE_CODE_NO_FLICKER: '0' }, { CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG: '0' }, { CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG: '' }, { FORCE_HYPERLINK: '0' }, { FORCE_HYPERLINK: '' },
  ];
  return [
    ...choices.flatMap((project) => choices.map((user) => ({ options, files: chose(project, user) }))),
    ...environments.flatMap((env) => [{ options, env, files: chose(undefined, undefined) }, { options, env, files: chose('default', undefined) }, ...targets.map((target) => ({ options, env, target, files: chose(undefined, undefined) }))]),
    { options: { ...options, projectRoot: '/p/root' }, files: { [`${home}/x`]: '', '/p/root/.claude/settings.json': json({ tui: 'default' }) } },
    // A resume gets the variables of a start.
    { options: { ...options, sessionId: ID, resume: true }, files: chose(undefined, undefined) },
  ];
};

// ---- the models

const compact = Object.values(servedModels.compact as unknown as Record<string, [string, string | null, string][]>).map((rows) => rows.map(([value, resolvedModel, displayName]) => ({ value, ...(resolvedModel === null ? {} : { resolvedModel }), displayName })));
const row = (value: unknown, resolvedModel?: unknown, displayName?: unknown) => ({ value, resolvedModel, displayName });
const modelLists: unknown[] = [
  servedModels.signedIn, ...compact, null, 'models', [], {}, [row('default', 'claude-opus-5-5')], [row('opusplan', 'claude-opus-5-5', 'Opus Plan Mode'), row('gateway', 'gateway', 'Gateway')], [row('team-claude-proxy', 'team-claude-proxy', 'Team Proxy')], [row('us.anthropic.claude-opus-5-5', 'us.anthropic.claude-opus-5-5', 'Opus')], [row('opus', 'claude-opus-5-5', 'Opus 5.5')],
  [null, 'opus', 5, [], row(42), row('has a space'), row(`claude-${'x'.repeat(300)}`), row('claude-opus-4-8', 'claude-opus-4-8'), row('claude-opus-4-8', 'claude-opus-4-8')], [row('__proto__', '__proto__', 'Planted')],
  ...['', ' ', ' Name ', 'x'.repeat(79), 'x'.repeat(80), 'x'.repeat(81), `${'x'.repeat(79)}🚀`, 7, null, 'a\nb', 'é🚀'].map((name) => [row('my-model', 'my-model', name)]), [row(' opus ', 'claude-opus-5-5'), row('sonnet', 'has a space'), row('haiku', 5), row('Opus', 'claude-opus-5-5')],
];

const RULE = '─'.repeat(200);
const HEADER = [' ▐▛███▛█   Claude Code v2.1.290', '▝▜██████▀  Opus 5.5 with high effort · Claude Max', ' ▝▝   ▝▝   ~\\AppData\\Local\\Temp\\kangentic-model-probe', '', '⚠ Safe mode: all customizations are disabled (CLAUDE.md, skills, plugins, hooks, MCP, agents, and more)', '  Restart without --safe-mode to re-enable', ''];
const ROWS = [
  '  Select model', '  Switch between Claude models. Your pick becomes the default for new sessions. For other/previous model names, specify with --model.', '', '  ❯ 1.  Default (recommended) ✔  Opus 5.5 · Best for everyday, complex tasks', '    2.  Opus 5.5                 For complex work and everyday tasks',
  '    3.  Fable 5.1                For your toughest challenges', '    4.  Sonnet 5.5               Most efficient for simpler tasks', '    5.  Haiku 4.5                Fastest for quick answers', '    6.  Sonnet 5                 Efficient for routine tasks', '    7.  Opus 5                   Best for everyday, complex tasks',
  '    8.  Fable 5                  Most capable for your hardest and longest-running tasks', '    9.  Opus 4.8                 Best for everyday, complex tasks', '  ↓ 10. Opus 4.7                 Best for everyday, complex tasks', '     … +2 models', '', '  ● High effort ←/→ to adjust', '', '  Enter to set as default · s to use this session only · Esc to cancel',
];
const lines = (...parts: string[]) => parts.join('\n');
const picker = (...rows: string[]) => lines('Select model', ...rows);
const BOX = lines(`╭${'─'.repeat(120)}╮`, '│ ❯ Try "how does <filepath> work?"', `╰${'─'.repeat(120)}╯`);
/** The screens of `claude-model-picker-probe.test.ts`, as Claude Code 2.1.290, 2.1.284 and 2.1.170 drew them, and its made-up ones. */
const screens = [
  lines(...HEADER, RULE, '❯ Try "how do I log an error?"', RULE), lines(...HEADER, RULE, '❯ /model', RULE, `  ❯ /model${' '.repeat(22)}Set the AI model for Claude Code (currently Opus 5.5)`), lines(...HEADER, '❯ /model', '', RULE, ...ROWS), lines(...HEADER, '❯ /model', '  ⎿  Kept model as Opus 5.5 (default)', '', RULE, '❯', RULE), BOX, BOX.replace('Try', '/model'),
  lines(RULE, '  Detected a custom API key in your environment', '  ANTHROPIC_API_KEY: sk-ant-...example-key-tail', '  Do you want to use this API key?', '    Yes', '  ❯ No (recommended)', '  Enter to confirm · Esc to cancel'),
  lines('', '  Select model', '    1. Default (recommended)  Opus 4.8 with 1M context · Best for everyday, complex tasks', '    2. Fable                  Fable 5 · Most capable for your hardest tasks · Uses your limits ~2× faster than Opus', '    3. Sonnet                 Sonnet 4.6 · Efficient for routine tasks', '    4. Haiku                  Haiku 4.5 · Fastest for quick answers', '  ❯ 5. Opus 4.8 ✔             Best for everyday, complex tasks (claude-opus-4-8)', '', '  Enter to set as default · Esc to cancel'),
  'Accessing workspace\n❯ 1. Yes, I trust this folder\n2. No, exit', '> Try "how do I log an error?"\n', '', '❯', ...[5, 9, 10].map((length) => `${'─'.repeat(length)}\n❯ Try "x"\n`), `${RULE}\n│❯ x`, `${RULE}\n│  ❯ x`,
  picker('  ❯ 1. Opus 4.8 ✔   Best for everyday tasks (claude-opus-4-8-20260101)'), picker('    1. Fable    Fable 5 · Most capable', '    2. Sonnet   Sonnet 4.6 · Efficient'), picker('    1. Custom    Configured by your organization', '    2. Haiku     Haiku 4.5 · Fastest'), picker('  ❯ 1.  Opus 5.5                 For complex work', '  ↑ 2.  Sonnet 5.5               Most efficient', '    3.  Haiku 4.5                Fastest'),
  lines('    1. Stale 9.9   Leftover row', 'Select model', '    1. Haiku       Haiku 4.5 · Fastest'), picker('    1. Default (recommended)  Opus 5.5 · Best', '  ❯ 2. Sonnet ✔               Sonnet 5.5 · Efficient'), picker('    1. Sonnet 4.6                Legacy', '    2. Sonnet 5.5                Most efficient', '    3. Sonnet 5                  Previous'), picker('    1. Opus (1M context)         Opus 5.5 with 1M context', '    2. Sonnet 4.6 (1M context)   Sonnet 4.6 with 1M context'),
  picker('    1. Default (recommended)     Opus 5.5 · Best', '    2. Opus Plan Mode            Use Opus 5.5 in plan mode, Sonnet 5.5 otherwise', '    3. Workhorse                 Sonnet 5.5 · Custom Sonnet model', '    4. claude-haiku-4-5          Custom Haiku model'), picker('1. Opus 10.12  x', '2.Opus 5', '٣. Opus 5', '3. ÉOpus 5.5', '4. Opus 5.5.1', '5. Opus 5 5'),
];
const FIRST = lines('  Select model', '  ❯ 1.  Default (recommended) ✔  Sonnet 5.5 · Efficient', '    2.  Sonnet 5.5               Most efficient', '  ↓ 3.  Sonnet 5                 Efficient', '     … +2 models');
const SECOND = lines('  Select model', '    2.  Sonnet 5.5               Most efficient', '    3.  Sonnet 5                 Efficient', '  ↓ 4.  Sonnet 4.6               Legacy', '     … +1 models');
const SCROLLED = lines('  Select model', '  ↑ 2.  Sonnet 5.5               Most efficient', '    3.  Haiku 4.5                Fastest', '  ❯ 4.  Sonnet 5                 Efficient');
const frames = [[FIRST, SECOND], [SECOND, FIRST], ['❯ 1. Yes, I trust this folder\n  2. No, exit', `    9.  Stale 9.9   Leftover\n${SECOND}`], ['  Select model\n  Loading models...', 'something else'], [], [FIRST, SCROLLED], [SCROLLED, FIRST], [SCROLLED], [picker('10. Ten', '9. Nine', '02. Two', '2. Again')]];
const tails = [
  lines('one', '', 'two', 'three  ', '   ', 'four', 'five', 'six', 'seven', ''), 'x'.repeat(500), `${'x'.repeat(158)}éé🚀`, 'Logged in as dev@example.com', '<a.b+c@d-e.example.co.uk>, x@y', '│   Welcome back Dev Example!   │', 'Welcome back Dev', 'ANTHROPIC_API_KEY: sk-ant-...ab+cd=ef', 'Using sk-ant-...ab+cd=ef from the environment', 'ANTHROPIC_API_KEY: gw-0123456789abcdefghij', 'x_API_KEY: a B_API_KEY:b', ' \n\t\n', '',
  'in C:\\Users\\dev\\repo and /home/dev/repo now',
];
const NOW = Date.UTC(2026, 0, 1);
const scan = { models: ['claude-opus-5-5'], aliases: [{ id: 'opus', resolvesTo: 'claude-opus-5-5' }] };
const kept = (more: object = {}, inScan: object = {}) => ({ cliPath: '/usr/bin/claude', fetchedAtMs: NOW - 1000, scan: { ...scan, ...inScan }, ...more });
const keptScans: unknown[] = [
  kept(), kept({ fetchedAtMs: NOW }), kept({ fetchedAtMs: NOW + 1 }), kept({ fetchedAtMs: 'x' }), kept({ fetchedAtMs: 0 }), kept({ fetchedAtMs: NOW - 0.5 }), kept({ fetchedAtMs: -1e300 }), kept({ fetchedAtMs: 1e300 }), kept({ cliPath: 5 }), kept({ cliPath: undefined }), kept({ scan: undefined }), kept({ scan: null }), kept({ scan: [] }), kept({ extra: 1 }), null, 5, 'x', [],
  ...[{ models: [] }, { models: 'x' }, { models: ['has a space'] }, { models: ['claude-opus-5-5', 5] }, { models: [''] }, { models: [`claude-${'x'.repeat(300)}`] }, { models: ['arn:aws:bedrock:us-west-2:111122223333:inference-profile/custom-7f3a', 'us.anthropic.claude-haiku-4-5-20251001-v1:0'] }].map((more) => kept({}, more)),
  ...[{ aliases: [] }, { aliases: null }, { aliases: [null] }, { aliases: ['opus'] }, { aliases: [{ id: 'opus' }] }, { aliases: [{ id: 'Opus' }] }, { aliases: [{ id: 'sonnet[1m]' }] }, { aliases: [{ id: 'opus', resolvesTo: null }] }, { aliases: [{ id: 'opus', resolvesTo: 'has a space' }] }, { aliases: [{ id: 5 }] }].map((more) => kept({}, more)),
  ...[{ displayNames: {} }, { displayNames: { a: 'A' } }, { displayNames: { a: 5 } }, { displayNames: null }, { displayNames: [] }, { displayNames: 'x' }].map((more) => kept({}, more)),
];

const assistant = (model: unknown) => `${json({ type: 'assistant', message: { model } })}\n`;
const inProject = (project: string, name: string) => `${HOME}/.claude/projects/${project}/${name}`;
const histories: Files[] = [
  {}, { [inProject('-a', 'notes.txt')]: assistant('claude-opus-5-5') }, { [inProject('-a', '1.jsonl')]: `${json({ type: 'summary' })}\n${json({ type: 'user', message: { model: 'no' } })}\n${assistant('claude-sonnet-5')}${assistant('claude-opus-5-5')}`, [inProject('-b', '2.jsonl')]: assistant('claude-Opus-4-8-20260101') + assistant('claude-opus-5-5') },
  { [inProject('-a', '1.jsonl')]: ['<synthetic>', '<half', 'half>', '', 5, null].map(assistant).join('') }, { [inProject('-a', '1.jsonl')]: `${assistant('claude-a')}{"type":"assistant","message":{"model":"cut` }, { [inProject('-a', '1.jsonl')]: `not json\nnull\n5\n${json({ type: 'assistant' })}\n${assistant('claude-b')}` },
];

// ---- whether a command arrived

const at = (offset: number) => new Date(NOW + offset).toISOString();
const slash = (name: string, args = '', more: object = {}) => ({ type: 'system', subtype: 'local_command', content: `<command-name>${name}</command-name>\n<command-message>x</command-message>\n<command-args>${args}</command-args>`, timestamp: at(10), ...more });
const queued = (content: unknown, more: object = {}) => ({ type: 'queue-operation', operation: 'enqueue', timestamp: at(10), content, ...more });
const said = (content: unknown, more: object = {}) => ({ type: 'user', message: { role: 'user', content }, timestamp: at(10), ...more });
type Check = [string | null, string, SlashVerifyMode | undefined];
const conversation = (...entries: unknown[]) => entries.map((entry) => (typeof entry === 'string' ? entry : json(entry))).join('\n');
const checks: Check[] = [
  ...[slash('/model', 'opus'), slash('/model', ' opus '), slash('/model', 'opus /effort high'), slash('/model'), slash('/model', 'opus', { timestamp: at(-51) }), slash('/model', 'opus', { timestamp: at(-50) }), slash('/model', 'opus', { timestamp: at(-49) }), slash('/model', 'opus', { timestamp: undefined }), slash('/model', 'opus', { timestamp: 'soon' }), slash('/model', 'opus', { timestamp: 5 }), said(slash('/model', 'opus').content), said([{ type: 'text', text: slash('/model', 'opus').content }]), queued('/model opus'), said('/model opus')]
    .flatMap((entry) => (['command-match', 'submitted', 'none', undefined] as const).map((mode): Check => [conversation(entry), '/model opus', mode])),
  ...['/clear', '/clear ', ' /clear', 'hello', '', '/', '/model  opus ', '/model\nopus'].flatMap((command) => (['command-match', 'submitted'] as const).map((mode): Check => [conversation(slash('/clear'), slash('/model', 'opus'), slash('/'), said('hello')), command, mode])),
  ...(['command-match', 'submitted'] as const).flatMap((mode): Check[] => [
    [null, '/clear', mode], ['', '/clear', mode], [null, 'hello', mode], [conversation(slash('/clear'), '{"cut', 'null', '[]', '5', ''), '/clear', mode], [conversation(slash('/clear'), slash('/other', '', { timestamp: at(-60) })), '/clear', mode], [conversation(slash('/clear'), slash('/other', '', { timestamp: at(500) })), '/clear', mode],
    [`${conversation(slash('/clear')).padEnd(300_000)}\n${conversation(said('x'))}`, '/clear', mode], [`${'x'.repeat(300_000)}\n${conversation(slash('/clear'))}`, '/clear', mode], [conversation({ ...slash('/clear'), content: '<command-name>/clear</command-name>' }), '/clear', mode], [conversation(slash('/clear')).replaceAll('\n', '\r\n'), '/clear', mode],
  ]),
  ...[queued(' a plain text '), queued('a plain text', { operation: 'dequeue' }), queued('a plain text', { operation: 'remove' }), queued(5), queued('more a plain text'), said('a plain text\n'), said([{ type: 'text', text: 'a plain ' }, { type: 'image' }, null, { type: 'text', text: 5 }, { type: 'text', text: 'text' }]), said([]), said([{ type: 'tool_result', content: 'a plain text' }]), said(null), { type: 'user', message: 'a plain text', timestamp: at(10) }, { type: 'assistant', message: { content: 'a plain text' }, timestamp: at(10) }].map((entry): Check => [conversation(entry), 'a plain text', 'submitted']),
];
const check = onDisk(async (text: string | null, command: string, mode: SlashVerifyMode | undefined) => {
  clearTranscriptTailCache();
  if (text !== null) put('/s/c.jsonl', text);
  return createSlashCommandVerifier('/s/c.jsonl')?.(command, NOW, mode);
});

// ---- what the adapter says, and its runs without a terminal

const facts = () => {
  const adapter = new ClaudeAdapter();
  const { runtime } = adapter;
  return {
    name: adapter.name, displayName: adapter.displayName, hooksRunNode: adapter.hooksRunNode, reportsCompaction: adapter.reportsCompaction, runsCallsInOrder: adapter.runsCallsInOrder, sessionType: adapter.sessionType, processNames: adapter.processNames, supportsCallerSessionId: adapter.supportsCallerSessionId, resumePromptDelivery: adapter.resumePromptDelivery, supportsWslCli: adapter.supportsWslCli, remoteCliName: adapter.remoteCliName, kangenticMcp: adapter.kangenticMcp,
    supportsReadOnlyLaunch: adapter.supportsReadOnlyLaunch, supportsPlanAutoApproval: adapter.supportsPlanAutoApproval, deliversSessionStartContext: adapter.deliversSessionStartContext, restoresPermissionModeOnResume: adapter.restoresPermissionModeOnResume, statedPermissionModeWinsOnResume: adapter.statedPermissionModeWinsOnResume, backgroundCommands: adapter.backgroundCommands, supportsReadableDirectories: adapter.supportsReadableDirectories, takesSystemPrompt: adapter.takesSystemPrompt,
    designModel: adapter.designModel, designEffort: adapter.designEffort, reportsRateLimits: adapter.reportsRateLimits, scopesTranscriptReadsByTime: adapter.scopesTranscriptReadsByTime, pastedImageNativeExtensions: adapter.pastedImageNativeExtensions, pastedImageReferenceTemplate: adapter.pastedImageReferenceTemplate, permissions: adapter.permissions, defaultPermission: adapter.defaultPermission, promptEndKeys: adapter.promptEndKeys, reportsAgentStart: adapter.reportsAgentStart,
    hungTurn: adapter.hungTurn, subagentSpawnToolName: adapter.subagentSpawnToolName, answerCapabilities: adapter.answerCapabilities, reportsTurnEnd: runtime.reportsTurnEnd, pasteQueuesMidTurn: runtime.pasteQueuesMidTurn, activity: runtime.activity.kind, statusFileIsFullRewrite: runtime.statusFile?.isFullRewrite, sessionHistoryIsFullRewrite: runtime.sessionHistory?.isFullRewrite, exitSequence: adapter.getExitSequence(),
    consoleCloseIsGraceful: (['win32', 'darwin', 'linux'] as const).map((platform) => adapter.consoleCloseIsGraceful(platform)), firstOutput: ['', 'x\x1b[?25l', '\x1b[?25h'].map((data) => adapter.detectFirstOutput(data)), verifiesPastes: adapter.getSubmissionVerifier('paste' as never) !== null,
  };
};
const hostFiles = (cliTarget: unknown) => new ClaudeAdapter().remoteTranscriptFiles({ agentSessionId: ID, cwd: SITE, cliTarget } as Parameters<ClaudeAdapter['remoteTranscriptFiles']>[0]);

type Answer = { retrieval?: AnswerFromContextOptions['retrieval']; streaming: boolean; model?: string | null; effort: string | null; place?: CliTarget };
const RUN = { linux: '/runs/1', win32: 'C:\\Users\\dev\\site\\runs\\1' };
const asked = onDisk((input: Answer) => {
  const directory = RUN[process.platform as 'linux' | 'win32'];
  const { args } = answerArgs({ ...input, directory });
  return { args, env: answerEnv(input.effort).env ?? {} };
});
const retrieval = { url: 'http://127.0.0.1:4100/mcp/p/answer-1', token: 'token-7d20' };
const answers: Answer[] = [undefined, retrieval].flatMap((given) => [true, false].flatMap((streaming) => ([[null, null], ['opus', 'low'], ['claude-opus-5-5', 'high'], ['', '']] as [string | null, string | null][]).map(([model, effort]) => ({ retrieval: given, streaming, model, effort }))));
const streams = [
  [json({ type: 'stream_event', event: { type: 'content_block_delta', index: 0, delta: { type: 'text_delta', text: 'Hé🚀' } } }) + '\n'],
  [json({ type: 'stream_event', event: { type: 'content_block_delta', index: 0, delta: { type: 'text_delta', text: 'one' } } }).slice(0, 40), json({ type: 'stream_event', event: { type: 'content_block_delta', index: 0, delta: { type: 'text_delta', text: 'one' } } }).slice(40) + '\r\nnot json\n\n', json({ type: 'assistant', message: { content: [{ type: 'tool_use', id: 't', name: 'mcp__kangentic__kangentic_search', input: { query: 'q' } }] } })],
  [json({ type: 'assistant', message: { content: [{ type: 'tool_use', id: 't', name: 'mcp__kangentic__kangentic_search', input: { query: 'q' } }] } }) + '\n' + json({ type: 'user', message: { content: [{ type: 'tool_result', tool_use_id: 't', content: 'r' }] } }) + '\n' + json({ type: 'result', result: 'done' }) + '\n'],
];

/** What a start writes when its hooks are listened to. A newer app asks them for more, so those are in `newer/`. */
const writesHooks = ({ options }: Launch): boolean => Boolean(options.eventsOutputPath);
const settings = (keeps: (input: Launch) => boolean) => Object.fromEntries(([
  ['claude-settings-linux', 'linux', settingsLaunches(LINUX)], ['claude-settings-windows', 'win32', settingsLaunches(WINDOWS)], ['claude-launch-elsewhere', 'win32', elsewhere],
] as [string, 'linux' | 'win32', Launch[]][]).map(([name, platform, launches]) => (
  [name, { platform, files: (input: Launch) => input.files ?? {}, call: command, inputs: each(launches.filter(keeps)) }])));
export const hookedLaunches = settings(writesHooks);

const linuxFolder = { [`${HOME}/x`]: '', '/runs/1/x': '' };
export default {
  'claude-versions': { call: (raw: string) => (Reflect.get(new ClaudeDetector(), 'config') as { parseVersion: (text: string) => string | null }).parseVersion(raw), inputs: each(['2.1.290 (Claude Code)', '2.1.290 (claude code) \n', '2.1.290', ' 2.1.290 ', '', ' ', '(Claude Code)', '2.1.290 (Claude Code) x', '1\n2 (Claude Code)']) },
  'claude-launch-linux': { platform: 'linux', files: { [`${HOME}/x`]: '' }, call: command, inputs: each(plainLaunches('/opt/my claude/claude', '/p/app')) },
  'claude-launch-windows': { platform: 'win32', files: { 'C:/Users/dev/x': '' }, call: command, inputs: each(plainLaunches('C:\\Program Files\\claude.exe', 'C:\\p\\app')) },
  ...settings((launch) => !writesHooks(launch)),
  'claude-launch-after-failure': {
    platform: 'linux',
    files: (input: Launch) => input.files ?? {},
    call: commands,
    inputs: [[{ mcpServerEnabled: false }, {}], [{ statusOutputPath: undefined }, {}], [{}, { mcpServerEnabled: false }], [{ mcpServerEnabled: true }]].map((later) => {
      const start = (cwd: string, session: string, more: Options): Options => ({ agentPath: 'claude', shell: 'bash', permissionMode: 'default', cwd, projectRoot: cwd, statusOutputPath: `/s/${session}/status.json`, ...mcp, ...more } as Options);
      const files = { '/broken/.claude/settings.json': json({ autoMode: { allow: 5 } }) };
      return [{ options: start('/broken', '0', {}), files }, ...later.map((more, index) => ({ options: start('/p', String(index + 1), more) }))] as [Launch, ...Launch[]];
    }),
  },
  'claude-variables-linux': { platform: 'linux', files: (input: Launch) => input.files ?? {}, call: variables, inputs: each(variableLaunches('/p/app', HOME, [])) },
  'claude-variables-windows': { platform: 'win32', files: (input: Launch) => input.files ?? {}, call: variables, inputs: each(variableLaunches('C:\\p\\app', 'C:/Users/dev', [wslTarget('claude'), sshTarget('claude')])) },
  'claude-model-lists': { call: mapSupportedModels, inputs: each(modelLists) },
  'claude-screens': { call: (screen: string) => [inputBoxPromptLine(screen), isSelectDialogShowing(screen), parseModelPickerScreen(screen)], inputs: each(screens) },
  'claude-frames': { call: mergePickerFrames, inputs: each(frames) },
  'claude-screen-tails': { call: probeScreenTail, inputs: each(tails) },
  'claude-kept-scans': { now: at(0), call: parsePersistedScan, inputs: each(keptScans) },
  'claude-same-cli': { platform: 'win32', call: isSameCli, inputs: [['C:\\n\\claude.cmd', 'C:\\n\\claude.cmd'], ['C:\\n\\claude.cmd', 'C:\\n\\claude.ps1'], ['C:\\n\\claude.cmd', 'C:\\n\\claude'], ['C:\\n\\claude.ps1', 'C:\\n\\claude.cmd'], ['C:\\n\\claude.CMD', 'C:\\n\\claude'], ['C:\\n\\claude.cmd', 'C:\\m\\claude'], ['/a/claude', '/b/claude']] as [string, string][] },
  'claude-history-models': { platform: 'linux', files: (files: Files) => ({ [`${HOME}/x`]: '', ...files }), call: onDisk((_files: Files) => discoverHistoricalModels(HOME)), inputs: each(histories) },
  'claude-command-checks': { now: at(1000), platform: 'linux', files: { '/s/x': '' }, call: check, inputs: checks },
  'claude-facts': { call: facts, inputs: [[]] as [][] },
  'claude-injections': { call: (spec: Partial<SettingsChangeSpec>) => new ClaudeAdapter().getInjectionSequence(spec as SettingsChangeSpec), inputs: each([{}, { model: 'opus', modelChanged: true, effort: 'high', effortChanged: true }, { model: 'opus', modelChanged: false, effort: 'high', effortChanged: true }, { model: 'opus', modelChanged: true }, { model: '', modelChanged: true, effort: '', effortChanged: true }, { model: null, modelChanged: true, effort: null, effortChanged: true }, { model: 'Opus 5.5', modelChanged: true }] as Partial<SettingsChangeSpec>[]) },
  'claude-host-transcripts': { platform: 'win32', files: { 'C:/Users/dev/x': '' }, call: onDisk(hostFiles), inputs: each([sshTarget('claude'), wslTarget('claude')]) },
  'claude-answer-args-linux': { platform: 'linux', files: linuxFolder, call: asked, inputs: each(answers) },
  'claude-answer-args-windows': { platform: 'win32', files: { 'C:/Users/dev/site/runs/1/x': '' }, call: asked, inputs: each([wslTarget('claude'), wslTarget('claude', 'mirrored')].map((place): Answer => ({ retrieval, streaming: true, effort: null, place }))) },
  'claude-answer-files': { platform: 'linux', files: linuxFolder, call: onDisk((directory: string) => [writeScopedMcpConfig(retrieval, directory), writeAnswerSettings(directory)]), inputs: each(['/runs/1']) },
  'claude-result-lines': { call: isResultLine, inputs: each(['{"type":"result"}', '{"type":"assistant","x":"result"}', '{"type":"result"', '"result"', 'null "result"', '', '{"result":1}', '[{"type":"result"}]', '\ufeff{"type":"result"}', '{"type":"result"}\u00a0', ' {"type":"result"}\r', '{"type":"result","result":"\\ud83d"}']) },
  'claude-answer-streams': { call: (chunks: string[]) => { const events: unknown[] = []; const forward = makeStreamForwarder((event) => events.push(withLast(event))); for (const chunk of chunks) forward(chunk); return events; }, inputs: each(streams) },
};
