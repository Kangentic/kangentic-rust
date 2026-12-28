import type { StoredCliTarget } from '../../../../../../src/shared/types';
import * as targets from '../../../../../../src/main/agent/shared/cli-target';
import * as wsl from '../../../../../../src/main/agent/shared/wsl-distro';
import { linkPlaceOfSession, resolveLinkPath, type LinkPathPlace } from '../../../../../../src/main/terminal-links/resolve-link-path';

type Place = targets.CliPlace;

const FACTS: wsl.WslDistroFacts = {
  distro: 'Ubuntu',
  homeLinux: '/home/dev',
  homeUnc: '\\\\wsl.localhost\\Ubuntu\\home\\dev',
  uncRoot: '\\\\wsl.localhost\\Ubuntu',
  interactivePath: '/home/dev/.nvm/bin:/usr/bin',
  env: { CODEX_HOME: '/home/dev/.config/codex', XDG_DATA_HOME: '', GITHUB_TOKEN: 'secret' } as wsl.WslDistroFacts['env'],
  networkingMode: 'nat',
};
const wslPlace: Place = { kind: 'wsl', distro: 'Ubuntu', facts: FACTS };
const ssh = (local: string, localHome: string, home = '/home/dev'): Place => ({
  kind: 'ssh', hostId: 'host-a', home, shellName: 'fish', localHome,
  roots: [{ local, host: '/home/dev/projects/api' }, { local: `${local}/docs/`, host: '/srv/docs/' }],
});
const winSsh = ssh('C:\\Users\\dev\\Remote\\p1', 'C:\\Users\\dev\\homes\\a');
const posixSsh = ssh('/Users/dev/Remote/p1', '/Users/dev/homes/a');

const paths = [
  '', '.', '/', '\\', 'a', 'a/b', 'a\\b', '..', '../x', 'C:', 'C:\\', 'c:/work/', 'C:\\proj\\.kangentic\\x.json', 'D:\\a b\\ü.txt',
  'C:\\Users\\dev\\Remote\\p1', 'C:\\Users\\dev\\Remote\\p1\\', 'c:\\users\\DEV\\remote\\P1\\src\\A.ts', 'C:/Users/dev/Remote/p1//src/../README.md', 'C:\\Users\\dev\\Remote\\p1-copy\\a', 'C:\\Users\\dev\\Remote\\p1\\docs', 'C:\\Users\\dev\\Remote\\p1\\docs\\a.md', 'C:\\Users\\dev\\Remote\\p1\\..\\x',
  'C:\\Users\\dev\\homes\\a', 'C:\\Users\\dev\\homes\\a\\.claude\\x.jsonl', 'C:\\Users\\dev\\homes\\a\\..\\b', 'C:\\Users\\dev\\homes\\a\\..x', 'D:\\Users\\dev\\homes\\a\\x',
  '/Users/dev/Remote/p1', '/Users/dev/Remote/p1/src/a.ts', '/users/dev/remote/p1/src/a.ts', '/Users/dev/Remote/p1/docs/a.md', '/Users/dev/homes/a/.claude/x.jsonl', '/Users/dev/homes/ab', '/Users/dev/homes/a/..x',
  '/home/dev', '/home/dev/', '/home/dev/.claude/projects/-mnt-c-proj/abc.jsonl', '/home/developer/x', '/home/dev/projects/api', '/home/dev/projects/api/src/a.ts', '/home/dev/projects/api-old/a.ts', '/home/dev/projects/api/../../secrets.txt', '/home/dev/projects/api/a\\..\\..\\escaped.txt', '/home/dev/a\\..\\..\\escaped.txt',
  '/srv/docs', '/srv/docs/a/b.md', '/etc/hosts', '//srv/docs/x', '/home/dev/x\n/', '/mnt', '/mnt/c', '/mnt/d/', '/mnt/c/proj//.kangentic/x.json', '/mnt/cd/x', '/mnt/c/a\nb', '/MNT/c/x',
  '\\\\wsl.localhost\\Ubuntu\\home\\dev\\x', '\\\\wsl.localhost\\ubuntu\\home\\dev\\x', '\\\\wsl.localhost\\Debian\\home\\dev\\x', '\\\\wsl$\\Debian\\x', '\\\\wsl$\\Ubuntu', '\\\\fileserver\\share\\a.txt',
];

