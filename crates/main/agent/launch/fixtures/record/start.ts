import fs from 'node:fs';
import { appendPathFolder, gitForWindowsBinCandidates, pathKeyOf, windowsPathFolders } from '../../../../../../src/main/agent/shared/git-for-windows';
import { nodePathFromLoginShellOutput, resolveHookNodeWith } from '../../../../../../src/main/agent/shared/hook-node';
import type { HookNodeDependencies } from '../../../../../../src/main/agent/shared/hook-node';
import { shimFamilyKey } from '../../../../../../src/main/agent/shared/shim-family-key';
import { executionPolicyAllowsScripts, headlessCliPath, resetShimLaunchCacheForTests, resolveShimLaunch, shimSibling } from '../../../../../../src/main/agent/shared/shim-launch';
import { setOffMainExecutor } from '../../../../../../src/main/utility-process/off-main-exec';

const windows = 'win32' as const;
const each = <Value>(values: Value[]): [Value][] => values.map((value) => [value]);

/** What the call wrote to the log. */
const logged = async <Result>(method: 'log' | 'warn', call: () => Promise<Result>) => {
  const lines: string[] = [];
  const original = console[method];
  console[method] = (...values: unknown[]) => { lines.push(values.join(' ')); };
  try {
    return { answer: await call(), lines };
  } finally {
    console[method] = original;
  }
};

const cliPaths = ['C:\\npm\\codex.CMD', 'C:\\npm\\codex.cmd', 'C:\\My npm\\a.b.bat', 'C:/npm/codex.ps1', 'C:\\v1.2\\codex', 'C:\\npm\\codex.exe', '/usr/bin/codex', 'codex.cmd', '.cmd', 'C:\\npm\\CODEX.Ps1', 'C:\\npm\\codex.', ''];

const npm = 'C:\\npm\\codex.cmd';
const siblings = { 'C:/npm/codex.cmd': '@echo off', 'C:/npm/codex.ps1': '#!/usr/bin/env pwsh', 'C:/npm/codex': '#!/bin/sh' };
interface Launch { agentPath: string; shell?: string; prompt?: string }
/** The recorder's disk cannot open a file, so the first bytes come from the whole of it. */
const readFileHead = (path: string) => fs.readFileSync(path, 'utf8').slice(0, 2);
const launches = async (steps: Launch[], _files: Record<string, string>, policies: Record<string, string>) => {
  resetShimLaunchCacheForTests();
  const asked: unknown[] = [];
  setOffMainExecutor((async (request: { file: string; args: string[]; options: { timeout?: number; windowsHide?: boolean; env: Record<string, string> } }) => {
    const { timeout, windowsHide, env } = request.options;
    asked.push([request.file, request.args, timeout, windowsHide, Object.keys(env).some((name) => name.toLowerCase() === 'psmodulepath')]);
    const policy = policies[request.file];
    return policy === undefined ? { ok: false, error: { message: 'spawn ENOENT', code: 'ENOENT', killed: false, signal: null, stdout: '', stderr: '' } } : { ok: true, stdout: policy, stderr: '' };
  }) as unknown as Parameters<typeof setOffMainExecutor>[0]);
  try {
    const { answer, lines } = await logged('warn', async () => {
      const answers = [];
      for (const { agentPath, shell, prompt } of steps) answers.push(await resolveShimLaunch({ agentPath, shell, prompt }, { readFileHead }));
      return answers;
    });
    return { launches: answer, warnings: lines, asked };
  } finally {
    setOffMainExecutor(null);
  }
};
const prompt = '<task>\n  fix "it"\r\n\n</task>';
const pwsh = 'C:\\Program Files\\PowerShell\\7\\pwsh.exe';
const powershell = 'powershell.exe';
const bash = 'C:\\Program Files\\Git\\bin\\bash.exe';
const only = (...names: (keyof typeof siblings)[]) => Object.fromEntries(names.map((name) => [name, siblings[name]]));

