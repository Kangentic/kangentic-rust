/** The conversation on the stage. `../pages/conversation.rs` is the port's. */
import type { ComponentProps, ReactNode } from 'react';
import { ConversationBody } from '../../../../../../src/renderer/components/conversation/ConversationBody';
import { ConversationSkeleton } from '../../../../../../src/renderer/components/conversation/ConversationSkeleton';
import { ConversationView } from '../../../../../../src/renderer/components/conversation/ConversationView';
import { useConversationState, type ConversationStateOptions } from '../../../../../../src/renderer/components/conversation/use-conversation-state';
import type { Props, Told } from './told';

type View = ComponentProps<typeof ConversationView>;

export const CONVERSATION: Record<string, (given: { props: Props; told: Told }) => ReactNode> = {
  /** The view alone, with the turns a walk gives it. */
  view: ({ props: { height: _, ...props }, told }) => (
    <ConversationView
      {...(props as unknown as View)}
      initialPosition={(props.initialPosition as View['initialPosition'] | undefined) ?? { kind: 'bottom' }}
      onConsumedScroll={() => { told.tell('consumed'); told.change({ scrollToTurnUuid: null }); }}
    />
  ),
  /** The hook and the body, as a window has them, with buttons for what a window does. */
  conversation: function Shown({ props, told }) {
    const given = props as Partial<ConversationStateOptions> & { live?: string[]; isFocused?: boolean; follows?: boolean };
    const state = useConversationState({
      projectId: 'project',
      anchorSessionId: given.anchorSessionId ?? 'session',
      requestKey: 'walk',
      tabRequest: given.tabRequest,
      scrollTarget: given.scrollTarget,
      onScrollConsumed: () => { told.tell('consumed'); told.change({ scrollTarget: null }); },
      tuiAnchor: given.tuiAnchor,
      onTuiAnchorConsumed: () => { told.tell('anchored'); told.change({ tuiAnchor: null }); },
      isTaskLive: (taskId) => given.live?.includes(taskId) ?? false,
    });
    return (
      <>
        <div>
          <button data-testid="copy" onClick={state.copyMarkdown}>{state.copied ? 'Copied' : 'Copy'}</button>
          <button data-testid="to-start" onClick={state.paging.jumpToStart}>Start</button>
        </div>
        <ConversationBody state={state} isFocused={given.isFocused ?? true} autoFollowNewMessages={given.follows ?? false} />
      </>
    );
  },
  skeleton: ({ props }) => <ConversationSkeleton labelTs={props.labelTs as number | null} className="min-h-0 flex-1" />,
};
