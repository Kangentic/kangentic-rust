// The first drawing of the sections beside a diff. `tests/recorded/sections.rs` draws each with the same properties.
import { drawn } from '../../../../../../../../scripts/port-record-page';
import { pieces } from '../../../../forms/fixtures/record/pieces';
import type { ComponentProps, ReactElement } from 'react';
import { BaseKindIcon } from '../../../../../../../../src/renderer/components/dialogs/task-detail/changes/BaseKindIcon';
import { AheadBehindCounts, ProjectFolderChip } from '../../../../../../../../src/renderer/components/dialogs/task-detail/changes/BranchContextParts';
import { ChangesHistorySection } from '../../../../../../../../src/renderer/components/dialogs/task-detail/changes/ChangesHistorySection';
import { ChangesNextStep, type ChangesNextStepStaging } from '../../../../../../../../src/renderer/components/dialogs/task-detail/changes/ChangesNextStep';
import { ChangesPanelSkeleton } from '../../../../../../../../src/renderer/components/dialogs/task-detail/changes/ChangesPanelSkeleton';
import { ChangesPullRequestSection, ChecksProgressBadge } from '../../../../../../../../src/renderer/components/dialogs/task-detail/changes/ChangesPullRequestSection';
import { ChangesRailSection } from '../../../../../../../../src/renderer/components/dialogs/task-detail/changes/ChangesRailSection';
import { CommitSelectionBar } from '../../../../../../../../src/renderer/components/dialogs/task-detail/changes/CommitSelectionBar';
import type { GitActions } from '../../../../../../../../src/renderer/components/dialogs/git/useGitActions';
import { DEFAULT_TASK } from './task';
import type { GitBranchSummaryResult, GitWorkState, PRCheck, PRChecks, Task } from '../../../../../../../../src/shared/types';

const nothing = () => {};
const markup = (element: ReactElement) => pieces(drawn(element));

const summary = (ahead: number, behind: number, addsNothing = false): GitBranchSummaryResult => ({ currentBranch: 'feature', ahead, behind, addsNothing, lastCommit: null });

type Rail = Pick<ComponentProps<typeof ChangesRailSection>, 'open' | 'bodyHeight' | 'maxBodyHeight' | 'collapsible' | 'animateHeight'> & { parts?: boolean };
type History = Omit<ComponentProps<typeof ChangesHistorySection>, 'onToggle' | 'children'>;

const work: GitWorkState = {
  branch: 'feature', onBaseBranch: false, uncommittedFileCount: 3, stagedFileCount: 0, conflictedFileCount: 0, unpushedCommitCount: 2, aheadOfBaseCount: 5, addsNothingToBase: false,
  hasRemote: true, pushTarget: 'origin/feature', pushRepository: null, pushBlockedBy: null, pullRequestAhead: false, canCreatePullRequest: true, createPullRequestBlocked: null,
};
type Git = Partial<Pick<GitActions, 'nextStep' | 'busy' | 'disabledReason' | 'commitDisabledReason' | 'pushDisabledReason' | 'pullDisabledReason' | 'pushTip' | 'pullTip' | 'createPullRequestDisabledReason'>> & { state: GitWorkState | null };
type Staging = Omit<ChangesNextStepStaging, 'onStage'>;
const steps = ['commit', 'pull-pull-request', 'publish', 'push', 'create-pull-request'] as const;
const staging = (change: Partial<Staging> = {}): Staging => ({ target: { paths: ['a.ts'], staged: false }, stagedCount: 0, changedCount: 3, busy: false, disabledReason: null, ...change });
const reasons = { disabledReason: 'All', commitDisabledReason: 'Commit', pushDisabledReason: 'Push', pullDisabledReason: 'Pull', createPullRequestDisabledReason: 'Create' };

const check = (id: string, status: PRCheck['status'], change: Partial<PRCheck> = {}): PRCheck => ({ id, name: `Check ${id}`, group: null, url: `https://example.com/${id}`, status, hasLog: false, ...change });
const checks = (list: PRCheck[], change: Partial<PRChecks> = {}): PRChecks => ({ checks: list, checksPageUrl: 'https://example.com/checks', signInRequired: null, ...change });
const mixed = [
  check('1', 'failed', { group: 'CI' }), check('2', 'pending'), check('3', 'passed'), check('4', 'skipped'), check('5', 'failed', { group: '', url: '' }), check('6', 'passed'), check('7', 'pending', { group: 'é & "x"' }),
];
const linked: Partial<Task> = { pr_url: 'https://github.com/example/app/pull/12', pr_number: 12, pr_state: 'open', base_branch: 'main' };
const conflicting: Partial<Task> = { ...linked, pr_merge_readiness: 'conflicting' };

