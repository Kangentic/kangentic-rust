import { withoutCrashpadPipeName } from '../../../../../../src/main/shared/child-env';
import * as shape from '../../../../../../src/main/shared/cli-output-shape';
import { escapeHtml } from '../../../../../../src/main/shared/escape-html';
import { gitDirPointerIn } from '../../../../../../src/main/shared/git-file-pointer';
import { mapWithConcurrency } from '../../../../../../src/main/shared/map-with-concurrency';
import { comparable, isLexicallyInside, relativeStaysInside } from '../../../../../../src/main/shared/path-containment';
import * as paths from '../../../../../../src/main/shared/paths';
import { priorityIndexForName, priorityScaleFrom } from '../../../../../../src/main/shared/priority-scale';
// @ts-expect-error The recorder exports what a file keeps to itself.
import { knownProjectRoots, projectRoots, rememberProjectRoots, repositoryLookups } from '../../../../../../src/main/shared/project-roots';

const settled = () => new Promise<void>((resolve) => setImmediate(resolve));

// Time that moves only when nothing else can happen, so the order of events is the same on every run.
const virtualTime = () => {
  const waiting: { at: number; wake: () => void }[] = [];
  let now = 0;
  return {
    sleep: (delay: number) => new Promise<void>((wake) => waiting.push({ at: now + delay, wake })),
    runUntil: async (work: Promise<unknown>) => {
      let done = false;
      void work.finally(() => (done = true));
      for (await settled(); !done; await settled()) {
        waiting.sort((left, right) => left.at - right.at);
        const next = waiting.shift();
        if (!next) throw new Error('nothing left to wait for');
        now = next.at;
        next.wake();
      }
    },
  };
};

const scale = [{ label: 'Low', color: '#111111' }, { label: 'High ', color: '#222222' }, { label: 'Urgent', color: '#333333' }];
const jira = [{ label: 'None', color: '#0' }, { label: 'ÉLEVÉ', color: '#1' }, { label: 'Lowest', color: '#2' }];

const insideWindows = [
  ['C:\\work\\app\\src', 'C:\\work\\app'], ['c:/WORK/app', 'C:\\work\\APP\\'], ['C:\\work\\app2', 'C:\\work\\app'], ['C:\\work', 'C:\\work\\app'], ['D:\\work\\app', 'C:\\work\\app'],
  ['C:\\work\\app\\..\\x', 'C:\\work\\app'], ['C:\\work\\..x', 'C:\\work'], ['\\\\server\\share\\a', '\\\\server\\share'], ['C:\\', 'C:\\'], ['C:\\a', 'C:\\'], ['C:\\ÉTÉ\\a', 'C:\\été'],
];
const insideLinux = [
  ['/work/app/src', '/work/app'], ['/WORK/app', '/work/app'], ['/work/app2', '/work/app'], ['/work', '/work/app'], ['/work/app/../x', '/work/app'], ['/work/..x', '/work'], ['/work/..', '/work'], ['/', '/'], ['/a', '/'],
];
const containment = (platform: NodeJS.Platform, inputs: string[][]) => ({
  platform,
  call: (child: string, parent: string) => [comparable(child, platform), relativeStaysInside(child), isLexicallyInside(child, parent, platform)],
  inputs,
});

