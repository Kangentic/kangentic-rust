/**
 * What the two stages are walked through, by the cases of these in `tests/ui/`: `changes-commit-selection-bar`,
 * `changes-history-section`, `changes-panel-branch-header`, `changes-panel-file-list`, `changes-panel-scope`,
 * `commit-graph-hash-link`, `commit-graph-panel` and `dictation-live-chip`. A case that needs the panel around these
 * parts is `ui-changes`'s.
 */
import type { Step, Walk } from '../../../../../../../../scripts/port-walk';
import type { GitCommitGraphCommit, GitCommitGraphResult, GitDiffFileEntry, GitDiffStatus, GitWorkState, PRCheck, Task } from '../../../../../../../../src/shared/types';
import { DEFAULT_TASK } from '../../fixtures/record/task';

/** The tip of an element, and what follows it. */
const tip = (on: string): Step[] => [{ moveOn: on }, { wait: 500 }];

const file = (path: string, status: GitDiffStatus = 'M', insertions = 1, deletions = 0, change: Partial<GitDiffFileEntry> = {}): GitDiffFileEntry => ({ path, status, insertions, deletions, binary: false, ...change });
const three = [file('src/added.ts', 'A', 1, 0), file('src/deleted.ts', 'D', 0, 5), file('src/modified.ts', 'M', 10, 0)];
const byExtension = ['widget.test.js', 'Banana.TS', 'apple.ts', 'Makefile', '.gitignore', 'zzz.test'].map((path) => file(path));
/** Folders so deep that their rows are wider than the list, which then scrolls sideways too. */
const deeper = Array.from({ length: 40 }, (_, index) => file(`${Array.from({ length: index + 1 }, (_step, level) => `f${level}`).join('/')}/file.ts`)).flatMap((entry, index) => [entry, file(entry.path.replace('file.ts', `other${index}.ts`))]);
const deep = [
  file('README.md', 'D', 0, 40), file('src/lib/deep/z.rs', 'A', 10), file('src/lib/deep/A.rs', 'U', 10), file('src/file10.ts', 'R', 0, 0, { oldPath: 'src/old.ts' }), file('src/file2.ts', 'C', 2, 2),
  file('src/a-name-that-is-far-too-long-for-the-list-beside-a-diff.component.test.ts', 'M', 1200, 30), file('assets/logo.png', 'M', 0, 0, { binary: true }), file('docs/only/one.md', 'U', 5),
];
const many = Array.from({ length: 120 }, (_, index) => file(`src/folder${index % 6}/file${index}.ts`, index % 5 === 0 ? 'A' : 'M', index, index % 3));
const summary = { currentBranch: 'feature/a', ahead: 2, behind: 1, addsNothing: false, lastCommit: null };
const staging = { busy: false, disabledReason: null };
/** The button in a file's row, which hears the mouse. */
const row = (path: string) => `css:[data-testid="changes-file-row"][data-path="${path}"] button:first-child`;
/** All that the panel hands to the list of a folder on disk. */
const whole = { files: three, totalInsertions: 11, totalDeletions: 5, worktreePath: '/mock/worktree', projectPath: '/mock/project', hasHistory: true, opensWindow: true, picks: true };
const staged = { ...whole, stagedFiles: [file('src/added.ts', 'A', 1, 0), file('src/staged.ts', 'M', 2, 2)], staging };
const past = [
  { hash: 'c1c1c1c1c1', shortHash: 'c1c1c1c', subject: 'fix: the first one', authorName: 'Ada', authorTimestamp: '2026-11-02T08:00:00.000Z', insertions: 3, deletions: 1 },
  { hash: 'c2c2c2c2c2', shortHash: 'c2c2c2c', subject: 'A subject that is much too long for a list this narrow, so its end is cut away', authorName: 'Grace', authorTimestamp: '2026-10-20T08:00:00.000Z', insertions: 0, deletions: 0 },
];

