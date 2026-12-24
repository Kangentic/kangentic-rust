/**
 * Stand-ins for what other crates own. The files beside this one say for which.
 *
 * A component is an `other-part` with its name and what it was given. `tests/shared/` draws the same.
 */
import { createElement } from 'react';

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
interface Panel { entityId: string; isFocused: boolean; scrollKey: string; projectPath: string; worktreePath?: string; baseBranch: string; task: { id: string }; popOutParams?: object; completedChanges?: { branchName: string | null } }
export const ChangesPanel = ({ task, completedChanges, entityId, isFocused, scrollKey, projectPath, worktreePath, baseBranch, popOutParams }: Panel) => part('ChangesPanel', {
  task: task.id, completed: completedChanges?.branchName, entityId, isFocused, scrollKey, projectPath, worktreePath, baseBranch, popOutParams,
});
export const ChangesPanelSkeleton = () => part('ChangesPanelSkeleton', {});
