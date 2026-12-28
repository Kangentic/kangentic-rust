/** The walks of the whole panel. `walks.ts` has them with the others. TypeScript, because a browser runs it. */
import type { Answers, Step, Walk } from '../../../../../../../../scripts/port-walk';
import type { GitCommitGraphCommit, GitDiffFileEntry, GitDiffStatus, GitTaskChangesResult, PRCheck, Task } from '../../../../../../../../src/shared/types';
import type { GitWorkState } from '../../../../../../../../src/shared/git/git-work-state';
import NO_TASK from '../../../../../../window-manager/examples/pages/task.json';

const task = { ...NO_TASK, id: 'task-1', display_id: 41, title: 'Fix the resize race', worktree_path: '/mock/worktree', base_branch: 'main' } as unknown as Task;
const PROJECT = 'project-1';
const params = { taskId: task.id, projectId: PROJECT };

const file = (path: string, status: GitDiffStatus = 'M', insertions = 1, deletions = 0, change: Partial<GitDiffFileEntry> = {}): GitDiffFileEntry => ({ path, status, insertions, deletions, binary: false, ...change });
/** An answer takes a moment, a list longer than a text, so that both pages do the same between two of them. */
const files = (list: GitDiffFileEntry[], after = 40) => ({
  ok: { files: list, totalInsertions: list.reduce((sum, each) => sum + each.insertions, 0), totalDeletions: list.reduce((sum, each) => sum + each.deletions, 0) }, after,
});
const LINES = Array.from({ length: 12 }, (_, index) => `line ${index + 1}`);
/** The text of a file, with its name on a line that changed. */
const content = (name: string, after = 20) => ({
  ok: { original: `${LINES.join('\n')}\n`, modified: `${LINES.map((line, index) => (index === 2 ? name : line)).join('\n')}\nthe end of ${name}\n`, language: 'plaintext' }, after,
});
const contents = (names: string[], after = 20): Answers => Object.fromEntries(names.map((name) => [`git.fileContent:${name}`, content(name, after)]));

const FIRST_FILE = 'src/a.txt';
const SECOND_FILE = 'src/b.txt';
const DOCUMENT = 'docs/c.txt';
const NEW = 'src/new.txt';
const three = [file(FIRST_FILE, 'M', 2, 1), file(SECOND_FILE, 'A', 5, 0), file(DOCUMENT, 'D', 0, 4)];
const summary = { currentBranch: 'feature/a', ahead: 2, behind: 1, addsNothing: false, lastCommit: null };
const commit = (hash: string, parents: string[], subject: string, change: Partial<GitCommitGraphCommit> = {}): GitCommitGraphCommit => ({ hash, shortHash: hash.slice(0, 7), parents, authorName: 'Ada', authorTimestamp: '2026-11-01T09:00:00.000Z', subject, ...change });
const TIP = 'aaaaaaaaaa';
const MIDDLE = 'bbbbbbbbbb';
const BASE = 'cccccccccc';
const commits = [commit(TIP, [MIDDLE], 'the tip'), commit(MIDDLE, [BASE], 'the middle'), commit(BASE, [], 'the base')];
const graph = (list = commits, truncated = false) => ({ 'git.commitGraph': { ok: { commits: list, tipHash: list[0]?.hash ?? null, baseHash: BASE, mergeBaseHash: BASE, currentBranch: 'feature/a', truncated } } });

/** What main says of a folder with changes in every view. */
const folder: Answers = {
  ...contents([FIRST_FILE, SECOND_FILE, DOCUMENT, NEW]), ...graph(),
  'git.diffFiles:branch': files(three),
  'git.diffFiles:working': files([file(FIRST_FILE), file(NEW, 'U', 3)]),
  'git.diffFiles:staged': files([file(SECOND_FILE, 'A', 5), file(FIRST_FILE, 'M', 1, 1)]),
  [`git.diffFiles:${TIP}`]: files([file(FIRST_FILE, 'M', 9, 9), file(NEW, 'A', 2)]),
  [`git.diffFiles:${MIDDLE}`]: files([]),
  'git.branchSummary': { ok: summary },
};
const work: GitWorkState = {
  branch: 'feature/a', onBaseBranch: false, uncommittedFileCount: 3, stagedFileCount: 2, conflictedFileCount: 0, unpushedCommitCount: 2, aheadOfBaseCount: 2, addsNothingToBase: false,
  hasRemote: true, pushTarget: 'origin/feature/a', pushRepository: null, pushBlockedBy: null, pullRequestAhead: false, canCreatePullRequest: true, createPullRequestBlocked: null,
};
const stages: Answers = { ...folder, 'git.workState': { ok: work } };