const files: Walk[] = [
  { name: 'files: a file is picked in the tree, and its folder shuts', draw: 'files', props: whole, steps: [{ click: row('src/modified.ts') }, { click: row('src/added.ts') }, { click: 'changes-directory-row' }, { click: 'changes-directory-row' }] },
  { name: 'files: tree and flat', draw: 'files', props: { ...whole, files: deep }, steps: [...tip('changes-tree-flat'), { click: 'changes-tree-flat' }, { set: { config: { diffFlatList: true } } }, ...tip('changes-tree-flat'), ...tip('changes-collapse-all'), { click: 'changes-tree-flat' }, { set: { config: { diffFlatList: false } } }] },
  { name: 'files: the tips of a flat list', draw: 'files', props: whole, state: { config: { diffFlatList: true } }, steps: tip('changes-tree-flat') },
  { name: 'files: the tip that opens every folder', draw: 'files', props: { ...whole, files: deep }, steps: [{ click: 'changes-collapse-all' }, ...tip('changes-collapse-all')] },
  { name: 'files: the tip of a file that was looked at', draw: 'files', props: { ...whole, viewedFiles: ['src/added.ts'] }, steps: tip('changes-viewed-toggle') },
  { name: 'files: the tip of a base that is not the default', draw: 'files', props: { ...whole, branchSummary: summary, baseLabel: 'v1.0', baseLabelCustom: true, baseLabelKind: 'tag' }, steps: tip('changes-base-label') },
  { name: 'files: every folder shuts and opens', draw: 'files', props: { ...whole, files: deep }, steps: [...tip('changes-collapse-all'), { click: 'changes-collapse-all' }, { click: 'changes-directory-row' }, { click: 'changes-collapse-all' }] },
  {
    name: 'files: sorting by extension takes the last part of a name, in any case', draw: 'files', props: { files: byExtension }, state: { config: { diffFlatList: true } },
    steps: [{ click: 'changes-sort' }, { click: 'changes-sort-option-ext' }, { set: { config: { diffFileSort: 'ext' } } }, { click: 'changes-sort' }],
  },
  ...(['name', 'status', 'size', 'ext'] as const).flatMap((diffFileSort): Walk[] => [
    { name: `files: a tree sorted by ${diffFileSort}`, draw: 'files', props: { files: deep }, state: { config: { diffFileSort } }, steps: tip('changes-sort') },
    { name: `files: a list sorted by ${diffFileSort}`, draw: 'files', props: { files: deep }, state: { config: { diffFileSort, diffFlatList: true } }, steps: [{ click: 'changes-sort' }] },
  ]),
  {
    name: 'files: Escape over the sort menu closes only the menu', draw: 'files', props: whole,
    steps: [...tip('changes-sort'), { click: 'changes-sort' }, { key: 'Escape' }, { key: 'Escape' }, { click: 'changes-sort' }, { press: 'changes-list-header' }, { click: 'changes-sort' }, { click: 'changes-sort' }, { click: 'changes-sort' }, { hover: 'changes-sort-option-size' }, { click: 'changes-sort-option-name' }],
  },
  {
    name: 'files: the list is sorted by status and by size from the menu', draw: 'files', props: { files: deep }, state: { config: { diffFlatList: true } },
    steps: [{ click: 'changes-sort' }, { click: 'changes-sort-option-status' }, { set: { config: { diffFileSort: 'status' } } }, { click: 'changes-sort' }, { click: 'changes-sort-option-size' }, { set: { config: { diffFileSort: 'size' } } }],
  },
  { name: 'files: the sort menu opens above where there is no room below', draw: 'files', props: { files: [], height: 40 }, width: 200, steps: [{ click: 'changes-sort' }] },
  { name: 'files: the filter', draw: 'files', props: { ...whole, files: deep }, steps: [{ focus: 'css:input' }, { type: 'LIB' }, { type: 'nothing-like-it' }, { key: 'Escape' }, { type: '' }] },
  {
    name: 'files: all folders are open again after the filter, whatever was shut', draw: 'files', props: { ...whole, files: deep },
    steps: [{ click: 'changes-collapse-all' }, { focus: 'css:input' }, { type: 'r' }, { type: 'nothing-like-it' }, { type: '' }, { click: 'changes-collapse-all' }],
  },
  { name: 'files: another read opens a folder that was shut', draw: 'files', props: whole, steps: [{ click: 'changes-directory-row' }, { set: { props: { files: [...three, file('src/new.ts', 'U', 4)] } } }, { set: { props: { files: [] } } }, { set: { props: { files: three } } }] },
  { name: 'files: nothing is read yet, and then nothing changed', draw: 'files', props: { loaded: false }, steps: [{ set: { props: { loaded: true } } }] },
  { name: 'files: marks of what was looked at', draw: 'files', props: whole, steps: [...tip('changes-viewed-count'), ...tip('changes-viewed-toggle'), { click: 'changes-viewed-toggle' }, { click: 'changes-viewed-toggle@1' }, { click: 'changes-viewed-toggle@2' }, ...tip('changes-viewed-count'), { click: 'changes-viewed-toggle' }] },
  {
    name: 'files: staged changes above changes, and the branch as one list', draw: 'files', props: { ...staged, scope: 'working', hasScope: true },
    steps: [{ click: row('src/staged.ts') }, { click: row('src/added.ts') }, { click: `${row('src/added.ts')}@1` }, ...tip('changes-unstage-all'), { click: 'changes-unstage-all' }, ...tip('changes-stage-all'), { click: 'changes-stage-all' }, { click: 'changes-scope-branch' }, { set: { props: { stagedFiles: null, files: [...three, file('src/staged.ts')] } } }, { click: 'changes-scope-working' }],
  },
  { name: 'files: stages in a flat list', draw: 'files', props: { ...staged, selectedFile: 'src/added.ts', selectedGroup: 'staged' }, state: { config: { diffFlatList: true, diffFileSort: 'status' } }, steps: [{ focus: 'css:input' }, { type: 'staged' }, { type: 'modified' }] },
  { name: 'files: nothing can be staged now', draw: 'files', props: { ...staged, staging: { busy: false, disabledReason: 'An agent is working' } }, steps: [...tip('changes-stage-all'), { rightClick: row('src/modified.ts') }] },
  { name: 'files: stages while git is at work', draw: 'files', props: { ...staged, staging: { busy: true, disabledReason: null } }, steps: [{ click: 'changes-stage-all' }, { rightClick: row('src/modified.ts') }] },
  {
    name: 'files: a file is staged and discarded from its menu', draw: 'files', props: staged,
    steps: [{ rightClick: row('src/modified.ts') }, { click: 'context-stage' }, { rightClick: row('src/staged.ts') }, { click: 'context-unstage' }, { rightClick: row('src/modified.ts') }, { click: 'context-discard' }, { rightClick: `${row('src/added.ts')}@1` }, { click: 'context-discard' }],
  },
  {
    name: 'files: Ctrl picks one more, and Shift picks up to it', draw: 'files', props: { ...staged, selectedFile: 'src/added.ts', selectedGroup: 'changes' },
    steps: [
      { click: row('src/modified.ts'), holds: 'Mod' }, { click: row('src/modified.ts'), holds: 'Mod' }, { click: `${row('src/added.ts')}@1`, holds: 'Mod' }, { click: `${row('src/added.ts')}@1`, holds: 'Mod' },
      { click: row('src/modified.ts'), holds: 'Shift' }, { rightClick: row('src/deleted.ts') }, { key: 'Escape' }, { click: row('src/staged.ts'), holds: 'Shift' }, { click: row('src/deleted.ts') }, { click: row('src/modified.ts'), holds: 'Shift' },
    ],
  },
  {
    name: 'files: Shift picks one file when the last one pressed is out of the list', draw: 'files', props: staged,
    steps: [{ click: row('src/modified.ts') }, { focus: 'css:input' }, { type: 'deleted' }, { click: row('src/deleted.ts'), holds: 'Shift' }],
  },
  {
    name: 'files: a file picked among the changes is taken out alone where it is staged', draw: 'files', props: { ...staged, pickedFiles: { group: 'changes', paths: ['src/added.ts', 'src/modified.ts'] } },
    steps: [{ rightClick: row('src/added.ts') }, { click: 'context-unstage' }, { rightClick: `${row('src/added.ts')}@1` }, { click: 'context-stage' }],
  },
  { name: 'files: a file git does not know is discarded', draw: 'files', props: { ...staged, files: [file('src/new.ts', 'U', 4)] }, steps: [{ rightClick: row('src/new.ts') }, { click: 'context-discard' }] },
  {
    name: 'files: the menu acts on every picked file', draw: 'files', props: { ...staged, pickedFiles: { group: 'changes', paths: ['src/deleted.ts', 'src/modified.ts'] }, selectedFile: 'src/deleted.ts' },
    steps: [{ rightClick: row('src/modified.ts') }, { click: 'context-stage' }, { rightClick: row('src/staged.ts') }, { key: 'Escape' }, { click: row('src/modified.ts') }],
  },
  {
    name: 'files: a menu opens, shows and copies a file', draw: 'files', props: whole,
    steps: [{ rightClick: row('src/modified.ts') }, { click: 'context-open-file' }, { rightClick: row('src/modified.ts') }, { click: 'context-reveal-file' }, { rightClick: row('src/modified.ts') }, { click: 'context-copy-path' }, { rightClick: row('src/modified.ts') }, { click: 'context-open-new-window' }, { rightClick: row('src/deleted.ts') }, { click: 'context-open-file' }],
  },
  { name: 'files: paths start in the project where there is no worktree', draw: 'files', props: { ...whole, worktreePath: undefined, hasHistory: false, opensWindow: false }, steps: [{ rightClick: row('src/modified.ts') }, { click: 'context-open-file' }] },
  { name: 'files: an empty path of the worktree is no start of a path', draw: 'files', props: { ...whole, worktreePath: '' }, steps: [{ rightClick: row('src/modified.ts') }, { click: 'context-open-file' }, { rightClick: row('src/modified.ts') }, { click: 'context-reveal-file' }] },
  { name: 'files: Escape with a menu open closes only the menu', draw: 'files', props: whole, steps: [{ rightClick: row('src/modified.ts') }, { key: 'Escape' }, { key: 'Escape' }, { rightClick: row('src/modified.ts') }, { press: 'changes-list-header' }] },
  { name: 'files: a menu stays inside the window', draw: 'files', props: { ...staged, height: 3000 }, width: 3000, steps: [{ rightClick: row('src/modified.ts') }] },
  { name: 'files: a double click opens a window', draw: 'files', props: whole, steps: [{ doubleClick: row('src/modified.ts') }] },
  {
    name: 'files: the history of a file', draw: 'files', props: whole, answers: { 'git.fileHistory': { ok: { commits: past, truncated: false }, after: 100 } },
    steps: [{ rightClick: row('src/modified.ts') }, { click: 'context-file-history' }, { wait: 100 }, ...tip('changes-file-history-row'), { click: 'changes-file-history-row@1' }],
  },
  {
    name: 'files: Escape closes only the history', draw: 'files', props: whole, answers: { 'git.fileHistory': { ok: { commits: past, truncated: true } } },
    steps: [{ rightClick: row('src/modified.ts') }, { click: 'context-file-history' }, { key: 'Escape' }, { rightClick: row('src/modified.ts') }, { click: 'context-file-history' }, { press: 'changes-list-header' }],
  },
  {
    name: 'files: a history that comes after it was closed', draw: 'files', props: whole, answers: { 'git.fileHistory': { ok: { commits: past, truncated: false }, after: 300 } },
    steps: [
      { rightClick: row('src/modified.ts') }, { click: 'context-file-history' }, { key: 'Escape' }, { answers: { 'git.fileHistory': { ok: { commits: past.slice(1), truncated: false }, after: 500 } } },
      { rightClick: row('src/added.ts') }, { click: 'context-file-history' }, { wait: 200 }, { wait: 300 },
    ],
  },
  { name: 'files: a file with no history', draw: 'files', props: whole, answers: { 'git.fileHistory': { ok: { commits: [], truncated: false } } }, steps: [{ rightClick: row('src/modified.ts') }, { click: 'context-file-history' }] },
  { name: 'files: a history that cannot be read', draw: 'files', props: whole, answers: { 'git.fileHistory': { error: 'git is not there' } }, steps: [{ rightClick: row('src/modified.ts') }, { click: 'context-file-history' }] },
  { name: 'files: the tips of a row', draw: 'files', props: { ...whole, files: deep }, width: 220, steps: [...tip(row('src/file10.ts')), ...tip(row('src/a-name-that-is-far-too-long-for-the-list-beside-a-diff.component.test.ts')), ...tip(`${row('src/file10.ts')} span`)] },
  {
    name: 'files: the head names the branch and how far it is from its base', draw: 'files', props: { ...whole, branchSummary: summary, baseLabel: 'main' },
    steps: [...tip('changes-branch-name'), ...tip('changes-base-label'), ...tip('changes-ahead-count'), ...tip('changes-behind-count'), { set: { props: { branchSummary: { ...summary, currentBranch: null, ahead: 0, behind: 0 }, baseLabel: 'v1.0', baseLabelCustom: true, baseLabelKind: 'tag', showsProjectFolder: true } } }, ...tip('changes-base-label'), ...tip('changes-project-folder'), { set: { props: { showBranchHeader: false } } }],
  },
  { name: 'files: a branch that adds nothing', draw: 'files', props: { branchSummary: { ...summary, addsNothing: true }, baseLabel: 'abc1234', baseLabelKind: 'commit' }, steps: tip('changes-ahead-behind') },
  { name: 'files: the commit that shows stands in the place of the scope', draw: 'files', props: { ...whole, scope: 'branch', hasScope: true }, steps: [{ set: { props: { selection: { shortHash: 'a1b2c3d', subject: 'wire the selection bar', backLabel: 'Back to Branch' } } } }, ...tip('commit-selection-close'), { click: 'commit-selection-close' }] },
  ...[160, 199, 220, 300].map((width): Walk => ({ name: `files: ${width} pixels wide`, draw: 'files', props: { ...staged, files: deep, viewedFiles: ['README.md'], scope: 'working', hasScope: true, branchSummary: summary, baseLabel: 'main' }, width })),
  ...[200, 207, 214, 221].map((height): Walk => ({ name: `files: a list ${height} pixels high that scrolls sideways too`, draw: 'files', props: { files: deeper, height }, width: 160, moves: true, steps: [{ scroll: ['css:.overflow-y-auto', 700] }] })),
  {
    name: 'files: a long list draws what shows', draw: 'files', props: { ...whole, files: many }, moves: true,
    steps: [{ scroll: ['css:.overflow-y-auto', 900] }, { scroll: ['css:.overflow-y-auto', 100000] }, { click: 'changes-file-row@3' }, { set: { props: { height: 700 } } }, { click: 'changes-collapse-all' }, { click: 'changes-collapse-all' }, { scroll: ['css:.overflow-y-auto', 0] }],
  },
];

