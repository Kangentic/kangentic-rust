import { mock } from 'node:test';
import { connectRetryDelayMs, isTransientConnectFailure } from '../../../../../src/main/remote/connect-retry';
import { COMMAND_ROUTES, REQUEST_ROUTES, commandRoute, requestRoute } from '../../../../../src/main/remote/host-routes';
import { HostStatusBook } from '../../../../../src/main/remote/host-status';
import { readInstallId } from '../../../../../src/main/remote/install-identity';
import { LIST_CHILDREN_SCRIPT, STOP_DAEMON_SCRIPT, WAIT_FOR_EXIT_SCRIPT } from '../../../../../src/main/remote/program-update-scripts';
import { hostOfRecord } from '../../../../../src/main/remote/record-host';
import { assertSafeDestination, defaultSshClientPaths, nativePathFromSsh } from '../../../../../src/main/remote/ssh-client';
import { readSshConfigHosts } from '../../../../../src/main/remote/ssh-config-hosts';
import {
  blockersDone, blockersOf, inFlightKey, isComplete, planPass, readyTasks, reopenResume, wouldCreateCycle,
  type CoreLink, type CoreReopenedTask, type CoreTask, type CoreWorkflow,
} from '../../../../../src/main/workflows/engine/workflow-engine-core';
import type { SshHostConnectionState } from '../../../../../src/shared/types';

// What the status book is told, one step after the other, on a clock that moves by `advance` only.
type StatusStep =
  | { do: 'set' | 'noteLink'; host: string; state: SshHostConnectionState; detail: string | null }
  | { do: 'remove'; host: string }
  | { do: 'dispose' }
  | { do: 'advance'; ms: number };

function runStatusScript(unreachableAfterMs: number, steps: StatusStep[]): unknown {
  mock.timers.enable({ apis: ['setTimeout', 'Date'], now: 1_000_000 });
  const told: unknown[] = [];
  const book = new HostStatusBook({
    unreachableAfterMs,
    onChange: (host) => told.push({ at: Date.now() - 1_000_000, host, status: book.get(host) }),
  });
  try {
    for (const step of steps) {
      switch (step.do) {
        case 'set': book.set(step.host, step.state, step.detail); break;
        case 'noteLink': book.noteLink(step.host, step.state, step.detail); break;
        case 'remove': book.remove(step.host); break;
        case 'dispose': book.dispose(); break;
        case 'advance': for (let passed = 0; passed < step.ms; passed += 1) mock.timers.tick(1); break;
      }
    }
    return { told, left: ['a', 'b'].map((host) => book.get(host) ?? null) };
  } finally {
    book.dispose();
    mock.timers.reset();
  }
}

const HELD = 'This host is in use by another Kangentic installation (OTHER-PC).';
const REFUSED = `the peer hung up: ${HELD}`;
const set = (state: SshHostConnectionState, detail: string | null = null, host = 'a'): StatusStep => ({ do: 'set', host, state, detail });
const link = (state: SshHostConnectionState, detail: string | null = null, host = 'a'): StatusStep => ({ do: 'noteLink', host, state, detail });
const advance = (ms: number): StatusStep => ({ do: 'advance', ms });

const statusScripts: Array<[number, StatusStep[]]> = [
  [2000, [set('connecting'), set('connected'), advance(3000), set('connected'), set('connected', 'now with words'), set('connecting', null, 'b')]],
  [2000, [set('reconnecting', 'timed out'), advance(1999), set('reconnecting', 'still'), advance(10)]],
  [2000, [set('connecting'), advance(1000), set('reconnecting'), advance(1100), set('connected'), set('reconnecting'), advance(1000)]],
  // Unreachable, with a link that dials on.
  [2000, [link('reconnecting', 'timed out'), advance(2100), link('reconnecting', 'no route'), advance(500), link('connecting'), link('connecting', 'no route'), link('stopped'), link('connected')]],
  [2000, [link('reconnecting', 'timed out'), advance(2100), link('connected'), link('reconnecting', 'the peer hung up: bye'), advance(500)]],
  [2000, [link('reconnecting', 'timed out'), advance(2100), set('connecting'), advance(100), set('unreachable', 'Permission denied (publickey).'), advance(3000)]],
  // Held by another installation: a hello counts only once it has stood.
  [2000, [link('reconnecting'), link('connected'), link('reconnecting', REFUSED), link('connected'), advance(1499), link('reconnecting', REFUSED), advance(1600), link('connected'), advance(1000), link('connected'), advance(499), advance(1), link('reconnecting', HELD)]],
  [2000, [link('reconnecting', REFUSED), link('connected'), link('reconnecting'), advance(1600), link('connected'), advance(100), link('connecting', 'other words'), advance(1600)]],
  [2000, [link('connected', REFUSED), link('connected'), set('connecting'), advance(1600), advance(500), { do: 'remove', host: 'a' }, advance(3000)]],
  [2000, [link('connected', REFUSED), link('connected'), { do: 'remove', host: 'a' }, advance(1600), set('connecting'), set('connecting', null, 'b'), { do: 'remove', host: 'a' }, advance(2100)]],
  [2000, [set('connecting'), link('connected', REFUSED, 'b'), link('connected', null, 'b'), { do: 'dispose' }, advance(3000), set('stopped')]],
];