const placePaths = (path: string, place: Place | null) => [
  targets.cliPathForTarget(path, place),
  targets.hostPathForTarget(path, place),
  targets.driveMountToWindowsPath(path),
  place?.kind !== 'ssh' ? null : [
    targets.localPathToHost(path, place.roots), targets.isUnderLocalRoot(path, place.roots), targets.isUnderHostRoot(path, place.roots), targets.rootPathToHost(path, place),
    targets.hostPathToLocal(path, place.roots), targets.mirrorPathToHost(path, place), targets.hostPathToMirror(path, place),
  ],
];
const pathInputs = (own: Place, other: Place): Array<[string, Place | null]> => paths.flatMap((path) => [null, wslPlace, own, other].map((place): [string, Place | null] => [path, place]));

const STORED = { kind: 'wsl', distro: 'Ubuntu', homeLinux: '/home/dev', homeUnc: '\\\\wsl.localhost\\Ubuntu\\home\\dev', uncRoot: '\\\\wsl.localhost\\Ubuntu', env: { CODEX_HOME: '/home/dev/.config/codex' }, linuxCliPath: '/home/dev/.local/bin/claude' };
const STORED_SSH = { kind: 'ssh', hostId: 'host-a', home: '/home/dev', shellName: 'fish', localHome: 'C:\\homes\\a', roots: [{ local: 'C:\\p', host: '/srv/p' }], linuxCliPath: 'claude' };
const stored = [
  null, '', 'not json', 'null', '1', '"wsl"', '[]', '{}', ...[
    STORED, STORED_SSH, { kind: 'wsl', distro: 'Ubuntu' }, { kind: 'wsl' }, { kind: 'wsl', distro: '' }, { kind: 'wsl', distro: 'My Distro' }, { kind: 'wsl', distro: '-x' }, { kind: 'wsl', distro: 'Ubuntu-22.04', homeUnc: 'x', uncRoot: 'y' }, { kind: 'wsl', distro: 7 },
    { ...STORED, homeUnc: '' }, { ...STORED, uncRoot: undefined }, { ...STORED, homeLinux: 5 }, { ...STORED, env: null }, { ...STORED, env: 'x' }, { ...STORED, env: [] }, { ...STORED, env: {} }, { ...STORED, env: { XDG_STATE_HOME: '/s', API_KEY: 'secret', CODEX_HOME: '/x', GROK_HOME: '', QWEN_HOME: 1 } }, { ...STORED, linuxCliPath: 'C:\\bin\\claude.exe' }, { ...STORED, extra: 1 },
    { linuxCliPath: '/b', kind: 'wsl', uncRoot: 'r', homeUnc: 'h', distro: 'D' }, { kind: 'ssh', home: '/home/dev' }, { kind: 'ssh', hostId: '' }, { kind: 'ssh', hostId: 'h' }, { kind: 'ssh', hostId: 'h', roots: [{ local: 1 }, 'x', null, { local: 'a', host: '/b', more: 1 }, { local: '', host: '' }] }, { kind: 'ssh', hostId: 'h', roots: { local: 'a', host: 'b' } },
    { ...STORED_SSH, linuxCliPath: '/home/dev/bin/claude' }, { ...STORED_SSH, linuxCliPath: '' }, { ...STORED_SSH, home: 5, shellName: '', localHome: null }, { kind: 'future', distro: 'Ubuntu' }, { kind: ['wsl'], distro: 'Ubuntu' },
  ].map((value) => JSON.stringify(value)),
];

