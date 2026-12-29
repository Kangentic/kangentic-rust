/** What a person does with git from a task: the menu, the two dialogs and the files of the Changes panel. */
import { playDrawn } from './draw';
import type { Step } from '../../../../../../hooks/fixtures/record/page';
import { part, write } from '../stand-ins/parts';
import { toasts } from './scene';
import { task } from './small';
import { GitMenuItems } from '../../../../../../../../src/renderer/components/dialogs/git/GitMenuItems';
import { changesBadgeKind, useChangesFacts } from '../../../../../../../../src/renderer/components/dialogs/git/git-badge';
import { useGitActions, type GitCheckout } from '../../../../../../../../src/renderer/components/dialogs/git/useGitActions';
import { useStagingActions } from '../../../../../../../../src/renderer/components/dialogs/git/useStagingActions';
import { useConfigStore } from '../../../../../../../../src/renderer/stores/config-store';
import { useProjectStore } from '../../../../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../../../../../src/renderer/stores/toast-store';
import type { GitWorkState } from '../../../../../../../../src/shared/git/git-work-state';
import type { Task } from '../../../../../../../../src/shared/types';

interface Shows { checkout: GitCheckout | null; enabled?: boolean; prFixCount?: number; prReady?: boolean }
function Actions({ checkout, enabled = true, prFixCount = 0, prReady = false }: Shows) {
  const git = useGitActions(checkout, enabled);
  const facts = useChangesFacts(prFixCount, prReady, git.state);
  const { available, nextStep, busy, disabledReason, commitDisabledReason, pushDisabledReason, pullDisabledReason, pushTip, pullTip, createPullRequestDisabledReason } = git;
  return (
    <>
      {part('Git', {
        available, nextStep, busy, disabledReason, commitDisabledReason, pushDisabledReason, pullDisabledReason, pushTip, pullTip, createPullRequestDisabledReason,
        isKnown: git.state !== null, badge: changesBadgeKind(prFixCount, prReady, git.state),
      })}
      {facts.map((fact) => <p key={fact.id} data-testid={fact.id}>{fact.icon}{fact.label}</p>)}
      <GitMenuItems git={git} close={() => write('closed')} />
      <button data-testid="commit" onClick={git.openCommit} />
      <button data-testid="push" onClick={git.push} />
      <button data-testid="pull" onClick={git.pullPullRequest} />
      <button data-testid="create" onClick={git.openCreatePullRequest} />
      {git.dialogs}
    </>
  );
}

interface Files { checkout: GitCheckout | null; gitBusy?: boolean }
const changed = () => write('changed');
function Staging({ checkout, gitBusy = false }: Files) {
  const { available, busy, disabledReason, stage, requestDiscard, dialogs } = useStagingActions(checkout, gitBusy, changed);
  return (
    <>
      {part('Staging', { available, busy, disabledReason })}
      <button data-testid="stage" onClick={() => stage(['src/a.ts', 'b.ts'], true)} />
      <button data-testid="unstage-all" onClick={() => stage('all', false)} />
      <button data-testid="stage-none" onClick={() => stage([], true)} />
      <button data-testid="discard-commit" onClick={() => requestDiscard('src/deep/a.ts', 'commit')} />
      <button data-testid="discard-staged" onClick={() => requestDiscard('b.ts', 'staged')} />
      <button data-testid="discard-deleted" onClick={() => requestDiscard('src/new.ts', 'deleted')} />
      {dialogs}
    </>
  );
}

const steps = ({ note }: { note: (...line: unknown[]) => void }) => ({
  config: ({ automation, agentList = [], defaultBaseBranch, ...settings }: { automation?: object; agentList?: object[]; defaultBaseBranch?: string }) => useConfigStore.setState((state) => ({
    config: { ...state.config, ...settings, git: { ...state.config.git, ...(defaultBaseBranch === undefined ? {} : { defaultBaseBranch }) } },
    globalConfig: { ...state.globalConfig, automation }, agentList,
  }) as never),
  projects: (projects: object[]) => useProjectStore.setState({ projects } as never),
  agent: ({ activity, reason, status }: { activity?: string; reason?: object; status?: string }) => useSessionStore.setState({
    sessionActivity: activity ? { s1: activity } : {}, sessionActivityReason: reason ? { s1: reason } : {}, sessions: status ? [{ ...SESSION, status }] : [],
  } as never),
  toasts: () => note('toasts', toasts()),
  openToast: () => useToastStore.getState().toasts.at(-1)?.onOpen?.(),
});
const actions = playDrawn({ view: (shown: Shows) => <Actions {...shown} />, steps });
const staging = playDrawn({ view: (shown: Files) => <Staging {...shown} />, steps });