const commit = (hash: string, parents: string[], subject: string, change: Partial<GitCommitGraphCommit> = {}): GitCommitGraphCommit => ({ hash, shortHash: hash.slice(0, 7), parents, authorName: 'Ada', authorTimestamp: '2026-11-01T09:00:00.000Z', subject, ...change });
const TIP = 'aaaaaaaaaa';
const MIDDLE = 'bbbbbbbbbb';
const BASE = 'cccccccccc';
const line = [commit(TIP, [MIDDLE], 'the tip'), commit(MIDDLE, [BASE], 'the middle'), commit(BASE, [], 'the base')];
const linked = line.map((each) => ({ ...each, webUrl: each.hash === TIP ? null : `https://github.com/example/app/commit/${each.hash}` }));
const read = (commits: GitCommitGraphCommit[], change: Partial<GitCommitGraphResult> = {}): GitCommitGraphResult => ({ commits, tipHash: commits[0]?.hash ?? null, baseHash: BASE, mergeBaseHash: BASE, currentBranch: 'feature', truncated: false, ...change } as GitCommitGraphResult);
const forked = [commit('m', ['a', 'b'], 'Merge the two'), commit('a', ['c'], 'one side'), commit('b', ['c', 'd'], 'the other side'), commit('d', ['c'], 'a third'), commit('c', ['gone', 'gone-too'], 'where they part')];
const wide = [commit('w', ['1', '2', '3', '4', '5', '6'], 'Merge six'), ...['1', '2', '3', '4', '5', '6'].map((hash) => commit(hash, ['end'], `lane ${hash}`)), commit('end', [], 'the end')];
const inPanel = { projectPath: '/mock/project', worktreePath: '/mock/worktree', baseBranch: 'main', compact: true, task: DEFAULT_TASK };
const answer = (result: GitCommitGraphResult, after?: number) => ({ 'git.commitGraph': { ok: result, after } });