const shellPaths = [
  '', 'a\\b', 'C:\\Users\\dev\\repo', 'c:/Users/dev\\repo', 'Z:', 'C:relative', 'C:\\two\nlines\\x', 'C:\\été\\😀', '1:\\x', '/home/dev/.local/bin/claude', '\\\\fileserver\\share\\claude.exe', '//fileserver/share', '\\/mixed\\x', '\\\\', '\\\\\\x', '\\one',
  '\\\\wsl.localhost\\Ubuntu\\home\\dev\\.local\\bin\\claude', '\\\\wsl$\\Ubuntu-24.04\\home\\dev\\bin\\codex', '//wsl.localhost/Debian/usr/local/bin/gemini', '\\\\WSL.LOCALHOST\\Ubuntu\\opt\\x', '\\\\W\u017fL$\\Ubuntu\\opt',
  '\\\\wsl$\\Ubuntu', '\\\\wsl$\\Ubuntu\\', '\\\\wsl.localhost\\Ubuntu\\home\\dev\\', '\\\\wsl.localhost\\Ubuntu\\\\home//dev\\\\', '\\\\wsl.localhost', '\\\\wsl$\\', '\\\\wslx$\\Ubuntu\\a', '\\\\wsl$\\Ubuntu\\a\nb', '\\\\wsl$\\Ub\nuntu\\a', '\\\\wsl$\\Ubuntu\\a\n',
];
const wslHead = '\\\\wsl.localhost\\Ubuntu\\home\\dev\\.local\\bin\\claude';
const commands = [
  '', 'claude -p', `'${wslHead}' --resume abc`, `"${wslHead}" --resume abc`, `${wslHead} --resume abc`, `'${wslHead}' --settings 'C:\\x\\settings.json'`, "'\\\\fileserver\\share\\claude.exe' -p", '"\\\\fileserver\\share\\a b.exe" -p', '\\\\fileserver\\share\\claude.exe -p',
  "'C:\\Users\\dev\\.local\\bin\\claude.exe' -p", '"C:\\Program Files\\nodejs\\node.exe" "C:\\x y\\z.js"', 'C:\\tools\\claude.exe --x C:\\y', 'C:\\tools\\claude.exe\u00a0x', "'C:\\été\\😀.exe'", "'C:/forward/claude.exe' -p", '"C:\\never closed', "'C:\\it'\\''s\\a.exe' x", '"C:\\two\nlines\\a.exe" x',
  "'\\\\'", '"\\\\"', '\\\\', 'C:', 'C:\\', '"C:\\" x', '"C:" x', "''", '"', "'claude' -p",
];

const shells = [
  undefined, '', 'cmd', 'cmd.exe', 'C:\\Windows\\System32\\cmd.exe', 'powershell', 'PowerShell.exe', '/usr/bin/pwsh', 'C:\\Program Files\\PowerShell\\7\\pwsh.exe', 'nu', 'C:\\Tools\\NU.exe', '/usr/bin/fish',
  'bash', 'C:\\Program Files\\Git\\bin\\bash.exe', '/bin/zsh', 'wsl.exe -d Ubuntu', 'wsl.exe -d powershell', 'WSL -d cmd-test', '/opt/cmdline/bash',
];
const quotedArguments = [
  '', '--', '-p', 'a.b/c:d-e', 'two words', 'C:\\a b\\', 'C:\\a\\b.exe', "it's", 'say "hi"', '\u201ccurly\u201d \u201elow', '`tick` $HOME', '$(whoami) ${HOME} $((1+1))', '100% \\%PATH%', 'one\ntwo\r\nthree\rfour\tfive', '  spaces  \n ', '\ufeffmark', 'été 😀', '\u0000nul', '!bang^ & | < >', "'\\''", '\\"',
];
const quoteCase = (platform: NodeJS.Platform) => ({
  platform,
  call: (shell: string | null, list: string[]) => [
    paths.quoteArgKeepsNewlines(shell ?? undefined),
    list.map((argument) => [paths.quoteArg(argument, shell ?? undefined), paths.quoteArg(argument, shell ?? undefined, { multiline: true })]),
  ],
  inputs: shells.map((shell) => [shell ?? null, quotedArguments]),
});
const adaptCase = (platform: NodeJS.Platform) => ({
  platform,
  call: (shell: string, list: string[]) => [paths.buildSpawnClearPrelude(shell), list.map((command) => paths.adaptCommandForShell(command, shell))],
  inputs: shells.filter((shell) => shell !== undefined).map((shell) => [shell, ['', 'claude -p', "'C:\\Users\\dev\\claude.exe' -p", '"C:\\a b\\x.exe"', `'${wslHead}' x`, '\\\\server\\share\\x.exe']]),
});

