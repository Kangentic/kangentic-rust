// The messages about a checkout: what the commit panel does with it, and what the Changes view reads of it.
import fs from 'node:fs';
import { commitTarget, createPullRequestForTarget, pullPullRequestForTarget, pushTarget } from '../../../../../../src/main/git-actions/git-actions';
import { resolveGitTarget } from '../../../../../../src/main/git-actions/action-target';
import { draftGitText } from '../../../../../../src/main/git-actions/draft-text';
import { discardFileInTarget, snapshotFileInTarget, stageFilesInTarget } from '../../../../../../src/main/git-actions/stage-files';
import { getBlame } from '../../../../../../src/main/git/blame';
import { getBranchSummary } from '../../../../../../src/main/git/branch-summary';
import { getCommitGraph } from '../../../../../../src/main/git/commit-graph';
import { DiffService } from '../../../../../../src/main/git/diff-service';
import { fetchAllRemotesIfStale } from '../../../../../../src/main/git/fetch-throttle';
import { getFileHistory } from '../../../../../../src/main/git/file-history';
import { GitDirectoryMissingError, gitAt } from '../../../../../../src/main/git/git-client';
import { GitCommandError } from '../../../../../../src/main/git/git-command-error';
import { countLocalOnlyCommits, type LocalBranch } from '../../../../../../src/main/git/local-only-commits';
import { remoteGitRunnerFor } from '../../../../../../src/main/git/remote-git';
import { commitsMissingFromRemotes } from '../../../../../../src/main/git/remote-presence';
import { remoteWorktreeBackendForWorktree } from '../../../../../../src/main/git/remote-worktree';
import { resolveTaskChanges } from '../../../../../../src/main/git/task-changes';
import { readGitWorkState } from '../../../../../../src/main/git/work-state';
import { readWorktreeHead, readWorktreeHeadUnqueued } from '../../../../../../src/main/git/worktree-head';
import { registerGitActionHandlers } from '../../../../../../src/main/ipc/handlers/git-actions';
import { probeKeptBranch, probePendingChanges, readTaskChanges, registerGitDiffHandlers, type ProbeOptions } from '../../../../../../src/main/ipc/handlers/git-diff';
import { broadcast } from '../../../../../../src/main/pop-out/window-broadcast';
import { commitWebLinks, pullRequestSignInsMissing } from '../../../../../../src/main/pr/pr-registry';
import { retrievalClient } from '../../../../../../src/main/retrieval/retrieval-client';
import { isShuttingDown } from '../../../../../../src/main/shutdown-state';
import { RefusalError } from '../../../../../../src/shared/error-reporting/refusal';
import type { GitCommitGraphCommit } from '../../../../../../src/shared/types';
import { closeDatabase, contextOf, Fake, openDatabases, replace, type World } from '../../../task-lifecycle/fixtures/record/world';
import { scenarios, type Call, type Log } from '../../../../automations/fixtures/record/steps';
import { task } from '../../../../db/repositories/fixtures/record/harness';
import { Messages, type Page } from './messages';

/** An answer's `$throws` as the error it stands for. */
function gitError(error: unknown): unknown {
  const text = (error as Error).message;
  const [first, code] = text.split(' ');
  if (first === 'missing') return new GitDirectoryMissingError(code ? { cause: Object.assign(new Error(code), { code }) } : undefined);
  if (text === 'no repository') return new GitCommandError({ stdout: '', stderr: 'fatal: not a git repository (or any of the parent directories): .git', exitCode: 128, args: ['status'] });
  if (first === 'code') return Object.assign(new Error(text), { code });
  return error;
}
const asGit = async (answer: Promise<unknown>) => answer.catch((error: unknown) => { throw gitError(error); });

/** A refusal shows as one, with what it was made from. */
const shown = async (answer: unknown) => {
  try {
    return await answer;
  } catch (error) {
    if (!(error instanceof RefusalError)) throw error;
    const cause = error.cause instanceof Error ? ` (${error.cause.message})` : '';
    throw new Error(`refused: ${error.message}${cause}`);
  }
};

