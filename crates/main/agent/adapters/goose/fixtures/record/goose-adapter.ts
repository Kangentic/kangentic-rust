import fs from 'node:fs';
import path from 'node:path';

import { GooseAdapter } from '../../../../../../../src/main/agent/adapters/goose/goose-adapter';
import { buildGooseHooks, gooseWindowsHookPath } from '../../../../../../../src/main/agent/adapters/goose/hook-manager';
import { resumedRelayName } from '../../../../../../../src/main/agent/adapters/goose/mcp-relay';
import type { GooseSavedExtension } from '../../../../../../../src/main/agent/adapters/goose/session-store';
import type { SpawnCommandOptions } from '../../../../../../../src/main/agent/agent-adapter';
import { insert, withStore } from '../../../opencode/fixtures/record/database';

type Options = Omit<Partial<SpawnCommandOptions>, 'cliTarget'>;
type Launch = [options: Options, environment: Record<string, string>, config: string | null, sql: string[]];

const NAME = '6f0c1a52-4c1e-4b6e-9d7f-0a1b2c3d4e5f';
const mcp = { mcpServerUrl: 'http://127.0.0.1:4100/mcp/project/session', mcpServerToken: 'token-7d20' };
const saved = (extensions: unknown, data?: string) => [
  'CREATE TABLE sessions (id TEXT PRIMARY KEY, name TEXT, extension_data TEXT)',
  insert('sessions', { id: '20261210_1', name: NAME, extension_data: data ?? JSON.stringify({ 'enabled_extensions.v0': { extensions } }) }),
];

// The relay's path is where this checkout is, so the answer names another folder.
const elsewhere = (command: string) => command.replace(/node \S*?mcp-relay-bridge\.js/, 'node /app/mcp-relay-bridge.js');

const launch = (options: Options, environment: Record<string, string>, config: string | null, sql: string[]) => {
  const own = process.env;
  process.env = { ...environment };
  try {
    const root = environment.GOOSE_PATH_ROOT;
    const put = (file: string, text: string) => {
      fs.mkdirSync(path.dirname(file), { recursive: true });
      fs.writeFileSync(file, text);
    };
    if (config !== null) put(path.join(root, 'config', 'config.yaml'), config);
    if (sql.length > 0) put(path.join(root, 'data', 'sessions', 'sessions.db'), '');
    const adapter = new GooseAdapter();
    const whole = { taskId: 'task-1', permissionMode: 'default', ...options } as SpawnCommandOptions;
    // With an events file the command also writes the hooks, which hold this checkout's path too.
    const command = withStore(sql, () => adapter.buildCommand({ ...whole, eventsOutputPath: undefined })) as string;
    return { command: elsewhere(command), env: adapter.buildEnv(whole), model: adapter.configuredModelFromCommand(command)?.id ?? null };
  } finally { process.env = own; }
};

const PROMPT = 'Fix the "broken" test\r\nit\'s 100% $HOME `x` é🚀\\';
const SHELLS = [undefined, '', 'bash', '/usr/bin/zsh', 'fish', 'nu', 'powershell', 'pwsh.exe', 'cmd', 'C:\\Windows\\System32\\cmd.exe', 'wsl.exe -d Ubuntu'];
const header = 'GOOSE_PROVIDER: openai\nextensions:\n  developer:\n    enabled: true\n    type: builtin\n    name: developer\n';
const entry = (key: string, name: string) => `  ${key}:\n    enabled: true\n    type: stdio\n    name: ${name}\n    cmd: npx\n`;
const configs = [header, header + entry('kangentic', 'Team tools'), header + entry('team-tools', 'Kangentic'), header + entry('team-tools', '"kangentic"'), header + entry('team', "'Kan gentic' # mine"),
  `${header}${entry('team-tools', 'Team tools')}    description: uses kangentic\n    # kangentic is the app\n`, (header + entry('kangentic', 'x') + entry('kangentic_2', 'y')).replaceAll('\n', '\r\n'), 'kangentic:\n', '\tkangentic\n', ''];