const gitCmd = 'C:\\Program Files\\Git\\cmd';
const gitBash = 'C:\\Program Files\\Git\\bin\\bash.exe';
const profileNode = 'C:\\Users\\dev\\.nvm\\v24\\node.exe';
const found = [`${gitCmd}\\git.exe`, gitBash, profileNode];
const printed = (node: string) => `profile banner\n___KANGENTIC_NODE_BEGIN___${node}\n___KANGENTIC_NODE_END___`;
const hookNode = async (environment: Record<string, string>, existing: string[], stdout: string | null, onPath: boolean, platform: NodeJS.Platform) => {
  const asked: unknown[] = [];
  const dependencies: HookNodeDependencies = {
    platform,
    environment,
    findOnPath: async (program) => (onPath ? `C:\\node\\${program}.exe` : null),
    runFile: async (file, args, timeout) => {
      asked.push([file, args, timeout]);
      if (stdout === null) throw new Error('timed out');
      return stdout;
    },
    exists: (path) => existing.includes(path),
  };
  const { answer, lines } = await logged('log', () => resolveHookNodeWith(dependencies));
  return { state: answer, environment, lines, asked };
};
const system = 'C:\\Windows\\System32';

const environments: Record<string, string>[] = [
  {},
  { Path: `${system};${gitCmd};"D:\\Tools\\Git\\CMD";E:\\other\\cmd`, ProgramFiles: 'C:\\Program Files', ProgramW6432: 'C:\\Program Files', 'ProgramFiles(x86)': 'C:\\Program Files (x86)', LOCALAPPDATA: 'C:\\Users\\dev\\AppData\\Local' },
  { PATH: '', ProgramFiles: '', LOCALAPPDATA: 'C:\\L' },
  { pAtH: 'a; "b c" ;;"d;e";\u00a0f', path: 'other' },
];