const HOME = '/home/dev';
const longConfig = Array.from({ length: 502 }, (_, index) => `Host h${index}`).join('\n');
const nestedIncludes = Object.fromEntries(Array.from({ length: 10 }, (_, index) => [`${HOME}/.ssh/${index === 0 ? 'config' : `level-${index}`}`, `Host at-${index}\nInclude level-${index + 1}\n`]));
const manyIncludes = {
  [`${HOME}/.ssh/config`]: 'Include many/*\nHost last\n',
  ...Object.fromEntries(Array.from({ length: 105 }, (_, index) => [`${HOME}/.ssh/many/${String(index).padStart(3, '0')}`, `Host m${index}\n`])),
};
const config = (text: string, others: Record<string, string> = {}): Record<string, string> => ({
  [`${HOME}/.ssh/config`]: text,
  ...Object.fromEntries(Object.entries(others).map(([name, body]) => [name.startsWith('/') ? name : `${HOME}/.ssh/${name}`, body])),
});
const sshConfigs: Array<Record<string, string>> = [
  { [`${HOME}/other`]: '' },
  config(''),
  config('# my machines\nHost build-box\n  HostName build.example.com\n  User dev\n\nHost gpu-1 gpu-2   # two names, one machine\n  HostName gpu.example.com\n\nHost bare'),
  config('Host * \nHost *.example.com\nHost web-? !skip real\n  User ops\n'),
  config('host=alpha\nHOST = "beta"\n  hostname   beta.example.com\n'),
  config('Host alpha\nMatch host beta\n  User stranger\n'),
  config('Host dup\n  User first\nHost dup other\n  User second\n  HostName x\n  HostName y\n'),
  config('Host a "b c" d"e f"g "" #h\r\n\tUser\tdev\r\nUserKnown x\r\nHostName ""\r\nHostName "two words" three\r\nUser=\r\nHost z#1 # y\r'),
  config('Host only\nHost last\r'),
  config('Host\u00a0caf\u00e9\u3000b\n  User \u{1F600}x\nUser: z\n  Host-x y\n\ufeffHost bom\nHost\nHost5\nHost.x'),
  config('Host line\u2028end\nHost ok\n User a\u2028b\n'),
  config(`Include conf.d/*.conf\nInclude work\nInclude "${HOME}/elsewhere/extra"\nInclude nothing-here\nInclude missing/*\nHost own`, {
    'conf.d/b.conf': 'Host from-glob-b\n', 'conf.d/a.conf': 'Host from-glob-a\n', 'conf.d/ignored.txt': 'Host not-matched\n', 'conf.d/x+.conf': 'Host plus\n',
    work: 'Host from-work\n  HostName w.example.com\n', [`${HOME}/elsewhere/extra`]: 'Host from-absolute\n',
  }),
  config('Include other\nHost one\n', { other: 'Include config\nHost two\n' }),
  config('Host outer\nInclude ~/in/a?c ~/in/* ~/in/[x]* ~ *.d/one\n  User after\n', {
    [`${HOME}/in/abc`]: 'Host abc\n User inner\n', [`${HOME}/in/ac`]: 'Host ac\n', [`${HOME}/in/\u{1F600}`]: 'Host face\n', [`${HOME}/in/\uff5e`]: 'Host tilde\n', [`${HOME}/in/[x]y`]: 'Host brackets\n', 'z.d/one': 'Host never\n',
  }),
  config(longConfig + '\nHost h3\n  User dev\nHost h501 h4\n  User late\n'),
  nestedIncludes,
  manyIncludes,
];