const launches = (agentPath: string, root: string): Launch[] => {
  const base = { agentPath, cwd: '/projects/my-app' };
  const env = { GOOSE_PATH_ROOT: root };
  const on = (options: Options, config: string | null = null, sql: string[] = []): Launch => [{ ...base, ...options }, env, config, sql];
  return [
    ...SHELLS.flatMap((shell) => [
      on({ shell, prompt: PROMPT, sessionId: NAME, model: ' my model ', ...mcp }), on({ shell, sessionId: NAME, resume: true, model: 'gpt-4o' }), on({ shell, prompt: 'go', nonInteractive: true }),
    ]),
    ...(['plan', 'dontAsk', 'default', 'acceptEdits', 'auto', 'bypassPermissions', 'someRetiredMode'] as SpawnCommandOptions['permissionMode'][]).map((permissionMode) => on({ permissionMode })),
    on({ prompt: '', sessionId: '', resume: true, model: '  ' }), on({ prompt: 'run it with --model gpt-4o please', shell: 'bash' }),
    ...[{ mcpServerEnabled: false }, { mcpServerEnabled: true }, { mcpServerUrl: '' }, { mcpServerToken: undefined }].map((options) => on({ shell: 'bash', ...mcp, ...options })),
    ...configs.map((config) => on({ shell: 'bash', sessionId: NAME, ...mcp }, config)),
    ...[saved([{ type: 'platform', name: 'developer' }]), saved([{ name: 'Kan gentic', args: ['/gone/mcp-relay-bridge.js'] }]), saved([], '{}'), saved([], 'null'), []].flatMap((sql) => [null, configs[1]].map((config) => on({ shell: 'bash', sessionId: NAME, resume: true, ...mcp }, config, sql))),
    on({ eventsOutputPath: '/sessions/s1/events.jsonl', ...mcp }), [{ ...base, eventsOutputPath: 'C:\\s\\events.jsonl' }, { ...env, Path: 'C:\\Windows' }, null, []],
  ];
};

const gitSh = 'C:\\Program Files\\Git\\bin\\sh.exe';
const toolsGit = ['D:\\Tools\\Git\\cmd\\git.exe', 'D:\\Tools\\Git\\bin\\sh.exe'];
const programFiles = { ProgramFiles: 'C:\\Program Files' };

