import os from 'node:os';
import { EmptyUsageReadError, IdentityReadError, PlanCheckError, sessionsCanMove, UnreadableUsageError, unreadableUsageKeysOf, usageCacheAgeOf } from '../../../../../../src/main/accounts/account-support';
import type { AgentAccountSupport, EmptyUsageReadReason } from '../../../../../../src/main/accounts/account-support';
import { fileStateOf, isConfirmedMissing, namesAFileHere } from '../../../../../../src/main/agent/shared/confirmed-missing';
import { standardUnixFallbackPaths } from '../../../../../../src/main/agent/shared/fallback-paths';
import { ensureLocalGitExcludes, readFileTracking, removeLocalGitExcludeBlock, resolveGitCommonDir, resolveGitDir, seedLocalGitExcludesOnce, settingsBaseDirectory } from '../../../../../../src/main/agent/shared/git-exclude';
import type { FileTracking } from '../../../../../../src/main/agent/shared/git-exclude';
import { goneKangenticMadeFolders, isKangenticMadeFolder, kangenticMadeFolderOwner, previewProjectRoot, stillGone } from '../../../../../../src/main/agent/shared/kangentic-made-folder';
import { listProjectFolders, noFolderHolds } from '../../../../../../src/main/agent/shared/project-folders';
import { atomicWriteFileWithBackup, collectRelocationPairs, renameOrMergeDirectory } from '../../../../../../src/main/agent/shared/relocation-utils';
import { resolveRunTranscriptPath } from '../../../../../../src/main/agent/shared/run-transcript-path';
import { SharedFolderHolds, sharedFolderKey } from '../../../../../../src/main/agent/shared/shared-folder-holds';
import { pathStoreEvidence } from '../../../../../../src/main/agent/shared/store-evidence';
import { setOffMainExecutor } from '../../../../../../src/main/utility-process/off-main-exec';

const linux = 'linux' as const;
const windows = 'win32' as const;
const each = <Value>(values: Value[]): [Value][] => values.map((value) => [value]);

const madeFolders = ['/p/.kangentic/worktrees/a', '/p/.kangentic/worktrees/a/src/b', '/p/.kangentic/worktrees', '/p/.kangentic/worktrees/', 'C:\\Work\\App\\.kangentic\\worktrees\\fix-it', 'C:\\Work\\.Kangentic\\Worktrees\\x', '/p/.kangentic/data/preview-projects/shop', '/p/.kangentic/data/preview-projects/shop/.kangentic/worktrees/a', '/p/.kangentic/data', '/p/kangentic/worktrees/a', '.kangentic/worktrees/a', '', '/caf\u00e9/.kangentic/worktrees/\u{1f600}'];

type HoldStep = ['retain' | 'release', string | null, string] | ['holds' | 'isHeld', string];
const holds = (steps: HoldStep[]) => {
  const held = new SharedFolderHolds();
  return steps.map((step) => {
    switch (step[0]) {
      case 'retain': return held.retain(step[1] ?? undefined, step[2] as string) ?? null;
      case 'release': return held.release(step[1] ?? undefined, step[2] as string);
      case 'holds': return held.holds(step[1] as string);
      case 'isHeld': return held.isHeld(step[1] as string);
    }
  });
};
const holdSteps = (folder: string, other: string, sameFolder: string): HoldStep[][] => [
  [['retain', 'a', folder], ['retain', 'b', folder], ['holds', 'a'], ['release', 'a', folder], ['isHeld', folder], ['holds', 'a'], ['release', 'b', folder], ['isHeld', folder]],
  [['retain', 'old', folder], ['release', 'old', folder], ['retain', 'new', folder], ['release', 'old', folder], ['isHeld', folder]],
  [['retain', 'a', folder], ['release', 'a', other]],
  [['release', 'a', folder], ['retain', 'b', folder], ['release', 'a', folder]],
  [['retain', 'a', folder], ['retain', 'b', folder], ['retain', 'c', other], ['release', null, folder], ['isHeld', folder], ['isHeld', other], ['release', 'a', folder]],
  [['retain', null, folder], ['retain', '', folder], ['isHeld', folder], ['release', '', folder]],
  [['retain', 'a', sameFolder], ['retain', 'b', folder], ['release', 'b', folder], ['release', 'a', folder]],
  [['retain', 'a', folder], ['retain', 'a', other], ['isHeld', folder], ['release', 'a', folder]],
  [['retain', 'a', folder.toUpperCase()], ['isHeld', folder], ['release', 'x', folder], ['release', null, folder], ['isHeld', folder.toUpperCase()]],
];