const neighbors = (): Record<string, unknown> => ({
  resolveGitTarget, commitTarget, pushTarget, pullPullRequestForTarget, createPullRequestForTarget, stageFilesInTarget, snapshotFileInTarget, discardFileInTarget, draftGitText,
  fetchAllRemotesIfStale, remoteGitRunnerFor, gitAt, remoteWorktreeBackendForWorktree, readWorktreeHead, readWorktreeHeadUnqueued, getBranchSummary, readGitWorkState, getCommitGraph,
  getFileHistory, getBlame, countLocalOnlyCommits, commitsMissingFromRemotes, resolveTaskChanges, commitWebLinks, pullRequestSignInsMissing, isShuttingDown, broadcast, DiffService,
});

interface Resolved { projectId: string; directory: string }

function app(world: World, log: Log) {
  const fake = new Fake(world, log);
  openDatabases(world);
  const settings = (question: string, ...values: unknown[]) => {
    fake.ask(question, ...values);
    return { knowledgeGraph: fake.quiet('knowledge-graph') ?? undefined, git: { defaultBaseBranch: fake.quiet('config-branch') ?? 'main', autoFetch: fake.quiet('auto-fetch') ?? true } };
  };
  const watched = new Map<string, () => void>();
  const context = contextOf(fake, {}, {
    boardEvents: { emitBoardChanged: (event: object) => { fake.ask('board-changed', event); } },
    configManager: { load: () => settings('global-config'), getEffectiveConfig: (path?: string) => (path === undefined ? settings('global-config') : settings('effective-config', path)) },
    diffWatcher: {
      subscribe: (path: string, changed: () => void) => {
        fake.ask('watch', path);
        watched.set(path, changed);
        return () => { fake.ask('unwatch', path); };
      },
    },
  });
  Object.assign(retrievalClient, { call: async (method: string, params: unknown) => new Map(Object.entries(await fake.later('index', method, params) as object)) });
  Object.assign(fs.promises, { stat: async (path: string) => { const kind = await asGit(fake.later('stat', path)); return { isDirectory: () => kind === 'directory' }; } });
  const act = (name: string) => (_context: unknown, target: Resolved, ...values: unknown[]) => fake.later(name, target.directory, ...values);
  const inTarget = (name: string) => (target: Resolved, ...values: unknown[]) => fake.later(name, target.directory, ...values);
  const read = (name: string) => (...values: unknown[]) => asGit(fake.later(name, ...values));
  const restore = replace({
    resolveGitTarget: (_context: unknown, target: unknown, projectId?: string | null) => fake.ask('resolve', target, projectId ?? null),
    commitTarget: act('commit'), pushTarget: act('push'), pullPullRequestForTarget: act('pull'), createPullRequestForTarget: act('create-pull-request'), draftGitText: act('draft'),
    stageFilesInTarget: inTarget('stage'), snapshotFileInTarget: inTarget('snapshot'), discardFileInTarget: inTarget('discard'),
    fetchAllRemotesIfStale: (path: string, options?: { nonInteractive?: boolean }) => fake.later('fetch', path, options?.nonInteractive ?? false),
    remoteGitRunnerFor: (path: string) => (fake.quiet('is-remote', path) ? {} : null),
    remoteWorktreeBackendForWorktree: (path: string) => (fake.quiet('is-host-worktree', path) ? { pendingChanges: (asked: string, owner: unknown) => fake.later('host-pending', asked, owner ?? null) } : null),
    gitAt: (path: string) => ({
      status: async () => ({ files: Array.from({ length: Number(await asGit(fake.later('status', path)) ?? 0) }) }),
      raw: async (args: string[]) => String(await asGit(fake.later(args[0], path, args.slice(1))) ?? ''),
    }),
    readWorktreeHead: async (path: string) => await fake.later('head', path) ?? { branch: 'work', sha: 'a1' },
    readWorktreeHeadUnqueued: read('head-now'), getBranchSummary: read('summary'), readGitWorkState: read('work-state'), getCommitGraph: read('graph'), getFileHistory: read('history'), getBlame: read('blame'),
    countLocalOnlyCommits: async (path: string, of: ProbeOptions, branch?: LocalBranch) => await asGit(fake.later('count', path, of.prNumber ?? null, of.prState ?? null, of.prUrl ?? null, of.prHeadShas ?? [], branch ? [branch.name, branch.baseBranch] : null)) ?? 0,
    commitsMissingFromRemotes: async (path: string, shas: string[]) => { const missing = await fake.later('missing', path, shas); return missing ? new Set(missing as string[]) : null; },
    resolveTaskChanges: read('task-changes'),
    commitWebLinks: async (path: string) => {
      const providerName = await fake.later('web-links', path);
      return providerName ? { providerName, url: (sha: string) => (sha === 'odd' ? null : `https://example.com/${sha}`) } : null;
    },
    pullRequestSignInsMissing: read('sign-ins'),
    isShuttingDown: () => fake.quiet('shutting-down') ?? false,
    broadcast: (_window: unknown, channel: string, ...values: unknown[]) => { fake.ask('broadcast', channel, ...values); },
    DiffService: class {
      constructor(private readonly folder: string) { fake.ask('open-diffs', folder); }
      getDiffFiles(input: unknown) { return read('files')(this.folder, input); }
      getFileContent(input: unknown) { return read('content')(this.folder, input); }
      getImageContent(input: unknown) { return read('image')(this.folder, input); }
    },
  }, neighbors);
  const messages = new Messages(() => { registerGitActionHandlers(context); registerGitDiffHandlers(context); });
  return {
    end: () => { restore(); Reflect.deleteProperty(retrievalClient, 'call'); },
    now: (name: string, answer: unknown) => { world.answers = { ...world.answers, [name]: answer }; },
    send: (page: Page, channel: string, ...values: unknown[]) => { const answer = messages.send(page, channel, ...values); return answer instanceof Promise ? shown(answer) : answer; },
    close: (project: string) => { closeDatabase(project); },
    leave: (page: number, event: string) => messages.leave(page, event),
    change: (path: string) => watched.get(path)?.(),
    probe: (path: string, options?: ProbeOptions) => probePendingChanges(path, options),
    kept: (path: string, branch: LocalBranch, options?: ProbeOptions) => probeKeptBranch(path, branch, options),
    'read-changes': (projectId: string, taskId: string, links: boolean) => shown(readTaskChanges(context, { projectId, taskId }, { commitWebLinks: links })),
  };
}

