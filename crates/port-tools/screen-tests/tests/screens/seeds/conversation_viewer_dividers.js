// The four lines that stand between two sessions, and one that the app has no words for.
window.__seedConversations(window.__conversation('session-dividers', [
  'New session',
  'Resumed session',
  'Session resumed',
  'Aider chat started at 2026-01-02 03:04:05',
  'Route changed to the review lane',
].map((text, index) => window.__turns.system(`turn-divider-${index}`, Date.now() + index, 'session_boundary', text)), { taskId: null }));
