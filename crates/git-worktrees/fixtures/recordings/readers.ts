import { parseRemoteOutput } from '../../../../src/main/git/git-remotes';
import {
  absolutePath,
  globBaseSegments,
  globMaxDepth,
  hasGlobMagic,
  isAtOrUnder,
  isClaudePath,
  linkedFoldersOf,
  normalizeEntry,
} from '../../../../src/main/git/worktree-copy/entry-path';
import { parseWorktreeBranches } from '../../../../src/main/git/worktree-manager';
import { parseWorktreePorcelain } from '../../../../src/main/git/worktree-porcelain';
import { isOtherSystemsPath } from '../../../../src/main/git/worktree-task-mark';

const LISTS = [
  '',
  '\n\n',
  'worktree /repo\nHEAD aaa\nbranch refs/heads/main\n\nworktree /repo/.kangentic/worktrees/5\nHEAD bbb\nbranch refs/heads/feature/x\nlocked\n\n',
  'worktree C:/repo\r\nHEAD aaa\r\nbranch refs/heads/main\r\n\r\nworktree C:/repo/two\r\nHEAD bbb\r\ndetached\r\nlocked by hand\r\n\r\n',
  'worktree /bare\nbare\n\nworktree /gone\nHEAD 000\nbranch refs/heads/old\nprunable gitdir file points to non-existent location\n',
  'HEAD aaa\nbranch refs/heads/nameless\n\nworktree \nHEAD aaa\n\nworktree /a b/c \nbranch refs/remotes/origin/x\nlockedout',
  'worktree /one\nbranch refs/heads/same\n\n\n\nworktree /two\nbranch refs/heads/same\n\nworktree /three\nbranch \n',
  'worktree /one\nworktree /two\nHEAD \nbranch refs/heads/refs/heads/x\nlocked ',
];

const ENTRIES = [
  '', ' ', '.', './', '..', '.env', ' .env ', './.env', '././a/./b', './//a', 'a//b', 'a/', 'a///', '/a', '\\a', 'a\\b',
  '\\\\server\\share', 'C:foo', 'C:\\foo', 'c:', 'cc:foo', '1:foo', 'a/../b', 'a/..', '../a', '.git', '.GIT/hooks', '.git.', '.git. .',
  'a/.git /b', '.github', '.gitignore', '.kangentic', '.Kangentic/x', 'x.kangentic', 'node_modules', 'a/node_modules',
  '*', '**', '**/.env', '.env*', 'config/*.json', 'config/**/x.json', 'a/b?/c', 'a/[bc]/d', 'a/{b,c}', 'a/!(b)', 'a/+(b)', 'a/@(b)',
  'a!b', 'a/b]c', 'a(b)', '!a', 'dist', 'DIST/x', 'distant', 'dist/../x', '.claude', '.CLAUDE/commands', '.claude.json', '.claudes/a',
  'İ/x', 'Straße',
];

const describeEntry = (entry: string) => ({
  normalized: normalizeEntry(entry),
  hasGlobMagic: hasGlobMagic(entry),
  baseSegments: globBaseSegments(entry),
  maxDepth: globMaxDepth(entry),
  isClaude: isClaudePath(entry),
  underDist: isAtOrUnder(entry, 'Dist'),
  absolute: absolutePath('/repo', entry),
});

export const recordings = {
  'worktree-porcelain': { call: parseWorktreePorcelain, inputs: LISTS.map((list) => [list]) },
  'worktree-branches': {
    call: (list: string) => Object.fromEntries(parseWorktreeBranches(list)),
    inputs: LISTS.map((list) => [list]),
  },
  'entry-path-win32': { call: describeEntry, inputs: ENTRIES.map((entry) => [entry]), platform: 'win32' },
  'entry-path-linux': { call: describeEntry, inputs: ENTRIES.map((entry) => [entry]), platform: 'linux' },
  'linked-folders': {
    call: (linkNodeModules: boolean | null, linkFolders: string[] | null) =>
      linkedFoldersOf({ linkNodeModules: linkNodeModules ?? undefined, linkFolders: linkFolders ?? undefined }),
    inputs: [
      [null, null],
      [true, []],
      [false, null],
      [false, ['vendor/', '../out', 'node_modules', 'a\\b', '.git']],
      [true, ['node_modules', '', 'vendor', 'vendor']],
    ],
  },
  'other-systems-path': {
    call: isOtherSystemsPath,
    inputs: ['/', '/a', '//server/a', '///a', '', 'a', '../a', 'C:/a', 'c:\\a', 'C:a', 'C:', 'CC:/a', '\\a'].flatMap((folder) => [
      [folder, 'win32'],
      [folder, 'linux'],
    ]),
  },
  'remote-urls': {
    call: (output: string) => parseRemoteOutput(output).map((remote: { url: string }) => remote.url),
    inputs: [
      [''],
      ['origin\tgit@example.com:v3/org/My%20Project/repo (fetch)\norigin\tgit@example.com:v3/org/My%20Project/repo (push)\n'],
      ['upstream\thttps://example.com/up.git (fetch)\nupstream\thttps://example.com/up.git (push)\norigin\thttps://example.com/fork.git (fetch)\r\norigin\thttps://example.com/fork.git (push)'],
      ['b\t/b (fetch)\na\t/a (fetch)\norigin\t/o (fetch)\nc\t/c (fetch)'],
      ['origin\tC:/Users/dev/My Repos/a repo.git (fetch)\norigin\tC:/Users/dev/My Repos/a repo.git (push)'],
      ['origin\t/one (fetch)\norigin\t/two (fetch)\n  spaced   /three  (fetch)  '],
      ['origin\t/partial (fetch) [blob:none]\nwarning: something\norigin (fetch)\norigin\t/only-push (push)'],
    ],
  },
};