const PAGE = { id: 1 };
const POP_OUT = { id: 2 };
const send = (channel: string, ...values: unknown[]): Call => ['send', PAGE, channel, ...values];
const now = (name: string, answer: unknown): Call => ['now', name, answer];
const fails = (message: string) => ({ $throws: message });
const after = (milliseconds: number, value: unknown) => ({ $after: milliseconds, $value: value });
const project = { open: { id: 'p', path: '/p' }, projects: [{ id: 'p', path: '/p' }, { id: 'q', path: '/q' }] };

const TASK = { kind: 'task', taskId: 't' };
const TERMINAL = { kind: 'terminal', slot: 'one' };
const COMMIT = { message: 'Fix it', pushAfter: true };
const REQUEST = { title: 'Fix', body: 'It broke', baseBranch: 'main', draft: false };
const DONE = { outcome: 'done' };
const resolved = { projectId: 'p', directory: '/p/w' };
const ACTIONS: Array<[World, Call[]]> = [
  [{ ...project, answers: { resolve: resolved, commit: DONE, push: { outcome: 'sent-to-agent' }, pull: { outcome: 'held' }, 'create-pull-request': { outcome: 'done', pullRequest: { number: 7, url: 'https://example.com/7' } } } }, [
    send('git:commit', TASK, COMMIT, 'p'), send('git:push', TASK), send('git:pullPullRequest', TASK, null), send('git:createPullRequest', TASK, REQUEST, 'q'),
    send('git:commit', TERMINAL, COMMIT), ['send', POP_OUT, 'git:push', TASK, 'p'], ['send', { id: 2, gone: true }, 'git:push', TASK], now('shutting-down', true), ['send', POP_OUT, 'git:push', TASK],
  ]],
  // A failure is told too, after it, and nothing is told where there is no checkout.
  [{ ...project, answers: { resolve: resolved, commit: after(50, fails('No disk')), push: fails('No network'), pull: fails('Broken'), 'create-pull-request': fails('Refused'), 'board-changed': fails('A listener broke') } }, [
    send('git:commit', TASK, COMMIT), ['tick', 50], send('git:push', TASK), send('git:pullPullRequest', TASK), send('git:createPullRequest', TASK, REQUEST),
    now('resolve', fails('No checkout')), send('git:commit', TASK, COMMIT), send('git:push', TASK), send('git:pullPullRequest', TASK), send('git:createPullRequest', TASK, REQUEST),
    send('git:stageFiles', TASK, { paths: 'all', staged: true }), send('git:fileSnapshot', TASK, 'a.ts'), send('git:discardFile', TASK, { path: 'a.ts', expectedObjectId: null }), send('git:draftText', TASK, { kind: 'commit-message' }),
  ]],
  [{ ...project, answers: { resolve: resolved, snapshot: { path: 'a.ts', objectId: 'b2' }, draft: { text: 'Fix it', drafted: true } } }, [
    send('git:stageFiles', TASK, { paths: ['a.ts'], staged: false }, 'q'), send('git:fileSnapshot', TERMINAL, 'a.ts'), send('git:discardFile', TASK, { path: 'a.ts', expectedObjectId: 'b2' }, 'p'),
    send('git:draftText', TASK, { kind: 'pull-request-description', force: true, baseBranch: 'main' }, 'p'),
    now('stage', fails('No')), now('snapshot', fails('No')), now('discard', fails('No')), now('draft', fails('No')),
    send('git:stageFiles', TASK, { paths: 'all', staged: true }), send('git:fileSnapshot', TASK, 'a.ts'), send('git:discardFile', TASK, { path: 'a.ts', expectedObjectId: null }), send('git:draftText', TASK, { kind: 'commit-message' }),
  ]],
];

