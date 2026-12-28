import { unquoteGitPath, unquoteGitStatPath } from '../../../../../../src/main/git/git-quoted-path';
import { isKangenticWorktree } from '../../../../../../src/main/git/kangentic-worktree-path';
import { HOOK_DETAIL_CAP, isSafeBranchName, parsePushedBranch } from '../../../../../../src/main/git/push-command';
import {
  candidateWorktreePathsFor,
  legacyAutoBranchNameFor,
  numberTakenFolderFor,
  taskWorktreeFolderFor,
  taskWorktreePathFor,
  worktreesRootFor,
} from '../../../../../../src/main/git/task-worktree-folder';
import { worktreeFolderFromPath, worktreeFolderUnderRoot } from '../../../../../../src/main/git/worktree-folder';

const PUSHES = [
  'git push -u origin feature/x',
  'git push origin HEAD:feature/x --force-with-lease',
  'git push --force-with-lease origin HEAD:feature/x',
  'git push',
  'git push origin',
  'git push -u origin HEAD',
  'git push origin @',
  'git push origin @{u}',
  'git push origin HEAD~1',
  'git push origin main^',
  'git push origin abc1234def5',
  'git push origin ABC1234DEF5',
  'git push origin abc123',
  'git add -A && git commit -m "fix: a && b" && git push -u origin feature/chained',
  'git status; git push origin feature/semi',
  'git status | git push origin feature/piped',
  'git push -u origin feature/first || echo failed',
  'git push origin feature/x\ngit push origin feature/y',
  'git push origin feature/x\r\ngit push origin feature/y',
  'git push origin feature/x feature/y',
  'git push origin feature/x 2>&1',
  'git push origin feature/x > /dev/null',
  'git push > out.txt origin feature/x',
  'git push >out.txt origin feature/x',
  'git push 2>> out.txt origin feature/x',
  'git push &> out.txt origin feature/x',
  'git push & origin feature/x',
  '& git push origin feature/ps',
  '& "C:\\Program Files\\Git\\cmd\\GIT.EXE" push origin feature/ps',
  '&',
  'git -C /repo push origin feature/c',
  'git -c push.default=simple push origin feature/cfg',
  'git --no-pager push origin feature/np',
  'git -C',
  '/usr/bin/git push origin feature/abs',
  'GIT push origin feature/x',
  "git push origin 'feature/single'",
  'git push origin "feature/quoted"',
  'git push origin "feature/\\"q\\$x"',
  "git push origin 'a\\b'",
  'git push origin feature/a\\ b',
  'git push origin feature\\/x',
  'git push origin "unclosed',
  'git push origin feature/x\\',
  'git push origin ""',
  'git push origin +feature/forced',
  'git push origin feature/local:feature/remote',
  'git push origin feature/local:',
  'git push origin refs/heads/feature/full:refs/heads/feature/full',
  'git push origin refs/heads/feature/full',
  'git push origin main~2:feature/from-rev',
  'git push origin main:HEAD',
  'git push origin refs/tags/v1.0',
  'git push origin feature/x:refs/for/main',
  'git push origin :feature/gone',
  'git push origin +:feature/gone',
  'git push origin --delete feature/gone',
  'git push -d origin feature/gone',
  'git push --dry-run origin feature/x',
  'git push -n origin feature/x',
  'git push --tags',
  'git push --all origin',
  'git push --branches origin',
  'git push --mirror origin',
  'git push -o merge_request.create origin feature/mr',
  'git push --push-option ci.skip origin feature/mr2',
  'git push --receive-pack x --exec y origin feature/mr3',
  'git push --repo origin feature/repo',
  'git push --repo origin feature/repo feature/branch',
  'git push origin -x',
  'git push origin -- -x',
  'git push origin -- feature/after-dashes',
  'git push -- -n feature/x',
  'git push origin "a\\b"',
  'git push origin "a\\`b"',
  'git push origin a\\`b',
  'git push origin feature/x..y',
  'git push origin feature/é😀',
  'git push\u00a0origin feature/nbsp',
  'gh pr create --fill',
  'git pushd',
  'git pull origin feature/x',
  'echo git push origin feature/x',
  '',
];

