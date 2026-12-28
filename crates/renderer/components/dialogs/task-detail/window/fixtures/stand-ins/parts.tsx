/**
 * Stand-ins for what other crates own. The files beside this one say for which.
 *
 * A component is an `other-part` with its name and what it was given. `tests/shared/` draws the same.
 */
import { createElement, useState, type ReactNode } from 'react';
import { i18n } from '@lingui/core';
import { msg } from '@lingui/core/runtime-macro';
import { isValidGitBranchName } from '../../../../../../../../src/shared/git/git-utils';
import { taskUsesWorktree } from '../../../../../../../../src/shared/git/worktree-choice';
import { computeAutoBranchName, slugify } from '../../../../../../../../src/shared/utils/slugify';
import { computeBranchHint, resolveWorktreeBlocker } from '../../../../../../../../src/renderer/utils/worktree-placement';

let note: (...line: unknown[]) => void = () => undefined;
/** What the stand-ins of a scene write down. */
export const listen = (listener: typeof note): void => { note = listener; };
/** Writes a line of the scene that plays. */
export const write = (...line: unknown[]): void => note(...line);

/** With sorted keys, and without what has no value. */
function plain(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(plain);
  if (typeof value !== 'object' || value === null) return value;
  const members = Object.entries(value).filter(([, member]) => member !== undefined && member !== null && typeof member !== 'function');
  return Object.fromEntries(members.sort(([left], [right]) => (left < right ? -1 : 1)).map(([key, member]) => [key, plain(member)]));
}
export const part = (of: string, given: object, onClick?: () => void) => createElement('other-part', { 'data-testid': of, given: JSON.stringify(plain(given)), onClick });

interface BranchChoice { baseBranch: string; customBranchName: string; useWorktree: boolean | null }
interface BranchSettings { initial: BranchChoice; title: string; worktreesEnabled: boolean; defaultBaseBranch: string; remoteAgent: boolean }
/**
 * Keeps what is typed, and gives back what it was asked with. What the row shows comes from the original's own functions,
 * for a folder nobody has looked into. The rest of the real one has recordings in `ui-hooks`.
 */
export const useBranchSettings = (asked: BranchSettings) => {
  const [baseBranch, setBaseBranch] = useState(asked.initial.baseBranch);
  const [customBranchName, setCustomBranchName] = useState(asked.initial.customBranchName);
  const [useWorktree, setUseWorktree] = useState(asked.initial.useWorktree);
  const reset = (next: BranchChoice): BranchChoice => { setBaseBranch(next.baseBranch); setCustomBranchName(next.customBranchName); setUseWorktree(next.useWorktree); return next; };
  const { title, worktreesEnabled, defaultBaseBranch, remoteAgent } = asked;
  const effectiveWorktree = taskUsesWorktree(worktreesEnabled, useWorktree);
  const effectiveBaseBranch = baseBranch.trim() || defaultBaseBranch || 'main';
  const blocker = resolveWorktreeBlocker({ probe: null, remoteAgent });
  const typedName = customBranchName.trim();
  return {
    asked, baseBranch, setBaseBranch, customBranchName, setCustomBranchName, useWorktree, setUseWorktree, reset, effectiveWorktree, worktreesEnabled, effectiveBaseBranch, defaultBaseBranch, blocker, branchExists: false,
    branchPlaceholder: effectiveWorktree && !blocker ? computeAutoBranchName(slugify(title.trim()) || 'task-title', 'ab12cd34') : effectiveBaseBranch,
    branchHint: computeBranchHint({ customBranchName, branchExists: false, effectiveWorktree, effectiveBaseBranch, baseBranchPinned: baseBranch.trim() !== '', currentBranch: null, blocker }),
    branchNameError: typedName && !isValidGitBranchName(typedName) ? i18n._(msg`Invalid git branch name`) : '',
  };
};

/** `ui-hooks` has recordings of this one too. */
export const useLinkOpener = (taskId: string | null | undefined) => ({
  rows: [{ id: 'default', label: 'Open in browser', keys: ['Click'] }],
  open: (url: string, { ctrlKey }: { ctrlKey: boolean }) => note('opened', taskId ?? null, url, ctrlKey),
});