const SESSION = {
  id: 's1', taskId: 'task-1', projectId: 'p1', pid: 7, status: 'running', shell: 'bash', cwd: '/mock/wt', startedAt: '2026-10-20T17:00:00.000Z', exitCode: null, resuming: false,
};
const checkout = (change: object = {}): GitCheckout => ({
  target: { kind: 'task', taskId: 'task-1' }, projectId: 'p1', projectPath: '/mock/project', worktreePath: '/mock/wt', baseBranch: 'main', task: task(), sessionId: 's1', ...change,
});
const on = (change: object): GitCheckout => checkout({ task: task(change as Partial<Task>) });
const terminal = (change: object = {}): GitCheckout => checkout({ target: { kind: 'terminal', slot: 'slot-1' }, projectId: null, worktreePath: null, task: null, ...change });
const state = (change: Partial<GitWorkState> = {}): GitWorkState => ({
  branch: 'fix-strip', onBaseBranch: false, uncommittedFileCount: 0, stagedFileCount: 0, conflictedFileCount: 0, unpushedCommitCount: 0, aheadOfBaseCount: 0, addsNothingToBase: false,
  hasRemote: true, pushTarget: null, pushRepository: null, pushBlockedBy: null, pullRequestAhead: false, canCreatePullRequest: true, createPullRequestBlocked: null, ...change,
});
const [WORK, DRAFT, REF, SUMMARY] = ['git.workState', 'git.draftText', 'git.resolveRef', 'git.branchSummary'];
const known = (read: GitWorkState | null, shown: Shows = { checkout: checkout() }): Step[] => [['show', shown], ['wait', 0], ['answer', WORK, read]];
const files = state({ uncommittedFileCount: 3 });
const ahead = state({ unpushedCommitCount: 2, aheadOfBaseCount: 2 });
const agents = {
  automation: { agent: 'claude', model: 'haiku' },
  agentList: [{ name: 'claude', displayName: 'Claude Code', found: true, path: null, version: null, permissions: [], defaultPermission: 'plan', supportsAnswerFromContext: true }],
};
const project = (change: object) => ({
  id: 'p1', name: 'p1', path: '/mock/project', github_url: null, default_agent: 'claude', default_model: null, default_effort: null, group_id: null, position: 0,
  last_opened: '2026-04-30T00:00:00Z', created_at: '2026-04-30T00:00:00Z', ...change,
});
const click = (name: string): Step => ['click', name];
const [MESSAGE, COMMIT, TITLE, BODY, CREATE] = ['git-commit-message', 'git-commit-confirm', 'git-create-pr-title', 'git-create-pr-body', 'git-create-pr-confirm'];
const fork = { pushRepository: 'friend/repo', pushTarget: 'their-fix' };

