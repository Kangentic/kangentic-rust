/**
 * Stand-ins for what other crates own. The files beside this one say for which.
 *
 * A component is an `other-part` with its name and what it was given. `tests/shared/` draws the same.
 */
import { createElement, useState } from 'react';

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

/** `ui-hooks` has recordings of the real one. This gives back what it was asked with. */
export const useBranchSettings = (asked: object) => ({ asked, reset: (next: object) => next });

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