const rootsCase = (files: Record<string, string>, projects: string[]) => [projects, files] as const;
const windowsRoots = [
  rootsCase({ 'C:/repo/.git/HEAD': 'x' }, ['C:\\repo\\packages\\app', '', 'C:\\repo\\packages\\app']),
  rootsCase({ 'C:/main/.git/HEAD': 'x', 'C:/else/feature/.git': 'gitdir: C:/main/.git/worktrees/feature\n' }, ['C:\\else\\feature']),
  rootsCase({ '//server/share/repo/sub/.git': 'gitdir: ../.git/modules/sub' }, ['\\\\server\\share\\repo\\sub']),
];
const linuxRoots = [
  rootsCase({}, ['/none/here', 'relative/app', '']),
  rootsCase({ '/repo/.git/HEAD': 'x' }, ['/repo', '/repo/a/b']),
  rootsCase({ '/side/.git': 'gitdir: ../other/.git/worktrees/side\r\n' }, ['/side/in']),
  rootsCase({ '/feat/.git': 'gitdir: /client.git/worktrees/feat\n', '/client.git/worktrees/feat/commondir': '../..\n' }, ['/feat']),
  rootsCase({ '/feat/.git': 'gitdir: /repo/.git/worktrees/feat\n', '/repo/.git/worktrees/feat/commondir': '../..\n' }, ['/feat']),
  rootsCase({ '/feat/.git': 'gitdir: /repo/.git/worktrees/feat\n', '/repo/.git/worktrees/feat/commondir': '' }, ['/feat']),
  rootsCase({ '/feat/.git': 'gitdir: /repo/.git/worktrees/feat\n', '/repo/.git/worktrees/feat/commondir': '\n' }, ['/feat']),
  rootsCase({ '/proj/.git': 'gitdir: /gitdirs/proj\n' }, ['/proj']),
  rootsCase({ '/a/.git': 'gitdir: /.git/modules/a\n' }, ['/a']),
  rootsCase({ '/junk/.git/HEAD': 'x', '/junk/apps/proj/.git': 'not a pointer\n' }, ['/junk/apps/proj']),
];
const roots = (platform: NodeJS.Platform, cases: (readonly [string[], Record<string, string>])[]) => ({
  platform,
  files: (_projects: string[], files: Record<string, string>) => files,
  call: async (projects: string[]) => {
    // The original keeps both for as long as the process runs.
    projectRoots.clear();
    repositoryLookups.clear();
    rememberProjectRoots(projects);
    for (let turn = 0; turn < 200; turn += 1) await settled();
    return knownProjectRoots();
  },
  inputs: cases.map(([projects, files]) => [projects, files]),
});