const task = (taskId: string, place: CoreTask['place'], extra: Partial<CoreTask> = {}): CoreTask => ({
  projectId: 'home', taskId, displayId: 1, place, todoPosition: 0, startColumnId: 'executing', startTakesSlot: true,
  archivedAt: place === 'done' ? '2026-10-03T00:00:00.000Z' : null, ...extra,
});
const blocks = (blockerTaskId: string, blockedTaskId: string, blockerProjectId = 'home'): CoreLink => ({ blockerProjectId, blockerTaskId, blockedProjectId: 'home', blockedTaskId });
const workflow = (tasks: CoreTask[], links: CoreLink[] = [], extra: Partial<CoreWorkflow> = {}): CoreWorkflow => ({
  workflowId: 'w1', homeProjectId: 'home', state: 'running', startedAt: '2026-10-04T00:00:00.000Z', tasks, links, goneLinks: [], reopenedTasks: null, ...extra,
});
const REOPENED_AT = '2026-10-05T00:00:00.000Z';
const AFTER = { archivedAt: '2026-10-05T00:00:01.000Z' };
const reopened = (...taskIds: string[]): CoreReopenedTask[] => taskIds.map((taskId) => ({ taskId, reopenedAt: REOPENED_AT }));
const paused = (tasks: CoreTask[], reopenedTasks: CoreReopenedTask[] | null, links: CoreLink[] = []): CoreWorkflow => workflow(tasks, links, { state: 'paused', reopenedTasks });
const workflows: CoreWorkflow[] = [
  workflow([]),
  workflow([task('t1', 'done'), task('t2', 'working'), task('t3', 'todo'), task('t4', 'todo')], [blocks('t1', 't3'), blocks('t1', 't4'), blocks('t2', 't4')]),
  workflow([task('t2', 'todo')], [blocks('unread', 't2')]),
  // The same task id in two projects.
  workflow([task('t1', 'done', { projectId: 'other' }), task('t1', 'todo'), task('t2', 'todo'), task('t3', 'todo')], [blocks('t1', 't2'), blocks('t1', 't3', 'other')]),
  workflow([task('t1', 'todo', { startColumnId: null }), task('t2', 'todo', { todoPosition: 2 }), task('t3', 'todo', { todoPosition: 1 }), task('t4', 'todo', { todoPosition: 1 }), task('t5', 'todo', { todoPosition: 0.5 })]),
  workflow([task('t1', 'done'), task('t2', 'done')]),
  paused([task('t1', 'done', AFTER), task('t2', 'done', AFTER), task('t3', 'working')], reopened('t1', 't2')),
  paused([task('t1', 'done', AFTER), task('t2', 'working')], reopened('t1', 't2')),
  paused([task('t1', 'done'), task('t2', 'working')], reopened('t1')),
  paused([task('t1', 'done', { archivedAt: REOPENED_AT }), task('t2', 'working')], reopened('t1')),
  paused([task('t1', 'done', { archivedAt: null }), task('t2', 'working')], reopened('t1')),
  paused([task('t1', 'todo'), task('t2', 'working')], reopened('t1')),
  paused([task('t1', 'done', AFTER), task('t2', 'working')], null),
  paused([task('t1', 'done', AFTER), task('t2', 'working')], []),
  workflow([task('t1', 'done', AFTER), task('t2', 'working')], [], { reopenedTasks: reopened('t1') }),
  paused([task('t1', 'done', AFTER), task('t2', 'done', AFTER)], reopened('t1')),
  paused([task('t2', 'working')], reopened('t1')),
  paused([task('t1', 'done', AFTER), task('t2', 'todo')], reopened('t1')),
];
const three = [task('t1', 'todo', { todoPosition: 2 }), task('t2', 'todo'), task('t3', 'todo', { todoPosition: 1 })];
const named = (workflowId: string, startedAt: string | null, tasks: CoreTask[], extra: Partial<CoreWorkflow> = {}): CoreWorkflow => workflow(tasks, [], { workflowId, startedAt, ...extra });