const scenes: Step[][] = [
  // What can be done in a checkout, and why something cannot.
  ...[
    null, state(), files, state({ uncommittedFileCount: 1, unpushedCommitCount: 1, stagedFileCount: 1 }), ahead, state({ branch: null, uncommittedFileCount: 2 }), state({ ...files, conflictedFileCount: 1 }),
    state({ ...ahead, pushTarget: 'fix-strip' }), state({ ...ahead, hasRemote: false }), state({ ...ahead, addsNothingToBase: true }), state({ ...ahead, onBaseBranch: true }),
    state({ ...ahead, ...fork }), state({ ...ahead, ...fork, pushBlockedBy: 'friend' }), state({ ...ahead, pushRepository: 'friend/repo' }), state({ ...fork, pullRequestAhead: true }),
    state({ ...fork, ...files, pullRequestAhead: true, uncommittedFileCount: 1 }),
    state({ ...ahead, createPullRequestBlocked: { kind: 'sign-in-missing', provider: 'GitLab' } }), state({ ...ahead, createPullRequestBlocked: { kind: 'sign-in-read-only', provider: 'Bitbucket' } }),
  ].map((read) => known(read)),
  ...[
    { pr_url: 'https://example.com/pull/1', pr_state: 'open', pr_head_sha: 'abc', pr_head_branch: 'fix', pr_maintainer_can_push: true }, { pr_url: 'https://example.com/pull/1', pr_state: 'closed' },
    { pr_url: 'https://example.com/pull/1', pr_state: 'merged', pr_head_sha: 'abc', resolved_base_branch: 'release', pushed_branch: 'other' }, { pr_url: '', pr_state: null },
  ].map((change) => known(ahead, { checkout: on(change) })),
  [['show', { checkout: null, prFixCount: 2 }], click('commit'), click('push'), click('pull'), click('create'), ['wait', 0]],
  [...known(files, { checkout: checkout(), prFixCount: 1, prReady: true }), ['show', { checkout: checkout(), prReady: true }], ['show', { checkout: checkout(), prReady: true, enabled: false }]],
  // What the agent does.
  ...[
    { activity: 'thinking', status: 'running' }, { activity: 'idle', status: 'running' }, { activity: 'permission', status: 'running' }, { activity: 'thinking', reason: { kind: 'background-shell', count: 1 }, status: 'queued' },
    { activity: 'idle', reason: { kind: 'permission' }, status: 'suspended' }, { status: 'exited' },
  ].map((agent): Step[] => [['agent', agent], ...known(state({ ...ahead, ...fork, pullRequestAhead: true }))]),
  [['agent', { activity: 'thinking', status: 'running' }], ...known(files, { checkout: checkout({ sessionId: null }) })],
  // Its turn is the first reason, before a missing sign-in and before conflicts.
  ...[{ createPullRequestBlocked: { kind: 'sign-in-missing', provider: 'GitLab' } }, { uncommittedFileCount: 1, conflictedFileCount: 1 }].map((change): Step[] => [
    ['agent', { activity: 'idle', status: 'running' }], ...known(state({ ...ahead, ...change })), ['agent', { activity: 'idle', reason: { kind: 'permission', since: 1 }, status: 'running' }], ['agent', { activity: 'idle', reason: { kind: 'background-shell', count: 1 }, status: 'running' }],
  ]),
  // A host's folder is not watched. A project says with null that it is on this computer.
  [['projects', [project({ remote: { hostId: 'h1', path: '/srv/project' } })]], ...known(files), ['gone']],
  [['projects', [project({ remote: null }), project({ id: 'p2', remote: { hostId: 'h1', path: '/srv/other' } })]], ...known(files), ['gone']],
  // Push and pull. A second click, and one in another place of the same folder, wait for the first.
  [...known(state({ ...ahead, pushTarget: 'fix-strip' })), click('kebab-git-push'), click('push'), click('pull'), ['answer', 'git.push', { outcome: 'done' }], ['answer', WORK, state()], ['toasts']],
  [...known(ahead), click('kebab-git-push'), ['answer', 'git.push', { outcome: 'sent-to-agent' }], ['toasts'], click('push'), ['answer', 'git.push', { outcome: 'held' }], ['toasts']],
  [...known(ahead), click('push'), ['answer', 'git.push', { outcome: 'failed', step: 'push', message: 'fatal: no access' }], ['toasts'], click('push'), ['fail', 'git.push', 'the folder is busy'], ['toasts'], click('push'), ['fail', 'git.push', 'it broke (kangentic:reported)'], ['toasts']],
  [...known(state({ ...fork, pullRequestAhead: true })), click('pull'), ['answer', 'git.pullPullRequest', { outcome: 'failed', step: 'pull', message: '' }], ['toasts'], ['fail', WORK, 'gone'], click('pull'), ['fail', 'git.pullPullRequest', ''], ['toasts']],
  [...known(ahead), click('push'), ['show', { checkout: checkout({ worktreePath: '/mock/other' }) }], ['show', { checkout: checkout() }], ['gone'], ['answer', 'git.push', { outcome: 'held' }], ['toasts']],
  // A commit with a draft.
  [
    ['config', agents], ...known(state({ uncommittedFileCount: 3, stagedFileCount: 1 })), click('kebab-git-commit'), click(COMMIT), ['ended', 'git-commit-dialog'], ['answer', DRAFT, { text: 'feat: say hello', drafted: true }],
    click('ToggleSwitch'), click(`${MESSAGE}-draft`), ['answer', DRAFT, { text: 'a stand-in', drafted: false }], click(`${MESSAGE}-draft`), ['answer', DRAFT, { text: 'fix: say hello', drafted: true }],
    click(`${MESSAGE}-draft`), ['fail', DRAFT, 'the agent left'], ['type', MESSAGE, '  fix: say more \n'], ['config', { ...agents, gitPushAfterCommit: true }], click(COMMIT), click(COMMIT),
    ['answer', 'git.commit', { outcome: 'failed', step: 'push', message: 'no access' }], ['toasts'], ['answer', WORK, ahead], click(COMMIT), ['answer', 'git.commit', { outcome: 'done' }], ['answer', WORK, state()], ['ended', 'git-commit-dialog'],
  ],
  // Without an agent the message can be written while the stand-in for a draft is on its way.
  [...known(files), click('commit'), ['type', MESSAGE, 'mine'], ['answer', DRAFT, { text: 'Untitled task', drafted: false }], ['type', MESSAGE, '   '], click(COMMIT), click('Close dialog'), ['ended', 'git-commit-dialog'], click('commit'), ['answer', DRAFT, { text: 'Untitled task', drafted: false }]],
  [...known(files), click('commit'), ['type', MESSAGE, 'mine'], click(COMMIT), ['gone'], ['fail', 'git.commit', 'nothing to commit'], ['toasts'], ['answer', DRAFT, { text: 'late', drafted: true }]],
  // The draft of a closed dialog comes while another one waits for its own.
  [
    ['config', agents], ...known(files), click('commit'), click('Close dialog'), ['ended', 'git-commit-dialog'], click('commit'),
    ['answer', DRAFT, { text: 'feat: for the closed one', drafted: true }], ['answer', DRAFT, { text: 'fix: for this one', drafted: true }],
  ],
  // The dialog keeps the checkout it was opened for.
  [...known(files), click('commit'), ['fail', DRAFT, 'no agent'], ['type', MESSAGE, 'mine'], ['show', { checkout: checkout(), enabled: false }], ['show', { checkout: checkout({ worktreePath: '/mock/other' }) }], ['wait', 0], ['answer', WORK, state({ branch: 'other' })], click(COMMIT), ['answer', 'git.commit', { outcome: 'sent-to-agent' }], ['ended', 'git-commit-dialog']],
  // A pull request. A tag cannot take one, so it goes into the project's own branch.
  [
    ['config', { ...agents, defaultBaseBranch: 'trunk' }], ...known(state({ ...ahead, pushTarget: 'pushed-name' }), { checkout: on({ title: 'Say hello', base_branch: 'release-1' }) }), click('kebab-git-create-pr'), ['answer', REF, { ok: true, kind: 'tag', sha: '0123456789' }],
    click(`${BODY}-draft`), click(CREATE), ['answer', DRAFT, { text: 'What it does.', drafted: true }], click(`${BODY}-draft`), click('BranchPicker'), ['answer', DRAFT, { text: 'For another branch.', drafted: true }],
    click(`${BODY}-draft`), ['answer', DRAFT, { text: 'a stand-in', drafted: false }], click(`${BODY}-draft`), ['fail', DRAFT, 'the agent left'], ['type', BODY, 'My own words.'], ['type', TITLE, '  Say more  '], click('ToggleSwitch'), ['config', { ...agents, gitCreatePrAsDraft: true }],
    click(CREATE), ['fail', 'git.createPullRequest', 'the host refused'], ['toasts'], click(CREATE), ['answer', 'git.createPullRequest', { outcome: 'done', pullRequest: { number: 12, url: 'https://example.com/pull/12' } }], ['toasts'], ['ended', 'git-create-pr-dialog'],
  ],
  [...known(ahead, { checkout: on({ base_branch: 'release-2' }) }), click('create'), ['answer', REF, { ok: true, kind: 'branch', sha: '0123456789' }], ['type', TITLE, ''], click(CREATE)],
  [['config', { defaultBaseBranch: '' }], ...known(state({ ...ahead, branch: 'a' }), { checkout: on({ base_branch: 'release-3' }) }), click('create'), ['answer', REF, { ok: false, reason: 'not-found' }], click('Close dialog'), ['ended', 'git-create-pr-dialog']],
  // From a terminal the last commit gives the title, and a toast says that it is there.
  [...known(ahead, { checkout: terminal() }), click('create'), ['answer', SUMMARY, { currentBranch: 'a', ahead: 1, behind: 0, addsNothing: false, lastCommit: { hash: '01', subject: 'docs: say so', timestamp: '2026-10-20T17:00:00.000Z' } }], click(CREATE), ['answer', 'git.createPullRequest', { outcome: 'done', pullRequest: { number: 1234, url: 'https://example.com/pull/1234' } }], ['toasts'], ['openToast']],
  [...known(ahead, { checkout: terminal() }), click('create'), ['type', TITLE, 'mine'], ['answer', SUMMARY, { currentBranch: null, ahead: 0, behind: 0, addsNothing: false, lastCommit: null }]],
  [...known(ahead, { checkout: terminal() }), click('create'), ['answer', SUMMARY, { currentBranch: null, ahead: 0, behind: 0, addsNothing: false, lastCommit: null }], ['gone']],
  [...known(ahead, { checkout: terminal() }), click('create'), ['fail', SUMMARY, 'gone']],
];

