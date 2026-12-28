import {
  dubiousOwnershipRefusalText,
  gitFailureCause,
  gitOsReason,
  gitSubcommandOfArgs,
  GitCommandError,
  isNotARepositoryError,
} from '../../../../../../src/main/git/git-command-error';
import { GitDirectoryMissingError } from '../../../../../../src/main/git/git-client';
import {
  GitUserStateError,
  isFolderGoneCode,
  isFolderGoneError,
  isPlainSetupScriptExit,
  isProjectFolderMissing,
  isRepositoryStateRefusal,
  ProjectFolderMissingError,
  projectFolderMissingOr,
  StaleWorktreeDirectoryError,
  WorktreeCopyLimitError,
  worktreeFailureCause,
  WorktreeSetupScriptError,
} from '../../../../../../src/main/git/worktree-errors';
import { describeWorktreePathLengthCause, isPathLengthError } from '../../../../../../src/main/git/windows-path-budget';

/** One error of a chain, outermost first. The Rust test builds the same chain. */
interface Link {
  kind: string;
  message?: string;
  stdout?: string;
  code?: string | number;
  exitCode?: number;
  signal?: string;
  timedOut?: boolean;
}

function buildChain(links: Link[]): unknown {
  let cause: unknown;
  for (const link of [...links].reverse()) {
    const message = link.message ?? '';
    const options = cause === undefined ? undefined : { cause };
    switch (link.kind) {
      case 'command':
        cause = new GitCommandError({ stdout: link.stdout ?? '', stderr: message, exitCode: 128 }, options);
        break;
      case 'directory':
        cause = new GitDirectoryMissingError(options);
        break;
      case 'project':
        cause = new ProjectFolderMissingError(options);
        break;
      case 'stale':
        cause = new StaleWorktreeDirectoryError(message, options);
        break;
      case 'setup':
        cause = new WorktreeSetupScriptError(message, options);
        break;
      case 'state':
        cause = new GitUserStateError(message, options);
        break;
      case 'limit':
        cause = new WorktreeCopyLimitError(message);
        break;
      default: {
        const { code, exitCode, signal, timedOut } = link;
        cause = Object.assign(new Error(message, options), {
          ...(code === undefined ? {} : { code }),
          ...(exitCode === undefined ? {} : { exitCode }),
          ...(signal === undefined ? {} : { signal }),
          ...(timedOut === undefined ? {} : { timedOut }),
        });
      }
    }
  }
  return cause;
}

const DUBIOUS = [
  "fatal: detected dubious ownership in repository at '//wsl.localhost/Ubuntu/home/dev/project'",
  "\t'S-1-5-21-1-2-3-1000'",
  '',
].join('\n');