const graph: Walk[] = [
  { name: 'graph: is read, and a commit is picked', draw: 'graph', props: inPanel, answers: answer(read(line), 100), steps: [{ wait: 100 }, { click: 'commit-graph-row-select@1' }, { click: 'commit-graph-row-select' }, ...tip('commit-graph-row-select@1')] },
  { name: 'graph: the hash of a pushed commit opens it and picks nothing', draw: 'graph', props: inPanel, answers: answer(read(linked, { webProviderName: 'GitHub' })), steps: [...tip('commit-hash-link'), { click: 'commit-hash-link' }, { click: 'commit-graph-row-select@1' }, { click: 'commit-graph-row-select@2' }] },
  { name: 'graph: a host with no name', draw: 'graph', props: { ...inPanel, compact: false }, answers: answer(read(linked)) },
  { name: 'graph: the tip, the base and the pull request', draw: 'graph', props: { ...inPanel, task: { ...DEFAULT_TASK, pr_number: 42, head_sha: MIDDLE } }, answers: answer(read(line)), steps: [...tip('commit-ref-badge'), ...tip('commit-ref-dot-base'), ...tip('commit-ref-dot-pr')] },
  { name: 'graph: the same marks with more room', draw: 'graph', props: { ...inPanel, compact: false, task: { ...DEFAULT_TASK, pr_number: 42, head_sha: TIP } }, width: 700, answers: answer(read(line, { baseHash: TIP })), steps: tip('commit-graph-row-select') },
  { name: 'graph: no history at all', draw: 'graph', props: inPanel, answers: answer(read([], { currentBranch: null })) },
  { name: 'graph: a branch with no commits', draw: 'graph', props: inPanel, answers: answer(read([], { tipHash: 'abc' })) },
  { name: 'graph: more commits than it shows', draw: 'graph', props: { ...inPanel, height: 120 }, answers: answer(read(line, { truncated: true })), steps: [{ scroll: ['css:.overflow-auto', 60] }] },
  {
    name: 'graph: a change reads again and keeps the pick', draw: 'graph', props: inPanel, answers: answer(read([line[2]])),
    steps: [{ click: 'commit-graph-row-select' }, { answers: answer(read([line[1], line[2]])) }, { set: { diffChanged: true } }, { answers: { 'git.commitGraph': { error: 'git is busy' } } }, { set: { diffChanged: true } }],
  },
  { name: 'graph: another base is read', draw: 'graph', props: inPanel, answers: answer(read(line)), steps: [{ answers: answer(read(forked)) }, { set: { props: { baseBranch: 'develop' } } }, { set: { diffChanged: true } }, { set: { props: { worktreePath: '/mock/other' } } }, { set: { props: { projectPath: '/mock/moved' } } }, { set: { diffChanged: true } }] },
  { name: 'graph: the read that ends last shows', draw: 'graph', props: inPanel, answers: answer(read(line), 400), steps: [{ answers: answer(read(forked), 50) }, { set: { props: { baseBranch: 'develop' } } }, { wait: 60 }, { wait: 400 }] },
  { name: 'graph: a first read that failed', draw: 'graph', props: inPanel, answers: { 'git.commitGraph': { error: 'git is not there' } } },
  ...[true, false].flatMap((compact): Walk[] => [
    { name: `graph: lanes that part and meet, ${compact ? 'narrow' : 'with room'}`, draw: 'graph', props: { ...inPanel, compact }, answers: answer(read(forked)), steps: [{ click: 'commit-graph-row-select@2' }] },
    { name: `graph: more lanes than fit, ${compact ? 'narrow' : 'with room'}`, draw: 'graph', props: { ...inPanel, compact }, width: 220, answers: answer(read(wide)) },
  ]),
  {
    name: 'graph: a task is finished while its commits are read, and goes on', draw: 'graph', props: { ...inPanel, staticHistory: { commits: linked, truncated: false, webProviderName: 'GitLab' } }, answers: answer(read(forked), 300),
    steps: [{ set: { props: { staticHistory: null } } }, { set: { props: { staticHistory: { commits: linked, truncated: true, webProviderName: 'GitLab' } } } }, { wait: 300 }, { set: { diffChanged: true } }, { set: { props: { staticHistory: null } } }, { set: { diffChanged: true } }, { wait: 300 }],
  },
  { name: 'graph: a finished task reads nothing', draw: 'graph', props: { ...inPanel, staticHistory: { commits: linked, truncated: true, webProviderName: 'GitLab' } }, steps: [...tip('commit-hash-link'), { set: { diffChanged: true } }, { set: { props: { staticHistory: { commits: [], truncated: false, webProviderName: null } } } }] },
];