const moved = { '/new/.kangentic/worktrees/a/x': '', '/new/.kangentic/worktrees/b/x': '', '/new/.kangentic/worktrees/note.txt': '' };
const windowsMoved = { 'C:/new/.kangentic/worktrees/a/x': '' };

const gitFiles: Record<string, Record<string, string>> = {
  none: { '/p/a': '' },
  checkout: { '/p/.git/HEAD': 'x' },
  worktree: { '/p/.git': 'gitdir: /r/.git/worktrees/t\n', '/r/.git/worktrees/t/commondir': '../..\n', '/r/.git/HEAD': 'x' },
  relative: { '/p/.git': 'gitdir: ../r/.git/worktrees/t', '/r/.git/worktrees/t/HEAD': 'x' },
  other: { '/p/.git': 'no pointer\n' },
  'odd-pointer': { '/p/.git': 'gitdir: /r/g', '/r/g/commondir': ' \u00a0/abs/common \r\n' },
};
const excluded = (setup: string, exclude: string | null): Record<string, string> => ({ ...gitFiles[setup], ...(exclude === null ? {} : { [setup === 'worktree' ? '/r/.git/info/exclude' : '/p/.git/info/exclude']: exclude }) });
const marker = '# kangentic: board files';
const excludes: [string, string | null][] = [
  ['none', null], ['checkout', null], ['worktree', null], ['checkout', ''], ['checkout', '*.log'], ['checkout', '*.log\n'], ['worktree', 'a/\r\n'],
  ['checkout', '# kangentic: antigravity adapter runtime files (local ignore, safe to remove)\n b/ \n'], ['checkout', 'a/\nb/'], ['checkout', '# kangentic nothing\n'],
  ['checkout', `x\n${marker}\na/\nb/\nz\na/\n`], ['checkout', `${marker}\r\na/\r\n\nb/\n${marker}\n`], ['checkout', `a/\n ${marker} \nb/`], ['checkout', marker],
];
const excludeInputs = excludes.map(([setup, exclude]): [string, string | null] => [setup, exclude]);

/** What git answers, by how its run ended. */
const outcomes: Record<string, unknown> = {
  tracked: { ok: true, stdout: 'kangentic.json\n', stderr: '' },
  untracked: { ok: false, error: { message: 'Command failed', exitCode: 1, killed: false, signal: null, stdout: '', stderr: '' } },
  refused: { ok: false, error: { message: 'Command failed', exitCode: 128, killed: false, signal: null, stdout: '', stderr: '' } },
  timeout: { ok: false, error: { message: 'Command failed', killed: true, signal: 'SIGTERM', stdout: '', stderr: '' } },
  'not-started': { ok: false, error: { message: 'spawn git ENOENT', code: 'ENOENT', killed: false, signal: null, stdout: '', stderr: '' } },
};
const tracking = async (_setup: string, outcome: string, cwd: string) => {
  const asked: unknown[] = [];
  setOffMainExecutor((async (request: { file: string; args: string[]; options: { cwd?: string; timeout?: number; windowsHide?: boolean } }) => {
    asked.push([request.file, request.args, request.options.cwd, request.options.timeout, request.options.windowsHide]);
    return outcomes[outcome];
  }) as unknown as Parameters<typeof setOffMainExecutor>[0]);
  try {
    return { tracking: await readFileTracking(cwd, 'kangentic.json'), asked };
  } finally {
    setOffMainExecutor(null);
  }
};

const withHome = <Values extends unknown[], Result>(call: (...values: Values) => Result) => (...values: Values): Result => {
  const { homedir } = os;
  os.homedir = () => '/home/dev';
  try {
    return call(...values);
  } finally {
    os.homedir = homedir;
  }
};

const transcript = async (input: Parameters<typeof resolveRunTranscriptPath>[0], located: string | null) => {
  const asked: unknown[] = [];
  const answer = await resolveRunTranscriptPath(input, async (...values) => {
    asked.push(values);
    return located;
  });
  return { answer, asked };
};

const usageReasons: EmptyUsageReadReason[] = ['run-failed', 'state-unreadable', 'state-not-record', 'no-cache', 'cache-stale', 'cli-too-old', 'no-windows', 'no-answer'];
const HOUR = 60 * 60 * 1000;

