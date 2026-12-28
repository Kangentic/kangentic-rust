// Stands in for the state of a conversation: gives what the recording set, and what it was asked with. The recording
// takes the two calls that say something was used from `portConsumed`.
interface Given { title: string | null; taskId: string | null; copied: boolean }

export function useConversationState({ onScrollConsumed, onTuiAnchorConsumed, isTaskLive, ...asked }: Record<string, unknown>) {
  const given = (globalThis as { portConversation?: Given }).portConversation;
  Object.assign(globalThis, { portConsumed: [onScrollConsumed, onTuiAnchorConsumed] });
  const isLive = isTaskLive as (taskId: string) => boolean;
  return {
    response: given ? { taskTitle: given.title } : null,
    taskId: given?.taskId ?? null,
    copied: given?.copied ?? false,
    copyMarkdown: () => {},
    paging: { enabled: false, jumpToStart: () => {} },
    asked: { ...asked, live: ['t', 'u'].map(isLive) },
  };
}