export const recordings = {
  'without-crashpad-pipe-name': {
    call: withoutCrashpadPipeName,
    inputs: [
      [{}], [{ PATH: '/bin', HOME: '/home/dev', CHROME_CRASHPAD_PIPE_NAME: 'x' }], [{ Chrome_Crashpad_Pipe_Name: 'x', OTHER: 'kept', EMPTY: '' }], [{ SET: 'value', UNSET: undefined }], [{ Path: 'a', PATH: 'b' }],
    ],
  },
  'child-process-env': {
    call: (environment: Record<string, string>, overrides: [string, string | undefined][]) => withoutCrashpadPipeName({ ...environment, ...Object.fromEntries(overrides) }),
    inputs: [
      [{ A: '1', B: '2' }, []], [{ A: '1', B: '2' }, [['A', '3'], ['C', '4']]], [{ A: '1', B: '2' }, [['A', undefined]]], [{ A: '1' }, [['CHROME_CRASHPAD_PIPE_NAME', 'x']]], [{ Path: 'a' }, [['PATH', 'b']]], [{ A: '1' }, [['A', '']]],
    ],
  },
  'cli-output-shape': {
    call: (output: string) => [shape.classifyCliOutputShape(output), shape.describeUnreadableCliOutput(output)],
    inputs: [
      '', ' \n\t\ufeff', '\u0085', '{}', '[]', '[1,2]', '{"a":"}"} x', '{"a":"\\"}"}', '{"a":', '{"a":"b\\', '[[1]', 'hello {"a":1}', 'null', '"text"', '12', '\u001b[31m{"a":1}', '\u001b]0;x', ' \n{"a":1}\n', '{"a":1}\n{"b":2}', '{a:1}', '}{', '[1,]',
      '\ufeff{"a":1}', '["\\ud83d"]', '[1e999]', `${'['.repeat(300)}${']'.repeat(300)}`, '["a\u0001"]', '[01]', '["été 😀"] é', '{]', '[}',
    ].map((output) => [output]),
  },
  'cli-output-length-bucket': {
    call: (text: string, times: number) => shape.cliOutputLengthBucket(text.repeat(times)),
    inputs: [['a', 0], ['a', 1], ['a', 99], ['a', 100], ['é', 99], ['😀', 49], ['😀', 50], ['a', 9999], ['a', 10000], ['😀', 5000]],
  },
  'cli-output-length-buckets': { call: () => shape.CLI_OUTPUT_LENGTH_BUCKETS, inputs: [[]] },
  'escape-html': { call: escapeHtml, inputs: [[''], ['plain é 😀'], ['<a href="x">\'&amp;\'</a>']] },
  'git-dir-pointer-in': {
    call: gitDirPointerIn,
    inputs: [
      '', 'gitdir: /repo/.git/worktrees/a\n', 'gitdir: C:/repo/.git/worktrees/a\r\n', 'gitdir:../x', 'gitdir:   a b  \n', '# note\ngitdir: x', 'x\rgitdir: y\rz', 'a gitdir: x', 'gitdir:', 'gitdir: ', 'gitdir:\n', 'gitdir:\n\n  next \nmore', 'gitdir: é😀\u2028x', 'x\u2029gitdir: y', 'GITDIR: x', 'gitdir: \ufeffa\ufeff', 'gitdir: a\u0085',
    ].map((text) => [text]),
  },
  'map-with-concurrency': {
    call: async (delays: number[], concurrency: number, failing: number[]) => {
      const time = virtualTime();
      const events: string[] = [];
      const work = mapWithConcurrency(delays, concurrency, async (delay, index) => {
        events.push(`start ${index}`);
        await time.sleep(delay);
        events.push(`end ${index}`);
        if (failing.includes(index)) throw new Error(`no ${index}`);
        return index * 10;
      }).catch((error: Error) => error.message);
      await time.runUntil(work);
      return [await work, events];
    },
    inputs: [[[], 3], [[5], 3], [[50, 10, 20, 3, 100], 2], [[50, 10, 20, 3], 10], [[5, 1, 2], 1], [[5, 1, 2], 0], [[10, 10, 5, 5], 2], [[50, 10, 20, 3], 2, [1]], [[5, 20, 10, 1], 3, [2, 1]]].map(([delays, concurrency, failing = []]) => [delays, concurrency, failing]) as [number[], number, number[]][],
  },
  'path-containment-win32': containment('win32', insideWindows),
  'path-containment-linux': containment('linux', insideLinux),
  'priority-scale-from': { call: priorityScaleFrom, inputs: [[undefined], [[]], [scale]] },
  'priority-index-for-name': {
    call: priorityIndexForName,
    inputs: [
      [' high ', scale], ['URGENT', scale], ['Low', [...scale].reverse()], ['Blocker', scale], ['', scale], ['  ', scale], [undefined, scale], [null, scale], [2, scale], [{ label: 'Urgent' }, scale], ['Urgent', []], ['Highest', scale], ['lowest', scale], ['lowest', scale.slice(0, 1)], ['Highest', scale.slice(0, 1)], ['lowest', jira], ['élevé', jira],
    ],
  },
  'project-roots-win32': roots('win32', windowsRoots),
  'project-roots-linux': roots('linux', linuxRoots),
  'shell-paths': {
    call: (path: string) => [paths.toForwardSlash(path), paths.isUncPath(path), paths.parseWslUncPath(path), paths.toGitBashPath(path), paths.toWslPath(path)],
    inputs: shellPaths.map((path) => [path]),
  },
  'convert-windows-exe-path': {
    call: (command: string) => [paths.convertWindowsExePath(command, false), paths.convertWindowsExePath(command, true)],
    inputs: commands.map((command) => [command]),
  },
  'quote-arg-win32': quoteCase('win32'),
  'quote-arg-linux': quoteCase('linux'),
  'adapt-command-win32': adaptCase('win32'),
  'adapt-command-linux': adaptCase('linux'),
  'path-pairs-win32': {
    platform: 'win32',
    call: (left: string, right: string, next: string) => [paths.isSamePath(left, right), paths.resolveForwardSlash(left), paths.replacePathPrefix(left, right, next)],
    inputs: insideWindows.map(([child, parent]) => [child, parent, 'E:\\moved']),
  },
  'path-pairs-linux': {
    platform: 'linux',
    call: (left: string, right: string, next: string) => [paths.isSamePath(left, right), paths.resolveForwardSlash(left), paths.replacePathPrefix(left, right, next)],
    inputs: insideLinux.map(([child, parent]) => [child, parent, '/moved']),
  },
};
