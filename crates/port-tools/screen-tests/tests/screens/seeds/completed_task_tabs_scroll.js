// An app in German, with a project and one completed task that has a report to show.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const id = 'task-tabs-scroll';
  state.config.displayLanguage = 'de';
  state.config.hasAnsweredLanguageSuggestion = true;
  state.projects.push({
    id: 'proj-tabs-scroll', name: 'Tabs Scroll', path: '/mock/tabs-scroll', github_url: null, default_agent: 'claude',
    position: 0, last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((template, position) => {
    state.swimlanes.push({ ...template, id: state.uuid(), plan_exit_target_id: null, position, created_at: now });
  });
  state.archivedTasks.push({
    id, title: 'Tabs Scroll Task', description: 'A task that has been completed',
    swimlane_id: state.swimlanes.find((lane) => lane.role === 'done').id, position: 0, agent: null, session_id: null,
    worktree_path: null, branch_name: null, pr_number: null, pr_url: null, pr_state: null, base_branch: null,
    use_worktree: null, attachment_count: 0, archived_at: now, created_at: now, updated_at: now,
  });
  state.summaryCache[id] = {
    sessionId: 'abc12345-6789-4def-abcd-000000000002', totalCostUsd: 0.08, totalInputTokens: 12500,
    totalOutputTokens: 545, modelDisplayName: 'Opus 4.6', durationMs: 17000, toolCallCount: 5, compactionCount: 0,
    linesAdded: 469, linesRemoved: 181, filesChanged: 18, taskCreatedAt: '2026-03-13T15:40:00.000Z',
    startedAt: '2026-03-13T15:44:00.000Z', exitedAt: '2026-03-13T15:45:00.000Z', exitCode: 0, toolBreakdown: [],
  };
  return { currentProjectId: 'proj-tabs-scroll' };
});