export const leaves = {
  'transient-connect-failure': {
    call: isTransientConnectFailure,
    inputs: [
      'ssh: connect to host lab port 22: Connection timed out', 'Operation timed out', 'TIMED OUT', 'Connection refused', 'Connection reset by peer', 'Connection closed by remote host', 'Could not resolve hostname lab', 'Name or service not known',
      'Temporary failure in name resolution', 'Network is unreachable', 'No route to host', 'Host is down', 'kex_exchange_identification: read', 'ssh_exchange_identification: read', 'Broken pipe',
      'Permission denied (publickey).', 'Host key verification failed.', 'WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!', 'Too many authentication failures', 'The host address is not valid.', 'does not include the program to install', 'Checksum mismatch', 'needs glibc 2.28',
      'Permission denied after the connection timed out', 'Checksum: connection reset', '', 'something else', 'connection was closed', 'the ho\u017ft is down',
    ].map((message) => [message]),
  },
  'connect-retry-delay': { call: connectRetryDelayMs, inputs: [0, 1, 2, 3, 4, 5, 31, 32, 60].map((attempt) => [attempt]) },
  'host-routes': {
    call: (commands: string[], requests: string[]) => [
      Object.fromEntries(commands.map((type) => [type, commandRoute({ type } as never)])),
      Object.fromEntries(requests.map((method) => [method, requestRoute(method as never)])),
    ],
    inputs: [[Object.keys(COMMAND_ROUTES), Object.keys(REQUEST_ROUTES)]],
  },
  'host-of-record': {
    call: (cliTarget: string | null) => hostOfRecord({ cli_target: cliTarget }),
    inputs: [
      null, '', 'not json', '{}', 'null',
      JSON.stringify({ kind: 'ssh', hostId: 'host-1', home: '/home/dev', shellName: 'bash', localHome: 'C:\\Users\\dev\\.app\\home', roots: [], linuxCliPath: null }),
      JSON.stringify({ kind: 'ssh', hostId: '', home: '/home/dev', shellName: 'bash', localHome: '', roots: [], linuxCliPath: null }),
      JSON.stringify({ kind: 'ssh', hostId: 'host-1' }),
      JSON.stringify({ kind: 'wsl', distro: 'Ubuntu', home: '/home/dev', shellName: 'bash', linuxCliPath: null }),
    ].map((target) => [target]),
  },
  'program-update-scripts': { call: () => [STOP_DAEMON_SCRIPT, LIST_CHILDREN_SCRIPT, WAIT_FOR_EXIT_SCRIPT], inputs: [[]] },
  'assert-safe-destination': {
    call: (destination: string) => { assertSafeDestination(destination); return null; },
    inputs: ['lab', 'dev@lab', 'ssh://dev@lab:2222', 'caf\u00e9', '', '-oProxyCommand=x', '-', 'a-b', 'ssh dev@lab', ' lab', 'lab\n', 'a\u0000b', 'a\u001fb', 'a\u007fb', 'a\u00a0b', 'a\ufeffb', 'a\u0085b', 'a\u200bb'].map((destination) => [destination]),
  },
  'default-ssh-client-paths': {
    call: (platform: NodeJS.Platform, systemRoot: string | null, there: string[]) => {
      const asked: string[] = [];
      const paths = defaultSshClientPaths(platform, systemRoot === null ? {} : { SystemRoot: systemRoot }, (file) => { asked.push(file); return there.some((name) => file.endsWith(name)); });
      return [paths.ssh, paths.sshKeygen, asked];
    },
    inputs: [
      ['win32', null, ['ssh.exe', 'ssh-keygen.exe']], ['win32', 'D:\\Win', ['ssh.exe', 'ssh-keygen.exe']], ['win32', 'D:/Win/', ['ssh.exe', 'ssh-keygen.exe']], ['win32', '', ['ssh.exe', 'ssh-keygen.exe']],
      ['win32', null, ['ssh.exe']], ['win32', null, ['ssh-keygen.exe']], ['win32', null, []], ['darwin', null, ['ssh.exe', 'ssh-keygen.exe']], ['linux', 'C:\\Windows', ['ssh.exe', 'ssh-keygen.exe']],
    ],
  },
  'native-path-from-ssh': {
    call: nativePathFromSsh,
    inputs: [
      ...['/c/Users/dev/.ssh/known_hosts', '/cygdrive/d/x/y', '/c', '/c/', '/cygdrive/c', '/cygdrive', '/home/dev', 'C:\\Users\\dev', 'c/Users', '/c/a\\b//c', '/1/x', '/c/a\nb', ''].map((file) => [file, 'win32']),
      ['/c/Users/dev', 'linux'], ['/c/Users/dev', 'darwin'],
    ],
  },
  ...Object.fromEntries((['win32', 'linux'] as const).map((platform) => [`ssh-config-hosts-${platform}`, {
    call: (homeDirectory: string) => readSshConfigHosts(homeDirectory),
    inputs: sshConfigs.map((_, index) => [HOME, index]),
    files: (_home: string, index: number) => sshConfigs[index],
    platform,
  }])),
  'read-install-id': {
    call: (directory: string) => {
      const lines: string[] = [];
      return [readInstallId(directory, (line) => lines.push(line)), readInstallId(directory, (line) => lines.push(line)), lines];
    },
    inputs: ['', '0b8f1c6e-0000-4000-8000-0123456789ab', ' \ufeff0b8f1c6e-0000-4000-8000-0123456789ab\r\n', 'not-an-id', '0B8F1C6E-0000-4000-8000-0123456789AB', '0b8f1c6e-0000-4000-8000-0123456789ab0', '------------------------------------'].map((held) => ['/data/app', held]),
    files: (_directory: string, held: string) => (held ? { '/data/app/remote-install-id': held } : { '/data/other': '' }),
    now: '2026-01-01T00:00:00.000Z',
    platform: 'linux',
  },
  'host-status': { call: runStatusScript, inputs: statusScripts },
  'workflow-facts': {
    call: (plan: CoreWorkflow) => [
      plan.tasks.map((entry) => [inFlightKey(entry.projectId, entry.taskId), blockersOf(plan, entry), blockersDone(plan, entry)]),
      readyTasks(plan).map((entry) => entry.taskId), isComplete(plan), reopenResume(plan),
    ],
    inputs: workflows.map((plan) => [plan]),
  },
  'workflow-plan-pass': {
    call: (plans: CoreWorkflow[], freeSlots: number, inFlight: string[], rooms: Record<string, number> | null) =>
      planPass(plans, freeSlots, new Set(inFlight), rooms ? (projectId, columnId) => rooms[`${projectId}:${columnId}`] ?? Infinity : undefined),
    inputs: [
      ...workflows.map((plan) => [[plan], 4, [], null]),
      [[workflow([task('t2', 'todo')], [], { goneLinks: [blocks('deleted', 't2')] })], 1, [], null],
      [[workflow([task('t2', 'todo')], [], { goneLinks: [blocks('deleted', 't2')], state: 'paused' })], 1, [], null],
      [[workflow([task('t1', 'done')], [], { goneLinks: [blocks('deleted', 't1')] })], 1, [], null],
      ...(['draft', 'done'] as const).map((state) => [[workflow([task('t1', 'todo')], [], { state, goneLinks: [blocks('deleted', 't1')] })], 1, [], null]),
      [[workflow(three)], 2, [], null], [[workflow(three)], 0, [], null], [[workflow(three)], 4, ['home\nt2'], null],
      [[workflow([task('t1', 'todo'), task('t2', 'todo', { todoPosition: 1, startTakesSlot: false, startColumnId: 'testing' })])], 0, [], { 'home:testing': 0 }],
      [[workflow(three)], 4, [], { 'home:executing': 1 }], [[workflow(three)], 4, [], { 'home:executing': 0 }], [[workflow(three)], 4, [], { 'home:executing': 2 }],
      [[workflow([task('t1', 'todo'), task('t2', 'todo', { todoPosition: 1, startColumnId: 'testing' })])], 1, [], { 'home:executing': 0 }],
      [[named('w2', '2026-10-04T02:00:00.000Z', [task('late', 'todo')]), named('w1', '2026-10-04T01:00:00.000Z', [task('early', 'todo')]), named('w3', null, [task('first', 'todo')])], 2, [], { 'home:executing': 3 }],
      [[named('w1', '2026-10-04T01:00:00.000Z', [task('a', 'todo')]), named('w2', '2026-10-04T01:00:00.000Z', [task('b', 'todo')])], 5, [], { 'home:executing': 1 }],
    ],
  },
  'workflow-cycle': {
    call: (links: Array<[string, string]>, blocker: string, blocked: string) => wouldCreateCycle(links.map(([blockerTaskId, blockedTaskId]) => ({ blockerTaskId, blockedTaskId })), blocker, blocked),
    inputs: [
      ...[['c', 'a'], ['a', 'a'], ['a', 'c'], ['d', 'a'], ['b', 'a'], ['a', 'd']].map(([blocker, blocked]) => [[['a', 'b'], ['b', 'c']], blocker, blocked]),
      [[], 'a', 'b'], [[['a', 'b'], ['b', 'a']], 'c', 'a'], [[['a', 'b'], ['a', 'c'], ['c', 'd']], 'd', 'a'],
    ],
  },
};
