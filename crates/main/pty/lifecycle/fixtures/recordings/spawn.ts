import * as accountHome from '../../../../../../src/main/pty/spawn/account-home-env';
import * as refused from '../../../../../../src/main/pty/spawn/agent-start-refused';
import { FISH_START_ARGS } from '../../../../../../src/main/pty/spawn/fish-start-args';
import * as ptySpawn from '../../../../../../src/main/pty/spawn/pty-spawn';
import * as remoteSpawn from '../../../../../../src/main/pty/spawn/remote-spawn';
import { resolveScriptInvocation } from '../../../../../../src/main/pty/spawn/script-invocation';
import * as launch from '../../../../../../src/main/pty/spawn/typed-launch';
import { typedLaunchInput, unreadShimStartOf } from '../../../../../../src/main/pty/spawn/typed-launch-input';
import { quoteArg } from '../../../../../../src/main/shared/paths';
import type { BatchShimGiveUpDetail, BatchShimLaunch } from '../../../../../../src/main/agent/shared/npm-shim-target';
import type { AgentParser } from '../../../../../../src/shared/types';
import { expand, foldAll } from './long-text';

type Environment = Record<string, string>;
type Platform = 'win32' | 'darwin' | 'linux';

const POWERSHELL = 'C:\\Program Files\\PowerShell\\7\\pwsh.exe';
const GIT_BASH = 'C:\\Program Files\\Git\\bin\\bash.exe';
const CMD = 'C:\\Windows\\System32\\cmd.exe';
const windowsShells = [POWERSHELL, 'powershell', GIT_BASH, CMD, 'cmd', 'wsl', 'wsl -d Ubuntu', 'WSL.exe  --distribution Debian ', 'wsl -d my-pwsh', 'C:\\tools\\nu.exe', 'C:\\msys\\fish.exe', 'C:\\tools\\cmder\\cmder.exe', ''];
const posixShells = ['/bin/bash', '/bin/zsh', '/bin/sh', '/usr/bin/dash', '/usr/bin/ksh', '/usr/bin/fish', '/opt/homebrew/bin/nu', '/usr/local/bin/pwsh', '/bin/tcsh', '/bin/csh', '/BIN/BASH', '/home/dev/cmd-tools/zsh'];
const allShells = [...windowsShells, ...posixShells];

const refusalOf = (error: refused.AgentStartRefusedError | null) => {
  if (error === null) return null;
  const shim = error instanceof refused.AgentBatchShimUnresolvedError ? { refusedFor: error.refusedFor, detail: error.shimDetail() } : null;
  return { name: error.name, message: error.message, reason: error.reason, agentName: error.agentName, shim };
};

interface LaunchCase {
  command: string;
  shell: string;
  platform: Platform;
  sessionDirectory: string | null;
  direct?: BatchShimLaunch | null;
  reassertEnv?: Environment;
  rawCommand?: boolean;
  giveUp?: BatchShimGiveUpDetail | null;
}

const typedLaunch = ({ direct = null, giveUp = { gaveUp: 'node_path' }, ...input }: LaunchCase) => {
  const command = expand(input.command);
  const seen: string[] = [];
  const sessionDirectory = input.sessionDirectory === null ? null : expand(input.sessionDirectory);
  const built = launch.buildTypedLaunch({ ...input, sessionDirectory, command, batchShimLaunch: (shimPath) => { seen.push(shimPath); return direct; } });
  const refusal = launch.launchRefusal({ command, shell: input.shell, platform: input.platform, typedLaunch: built, shimGiveUpDetailOf: () => giveUp });
  const withoutLaunch = launch.launchRefusal({ command, shell: input.shell, platform: input.platform, typedLaunch: null, shimGiveUpDetailOf: () => giveUp });
  return foldAll({ built, seen, refusal: refusalOf(refusal), withoutLaunch: refusalOf(withoutLaunch) });
};