export default {
  'base-kind-icon': {
    call: (props: ComponentProps<typeof BaseKindIcon>) => markup(<BaseKindIcon {...props} />),
    inputs: (['branch', 'tag', 'commit'] as const).flatMap((kind) => [[{ kind }], [{ kind, size: 14, showBranch: true }]] as const),
  },
  'ahead-behind': {
    call: (given: GitBranchSummaryResult | null) => markup(<AheadBehindCounts summary={given} className="flex items-center" />),
    inputs: [[null], [summary(0, 0)], [summary(3, 0)], [summary(0, 4)], [summary(1200, 1)], [summary(3, 0, true)], [summary(3, 2, true)]],
  },
  'project-folder-chip': { call: () => markup(<ProjectFolderChip />), inputs: [[]] },
  'panel-skeleton': { call: () => markup(<ChangesPanelSkeleton />), inputs: [[]] },
  'rail-section': {
    call: ({ parts, ...props }: Rail) => markup(
      <ChangesRailSection {...props} onToggle={nothing} label="Label" testIdPrefix="rail" trailing={parts ? <i>trailing</i> : undefined} actions={parts ? <b>actions</b> : undefined}>body</ChangesRailSection>,
    ),
    inputs: ([
      { open: true, bodyHeight: 200 }, { open: false, bodyHeight: 200 }, { open: true, bodyHeight: 0 }, { open: true, bodyHeight: 200.5, animateHeight: true, parts: true }, { open: false, bodyHeight: 200, animateHeight: true },
      { open: true, bodyHeight: 'content' }, { open: true, bodyHeight: 'content', maxBodyHeight: 240, animateHeight: true }, { open: false, bodyHeight: 'content', maxBodyHeight: 240 }, { open: true, bodyHeight: 'content', collapsible: false },
      { open: false, bodyHeight: 200, collapsible: false, parts: true },
    ] as Rail[]).map((props) => [props] as const),
  },
  'history-section': {
    call: (props: History) => markup(<ChangesHistorySection {...props} onToggle={nothing}>body</ChangesHistorySection>),
    inputs: ([
      { open: false, bodyHeight: 200, commitCount: null, truncated: false, animateHeight: true }, { open: true, bodyHeight: 200, commitCount: 0, truncated: false, animateHeight: true },
      { open: true, bodyHeight: 200, commitCount: 1, truncated: false, animateHeight: false, countScope: 'task' }, { open: true, bodyHeight: 200, commitCount: 300, truncated: true, animateHeight: false, countScope: 'task' },
      { open: true, bodyHeight: 200, commitCount: 300, truncated: true, animateHeight: false },
    ] as History[]).map((props) => [props] as const),
  },
  'commit-selection-bar': {
    call: (subject: string | null) => markup(<CommitSelectionBar shortHash="abc1234" subject={subject} backLabel="Back to Working" onClose={nothing} />),
    inputs: [['fix: "quotes" & é'], [''], [null]],
  },
  'next-step': {
    call: (git: Git, given: Staging | null) => markup(
      <ChangesNextStep
        git={{ nextStep: null, busy: null, disabledReason: null, commitDisabledReason: null, pushDisabledReason: null, pullDisabledReason: null, pushTip: null, pullTip: null, createPullRequestDisabledReason: null, ...git } as unknown as GitActions}
        staging={given && { ...given, onStage: nothing }}
      />,
    ),
    inputs: [
      [{ state: null, nextStep: 'commit' }, null], [{ state: work, nextStep: null }, null],
      ...steps.flatMap((nextStep) => [[{ state: work, nextStep }, staging()], [{ state: work, nextStep, busy: 'push', ...reasons, pushTip: 'To origin', pullTip: 'From origin' }, null]] as [Git, Staging | null][]),
      ...['push', 'publish'].map((nextStep) => [{ state: { ...work, unpushedCommitCount: 1, uncommittedFileCount: 1, pushTarget: null }, nextStep }, null] as [Git, null]),
      [{ state: { ...work, addsNothingToBase: true }, nextStep: 'push' }, null],
      ...[
        staging({ target: null }), staging({ stagedCount: 1 }), staging({ stagedCount: 1, changedCount: 1, target: { paths: ['a.ts'], staged: true } }), staging({ target: { paths: ['a.ts', 'b.ts'], staged: true } }),
        staging({ target: { paths: ['a.ts', 'b.ts', 'c.ts'], staged: false }, busy: true }), staging({ disabledReason: 'Agent is working' }), staging({ target: { paths: [], staged: false } }),
      ].map((given) => [{ state: { ...work, uncommittedFileCount: 1 }, nextStep: 'commit' }, given] as [Git, Staging]),
    ] as [Git, Staging | null][],
  },
  'checks-progress': {
    call: (list: PRCheck[], open: boolean) => markup(<ChecksProgressBadge checks={list} open={open} />),
    inputs: [[], [check('1', 'skipped')], mixed, [check('1', 'pending'), check('2', 'passed')], [check('1', 'passed'), check('2', 'skipped')]].flatMap((list) => [[list, true], [list, false]] as [PRCheck[], boolean][]),
  },
  'pull-request-section': {
    call: (task: Task, given: PRChecks | null, open: boolean, sending: boolean) =>
      markup(<ChangesPullRequestSection task={task} checks={given} open={open} onToggle={nothing} sending={sending} onSend={nothing} />),
    inputs: ([
      [linked, null, true, false], [linked, checks([]), false, false], [linked, checks(mixed), true, false], [linked, checks(mixed), false, true], [linked, checks([check('1', 'passed')]), true, false],
      [linked, checks([check('1', 'pending'), check('2', 'passed')], { checksPageUrl: '' }), true, false], [linked, checks([check('1', 'passed')], { checksPageUrl: null }), true, false],
      [conflicting, null, true, false], [{ ...conflicting, base_branch: '' }, checks(mixed), true, false], [{ ...conflicting, base_branch: null, pr_url: null }, checks([]), true, true],
      [linked, checks([], { signInRequired: { host: 'dev.azure.com' } } as Partial<PRChecks>), true, false], [linked, checks([], { signInRequired: { host: '' } } as Partial<PRChecks>), true, false],
      [{ ...linked, pr_state: 'merged' }, checks(mixed), true, false],
    ] as [Partial<Task>, PRChecks | null, boolean, boolean][]).map(([change, given, open, sending]) => {
      const task = { ...DEFAULT_TASK, ...change } as Task;
      return [task, given, open, sending] as const;
    }),
  },
};
