// Holds each answer about the sessions back until the test lets them go. What they say is as it was when they were asked for.
(() => {
  const { sessions } = window.electronAPI;
  const list = sessions.list;
  const held = [];
  window.__sessionsAsked = 0;
  sessions.list = (...asked) => {
    window.__sessionsAsked += 1;
    const answer = list.apply(sessions, asked);
    return new Promise((resolve) => { held.push(() => resolve(answer)); });
  };
  window.__releaseSessions = () => {
    sessions.list = list;
    for (const release of held.splice(0)) release();
  };
})();