const WINDOWS_SESSION = 'C:\\Users\\dev\\project\\.kangentic\\sessions\\session-1';
const POSIX_SESSION = '/home/dev/project/.kangentic/sessions/session-1';
const SHIM = 'C:\\tools\\npm\\claude.cmd';
const NODE: BatchShimLaunch = { program: 'C:\\tools\\npm\\node.exe', script: 'C:\\tools\\npm\\cli.js' };
const directs: BatchShimLaunch[] = [
  NODE,
  { program: 'node', script: 'C:\\tools\\npm\\cli.js' },
  { program: 'C:\\tools\\claude.exe', script: null },
  { program: 'C:\\tools\\%X%\\claude.exe', script: null },
  { program: 'pwsh', programArguments: ['-NoProfile', '-File'], script: 'C:\\tools\\npm\\claude.ps1', environment: { FOO: 'bar' }, unset: ['BAR'] },
  { program: 'C:/tools/npm/pwsh.exe', script: 'C:\\tools\\npm\\claude.ps1' },
];
const HOOK_STATE = 'hooks.state={"C:\\<session-flags>\\config.toml:pre_tool_use:0:0"={enabled=true},x=1}';
const values = [
  'Fix the <task> & ship', HOOK_STATE, "it's <here>", 'cost $5 `tick` <x>', 'say \u201Chi\u201D <now>', '50% done', 'a%b', 'a^b', 'a|b', 'a&b', 'a>b', 'a<b', 'a<b\u00a0c', 'a<b\tc', 'Fix "a <b> & c" now', 'plain', '', 'two\nlines <x>', 'café 日本語 \u{1F389} a&b',
];
const windowsCase = (shell: string, command: string, more: Partial<LaunchCase> = {}): LaunchCase => ({ command, shell, platform: 'win32', sessionDirectory: WINDOWS_SESSION, ...more });
const shimHead = (shell: string): string => quoteArg(SHIM, shell);
/** A command that takes this many characters typed, most of them more than one byte. */
const ofCharacters = (shell: string, characters: number, tail = ''): string => {
  const head = `${shimHead(shell)} -- `;
  const typed = launch.buildTypedLaunch({ command: `${head}${quoteArg(`å b${tail}`, shell)}`, shell, platform: 'win32', sessionDirectory: WINDOWS_SESSION, rawCommand: true, batchShimLaunch: () => null }).typedLine;
  return `${head}${quoteArg(`å b<日*${characters - typed.length - 1}>${tail}`, shell)}`;
};