const work: GitWorkState = {
  branch: 'feature', onBaseBranch: false, uncommittedFileCount: 3, stagedFileCount: 0, conflictedFileCount: 0, unpushedCommitCount: 2, aheadOfBaseCount: 5, addsNothingToBase: false,
  hasRemote: true, pushTarget: 'origin/feature', pushRepository: null, pushBlockedBy: null, pullRequestAhead: false, canCreatePullRequest: true, createPullRequestBlocked: null,
};
const reasons = { disabledReason: 'All', commitDisabledReason: 'Commit', pushDisabledReason: 'Push', pullDisabledReason: 'Pull', createPullRequestDisabledReason: 'Create' };
const steps = ['commit', 'pull-pull-request', 'publish', 'push', 'create-pull-request'];
const target = (paths: string[], isStaged = false) => ({ target: { paths, staged: isStaged }, stagedCount: isStaged ? 2 : 0, changedCount: 3, busy: false, disabledReason: null });
const next: Walk[] = [
  ...steps.flatMap((nextStep): Walk[] => [
    { name: `next step: ${nextStep}`, draw: 'next', props: { git: { state: work, nextStep, pushTip: 'To origin', pullTip: 'From origin' } }, width: 260, steps: [...tip('changes-next-step-button'), { click: 'changes-next-step-button' }] },
    { name: `next step: no ${nextStep} now`, draw: 'next', props: { git: { state: work, nextStep, ...reasons } }, width: 260, steps: [...tip('changes-next-step-button'), { click: 'changes-next-step-button' }] },
    { name: `next step: ${nextStep} goes on`, draw: 'next', props: { git: { state: work, nextStep, busy: nextStep === 'publish' ? 'push' : nextStep === 'pull-pull-request' ? 'pull' : nextStep } }, width: 260 },
  ]),
  { name: 'next step: one file is staged, then many are taken out', draw: 'next', props: { git: { state: work, nextStep: 'commit' }, staging: target(['a.ts']) }, steps: [...tip('changes-stage-button'), { click: 'changes-stage-button' }, { set: { props: { staging: target(['a.ts', 'b.ts'], true) } } }, { click: 'changes-stage-button' }, { set: { props: { staging: { ...target(['a.ts']), disabledReason: 'An agent is working' } } } }, ...tip('changes-stage-button'), { click: 'changes-stage-button' }] },
  { name: 'next step: none', draw: 'next', props: { git: { state: work, nextStep: null } } },
];