const FILES = { files: [], totalInsertions: 0, totalDeletions: 0 };
const inProject = { projectPath: '/p', baseBranch: 'main' };
const inWorktree = { ...inProject, worktreePath: '/p/w' };
const oneFile = { ...inWorktree, filePath: 'a.ts', status: 'M' };
const READS: Array<[World, Call[]]> = [
  // One service for a folder, until the last page lets go of it.
  [{ ...project, answers: { files: FILES, content: { original: 'a', modified: 'b', language: 'typescript' }, image: { original: null, modified: null } } }, [
    send('git:diffFiles', inProject), send('git:diffFiles', inWorktree), send('git:fileContent', oneFile), send('git:fileImage', oneFile), send('git:diffSubscribe', '/p/w'), ['send', POP_OUT, 'git:diffSubscribe', '/p/w'],
    send('git:diffSubscribe', '/p/w'), ['change', '/p/w'], send('git:diffUnsubscribe', '/p/w'), send('git:diffFiles', inWorktree), send('git:diffUnsubscribe', '/p/w'), ['leave', 2, 'did-navigate'], ['change', '/p/w'], send('git:diffFiles', inWorktree),
    ['send', POP_OUT, 'git:diffSubscribe', '/p'], ['send', POP_OUT, 'git:diffSubscribe', '/p/w'], ['leave', 2, 'destroyed'], send('git:diffUnsubscribe', '/nowhere'), send('git:diffFiles', inProject),
  ]],
  // Which folder is what is wrong.
  ...['missing ENOENT', 'missing ENOTDIR', 'missing EACCES', 'missing', 'no repository', 'Something else'].map((error): [World, Call[]] => [
    { ...project, answers: { files: fails(error), content: fails(error), image: fails(error), stat: 'directory' } }, [
      send('git:diffFiles', inProject), send('git:diffFiles', inWorktree), send('git:diffFiles', { ...inProject, worktreePath: '' }), send('git:fileContent', oneFile), send('git:fileImage', oneFile),
      ...['file', fails('code ENOENT'), fails('code ENOTDIR'), fails('code EACCES')].flatMap((there) => [now('stat', there), send('git:diffFiles', inProject), send('git:fileContent', oneFile)]),
      now('is-remote', true), send('git:diffFiles', inProject), send('git:diffFiles', inWorktree),
    ],
  ]),
  [{ ...project, answers: { summary: { currentBranch: 'work', ahead: 1, behind: 0, addsNothing: false, lastCommit: null }, 'work-state': null, 'head-now': { branch: null, sha: 'a1' }, history: { commits: [] }, blame: { lines: [] }, 'sign-ins': { 'https://example.com/1': 'example.com' } } }, [
    send('git:branchSummary', inWorktree), send('git:branchSummary', { ...inWorktree, refreshRemote: true }), send('git:branchSummary', { ...inProject, refreshRemote: true }), send('git:branchSummary', { ...inProject, refreshRemote: false }),
    send('git:worktreeHead', { path: '/p/w' }), send('git:workState', inWorktree), send('git:fileHistory', { projectPath: '/p', filePath: 'a.ts' }), send('git:blame', { projectPath: '/p', filePath: 'a.ts' }),
    send('git:prSignInsMissing', ['https://example.com/1', '', 4, null, 'x']), send('git:prSignInsMissing', 'https://example.com/1'), send('git:prSignInsMissing', null), send('git:prSignInsMissing', Array.from({ length: 502 }, (_, index) => `u${index}`)),
    now('summary', fails('No git')), send('git:branchSummary', inWorktree),
  ]],
  [{ ...project }, [
    send('git:prefetchRemotes', '/p/w'), send('git:prefetchRemotes', ''), send('git:prefetchRemotes', 4), send('git:prefetchRemotes', null), now('auto-fetch', false), send('git:prefetchRemotes', '/p/w'),
  ]],
  [{ open: { id: null, path: null } }, [send('git:prefetchRemotes', '/p/w')]],
];

