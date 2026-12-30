({ questions = [], links = [], unreadableProjects, automations, columns = [] }) => {
  // A link whose blocker no board here has.
  window.__mockWorkflowLinks.push(...links);
  if (unreadableProjects) window.__mockUnreadableProjects = unreadableProjects;
  if (automations) window.__mockAutomations = automations;

  window.__mockPreConfigure((state) => {
    for (const session of questions) {
      // Asked an hour and a half ago. It is far enough from a full hour that no rounding makes another one of it.
      state.activityReasonCache[session] = { kind: 'permission', since: Date.now() - 90 * 60 * 1000, waitKind: 'question' };
    }
    // A column of another project, made like the usual one at the place `like`.
    for (const { like, ...column } of columns) {
      state.swimlanes.push({ ...state.DEFAULT_SWIMLANES[like], created_at: new Date().toISOString(), ...column });
    }
  });
}