const BEGIN = '__KANGENTIC_ENV_BEGIN__';
const END = '__KANGENTIC_ENV_END__';
const ENVIRONMENT = ['Welcome', BEGIN, 'SHELL=/bin/bash', 'HOME=/home/dev', 'PATH=/a:/b=c', 'XDG_DATA_HOME=/data', 'CODEX_HOME=/codex', 'QWEN_HOME=', 'SECRET=no', 'second line', '=x', END, 'HOME=/late'].join('\n');
const PATHS = '\\\\wsl.localhost\\Ubuntu\\home\\dev\r\n\\\\wsl.localhost\\Ubuntu\\\r\nnat\r\n';
const outputs = [
  ENVIRONMENT, ENVIRONMENT.replaceAll('\n', '\r\n'), ENVIRONMENT.split('').join('\0'), ENVIRONMENT.replace(BEGIN, ''), ENVIRONMENT.replace(END, ''), `${END}\n${ENVIRONMENT}`, `${BEGIN}\nHOME=/a\nHOME=/b\n${BEGIN}\nPATH=x\n${END}`, ` ${BEGIN}\nHOME=/a\n${END}`, `${BEGIN}\n${END}`,
  PATHS, PATHS.split('').join('\0'), '\\\\wsl$\\Debian\\home\n\\\\wsl$\\Debian\\\nmirrored', 'one', 'one\n\n  two//\\\\ ', 'one\ntwo\nbridged', '\n\n', '', 'Ubuntu\r\nDEBIAN \r\n\r\ndocker-desktop', 'a\rb\nc',
];

const linkPlaces: LinkPathPlace[] = [{ kind: 'local' }, { kind: 'wsl', distro: 'Ubuntu' }, { kind: 'wsl', distro: null }, { kind: 'wsl', distro: '' }];
const printed = [
  '', '.', '..', 'a.ts', 'src/a.ts', 'src\\a.ts', '..\\other\\a.ts', '../../../../../host/share/a', 'C:\\Users\\dev\\a.ts', 'C:/Users/dev/../a.ts', 'c:a.ts', 'C:', '~', '~/a.ts', '~\\a.ts', '~x/a', '/c/Users/dev/a.ts', '/c', '/c/', '/cd/x', '/etc/hosts', '/', '\\x', '/c/a\nb',
  '\\\\fileserver\\share\\a.txt', '//fileserver/share/a.txt', '\\\\.\\PhysicalDrive0', '//./x', '\\\\?\\C:\\a.txt', '\\\\?\\UNC\\fileserver\\share\\a.txt', '\\\\wsl.localhost\\Ubuntu\\home\\dev\\a.ts', '\\\\wsl$\\ubuntu\\home\\a.ts', '//wsl.localhost/Ubuntu/home/a.ts', '\\\\wsl.localhost\\Debian\\a.ts', '\\\\wsl.localhost\\Ubuntu\\..\\..\\fileserver\\share\\a.txt', '\\\\wsl.localhost',
  '/mnt/c/Users/dev/a.ts', '/mnt/c/../d/a.ts', '/home/../../etc/hosts', '/home/dev/a.ts', '///x', 'src\\a\0.ts', 'x'.repeat(1024), 'x'.repeat(1025), '😀'.repeat(513), 'a b/ü.ts', './', 'a/', '\\/x', '/\\x',
];

async function factsOf(distro: string, answers: Array<string | null>) {
  wsl.resetWslDistroCacheForTests();
  const calls: Array<[string[], number]> = [];
  const run: wsl.WslExec = async (args, timeoutMs) => {
    calls.push([[...args], timeoutMs]);
    const answer = answers[calls.length - 1];
    if (answer === null) throw Object.assign(new Error('Command failed: wsl.exe'), { stdout: '', stderr: 'no such distro\r\n' });
    return { stdout: answer, stderr: '' };
  };
  try {
    return [await wsl.resolveWslDistroFacts(distro, run), null, calls];
  } catch (error) {
    return [null, (error as Error).message, calls];
  }
}

type HostResult = { code: number | null; stdout: string; stderr: string; timedOut: boolean; error?: string };
async function onHost(answer: HostResult, cwd: string | undefined, timeout: number, env: Record<string, string> | undefined) {
  const asked: unknown[] = [];
  const files = { runCommand: async (request: unknown) => { asked.push(request); return answer; } } as unknown as targets.SshPlaceFiles;
  const target = { kind: 'ssh', hostId: 'host-a', home: '/home/dev', shellName: 'bash', localHome: '', roots: [{ local: 'C:\\shells\\p1', host: '/srv/api' }], linuxCliPath: 'probe-cli', files } as targets.CliTarget;
  try {
    return [await targets.execCliForTarget(target, ['--version'], { cwd, timeout, env }), asked];
  } catch (error) {
    const { message, stdout, stderr, code, killed } = error as targets.HostCommandError;
    return [{ message, stdout, stderr, code, killed }, asked];
  }
}
const answered = (part: Partial<HostResult>): HostResult => ({ code: null, stdout: 'out', stderr: 'err', timedOut: false, ...part });