export default {
  'goose-adapter-facts': {
    call: () => {
      const adapter = new GooseAdapter();
      const { runtime } = adapter;
      return {
        name: adapter.name, displayName: adapter.displayName, sessionType: adapter.sessionType, processNames: adapter.processNames, supportsCallerSessionId: adapter.supportsCallerSessionId, kangenticMcp: adapter.kangenticMcp,
        resumePromptDelivery: adapter.resumePromptDelivery, supportsWslCli: adapter.supportsWslCli, remoteCliName: adapter.remoteCliName, remoteFiles: adapter.remoteFiles(), permissions: adapter.permissions, defaultPermission: adapter.defaultPermission,
        pastedImageReferenceTemplate: adapter.pastedImageReferenceTemplate, fileChangeTools: adapter.fileChangeTools, scopesTranscriptReadsByTime: adapter.scopesTranscriptReadsByTime, answerCapabilities: adapter.answerCapabilities,
        exitSequence: adapter.getExitSequence(), reportsTurnEnd: runtime.reportsTurnEnd, activity: runtime.activity.kind, isFullRewrite: runtime.statusFile?.isFullRewrite, suppressesPtyFallback: runtime.streamOutput?.suppressesPtyFallback,
        firstOutput: ['', 'x'].map((data) => adapter.detectFirstOutput(data)), template: adapter.interpolateTemplate('{{name}} - {{unknown}}', { name: 'test' }),
      };
    },
    inputs: [[]] as [][],
  },
  'goose-launch-linux': { platform: 'linux', files: { '/goose/kept': '' }, call: launch, inputs: launches('/opt/my apps/goose', '/goose') },
  'goose-launch-win32': { platform: 'win32', files: { 'C:/goose/kept': '', [gitSh]: '' }, call: launch, inputs: launches('C:\\Program Files\\goose.exe', 'C:\\goose') },
  'goose-model-from-command': {
    call: (command: string) => new GooseAdapter().configuredModelFromCommand(command)?.id ?? null,
    inputs: ['', 'goose session --model "my model" -n abc', "goose session --model 'my model' -n abc", 'goose session --model ""', 'goose session --model " " -n a', 'goose run -t --model x', 'goose run -t x --model y', 'goose --model\uFEFFx', 'goose --model=x', 'goose --model "open', "goose --model '\"a\"'"].map((command): [string] => [command]),
  },
  'goose-hooks': { call: () => buildGooseHooks('/app/event-bridge.js'), inputs: [[]] as [][] },
  'goose-windows-hook-path': {
    call: (environment: Record<string, string>, present: string[]) => gooseWindowsHookPath(environment, (file) => present.includes(file)),
    inputs: [
      [{}, []], [{ Path: 'C:\\Windows\\System32;C:\\Program Files\\Git\\cmd;', ...programFiles }, [gitSh]], [{ PATH: 'C:\\Program Files\\Git\\usr\\bin;C:\\Windows', ...programFiles }, ['C:\\Program Files\\Git\\usr\\bin\\sh.exe', gitSh]],
      [{ Path: 'C:\\Windows', ...programFiles }, []], [{ Path: 'C:\\Windows;D:\\Tools\\Git\\cmd' }, toolsGit], [{ Path: 'C:\\Windows;D:\\Tools\\Git\\cmd', ...programFiles }, [...toolsGit, gitSh]],
      [{ Path: 'C:\\Windows;D:\\Tools\\Other\\cmd' }, ['D:\\Tools\\Other\\bin\\sh.exe']], [{ Path: 'C:\\Windows;"D:\\Tools\\Git\\cmd"' }, toolsGit], [{ Path: '"D:\\Tools\\Git\\usr\\bin";C:\\Windows', ...programFiles }, ['D:\\Tools\\Git\\usr\\bin\\sh.exe', gitSh]],
      [{ Path: 'D:\\Tools\\Git\\cmd', ...programFiles }, [toolsGit[0], gitSh]], [{ Path: 'C:\\Windows', LOCALAPPDATA: 'C:\\Users\\dev\\AppData\\Local' }, ['C:\\Users\\dev\\AppData\\Local\\Programs\\Git\\bin\\sh.exe']], [programFiles, [gitSh]],
    ] as [Record<string, string>, string[]][],
  },
  'goose-resumed-relay-name': {
    call: (extensions: GooseSavedExtension[] | null, present: string[], configured: string[]) => resumedRelayName(extensions, (file) => present.includes(file), configured),
    inputs: [
      [null, [], []], [[], [], []], [[{ name: 'Kan gentic', args: [] }], [], []], [[{ name: 'Kangentic', args: [] }, { name: 'kangentic_2', args: ['/gone/mcp-relay-bridge.js'] }], [], []],
      [[{ name: 'kangentic', args: ['/opt/other.js'] }], ['/opt/other.js'], []], [[{ name: 'kangentic_2', args: ['x', 'C:\\app\\mcp-relay-bridge.js'] }], ['C:\\app\\mcp-relay-bridge.js'], []],
      [[{ name: 'k', args: ['/app/not-mcp-relay-bridge.js'] }], ['/app/not-mcp-relay-bridge.js'], ['kangentic', 'KANGENTIC_2', 'kangentic_4']], [[{ name: 'k', args: ['mcp-relay-bridge.js'] }], ['mcp-relay-bridge.js'], []],
      [[{ name: 'kang\u00e9ntic', args: [] }, { name: 'kangentic\u{1F680}2', args: [] }, { name: 'kangentic\uFEFF', args: [] }], [], []],
    ] as [GooseSavedExtension[] | null, string[], string[]][],
  },
};