/** The editor's own text and marks are compared by `crates/libraries/diff-editor`. */
const parts = { '.monaco-diff-editor': '.view-line > span > span, .line-numbers' };
const branch = { config: { diffDefaultScope: 'branch' } };
const working = { config: { diffDefaultScope: 'working' } };
const props = { projectPath: '/mock/project', worktreePath: '/mock/worktree', task, popOutParams: params, filePopOutParams: params };
let count = 0;
/** Each has a task and folders of its own, because the original keeps what it read of one for all who show it. It ends with a rest, or
 *  what the original writes down late would come in the next walk. */
const panel = (name: string, more: Partial<Walk> = {}): Walk => {
  const walk = JSON.stringify({ name: `panel/${name}`, draw: 'panel', props, answers: folder, state: branch, starts: 700, moves: true, parts, ...more, steps: [...(more.steps ?? []), rests] });
  count += 1;
  return JSON.parse(walk.replaceAll('/mock/', `/mock/${count}/`).replaceAll('"task-1"', `"task-${count}"`)) as Walk;
};

const rests: Step = { wait: 400 };
const row = (path: string) => `css:[data-testid="changes-file-row"][data-path="${path}"] button:first-child`;
const setProps = (more: Record<string, unknown>): Step => ({ set: { props: more } });
const changedFolder: Step = { set: { changedFolder: '/mock/worktree' } };
const tip = (on: string): Step[] => [{ moveOn: on }, { wait: 500 }];

const check = (id: string, status: PRCheck['status']): PRCheck => ({ id, name: `Check ${id}`, group: null, url: `https://example.com/${id}`, status, hasLog: false });
const checks = (list: PRCheck[]) => ({ ok: { checks: list, checksPageUrl: 'https://example.com/checks', signInRequired: null } });
const pullRequest = { ...task, pr_url: 'https://github.com/example/app/pull/12', pr_number: 12, pr_state: 'open' } as unknown as Task;
const failing: Answers = { ...folder, 'tasks.listPrChecks': checks([check('1', 'failed'), check('2', 'passed')]) };

const changes = (more: Partial<GitTaskChangesResult> = {}): GitTaskChangesResult => ({
  range: { base: BASE, head: TIP }, commits: commits.slice(0, 2), truncated: false, files: three, totals: { insertions: 70, deletions: 50, filesChanged: 3 }, emptyReason: null,
  branchName: 'feature/a', baseBranch: 'main', projectPath: '/mock/project', webProviderName: null, ...more,
});
const finished = { ...props, completedChanges: changes() };
const apart = { ...props, completedChanges: changes({ range: null, totals: null, branchName: null, files: three.map((each, index) => ({ ...each, newestCommitSha: index === 1 ? MIDDLE : TIP })) }) };
const number = (line: number) => `css:.editor.modified .margin-view-overlays .line-numbers@${line - 1}`;