const check = (id: string, status: PRCheck['status'], change: Partial<PRCheck> = {}): PRCheck => ({ id, name: `Check ${id}`, group: null, url: `https://example.com/${id}`, status, hasLog: false, ...change });
const checks = (list: PRCheck[], change: object = {}) => ({ checks: list, checksPageUrl: 'https://example.com/checks', signInRequired: null, ...change });
const mixed = [check('1', 'failed', { group: 'CI' }), check('2', 'pending'), check('3', 'passed'), check('4', 'skipped'), check('5', 'failed', { url: '' }), check('6', 'failed', { name: 'A check whose name is much too long for a list as narrow as this one' })];
const open: Task = { ...DEFAULT_TASK, pr_url: 'https://github.com/example/app/pull/12', pr_number: 12, pr_state: 'open', base_branch: 'main' };
const conflicting = { ...open, pr_merge_readiness: 'conflicting' };
const pullRequest: Walk[] = [
  { name: 'pull request: opens, shuts, and opens its page', draw: 'pull-request', props: { task: open, checks: checks(mixed), open: false }, steps: [...tip('changes-pr-toggle'), { click: 'changes-pr-toggle' }, ...tip('changes-pr-open'), { click: 'changes-pr-open' }, { click: 'changes-pr-toggle' }] },
  { name: 'pull request: its checks', draw: 'pull-request', props: { task: open, checks: checks(mixed), open: true }, width: 240, steps: [...tip('changes-pr-row'), { click: 'changes-pr-row' }, { click: 'changes-pr-row@1' }, { click: 'changes-pr-row@3' }, ...tip('changes-pr-row@1'), ...tip('changes-pr-row@2'), ...tip('changes-pr-send'), { click: 'changes-pr-send' }, { set: { props: { sending: true } } }] },
  { name: 'pull request: checks go on', draw: 'pull-request', props: { task: open, checks: checks([check('1', 'pending'), check('2', 'passed')]), open: false }, steps: [...tip('changes-pr-progress'), { click: 'changes-pr-toggle' }] },
  { name: 'pull request: it conflicts', draw: 'pull-request', props: { task: conflicting, checks: null, open: true }, steps: [...tip('changes-pr-conflict'), { click: 'changes-pr-conflict' }, { click: 'changes-pr-send' }] },
  { name: 'pull request: all passed', draw: 'pull-request', props: { task: open, checks: checks([check('1', 'passed'), check('2', 'skipped')]), open: true }, steps: [...tip('changes-pr-passed'), { click: 'changes-pr-passed' }] },
  { name: 'pull request: a sign-in is missing', draw: 'pull-request', props: { task: open, checks: checks([], { signInRequired: { host: 'dev.azure.com' } }), open: true } },
  { name: 'pull request: one with no checks', draw: 'pull-request', props: { task: open, checks: checks([]), open: true } },
  { name: 'pull request: a merged one', draw: 'pull-request', props: { task: { ...open, pr_state: 'merged' }, checks: checks(mixed), open: true } },
];