const [STAGE, SNAPSHOT, DISCARD] = ['git.stageFiles', 'git.fileSnapshot', 'git.discardFile'];
const [CONFIRM, CANCEL] = ['changes-discard-confirm-confirm', 'changes-discard-confirm-cancel'];
const stagingScenes: Step[][] = [
  [['show', { checkout: null }], click('stage'), click('discard-commit'), ['show', { checkout: null, gitBusy: true }], ['show', { checkout: checkout(), gitBusy: true }], click('stage'), click('discard-commit')],
  [['show', { checkout: checkout() }], click('stage-none'), click('stage'), click('unstage-all'), click('discard-staged'), ['answer', STAGE, null], click('unstage-all'), ['fail', STAGE, 'index.lock exists'], ['toasts'], click('stage'), ['fail', STAGE, 'fatal: no'], ['toasts'], click('stage'), ['fail', STAGE, 'it broke (kangentic:reported)'], ['toasts']],
  [['show', { checkout: checkout() }], click('discard-commit'), click('discard-staged'), ['answer', SNAPSHOT, { path: 'src/deep/a.ts', objectId: '0a1b' }], click(CANCEL), click('discard-staged'), ['answer', SNAPSHOT, { path: 'b.ts', objectId: '0a1b' }], click(CONFIRM), ['answer', DISCARD, null], click('discard-deleted'), ['answer', SNAPSHOT, { path: 'src/new.ts', objectId: null }], ['ended', 'changes-discard-confirm'], click(CONFIRM), ['fail', DISCARD, 'The file changed since it was shown'], ['toasts']],
  [['show', { checkout: checkout() }], click('discard-commit'), ['fail', SNAPSHOT, 'no such file'], ['toasts'], click('discard-commit'), ['answer', SNAPSHOT, { path: 'src/deep/a.ts', objectId: '0a1b' }], ['show', { checkout: terminal() }], click(CONFIRM), click('stage')],
  [['show', { checkout: checkout() }], click('discard-commit'), ['answer', SNAPSHOT, { path: 'src/deep/a.ts', objectId: '0a1b' }], click('Close dialog'), ['ended', 'changes-discard-confirm'], click('stage'), ['gone']],
];

export default {
  'git-actions': { call: actions, inputs: scenes.map((played): [Step[]] => [played]) },
  'staging-actions': { call: staging, inputs: stagingScenes.map((played): [Step[]] => [played]) },
};