const launchInputs = (): LaunchCase[] => [
  // Short and long, in every shell.
  ...windowsShells.flatMap((shell) => ['claude --resume abc', '"C:\\Program Files\\agent\\agent.exe" --flag', `'C:\\Program Files\\agent\\agent.exe' <x*2000>`, 'agent <é*500>', '  agent  <x*9000>'].map((command) => windowsCase(shell, command))),
  ...posixShells.flatMap((shell) => ['claude --resume abc', '"/opt/homebrew/opt/node@22/bin/agent" <x*2000>', 'agent <é*500>', '"C:\\tools\\agent.exe" --flag'].map((command): LaunchCase => ({ command, shell, platform: 'linux', sessionDirectory: POSIX_SESSION }))),
  // The budget at the exact byte.
  ...[899, 900, 901].map((bytes): LaunchCase => ({ command: `agent <x*${bytes - 'clear; agent \r'.length}>`, shell: '/bin/zsh', platform: 'linux', sessionDirectory: POSIX_SESSION })),
  ...[6999, 7000, 7001].map((bytes) => windowsCase(CMD, `agent <x*${bytes - 'cls & agent \r'.length}>`)),
  // Folders.
  ...[null, '/projects/two  spaces/session-1', '/p/<x*300>', "/it's/$HOME", '/a/../b/'].map((sessionDirectory): LaunchCase => ({ command: 'agent <x*2000>', shell: '/bin/zsh', platform: 'linux', sessionDirectory })),
  ...['wsl -d Ubuntu', 'wsl', 'wsl -d my-pwsh'].flatMap((shell) => ['\\\\server\\share\\s', '\\\\wsl.localhost\\Debian\\home\\dev\\s', '\\\\wsl.localhost\\ubuntu\\home\\dev\\s', '\\\\wsl$\\my-pwsh\\home\\dev\\s', 'D:\\s'].map((sessionDirectory) => windowsCase(shell, 'agent <x*5000>', { sessionDirectory }))),
  ...[null, 'C:\\Users\\dev\\%X%dir', 'C:\\Users\\dev\\a^b', 'C:\\Users\\dev\\two  spaces', 'C:\\Users\\dev\\café'].map((sessionDirectory) => windowsCase(CMD, 'agent <x*9000>', { sessionDirectory })),
  // What cmd reads in its file.
  ...['100% of %PATH% in C:\\dir\\%HOME% ', 'a&b|c<d>e(f)g^h "i" & del /q * ', 'C:\\dir\\\\%X% '].map((prompt) => windowsCase(CMD, `agent.exe ${quoteArg(prompt, CMD)} <x*8000>`)),
  windowsCase(CMD, 'agent.exe 50% <x*8000>'), windowsCase(CMD, 'agent.exe "a^b <x*8000>"'), windowsCase(CMD, ' <x*8000>'), windowsCase(CMD, '"unclosed <x*8000>'), windowsCase(CMD, "'' <x*8000>"), windowsCase(CMD, 'agent.exe "a\nb" <x*8000>'),
  // A shim.
  ...directs.flatMap((direct) => [windowsCase(CMD, `"${SHIM}" --session-id abc "<x*8000>"`, { direct }), windowsCase(POWERSHELL, `"${SHIM}" -- <x*7000>`, { direct }), windowsCase(GIT_BASH, `'${SHIM}' -- <x*7000>`, { direct, sessionDirectory: null }), windowsCase(CMD, `"${SHIM}" --resume abc`, { direct })]),
  windowsCase(CMD, '"C:\\tools\\"^%"X"^%"\\claude.cmd" "<x*8000>"', { direct: NODE }), windowsCase(CMD, '"C:\\tools\\\\\\"^%"X"^%"\\claude.cmd" "<x*8000>"', { direct: NODE }),
  ...[CMD, POWERSHELL, GIT_BASH, 'wsl -d Ubuntu', 'C:\\tools\\nu.exe', 'C:\\msys\\fish.exe'].flatMap((shell) => [{}, { rawCommand: true }, { giveUp: null }, { direct: NODE }].map((more) => windowsCase(shell, `${shimHead(shell)} --session-id abc -- <x*7000>`, more))),
  windowsCase(POWERSHELL, `"${SHIM}" <x*7000> %PATH%`), windowsCase(CMD, `"${SHIM}" <x*7000>`, { giveUp: { gaveUp: 'unparsed', shape: 'env_var_path' } }), windowsCase(CMD, `"${SHIM}" <x*7000>`, { giveUp: { gaveUp: 'target_ps1', ps1: 'no_program' } }),
  ...[POWERSHELL, GIT_BASH].flatMap((shell) => values.flatMap((value) => [{}, { direct: NODE }, { rawCommand: true }].map((more) => windowsCase(shell, `${shimHead(shell)} -c ${quoteArg(value, shell)}`, more)))),
  windowsCase(GIT_BASH, `'${SHIM}' ${quoteArg('a"b', GIT_BASH)} ${quoteArg('x <y> z', GIT_BASH)}`), windowsCase(POWERSHELL, `"${SHIM}" --in < input.txt > out.txt`, { rawCommand: true }), windowsCase(POWERSHELL, `"${SHIM}" "unclosed a < b`),
  ...[POWERSHELL, GIT_BASH, CMD].flatMap((shell) => [7000, 7001].flatMap((characters) => [{}, { direct: NODE }, { rawCommand: true }].map((more) => windowsCase(shell, ofCharacters(shell, characters), more)))),
  windowsCase(POWERSHELL, ofCharacters(POWERSHELL, 7000, ' 50%')),
  // The account's variables, set again before the command.
  ...posixShells.map((shell): LaunchCase => ({ command: 'claude', shell, platform: 'linux', sessionDirectory: null, reassertEnv: { CLAUDE_CONFIG_DIR: '/accounts/account two' } })),
  { command: 'agent <x*2000>', shell: '/bin/zsh', platform: 'linux', sessionDirectory: POSIX_SESSION, reassertEnv: { CLAUDE_CONFIG_DIR: '/a' } },
  // Too long for the shell.
  windowsCase(CMD, 'agent <x*8200>'), windowsCase(POWERSHELL, `"${SHIM}" <x*8200>`), windowsCase(POWERSHELL, 'agent <x*32800>'), { command: 'agent <x*131072>', shell: '/bin/bash', platform: 'linux', sessionDirectory: POSIX_SESSION },
];