const commit = (hash: string): GitCommitGraphCommit => ({ hash, shortHash: hash, parents: [], authorName: 'Dev', authorTimestamp: 't', subject: 'Fix' });
const graph = (...hashes: string[]) => ({ commits: hashes.map(commit), tipHash: null, baseHash: null, mergeBaseHash: null, currentBranch: null, truncated: false });
const changed = (changes: object = {}) => ({ range: { base: 'a', head: 'b' }, commits: [commit('one')], truncated: false, files: [], totals: { insertions: 1, deletions: 0, filesChanged: 1 }, emptyReason: null, ...changes });
const nothing = changed({ range: null, commits: [], totals: null, emptyReason: 'no-commits' });
const known = (...shas: string[]) => ({ t: { summary: null, commits: shas.map((sha) => ({ sha, subject: 'Fix', committedAt: 't' })), commitCount: shas.length, changedFiles: [], changedFileCount: 0 } });
const row = (values: object = {}) => ({ p: [task('t', { display_id: 1, ...values })] });
const taskChanges = send('git:taskChanges', { projectId: 'p', taskId: 't' });
const CHANGES: Array<[World, Call[]]> = [
  [{ ...project, answers: { graph: graph('one', 'two', 'odd'), 'web-links': 'GitHub', missing: ['two'] } }, [
    send('git:commitGraph', inWorktree), send('git:commitGraph', inProject), now('missing', []), send('git:commitGraph', inProject), now('missing', null), send('git:commitGraph', inProject),
    now('web-links', null), send('git:commitGraph', inProject), now('graph', graph()), send('git:commitGraph', inProject),
  ]],
  [{ ...project, sql: row({ branch_name: 'work', base_branch: 'develop', resolved_base_branch: 'release', head_sha: 'b2' }), answers: { index: known('one', 'two'), 'task-changes': changed(), 'web-links': 'GitHub', missing: [] } }, [
    taskChanges, ['read-changes', 'p', 't', false], ['read-changes', 'p', 't', true], send('git:taskChanges', { projectId: 'p', taskId: 'nobody' }), send('git:taskChanges', { projectId: 'gone', taskId: 't' }), send('git:taskChanges', { projectId: 'broken', taskId: 't' }),
    now('index', {}), taskChanges, now('knowledge-graph', { indexingEnabled: false }), taskChanges, now('knowledge-graph', { enabled: false }), taskChanges, now('task-changes', nothing), taskChanges,
    now('task-changes', fails('missing ENOENT')), now('stat', fails('code ENOENT')), taskChanges, now('stat', 'directory'), taskChanges, now('task-changes', fails('no repository')), taskChanges, now('task-changes', fails('Odd')), taskChanges,
  ]],
  // The base branch, from the first that is not empty.
  ...[{ base_branch: 'develop', resolved_base_branch: '' }, { base_branch: '' }, {}].map((values): [World, Call[]] => [
    { ...project, sql: row(values), answers: { index: {}, 'task-changes': changed({ commits: [] }) } }, [taskChanges, now('config-branch', 'trunk'), taskChanges, now('config-branch', ''), taskChanges],
  ]),
  // The index is too slow, or fails, even after nobody waits any more.
  [{ ...project, sql: row(), answers: { index: after(7999, known('one')), 'task-changes': nothing } }, [taskChanges, ['tick', 7999], now('index', after(8001, known('one'))), taskChanges, ['tick', 8000], ['tick', 1]]],
  [{ ...project, sql: row(), answers: { index: after(9000, fails('The index is gone')), 'task-changes': changed() } }, [taskChanges, ['tick', 8000], ['tick', 1000], now('index', fails('The index is gone')), taskChanges, now('task-changes', nothing), taskChanges]],
  // Where the branch began is known. The project is removed while the index is read.
  [{ ...project, sql: row({ fork_point_sha: 'f0' }), answers: { index: {}, 'task-changes': changed() } }, [taskChanges, now('index', after(50, known('one'))), taskChanges, ['close', 'p'], ['tick', 50]]],
];

