// A conversation that goes on, with more rows than the window has room for.
window.__rows = Array.from({ length: 70 }, (_, index) => window.__turns.user(
  `turn-${index}`, Date.now() + index,
  `AUTO_FOLLOW_SEED_ROW_${index} - filler text long enough to take real vertical space, so that the rows are higher than the window.`,
));

window.__running = (entries) => window.__conversation('session-live', entries, {
  sessionStatus: 'running', sessions: [window.__run('session-live', { exitedAt: null, status: 'running' })],
});

// The core has these turns too from now on.
window.__append = (texts) => {
  const added = texts.map((text, index) => window.__turns.user(`turn-added-${index}`, Date.now() + index, text));
  window.__answerConversation('session-live', window.__running([...window.__rows, ...added]));
};

window.__seedConversations(window.__running(window.__rows));