const REFUSALS = [
  '',
  'nothing known',
  'fatal: not a git repository (or any of the parent directories): .git\n',
  'warning: Not a git repository. Use --no-index to compare two paths outside a working tree\n',
  'usage: git diff --no-index [<options>] <path> <path>\n',
  'note\r\nfatal: not a git repository: x\r\n',
  'note\u2028fatal: not a git repository: x',
  'fatal: not a git repositoryx',
  "fatal: cannot lock ref 'refs/heads/main': Unable to create '/repo/.git/refs/heads/main.lock': File exists.\n",
  "error: open(\"file.txt\"): Permission denied\nfatal: x\n",
  'fatal: could not open \'a\': Permission denied\r\nmore',
  'fatal: could not open \'a\': Permission denied (publickey)',
  'error: unable to write file a.bin: No space left on device\n',
  "git-lfs filter-process: line 1: git-lfs: command not found\nfatal: a.psd: smudge filter lfs failed\n",
  "error: invalid path 'aux.txt'\nfatal: Could not reset index file to revision 'HEAD'.\n",
  "fatal: ambiguous argument 'nope': unknown revision or path not in the working tree.\nUse '--'\n",
  "fatal: invalid object name 'nope'.\n",
  'fatal: Not a valid object name nope\n',
  'fatal: Not a valid commit name nope\n',
  'fatal: Needed a single revision\n',
  'fatal: bad object 0123456789\n',
  "fatal: malformed object at 'refs/heads/x'\n",
  'fatal: missing object 0123abcdef for refs/heads/x\n',
  'fatal: missing object xyz for refs/heads/x\n',
  'fatal: invalid gitfile format: /x/.git\n',
  'fatal: no path in gitfile: /x/.git\n',
  'fatal: gitfile does not point to a valid repository: /x\n',
  'fatal: unknown repository extension found:\n\tworktreeconfig\n',
  'fatal: unknown repository extensions found:\n\ta\n\tb\n',
  'fatal: Expected git repo version <= 1, found 2\n',
  DUBIOUS,
  "fatal: Unable to create '/repo/.git/index.lock': File exists.\n\nAnother git process\n",
  'error: bad signature\nfatal: .git/index: index file corrupt\n',
  'fatal: .git/index: index file smaller than expected\n',
  'error launching git: The filename or extension is too long.\n',
  "fatal: 'x' is already checked out at '/repo'\n",
  "fatal: 'x' is already used by worktree at '/repo/wt'\n",
  "fatal: '/repo/wt' is a missing but already registered worktree;\n",
  "fatal: a branch named 'é😀' already exists\n",
  "fatal: '/repo/wt' already exists\n",
  'fatal: invalid reference: origin/nope\n',
  "fatal: 'a..b' is not a valid branch name\n",
];

const OS_REASONS = [
  'error: unable to create file a/b: Filename too long\n',
  'error: unable to create file a/b: File name too long\n',
  "fatal: cannot open '.git/x': No such file or directory\r\n",
  'error: x: NOT A DIRECTORY\n',
  'fatal: x: Is a directory',
  'fatal: x: File exists',
  'fatal: x: Directory not empty',
  'fatal: x: Invalid argument',
  'fatal: x: Read-only file system',
  'fatal: x: Device or resource busy',
  'fatal: x: Resource busy',
  'fatal: x: Resource temporarily unavailable',
  'fatal: x: Too many open files',
  'fatal: x: Too many open files in system',
  'fatal: x: Input/output error',
  'fatal: x: I/O error',
  'fatal: x: File exists\nerror: y: Is a directory\n',
  'error: nothing known: here\nfatal: x: File exists',
  'warning: x: File exists',
  'error: File exists',
  'error: x: \u00a0File exists\ufeff',
  'error: x: File exists.',
];