const SHA = 'a'.repeat(40);
const OTHER = 'b'.repeat(40);
const pending = (values: object = {}) => send('git:checkPendingChanges', { checkPath: '/p/w', ...values });
const BRANCH = { name: 'work', baseBranch: 'main' };
const PROBES: Array<[World, Call[]]> = [
  [{ ...project, answers: { remote: 'origin\n' } }, [
    pending(), now('status', 3), pending(), now('status', 0), now('count', 2), pending({ prNumber: 7, prState: 'merged', prUrl: 'https://example.com/7', prHeadShas: [SHA, OTHER, 'c'.repeat(40)] }),
    pending({ prNumber: null, prState: null, prUrl: null, prHeadShas: [4, 'not a sha', '-x', SHA.toUpperCase(), SHA.slice(1), OTHER] }), pending({ prHeadShas: SHA }), pending({ prHeadShas: null }), pending({ autoCleanup: false }), pending({ autoCleanup: true }),
    now('remote', ' \r\n'), pending(), now('remote', 'origin'), now('count', fails('No count')), pending(), now('head', { branch: 'work', sha: null }), pending(), now('head', { branch: null, sha: 'a1' }), now('count', 0), pending(),
    now('remote', fails('No')), pending(), now('status', fails('missing ENOENT')), pending(),
  ]],
  [{ ...project, answers: { remote: 'origin' } }, [
    ['probe', '/p/w'], ['probe', '/p/w', { nonInteractive: true, prNumber: 4, prHeadShas: [SHA] }], ['probe', '/p/w', { autoCleanup: false }], now('is-remote', true), ['probe', '/p/w'],
    now('is-host-worktree', true), now('host-pending', { uncommittedFileCount: 2, currentBranch: 'work' }), ['probe', '/p/w', { owner: { id: 't', branch: null } }], now('host-pending', { uncommittedFileCount: 0, currentBranch: null }), ['probe', '/p/w'],
    now('host-pending', fails('The host is away')), ['probe', '/p/w'],
  ]],
  // A task has a worktree that is not on a host.
  [{ ...project, sql: row({ branch_name: 'work' }), answers: { remote: 'origin' } }, [pending({ taskId: 't' }), pending({ taskId: 'nobody' })]],
  // Whose worktree on a host it is.
  [{ ...project, sql: row({ branch_name: 'work' }), answers: { 'is-host-worktree': true, 'host-pending': { uncommittedFileCount: 0, currentBranch: null } } }, [pending({ taskId: 't' }), pending({ taskId: 'nobody' }), pending({ taskId: '' }), pending({ taskId: null }), pending()]],
  [{ open: { id: null, path: null }, answers: { 'is-host-worktree': true, 'host-pending': { uncommittedFileCount: 0, currentBranch: null } } }, [pending({ taskId: 't' })]],
  [{ open: { id: 'nowhere', path: '/n' }, answers: { 'is-host-worktree': true } }, [pending({ taskId: 't' })]],
  [{ ...project, answers: { 'for-each-ref': 'refs/heads/work/deeper\nrefs/heads/work\n', remote: 'origin', count: 2 } }, [
    ['kept', '/p', BRANCH], ['kept', '/p', BRANCH, { nonInteractive: true, prNumber: 7, prState: 'open', prUrl: 'u', prHeadShas: [SHA], autoCleanup: false }], now('count', 0), ['kept', '/p', BRANCH], now('count', fails('No')), ['kept', '/p', BRANCH],
    now('remote', ' \n'), ['kept', '/p', BRANCH], now('for-each-ref', 'refs/heads/work\r\n'), ['kept', '/p', BRANCH], now('for-each-ref', 'refs/heads/work/deeper\n'), ['kept', '/p', BRANCH], now('for-each-ref', fails('missing')), ['kept', '/p', BRANCH],
    now('is-remote', true), ['kept', '/p', BRANCH],
  ]],
];

export default {
  'git-actions': scenarios(app, ACTIONS),
  'git-reads': scenarios(app, READS),
  'git-task-changes': scenarios(app, CHANGES),
  'git-pending-changes': scenarios(app, PROBES),
};