interface Requirements { knowledgeGraphSupported: boolean; semanticEnabled: boolean; answerCapableAgents: number; agentSetup: string | null; agentChosen: boolean }
export const sourceRequirements = (input: Requirements) => ({
  summaries: input.knowledgeGraphSupported && input.semanticEnabled && input.agentSetup === null && input.agentChosen ? undefined : JSON.stringify(plain(input)),
});
export const openKnowledgeGraphSettings = () => note('opened settings');
export const AutomationIcon = ({ name, size, className }: { name: string; size: number; className: string }) => part('AutomationIcon', { name, size, className });
export const ToolBreakdownPopover = ({ rows, onClose, testId }: { rows: object[]; onClose: () => void; testId: string }) => part('ToolBreakdownPopover', { rows, testId }, onClose);
type WithArtifacts = { id: string; artifacts?: object[] };
export const taskArtifactCount = ({ artifacts }: WithArtifacts) => artifacts?.length ?? 0;
export const ArtifactsChip = ({ task, testId }: { task: WithArtifacts; testId: string }) => part('ArtifactsChip', { task: task.id, testId });

interface Switch { checked: boolean; onChange: (checked: boolean) => void; ariaLabel: string; testId: string }
export const ToggleSwitch = ({ checked, onChange, ariaLabel, testId }: Switch) => part('ToggleSwitch', { checked, ariaLabel, testId }, () => onChange(!checked));
interface Picker { value: string; defaultBranch: string; onChange: (branch: string) => void; variant: string; projectId: string | null }
export const BranchPicker = ({ value, defaultBranch, onChange, variant, projectId }: Picker) => part('BranchPicker', { value, defaultBranch, variant, projectId }, () => onChange('develop'));

export const useConversationState = (asked: object) => asked;
export const ConversationBody = ({ state, isFocused }: { state: object; isFocused: boolean }) => part('ConversationBody', { ...state, isFocused });
interface Split { panelMode?: 'split' | 'expanded'; onExpand?: () => void; onCollapse?: () => void }
/** A click on a panel does what its own button does. */
const toggle = ({ panelMode, onExpand, onCollapse }: Split) => (panelMode === 'expanded' ? onCollapse : onExpand);
interface Panel extends Split { entityId: string; isFocused: boolean; scrollKey: string; projectPath: string; worktreePath?: string; baseBranch: string; task: { id: string }; popOutParams?: object; completedChanges?: { branchName: string | null }; paneSettleCount?: number; showing?: boolean }
export const ChangesPanel = ({ task, completedChanges, entityId, isFocused, scrollKey, projectPath, worktreePath, baseBranch, popOutParams, paneSettleCount, showing, ...split }: Panel) => part('ChangesPanel', {
  task: task.id, completed: completedChanges?.branchName, entityId, isFocused, scrollKey, projectPath, worktreePath, baseBranch, popOutParams, paneSettleCount, showing, panelMode: split.panelMode,
}, toggle(split));
export const ShellPane = ({ sessionId, popOutParams, ...split }: Split & { sessionId: string; popOutParams?: object }) => part('ShellPane', { sessionId, popOutParams, panelMode: split.panelMode }, toggle(split));

interface Terminal { sessionId: string; taskId: string; active: boolean; releaseEscapeWhenPointerOutside: boolean; immediatePanelResize: boolean; linkBrowser: { open: (url: string) => void } | null }
/** A click opens a link. */
export const TerminalTab = ({ linkBrowser, ...given }: Terminal) => part('TerminalTab', { ...given, hasBrowser: linkBrowser !== null }, () => linkBrowser?.open('https://example.com'));
export const ContextBar = (given: { sessionId: string; agentFallback: string | null }) => part('ContextBar', given);
export const PreSpawnContextBar = (given: { taskId: string }) => part('PreSpawnContextBar', given);
export const QueuedContextBar = ({ task }: { task: { id: string } }) => part('QueuedContextBar', { task: task.id });
let panes = 0;
/** Says which one it is: one that was taken away and drawn again has lost its page, and has another number. */
export const BrowserPane = (given: { sessionId: string; taskId: string; cwd: string; projectId: string | null; visibility: string }) => {
  const [pane] = useState(() => { panes += 1; return panes; });
  return part('BrowserPane', { ...given, pane });
};
/** A scene counts its own. */
export const forgetPanes = (): void => { panes = 0; };
/** Its edge stands where a percentage is no round number. A press starts the drag, and the next one ends it. */
export const useTaskSplitResize = (taskId: string) => {
  const [isResizing, setIsResizing] = useState(false);
  return { ratio: 0.58, isResizing, onResizeStart: () => { note('resizes', taskId); setIsResizing(!isResizing); } };
};
export const scheduleWindowTerminalResize = () => note('terminals resize');
export const useDesignerState = (projectId: string, taskId: string) => (projectId === 'p1' && taskId === 'task-1' ? 'working' : null);
export const agentActivityMark = (activity: string | undefined, reason: { kind: string } | undefined) => (activity === 'thinking' ? 'agent-working' : reason?.kind === 'permission' ? 'agent-approval' : 'agent-idle');
export const openTaskFromNotification = (projectId: string, taskId: string) => note('opened task', projectId, taskId);
export const ChangesPanelSkeleton = () => part('ChangesPanelSkeleton', {});