const TAIL = ' && git push -u origin feature/cut';
const CAPPED = `echo ${'a'.repeat(HOOK_DETAIL_CAP - TAIL.length - 5)}${TAIL}`;
const WHOLE_TAIL = ' && git push origin feature/whole --force';
const CAPPED_WHOLE = `echo ${'a'.repeat(HOOK_DETAIL_CAP - WHOLE_TAIL.length - 5)}${WHOLE_TAIL}`;
/** At the cap in UTF-16 units, under it in characters. */
const ASTRAL = `echo ${'a'.repeat(HOOK_DETAIL_CAP - TAIL.length - 7)}😀${TAIL}`;
/** Under the cap in UTF-16 units, over it in bytes. */
const WIDE = `echo ${'é'.repeat(HOOK_DETAIL_CAP - TAIL.length - 6)}${TAIL}`;

const PATHS = [
  '', '/', 'a', 'C:\\Users\\dev\\proj\\.kangentic\\worktrees\\24', 'C:\\Users\\dev\\proj\\.kangentic\\worktrees\\24\\',
  '/home/dev/proj/.kangentic/worktrees/é😀', '/home/dev/proj/.kangentic/worktrees', '.kangentic/worktrees/x',
  '/home/dev/proj/.kangentic/worktrees/x/src', '//wsl.localhost/Ubuntu/p/.kangentic//worktrees//x', '/p/.Kangentic/worktrees/x',
];

const ROOTS: Array<[string, string | null | undefined]> = [
  ['C:\\Proj\\.kangentic\\worktrees', 'c:/proj/.kangentic/WORKTREES/Dns-Setup'],
  ['/proj/.kangentic/worktrees', '/proj/.kangentic/worktrees/dns-setup/'],
  ['/proj/.kangentic/worktrees', '/Proj/.kangentic/worktrees/dns-setup'],
  ['/proj/.kangentic/worktrees', '/proj/.kangentic/worktrees'],
  ['/proj/.kangentic/worktrees', '/proj/.kangentic/worktrees/a/b'],
  ['/proj/.kangentic/worktrees', '/other/.kangentic/worktrees/a'],
  ['/proj/É', '/proj/é/a'],
  ['', 'a'],
  ['/proj', null],
  ['/proj', undefined],
  ['/proj', ''],
];

interface TaskFacts {
  id: string;
  title: string;
  display_id: number;
  worktree_path?: string | null;
  worktree_folder?: string | null;
}

const TASK_ID = 'aaaa1111-0000-0000-0000-000000000000';
const TASKS: TaskFacts[] = [
  { id: TASK_ID, title: 'DNS Setup', display_id: 460, worktree_path: null, worktree_folder: null },
  { id: TASK_ID, title: '!!!', display_id: 0 },
  { id: TASK_ID, title: 'Café 😀 x', display_id: 1.5 },
  { id: TASK_ID, title: 'DNS Setup', display_id: 460, worktree_folder: '460' },
  { id: TASK_ID, title: 'DNS Setup', display_id: 460, worktree_folder: 'pinned', worktree_path: 'C:\\p\\.kangentic\\worktrees\\stored' },
  { id: TASK_ID, title: 'DNS Setup', display_id: 460, worktree_path: '/p/.kangentic/worktrees/stored/' },
  { id: TASK_ID, title: 'DNS Setup', display_id: 460, worktree_path: '/p/.kangentic/worktrees/460', worktree_folder: '' },
  { id: 'short', title: 'x', display_id: -3 },
];