const CHAINS: Link[][] = [
  [{ kind: 'plain', message: 'boom' }],
  [{ kind: 'command', stdout: 'FILE TEXT\n', message: DUBIOUS }],
  [{ kind: 'plain', message: 'Worktree setup failed' }, { kind: 'command', message: DUBIOUS }],
  [{ kind: 'plain', message: 'outer' }, { kind: 'plain', message: 'inner' }, { kind: 'command', message: DUBIOUS }],
  [{ kind: 'command', message: 'fatal: not a git repository: .git\n' }],
  [{ kind: 'plain', message: 'fatal: not a git repository: .git\n' }],
  [{ kind: 'directory' }],
  [{ kind: 'directory' }, { kind: 'plain', message: 'ENOENT: stat', code: 'ENOENT' }],
  [{ kind: 'directory' }, { kind: 'plain', message: 'ENOTDIR: stat', code: 'ENOTDIR' }],
  [{ kind: 'directory' }, { kind: 'plain', message: 'EACCES: stat', code: 'EACCES' }],
  [{ kind: 'directory' }, { kind: 'plain', message: 'no code' }],
  [{ kind: 'plain', message: 'stat failed' }, { kind: 'plain', message: 'ENOENT', code: 'ENOENT' }],
  [{ kind: 'project' }],
  [{ kind: 'project' }, { kind: 'directory' }],
  [{ kind: 'plain', message: 'a' }, { kind: 'plain', message: 'b' }, { kind: 'project' }],
  [
    { kind: 'plain', message: '1' }, { kind: 'plain', message: '2' }, { kind: 'plain', message: '3' },
    { kind: 'plain', message: '4' }, { kind: 'project' },
  ],
  [
    { kind: 'plain', message: '1' }, { kind: 'plain', message: '2' }, { kind: 'plain', message: '3' },
    { kind: 'plain', message: '4' }, { kind: 'plain', message: '5' }, { kind: 'project' },
  ],
  [{ kind: 'stale', message: 'left over' }],
  [{ kind: 'plain', message: 'outer' }, { kind: 'stale', message: "fatal: '/repo/wt' already exists" }],
  [{ kind: 'limit', message: 'Too many files' }],
  [{ kind: 'state', message: 'pick a branch' }, { kind: 'command', message: "fatal: 'x' is already checked out at '/r'" }],
  [{ kind: 'setup', message: 'script' }],
  [{ kind: 'setup', message: 'script' }, { kind: 'plain', message: 'exited', exitCode: 1, timedOut: false }],
  [{ kind: 'plain', message: 'outer' }, { kind: 'setup', message: 'script' }, { kind: 'plain', message: 'x', exitCode: 2 }],
  [
    { kind: 'plain', message: 'a' }, { kind: 'plain', message: 'b' },
    { kind: 'setup', message: 'script' }, { kind: 'plain', message: 'x', exitCode: 2 },
  ],
  [{ kind: 'setup', message: 'script' }, { kind: 'plain', message: 'x', exitCode: 0 }],
  [{ kind: 'setup', message: 'script' }, { kind: 'plain', message: 'x', exitCode: -1 }],
  [{ kind: 'setup', message: 'script' }, { kind: 'plain', message: 'x', exitCode: 0xC0000005 }],
  [{ kind: 'setup', message: 'script' }, { kind: 'plain', message: 'x', exitCode: 0xBFFFFFFF }],
  [{ kind: 'setup', message: 'script' }, { kind: 'plain', message: 'x', exitCode: 0xD0000000 }],
  [{ kind: 'setup', message: 'script' }, { kind: 'plain', message: 'x', signal: 'SIGKILL', timedOut: false }],
  [{ kind: 'setup', message: 'script' }, { kind: 'plain', message: 'x', exitCode: 1, timedOut: true }],
  [{ kind: 'setup', message: 'script' }, { kind: 'plain', message: 'x', exitCode: 1, code: 'ENOENT' }],
  [{ kind: 'setup', message: 'script' }, { kind: 'plain', message: 'x', exitCode: 1, code: 7 }],
  [{ kind: 'plain', message: "fatal: '/w' already exists" }, { kind: 'plain', message: 'fatal: x: smudge filter lfs failed' }],
  [{ kind: 'plain', message: 'FATAL: X: SMUDGE FILTER LFS FAILED' }],
  ...[4, 5].map((depth) => [
    ...Array.from({ length: depth }, (_, index) => ({ kind: 'plain', message: String(index) })),
    { kind: 'plain', message: 'fatal: x: smudge filter lfs failed' },
  ]),
  [{ kind: 'plain', message: 'cmake failed' }, { kind: 'plain', message: 'The filename or extension is too long.' }],
  [{ kind: 'plain', message: 'mkdir ENAMETOOLONG' }],
  [{ kind: 'plain', message: "ninja: error: manifest 'build.ninja' still dirty after 100 tries" }],
  [
    ...Array.from({ length: 7 }, (_, index) => ({ kind: 'plain', message: String(index) })),
    { kind: 'plain', message: 'Filename longer than 260 characters' },
  ],
  [
    ...Array.from({ length: 8 }, (_, index) => ({ kind: 'plain', message: String(index) })),
    { kind: 'plain', message: 'Filename longer than 260 characters' },
  ],
];