const limits: [string, number][] = [[POWERSHELL, 32_766], [CMD, 8_191], [GIT_BASH, 32_762]];

const reassert = [
  { CLAUDE_CONFIG_DIR: '/home/dev/.config/kangentic/accounts/claude/account two' }, { 'BAD NAME': 'x', 'A;B': 'y', GOOD_NAME: 'z', '1A': 'n', É: 'n' }, { CLAUDE_CONFIG_DIR: '/home/dev/my  accounts/ x' }, { NOTE: "it's" }, { LF_VAR: 'a\nb', CR_VAR: 'a\rb', KEPT_ONE: '/x', KEPT_TWO: '/y' }, {}, undefined,
];

const inherited = (environment: Environment, call: () => unknown): unknown => {
  const before = { ...process.env };
  for (const name of Object.keys(process.env)) delete process.env[name];
  Object.assign(process.env, environment);
  try {
    return call();
  } finally {
    for (const name of Object.keys(process.env)) delete process.env[name];
    Object.assign(process.env, before);
  }
};
const spawnEnvironments: [Environment, Environment | undefined, string[]][] = [
  [{}, undefined, []], [{ TERM: '' }, undefined, []], [{ TERM: 'screen' }, undefined, []], [{ TERM: 'screen' }, { TERM: 'xterm' }, []], [{}, { TERM: '' }, []],
  [{ PATH: '/usr/bin' }, { CLAUDECODE: '1', OTHER: 'kept', CLAUDE_CODE_CHILD_SESSION: '1', CLAUDE_CODE_SESSION_ID: 'parent', CLAUDE_CODE_ENTRYPOINT: 'cli' }, []],
  [{ CLAUDE_CODE_NO_FLICKER: '1', CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG: '1' }, { OTHER: 'kept' }, []], [{ CLAUDE_CODE_NO_FLICKER: '1' }, { CLAUDE_CODE_DISABLE_ALTERNATE_SCREEN: '1', CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG: '0' }, []],
  [{ KANGENTIC_MCP_URL: 'http://127.0.0.1:4100/outer', KANGENTIC_MCP_TOKEN: 'outer' }, { OTHER: 'kept' }, []], [{ KANGENTIC_MCP_URL: 'http://127.0.0.1:4100/outer' }, { KANGENTIC_MCP_URL: 'http://127.0.0.1:4100/own', KANGENTIC_MCP_TOKEN: 'own' }, []], [{ KANGENTIC_MCP_TOKEN: 'outer' }, {}, ['KANGENTIC_MCP_TOKEN']],
  [{}, { CLAUDE_CODE_USE_BEDROCK: '1', CLAUDE_CODE_SESSION_ID: 'parent' }, ['CLAUDE_CODE_USE_BEDROCK']],
  [{ CLAUDECODE: '1', NO_COLOR: '1' }, { OTHER: 'kept' }, ['NO_COLOR']], [{ CLAUDECODE: '1', NO_COLOR: '1' }, undefined, ['SOMETHING_ELSE']], [{ NO_COLOR: '1' }, { CLAUDECODE: '1' }, []], [{ NO_COLOR: '1' }, {}, []], [{ CLAUDECODE: '1' }, { NO_COLOR: '1' }, []], [{ NO_COLOR: '1' }, { CLAUDECODE: '' }, []],
  [{ CLAUDE_CODE_ALT_SCREEN_FULL_REPAINT: '0', CLAUDE_CODE_SCROLL_SPEED: '5' }, undefined, []], [{}, { CLAUDE_CODE_SCROLL_SPEED: '5', ANTHROPIC_API_KEY: 'sk-test', CLAUDE_CODEX: 'kept', CLAUDE_CODE_: 'gone' }, []],
  [{ CHROME_CRASHPAD_PIPE_NAME: 'pipe' }, { OTHER: 'kept' }, []], [{}, { chrome_crashpad_pipe_name: 'pipe' }, []],
  // A key in the user's own environment reaches the agent.
  [{ ANTHROPIC_API_KEY: 'sk-test', OPENAI_API_KEY: 'sk-test' }, { OTHER: 'kept' }, []],
];