function describeTaskFolders(task: TaskFacts, projectPath: string): Record<string, unknown> {
  return {
    root: worktreesRootFor(projectPath),
    folder: taskWorktreeFolderFor(task),
    path: taskWorktreePathFor(task, projectPath),
    numberTaken: numberTakenFolderFor(task),
    legacyName: legacyAutoBranchNameFor(task),
    candidates: candidateWorktreePathsFor(task, projectPath),
  };
}

const QUOTED = [
  '', '"', '""', 'plain.txt', '"plain.txt"', '"a\\ab"', '"a\\bb"', '"a\\tb"', '"a\\nb"', '"a\\vb"', '"a\\fb"', '"a\\rb"', '"a\\\\b"',
  '"a\\"b"', '"\\344\\270\\255\\346\\226\\207.txt"', '"a\\qb"', '"a\\12b"', '"a\\777b"', '"ab\\"', '"\\344"', '"é\\303\\251"', '"a\\éb"',
  '"\\😀"', '"😀.md"',
];

const STAT_PATHS = [
  ...QUOTED,
  '"docs/a\\"b.txt" => "docs/c\\td.txt"', 'docs/plain.txt => "docs/c\\td.txt"', '"docs/a\\"b.txt" => docs/plain.txt',
  'docs/{old => new}.md', 'docs/old.md => docs/new.md', '"a" => "b" => "c"', 'a => "b" => c', '"a\nb"', '"a\\\nb"', ' => "b"',
];

export const recordings = {
  'pushed-branch': {
    call: (command: string) => parsePushedBranch(command),
    inputs: [...PUSHES, CAPPED, CAPPED_WHOLE, ASTRAL, WIDE, `${CAPPED} `].map((command) => [command]),
  },
  'pushed-branch-told': {
    call: (command: string, possiblyTruncated: boolean) => parsePushedBranch(command, { possiblyTruncated }),
    inputs: [
      [CAPPED, true], [CAPPED, false], ['git push origin a', true], ['git push origin "a"', true], ['git push origin a b', true],
      ['git push origin a\u00a0', true],
    ],
  },
  'safe-branch-name': {
    call: isSafeBranchName,
    inputs: [
      'feature/x', 'release-1.2.3', 'a', 'é😀', '', '-x', '--output=pwned', '@', '@a', 'a b', 'a\u00a0b', 'a\ufeffb', 'a..b', 'a.lock', 'a.',
      'a@{1}', 'a:b', 'a~1', 'a^', 'a?', 'a*', 'a[b', 'a]b', 'a\\b', '/a', 'a/', 'a//b', 'a\u0007b', 'a\u007fb', 'a\u0085b',
      'a'.repeat(255), 'a'.repeat(256), 'é'.repeat(255), '😀'.repeat(128),
    ].map((name) => [name]),
  },
  'kangentic-worktree': { call: isKangenticWorktree, inputs: PATHS.map((path) => [path]) },
  'worktree-folder-from-path': {
    call: worktreeFolderFromPath,
    inputs: [[null], [undefined], ...PATHS.map((path) => [path])],
  },
  'worktree-folder-under-root-win32': { call: worktreeFolderUnderRoot, platform: 'win32' as const, inputs: ROOTS },
  'worktree-folder-under-root-linux': { call: worktreeFolderUnderRoot, platform: 'linux' as const, inputs: ROOTS },
  'task-folders-win32': {
    call: describeTaskFolders,
    platform: 'win32' as const,
    inputs: TASKS.map((task) => [task, 'C:\\Users\\dev\\proj']),
  },
  'task-folders-linux': {
    call: describeTaskFolders,
    platform: 'linux' as const,
    inputs: TASKS.map((task) => [task, '/home/dev/proj/']),
  },
  'unquote-path': { call: unquoteGitPath, inputs: QUOTED.map((path) => [path]) },
  'unquote-stat-path': { call: unquoteGitStatPath, inputs: STAT_PATHS.map((path) => [path]) },
};
