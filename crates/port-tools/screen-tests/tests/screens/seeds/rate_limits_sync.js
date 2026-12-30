// A second task with an agent of its own beside the one task, and what each of the two agents says of the limits of the account.
{
  const FRESH = 'session-fresh';
  window.__mockPreConfigure((state) => {
    const task = state.tasks[0];
    const session = state.sessions[0];
    state.tasks.push({ ...task, id: 'task-fresh', display_id: 2, title: 'Fresh agent task', position: 1, session_id: FRESH });
    state.sessions.push({ ...session, id: FRESH, taskId: 'task-fresh' });
    state.activityCache[FRESH] = 'idle';
  });

  const { fresh, stale } = ${LIMITS};
  const usage = ${USAGE};
  window.electronAPI.sessions.getUsage = async () => {
    const now = Math.floor(Date.now() / 1000);
    const says = (limits) => ({
      ...usage,
      rateLimits: limits.map(({ resetsIn, ...limit }) => ({ ...limit, resetsAt: now + resetsIn })),
    });
    // The newer one comes first. Were the last one to win, the older numbers would show.
    return { [FRESH]: says(fresh), 'session-one': says(stale) };
  };
}
