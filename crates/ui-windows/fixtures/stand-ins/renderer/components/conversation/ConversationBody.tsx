// Stands in for a conversation: draws what the window asked for and gave it.
interface Props { state: { asked: object }; isFocused: boolean; autoFollowNewMessages: boolean }

export function ConversationBody({ state, isFocused, autoFollowNewMessages }: Props) {
  return <p>{JSON.stringify({ ...state.asked, isFocused, autoFollowNewMessages })}</p>;
}