export default {
  'shim-paths': { platform: windows, call: (path: string) => [...(['.ps1', '', '.cmd', '.bat'] as const).map((extension) => shimSibling(path, extension)), shimFamilyKey(path)], inputs: each(cliPaths) },
  'shim-family-key-linux': { platform: 'linux' as const, call: shimFamilyKey, inputs: each(cliPaths) },
  'headless-cli-path': {
    call: (path: string, existing: string[], platform: NodeJS.Platform) => headlessCliPath(path, { platform, fileExists: (candidate) => existing.includes(candidate) }),
    inputs: [
      ['C:\\npm\\codex.ps1', [npm], windows], ['C:\\npm\\codex.PS1', ['C:\\npm\\codex.bat'], windows], ['C:\\npm\\codex', [npm, 'C:\\npm\\codex.bat'], windows], ['C:\\npm\\codex', [], windows], ['C:\\npm\\codex.exe', ['C:\\npm\\codex.cmd'], windows], ['C:\\v1.2\\codex', ['C:\\v1.2\\codex.cmd'], windows], ['/usr/bin/codex', ['/usr/bin/codex.cmd'], 'linux'],
    ] as [string, string[], NodeJS.Platform][],
  },
  'execution-policy': { call: executionPolicyAllowsScripts, inputs: each([null, '', 'RemoteSigned', ' bypass\r\n', 'UNRESTRICTED', 'Restricted', 'AllSigned', 'Undefined', 'Remote Signed']) },
  'shim-launches': {
    platform: windows,
    files: (_steps: Launch[], files: Record<string, string>) => files,
    call: launches,
    inputs: [
      [[{ agentPath: npm, shell: pwsh, prompt }, { agentPath: npm, shell: pwsh }, { agentPath: npm, shell: powershell, prompt }], siblings, { [pwsh]: 'RemoteSigned\r\n', [powershell]: 'Restricted\r\n' }],
      [[{ agentPath: npm, shell: powershell }, { agentPath: npm, shell: powershell, prompt }, { agentPath: npm, shell: powershell, prompt: 'again' }], siblings, {}],
      [[{ agentPath: npm, shell: powershell, prompt }], siblings, { [powershell]: ' \r\n' }],
      [[{ agentPath: npm, shell: pwsh, prompt }, { agentPath: npm, shell: bash, prompt }, { agentPath: 'C:\\npm\\codex.BAT', shell: bash, prompt: '' }], only('C:/npm/codex.cmd'), {}],
      [[{ agentPath: npm, shell: bash, prompt }, { agentPath: npm, shell: 'bash.exe' }, { agentPath: npm, shell: 'cmd.exe', prompt }, { agentPath: npm, shell: 'wsl.exe -d Ubuntu', prompt }, { agentPath: npm, prompt }, { agentPath: 'C:\\npm\\codex.exe', shell: pwsh, prompt }], siblings, {}],
      [[{ agentPath: npm, shell: bash, prompt }], { ...siblings, 'C:/npm/codex': 'MZ' }, {}],
      [[{ agentPath: npm, shell: bash, prompt }], { ...siblings, 'C:/npm/codex': '#' }, {}],
    ] as [Launch[], Record<string, string>, Record<string, string>][],
  },
  'shim-launch-linux': {
    platform: 'linux' as const,
    files: { '/npm/codex.cmd': '', '/npm/codex': '#!/bin/sh' },
    call: launches,
    inputs: [[[{ agentPath: '/npm/codex.cmd', shell: '/bin/bash', prompt }], {}, {}]] as [Launch[], Record<string, string>, Record<string, string>][],
  },
  'git-for-windows': {
    call: (environment: Record<string, string>, existing: string[]) => {
      const key = pathKeyOf(environment);
      const folders = windowsPathFolders(environment[key] ?? '');
      return { key, folders, candidates: gitForWindowsBinCandidates(environment, folders, (path) => existing.includes(path)) };
    },
    inputs: environments.flatMap((environment) => [[environment, []], [environment, [`${gitCmd}\\git.exe`, 'D:\\Tools\\Git\\CMD\\git.exe']]]) as [Record<string, string>, string[]][],
  },
  'append-path-folder': { call: appendPathFolder, inputs: [['', 'C:\\n'], ['C:\\a', 'C:\\n'], ['C:\\a;;', 'C:\\n'], [';;', 'C:\\n']] as [string, string][] },
  'login-shell-node': { call: nodePathFromLoginShellOutput, inputs: each(['', printed(profileNode), printed(''), '___KANGENTIC_NODE_BEGIN___C:\\x', 'C:\\x___KANGENTIC_NODE_END___', `___KANGENTIC_NODE_END___${printed(' a ')}`, `${printed('one')}${printed('two')}`]) },
  'hook-node': {
    call: hookNode,
    inputs: [
      [{ Path: gitCmd }, found, printed(profileNode), true, windows],
      [{ Path: `${system};${gitCmd}` }, found, printed(profileNode), false, windows],
      [{ Path: `${gitCmd};c:\\users\\dev\\.nvm\\v24;` }, found, printed(profileNode), false, windows],
      [{ Path: `${system};${gitCmd};;` }, found, printed(profileNode), false, windows],
      [{ ProgramFiles: 'C:\\Program Files' }, found, printed(profileNode), false, windows],
      [{ Path: '', ProgramFiles: 'C:\\Program Files' }, found, printed(profileNode), false, windows],
      [{ A: '1', PATH: `${system};${gitCmd}`, B: '2' }, found, printed(profileNode), false, windows],
      ...['node: not found', printed(''), printed('node.exe'), printed('C:\\gone\\node.exe'), null].map((stdout) => [{ Path: gitCmd }, found, stdout, false, windows]),
      [{ Path: system }, [], printed(profileNode), false, windows],
      [{ Path: gitCmd, KANGENTIC_SHELL_ENV: 'off' }, found, printed(profileNode), false, windows],
      [{ Path: gitCmd }, found, printed(profileNode), false, 'linux'],
    ] as [Record<string, string>, string[], string | null, boolean, NodeJS.Platform][],
  },
};