const cwds = ['/home/dev/project', '\\\\server\\share\\project', '\\\\server\\share\\%TEMP%', '\\\\server\\share\\[x]', 'C:\\Users\\dev\\[foo]\\bar', "C:\\Users\\dev\\[o'brien]\\bar", 'C:\\Users\\dev\\[Bob\u2019s]\\bar', 'C:\\Users\\dev\\project', 'C:\\Users\\dev\\only]'];

const folderAgent = (homeEnvVars: string[] | null, kind = 'folder') => ({ accounts: homeEnvVars === null ? undefined : { kind, homeEnvVars } }) as unknown as AgentParser;

const shimFile = (...lines: string[]): string => ['@echo off', ...lines, ''].join('\r\n');
const shimFiles: Record<string, string> = {
  [SHIM]: shimFile('"%~dp0claude.exe" %*'), 'C:\\tools\\npm\\claude.exe': '', 'C:\\tools\\npm\\odd.cmd': shimFile('exit /b 1'),
};
interface SourceCase { homeEnvVars: string[] | null; noAgent?: boolean; env?: Environment; statusOutputPath?: string; eventsOutputPath?: string; command: string; shell: string }
const sources: SourceCase[] = [
  { homeEnvVars: ['AGENT_HOME'], env: { AGENT_HOME: '/accounts/2', OTHER: 'x' }, statusOutputPath: 'C:\\s\\one\\status.json', eventsOutputPath: 'C:\\s\\two\\events.jsonl', command: 'agent <x*9000>', shell: CMD },
  { homeEnvVars: null, statusOutputPath: '', eventsOutputPath: 'C:\\s\\two\\events.jsonl', command: 'agent <x*9000>', shell: CMD },
  { homeEnvVars: null, command: 'agent <x*9000>', shell: CMD },
  ...[false, true].flatMap((noAgent) => ['a&b', '<x*7000>', 'plain'].flatMap((text) => ['claude.cmd', 'odd.cmd', 'gone.cmd'].map((name): SourceCase => ({ homeEnvVars: null, noAgent, statusOutputPath: 'C:\\s\\one\\status.json', command: `"C:\\tools\\npm\\${name}" ${text}`, shell: POWERSHELL })))),
  { homeEnvVars: null, command: '"C:\\tools\\npm\\odd.cmd" <日*3000>', shell: POWERSHELL },
];