/** Nothing has a size here, so a popover stands where it does before it is measured. */
export const usePopoverPosition = (_trigger: object, _popover: object, isOpen: boolean) => ({ style: isOpen ? {} : { visibility: 'hidden' }, placement: { vertical: 'below', horizontal: 'right' } });

/** Pull request 45 of the project `p1` has two things to fix. */
export const usePrChecks = (_task: object | null, projectId: string | null) => ({ checks: projectId });
export const prFixCount = (task: { pr_number: number | null } | null, checks: string | null) => (checks === 'p1' && task?.pr_number === 45 ? 2 : 0);
export const usePromptSender = () => ({ toTask: (taskId: string, promptId: string, projectId: string | null) => note('sends prompt', taskId, promptId, projectId) });
interface Prompts { projectPath: string | null; onPick: (promptId: string) => void }
/** A click picks the first prompt. The part beside it closes the menu. */
export const PromptsPopover = ({ open, onClose, projectPath, onPick, testId, optionTestIdPrefix }: Prompts & { open: boolean; onClose: (refocusTrigger: boolean) => void; testId: string; optionTestIdPrefix: string }) => (open ? [
  <Part key="menu" of="PromptsPopover" given={{ projectPath, testId, optionTestIdPrefix }} onClick={() => onPick('prompt-1')} />,
  <Part key="close" of="PromptsPopoverClose" given={{}} onClick={() => onClose(false)} />,
] : null);
export const PromptsFlyout = ({ projectPath, onPick, onClose, testIdPrefix }: Prompts & { onClose: () => void; testIdPrefix: string }) => [
  <Part key="menu" of="PromptsFlyout" given={{ projectPath, testIdPrefix }} onClick={() => onPick('prompt-1')} />,
  <Part key="close" of="PromptsFlyoutClose" given={{}} onClick={onClose} />,
];
const Part = ({ of, given, onClick }: { of: string; given: object; onClick: () => void }) => part(of, given, onClick);
export const browserBadgeKind = (crash: string | undefined, driving: boolean) => (crash !== undefined ? 'problems' : driving ? 'running' : 'idle');

interface Artifacts { taskId: string; artifacts: object[]; changes: object; onChange: (changes: object) => void }
export const ArtifactsField = ({ taskId, artifacts, changes, onChange }: Artifacts) => part('ArtifactsField', { taskId, artifacts: artifacts.length, changes }, () => onChange({ remove: ['https://example.com/old'] }));
interface Overrides {
  swimlaneId: string; agentOverride: string; modelOverride: string; effortOverride: string; permissionOverride: string; profileId: string | null; runMode: string;
  setAgentOverride: (value: string) => void; setModelOverride: (value: string) => void; setEffortOverride: (value: string) => void; setPermissionOverride: (value: string) => void;
  setProfileId: (value: string) => void; setRunMode: (value: string) => void;
}
/** A click chooses everything there is to choose. */
export const AdvancedOverridesSection = ({ setAgentOverride, setModelOverride, setEffortOverride, setPermissionOverride, setProfileId, setRunMode, ...given }: Overrides) => part('AdvancedOverridesSection', given, () => {
  setRunMode('manual');
  setProfileId('fast');
  setAgentOverride('codex');
  setModelOverride('large');
  setEffortOverride('high');
  setPermissionOverride('plan');
});
interface BranchRow {
  baseBranch: string; setBaseBranch: (branch: string) => void; defaultBaseBranch: string; effectiveWorktree: boolean; setUseWorktree: (uses: boolean) => void; showWorktree: boolean; worktreeBlocker: string | null;
  fixedBranchName?: string | null; customBranchName?: string; setCustomBranchName?: (name: string) => void; branchPlaceholder?: string; branchNameError?: string; branchHint?: ReactNode;
}
/** A click types a name where one can be typed, picks another base and takes the project folder. */
export const TaskBranchRow = ({ setBaseBranch, setUseWorktree, setCustomBranchName, branchHint, ...given }: BranchRow) => part('TaskBranchRow', { ...given, hasHint: setCustomBranchName ? Boolean(branchHint) : undefined }, () => {
  setCustomBranchName?.('fix-login');
  setBaseBranch('develop');
  setUseWorktree(false);
});
export const DescriptionLimitNote = ({ overage }: { overage: number }) => (overage === 0 ? null : part('DescriptionLimitNote', { overage }));