export const panels: Walk[] = [
  panel('opens the first file, and then others', { steps: [{ click: row(SECOND_FILE) }, rests, { click: row(DOCUMENT) }, rests, { click: row(FIRST_FILE) }, rests, { key: 'Alt+Shift+ArrowDown' }, rests, { key: 'Alt+Shift+ArrowUp' }, { key: 'Alt+Shift+ArrowUp' }, rests] }),
  panel('opens the file from the last time', { state: { ...branch, kept: { file: SECOND_FILE, group: 'changes', viewed: [FIRST_FILE, 'gone.txt'], treeWidth: 300, historyHeight: 150 } } }),
  panel('a file from the last time that is gone', { state: { ...branch, kept: { file: 'gone.txt', group: 'staged' } } }),
  panel('reads slowly', {
    answers: { ...folder, 'git.diffFiles:branch': files(three, 300), 'git.branchSummary': { ok: summary, after: 500 }, ...contents([FIRST_FILE, SECOND_FILE, DOCUMENT], 300) }, starts: 100,
    steps: [{ wait: 300 }, { wait: 300 }, { click: row(SECOND_FILE) }, { wait: 100 }, { click: row(DOCUMENT) }, { wait: 300 }, rests, { click: row(SECOND_FILE) }, rests],
  }),
  panel('marks what was viewed', { steps: [{ click: 'changes-viewed-toggle' }, { click: 'changes-viewed-toggle@1' }, ...tip('changes-header-viewed'), { click: 'changes-viewed-toggle@2' }, { click: 'changes-viewed-toggle' }] }),
  panel('goes past the last change into the next file', {
    steps: [{ click: 'diff-next-change' }, { click: 'diff-next-change' }, { click: 'diff-next-change' }, rests, { click: 'diff-prev-change' }, { click: 'diff-prev-change' }, rests, { key: 'Alt+ArrowUp' }, { key: 'Alt+ArrowUp' }, { key: 'Alt+ArrowUp' }, rests],
  }),
  panel('nothing hears the keys without the focus', { props: { ...props, isFocused: false }, steps: [{ key: 'Alt+Shift+ArrowDown' }, rests] }),
  panel('staged changes above the others', {
    state: working, answers: stages,
    steps: [{ click: row(NEW) }, rests, { click: `${row(FIRST_FILE)}@1` }, rests, { click: 'changes-scope-branch' }, rests, { click: row(DOCUMENT) }, rests, { click: 'changes-scope-working' }, rests],
  }),
  panel('stages the open file', {
    state: working, answers: { ...stages, 'git.stageFiles': { ok: null } },
    steps: [
      ...tip('changes-stage-button'), { click: 'changes-stage-button' }, { answers: { 'git.diffFiles:staged': files([file(FIRST_FILE, 'M', 1, 1)]), 'git.diffFiles:working': files([file(FIRST_FILE), file(SECOND_FILE, 'U', 5), file(NEW, 'U', 3)]) } }, changedFolder, rests,
      { click: row(NEW) }, rests, { click: 'changes-stage-button' }, rests, { click: 'changes-stage-all' }, rests, { click: 'changes-unstage-all' }, rests,
    ],
  }),
  panel('a renamed file goes out of the index with its old name', {
    state: working, answers: { ...stages, 'git.stageFiles': { ok: null }, 'git.diffFiles:staged': files([file(FIRST_FILE, 'R', 1, 1, { oldPath: 'src/old.txt' })]) }, steps: [{ rightClick: row(FIRST_FILE) }, { click: 'context-unstage' }, rests],
  }),
  panel('discards a file', { state: working, answers: stages, steps: [{ rightClick: row(NEW) }, { click: 'context-discard' }, { wait: 300 }, { key: 'Escape' }] }),
  panel('a stage that fails', { state: working, answers: { ...stages, 'git.stageFiles': { error: 'the index is locked' } }, steps: [{ click: 'changes-stage-button' }, rests] }),
  panel('a task that was kept on Staged', { state: { ...branch, kept: { file: SECOND_FILE, group: 'staged', scope: 'staged' } }, answers: stages }),
  panel('another scope while the first is read', {
    answers: { ...folder, 'git.diffFiles:branch': files(three, 300), 'git.diffFiles:working': files([file(NEW, 'U', 3)], 200), 'git.diffFiles:staged': files([], 100) }, starts: 100,
    steps: [{ click: 'changes-scope-working' }, { wait: 100 }, { click: 'changes-scope-branch' }, { click: 'changes-scope-working' }, { wait: 200 }, { wait: 300 }, rests],
  }),
  panel('the folder changes', {
    steps: [
      { answers: { ...contents([FIRST_FILE]), 'git.diffFiles:branch': files([file(FIRST_FILE, 'M', 7, 1), file(NEW, 'A', 1)]), 'git.branchSummary': { ok: { ...summary, ahead: 3 } }, 'git.fileContent:src/a.txt': content('written again') } }, changedFolder, rests,
      { answers: { 'git.diffFiles:branch': files([file(NEW, 'A', 1)]) } }, changedFolder, rests, { answers: { 'git.diffFiles:branch': files([]) } }, changedFolder, rests,
      { answers: { 'git.diffFiles:branch': files([file(SECOND_FILE, 'A', 5)]) } }, changedFolder, rests, { answers: { 'git.diffFiles:branch': { error: 'git is busy' }, 'git.branchSummary': { error: 'git is busy' } } }, changedFolder, rests,
    ],
  }),
  panel('many changes while one read goes on', { steps: [{ answers: { 'git.diffFiles:branch': files([file(FIRST_FILE), file(NEW, 'A', 1)], 200) } }, changedFolder, changedFolder, changedFolder, { wait: 200 }, { wait: 200 }, rests] }),
  panel('a commit takes the open file away', {
    state: working, steps: [{ answers: { 'git.diffFiles:working': files([]), 'git.diffFiles:staged': files([]) } }, changedFolder, rests, { answers: { 'git.diffFiles:working': files([file(NEW, 'U', 3)]) } }, changedFolder, rests],
  }),
  panel('a list that cannot be read', {
    answers: { ...folder, 'git.diffFiles:branch': { error: 'Error invoking remote method \'git:diffFiles\': Error: The folder is gone.', after: 40 } }, steps: [{ click: 'text:Retry' }, { wait: 100 }, { answers: { 'git.diffFiles:branch': files(three) } }, { click: 'text:Retry' }, rests],
  }),
  panel('a list that never comes', { answers: { ...folder, 'git.diffFiles:branch': { error: '', after: 40 } } }),
  panel('a file that cannot be read', { answers: { ...folder, [`git.fileContent:${FIRST_FILE}`]: { error: 'no such file', after: 20 } }, steps: [{ click: row(SECOND_FILE) }, rests, { click: row(FIRST_FILE) }, rests] }),
  panel('nothing changed in the branch', { answers: { ...folder, 'git.diffFiles:branch': files([]) }, steps: [{ click: 'changes-scope-working' }, rests] }),
  panel('nothing changed in the folder', { state: working, answers: { ...folder, 'git.diffFiles:working': files([]), 'git.diffFiles:staged': files([]) } }),
  panel('a message of the host', { props: { ...props, emptyMessage: 'No changes yet' }, answers: { ...folder, 'git.diffFiles:branch': files([]) }, steps: [changedFolder, { answers: { 'git.diffFiles:branch': files(three) } }, changedFolder, rests] }),
  panel('only binary ones', { answers: { ...folder, 'git.diffFiles:branch': files([file('data.bin', 'M', 0, 0, { binary: true })]), 'git.fileContent:data.bin': { ok: { original: '', modified: '', language: 'plaintext' } } } }),
  panel('the rail is dragged', {
    steps: [...tip('changes-tree-resize'), { down: 'changes-tree-resize' }, { moveTo: [80, 0] }, { up: true }, { down: 'changes-tree-resize' }, { moveTo: [-600, 0] }, { up: true }, { down: 'changes-tree-resize' }, { moveTo: [900, 0] }, { up: true }, { doubleClick: 'changes-tree-resize' }, rests],
  }),
  panel('narrow', { props: { ...props, width: 420 }, state: { ...branch, kept: { treeWidth: 300 } }, steps: [setProps({ width: 1000 }), { wait: 300 }, { doubleClick: 'changes-tree-resize' }, setProps({ width: 420 }), { wait: 300 }] }),
  panel('the history opens and is dragged', {
    steps: [{ click: 'changes-history-toggle' }, { set: { config: { changesHistoryOpen: true } } }, { wait: 300 }, ...tip('changes-history-resize'), { down: 'changes-history-resize' }, { moveTo: [0, -60] }, { up: true }, { down: 'changes-history-resize' }, { moveTo: [0, 400] }, { up: true }, { down: 'changes-history-resize' }, { moveTo: [0, -900] }, { up: true }, { doubleClick: 'changes-history-resize' }, { click: 'changes-history-toggle' }],
  }),
  panel('a commit of the history', {
    state: { config: { ...branch.config, changesHistoryOpen: true } }, answers: { ...folder, ...graph(commits, true) },
    steps: [
      { click: 'commit-graph-row-select' }, { wait: 100 }, { wait: 200 }, rests, { click: row(NEW) }, rests, { click: 'commit-graph-row-select@1' }, rests, changedFolder, ...tip('commit-selection-close'), { click: 'commit-selection-close' }, rests,
      { click: 'commit-graph-row-select' }, rests, { key: 'Escape' }, rests, { key: 'Escape' },
    ],
  }),
  panel('Escape is for what is open above the commit', {
    state: { config: { ...working.config, changesHistoryOpen: true } },
    steps: [{ click: 'commit-graph-row-select' }, rests, { rightClick: row(FIRST_FILE) }, { key: 'Escape' }, { focus: 'css:input' }, { type: 'new' }, { key: 'Escape' }, { type: '' }, { press: 'page' }, setProps({ isFocused: false }), { key: 'Escape' }, setProps({ isFocused: true }), { key: 'Escape' }, rests],
  }),
  panel('a commit from the last time', { state: { config: { ...branch.config, changesHistoryOpen: true }, kept: { commit: TIP, file: NEW, group: 'changes' } } }),
  panel('a commit nobody knows', { state: { ...working, kept: { commit: 'dddddddddddd' } }, answers: { ...folder, 'git.diffFiles:dddddddddddd': files([file(FIRST_FILE)], 100), 'git.commitGraph': { error: 'gone' } }, steps: [{ click: 'commit-selection-close' }, rests] }),
  panel('a commit of one file', {
    answers: { ...folder, 'git.fileHistory': { ok: { commits: [{ hash: TIP, shortHash: 'aaaaaaa', subject: 'the tip', authorName: 'Ada', authorTimestamp: '2026-11-02T08:00:00.000Z', insertions: 3, deletions: 1 }], truncated: false } } },
    steps: [{ rightClick: row(FIRST_FILE) }, { click: 'context-file-history' }, { wait: 100 }, { click: 'changes-file-history-row' }, rests, { click: 'commit-selection-close' }, rests],
  }),
  panel('a file in a window of its own', {
    answers: { ...folder, 'popOut.open': { ok: true } },
    steps: [{ doubleClick: row(FIRST_FILE) }, rests, { rightClick: row(SECOND_FILE) }, { click: 'context-open-new-window' }, rests, changedFolder, { rightClick: row(FIRST_FILE) }, { click: 'context-open-new-window' }, rests, { answers: { 'popOut.open': { ok: false } } }, { rightClick: row(SECOND_FILE) }, { click: 'context-open-new-window' }, rests, { answers: { 'popOut.open': { error: 'no window' } } }, { rightClick: row(DOCUMENT) }, { click: 'context-open-new-window' }, rests, setProps({ showing: false }), setProps({ showing: true })],
  }),
  panel('a file of a commit in a window of its own', { state: { ...branch, kept: { commit: TIP } }, answers: { ...folder, 'popOut.open': { ok: true } }, steps: [{ rightClick: row(NEW) }, { click: 'context-open-new-window' }, rests] }),
  panel('checks that failed', {
    props: { ...props, task: pullRequest }, answers: failing,
    steps: [
      { click: 'changes-pr-toggle' }, { wait: 300 }, { click: 'changes-pr-toggle' }, { wait: 300 }, { answers: { 'tasks.sendPrChecks': { ok: { outcome: 'sent', count: 1 }, after: 100 } } }, { click: 'changes-pr-send' }, { wait: 100 }, rests,
      { answers: { 'tasks.sendPrChecks': { ok: { outcome: 'held', count: 1 } } } }, { click: 'changes-pr-send' }, rests, { answers: { 'tasks.sendPrChecks': { error: 'Error invoking remote method \'tasks:sendPrChecks\': Error: No agent runs' }, 'tasks.listPrChecks': checks([check('1', 'passed')]) } }, { click: 'changes-pr-send' }, rests, { click: 'changes-pr-toggle' }, rests,
    ],
  }),
  panel('checks that passed', { props: { ...props, task: pullRequest }, answers: { ...folder, 'tasks.listPrChecks': checks([check('1', 'passed')]) }, steps: [{ click: 'changes-pr-toggle' }, { set: { config: { changesChecksOpen: true } } }, { wait: 300 }, { click: 'changes-pr-toggle' }] }),
  panel('a base of its own', {
    props: { ...props, task: { ...task, base_branch: 'v1.0' }, baseBranch: 'v1.0' }, answers: { ...folder, 'git.resolveRef': { ok: { ok: true, kind: 'tag', sha: 'd'.repeat(40), date: null } } }, steps: [...tip('changes-base-label'), ...tip('changes-branch-name')],
  }),
  panel('a base that is a commit, and no header', {
    props: { ...props, popOutParams: undefined, task: { ...task, base_branch: 'd'.repeat(40) }, baseBranch: 'd'.repeat(40) }, answers: { ...folder, 'git.diffFiles:branch': files([]), 'git.resolveRef': { ok: { ok: true, kind: 'commit', sha: 'd'.repeat(40), date: null } } },
  }),
  panel('no worktree', { props: { ...props, worktreePath: undefined, task: { ...task, worktree_path: null } }, answers: { ...folder, 'git.branchSummary': { ok: { ...summary, currentBranch: null, ahead: 0, behind: 0 } } }, steps: [{ set: { changedFolder: '/mock/project' } }, rests, ...tip('changes-base-label')] }),
  panel('beside a terminal', { props: { ...props, panelMode: 'split', switches: true }, steps: [...tip('changes-expand'), { click: 'changes-expand' }, setProps({ paneSettleCount: 1, width: 1040 }), rests, ...tip('changes-collapse'), { click: 'changes-collapse' }] }),
  panel('of a Command Terminal', {
    props: { projectPath: '/mock/project', gitTarget: { target: { kind: 'terminal', slot: 'slot-1' }, projectId: PROJECT, sessionId: 'session-1' } }, state: working, answers: { ...stages, 'git.stageFiles': { ok: null } }, steps: [{ click: 'changes-stage-button' }, rests, { rightClick: row(FIRST_FILE) }, { key: 'Escape' }, { doubleClick: row(NEW) }, rests, { down: number(3) }, { up: true }, { wait: 100 }],
  }),
  panel('another task takes its place', { steps: [{ click: row(SECOND_FILE) }, rests, setProps({ worktreePath: '/mock/other', baseBranch: 'develop' }), rests] }),
  panel('comments on lines', {
    steps: [
      { answers: { 'tasks.sendChangesComment': { ok: { outcome: 'held' } } } }, { down: number(3) }, { up: true }, { wait: 100 }, { type: 'Why this?' }, { key: 'Enter' }, { wait: 200 },
      { answers: { 'tasks.sendChangesComment': { error: 'Error invoking remote method \'tasks:sendChangesComment\': Error: The agent is gone' } } }, { down: number(3) }, { up: true }, { wait: 100 }, { type: 'Again' }, { key: 'Enter' }, { wait: 200 },
      { answers: { 'tasks.sendChangesComment': { ok: { outcome: 'sent' } } } }, { key: 'Enter' }, { wait: 200 },
    ],
  }),
  panel('comments on a staged file and on a commit', {
    state: working, answers: { ...stages, 'tasks.sendChangesComment': { ok: { outcome: 'sent' } } },
    steps: [{ down: number(3) }, { up: true }, { wait: 100 }, { type: 'One' }, { key: 'Enter' }, { wait: 200 }, { set: { kept: { commit: TIP } } }, rests, { down: number(3) }, { up: true }, { wait: 100 }, { type: 'Two' }, { key: 'Enter' }, { wait: 200 }],
  }),
  panel('blame goes away while a commit shows', {
    answers: { ...folder, 'git.blame': { ok: { lines: [{ line: 1, hash: 'a'.repeat(40), shortHash: 'aaaaaaa', author: 'Ada', date: '2026-11-01T09:05:00.000Z' }] } } }, state: { config: { ...branch.config, changesHistoryOpen: true } },
    steps: [{ click: 'diff-view-options' }, { click: 'diff-blame-toggle' }, { key: 'Escape' }, rests, { click: 'commit-graph-row-select' }, rests, { key: 'Escape' }, rests],
  }),
  panel('a finished task', {
    props: finished, state: { config: { changesHistoryOpen: true } },
    steps: [{ click: row(SECOND_FILE) }, rests, { click: 'commit-graph-row-select' }, rests, { key: 'Escape' }, rests, { rightClick: row(FIRST_FILE) }, { key: 'Escape' }, { answers: { [`git.diffFiles:${TIP}`]: files([file(NEW)], 300) } }, { click: 'commit-graph-row-select' }, { wait: 100 }, { key: 'Escape' }, { wait: 300 }, rests, { doubleClick: row(DOCUMENT) }, rests],
  }),
  panel('a finished task whose commits stand apart', {
    props: apart, state: { config: { changesHistoryOpen: true } }, steps: [{ click: row(FIRST_FILE) }, rests, { key: 'Escape' }, rests, { click: row(SECOND_FILE) }, rests, { click: 'commit-selection-close' }, rests, { doubleClick: row(FIRST_FILE) }, rests],
  }),
  panel('a finished task with no files', { props: { ...props, completedChanges: changes({ files: [], totals: { insertions: 0, deletions: 0, filesChanged: 0 }, commits: [] }) } }),
];