const sections: Walk[] = [
  { name: 'rail: a body with a height', draw: 'rail', props: { open: true, bodyHeight: 120, animateHeight: true, hasParts: true, rows: 20 }, steps: [{ click: 'rail-toggle' }, { click: 'rail-toggle' }] },
  { name: 'rail: as high as what is in it, up to a limit', draw: 'rail', props: { open: true, bodyHeight: 'content', maxBodyHeight: 60, rows: 2 }, steps: [{ set: { props: { rows: 10 } } }, { click: 'rail-toggle' }] },
  { name: 'rail: one that never shuts', draw: 'rail', props: { open: true, bodyHeight: 'content', collapsible: false, hasParts: true } },
  { name: 'history: shut with its count, then open', draw: 'history', props: { open: false, bodyHeight: 150, commitCount: 4, truncated: false, animateHeight: true }, steps: [...tip('changes-history-count'), { click: 'changes-history-toggle' }, { set: { props: { commitCount: 300, truncated: true, countScope: 'task' } } }, ...tip('changes-history-count'), { set: { props: { commitCount: null } } }] },
  { name: 'bar: names the commit, and lets go of it', draw: 'bar', props: { shortHash: 'a1b2c3d', subject: 'wire the selection bar, with a subject that does not fit', backLabel: 'Back to Branch' }, width: 220, steps: [...tip('commit-selection-subject'), ...tip('commit-selection-close'), { click: 'commit-selection-close' }] },
  { name: 'bar: a commit whose subject is not known', draw: 'bar', props: { shortHash: 'a1b2c3d', subject: null, backLabel: 'Back to Working' } },
  { name: 'skeleton', draw: 'skeleton' },
];