function nameOf(error: unknown): string {
  return (error as Error).name;
}

function describeChain(links: Link[]): Record<string, unknown> {
  const error = buildChain(links);
  const setup = error instanceof WorktreeSetupScriptError ? error : null;
  return {
    name: nameOf(error),
    message: (error as Error).message,
    refusalText: dubiousOwnershipRefusalText(error),
    notARepository: isNotARepositoryError(error),
    folderGone: isFolderGoneError(error),
    convertedName: nameOf(projectFolderMissingOr(error)),
    convertedMessage: (projectFolderMissingOr(error) as Error).message,
    projectFolderMissing: isProjectFolderMissing(error),
    failureCause: worktreeFailureCause(error),
    plainSetupScriptExit: isPlainSetupScriptExit(error),
    pathLength: isPathLengthError(error),
    setup: setup && {
      code: setup.code ?? null,
      exitCode: setup.exitCode ?? null,
      signal: setup.signal ?? null,
      timedOut: setup.timedOut ?? null,
      plainExit: setup.plainExit,
    },
  };
}

function describeCommandError(stdout: string, stderr: string, exitCode: number, args?: string[]): Record<string, unknown> {
  const error = new GitCommandError({ stdout, stderr, exitCode, ...(args ? { args } : {}) });
  return {
    name: error.name,
    message: error.message,
    gitCause: error.gitCause,
    osReason: error.osReason,
    exitCode: error.exitCode,
    gitSubcommand: error.gitSubcommand,
    stderr: error.stderr,
  };
}

const LONG_PATH = 'C:\\Users\\dev\\proj\\.kangentic\\worktrees\\é😀';

export const recordings = {
  'git-failure-cause': { call: gitFailureCause, inputs: REFUSALS.map((text) => [text]) },
  'git-os-reason': { call: gitOsReason, inputs: [...REFUSALS, ...OS_REASONS].map((text) => [text]) },
  'git-subcommand': {
    call: gitSubcommandOfArgs,
    inputs: [
      [undefined], [[]], [['status']], [['-C', '/repo', 'worktree', 'add']], [['-c', 'a=b', '-c', 'c=d', 'diff']],
      [['--no-pager', 'log']], [['--git-dir', '/x']], [['-C']], [['--version']], [['bisect']], [['fsck', 'status']], [['']],
      [['--exec-path', '/x', 'cat-file']], [['--namespace', 'n', '--work-tree', 'w', 'ls-files']],
    ],
  },
  'git-command-error': {
    call: describeCommandError,
    inputs: [
      ["Preparing worktree (new branch 'feature')\n", "fatal: a branch named 'feature' already exists\n", 128, ['worktree', 'add']],
      ['', 'error: x: File exists\n', 1],
      ['', '', 0, []],
    ],
  },
  'error-chains': { call: describeChain, inputs: CHAINS.map((links) => [links]) },
  'repository-state-refusal': { call: isRepositoryStateRefusal, inputs: REFUSALS.map((text) => [text]) },
  'worktree-refusal-causes': {
    call: (message: string) => worktreeFailureCause(new Error(message)),
    inputs: REFUSALS.map((text) => [text]),
  },
  'folder-gone-code': {
    call: isFolderGoneCode,
    inputs: [[undefined], ['ENOENT'], ['ENOTDIR'], ['EACCES'], ['']],
  },
  'path-length-cause-win32': {
    call: (worktreePath: string, message: string) => describeWorktreePathLengthCause(worktreePath, new Error(message)),
    platform: 'win32' as const,
    inputs: [[LONG_PATH, 'Filename too long'], [LONG_PATH, 'other']],
  },
  'path-length-cause-linux': {
    call: (worktreePath: string, message: string) => describeWorktreePathLengthCause(worktreePath, new Error(message)),
    platform: 'linux' as const,
    inputs: [['/home/dev/x', 'Filename too long'], ['/home/dev/x', 'other']],
  },
};
