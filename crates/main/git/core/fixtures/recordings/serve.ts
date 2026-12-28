import {
  buildKeyOf,
  designServeLineFor,
  diffHashOf,
  ensureDesignServe,
  fillServeTemplate,
  joinDesignLines,
  noteServeExit,
  noteServeOutput,
  serveLedgerKey,
  servedBuildFor,
  serveSpawnInput,
  setDesignServeDeps,
  wrapServeCommand,
  type DesignServeDeps,
  type WorktreeBuild,
} from '../../../../../../src/main/design-serve/design-serve';
import type { SpawnRemote, SpawnSessionInput } from '../../../../../../src/shared/types';

const COMMIT = 'a1b2c3d4e5f60718293a4b5c6d7e8f9012345678';
const PROJECT_PATH = '/projects/app';

/** One start: what the command prints, whether it serves, and how it ends. */
interface Script {
  /** Null when no port is free. */
  port?: number | null;
  /** Why the commit cannot be read. */
  unreadable?: string;
  /** Why the shell cannot be started. */
  unstartable?: string;
  /** Why nobody can be asked whether it listens. */
  unlistenable?: string;
  output?: string[];
  serves?: boolean;
  exitCode?: number | null;
}

/** What the agent is told, and the build, at the end of a start. */
async function runServe(script: Script): Promise<unknown> {
  let sessionId = '';
  let clock = Date.parse('2026-12-18T10:00:00.000Z');
  const serve = { command: 'npm run serve -- --port {{port}} --label {{other}}', url: 'http://127.0.0.1:{{port}}/demo/' };
  const say = (): void => { for (const chunk of script.output ?? []) noteServeOutput(sessionId, chunk); };
  const deps: DesignServeDeps = {
    serveFor: () => serve,
    target: (projectId, taskId) => ({ projectId, projectPath: PROJECT_PATH, taskId, swimlaneId: 'lane', cwd: '/w', serve }),
    reservePort: async () => (script.port === undefined ? 7123 : script.port),
    releasePort: () => undefined,
    readBuild: async () => {
      if (script.unreadable !== undefined) throw new Error(script.unreadable);
      return { commit: COMMIT, dirty: true, diffHash: '0f1e2d3c' };
    },
    shellFor: async () => ({ shellName: 'bash', remote: null }),
    spawn: async (input: SpawnSessionInput) => {
      sessionId = input.id as string;
      say();
      if (script.unstartable !== undefined) throw new Error(script.unstartable);
      if (!script.serves && script.exitCode !== undefined) noteServeExit(sessionId, script.exitCode);
    },
    subscribeOutput: () => () => undefined,
    endSession: async () => undefined,
    isListening: async () => {
      if (script.unlistenable !== undefined) throw new Error(script.unlistenable);
      return script.serves === true;
    },
    closeBrowser: () => undefined,
    now: () => clock,
    sleep: async () => { clock += 60_000; },
  };
  setDesignServeDeps(deps);
  await ensureDesignServe('project', 'task');
  if (script.serves && script.exitCode !== undefined) noteServeExit(sessionId, script.exitCode);
  const result = { build: servedBuildFor('task'), line: await designServeLineFor(PROJECT_PATH, 'task') };
  setDesignServeDeps(null);
  return result;
}

const SCRIPTS: Script[] = [
  { serves: true },
  { serves: true, exitCode: 1 },
  { serves: true, exitCode: null },
  { serves: true, exitCode: 0, output: ['ready\n'] },
  { exitCode: 3 },
  { exitCode: null },
  { exitCode: 3, output: ['\u001b[32m> serve\u001b[0m\r\n', 'Error: Cannot find module \'demo\'\r\n', 'npm ERR! code 3'] },
  { exitCode: 1, output: [Array.from({ length: 30 }, (_, index) => `line ${index + 1}`).join('\n'), '\n'] },
  { exitCode: 1, output: [Array.from({ length: 30 }, (_, index) => `line ${index + 1}`).join('\n')] },
  { exitCode: 1, output: ['a\r', '\nb\rc  \n   \n\u00a0\nd\t', 'e \n', '  \t'] },
  { exitCode: 1, output: [`${'x'.repeat(9990)}0123456789`] },
  { exitCode: 1, output: [`${'é'.repeat(5000)}`, 'ab', '\nlast'] },
  { exitCode: 1, output: ['half \u001b[3', '1mred\u001b[0m\n', '\u001b]0;title\u0007shown\n'] },
  { output: ['still building\n'] },
  {},
  { port: null },
  { unreadable: 'fatal: not a git repository' },
  { unstartable: 'pty host went away' },
  { unstartable: 'pty host went away', output: ['shell says no\n'] },
  { unlistenable: 'the projects cannot be read' },
];

const SHELLS = ['bash', '/usr/bin/zsh', 'fish', 'nu', 'pwsh', 'powershell.exe', 'cmd.exe', 'cmd', 'C:\\Windows\\System32\\cmd.exe', 'C:\\Program Files\\Git\\bin\\bash.exe', 'sh', ''];

const BUILDS: WorktreeBuild[] = [
  { commit: COMMIT, dirty: false, diffHash: null },
  { commit: COMMIT, dirty: true, diffHash: '0f1e2d3c' },
  { commit: COMMIT, dirty: true, diffHash: null },
  { commit: COMMIT, dirty: false, diffHash: '0f1e2d3c' },
  { commit: '', dirty: true, diffHash: '' },
];

const REMOTE: SpawnRemote = { hostId: 'host', cwd: '/srv/app', shellName: 'zsh' };

export const recordings = {
  'serve-runs': { call: runServe, now: '2026-12-18T10:00:00.000Z', inputs: SCRIPTS.map((script) => [script]) },
  'serve-command': { call: wrapServeCommand, inputs: SHELLS.map((shell) => ['npm run serve', shell]) },
  'serve-template': {
    call: fillServeTemplate,
    inputs: [['--port {{port}} {{port}} {{other}} {{ port }}', 7123], ['', 1], ['{port} $1 {{{port}}}', 80]] as Array<[string, number]>,
  },
  'serve-build-key': { call: buildKeyOf, inputs: BUILDS.map((build) => [build]) },
  'serve-diff-hash': {
    call: diffHashOf,
    inputs: [['', []], ['diff', ['b.txt', 'a.txt']], ['diff', ['a.txt', 'b.txt']], ['é😀\n', ['\uffee', '😀', 'B', 'a', 'é']], ['other', ['a.txt']]] as Array<[string, string[]]>,
  },
  'serve-join-lines': {
    call: (lines: Array<string | null>) => joinDesignLines(...lines),
    inputs: [[], [null, ''], ['a'], ['a', null, '', 'b'], [' ']].map((lines): [Array<string | null>] => [lines]),
  },
  'serve-spawn-input': {
    call: (remote: SpawnRemote | null) => ({
      key: serveLedgerKey('task'),
      input: serveSpawnInput({ sessionId: 'serve-1', projectId: 'project', taskId: 'task', cwd: '/w', command: 'npm run serve; exit $?', remote }),
    }),
    now: '2026-12-18T10:00:00.000Z',
    inputs: [[null], [REMOTE]] as Array<[SpawnRemote | null]>,
  },
};
