// What the core has of the agent beside its session: whether it works, what it did last, and what it reports of itself.
{
  const { session, activity, hasEvents, usage } = ${SEED};
  window.__mockPreConfigure((state) => {
    if (activity) state.activityCache[session] = activity;
    if (hasEvents) state.eventCache[session] = [{ ts: Date.now(), type: 'tool_start', tool: 'Read', detail: '/mock/file.ts' }];
  });
  if (usage) window.electronAPI.sessions.getUsage = async () => ({ [session]: usage });
}