export default {
  'made-folder': { call: (folder: string) => [isKangenticMadeFolder(folder), previewProjectRoot(folder), kangenticMadeFolderOwner(folder)], inputs: each(madeFolders) },
  'gone-made-folders': {
    call: async (folders: string[], missing: string[]) => {
      const asked: string[] = [];
      const exists = async (folder: string) => {
        asked.push(folder);
        return !missing.includes(folder);
      };
      const gone = await goneKangenticMadeFolders(folders, exists);
      return { gone, still: await stillGone(folders, exists), asked };
    },
    inputs: [
      [['/p/.kangentic/worktrees/a', '/p/.kangentic/worktrees/b', '/p/.kangentic/worktrees/c', '/q/.kangentic/worktrees/a', '/mine'], ['/p/.kangentic/worktrees/a', '/p/.kangentic/worktrees/c', '/q/.kangentic/worktrees/a', '/q', '/mine']],
      [[], []],
    ],
  },
  'folder-holds-linux': { platform: linux, call: holds, inputs: each(holdSteps('/p/app', '/p/app/.kangentic/worktrees/t', '/p/./app/')) },
  'folder-holds-win32': { platform: windows, call: holds, inputs: each(holdSteps('C:\\p\\app', 'C:\\p\\app\\t', 'c:/P/app/')) },
  'folder-key-win32': { platform: windows, call: sharedFolderKey, inputs: each(['C:\\Work\\App\\', 'c:/work/./app', '\\\\Server\\Share\\X']) },
  'project-folders': {
    platform: linux,
    files: { '/s/a/x': '', '/s/b/1.jsonl': '', '/s/c/d/1.jsonl': '', '/s/file': '' },
    call: async (root: string, relativePath: string) => {
      const folders = await listProjectFolders(root);
      return { folders, holds: folders && await noFolderHolds(folders, relativePath) };
    },
    inputs: [['/s', '1.jsonl'], ['/s', 'none'], ['/none', 'x'], ['/s/file', 'x'], ['/s/a', 'x']],
  },
  'relocation-pairs-linux': {
    platform: linux,
    files: moved,
    call: collectRelocationPairs,
    inputs: [['/old', '/new', []], ['/old/', '/gone', []], ['/old', '/new', ['/old', '/old/', '/old2', '/old/.kangentic/worktrees/a', '/old/.kangentic/worktrees/gone', '/old/packages/app', '/OLD/x', 'relative', '']]] as [string, string, string[]][],
  },
  'relocation-pairs-win32': {
    platform: windows,
    files: windowsMoved,
    call: collectRelocationPairs,
    inputs: [['C:\\old', 'C:\\new', ['c:/OLD/x', 'C:\\old\\.kangentic\\worktrees\\A', 'C:\\old2']]] as [string, string, string[]][],
  },
  'rename-or-merge': {
    platform: linux,
    files: { '/a/one': 'a1', '/a/two': 'a2', '/b/two': 'b2', '/b/three': 'b3', '/c/four': 'c4' },
    call: renameOrMergeDirectory,
    inputs: [['/a', '/b'], ['/c', '/b'], ['/none', '/b'], ['/none', '/new'], ['/a', '/a']] as [string, string][],
  },
  'atomic-write': {
    platform: linux,
    files: { '/s/config.json': 'before' },
    call: atomicWriteFileWithBackup,
    inputs: [['/s/config.json', 'after'], ['/s/config.json', 'after', { backup: false }], ['/s/missing.json', 'after'], ['/s/missing.json', 'after', { backup: false, logTag: '[X]' }]] as [string, string, { backup?: boolean; logTag?: string }][],
  },
  'git-folders': { platform: linux, files: (setup: string) => gitFiles[setup], call: () => [resolveGitDir('/p'), resolveGitCommonDir('/p')], inputs: each(Object.keys(gitFiles)) },
  'git-excludes-ensure': { platform: linux, files: excluded, call: () => ensureLocalGitExcludes('/p', ['a/', 'b/']), inputs: excludeInputs },
  'git-excludes-seed': { platform: linux, files: excluded, call: () => seedLocalGitExcludesOnce('/p', marker, ['a/', 'b/']), inputs: excludeInputs },
  'git-excludes-remove': { platform: linux, files: excluded, call: () => removeLocalGitExcludeBlock('/p', marker, ['a/', 'b/']), inputs: excludeInputs },
  'settings-base-directory': {
    platform: linux,
    files: { '/w/.gemini/settings.json': '{}', '/q/x': '' },
    call: (cwd: string, root: string, answer: FileTracking | null) => settingsBaseDirectory(cwd, root, '.gemini', answer ?? undefined),
    inputs: ['/w', '/q', '/p'].flatMap((cwd) => (['tracked', 'untracked', 'unknown', null] as const).map((answer) => [cwd, '/p', answer])) as [string, string, FileTracking | null][],
  },
  'file-tracking': {
    platform: linux,
    files: (setup: string) => gitFiles[setup],
    call: tracking,
    inputs: [...Object.keys(outcomes).map((outcome) => ['checkout', outcome, '/p/src/deep']), ['none', 'refused', '/p'], ['none', 'refused', '/p/a/b'], ['other', 'refused', '/p'], ['none', 'untracked', '/p'], ['none', 'timeout', '/p']] as [string, string, string][],
  },
  'unix-fallback-paths': { platform: linux, files: (_program: string, versions: boolean) => (versions ? { '/home/dev/.nvm/versions/node/v20/x': '', '/home/dev/.nvm/versions/node/v24/x': '' } : { '/a': '' }), call: withHome((program: string) => standardUnixFallbackPaths(program)), inputs: [['codex', false], ['codex', true]] as [string, boolean][] },
  'win32-fallback-paths': { platform: windows, call: withHome(standardUnixFallbackPaths), inputs: [['codex']] as [string][] },
  'file-evidence': {
    platform: linux,
    files: { '/s/file': 'x', '/s/folder/x': '' },
    call: async (path: string) => [await fileStateOf(path), await isConfirmedMissing(path), await pathStoreEvidence(path, 'file'), await pathStoreEvidence(path, 'directory')],
    inputs: each(['/s/file', '/s/folder', '/s/none']),
  },
  'names-a-file-here-win32': { platform: windows, call: namesAFileHere, inputs: each(['C:\\a', 'C:/a', 'c:', 'C:a', '/home/dev/a', '\\a', '\\\\server\\share\\a', '//server/share/a', '\\\\server\\share', '\\\\server\\', '\\\\server', '\\\\\\x\\y', 'a\\b', '', '1:\\a', '\\\\?\\C:\\a']) },
  'names-a-file-here-linux': { platform: linux, call: namesAFileHere, inputs: each(['/a', 'a', '']) },
  'run-transcript-path': {
    platform: linux,
    files: { '/s/a.jsonl': '', '/work/rel.jsonl': '' },
    call: transcript,
    inputs: [
      [{ transcriptPath: '/s/a.jsonl', agentSessionId: 'a', cwd: '/p' }, '/found'], [{ transcriptPath: '/s/none.jsonl', agentSessionId: 'a', cwd: '/p' }, '/found'], [{ transcriptPath: '/s/none.jsonl', agentSessionId: 'a', cwd: '/p' }, null],
      [{ transcriptPath: '/s/none.jsonl', agentSessionId: null, cwd: '/p' }, '/found'], [{ transcriptPath: '/s/none.jsonl', agentSessionId: 'a', cwd: '' }, '/found'], [{ transcriptPath: 'rel.jsonl', agentSessionId: null, cwd: null }, '/found'], [{ transcriptPath: '', agentSessionId: 'a', cwd: '/p' }, '/found'], [{ transcriptPath: null, agentSessionId: null, cwd: null }, '/found'],
    ] as unknown as [Parameters<typeof resolveRunTranscriptPath>[0], string | null][],
  },
  'unreadable-usage-keys': { call: unreadableUsageKeysOf, inputs: each([{}, { b: 1, a: 2, 10: 3, B: 4, '\u00e9': 5, '\u{1f600}': 6, '\uffee': 7 }, Object.fromEntries(Array.from({ length: 30 }, (_, index) => [`field${index}`, index])), { ['\u{1f600}'.repeat(80)]: 1 }]) },
  'usage-cache-age': { call: usageCacheAgeOf, inputs: each([-1, 0, HOUR - 1, HOUR, 24 * HOUR - 1, 24 * HOUR, Number.POSITIVE_INFINITY]) },
  'account-errors': {
    call: () => ({ unreadable: new UnreadableUsageError('a,b').message, empty: usageReasons.map((reason) => new EmptyUsageReadError(reason).message), identity: (['run-failed', 'unreadable'] as const).map((reason) => new IdentityReadError(reason).message), plan: new PlanCheckError().message }),
    inputs: [[]] as [][],
  },
  'sessions-can-move': {
    call: (kind: string | null, stays: boolean) => sessionsCanMove(kind === null ? undefined : { kind, conversationsStayOnAccount: stays } as unknown as AgentAccountSupport),
    inputs: [[null, false], ['folder', false], ['folder', true], ['key-file', false]] as [string | null, boolean][],
  },
};