export const recordings = {
  'fish-start-args': { call: () => FISH_START_ARGS, inputs: [[]] },
  'start-blocked-reason': {
    call: (cwd: string) => [refused.startBlockedReasonForCwd(cwd), refusalOf(new refused.AgentCwdMissingError(cwd))],
    inputs: ['C:\\p\\.kangentic\\worktrees\\fix', '/p/.kangentic/worktrees/fix', '/p/.kangentic\\worktrees/fix', '/p/.kangentic/worktrees', '/p/xkangentic/worktrees/a', '/p/.kangentic/x/worktrees/a', '', '/café'].map((cwd) => [cwd]),
  },
  'shell-args': { call: ptySpawn.resolveShellArgs, inputs: [...allShells, ' wsl.EXE  -d  Ubuntu ', 'WSL', 'C:\\my cmd tools\\zsh.exe', 'C:\\Windows\\System32\\wsl.exe'].map((shell) => [shell]) },
  'script-invocation': { call: resolveScriptInvocation, inputs: allShells.flatMap((shell) => ['npm test', 'echo "a & b"\nexit 3'].map((script) => [shell, script])) },
  'spawn-env': {
    call: (environment: Environment, own: Environment | undefined, shimKeys: string[]) => Object.entries(inherited(environment, () => ptySpawn.buildSpawnEnv(own, new Set(shimKeys))) as Environment),
    inputs: spawnEnvironments,
    platform: 'linux',
  },
  'spawn-cwd': {
    call: (requestedCwd: string, _there: boolean, shellName: string, platform: Platform) => {
      const { effectiveCwd, cwdFixupCommand } = ptySpawn.resolveSpawnCwd({ requestedCwd, shellName, platform });
      return { atHome: effectiveCwd !== requestedCwd, cwdFixupCommand };
    },
    files: (requestedCwd: string, there: boolean): Record<string, string> => (there ? { [`${requestedCwd}\\here`]: '' } : {}),
    inputs: cwds.flatMap((cwd) => ['cmd.exe', 'powershell', 'pwsh', POWERSHELL.toLowerCase(), 'c:\\tools\\cmder\\cmder.exe', '/bin/bash', 'wsl -d ubuntu'].flatMap((shell) => [[cwd, true, shell, 'win32'], [cwd, true, shell, 'linux'], [cwd, false, shell, 'win32']])),
    platform: 'win32',
  },
  'command-line-limit': { call: launch.commandLineLimit, inputs: allShells.flatMap((shell) => ['C:\\bin\\claude.exe', 'C:\\npm\\claude.CMD', 'C:\\npm\\claude.bat', 'C:\\npm\\claude.ps1'].flatMap((program) => (['win32', 'darwin', 'linux'] as const).map((platform) => [{ program, shell, platform }]))) },
  'command-fits-shell': {
    call: (command: string, shell: string, platform: Platform) => launch.commandFitsShell({ command: expand(command), shell, platform }),
    inputs: [
      ...limits.flatMap(([shell, limit]) => [0, 1, 2].map((past) => [`"C:\\bin\\claude.exe" <x*${limit - 21 + past}>`, shell, 'win32'])),
      ...['"', "'"].flatMap((quote) => [0, 1].map((past) => [`${quote}C:\\Program Files\\npm\\claude.cmd${quote} <x*${8_191 - 35 + past}>`, POWERSHELL, 'win32'])),
      ['claude <`n*16383>', 'pwsh', 'win32'], ['claude <`n*32759>', 'pwsh', 'win32'], ['claude <`n*32760>', 'pwsh', 'win32'], ['claude <`*65519>', 'pwsh', 'win32'], ['claude <"*16384>', GIT_BASH, 'win32'], ['claude <"*16379>', GIT_BASH, 'win32'], ['claude <"^%"*2048>', 'cmd.exe', 'win32'],
      ["'C:\\Users\\O'\\''Brien\\npm\\claude.cmd' <x*8191>", GIT_BASH, 'win32'], ["'C:\\npm\\claude.cmd <x*8191>", GIT_BASH, 'win32'], ['"C:\\npm\\claude.cmd <x*8191>', POWERSHELL, 'win32'], ['  C:\\npm\\claude.cmd <x*8191>', POWERSHELL, 'win32'], ['C:\\npm\\claude.cmd', POWERSHELL, 'win32'], ['', POWERSHELL, 'win32'],
      ['claude <x*131065>', '/bin/bash', 'linux'], ['claude <x*131066>', '/bin/bash', 'linux'], ['claude <日*43688>', '/bin/bash', 'linux'], ['claude <日*43689>', 'wsl -d Ubuntu', 'win32'], ['claude <日*43690>', '/bin/zsh', 'darwin'], ['claude <日*30000>', GIT_BASH, 'win32'], ['claude <\u{1F389}*16379>', POWERSHELL, 'win32'], ['claude <\u{1F389}*16380>', POWERSHELL, 'win32'],
    ],
  },
  'env-reassert-prelude': { call: launch.buildEnvReassertPrelude, inputs: reassert.flatMap((env) => allShells.flatMap((shell) => (['linux', 'win32'] as const).map((platform) => [env, shell.toLowerCase(), platform]))) },
  'shell-argument-values': {
    call: (text: string, shellName: string) => [launch.shellArgumentValues(text, shellName), launch.cmdWouldActOn(text, shellName)],
    inputs: [POWERSHELL.toLowerCase(), GIT_BASH.toLowerCase()].flatMap((shell) => [
      ...values.map((value) => ` --flag ${quoteArg(value, shell)}`), ' "unclosed <x', " 'unclosed", ' "a""b" x', " 'a''b' c", ' "a`nb`tc`rd`qe" x', ' a`n b` c `', ' "a\\"b\\\\c\\$d\\`e\\f"', ' a\\ b\\', ' "\\', ' "`', ' \u201Ca\u201E\u201Db\u201D', ' a\u00a0b\ufeffc', '', '   ', " ''", ' ""', ' a"b c"d\'e f\'g', ' "a"%b',
    ].map((text) => [text, shell])),
  },
  'typed-launch': { call: typedLaunch, inputs: launchInputs().map((input) => [input]), platform: 'win32' },
  'launcher-file-path': { call: launch.launcherFilePath, inputs: allShells.flatMap((shell) => [[shell, WINDOWS_SESSION, 'win32'], [shell, POSIX_SESSION, 'linux'], [shell, `${POSIX_SESSION}/../x\\y`, 'linux']]), platform: 'win32' },
  'account-home-env': {
    call: (homeEnvVars: string[] | null, kind: string, env: Environment | undefined, hasAgent: boolean) => accountHome.accountHomeEnvOf({ agentParser: hasAgent ? folderAgent(homeEnvVars, kind) : undefined, env }),
    inputs: [
      [['AGENT_HOME'], 'folder', { AGENT_HOME: '/a', OTHER: 'x' }, true], [['B', 'A', 'C'], 'folder', { A: '1', B: '', D: '4' }, true], [['AGENT_HOME'], 'folder', { OTHER: 'x' }, true], [['AGENT_HOME'], 'folder', undefined, true],
      [['AGENT_HOME'], 'folder', { AGENT_HOME: '/a' }, false], [['AGENT_HOME'], 'key-file', { AGENT_HOME: '/a' }, true], [null, 'folder', { AGENT_HOME: '/a' }, true], [[], 'folder', { AGENT_HOME: '/a' }, true],
    ],
  },
  'typed-launch-input': {
    call: (source: SourceCase) => {
      const agentParser = folderAgent(source.homeEnvVars);
      const input = { ...source, agentParser: source.noAgent ? undefined : agentParser };
      const command = expand(source.command);
      const unread = source.noAgent ? null : [false, true].map((onHost) => unreadShimStartOf({ ...input, agentParser, command, onHost }));
      return foldAll({ built: launch.buildTypedLaunch(typedLaunchInput(input, command, source.shell)), unread });
    },
    files: shimFiles,
    inputs: sources.map((source) => [source]),
    platform: 'win32',
  },
  'remote-spawn': {
    call: (task: { taskId: string; processTag?: string; env?: Environment }, shellName: string, command: string, sessionDirectory: string | null, graceful: Platform[] | null) => {
      const agentParser = graceful === null ? undefined : { consoleCloseIsGraceful: (platform: Platform) => graceful.includes(platform) } as unknown as AgentParser;
      const { typedLaunch: build, ...plan } = remoteSpawn.planRemoteSpawn({ ...task, env: task.env, agentParser }, { hostId: 'host-a', cwd: '/home/dev/api', shellName });
      return foldAll({ ...plan, launch: build(expand(command), sessionDirectory) });
    },
    inputs: [
      ...['bash', 'zsh', 'sh', 'nu', 'fish', 'csh', 'tcsh', 'pwsh', 'cmd', 'wsl'].flatMap((shell) => ["claude --model 'opus'", '"C:\\tools\\agent.exe" --flag', '"/opt/claude" <x*900>'].map((command) => [{ taskId: 'task-9' }, shell, command, '/home/dev/api/.kangentic/sessions/task-9', null])),
      [{ taskId: 'task-9', processTag: 'tag-1', env: { TERM: 'screen', A: '1' } }, 'bash', 'claude <x*900>', null, ['linux']], [{ taskId: 'task-9', processTag: '', env: { TERM: '', WSLENV: 'A/u' } }, 'bash', 'claude', null, ['win32', 'darwin']], [{ taskId: 'task-9', env: { KANGENTIC_TASK_ID: 'old', B: '2' } }, 'bash', 'claude', null, []],
    ],
    platform: 'win32',
  },
};
