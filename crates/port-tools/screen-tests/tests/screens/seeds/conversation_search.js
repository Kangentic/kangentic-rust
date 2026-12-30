// Two turns speak of the retry backoff, and one word is only in what a tool answered.
{
  const { user, assistant, tool, result } = window.__turns;
  const now = Date.now();
  window.__seedConversations(window.__conversation('session-search', [
    user('turn-1', now, 'Please look at the retry backoff logic'),
    assistant('turn-2', now + 1, 'I looked at the retry backoff logic and found the bug'),
    user('turn-3', now + 2, 'Thanks, what about the worktree cleanup path'),
    assistant('turn-4', now + 3, 'Checking the worktree cleanup path now', tool('tool-list', 'Bash', { command: 'git worktree list' })),
    result('turn-5', now + 4, 'tool-list', 'FOLDED_RESULT_MARKER worktree list output here'),
    user('turn-6', now + 5, 'One more unrelated turn with no matches at all'),
  ]));
}