const variables: Array<Array<[string, string | null]>> = [[], [['TOKEN', 's'], ['NO_COLOR', '1']], [['MAX', '0'], ['API_KEY', null]], [['API_KEY', null]], [['A', '']]];

export const recordings = {
  'place-paths-win32': { platform: 'win32', call: placePaths, inputs: pathInputs(winSsh, { ...winSsh, home: '/', localHome: '' } as Place) },
  'place-paths-linux': { platform: 'linux', call: placePaths, inputs: pathInputs(posixSsh, winSsh) },
  'stored-places': {
    call: (raw: string | null) => {
      const value = targets.parseStoredCliTarget(raw);
      const place = targets.placeOfRecord({ cli_target: raw });
      return [value, place, targets.serializeCliTarget(place), targets.targetOfPlace(place), targets.placeIdentity(value), targets.isSameCliPlace(raw, place)];
    },
    inputs: stored.map((raw) => [raw]),
  },
  places: {
    platform: 'win32',
    call: (place: Place | null) => [
      targets.serializeCliTarget(place), targets.placeIdentity(place), targets.shellForTarget(place), targets.cliPlatformForTarget(place), place ? targets.cliHomeDir(place) : 'C:\\Users\\dev', targets.remoteExportPath(place, 'goose', 'a1b2.c-d'),
      [targets.pulledProjectRoot({ cwd: 'cwd', projectRoot: 'root', cliTarget: place }), targets.pulledProjectRoot({ cwd: 'cwd', projectRoot: '', cliTarget: place }), targets.pulledProjectRoot({ cwd: 'cwd', cliTarget: place })],
      [targets.isSameCliPlace(null, place), targets.isSameCliPlace('{"kind":"wsl","distro":"UBUNTU"}', place)],
    ],
    inputs: [null, wslPlace, winSsh, { ...wslPlace, linuxCliPath: '/bin/claude' }, { ...wslPlace, linuxCliPath: 'claude' }, { ...winSsh, linuxCliPath: 'claude' }, { ...wslPlace, distro: 'Debian', facts: { ...FACTS, env: {} } }].map((place) => [place as Place | null]),
  },
  'wsl-cli-paths': {
    call: (text: string) => [targets.isPlainIdName(text), targets.parseWslCliPath(text, 'win32'), targets.parseWslCliPath(text, 'linux')],
    inputs: ['', 'a', '_', '-a', '.a', 'a-b.c', 'a b', 'a/b', 'é', 'a\n', '01HX-abc_9', '\\\\wsl$\\Ubuntu', '\\\\wsl$\\Ubuntu\\', '\\\\wsl.localhost\\Ubuntu\\home\\dev\\claude', '//wsl.localhost/Ubuntu-22.04/usr/bin/claude', '\\\\wsl.localhost\\My Distro\\usr\\bin\\claude', '\\\\wsl.localhost\\-x\\usr\\bin\\claude', 'C:\\bin\\claude.exe'].map((text) => [text]),
  },
  'wsl-invocations': {
    platform: 'win32',
    call: (place: Place, args: string[], env: Array<[string, string | null]>, environment: Record<string, string>) => {
      const before = { SystemRoot: process.env.SystemRoot, WSLENV: process.env.WSLENV };
      const set = (values: Record<string, string | undefined>) => {
        for (const name of ['SystemRoot', 'WSLENV']) {
          if (values[name] === undefined) delete process.env[name];
          else process.env[name] = values[name];
        }
      };
      set(environment);
      try {
        return targets.cliInvocationForTarget({ ...place, linuxCliPath: '/home/dev/bin/claude' }, args, Object.fromEntries(env.map(([name, value]) => [name, value ?? undefined])));
      } finally {
        set(before);
      }
    },
    inputs: variables.flatMap((env): Array<[Place, string[], Array<[string, string | null]>, Record<string, string>]> => [
      [wslPlace, ['--version'], env, {}],
      [{ ...wslPlace, facts: { ...FACTS, interactivePath: '' } }, ['export', 'ses 1'], env, { SystemRoot: 'D:\\Win', WSLENV: 'USERPROFILE/p' }],
      [wslPlace, [], env, { SystemRoot: '', WSLENV: '' }],
    ]),
  },
  'host-commands': {
    platform: 'win32',
    call: onHost,
    inputs: [
      [answered({ code: 0 }), undefined, 5000, undefined], [answered({ code: 0 }), 'C:\\shells\\p1\\src', 5000, { A: '1' }], [answered({ code: 0 }), '', 5000, undefined], [answered({ code: 3 }), undefined, 5000, undefined], [answered({ code: null }), undefined, 5000, undefined],
      ...[499, 500, 1500, 2499, 60_000].map((timeout) => [answered({ timedOut: true }), undefined, timeout, undefined]), [answered({ error: 'spawn probe-cli ENOENT' }), undefined, 5000, undefined], [answered({ error: 'The folder is gone.', timedOut: true }), undefined, 5000, undefined], [answered({ error: '', code: 0 }), undefined, 5000, undefined],
    ] as Array<[HostResult, string | undefined, number, Record<string, string> | undefined]>,
  },
  'wsl-output': {
    call: (text: string) => [[...wsl.parseInteractiveEnvironment(text)], wsl.parsePathsAndMode(text), [...wsl.parseRunningDistroNames(text)].sort()],
    inputs: outputs.map((text) => [text]),
  },
  'wsl-failure': {
    call: (message: string, stdout: string, stderr: string) => wsl.describeWslFailure(Object.assign(new Error(message), { stdout, stderr })),
    inputs: [['x', '', '\n  no node \nmore'], ['x', 'only\r\nout', ' \n'], ['spawn ENOENT', '', ''], ['\nsecond', '', ''], ['a\0b\r\nc', '', '\0'], ['', '', ''], [' padded ', '', '']],
  },
  'wsl-facts': { call: factsOf, inputs: [['Ubuntu', [ENVIRONMENT, PATHS]], ['Ubuntu', [null]], ['Ubuntu', [`${BEGIN}\n${END}`]], ['Arch', [`${BEGIN}\nHOME=\nPATH=/x\n${END}`]], ['Arch', [ENVIRONMENT, 'one']], ['Arch', [ENVIRONMENT, null]]] as Array<[string, Array<string | null>]> },
  'link-paths': {
    call: (path: string, place: LinkPathPlace, cwd: string, platform: NodeJS.Platform) => resolveLinkPath(path, { place, cwd, platform, homeDirectory: platform === 'win32' ? 'C:\\Users\\dev' : '/home/dev' }),
    inputs: printed.flatMap((path): Array<[string, LinkPathPlace, string, NodeJS.Platform]> => [
      ...linkPlaces.flatMap((place) => ['C:\\Users\\dev\\project', '\\\\wsl.localhost\\Ubuntu\\home\\dev', '\\\\fileserver\\share\\p'].filter((cwd) => cwd.startsWith('C:') || !/^c:(?![\\/])/i.test(path)).map((cwd): [string, LinkPathPlace, string, NodeJS.Platform] => [path, place, cwd, 'win32'])),
      [path, linkPlaces[0], '/home/dev/project', 'linux'], [path, linkPlaces[0], '/home/dev/project', 'darwin'],
    ]),
  },
  'link-places': {
    call: (shell: string, commandCwd: string, cliTarget: StoredCliTarget | null, runsOnRemoteServer: boolean) => linkPlaceOfSession({ shell, commandCwd, cliTarget, runsOnRemoteServer }),
    inputs: ['powershell', 'wsl', 'wsl -d Ubuntu'].flatMap((shell) => ['C:\\p', '\\\\wsl.localhost\\Debian\\home'].flatMap((cwd) => [null, STORED, STORED_SSH].flatMap((target) => [false, true].map((remote): [string, string, StoredCliTarget | null, boolean] => [shell, cwd, target as StoredCliTarget | null, remote])))),
  },
};