const middle = { left: 300, top: 300, wide: 400 };
const recording = { status: 'recording', willSubmit: true };
const progress = (status: string, downloadedBytes: number) => ({ modelProgress: { modelId: 'a-model', status, downloadedBytes, totalBytes: 70 } });
const says = (dictation: object): Step => ({ set: { dictation } });
const chip: Walk[] = [
  { name: 'chip: from the press to the text', draw: 'dictation', props: middle, steps: [says({ ...recording, targetKind: 'input', at: 'field' }), says({ status: 'recording', targetKind: 'input', at: 'field' }), says({ status: 'finalizing', willSubmit: true, targetKind: 'input', at: 'field' }), says({ status: 'finalizing', targetKind: 'input', at: 'field' }), says({})] },
  { name: 'chip: clear starts over', draw: 'dictation', props: middle, steps: [says({ ...recording, targetKind: 'input', at: 'field' }), ...tip('dictation-live-clear'), { click: 'dictation-live-clear' }] },
  { name: 'chip: nowhere to write', draw: 'dictation', props: middle, steps: [says(recording), says({ ...recording, refusal: 'password' }), says({ status: 'error', error: 'No microphone was found, and this goes on for longer than the chip is wide' }), says({ status: 'busy', busyReason: 'terminal-paste' }), says({ status: 'busy', busyReason: 'other-window' })] },
  { name: 'chip: beside a terminal and a rich text', draw: 'dictation', props: middle, steps: [says({ ...recording, targetKind: 'terminal', targetSessionId: 'a' }), says({ ...recording, targetKind: 'terminal', targetSessionId: 'gone' }), says({ ...recording, targetKind: 'input', at: 'rich' })] },
  { name: 'chip: a field at the top of the window', draw: 'dictation', props: { left: 10, top: 5, wide: 100 }, steps: [says({ ...recording, targetKind: 'input', at: 'field' }), { set: { props: { top: 200, left: 60 } } }] },
  { name: 'chip: a field at the edge of the window', draw: 'dictation', props: { left: 5000, top: 5000, wide: 100 }, steps: [says({ ...recording, targetKind: 'input', at: 'field' }), says({ status: 'recording', targetKind: 'input', at: 'field' })] },
  { name: 'chip: a model comes', draw: 'dictation', props: middle, steps: [says(progress('downloading', 35)), says(progress('downloading', 69)), says(progress('error', 0))] },
];

export const walks: Walk[] = [...files, ...graph, ...next, ...pullRequest, ...sections, ...chip];
